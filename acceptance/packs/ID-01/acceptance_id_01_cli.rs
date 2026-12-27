//! Acceptance tests for ID-01: the commands `vocuc admin …` and the arguments of `check`.
//!
//! Written by the test author (ADR-048). PROTECTED: a module branch must not
//! change this file. CI installs it from `acceptance/packs/ID-01/` and checks
//! that every test below runs and passes.
//!
//! Needs `VOCUC_TEST_DATABASE_URL` (via `platform::testing::TestDb`), and `script` and
//! `setsid` (util-linux) for a terminal and for no terminal.
#![allow(clippy::pedantic)]

#[path = "support/pl02_server.rs"]
mod pl02;
#[path = "support/id01_site.rs"]
mod site;

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(30);
const USAGE: i32 = 2;

fn configured(mut command: Command, database: &str) -> Command {
    command
        .env("VOCUC_DATABASE_URL", site::url_as(database, "vocuc_app"))
        .env("VOCUC_PUBLIC_ORIGIN", pl02::ORIGIN)
        .env("VOCUC_COOKIE_KEY", "01".repeat(32))
        .env("VOCUC_MFA_KEY", "02".repeat(32))
        .env("VOCUC_LOG_LEVEL", "trace");
    command
}

/// A running program and all it has written so far.
struct Program {
    child: Child,
    input: Option<std::process::ChildStdin>,
    output: Arc<Mutex<Vec<u8>>>,
    readers: Vec<std::thread::JoinHandle<()>>,
}

impl Program {
    fn start(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("start {command:?}: {e}"));
        let output = Arc::new(Mutex::new(Vec::new()));
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let streams: [Box<dyn Read + Send>; 2] = [Box::new(out), Box::new(err)];
        let readers = streams
            .into_iter()
            .map(|mut stream| {
                let output = output.clone();
                std::thread::spawn(move || {
                    let mut buffer = [0; 1024];
                    while let Ok(n @ 1..) = stream.read(&mut buffer) {
                        output.lock().unwrap().extend_from_slice(&buffer[..n]);
                    }
                })
            })
            .collect();
        Self {
            input: child.stdin.take(),
            child,
            output,
            readers,
        }
    }

    /// In a terminal of its own, which shows what somebody types unless the program stops it.
    fn in_terminal(arguments: &str, database: &str) -> Self {
        let line = format!("{} {arguments}", env!("CARGO_BIN_EXE_vocuc"));
        let mut command = Command::new("script");
        command.args(["-qefc", &line, "/dev/null"]);
        Self::start(configured(command, database))
    }

    /// Without any terminal; what it could read lies ready.
    fn without_terminal(arguments: &[&str], database: &str, input: &str) -> Self {
        let mut command = Command::new("setsid");
        command
            .args(["--wait", env!("CARGO_BIN_EXE_vocuc")])
            .args(arguments);
        let mut program = Self::start(configured(command, database));
        // The program may be gone already.
        let _ = program.input.take().unwrap().write_all(input.as_bytes());
        program
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    /// Waits for the question, then types the answer.
    async fn answer(&mut self, question: &str, answer: &str) {
        let deadline = Instant::now() + LIMIT;
        while !self.text().contains(question) {
            assert!(
                Instant::now() < deadline,
                "no {question:?} in {}",
                self.text()
            );
            // pack-lint: allow-sleep polling with a deadline
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let input = self.input.as_mut().unwrap();
        input.write_all(answer.as_bytes()).unwrap();
        input.write_all(b"\n").unwrap();
        input.flush().unwrap();
    }

    /// The exit code and everything that was written.
    async fn end(mut self) -> (i32, String) {
        let deadline = Instant::now() + LIMIT;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                panic!("still running: {}", self.text());
            }
            // pack-lint: allow-sleep polling with a deadline
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        drop(self.input.take());
        for reader in self.readers.drain(..) {
            reader.join().unwrap();
        }
        (status.code().expect("an exit code"), self.text())
    }
}

mod bootstrap {
    use site::{Browser, DAY, PASSWORD, SESSION, Site};
    use sqlx::PgPool;

