//! 100% environment-based configuration: loaded once, fails fast with
//! every problem listed, values never printed (SECURITY §7).

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Serve,
    Worker,
    Cli,
}

pub struct Secret<T>(T);

impl<T: Clone> Clone for Secret<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Secret<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[derive(Debug)]
pub struct Config {
    pub mode: Mode,
    pub bind: SocketAddr,
    pub database_url: Secret<String>,
    pub database_migrator_url: Option<Secret<String>>,
    pub db_pool_size: u32,
    pub public_origin: Url,
    pub trusted_proxy: Option<IpAddr>,
    pub revalidate_url: Option<Url>,
    pub revalidate_secret: Option<Secret<String>>,
    pub warm_base_url: Option<Url>,
    pub stats_flush_secs: u64,
    pub log_level: String,
    pub swagger_ui: bool,
    pub smtp_url: Option<Secret<String>>,
    pub mail_from: Option<String>,
    pub telegram_token: Option<Secret<String>>,
    pub telegram_chat: Option<String>,
    pub turnstile_secret: Option<Secret<String>>,
    pub media_dir: Option<PathBuf>,
    pub cookie_key: Option<Secret<[u8; 32]>>,
    pub mfa_key: Option<Secret<[u8; 32]>>,
    pub heartbeat_url: Option<Secret<Url>>,
    pub state_dir: Option<PathBuf>,
}

#[derive(Debug)]
pub struct ConfigError {
    pub problems: Vec<String>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid configuration: {}", self.problems.join("; "))
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub const VARIABLES: [&str; 23] = [
        "VOCUC_MODE",
        "VOCUC_BIND",
        "VOCUC_DATABASE_URL",
        "VOCUC_DATABASE_MIGRATOR_URL",
        "VOCUC_DB_POOL",
        "VOCUC_PUBLIC_ORIGIN",
        "VOCUC_TRUSTED_PROXY",
        "VOCUC_REVALIDATE_URL",
        "VOCUC_REVALIDATE_SECRET",
        "VOCUC_WARM_BASE_URL",
        "VOCUC_STATS_FLUSH_SECS",
        "VOCUC_LOG_LEVEL",
        "VOCUC_SWAGGER_UI",
        "VOCUC_SMTP_URL",
        "VOCUC_MAIL_FROM",
        "VOCUC_TELEGRAM_TOKEN",
        "VOCUC_TELEGRAM_CHAT",
        "VOCUC_TURNSTILE_SECRET",
        "VOCUC_MEDIA_DIR",
        "VOCUC_COOKIE_KEY",
        "VOCUC_MFA_KEY",
        "VOCUC_HEARTBEAT_URL",
        "VOCUC_STATE_DIR",
    ];

    /// # Errors
    /// Lists every missing/invalid variable; values are never printed.
    pub fn from_env() -> Result<Self, ConfigError> {
        let map: HashMap<String, String> = Self::VARIABLES
            .iter()
            .filter_map(|name| std::env::var(name).ok().map(|v| ((*name).to_owned(), v)))
            .collect();
        Self::from_map_with_pairs(&map)
    }

    /// `from_map`, plus the groups of settings that belong together: all or
    /// none (PL-01, issue #268). A problem names the missing variable only.
    fn from_map_with_pairs(map: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let set = |name: &str| map.get(name).is_some_and(|v| !v.is_empty());
        let mut problems = Vec::new();
        for group in [
            &[
                "VOCUC_REVALIDATE_URL",
                "VOCUC_REVALIDATE_SECRET",
                "VOCUC_WARM_BASE_URL",
            ][..],
            &["VOCUC_SMTP_URL", "VOCUC_MAIL_FROM"][..],
            &["VOCUC_TELEGRAM_TOKEN", "VOCUC_TELEGRAM_CHAT"][..],
        ] {
            if group.iter().any(|name| set(name)) {
                for name in group.iter().filter(|name| !set(name)) {
                    problems.push(format!("{name}: is required with the rest of its group"));
                }
            }
        }
        match Self::from_map(map) {
            Ok(config) if problems.is_empty() => Ok(config),
            Ok(_) => Err(ConfigError { problems }),
            Err(mut error) => {
                error.problems.extend(problems);
                Err(error)
            }
        }
    }

