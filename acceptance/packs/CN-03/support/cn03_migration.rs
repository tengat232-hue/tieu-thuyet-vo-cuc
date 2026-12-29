//! Acceptance tests for CN-03 (migrations 0017 to 0021): what the tables hold, what they
//! refuse, and that a database in use keeps its data.
//!
//! A module of `acceptance_cn_03_stats.rs`, so that the crate has one test program.
//! PROTECTED: a module branch must not change this file.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use sqlx::PgConnection;

use crate::support::{ProductionDb, refused, run, story, user};

/// The last migration of CN-02.
const CN_02: i64 = 16;

const NEW: [i64; 5] = [17, 18, 19, 20, 21];

/// Column, type, `?` if it may be null, `=` if it has a default. More columns are allowed.
#[rustfmt::skip]
const TABLES: &[(&str, &str)] = &[
    ("community.comments", "id uuid, story_id uuid, chapter_id uuid?, paragraph_id text?,
        parent_id uuid?, user_id uuid?, story_author_id uuid?, body text, state text=,
        hidden_by text?, is_author_reply boolean=, reply_count integer=,
        created_at timestamptz=, edited_at timestamptz?"),
    ("community.comment_counts", "chapter_id uuid, paragraph_id text, visible integer"),
    ("community.ratings", "story_id uuid, user_id uuid, score smallint, created_at timestamptz=,
        updated_at timestamptz="),
    ("community.story_follows", "user_id uuid, story_id uuid, created_at timestamptz="),
    ("community.author_follows", "user_id uuid, author_id uuid, created_at timestamptz="),
    ("community.first_votes", "user_id uuid, story_id uuid, kind text"),
    ("stats.story_stats_daily", "trusted_reads float8="),
    ("stats.prefix_reads", "day date, story_id uuid, prefix bytea, reads integer"),
    ("stats.day_keys", "day date, key bytea"),
    ("stats.metrics_samples", "key text, at timestamptz, value float8"),
    ("stats.unusual_traffic", "story_id uuid, day date, test text, reads integer, ratio float8?,
        created_at timestamptz="),
    ("discovery.ranking_entries", "kind text, rank integer, story_id uuid, score float8,
        computed_at timestamptz="),
    ("discovery.ranking_baselines", "kind text, day date, story_id uuid, rank integer"),
    ("notify.notifications", "id uuid, user_id uuid, kind text, payload jsonb, group_key text,
        read_at timestamptz?, created_at timestamptz="),
    ("moderation.moderation_cases", "id uuid, kind text, target_type text, target_id uuid,
        state text=, sla_minutes integer, due_at timestamptz, report_count integer=,
        assigned_to uuid?, locked_until timestamptz?, lease_token uuid?, decision text?,
        decision_reason text?, decision_note text?, decided_by uuid?, decided_at timestamptz?,
        created_at timestamptz="),
    ("moderation.reports", "id uuid, case_id uuid, reporter_id uuid, reason text, details text?,
        created_at timestamptz="),
    ("moderation.takedown_requests", "id uuid, claimant_name text?, claimant_email text?,
        work_title text, urls text[], statement text, case_id uuid?, created_at timestamptz="),
    ("moderation.sanctions", "id uuid, user_id uuid, kind text, reason text,
        starts_at timestamptz=, ends_at timestamptz?, created_by uuid, revoked_at timestamptz?,
        revoked_by uuid?"),
];

/// Table, columns, the condition of a partial index (words that it holds), unique or not.
#[rustfmt::skip]
const INDEXES: &[(&str, &str, &[&str], bool)] = &[
    ("community.comments", "(id)", &[], true),
    ("community.comments", "(chapter_id, paragraph_id, created_at)", &[], false),
    ("community.comments", "(story_id, created_at)", &["chapter_id IS NULL"], false),
    ("community.comments", "(parent_id, created_at)", &[], false),
    ("community.comments", "(user_id, created_at)", &[], false),
    ("community.comments", "(story_author_id, id DESC)", &[], false),
    ("community.comment_counts", "(chapter_id, paragraph_id)", &[], true),
    ("community.ratings", "(story_id, user_id)", &[], true),
    ("community.story_follows", "(user_id, story_id)", &[], true),
    ("community.story_follows", "(story_id, user_id)", &[], false),
    ("community.author_follows", "(user_id, author_id)", &[], true),
    ("community.author_follows", "(author_id, user_id)", &[], false),
    ("community.first_votes", "(user_id, story_id, kind)", &[], true),
    ("stats.prefix_reads", "(day, story_id, prefix)", &[], true),
    ("stats.day_keys", "(day)", &[], true),
    ("stats.metrics_samples", "(key, at)", &[], true),
    ("stats.unusual_traffic", "(story_id, day)", &[], true),
    ("discovery.ranking_entries", "(kind, rank)", &[], true),
    ("discovery.ranking_entries", "(kind, story_id)", &[], true),
    ("discovery.ranking_baselines", "(kind, day, story_id)", &[], true),
    ("notify.notifications", "(id)", &[], true),
    ("notify.notifications", "(user_id, created_at DESC)", &[], false),
    ("notify.notifications", "(user_id, group_key)", &["read_at IS NULL"], true),
    ("moderation.moderation_cases", "(id)", &[], true),
    ("moderation.moderation_cases", "(target_type, target_id)", &["open", "in_review"], true),
    ("moderation.moderation_cases", "(due_at, id)", &["open", "in_review"], false),
    ("moderation.reports", "(id)", &[], true),
    ("moderation.reports", "(case_id, reporter_id)", &[], true),
    ("moderation.takedown_requests", "(id)", &[], true),
    ("moderation.sanctions", "(id)", &[], true),
    ("moderation.sanctions", "(user_id)", &["revoked_at IS NULL"], false),
];

const UNIQUE: &str = "23505";
const CHECK: &str = "23514";

/// One row that is right, the values that its columns may have, and changes of it that are
/// refused. `~` stands for a new id in each statement, `@` for the same id in all.
struct Rule {
    table: &'static str,
    row: &'static [(&'static str, &'static str)],
    /// Accepted when only these columns change.
    good: &'static [&'static [(&'static str, &'static str)]],
    bad: &'static [(&'static str, &'static [(&'static str, &'static str)])],
}

#[rustfmt::skip]
const RULES: &[Rule] = &[
    Rule {
        table: "community.comments",
        row: &[("id", "~"), ("story_id", "~"), ("user_id", "~"), ("story_author_id", "~"),
               ("body", "'Hay'")],
        good: &[&[("state", "'visible'")], &[("state", "'deleted'"), ("user_id", "null")],
                &[("state", "'hidden'"), ("hidden_by", "'author'")],
                &[("state", "'hidden'"), ("hidden_by", "'staff'")]],
        bad: &[(CHECK, &[("state", "'gone'")]), (CHECK, &[("hidden_by", "'somebody'")]),
               (CHECK, &[("reply_count", "-1")])],
    },
    Rule {
        table: "community.comment_counts",
        row: &[("chapter_id", "@"), ("paragraph_id", "''"), ("visible", "0")],
        good: &[&[("paragraph_id", "'p1'")], &[("chapter_id", "~")]],
        bad: &[(UNIQUE, &[]), (CHECK, &[("chapter_id", "~"), ("visible", "-1")])],
    },
    Rule {
        table: "community.ratings",
        row: &[("story_id", "@"), ("user_id", "@"), ("score", "1")],
        good: &[&[("user_id", "~"), ("score", "5")], &[("story_id", "~")]],
        bad: &[(UNIQUE, &[("score", "2")]), (CHECK, &[("user_id", "~"), ("score", "0")]),
               (CHECK, &[("user_id", "~"), ("score", "6")])],
    },
    Rule {
        table: "community.story_follows",
        row: &[("user_id", "@"), ("story_id", "@")],
        good: &[&[("user_id", "~")], &[("story_id", "~")]],
        bad: &[(UNIQUE, &[])],
    },
    Rule {
        table: "community.author_follows",
        row: &[("user_id", "@"), ("author_id", "@")],
        good: &[&[("user_id", "~")], &[("author_id", "~")]],
        bad: &[(UNIQUE, &[])],
    },
    Rule {
        table: "community.first_votes",
        row: &[("user_id", "@"), ("story_id", "@"), ("kind", "'follow'")],
        good: &[&[("kind", "'rating'")], &[("kind", "'comment'")], &[("user_id", "~")],
                &[("story_id", "~")]],
        bad: &[(UNIQUE, &[]), (CHECK, &[("kind", "'like'")])],
    },
    Rule {
        table: "stats.prefix_reads",
        row: &[("day", "'2027-01-15'"), ("story_id", "@"), ("prefix", "'\\x0102030405060708'"),
               ("reads", "1")],
        good: &[&[("day", "'2027-01-16'")], &[("story_id", "~")],
                &[("prefix", "'\\x0102030405060709'")]],
        bad: &[(UNIQUE, &[]), (CHECK, &[("prefix", "'\\x01020304050607'")]),
               (CHECK, &[("prefix", "'\\x010203040506070809'")]),
               // No partition for this day: 23514 as well.
               (CHECK, &[("day", "'2027-02-15'")])],
    },
    Rule {
        table: "stats.day_keys",
        row: &[("day", "'2027-01-15'"), ("key", "'\\x01'")],
        good: &[&[("day", "'2027-01-16'")]],
        bad: &[(UNIQUE, &[("key", "'\\x02'")])],
    },
    Rule {
        table: "stats.metrics_samples",
        row: &[("key", "'readers_online'"), ("at", "'2027-01-15 10:00Z'"), ("value", "1.5")],
        good: &[&[("at", "'2027-01-15 10:05Z'")], &[("key", "'reads'")]],
        bad: &[(UNIQUE, &[("value", "2")])],
    },
    Rule {
        table: "stats.unusual_traffic",
        row: &[("story_id", "@"), ("day", "'2027-01-15'"), ("test", "'burst'"), ("reads", "9")],
        good: &[&[("day", "'2027-01-16'"), ("test", "'jump'")],
                &[("story_id", "~"), ("test", "'diversity'"), ("ratio", "0.13")]],
        bad: &[(UNIQUE, &[("test", "'jump'")]),
               (CHECK, &[("story_id", "~"), ("test", "'other'")])],
    },
    Rule {
        table: "discovery.ranking_entries",
        row: &[("kind", "'hot'"), ("rank", "1"), ("story_id", "@"), ("score", "-0.5")],
        good: &[&[("rank", "2"), ("story_id", "~")], &[("kind", "'weekly'")],
                &[("kind", "'monthly'")], &[("kind", "'all_time'")], &[("kind", "'new'")]],
        bad: &[(UNIQUE, &[("story_id", "~")]), (UNIQUE, &[("rank", "3")]),
               (CHECK, &[("kind", "'best'")]),
               (CHECK, &[("rank", "0"), ("story_id", "~")])],
    },
    Rule {
        table: "discovery.ranking_baselines",
        row: &[("kind", "'hot'"), ("day", "'2027-01-15'"), ("story_id", "@"), ("rank", "1")],
        good: &[&[("day", "'2027-01-16'")], &[("kind", "'new'")], &[("story_id", "~"),
                ("rank", "2")]],
        bad: &[(UNIQUE, &[("rank", "3")]), (CHECK, &[("kind", "'best'")]),
               (CHECK, &[("rank", "0"), ("story_id", "~")])],
    },
    Rule {
        table: "notify.notifications",
        row: &[("id", "~"), ("user_id", "@"), ("kind", "'system'"), ("payload", "'{}'"),
               ("group_key", "'a'")],
        good: &[&[("group_key", "'b'"), ("kind", "'decision'")],
                &[("user_id", "~"), ("kind", "'new_chapters'")],
                &[("read_at", "now()")], &[("read_at", "now()")]],
        bad: &[(UNIQUE, &[]), (CHECK, &[("group_key", "'c'"), ("kind", "'like'")])],
    },
    Rule {
        table: "moderation.moderation_cases",
        row: &[("id", "~"), ("kind", "'content_report'"), ("target_type", "'comment'"),
               ("target_id", "@"), ("sla_minutes", "1440"), ("due_at", "now()")],
        good: &[&[("target_type", "'story'"), ("kind", "'story_review'")],
                &[("target_type", "'chapter'"), ("kind", "'copyright'")],
                &[("target_type", "'user'"), ("kind", "'user_report'")],
                &[("state", "'resolved'")], &[("state", "'resolved'")],
                &[("state", "'dismissed'")],
                &[("target_id", "~"), ("state", "'in_review'")]],
        bad: &[(UNIQUE, &[]), (UNIQUE, &[("state", "'in_review'")]),
               (CHECK, &[("target_id", "~"), ("state", "'closed'")]),
               (CHECK, &[("target_id", "~"), ("kind", "'other'")]),
               (CHECK, &[("target_id", "~"), ("target_type", "'tag'")]),
               (CHECK, &[("target_id", "~"), ("report_count", "-1")])],
    },
    Rule {
        table: "moderation.reports",
        row: &[("id", "~"), ("case_id", "(select id from moderation.moderation_cases
                    where target_type = 'comment' and state = 'open')"),
               ("reporter_id", "@"), ("reason", "'spam'")],
        good: &[&[("reporter_id", "~"), ("reason", "'harassment'")],
                &[("reporter_id", "~"), ("reason", "'hate'")],
                &[("reporter_id", "~"), ("reason", "'violence'")],
                &[("reporter_id", "~"), ("reason", "'sexual'")],
                &[("reporter_id", "~"), ("reason", "'minors'")],
                &[("reporter_id", "~"), ("reason", "'copyright'")],
                &[("reporter_id", "~"), ("reason", "'other'"), ("details", "'Xem dòng 3'")]],
        bad: &[(UNIQUE, &[("reason", "'hate'")]), ("23503", &[("case_id", "~")]),
               (CHECK, &[("reporter_id", "~"), ("reason", "'not_ready'")]),
               (CHECK, &[("reporter_id", "~"), ("reason", "'wrong_info'")])],
    },
    Rule {
        table: "moderation.takedown_requests",
        row: &[("id", "~"), ("claimant_name", "'Nguyễn Du'"),
               ("claimant_email", "'du@example.com'"), ("work_title", "'Truyện Kiều'"),
               ("urls", "'{https://thuvienvocuc.example/truyen/a}'"), ("statement", "'Của tôi'")],
        // The contact data goes 2 years after the end of the case; the request stays.
        good: &[&[("claimant_name", "null"), ("claimant_email", "null")]],
        bad: &[("23503", &[("case_id", "~")])],
    },
    Rule {
        table: "moderation.sanctions",
        row: &[("id", "~"), ("user_id", "@"), ("kind", "'suspend'"), ("reason", "'Quảng cáo'"),
               ("created_by", "~"), ("ends_at", "now() + interval '1 day'")],
        // Both stay in the history, so one person may have several rows.
        good: &[&[("kind", "'ban'"), ("ends_at", "null")], &[("revoked_at", "now()"),
                ("revoked_by", "~")]],
        bad: &[(CHECK, &[("kind", "'warn'")])],
    },
];

/// The row of the rule with these changes, as one insert.
fn insert(rule: &Rule, change: &[(&str, &str)]) -> String {
    let mut row: BTreeMap<&str, &str> = rule.row.iter().copied().collect();
    row.extend(change.iter().copied());
    let names: Vec<&str> = row.keys().copied().collect();
    let values: Vec<String> = row
        .values()
        .map(|value| match *value {
            "~" => "gen_random_uuid()".to_owned(),
            "@" => "md5('the same')::uuid".to_owned(),
            other => other.to_owned(),
        })
        .collect();
    format!(
        "insert into {} ({}) values ({})",
        rule.table,
        names.join(", "),
        values.join(", ")
    )
}

/// All of a query's first column.
async fn texts(conn: &mut PgConnection, sql: &str) -> Vec<String> {
    sqlx::query_scalar(sql)
        .fetch_all(conn)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// For each table: how many rows, and a sum over the columns that it has now.
async fn sums(conn: &mut PgConnection) -> BTreeMap<String, String> {
    let tables = texts(
        conn,
        "select format('select %L || '' '' || count(*) || '' '' || coalesce(md5(string_agg(
                     md5(row(%s)::text), '''' order by md5(row(%s)::text))), '''') from %I.%I',
                 table_schema || '.' || table_name,
                 string_agg(quote_ident(column_name), ',' order by ordinal_position),
                 string_agg(quote_ident(column_name), ',' order by ordinal_position),
                 table_schema, table_name)
         from information_schema.columns join information_schema.tables t
             using (table_schema, table_name)
         where t.table_type = 'BASE TABLE' and table_name <> '_sqlx_migrations'
             and table_schema not in ('pg_catalog', 'information_schema')
         group by table_schema, table_name order by 1",
    )
    .await;
    let mut sums = BTreeMap::new();
    for sql in tables {
        sums.insert(sql.clone(), texts(conn, &sql).await.remove(0));
    }
    sums
}

#[tokio::test]
async fn on_seeded_database() {
    let db = ProductionDb::stopped_at(CN_02).await;
    let mut root = db.connect("vocuc_migrator").await;
    let chi = user(&mut root, "chi").await;
    let (first, chapter) = story(&mut root, chi, "truyen-1").await;
    let sql = format!(
        "insert into stats.story_stats_daily (story_id, day, reads, new_follows)
             select md5('s' || s)::uuid, date '2026-12-01' + d, s + d, d
             from generate_series(1, 200) s, generate_series(0, 29) d;
         insert into stats.chapter_stats_daily (chapter_id, day, reads)
             values ('{chapter}', '2026-12-26', 3);
         insert into catalog.story_counters (story_id, total_reads) values ('{first}', 41);
         insert into library.library_entries (user_id, story_id, in_reading)
             values ('{chi}', '{first}', true);
         insert into library.story_reads (user_id, story_id, read_bitmap)
             values ('{chi}', '{first}', '\\x01');
         insert into governance.settings (key, value) values ('acc.a', '1');
         insert into identity.user_roles (user_id, role_id)
             select '{chi}', id from identity.roles;
         select stats.ensure_read_partitions('2026-12-26');
         insert into stats.read_dedupe values ('2026-12-26', '\\x01', '{chapter}')"
    );
    run(&mut root, &sql).await;
    // The columns are read before the migration, so that a new column does not count.
    let before = sums(&mut root).await;
    assert!(before.len() > 30, "{:?}", before.keys());

    let begin = Instant::now();
    // Modules built earlier or later bring migrations of their own: they come after these.
    let applied = db.migrate().await;
    assert!(applied.starts_with(&NEW), "{applied:?}");
    let took = begin.elapsed();
    assert!(took < Duration::from_secs(10), "it took {took:?}");
    for (sql, sum) in &before {
        assert_eq!(
            texts(&mut root, sql).await,
            [sum.as_str()],
            "changed: {sql}"
        );
    }
    let old = "select count(*)::text from stats.story_stats_daily where trusted_reads = 0";
    assert_eq!(texts(&mut root, old).await, ["6000"]);
    assert!(db.migrate().await.is_empty(), "a second run does nothing");

    // The program of before goes on counting.
    let mut app = db.connect("vocuc_app").await;
    let count = format!(
        "insert into stats.story_stats_daily (story_id, day, reads)
             values ('{first}', '2027-01-15', 1)
         on conflict (story_id, day) do update
         set reads = stats.story_stats_daily.reads + excluded.reads"
    );
    run(&mut app, &count).await;
    run(&mut app, &count).await;
    let reads = "select reads::text from stats.story_stats_daily where day = '2027-01-15'";
    assert_eq!(texts(&mut app, reads).await, ["2"]);
    drop((root, app));
    db.drop().await;
}

#[tokio::test]
async fn columns_and_indexes() {
    let db = ProductionDb::new().await;
    let mut conn = db.connect("vocuc_app").await;
    let mut problems = Vec::new();
    for (table, columns) in TABLES {
        let there = texts(
            &mut conn,
            &format!(
                "select attname || ' ' || case format_type(atttypid, atttypmod)
                     when 'timestamp with time zone' then 'timestamptz'
                     when 'double precision' then 'float8'
                     else format_type(atttypid, atttypmod) end
                     || case when attnotnull then '' else '?' end
                     || case when atthasdef then '=' else '' end
                 from pg_attribute
                 where attrelid = '{table}'::regclass and attnum > 0 and not attisdropped"
            ),
        )
        .await;
        for column in columns.split(',') {
            let wanted = column.split_whitespace().collect::<Vec<_>>().join(" ");
            // A default that the list does not name does no harm.
            let found = there.iter().any(|seen| {
                *seen == wanted || (!wanted.ends_with('=') && *seen == format!("{wanted}="))
            });
            if !found {
                problems.push(format!("{table}: {wanted}, it has {there:?}"));
            }
        }
        for right in ["select", "insert", "update", "delete"] {
            let sql = format!("select has_table_privilege('{table}', '{right}')::text");
            if texts(&mut conn, &sql).await != ["true"] {
                problems.push(format!("{table}: vocuc_app may not {right}"));
            }
        }
        // Who wrote, who reported, who claims: not for the role that only reads numbers.
        if ["community", "notify", "moderation"].contains(&table.split('.').next().unwrap()) {
            let sql = format!(
                "select has_any_column_privilege('vocuc_readonly', '{table}', 'select')::text"
            );
            if texts(&mut conn, &sql).await != ["false"] {
                problems.push(format!("{table}: vocuc_readonly may read it"));
            }
        }
    }
    for (table, columns, condition, unique) in INDEXES {
        let there = texts(
            &mut conn,
            &format!(
                "select pg_get_indexdef(indexrelid) from pg_index
                 where indrelid = '{table}'::regclass and indisvalid"
            ),
        )
        .await;
        let found = there.iter().any(|index| {
            let (index, filter) = index.split_once(" WHERE ").unwrap_or((index, ""));
            index.ends_with(columns)
                && filter.is_empty() == condition.is_empty()
                && condition.iter().all(|word| filter.contains(word))
                && (!unique || index.starts_with("CREATE UNIQUE"))
        });
        if !found {
            problems.push(format!(
                "{table}: index {columns} {condition:?}, it has {there:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    drop(conn);
    db.drop().await;
}

#[tokio::test]
async fn right_rows_are_kept_and_wrong_ones_refused() {
    let db = ProductionDb::new().await;
    let mut conn = db.connect("vocuc_app").await;
    run(
        &mut conn,
        "select stats.ensure_read_partitions('2027-01-15')",
    )
    .await;
    for rule in RULES {
        let mut rows = 0;
        for change in [&[][..]].iter().chain(rule.good) {
            run(&mut conn, &insert(rule, change)).await;
            rows += 1;
        }
        for (code, change) in rule.bad {
            refused(&mut conn, code, &insert(rule, change)).await;
        }
        // Every column that must have a value refuses null.
        let sql = format!(
            "select attname::text from pg_attribute where attrelid = '{}'::regclass
                 and attnum > 0 and attnotnull and not attisdropped",
            rule.table
        );
        for name in texts(&mut conn, &sql).await {
            let sql = insert(rule, &[(name.as_str(), "null")]);
            let e = sqlx::raw_sql(&sql).execute(&mut conn).await;
            let e = e.expect_err("null must be refused");
            let code = e.as_database_error().and_then(|d| d.code());
            let partition = rule.table == "stats.prefix_reads" && name == "day";
            let wanted = if partition { CHECK } else { "23502" };
            assert_eq!(code.as_deref(), Some(wanted), "{sql}: {e}");
        }
        let sql = format!("select count(*)::text from {}", rule.table);
        assert_eq!(texts(&mut conn, &sql).await, [rows.to_string()]);
    }
    drop(conn);
    db.drop().await;
}
