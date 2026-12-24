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
    pub const VARIABLES: [&str; 21] = [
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
    ];

    /// # Errors
    /// Lists every missing/invalid variable; values are never printed.
    pub fn from_env() -> Result<Self, ConfigError> {
        let map: HashMap<String, String> = Self::VARIABLES
            .iter()
            .filter_map(|name| std::env::var(name).ok().map(|v| ((*name).to_owned(), v)))
            .collect();
        let config = Self::from_map(&map)?;
        config.check_groups()?;
        Ok(config)
    }

    /// Settings that only work together: all or none.
    fn check_groups(&self) -> Result<(), ConfigError> {
        let groups: [&[(&str, bool)]; 3] = [
            &[
                ("VOCUC_REVALIDATE_URL", self.revalidate_url.is_some()),
                ("VOCUC_REVALIDATE_SECRET", self.revalidate_secret.is_some()),
                ("VOCUC_WARM_BASE_URL", self.warm_base_url.is_some()),
            ],
            &[
                ("VOCUC_SMTP_URL", self.smtp_url.is_some()),
                ("VOCUC_MAIL_FROM", self.mail_from.is_some()),
            ],
            &[
                ("VOCUC_TELEGRAM_TOKEN", self.telegram_token.is_some()),
                ("VOCUC_TELEGRAM_CHAT", self.telegram_chat.is_some()),
            ],
        ];
        let problems: Vec<String> = groups
            .iter()
            .filter(|group| group.iter().any(|(_, set)| *set))
            .flat_map(|group| group.iter().filter(|(_, set)| !set))
            .map(|(name, _)| format!("{name}: is required by the settings that belong to it"))
            .collect();
        if problems.is_empty() {
            Ok(())
        } else {
            Err(ConfigError { problems })
        }
    }

    /// Settings Release 1 needs that are not set, for `vocuc check --release`.
    #[must_use]
    pub fn missing_for_release(&self) -> Vec<&'static str> {
        [
            ("VOCUC_SMTP_URL", self.smtp_url.is_none()),
            ("VOCUC_MAIL_FROM", self.mail_from.is_none()),
            ("VOCUC_TURNSTILE_SECRET", self.turnstile_secret.is_none()),
            ("VOCUC_MEDIA_DIR", self.media_dir.is_none()),
            ("VOCUC_COOKIE_KEY", self.cookie_key.is_none()),
            ("VOCUC_MFA_KEY", self.mfa_key.is_none()),
        ]
        .into_iter()
        .filter_map(|(name, missing)| missing.then_some(name))
        .collect()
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

        let mode = match get("VOCUC_MODE") {
            None | Some("serve") => Mode::Serve,
            Some("worker") => Mode::Worker,
            Some("cli") => Mode::Cli,
            Some(_) => {
                problem("VOCUC_MODE", "must be serve|worker|cli");
                Mode::Serve
            }
        };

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

        let swagger_ui = parse_swagger_ui(get("VOCUC_SWAGGER_UI"), &mut problem);

        let secret = |name: &str| get(name).map(|v| Secret::new(v.to_owned()));
        let cookie_key = parse_key(get("VOCUC_COOKIE_KEY"), "VOCUC_COOKIE_KEY", &mut problem);
        let mfa_key = parse_key(get("VOCUC_MFA_KEY"), "VOCUC_MFA_KEY", &mut problem);

        if problems.is_empty() {
            Ok(Self {
                smtp_url: secret("VOCUC_SMTP_URL"),
                mail_from: get("VOCUC_MAIL_FROM").map(str::to_owned),
                telegram_token: secret("VOCUC_TELEGRAM_TOKEN"),
                telegram_chat: get("VOCUC_TELEGRAM_CHAT").map(str::to_owned),
                turnstile_secret: secret("VOCUC_TURNSTILE_SECRET"),
                media_dir: get("VOCUC_MEDIA_DIR").map(PathBuf::from),
                cookie_key,
                mfa_key,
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
            })
        } else {
            Err(ConfigError { problems })
        }
    }
}

fn parse_swagger_ui(value: Option<&str>, problem: &mut impl FnMut(&str, &str)) -> bool {
    if !matches!(value, None | Some("true" | "false")) {
        problem("VOCUC_SWAGGER_UI", "must be true|false");
    }
    value == Some("true")
}

/// 32 bytes, written as 64 hexadecimal digits.
fn parse_key(
    value: Option<&str>,
    name: &str,
    problem: &mut impl FnMut(&str, &str),
) -> Option<Secret<[u8; 32]>> {
    let text = value?;
    let digits: Option<Vec<u8>> = text
        .chars()
        .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect();
    let mut key = [0_u8; 32];
    match digits {
        Some(digits) if digits.len() == 64 => {
            let (pairs, _) = digits.as_chunks::<2>();
            for (byte, [high, low]) in key.iter_mut().zip(pairs) {
                *byte = high << 4 | low;
            }
            Some(Secret::new(key))
        }
        _ => {
            problem(name, "must be 64 hexadecimal digits (32 bytes)");
            None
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