    /// # Errors
    /// Lists every missing/invalid variable; values are never printed.
    pub fn from_map(map: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let get = |name: &str| -> Option<&str> {
            map.get(name).map(String::as_str).filter(|v| !v.is_empty())
        };
        let mut problems: Vec<String> = Vec::new();
        let mut problem = |name: &str, what: &str| {
            problems.push(format!("{name}: {what}"));
        };

        let mode = parse_mode(get("VOCUC_MODE"), &mut problem);

        let bind = parse_bind(get("VOCUC_BIND"), &mut problem);

        let database_url = if let Some(v) = get("VOCUC_DATABASE_URL") {
            Secret::new(v.to_owned())
        } else {
            problem("VOCUC_DATABASE_URL", "is required");
            Secret::new(String::new())
        };
        let database_migrator_url =
            get("VOCUC_DATABASE_MIGRATOR_URL").map(|v| Secret::new(v.to_owned()));

        let default_pool = match mode {
            Mode::Worker => 4,
            Mode::Serve | Mode::Cli => 10,
        };
        let db_pool_size = parse_int_at_least_1(
            get("VOCUC_DB_POOL"),
            "VOCUC_DB_POOL",
            default_pool,
            &mut problem,
        );

        let public_origin = parse_public_origin(get("VOCUC_PUBLIC_ORIGIN"), &mut problem);

        let trusted_proxy = match get("VOCUC_TRUSTED_PROXY") {
            None => None,
            Some(v) => v.parse::<IpAddr>().map_or_else(
                |_| {
                    problem("VOCUC_TRUSTED_PROXY", "must be an IP address");
                    None
                },
                Some,
            ),
        };

        let revalidate_url = parse_service_url(
            get("VOCUC_REVALIDATE_URL"),
            "VOCUC_REVALIDATE_URL",
            &mut problem,
        );
        let revalidate_secret = get("VOCUC_REVALIDATE_SECRET").map(|v| Secret::new(v.to_owned()));
        let warm_base_url = parse_service_url(
            get("VOCUC_WARM_BASE_URL"),
            "VOCUC_WARM_BASE_URL",
            &mut problem,
        );

        let stats_flush_secs = parse_int_at_least_1(
            get("VOCUC_STATS_FLUSH_SECS"),
            "VOCUC_STATS_FLUSH_SECS",
            60_u64,
            &mut problem,
        );

        let log_level = parse_log_level(get("VOCUC_LOG_LEVEL"), &mut problem);

        let swagger_ui = match get("VOCUC_SWAGGER_UI") {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => {
                problem("VOCUC_SWAGGER_UI", "must be true|false");
                false
            }
        };

        let release = parse_release_settings(&get, &mut problem);

        if problems.is_empty() {
            Ok(Self {
                mode,
                bind,
                database_url,
                database_migrator_url,
                db_pool_size,
                public_origin,
                trusted_proxy,
                revalidate_url,
                revalidate_secret,
                warm_base_url,
                stats_flush_secs,
                log_level,
                swagger_ui,
                smtp_url: release.smtp_url,
                mail_from: release.mail_from,
                telegram_token: release.telegram_token,
                telegram_chat: release.telegram_chat,
                turnstile_secret: release.turnstile_secret,
                media_dir: release.media_dir,
                cookie_key: release.cookie_key,
                mfa_key: release.mfa_key,
                heartbeat_url: release.heartbeat_url,
                state_dir: release.state_dir,
            })
        } else {
            Err(ConfigError { problems })
        }
    }
}

/// `EnvFilter` takes an unknown word such as `warning` for a module name and then logs
/// nothing else, so every part without `=` must be a level, and one is required.
fn valid_log_level(value: &str) -> bool {
    const LEVELS: [&str; 6] = ["error", "warn", "info", "debug", "trace", "off"];
    let mut plain = value
        .split(',')
        .filter(|part| !part.contains('='))
        .peekable();
    plain.peek().is_some()
        && plain.all(|part| LEVELS.iter().any(|level| part.eq_ignore_ascii_case(level)))
        && tracing_subscriber::EnvFilter::try_new(value).is_ok()
}

