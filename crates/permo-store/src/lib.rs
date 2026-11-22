#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! PostgreSQL store: the append-only, hash-chained event log per site,
//! immutable published packs, and the (only mutable, erasable) actor table.
//!
//! Only runtime query functions are used, so building never needs a database.

pub mod accounts;
pub mod actors;
pub mod events;
pub mod packs;
pub mod verify;

pub use accounts::{AccountId, Principal, TokenId};
pub use actors::ActorRecord;
pub use events::{NewEvent, StoredEvent};
pub use verify::{ChainError, VerifyReport};

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("event encoding: {0}")]
    Encode(#[from] permo_events::EncodeError),
    #[error("site already exists")]
    SiteExists,
    #[error("site not found")]
    SiteNotFound,
    #[error("first event of a site must be SiteCreated for that site")]
    NotSiteCreated,
    #[error("sequence conflict: expected head {expected}, actual {actual}")]
    SeqConflict { expected: i64, actual: i64 },
    #[error("pack does not load: {0}")]
    Pack(#[from] permo_pack::PackError),
    #[error("pack {id}@{version} not found")]
    PackNotFound { id: String, version: String },
    #[error("pack {id}@{version} is already published with different content")]
    PackImmutable { id: String, version: String },
    #[error("pack {id}@{version} content hash mismatch")]
    PackHashMismatch { id: String, version: String },
    #[error("actor not found")]
    ActorNotFound,
    #[error("password must be at least 12 characters")]
    WeakPassword,
    #[error("username is already taken")]
    UsernameTaken,
    #[error("actor already has an account")]
    AccountExists,
    #[error("account not found")]
    AccountNotFound,
    #[error("token not found")]
    TokenNotFound,
    #[error("crypto: {0}")]
    Crypto(String),
}

#[derive(Clone, Debug)]
pub struct Store {
    pub pool: PgPool,
    pub(crate) hashing: std::sync::Arc<accounts::HashLimiter>,
}

impl Store {
    pub async fn connect(url: &str) -> Result<Store, StoreError> {
        let pool = PgPoolOptions::new().connect(url).await?;
        Ok(Store::from_pool(pool))
    }

    pub fn from_pool(pool: PgPool) -> Store {
        Store {
            pool,
            hashing: accounts::HashLimiter::new(),
        }
    }

    /// Applies the embedded migrations (`crates/permo-store/migrations`).
    pub async fn migrate(&self) -> Result<(), StoreError> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }
}
