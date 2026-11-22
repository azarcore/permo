//! Server configuration: a TOML file, every field overridable by an
//! environment variable `PERMO_<FIELD_UPPER>`.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::str::FromStr;

use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    // No `#[from]`: the message already includes the cause, so error
    // chains do not print it twice.
    #[error("cannot read the configuration file: {0}")]
    Io(std::io::Error),
    /// Malformed TOML, a wrong type or an unknown key.
    #[error("invalid configuration file: {0}")]
    Toml(toml::de::Error),
    /// An override variable does not parse (its value is not echoed).
    #[error("environment variable {var} is not a valid {expected}")]
    Env { var: String, expected: &'static str },
    #[error("missing configuration value {0}")]
    Missing(&'static str),
    #[error("invalid configuration value {field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// Listen address (default `127.0.0.1:8480`).
    pub bind: SocketAddr,
    /// PostgreSQL URL (required). Not printed by `Debug`: it may hold a
    /// password.
    pub database_url: String,
    /// Seconds between site ticks (default 30).
    pub tick_interval_secs: u64,
    /// Per-request timeout in seconds (default 10).
    pub request_timeout_secs: u64,
    /// Bound of each site's command channel (default 256).
    pub site_channel_capacity: usize,
    /// Largest accepted request body (default 1 MiB).
    pub max_body_bytes: usize,
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerConfig")
            .field("bind", &self.bind)
            .field("database_url", &"<redacted>")
            .field("tick_interval_secs", &self.tick_interval_secs)
            .field("request_timeout_secs", &self.request_timeout_secs)
            .field("site_channel_capacity", &self.site_channel_capacity)
            .field("max_body_bytes", &self.max_body_bytes)
            .finish()
    }
}

/// The file as written: every key optional, unknown keys rejected.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    bind: Option<SocketAddr>,
    database_url: Option<String>,
    tick_interval_secs: Option<u64>,
    request_timeout_secs: Option<u64>,
    site_channel_capacity: Option<usize>,
    max_body_bytes: Option<usize>,
}

/// Replaces `slot` with the parsed value of `env[var]`, if set.
fn env_override<T: FromStr>(
    slot: &mut Option<T>,
    env: &BTreeMap<String, String>,
    var: &'static str,
    expected: &'static str,
) -> Result<(), ConfigError> {
    if let Some(raw) = env.get(var) {
        let value = raw.trim().parse().map_err(|_| ConfigError::Env {
            var: var.to_string(),
            expected,
        })?;
        *slot = Some(value);
    }
    Ok(())
}

fn positive<T: PartialEq + Default>(value: T, field: &'static str) -> Result<T, ConfigError> {
    if value == T::default() {
        return Err(ConfigError::Invalid {
            field,
            reason: "must be greater than zero",
        });
    }
    Ok(value)
}

impl ServerConfig {
    /// Parses `toml` and applies the `PERMO_*` overrides found in `env`.
    pub fn from_toml(toml: &str, env: &BTreeMap<String, String>) -> Result<Self, ConfigError> {
        let mut file: FileConfig = toml::from_str(toml).map_err(ConfigError::Toml)?;
        env_override(&mut file.bind, env, "PERMO_BIND", "socket address")?;
        env_override(&mut file.database_url, env, "PERMO_DATABASE_URL", "URL")?;
        env_override(
            &mut file.tick_interval_secs,
            env,
            "PERMO_TICK_INTERVAL_SECS",
            "number of seconds",
        )?;
        env_override(
            &mut file.request_timeout_secs,
            env,
            "PERMO_REQUEST_TIMEOUT_SECS",
            "number of seconds",
        )?;
        env_override(
            &mut file.site_channel_capacity,
            env,
            "PERMO_SITE_CHANNEL_CAPACITY",
            "count",
        )?;
        env_override(
            &mut file.max_body_bytes,
            env,
            "PERMO_MAX_BODY_BYTES",
            "number of bytes",
        )?;
        let database_url = file
            .database_url
            .filter(|u| !u.trim().is_empty())
            .ok_or(ConfigError::Missing("database_url"))?;
        Ok(ServerConfig {
            bind: file
                .bind
                .unwrap_or(SocketAddr::from((Ipv4Addr::LOCALHOST, 8480))),
            database_url,
            tick_interval_secs: positive(
                file.tick_interval_secs.unwrap_or(30),
                "tick_interval_secs",
            )?,
            request_timeout_secs: positive(
                file.request_timeout_secs.unwrap_or(10),
                "request_timeout_secs",
            )?,
            site_channel_capacity: positive(
                file.site_channel_capacity.unwrap_or(256),
                "site_channel_capacity",
            )?,
            max_body_bytes: positive(file.max_body_bytes.unwrap_or(1024 * 1024), "max_body_bytes")?,
        })
    }

    /// Reads the file at `path` and applies the process's `PERMO_*`
    /// environment variables.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(ConfigError::Io)?;
        // `vars_os`: a non-UTF-8 variable elsewhere must not abort startup;
        // a non-UTF-8 `PERMO_*` value is an error, never silently ignored.
        let mut env = BTreeMap::new();
        for (key, value) in std::env::vars_os() {
            let Some(key) = key.to_str().filter(|k| k.starts_with("PERMO_")) else {
                continue;
            };
            let value = value.into_string().map_err(|_| ConfigError::Env {
                var: key.to_string(),
                expected: "UTF-8 string",
            })?;
            env.insert(key.to_string(), value);
        }
        Self::from_toml(&text, &env)
    }
}
