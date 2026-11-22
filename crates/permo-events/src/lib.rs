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
pub mod dto;
pub mod encode;
pub mod hash;

pub use body::EventBody;
pub use dto::{
    ControlDto, DecisionDto, OutcomeDto, PackPin, PinRef, ReasonDto, RecheckDto, TransitionDto,
    WindowDto,
};
pub use encode::{EncodeError, decode, encode};
pub use hash::{chain_hash, content_hash, text_hash, truncate_micros};

pub const SCHEMA_VERSION: i32 = 1;
/// `prev_hash` of the first event of every site: 64 `'0'` characters.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// Reserved core role required for pack activation and role grants/revokes.
pub const SITE_ADMIN: &str = "site-admin";