fn parse_log_level(value: Option<&str>, problem: &mut impl FnMut(&str, &str)) -> String {
    let level = value.unwrap_or("info");
    if !valid_log_level(level) {
        problem(
            "VOCUC_LOG_LEVEL",
            "must hold a level (error|warn|info|debug|trace|off) and may add target=level parts",
        );
    }
    level.to_owned()
}

fn parse_int_at_least_1<T>(
    value: Option<&str>,
    name: &str,
    default: T,
    problem: &mut impl FnMut(&str, &str),
) -> T
where
    T: std::str::FromStr + PartialOrd + From<u8>,
{
    match value {
        None => default,
        Some(v) => match v.parse::<T>() {
            Ok(n) if n >= T::from(1) => n,
            _ => {
                problem(name, "must be an integer >= 1");
                default
            }
        },
    }
}

fn parse_origin(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    let http = matches!(url.scheme(), "http" | "https");
    let clean = url.username().is_empty()
        && url.password().is_none()
        && (url.path().is_empty() || url.path() == "/")
        && url.query().is_none()
        && url.fragment().is_none()
        && url.host().is_some();
    (http && clean).then_some(url)
}

fn parse_service_url(
    value: Option<&str>,
    name: &str,
    problem: &mut impl FnMut(&str, &str),
) -> Option<Url> {
    let v = value?;
    match Url::parse(v) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.host().is_some() => Some(url),
        _ => {
            problem(name, "must be an absolute http(s) URL");
            None
        }
    }
}

fn parse_mode(value: Option<&str>, problem: &mut impl FnMut(&str, &str)) -> Mode {
    match value {
        None | Some("serve") => Mode::Serve,
        Some("worker") => Mode::Worker,
        Some("cli") => Mode::Cli,
        Some(_) => {
            problem("VOCUC_MODE", "must be serve|worker|cli");
            Mode::Serve
        }
    }
}

fn parse_bind(value: Option<&str>, problem: &mut impl FnMut(&str, &str)) -> SocketAddr {
    let default: SocketAddr = "0.0.0.0:8080".parse().expect("static default");
    match value {
        None => default,
        Some(v) => v.parse().unwrap_or_else(|_| {
            problem("VOCUC_BIND", "must be a socket address");
            default
        }),
    }
}

fn parse_public_origin(value: Option<&str>, problem: &mut impl FnMut(&str, &str)) -> Url {
    let default = Url::parse("http://localhost").expect("static default");
    match value {
        None => {
            problem("VOCUC_PUBLIC_ORIGIN", "is required");
            default
        }
        Some(v) => parse_origin(v).unwrap_or_else(|| {
            problem(
                "VOCUC_PUBLIC_ORIGIN",
                "must be an absolute http(s) origin without user info, path, query or fragment",
            );
            default
        }),
    }
}

/// The Release 1 settings (PL-01), all optional at this stage.
struct ReleaseSettings {
    smtp_url: Option<Secret<String>>,
    mail_from: Option<String>,
    telegram_token: Option<Secret<String>>,
    telegram_chat: Option<String>,
    turnstile_secret: Option<Secret<String>>,
    media_dir: Option<PathBuf>,
    cookie_key: Option<Secret<[u8; 32]>>,
    mfa_key: Option<Secret<[u8; 32]>>,
    heartbeat_url: Option<Secret<Url>>,
    state_dir: Option<PathBuf>,
}

