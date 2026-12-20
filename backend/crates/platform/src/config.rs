//! Configuration from environment variables. VERIFY BRANCH ONLY.

use std::collections::HashMap;
use std::fmt;
use std::net::{IpAddr, SocketAddr};

use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Serve,
    Worker,
    Cli,
}

#[derive(Clone)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(v: T) -> Self {
        Self(v)
    }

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

#[derive(Debug, Clone)]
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

struct Reader<'a> {
    map: &'a HashMap<String, String>,
    problems: Vec<String>,
}

impl<'a> Reader<'a> {
    fn get(&self, k: &str) -> Option<&'a str> {
        self.map
            .get(k)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    fn bad(&mut self, k: &str, why: &str) {
        self.problems.push(format!("{k}: {why}"));
    }

    fn parse<T: std::str::FromStr>(&mut self, k: &str, why: &str) -> Option<T> {
        let v = self.get(k)?;
        if let Ok(x) = v.parse::<T>() {
            Some(x)
        } else {
            self.bad(k, why);
            None
        }
    }

    fn required(&mut self, k: &str) -> Option<String> {
        let v = self.get(k).map(str::to_owned);
        if v.is_none() {
            self.bad(k, "is required");
        }
        v
    }

    fn http_url(&mut self, k: &str, origin_only: bool) -> Option<Url> {
        let v = self.get(k)?;
        let ok = Url::parse(v).ok().filter(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && (!origin_only
                    || (u.username().is_empty()
                        && u.password().is_none()
                        && u.path() == "/"
                        && u.query().is_none()
                        && u.fragment().is_none()))
        });
        if ok.is_none() {
            self.bad(
                k,
                if origin_only {
                    "must be an http(s) origin"
                } else {
                    "must be an http(s) URL"
                },
            );
        }
        ok
    }

    fn positive<T: std::str::FromStr + PartialOrd + From<u8>>(&mut self, k: &str) -> Option<T> {
        let v = self.parse::<T>(k, "must be a whole number >= 1")?;
        if v < T::from(1) {
            self.bad(k, "must be a whole number >= 1");
            return None;
        }
        Some(v)
    }
}

impl Config {
    pub const VARIABLES: &'static [&'static str] = &[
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
    ];

    pub fn from_env() -> Result<Config, ConfigError> {
        let map: HashMap<String, String> = std::env::vars().collect();
        Self::from_map(&map)
    }

    pub fn from_map(map: &HashMap<String, String>) -> Result<Config, ConfigError> {
        let mut r = Reader {
            map,
            problems: Vec::new(),
        };
        let mode = match r.get("VOCUC_MODE") {
            None | Some("serve") => Mode::Serve,
            Some("worker") => Mode::Worker,
            Some("cli") => Mode::Cli,
            Some(_) => {
                r.bad("VOCUC_MODE", "must be serve, worker or cli");
                Mode::Serve
            }
        };
        let bind = r.parse::<SocketAddr>("VOCUC_BIND", "must be ip:port");
        let database_url = r.required("VOCUC_DATABASE_URL");
        let database_migrator_url = r
            .get("VOCUC_DATABASE_MIGRATOR_URL")
            .map(|s| Secret::new(s.to_owned()));
        let db_pool_size = r.positive::<u32>("VOCUC_DB_POOL");
        let public_origin = if r.get("VOCUC_PUBLIC_ORIGIN").is_some() {
            r.http_url("VOCUC_PUBLIC_ORIGIN", true)
        } else {
            r.bad("VOCUC_PUBLIC_ORIGIN", "is required");
            None
        };
        let trusted_proxy = r.parse::<IpAddr>("VOCUC_TRUSTED_PROXY", "must be an IP address");
        let revalidate_url = r.http_url("VOCUC_REVALIDATE_URL", false);
        let revalidate_secret = r
            .get("VOCUC_REVALIDATE_SECRET")
            .map(|s| Secret::new(s.to_owned()));
        let warm_base_url = r.http_url("VOCUC_WARM_BASE_URL", false);
        let stats_flush_secs = r.positive::<u64>("VOCUC_STATS_FLUSH_SECS");
        let log_level = r.get("VOCUC_LOG_LEVEL").unwrap_or("info").to_owned();
        let swagger_ui = match r.get("VOCUC_SWAGGER_UI") {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => {
                r.bad("VOCUC_SWAGGER_UI", "must be true or false");
                false
            }
        };
        if !r.problems.is_empty() {
            return Err(ConfigError {
                problems: r.problems,
            });
        }
        let default_pool = if mode == Mode::Worker { 4 } else { 10 };
        Ok(Config {
            mode,
            bind: bind.unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 8080))),
            database_url: Secret::new(database_url.unwrap_or_default()),
            database_migrator_url,
            db_pool_size: db_pool_size.unwrap_or(default_pool),
            public_origin: public_origin.expect("checked above"),
            trusted_proxy,
            revalidate_url,
            revalidate_secret,
            warm_base_url,
            stats_flush_secs: stats_flush_secs.unwrap_or(60),
            log_level,
            swagger_ui,
        })
    }
}
