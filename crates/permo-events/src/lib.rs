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
pub use encode::{EncodeError, decode, encode};
pub use hash::{chain_hash, content_hash, text_hash, truncate_micros};
pub use roles::RoleBook;
pub use state::{MemoryResolver, ReplayError, ResolveError, SiteState, SourceResolver, replay};

pub const SCHEMA_VERSION: i32 = 1;
/// Version of the engine that executes commands. A log is replayed only by
/// the engine version that wrote it (recorded in `SiteCreated`): any change
/// to engine behaviour could otherwise surface as a divergence. Bump it with
/// every change to command semantics (0.2.0: the safety workflow — signed
/// commands, handover, override, approval provenance), so older logs are
/// refused explicitly instead of diverging.
pub const ENGINE_VERSION: &str = "0.2.0";
/// `prev_hash` of the first event of every site: 64 `'0'` characters.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// Reserved core role required for pack activation and role grants/revokes.
pub const SITE_ADMIN: &str = "site-admin";
/// Pack role allowed to close and reopen areas (besides `SITE_ADMIN`) and
/// to read the overrides report.
pub const AREA_AUTHORITY: &str = "area-authority";
