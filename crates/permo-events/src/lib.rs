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
    ControlDto, DecisionDto, OutcomeDto, PackPin, PinRef, PointDto, ReasonDto, RecheckDto,
    SignatureDto, SystemDto, TransitionDto, WindowDto,
};
pub use effects::{
    ActivityRecord, AtmosphereRecord, AtmosphereStateRecord, CertificateRecord,
    CertificateStateRecord, CompetencyRecord, ControlRecord, Effects, GasOutcomeRecord, GasRecord,
    GasReportRecord, GasTestRecord, HandoverRecord, IsolationsRecord, OverrideOriginRecord,
    OverrideRecord, PermitOrigin, PermitRecord, PermitStateRecord, PointLockRecord, RoleRecord,
    SignatureRecord, SigningRecord, Snapshot, SystemRecord, TrainingRecordRecord, WithdrawalRecord,
};
pub use encode::{EncodeError, decode, encode};
pub use hash::{chain_hash, content_hash, text_hash, truncate_micros};
pub use roles::RoleBook;
pub use state::{
    ChangedEvent, Explained, MemoryResolver, NO_EFFECTS, PlannedSegment, RecheckReport,
    ReplayError, ReplayPlan, ResolveError, SegmentMode, SiteState, SourceResolver, TrainingRefusal,
    recheck, replay, replay_plan,
};

pub const SCHEMA_VERSION: i32 = 1;
/// Version of the engine that executes commands. Every site records, in its
/// `SiteCreated` and later `EngineUpgraded` events, the engine version its
/// following events were produced by. Bump it with every change to command
/// semantics (0.2.0: the safety workflow — signed commands, handover,
/// override, approval provenance; 0.3.0: the engine-upgrade machinery, no
/// decision change; 0.4.0: isolations — systems, certificates, the
/// isolation gate and live-need conflicts, new commands only, so 0.3.0
/// segments replay exactly; 0.5.0: gas tests — gas tests and reports,
/// atmospheres, gas-test evidence and its gate, new commands and an
/// evidence sync that no pre-0.5.0 pack can trigger, so 0.4.0 segments
/// replay exactly; 0.6.0: competency — training records and their
/// commands, role and holder training checks that only packs with courses
/// (0.5.0 on) trigger, so 0.5.0 segments replay exactly) and append the
/// previous version to [`ENGINE_HISTORY`].
/// The fields 0.4.0, 0.5.0 and 0.6.0 added to `Effects`, `Snapshot`,
/// `PermitOrigin`, `ActivityRecord` and the permit events are omitted when
/// empty, which they always are in an older segment.
///
/// The shape of `Effects` and of the `EngineUpgraded` checkpoint
/// (`Snapshot`) is part of command semantics: a change to either must be
/// gated by the segment's engine (as [`EFFECTS_SINCE`] gates recording
/// effects at all), so re-executed older segments still reproduce their
/// bytes, or the new engine must declare the older ones `Breaking`.
#[cfg(not(feature = "test-engine-variant"))]
pub const ENGINE_VERSION: &str = "0.6.0";
/// **Test-only** (feature `test-engine-variant`): the engine variant `0.6.1-test`.
/// It declares 0.2.0 and 0.3.0 breaking and refuses all gas-line work
/// (`permo_runtime::test_variant`), which 0.3.0 to 0.6.0 allow.
#[cfg(feature = "test-engine-variant")]
pub const ENGINE_VERSION: &str = "0.6.1-test";

#[cfg(all(feature = "test-engine-variant", not(debug_assertions)))]
compile_error!(
    "the `test-engine-variant` feature (test-only engine variant 0.6.1-test) must never be in a release build"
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
/// so 0.2.0 logs replay exactly; 0.4.0, 0.5.0 and 0.6.0 only added
/// commands (and rules only packs of their own era trigger), so 0.3.0,
/// 0.4.0 and 0.5.0 logs replay exactly too.
///
/// For future engine authors:
/// - Never remove an entry. `replay_plan` checks the engine named by
///   `SiteCreated` against this list first, so a removed version turns every
///   site that started on it into an `UnknownEngine` failure.
/// - Declaring an old version [`Replay::Breaking`] makes its sites depend on
///   checkpoints (`EngineUpgraded` snapshots) and on every historical pack
///   version staying resolvable, because a checkpoint pins them all. Its
///   segments are then only applied as recorded, never re-proved, and an
///   effect-less older prefix is checked by the hash chain alone.
/// - Declaring it [`Replay::Exact`] additionally requires the new engine to
///   reproduce the old one's `recheck_all` results and the checkpoint
///   round-trip (a checkpoint taken by the new engine must load back into
///   exactly the state it was taken from), not just its command decisions.
#[cfg(not(feature = "test-engine-variant"))]
pub const ENGINE_HISTORY: &[(&str, Replay)] = &[
    ("0.2.0", Replay::Exact),
    ("0.3.0", Replay::Exact),
    ("0.4.0", Replay::Exact),
    ("0.5.0", Replay::Exact),
    ("0.6.0", Replay::Current),
];
/// **Test-only** (feature `test-engine-variant`): 0.2.0 and 0.3.0 are
/// breaking (0.3.0 segments are applied from their effects; 0.2.0 ones have
/// none, so they are only reachable through a later checkpoint).
/// `0.3.1-exact-test` is a made-up engine the variant replays exactly, for
/// logs with an exact hop (recorded with `SiteState::upgrade_to`); 0.4.0,
/// 0.5.0 and 0.6.0 are replayed exactly as well.
#[cfg(feature = "test-engine-variant")]
pub const ENGINE_HISTORY: &[(&str, Replay)] = &[
    ("0.2.0", Replay::Breaking),
    ("0.3.0", Replay::Breaking),
    ("0.3.1-exact-test", Replay::Exact),
    ("0.4.0", Replay::Exact),
    ("0.5.0", Replay::Exact),
    ("0.6.0", Replay::Exact),
    ("0.6.1-test", Replay::Current),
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

/// Whether `v` names an engine strictly newer than this build's own: after
/// [`ENGINE_VERSION`] in [`ENGINE_HISTORY`], or not in it and a semantic
/// version (pre-release and build suffixes allowed: `0.6.1-test` is newer
/// than `0.6.0`) greater than [`ENGINE_VERSION`]. A made-up, unparseable,
/// older or equal-but-unknown version is not newer: it is corrupt or foreign
/// and stays an error.
pub fn engine_newer_than_running(v: &str) -> bool {
    match engine_order(v, ENGINE_VERSION) {
        Some(order) => order == std::cmp::Ordering::Greater,
        None => match (
            semver::Version::parse(v),
            semver::Version::parse(ENGINE_VERSION),
        ) {
            (Ok(recorded), Ok(running)) => recorded > running,
            _ => false,
        },
    }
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
/// Reserved core role and the area-authority pack role, defined once in
/// `permo-pack` (beside `ISOLATION_AUTHORITY`).
pub use permo_pack::{AREA_AUTHORITY, ISOLATION_AUTHORITY, SITE_ADMIN};
