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
pub mod signing;
pub mod throttle;
pub mod verify;
pub mod views;

pub use accounts::{AccountId, Principal, TokenId};
pub use actors::ActorRecord;
pub use events::{NewEvent, StoredEvent};
pub use signing::Reauth;
pub use verify::{ChainError, VerifyReport};

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};

/// Advisory lock key of the single-instance guard ("PERMO").
const INSTANCE_LOCK_KEY: i64 = 0x5045524D4F;

/// Proof that this process is the only server instance using the database.
/// Holds a dedicated session-level advisory lock, released when dropped
/// (the server ends the session when its connection closes).
#[derive(Debug)]
pub struct InstanceLock {
    _conn: PgConnection,
}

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
    /// Another server instance holds the instance lock.
    #[error("another permo server instance is running against this database")]
    InstanceLocked,
}

#[derive(Clone, Debug)]
pub struct Store {
    pub pool: PgPool,
    pub(crate) hashing: std::sync::Arc<accounts::HashLimiter>,
    /// **Test-only** (feature `test-faults`): shared by every clone.
    #[cfg(feature = "test-faults")]
    pub(crate) fail_after_commit: std::sync::Arc<std::sync::atomic::AtomicBool>,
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
            #[cfg(feature = "test-faults")]
            fail_after_commit: Default::default(),
        }
    }

    /// **Test-only** (feature `test-faults`): the next successful
    /// [`Store::append`] (on this store or any clone) commits its events and
    /// then reports a lost connection, like a connection that dropped while
    /// PostgreSQL was acknowledging the `COMMIT`. One-shot.
    #[cfg(feature = "test-faults")]
    pub fn fail_next_append_after_commit(&self) {
        self.fail_after_commit
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// **Test-only** (feature `test-faults`), **process-wide**: from now on
    /// every [`Store::read_events`] of `site` (on any store, including one a
    /// server connects itself) panics, so replaying the site panics. Use a
    /// site id no other test uses.
    #[cfg(feature = "test-faults")]
    pub fn panic_reading_events_of(site: &permo_core::SiteId) {
        faults::insert(&faults::PANIC_ON_READ, site);
    }

    /// **Test-only** (feature `test-faults`), **process-wide**: from now on
    /// every [`Store::append`] to `site` (on any store) never completes, as
    /// if the database stalled. Use a site id no other test uses.
    #[cfg(feature = "test-faults")]
    pub fn hang_appends_to(site: &permo_core::SiteId) {
        faults::insert(&faults::HANG_ON_APPEND, site);
    }

    /// Takes the single-instance advisory lock on a connection detached
    /// from the pool, held by the returned guard; `InstanceLocked` if another
    /// session holds it.
    pub async fn acquire_instance_lock(&self) -> Result<InstanceLock, StoreError> {
        let mut conn = self.pool.acquire().await?.detach();
        let (locked,): (bool,) = sqlx::query_as("SELECT pg_try_advisory_lock($1)")
            .bind(INSTANCE_LOCK_KEY)
            .fetch_one(&mut conn)
            .await?;
        if !locked {
            // Best effort: the session holds nothing worth a graceful close.
            let _ = conn.close().await;
            return Err(StoreError::InstanceLocked);
        }
        Ok(InstanceLock { _conn: conn })
    }

    /// Applies the embedded migrations (`crates/permo-store/migrations`).
    pub async fn migrate(&self) -> Result<(), StoreError> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }
}

/// Process-wide fault switches (feature `test-faults`), keyed by site id:
/// a server under test connects its own store, so per-store switches would
/// not reach it.
#[cfg(feature = "test-faults")]
pub(crate) mod faults {
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    use permo_core::SiteId;

    pub(crate) static PANIC_ON_READ: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    pub(crate) static HANG_ON_APPEND: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

    pub(crate) fn insert(set: &Mutex<BTreeSet<String>>, site: &SiteId) {
        let mut set = set
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        set.insert(site.as_str().to_string());
    }

    pub(crate) fn contains(set: &Mutex<BTreeSet<String>>, site: &SiteId) -> bool {
        set.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(site.as_str())
    }
}