    use super::*;

    const FIRST: &str = "Password: ";
    const SECOND: &str = "Password again: ";

    /// Everything these commands could change.
    async fn picture(look: &PgPool) -> String {
        sqlx::query_scalar(
            "select concat_ws(E'\n',
                 (select string_agg(u::text, ';' order by id) from identity.users u),
                 (select string_agg(c::text, ';' order by user_id) from identity.credentials c),
                 (select string_agg(r::text, ';' order by user_id, role_id)
                    from identity.user_roles r),
                 (select string_agg(s::text, ';' order by id) from identity.sessions s),
                 (select string_agg(e::text, ';' order by id) from identity.security_events e),
                 (select string_agg(a::text, ';' order by id) from governance.audit_log a))",
        )
        .fetch_one(look)
        .await
        .expect("read the accounts")
    }

    async fn count(look: &PgPool, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(look)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// Whether any process of this machine shows the text in its arguments.
    fn in_process_list(text: &str) -> bool {
        std::fs::read_dir("/proc")
            .expect("the list of processes")
            .filter_map(|entry| std::fs::read(entry.ok()?.path().join("cmdline")).ok())
            .any(|line| String::from_utf8_lossy(&line).contains(text))
    }

    async fn bootstrap(database: &str, email: &str, first: &str, second: &str) -> (i32, String) {
        let mut program =
            Program::in_terminal(&format!("admin bootstrap --email {email}"), database);
        program.answer(FIRST, first).await;
        if !second.is_empty() {
            program.answer(SECOND, second).await;
        }
        program.end().await
    }

    #[tokio::test]
    async fn only_once() {
        let site = Site::new(false).await;
        let (look, name) = (&site.look, site.db.name());
        let taken = site.person("binh").await;
        let before = picture(look).await;

        // The list of processes would show a password in the arguments (proof: this one).
        let mut visible = Command::new("sleep").arg("29.4711").spawn().unwrap();
        assert!(in_process_list("29.4711"));
        visible.kill().unwrap();
        visible.wait().unwrap();

        for arguments in [
            &["admin"][..],
            &["admin", "bootstrap"],
            &["admin", "bootstrap", "--email"],
            &["admin", "unknown", "--email", "an@example.com"],
            &["admin", "bootstrap", "--email", "an@example.com", PASSWORD],
            &[
                "admin",
                "bootstrap",
                "--email",
                "an@example.com",
                "--password",
                PASSWORD,
            ],
            &["admin", "reset-2fa"],
        ] {
            let program = Program::without_terminal(arguments, name, "");
            let (code, output) = program.end().await;
            assert_eq!(code, USAGE, "{arguments:?}: {output}");
            assert!(output.contains("usage: vocuc"), "{arguments:?}: {output}");
        }
        // A password from a file or a pipe is refused: only a terminal can hide it.
        let ready = format!("{PASSWORD}\n{PASSWORD}\n");
        let arguments = ["admin", "bootstrap", "--email", "an@example.com"];
        let program = Program::without_terminal(&arguments, name, &ready);
        assert_eq!(program.end().await.0, 1);
        // Too short, common, not the same twice, no address, and an account that exists:
        // whoever registered it does not become the owner.
        for (email, first, second) in [
            ("an@example.com", "xq7!v2k", "xq7!v2k"),
            ("an@example.com", "12345678", "12345678"),
            ("an@example.com", PASSWORD, "Kiếm Tôn Vô Cực 2027"),
            ("an.example.com", PASSWORD, PASSWORD),
            (&taken.email, PASSWORD, PASSWORD),
        ] {
            let mut program =
                Program::in_terminal(&format!("admin bootstrap --email {email}"), name);
            // It may refuse as soon as it knows, so the second question may never come.
            let deadline = Instant::now() + LIMIT;
            for (question, answer) in [(FIRST, first), (SECOND, second)] {
                while program.child.try_wait().unwrap().is_none()
                    && !program.text().contains(question)
                {
                    assert!(Instant::now() < deadline, "{email}: {}", program.text());
                    // pack-lint: allow-sleep polling with a deadline
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                if program.text().contains(question) {
                    let _ = program
                        .input
                        .as_mut()
                        .unwrap()
                        .write_all(format!("{answer}\n").as_bytes());
                }
            }
            let (code, output) = program.end().await;
            assert_eq!(code, 1, "{email} {first}: {output}");
        }
        assert_eq!(picture(look).await, before, "nothing changed");

        // Two at the same time, both past every check: the writing waits for the test.
        let mut one = Program::in_terminal("admin bootstrap --email An@Example.com", name);
        let mut two = Program::in_terminal("admin bootstrap --email phuc@example.com", name);
        for program in [&mut one, &mut two] {
            program.answer(FIRST, PASSWORD).await;
        }
        let mut holder = look.begin().await.unwrap();
        sqlx::query("lock table identity.users in share row exclusive mode")
            .execute(&mut *holder)
            .await
            .unwrap();
        for program in [&mut one, &mut two] {
            program.answer(SECOND, PASSWORD).await;
            assert!(!in_process_list(PASSWORD));
        }
        let deadline = Instant::now() + LIMIT;
        let waiting = "select count(*) from pg_stat_activity
             where datname = current_database() and wait_event_type = 'Lock'";
        while count(look, waiting).await < 2 {
            assert!(Instant::now() < deadline, "{} {}", one.text(), two.text());
            // pack-lint: allow-sleep polling with a deadline
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        holder.rollback().await.unwrap();
        let (one, two) = (one.end().await, two.end().await);
        let mut codes = [one.0, two.0];
        codes.sort_unstable();
        assert_eq!(codes, [0, 1], "{} {}", one.1, two.1);
        for output in [&one.1, &two.1] {
            assert!(!output.contains(PASSWORD), "{output}");
        }

        let owner: (uuid::Uuid, String, String, bool, bool) = sqlx::query_as(
            "select id, email::text, handle::text, email_verified_at is not null,
                 totp_enabled_at is null
             from identity.users where is_owner and status = 'active'",
        )
        .fetch_one(look)
        .await
        .expect("one owner");
        let (id, email, handle, verified, no_codes) = owner;
        let typed = if one.0 == 0 {
            "An@Example.com"
        } else {
            "phuc@example.com"
        };
        assert_eq!((email.as_str(), verified, no_codes), (typed, true, true));
        assert!((3..=24).contains(&handle.len()), "{handle}");
        assert!(
            handle
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "{handle}"
        );
        assert_eq!(count(look, "select count(*) from identity.users").await, 2);
        let roles: Vec<String> = sqlx::query_scalar(
            "select r.key::text from identity.user_roles u
             join identity.roles r on r.id = u.role_id where u.user_id = $1",
        )
        .bind(id)
        .fetch_all(look)
        .await
        .unwrap();
        assert_eq!(roles, ["admin"]);
        let audit: Vec<(String, String, String)> = sqlx::query_as(
            "select action, target_type, target_id from governance.audit_log order by id",
        )
        .fetch_all(look)
        .await
        .unwrap();
        let row = |action: &str| (action.to_owned(), "user".to_owned(), id.to_string());
        assert_eq!(audit, [row("admin.bootstrap")]);
        let all = picture(look).await;
        assert!(all.contains("$argon2id$v=19$m=19456,t=2,p=1$"));
        assert!(!all.contains(PASSWORD));

        // Again, with the same and with another address.
        for email in [typed, "third@example.com"] {
            let program = bootstrap_may_ask(name, email).await;
            assert_eq!(program.0, 1, "{email}: {}", program.1);
            assert_eq!(picture(look).await, all, "{email}: nothing changed");
        }

        // The owner can log in.
        let mut browser = Browser::new();
        let answer = browser.login(&site, typed, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""), "{}", answer.body);
        let me = browser.who(&site).await;
        assert_eq!((&me["owner"], &me["verified"]), (&true.into(), &true.into()));

        reset(&site, id, typed).await;
    }

    /// It may ask first or refuse at once.
    async fn bootstrap_may_ask(database: &str, email: &str) -> (i32, String) {
        let mut program =
            Program::in_terminal(&format!("admin bootstrap --email {email}"), database);
        let deadline = Instant::now() + LIMIT;
        for question in [FIRST, SECOND] {
            while program.child.try_wait().unwrap().is_none()
                && !program.text().contains(question)
            {
                assert!(Instant::now() < deadline, "{}", program.text());
                // pack-lint: allow-sleep polling with a deadline
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            if program.text().contains(question) {
                let _ = program
                    .input
                    .as_mut()
                    .unwrap()
                    .write_all(format!("{PASSWORD}\n").as_bytes());
            }
        }
        program.end().await
    }

    /// A lost phone, and a code step that is closed.
    async fn reset(site: &Site, id: uuid::Uuid, email: &str) {
        let look = &site.look;
        sqlx::query(
            "update identity.users set totp_enabled_at = now(), totp_secret_enc = '\\x07',
                 mfa_key_id = '01020304', mfa_failures = 10, mfa_locked_at = now()
             where id = $1",
        )
        .bind(id)
        .execute(look)
        .await
        .unwrap();
        let user: kernel::UserId = id.to_string().parse().expect("an id");
        let staff = Browser::new().with(SESSION, &site.session(user, true).await);
        site.session(user, false).await;
        assert_eq!(staff.who(site).await["mfa"], true);
        assert_eq!(staff.change(site).await.0, 204);

        let before = picture(look).await;
        let arguments = ["admin", "reset-2fa", "--email", "nobody@example.com"];
        let (code, output) = Program::without_terminal(&arguments, site.db.name(), "")
            .end()
            .await;
        assert_eq!(code, 1, "{output}");
        assert_eq!(picture(look).await, before, "nothing changed");

        // The address is compared as everywhere, and nobody is asked for anything.
        let typed = email.to_uppercase();
        let arguments = ["admin", "reset-2fa", "--email", &typed];
        let (code, output) = Program::without_terminal(&arguments, site.db.name(), "")
            .end()
            .await;
        assert_eq!(code, 0, "{output}");
        // The very next request, although this process has the session in its cache.
        assert_eq!(
            staff.change(site).await,
            (401, "auth.required".to_owned())
        );
        for (sql, expected) in [
            ("select count(*) from identity.sessions", 0),
            (
                "select count(*) from identity.users where is_owner and totp_enabled_at is null
                 and totp_secret_enc is null and mfa_key_id is null and mfa_failures = 0
                 and mfa_locked_at is null",
                1,
            ),
            (
                "select count(*) from identity.security_events e join identity.users u
                 on u.id = e.user_id where u.is_owner and e.kind = 'mfa_reset'",
                1,
            ),
            ("select count(*) from identity.security_events", 1),
            (
                "select count(*) from governance.audit_log where action = 'admin.reset_2fa'
                 and target_type = 'user'",
                1,
            ),
            ("select count(*) from governance.audit_log", 2),
        ] {
            assert_eq!(count(look, sql).await, expected, "{sql}");
        }
        // The password is still the same, and now it is enough.
        site.pass(DAY);
        let answer = Browser::new().login(site, email, PASSWORD).await;
        assert_eq!(answer.seen(), (200, ""));
        assert_eq!(answer.body["mfaRequired"], false);
    }
}

mod cli {
    use super::*;

    #[tokio::test]
    async fn check_refuses_unknown_arguments() {
        let db = site::database().await;
        for arguments in [
            &["check", "--relase"][..],
            &["check", "--release", "--release"],
            &["check", "release"],
            &["check", ""],
        ] {
            let (code, output) = Program::without_terminal(arguments, db.name(), "")
                .end()
                .await;
            assert_eq!(code, USAGE, "{arguments:?}: {output}");
            assert!(output.contains("usage: vocuc"), "{arguments:?}: {output}");
        }
        // The right words still work: nothing but the usage has code 2.
        for arguments in [&["check"][..], &["check", "--release"]] {
            let (code, output) = Program::without_terminal(arguments, db.name(), "")
                .end()
                .await;
            assert_ne!(code, USAGE, "{arguments:?}: {output}");
        }
    }
}
