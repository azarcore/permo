#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Event bodies, canonical encoding and hash-chain primitives for the
//! tamper-evident audit log. The encoding and hash input formats are
//! normative: changing them invalidates every stored chain.

pub mod body;
pub mod command;
pub mod dto;
pub mod effects;
pub mod encode;
pub mod hash;
pub mod roles;
pub mod state;

pub use body::EventBody;
pub use command::{
    Command, CommandEnvelope, CommandRejected, REAUTHENTICATION_WINDOW_SECS, SignatureInput,
};
pub use dto::{
    ControlDto, DecisionDto, OutcomeDto, PackPin, PinRef, ReasonDto, RecheckDto, SignatureDto,
    TransitionDto, WindowDto,
};
pub use effects::{
    ActivityRecord, ControlRecord, Effects, HandoverRecord, OverrideOriginRecord, OverrideRecord,
    PermitOrigin, PermitRecord, PermitStateRecord, RoleRecord, SignatureRecord,
};
pub use encode::{EncodeError, decode, encode};
pub use hash::{chain_hash, content_hash, text_hash, truncate_micros};
pub use roles::RoleBook;
pub use state::{
    MemoryResolver, NO_EFFECTS, ReplayError, ResolveError, SiteState, SourceResolver, replay,
};

pub const SCHEMA_VERSION: i32 = 1;
/// Version of the engine that executes commands. Every site records, in its
/// `SiteCreated` and later `EngineUpgraded` events, the engine version its
/// following events were produced by. Bump it with every change to command
/// semantics (0.2.0: the safety workflow — signed commands, handover,
/// override, approval provenance; 0.3.0: the engine-upgrade machinery, no
/// decision change) and append the previous version to [`ENGINE_HISTORY`].
#[cfg(not(feature = "test-seams"))]
pub const ENGINE_VERSION: &str = "0.3.0";
/// **Test-only** (feature `test-seams`): the engine variant `0.3.1-test`.
/// It declares 0.2.0 and 0.3.0 breaking and refuses all gas-line work
/// (`permo_runtime::test_variant`), which 0.3.0 allows.
#[cfg(feature = "test-seams")]
pub const ENGINE_VERSION: &str = "0.3.1-test";

#[cfg(all(feature = "test-seams", not(debug_assertions)))]
compile_error!(
    "the `test-seams` feature (test-only engine variant 0.3.1-test) must never be in a release build"
);

/// The first engine that records `effects` on its events.
pub const EFFECTS_SINCE: &str = "0.3.0";

/// How the running engine treats a log segment recorded by an older engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replay {
    /// Decision- and command-equivalent: the segment is re-executed by the
    /// running engine and must reproduce its recorded events exactly.
    Exact,
    /// Not equivalent: the segment can only be applied as recorded.
    Breaking,
    /// The running engine itself.
    Current,
}

/// Every engine version this binary knows, oldest first, with how the
/// running engine replays a segment recorded by it. Ends with
/// [`ENGINE_VERSION`], marked [`Replay::Current`]. 0.3.0 changed no decision,
/// so 0.2.0 logs replay exactly.
#[cfg(not(feature = "test-seams"))]
pub const ENGINE_HISTORY: &[(&str, Replay)] =
    &[("0.2.0", Replay::Exact), ("0.3.0", Replay::Current)];
/// **Test-only** (feature `test-seams`): 0.3.0 segments are applied from
/// their recorded effects; 0.2.0 ones have none and are refused.
#[cfg(feature = "test-seams")]
pub const ENGINE_HISTORY: &[(&str, Replay)] = &[
    ("0.2.0", Replay::Breaking),
    ("0.3.0", Replay::Breaking),
    ("0.3.1-test", Replay::Current),
];

/// The oldest version that understands `engine_upgraded` events and drains
/// when a site is upgraded past it: peers older than this are never mixed.
pub const MIN_ROLLING_VERSION: &str = "0.3.0";

/// Whether `v` is in [`ENGINE_HISTORY`].
pub fn engine_known(v: &str) -> bool {
    ENGINE_HISTORY.iter().any(|(e, _)| *e == v)
}

/// Orders two known engine versions by their position in
/// [`ENGINE_HISTORY`]; `None` if either is unknown.
pub fn engine_order(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let pos = |v: &str| ENGINE_HISTORY.iter().position(|(e, _)| *e == v);
    Some(pos(a)?.cmp(&pos(b)?))
}

/// How the running engine replays a segment of engine `v`; `None` if unknown.
pub fn engine_replay(v: &str) -> Option<Replay> {
    ENGINE_HISTORY
        .iter()
        .find(|(e, _)| *e == v)
        .map(|(_, r)| *r)
}

/// `prev_hash` of the first event of every site: 64 `'0'` characters.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// Reserved core role required for pack activation and role grants/revokes.
pub const SITE_ADMIN: &str = "site-admin";
/// Pack role allowed to close and reopen areas (besides `SITE_ADMIN`) and
/// to read the overrides report.
pub const AREA_AUTHORITY: &str = "area-authority";