fn parse_release_settings<'a>(
    get: &impl Fn(&str) -> Option<&'a str>,
    problem: &mut impl FnMut(&str, &str),
) -> ReleaseSettings {
    let smtp_url = match get("VOCUC_SMTP_URL") {
        None => None,
        Some(v) => match Url::parse(v) {
            Ok(url) if matches!(url.scheme(), "smtp" | "smtps") && url.host().is_some() => {
                Some(Secret::new(v.to_owned()))
            }
            _ => {
                problem("VOCUC_SMTP_URL", "must be an smtp(s) URL");
                None
            }
        },
    };
    let mail_from = match get("VOCUC_MAIL_FROM") {
        None => None,
        Some(v) if v.contains('@') => Some(v.to_owned()),
        Some(_) => {
            problem("VOCUC_MAIL_FROM", "must be a mail address");
            None
        }
    };
    let telegram_chat = match get("VOCUC_TELEGRAM_CHAT") {
        None => None,
        Some(v) if v.parse::<i64>().is_ok() => Some(v.to_owned()),
        Some(_) => {
            problem("VOCUC_TELEGRAM_CHAT", "must be a chat id number");
            None
        }
    };
    ReleaseSettings {
        smtp_url,
        mail_from,
        telegram_token: get("VOCUC_TELEGRAM_TOKEN").map(|v| Secret::new(v.to_owned())),
        telegram_chat,
        turnstile_secret: get("VOCUC_TURNSTILE_SECRET").map(|v| Secret::new(v.to_owned())),
        media_dir: get("VOCUC_MEDIA_DIR").map(PathBuf::from),
        cookie_key: parse_key(get("VOCUC_COOKIE_KEY"), "VOCUC_COOKIE_KEY", problem),
        mfa_key: parse_key(get("VOCUC_MFA_KEY"), "VOCUC_MFA_KEY", problem),
        heartbeat_url: parse_heartbeat_url(get("VOCUC_HEARTBEAT_URL"), problem),
        state_dir: parse_state_dir(get("VOCUC_STATE_DIR"), problem),
    }
}

/// The signal address of OP-02: `https`, or plain `http` only on this machine
/// (tests). It is a secret; an error names the variable, never the value.
fn parse_heartbeat_url(
    value: Option<&str>,
    problem: &mut impl FnMut(&str, &str),
) -> Option<Secret<Url>> {
    let value = value?;
    let parsed = Url::parse(value).ok().filter(|url| {
        let local = matches!(
            url.host_str(),
            Some("127.0.0.1" | "::1" | "[::1]" | "localhost")
        );
        url.host().is_some() && (url.scheme() == "https" || (url.scheme() == "http" && local))
    });
    if parsed.is_none() {
        problem(
            "VOCUC_HEARTBEAT_URL",
            "must be an https URL, or an http URL on this machine",
        );
    }
    parsed.map(Secret::new)
}

fn parse_state_dir(value: Option<&str>, problem: &mut impl FnMut(&str, &str)) -> Option<PathBuf> {
    let path = PathBuf::from(value?);
    if path.is_absolute() {
        Some(path)
    } else {
        problem("VOCUC_STATE_DIR", "must be an absolute path");
        None
    }
}

