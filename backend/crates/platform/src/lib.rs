//! Minimal throwaway stub of `platform` for M0-30 verify branch (DO NOT MERGE).

use std::collections::HashMap;
use std::fmt;

use url::Url;

pub mod ports;

#[derive(Clone, PartialEq, Eq)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(value: T) -> Self {
        Self(value)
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
pub struct ConfigError {
    pub problems: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub revalidate_url: Option<Url>,
    pub revalidate_secret: Option<Secret<String>>,
    pub warm_base_url: Option<Url>,
}

impl Config {
    pub fn from_map(map: &HashMap<String, String>) -> Result<Self, ConfigError> {
        let opt_url = |key: &str| {
            map.get(key)
                .filter(|v| !v.is_empty())
                .map(|v| Url::parse(v).expect("valid test url"))
        };
        let revalidate_secret = map
            .get("VOCUC_REVALIDATE_SECRET")
            .filter(|v| !v.is_empty())
            .cloned()
            .map(Secret::new);
        Ok(Self {
            revalidate_url: opt_url("VOCUC_REVALIDATE_URL"),
            revalidate_secret,
            warm_base_url: opt_url("VOCUC_WARM_BASE_URL"),
        })
    }
}
