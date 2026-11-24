//! Server configuration: a TOML file, every field overridable by an
//! environment variable `PERMO_<FIELD_UPPER>`.

use std::collections::BTreeMap;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use serde::Deserialize;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    // No `#[from]`: the message already includes the cause, so error
    // chains do not print it twice.
    #[error("cannot read the configuration file: {0}")]
    Io(std::io::Error),
    /// Malformed TOML, a wrong type or an unknown key. Never carries the
    /// file's values (the database URL may hold a password).
    #[error("invalid configuration file: {0}")]
    Toml(TomlError),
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

/// A TOML error reduced to what is safe to print: the parser's message with
/// every quoted value removed, and where it is. The source snippet that
/// `toml::de::Error` prints (it may show a password) is never kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TomlError {
    pub message: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl fmt::Display for TomlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, " (line {line}, column {column})")?;
        }
        Ok(())
    }
}

/// Every key of the configuration file (they may be named in messages).
const KEYS: &[&str] = &[
    "bind",
    "database_url",
    "tick_interval_secs",
    "request_timeout_secs",
    "site_channel_capacity",
    "max_body_bytes",
    "shutdown_grace_secs",
    "max_concurrent_requests",
    "max_streams",
    "stream_reauth_secs",
    "web_root",
    "writer_max_connections",
    "listen_database_url",
];

impl TomlError {
    fn new(error: &toml::de::Error, text: &str) -> TomlError {
        let (line, column) = match error.span() {
            Some(span) => {
                let before = text.get(..span.start).unwrap_or(text);
                let line = before.matches('\n').count() + 1;
                let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
                (Some(line), Some(column))
            }
            None => (None, None),
        };
        TomlError {
            message: redact(&error.message().replace('\n', "; ")),
            line,
            column,
        }
    }
}