/// A 32-byte key written as 64 hexadecimal digits; the value is never printed.
fn parse_key(
    value: Option<&str>,
    name: &str,
    problem: &mut impl FnMut(&str, &str),
) -> Option<Secret<[u8; 32]>> {
    let value = value?;
    let digits: Vec<u8> = value.bytes().collect();
    let mut key = [0_u8; 32];
    let valid = digits.len() == 64
        && digits
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .all(|(index, pair)| {
                let (Some(high), Some(low)) = (hex_digit(pair[0]), hex_digit(pair[1])) else {
                    return false;
                };
                key[index] = high * 16 + low;
                true
            });
    if valid {
        Some(Secret::new(key))
    } else {
        problem(name, "must be 64 hexadecimal digits (32 bytes)");
        None
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        let mut map: HashMap<String, String> = [
            (
                "VOCUC_DATABASE_URL",
                "postgres://app:pw@127.0.0.1:5432/vocuc",
            ),
            ("VOCUC_PUBLIC_ORIGIN", "https://example.com"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        for (k, v) in pairs {
            map.insert((*k).to_owned(), (*v).to_owned());
        }
        map
    }

    #[test]
    fn release_settings_are_optional_and_read() {
        let config = Config::from_map(&map(&[])).unwrap();
        assert!(config.smtp_url.is_none());
        assert!(config.mail_from.is_none());
        assert!(config.telegram_token.is_none());
        assert!(config.telegram_chat.is_none());
        assert!(config.turnstile_secret.is_none());
        assert!(config.media_dir.is_none());
        assert!(config.cookie_key.is_none());
        assert!(config.mfa_key.is_none());

        let config = Config::from_map(&map(&[
            ("VOCUC_SMTP_URL", "smtps://user:pw@mail.example:465"),
            ("VOCUC_MAIL_FROM", "from@mail.example"),
            ("VOCUC_TELEGRAM_TOKEN", "123:token"),
            ("VOCUC_TELEGRAM_CHAT", "-10042"),
            ("VOCUC_TURNSTILE_SECRET", "turnstile-value"),
            ("VOCUC_MEDIA_DIR", "/var/lib/vocuc/media"),
        ]))
        .unwrap();
        assert_eq!(
            config.smtp_url.as_ref().unwrap().expose(),
            "smtps://user:pw@mail.example:465"
        );
        assert_eq!(config.mail_from.as_deref(), Some("from@mail.example"));
        assert_eq!(
            config.telegram_token.as_ref().unwrap().expose(),
            "123:token"
        );
        assert_eq!(config.telegram_chat.as_deref(), Some("-10042"));
        assert_eq!(
            config.turnstile_secret.as_ref().unwrap().expose(),
            "turnstile-value"
        );
        assert_eq!(
            config.media_dir.as_deref(),
            Some(std::path::Path::new("/var/lib/vocuc/media"))
        );
        let shown = format!("{config:?}");
        for secret in ["smtps://", "123:token", "turnstile-value"] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
    }

    #[test]
    fn bad_release_settings_name_the_variable() {
        for (name, value) in [
            ("VOCUC_SMTP_URL", "https://mail.example"),
            ("VOCUC_SMTP_URL", "not a url"),
            ("VOCUC_MAIL_FROM", "no-at-sign"),
            ("VOCUC_TELEGRAM_CHAT", "chat-name"),
        ] {
            let error = Config::from_map(&map(&[(name, value)])).unwrap_err();
            assert_eq!(error.problems.len(), 1, "{name}={value}");
            assert!(error.problems[0].starts_with(&format!("{name}: ")));
            assert!(!error.problems[0].contains(value));
        }
        // Plain smtp and a positive chat id are accepted.
        assert!(
            Config::from_map(&map(&[
                ("VOCUC_SMTP_URL", "smtp://mail.example:25"),
                ("VOCUC_TELEGRAM_CHAT", "42"),
            ]))
            .is_ok()
        );
    }

    #[test]
    fn keys_are_32_bytes_in_hexadecimal() {
        let key = "00112233445566778899aAbBcCdDeEfF00112233445566778899aabbccddeeff";
        let config =
            Config::from_map(&map(&[("VOCUC_COOKIE_KEY", key), ("VOCUC_MFA_KEY", key)])).unwrap();
        let bytes = config.cookie_key.as_ref().unwrap().expose();
        assert_eq!(bytes[0], 0x00);
        assert_eq!(bytes[1], 0x11);
        assert_eq!(bytes[10], 0xaa);
        assert_eq!(bytes[15], 0xff);
        assert_eq!(bytes[31], 0xff);
        assert_eq!(config.mfa_key.as_ref().unwrap().expose(), bytes);
        let shown = format!("{config:?}");
        assert!(!shown.contains(key));
        assert!(!shown.contains("17, 34"));

        for bad in [
            "",
            "00",
            &"0".repeat(63),
            &"0".repeat(65),
            &"g".repeat(64),
            &"0g".repeat(32),
        ] {
            if bad.is_empty() {
                // Empty means unset.
                assert!(Config::from_map(&map(&[("VOCUC_COOKIE_KEY", bad)])).is_ok());
                continue;
            }
            let error = Config::from_map(&map(&[("VOCUC_COOKIE_KEY", bad)])).unwrap_err();
            assert_eq!(error.problems.len(), 1, "{bad}");
            assert!(error.problems[0].starts_with("VOCUC_COOKIE_KEY: "));
        }
    }

    #[test]
    fn pairs_are_all_or_none() {
        // None of a group, and every whole group, are fine.
        assert!(Config::from_map_with_pairs(&map(&[])).is_ok());
        assert!(
            Config::from_map_with_pairs(&map(&[
                ("VOCUC_REVALIDATE_URL", "http://web:3000/api/revalidate"),
                ("VOCUC_REVALIDATE_SECRET", "secret"),
                ("VOCUC_WARM_BASE_URL", "http://web:3000"),
                ("VOCUC_SMTP_URL", "smtps://mail.example:465"),
                ("VOCUC_MAIL_FROM", "from@mail.example"),
                ("VOCUC_TELEGRAM_TOKEN", "123:token"),
                ("VOCUC_TELEGRAM_CHAT", "-10042"),
            ]))
            .is_ok()
        );
        // Half a group names every missing half, and no value.
        let error = Config::from_map_with_pairs(&map(&[(
            "VOCUC_REVALIDATE_URL",
            "http://web:3000/api/revalidate",
        )]))
        .unwrap_err();
        assert_eq!(error.problems.len(), 2);
        assert!(error.problems[0].starts_with("VOCUC_REVALIDATE_SECRET: "));
        assert!(error.problems[1].starts_with("VOCUC_WARM_BASE_URL: "));
        for (set, missing) in [
            (
                ("VOCUC_SMTP_URL", "smtps://mail.example:465"),
                "VOCUC_MAIL_FROM",
            ),
            (("VOCUC_MAIL_FROM", "from@mail.example"), "VOCUC_SMTP_URL"),
            (("VOCUC_TELEGRAM_TOKEN", "123:token"), "VOCUC_TELEGRAM_CHAT"),
            (("VOCUC_TELEGRAM_CHAT", "-10042"), "VOCUC_TELEGRAM_TOKEN"),
        ] {
            let error = Config::from_map_with_pairs(&map(&[set])).unwrap_err();
            assert_eq!(error.problems.len(), 1, "{set:?}");
            assert!(error.problems[0].starts_with(&format!("{missing}: ")));
            assert!(!error.problems[0].contains(set.1));
        }
        // An empty value counts as unset, on either side.
        assert!(
            Config::from_map_with_pairs(&map(&[("VOCUC_SMTP_URL", ""), ("VOCUC_MAIL_FROM", ""),]))
                .is_ok()
        );
        let error = Config::from_map_with_pairs(&map(&[
            ("VOCUC_SMTP_URL", "smtps://mail.example:465"),
            ("VOCUC_MAIL_FROM", ""),
        ]))
        .unwrap_err();
        assert_eq!(error.problems.len(), 1);
        // Pair problems join the other problems instead of replacing them.
        let mut bad = map(&[("VOCUC_SMTP_URL", "smtps://mail.example:465")]);
        bad.insert("VOCUC_PUBLIC_ORIGIN".to_owned(), "not a url".to_owned());
        let error = Config::from_map_with_pairs(&bad).unwrap_err();
        assert_eq!(error.problems.len(), 2);
        assert!(
            error
                .problems
                .iter()
                .any(|p| p.starts_with("VOCUC_MAIL_FROM: "))
        );
        assert!(
            error
                .problems
                .iter()
                .any(|p| p.starts_with("VOCUC_PUBLIC_ORIGIN: "))
        );
    }

    #[test]
    fn hex_digits_cover_every_range() {
        assert_eq!(hex_digit(b'0'), Some(0));
        assert_eq!(hex_digit(b'9'), Some(9));
        assert_eq!(hex_digit(b'a'), Some(10));
        assert_eq!(hex_digit(b'f'), Some(15));
        assert_eq!(hex_digit(b'A'), Some(10));
        assert_eq!(hex_digit(b'F'), Some(15));
        assert_eq!(hex_digit(b'g'), None);
        assert_eq!(hex_digit(b'G'), None);
        assert_eq!(hex_digit(b'/'), None);
        assert_eq!(hex_digit(b':'), None);
        assert_eq!(hex_digit(b'`'), None);
        assert_eq!(hex_digit(b'@'), None);
    }
}
