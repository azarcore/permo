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
pub mod instances;
pub mod packs;
pub mod signing;
pub mod throttle;
pub mod verify;
pub mod views;
pub mod write;

pub use accounts::{AccountId, Principal, TokenId};
pub use actors::ActorRecord;
pub use events::{NewEvent, StoredEvent};
pub use instances::InstanceRow;
pub use signing::Reauth;
pub use verify::{ChainError, VerifyReport, verify_content, verify_link};
pub use write::{EVENTS_CHANNEL, SiteWrite, parse_notification};

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};

/// Advisory lock key of the single-instance guard ("PERMO").
const INSTANCE_LOCK_KEY: i64 = 0x5045524D4F;

/// Proof that this process is a (current-generation) server instance of the
/// database. Holds a dedicated session-level advisory lock in **shared**
/// mode, so new instances coexist, while an old single-instance binary
/// (which asks for it exclusively) is refused. Released when dropped (the
/// server ends the session when its connection closes).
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
    /// An old single-instance binary holds the instance lock exclusively.
    #[error("another permo server instance is running against this database")]
    InstanceLocked,
    /// The `NOTIFY` payload would exceed PostgreSQL's 8000-byte limit; the
    /// write is refused and nothing is committed.
    #[error("event notification payload too large")]
    NotifyTooLarge,
    /// The per-site write lock was not granted within the lock timeout.
    #[error("timed out waiting for the site write lock")]
    LockTimeout,
}

/// Connection pool sizes of [`Store::connect_with`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreOptions {
    /// Main pool: reads, auth, throttle, tickets.
    pub max_connections: u32,
    /// Writer pool: locked site writes (they hold a connection while they
    /// wait for the site lock, so they never share the main pool).
    pub writer_max_connections: u32,
}

impl Default for StoreOptions {
    fn default() -> Self {
        StoreOptions {
            max_connections: 10,
            writer_max_connections: 8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    pub pool: PgPool,
    /// Pool of [`Store::begin_site_write`] transactions.
    pub(crate) writer: PgPool,
    pub(crate) hashing: std::sync::Arc<accounts::HashLimiter>,
    /// **Test-only** (feature `test-faults`): shared by every clone.
    #[cfg(feature = "test-faults")]
    pub(crate) fail_after_commit: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Store {
    /// Connects with the default pool sizes ([`StoreOptions::default`]).
    pub async fn connect(url: &str) -> Result<Store, StoreError> {
        Store::connect_with(url, StoreOptions::default()).await
    }

    /// Connects a main pool and a separate writer pool.
    pub async fn connect_with(url: &str, opts: StoreOptions) -> Result<Store, StoreError> {
        let pool = PgPoolOptions::new()
            .max_connections(opts.max_connections)
            .connect(url)
            .await?;
        let writer = PgPoolOptions::new()
            .max_connections(opts.writer_max_connections)
            .connect(url)
            .await?;
        Ok(Store::new(pool, writer))
    }

    /// A store over an existing pool. The writer pool is a clone of the same
    /// pool (one shared set of connections): callers that need the
    /// separation (the server) use [`Store::connect_with`]; tests and tools
    /// that bring their own pool keep working unchanged.
    pub fn from_pool(pool: PgPool) -> Store {
        Store::new(pool.clone(), pool)
    }

    fn new(pool: PgPool, writer: PgPool) -> Store {
        Store {
            pool,
            writer,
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

    /// Takes the instance advisory lock in **shared** mode on a connection
    /// detached from the pool, held by the returned guard. Shared holders
    /// coexist; `InstanceLocked` if a session holds it exclusively (an old
    /// single-instance binary), and an exclusive `pg_try_advisory_lock` on
    /// the key fails while any guard lives.
    pub async fn acquire_instance_lock(&self) -> Result<InstanceLock, StoreError> {
        let mut conn = self.pool.acquire().await?.detach();
        let (locked,): (bool,) = sqlx::query_as("SELECT pg_try_advisory_lock_shared($1)")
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