/// `message` with every `"…"` value removed, and every `` `…` `` segment
/// removed unless it is a configuration key or a short token (punctuation,
/// an escape letter). Inside `"…"` a backslash escapes the next character
/// (values are printed with Rust's string escapes), so an escaped quote
/// never ends the value early.
fn redact(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find(['"', '`']) {
        let (head, tail) = rest.split_at(start);
        out.push_str(head);
        let quote = tail.chars().next().unwrap_or('"');
        let body = tail.get(1..).unwrap_or("");
        let Some(end) = closing(body, quote) else {
            // Unterminated: drop everything after the quote.
            out.push(quote);
            out.push_str("<redacted>");
            return out;
        };
        let inner = body.get(..end).unwrap_or("");
        let keep = quote == '`' && (KEYS.contains(&inner) || inner.chars().count() <= 2);
        out.push(quote);
        out.push_str(if keep { inner } else { "<redacted>" });
        out.push(quote);
        rest = body.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// Byte index of the `quote` that closes `body` (which starts right after
/// the opening quote); for `"`, a backslash escapes the character after it.
fn closing(body: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (i, c) in body.char_indices() {
        if escaped {
            escaped = false;
        } else if quote == '"' && c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(i);
        }
    }
    None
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
    /// Seconds a graceful shutdown waits for open connections to finish
    /// before abandoning them (default 30).
    pub shutdown_grace_secs: u64,
    /// Requests processed at once, server-wide (default 512); further
    /// requests wait (bounded by the request timeout). Live streams do not
    /// count here (see `max_streams`).
    pub max_concurrent_requests: usize,
    /// Live streams open at once, server-wide (default
    /// `min(256, max_concurrent_requests - 1)`; must be greater than zero
    /// and less than `max_concurrent_requests`). Each open stream holds one of these
    /// slots until it ends; a stream beyond them is refused at once with
    /// `503 too_many_streams`.
    pub max_streams: usize,
    /// How often an open live stream re-authenticates its token (file key
    /// `stream_reauth_secs`, env `PERMO_STREAM_REAUTH_SECS`; default 15 s,
    /// must be greater than zero). A stream whose token no longer
    /// authenticates (revoked token, disabled account, erased actor) closes.
    pub stream_reauth_interval: Duration,
    /// The built web app to serve (file key `web_root`, env
    /// `PERMO_WEB_ROOT`; default unset: the API only). When set it must be
    /// an existing directory containing `index.html`.
    pub web_root: Option<PathBuf>,
    /// Connections of the pool that runs site writes (file key
    /// `writer_max_connections`, env `PERMO_WRITER_MAX_CONNECTIONS`;
    /// default 8, must be greater than zero). A write holds one while it
    /// waits for the site lock, so writes never share the main pool: a busy
    /// site cannot starve sign-in, reads or the throttle.
    pub writer_max_connections: usize,
    /// Direct PostgreSQL URL of the one connection that `LISTEN`s for other
    /// instances' writes (file key `listen_database_url`, env
    /// `PERMO_LISTEN_DATABASE_URL`; default unset: `database_url`). Set it
    /// when `database_url` goes through a transaction-pooling proxy
    /// (PgBouncer), which cannot carry `LISTEN`. Not printed by `Debug`.
    pub listen_database_url: Option<String>,
}

impl ServerConfig {
    /// The URL of the `LISTEN` connection: `listen_database_url`, else
    /// `database_url`.
    pub fn listen_url(&self) -> &str {
        self.listen_database_url
            .as_deref()
            .unwrap_or(&self.database_url)
    }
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
            .field("shutdown_grace_secs", &self.shutdown_grace_secs)
            .field("max_concurrent_requests", &self.max_concurrent_requests)
            .field("max_streams", &self.max_streams)
            .field("stream_reauth_interval", &self.stream_reauth_interval)
            .field("web_root", &self.web_root)
            .field("writer_max_connections", &self.writer_max_connections)
            .field(
                "listen_database_url",
                &self.listen_database_url.as_ref().map(|_| "<redacted>"),
            )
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
    shutdown_grace_secs: Option<u64>,
    max_concurrent_requests: Option<usize>,
    max_streams: Option<usize>,
    stream_reauth_secs: Option<u64>,
    web_root: Option<PathBuf>,
    writer_max_connections: Option<usize>,
    listen_database_url: Option<String>,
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

/// `root` if it is a directory containing `index.html`.
fn web_root(root: PathBuf) -> Result<PathBuf, ConfigError> {
    if !(root.is_dir() && root.join("index.html").is_file()) {
        return Err(ConfigError::Invalid {
            field: "web_root",
            reason: "must be an existing directory containing index.html",
        });
    }
    Ok(root)
}

impl ServerConfig {
    /// Parses `toml` and applies the `PERMO_*` overrides found in `env`.
    pub fn from_toml(toml: &str, env: &BTreeMap<String, String>) -> Result<Self, ConfigError> {
        let mut file: FileConfig =
            toml::from_str(toml).map_err(|e| ConfigError::Toml(TomlError::new(&e, toml)))?;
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
        env_override(
            &mut file.shutdown_grace_secs,
            env,
            "PERMO_SHUTDOWN_GRACE_SECS",
            "number of seconds",
        )?;
        env_override(
            &mut file.max_concurrent_requests,
            env,
            "PERMO_MAX_CONCURRENT_REQUESTS",
            "count",
        )?;
        env_override(&mut file.max_streams, env, "PERMO_MAX_STREAMS", "count")?;
        env_override(
            &mut file.stream_reauth_secs,
            env,
            "PERMO_STREAM_REAUTH_SECS",
            "number of seconds",
        )?;
        env_override(&mut file.web_root, env, "PERMO_WEB_ROOT", "path")?;
        env_override(
            &mut file.writer_max_connections,
            env,
            "PERMO_WRITER_MAX_CONNECTIONS",
            "count",
        )?;
        env_override(
            &mut file.listen_database_url,
            env,
            "PERMO_LISTEN_DATABASE_URL",
            "URL",
        )?;
        let database_url = file
            .database_url
            .filter(|u| !u.trim().is_empty())
            .ok_or(ConfigError::Missing("database_url"))?;
        let max_concurrent_requests = positive(
            file.max_concurrent_requests.unwrap_or(512),
            "max_concurrent_requests",
        )?;
        // At least one live-stream slot and one request slot besides it.
        if max_concurrent_requests < 2 {
            return Err(ConfigError::Invalid {
                field: "max_concurrent_requests",
                reason: "must be at least 2 (one slot is kept for requests besides live streams)",
            });
        }
        // Unset: 256, but always leaving room for commands and reads.
        let max_streams = positive(
            file.max_streams
                .unwrap_or_else(|| max_concurrent_requests.saturating_sub(1).min(256)),
            "max_streams",
        )?;
        if max_streams >= max_concurrent_requests {
            return Err(ConfigError::Invalid {
                field: "max_streams",
                reason: "must be less than max_concurrent_requests",
            });
        }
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
            shutdown_grace_secs: positive(
                file.shutdown_grace_secs.unwrap_or(30),
                "shutdown_grace_secs",
            )?,
            max_concurrent_requests,
            max_streams,
            stream_reauth_interval: Duration::from_secs(positive(
                file.stream_reauth_secs.unwrap_or(15),
                "stream_reauth_secs",
            )?),
            web_root: file.web_root.map(web_root).transpose()?,
            writer_max_connections: positive(
                file.writer_max_connections.unwrap_or(8),
                "writer_max_connections",
            )?,
            listen_database_url: file.listen_database_url.filter(|u| !u.trim().is_empty()),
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
