//! Application configuration — loaded exclusively from environment variables.
//!
//! Every field has either a documented default or is required (with a clear
//! error naming the missing variable). See `.env.example` at the repo root.

use std::env;

/// Error returned when required configuration is missing or malformed.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required environment variable: {0} (see .env.example)")]
    Missing(&'static str),
    #[error("invalid value for {0}: {1}")]
    Invalid(&'static str, String),
}

/// All runtime configuration. Construct via [`AppConfig::load`].
#[derive(Debug, Clone)]
pub struct AppConfig {
    // --- app ---
    pub api_host: String,
    pub api_port: u16,
    // --- database ---
    pub db_dialect: String,
    pub database_url: String,
    // --- auth ---
    pub jwt_access_secret: String,
    pub jwt_refresh_secret: String,
    pub jwt_access_ttl_minutes: i64,
    pub jwt_refresh_ttl_days: i64,
    // --- http ---
    pub cors_origins: Vec<String>,
    pub rate_limit_per_minute: u32,
    // --- ai gateway ---
    pub ai_provider: String,
    pub ai_base_url: String,
    pub ai_api_key: String,
    pub feature_ai_moderation: bool,
    // --- misc ---
    pub ip_hash_salt: String,
    /// Set the `Secure` cookie flag (true when APP_ENV=production).
    pub cookie_secure: bool,
}

fn env_str(key: &'static str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_string())
}

fn env_required(key: &'static str) -> Result<String, ConfigError> {
    env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or(ConfigError::Missing(key))
}

fn env_parse<T>(key: &'static str, default: T) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    match env::var(key) {
        Ok(v) => v
            .parse::<T>()
            .map_err(|e| ConfigError::Invalid(key, e.to_string())),
        Err(_) => Ok(default),
    }
}

fn env_bool(key: &'static str, default: bool) -> bool {
    env::var(key)
        .map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(default)
}

impl AppConfig {
    /// Load configuration from the environment.
    ///
    /// # Errors
    /// Returns [`ConfigError`] when a required variable is missing or a value
    /// cannot be parsed. Never panics.
    pub fn load() -> Result<Self, ConfigError> {
        let cors_raw = env_str("CORS_ORIGINS", "http://localhost:3000");
        Ok(Self {
            api_host: env_str("API_HOST", "0.0.0.0"),
            api_port: env_parse("API_PORT", 8080)?,
            db_dialect: env_str("DB_DIALECT", "postgres"),
            database_url: env_required("DATABASE_URL")?,
            jwt_access_secret: env_required("JWT_ACCESS_SECRET")?,
            jwt_refresh_secret: env_required("JWT_REFRESH_SECRET")?,
            jwt_access_ttl_minutes: env_parse("JWT_ACCESS_TTL_MINUTES", 15)?,
            jwt_refresh_ttl_days: env_parse("JWT_REFRESH_TTL_DAYS", 30)?,
            cors_origins: cors_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            rate_limit_per_minute: env_parse("RATE_LIMIT_PER_MINUTE", 120)?,
            ai_provider: env_str("AI_PROVIDER", "deepseek"),
            ai_base_url: env_str("AI_BASE_URL", ""),
            ai_api_key: env_str("AI_API_KEY", ""),
            feature_ai_moderation: env_bool("FEATURE_AI_MODERATION", true),
            ip_hash_salt: env_str("IP_HASH_SALT", "ttvc-view-salt"),
            cookie_secure: env_str("APP_ENV", "development") == "production",
        })
    }
}
