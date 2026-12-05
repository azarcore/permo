//! Serde structs mirroring the pack TOML files. Ids in files are local;
//! the loader namespaces work type ids as `"<pack-id>/<local>"`.

use std::collections::{BTreeMap, BTreeSet};

use permo_core::{
    Control, ControlKindId, CourseId, GasId, HazardTag, Reading, RoleId, Verdict, WorkTypeId,
};
use permo_spatial::Reach;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Shared hazard-tag vocabulary (`vocabulary.toml`, `[[hazard]] tag = "…"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vocabulary {
    pub tags: BTreeSet<HazardTag>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VocabularyFile {
    #[serde(default)]
    pub hazard: Vec<VocabularyEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VocabularyEntry {
    pub tag: HazardTag,
}

/// `pack.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    pub id: String,
    pub version: semver::Version,
    pub name: String,
}

/// How a pair of work types (or a hazard on its own) is judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatrixVerdict {
    Allowed,
    Conditional { controls: BTreeSet<Control> },
    Forbidden,
}

impl MatrixVerdict {
    pub fn to_verdict(&self) -> Verdict {
        match self {
            MatrixVerdict::Allowed => Verdict::Green,
            MatrixVerdict::Conditional { controls } => Verdict::Conditional(controls.clone()),
            MatrixVerdict::Forbidden => Verdict::Red,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum VerdictKind {
    Allowed,
    Conditional,
    Forbidden,
}

fn build_verdict(
    kind: Option<VerdictKind>,
    controls: Option<Vec<Control>>,
) -> Result<MatrixVerdict, String> {
    match (kind.unwrap_or(VerdictKind::Forbidden), controls) {
        (VerdictKind::Conditional, c) => Ok(MatrixVerdict::Conditional {
            controls: c.unwrap_or_default().into_iter().collect(),
        }),
        (_, Some(_)) => Err("`controls` is only valid with verdict = \"conditional\"".into()),
        (VerdictKind::Allowed, None) => Ok(MatrixVerdict::Allowed),
        (VerdictKind::Forbidden, None) => Ok(MatrixVerdict::Forbidden),
    }
}

/// `hazards.toml`, `[[hazard]]`; `verdict` defaults to `forbidden`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "RawHazard")]
pub struct HazardDef {
    pub tag: HazardTag,
    pub reach: Reach,
    pub verdict: MatrixVerdict,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHazard {
    tag: HazardTag,
    reach: Reach,
    verdict: Option<VerdictKind>,
    controls: Option<Vec<Control>>,
}

impl TryFrom<RawHazard> for HazardDef {
    type Error = String;
    fn try_from(r: RawHazard) -> Result<Self, String> {
        Ok(HazardDef {
            tag: r.tag,
            reach: r.reach,
            verdict: build_verdict(r.verdict, r.controls)?,
        })
    }
}

/// `work_types.toml`, `[[work_type]]`. The loader adds `area-closed` to `sensitive_to`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkTypeDef {
    pub id: WorkTypeId,
    pub name: String,
    #[serde(default)]
    pub creates: BTreeSet<HazardTag>,
    #[serde(default)]
    pub sensitive_to: BTreeSet<HazardTag>,
}

/// `matrix.toml`, `[[rule]]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "RawRule")]
pub struct MatrixRule {
    pub a: WorkTypeId,
    pub b: WorkTypeId,
    pub verdict: MatrixVerdict,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    a: WorkTypeId,
    b: WorkTypeId,
    verdict: VerdictKind,
    controls: Option<Vec<Control>>,
}

impl TryFrom<RawRule> for MatrixRule {
    type Error = String;
    fn try_from(r: RawRule) -> Result<Self, String> {
        Ok(MatrixRule {
            a: r.a,
            b: r.b,
            verdict: build_verdict(Some(r.verdict), r.controls)?,
        })
    }
}

/// `controls.toml`, `[[control]]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlDef {
    pub kind: ControlKindId,
    pub confirm_role: RoleId,
    #[serde(default)]
    pub valid_for_minutes: Option<u32>,
    /// Marks the control whose confirmation is gas-test evidence rather than
    /// a signature.
    #[serde(default)]
    pub evidence: Option<EvidenceKind>,
}

/// What stands in for a signature when a control is confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum EvidenceKind {
    #[serde(rename = "gas-test")]
    GasTest,
}

/// `roles.toml`, `[[role]]`. `"override-authority"` requires `overrides.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleDef {
    pub id: RoleId,
    pub name: String,
    /// Courses a person must hold current to use this role.
    #[serde(default)]
    pub requires: Vec<CourseId>,
}

/// `courses.toml`, `[[course]]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseDef {
    pub id: CourseId,
    pub name: String,
    /// How long a pass lasts; `None` means the record names its own expiry.
    #[serde(default)]
    pub valid_for_months: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionName {
    Request,
    Approve,
    Reject,
    Issue,
    Suspend,
    Resume,
    Complete,
    Close,
    Cancel,
    Handover,
    AcceptHandover,
    WithdrawHandover,
}

/// Every action a person signs with a statement: each permit transition plus
/// the control, override and pack-activation actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignableAction {
    Request,
    Approve,
    Reject,
    Issue,
    Suspend,
    Resume,
    Complete,
    Close,
    Cancel,
    Handover,
    AcceptHandover,
    WithdrawHandover,
    ConfirmControl,
    Override,
    ActivatePacks,
    DefineSystem,
    RetireSystem,
    PlanIsolation,
    LockPoint,
    VerifyIsolation,
    JoinIsolation,
    LeaveIsolation,
    RemoveIsolation,
    ReportIsolationLost,
    RecordGasTest,
    ReportGas,
    RecordTraining,
    WithdrawTraining,
}

/// The pack role that records and withdraws training.
pub const COMPETENCY_ASSESSOR: &str = "competency-assessor";
/// The pack role that plans, verifies and removes isolations.
pub const ISOLATION_AUTHORITY: &str = "isolation-authority";
/// Reserved core role required for pack activation and role grants/revokes,
/// and allowed the isolation-authority commands (define, retire, plan, lock,
/// verify, remove). It does not stand in for the permit holder (join) nor for
/// [`AREA_AUTHORITY`] (leaving a certificate for a permit it does not hold).
pub const SITE_ADMIN: &str = "site-admin";
/// Pack role allowed to close and reopen areas (besides [`SITE_ADMIN`]), to
/// read the overrides report and to leave an isolation certificate for a
/// permit.
pub const AREA_AUTHORITY: &str = "area-authority";

/// Whether a permit type needs an isolation before work may start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationRule {
    #[default]
    None,
    Required,
}

/// Whether a permit type needs a current passing gas test before work may start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GasTestRule {
    #[default]
    None,
    Required,
}

/// One side of a gas's safe range. The reading passes when it is on the
/// passing side of `value`; `inclusive` says whether `value` itself passes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub value: Reading,
    pub inclusive: bool,
    /// The hazard raised in a space when this side fails.
    pub raises: HazardTag,
}

/// `gases.toml`, `[[gas]]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasDef {
    pub id: GasId,
    pub name: String,
    pub unit: String,
    #[serde(default)]
    pub low: Option<Limit>,
    #[serde(default)]
    pub high: Option<Limit>,
}

impl GasDef {
    /// `None` when `r` passes; otherwise the hazard tag of the side it failed.
    pub fn evaluate(&self, r: Reading) -> Option<&HazardTag> {
        if let Some(l) = &self.low
            && (r < l.value || (r == l.value && !l.inclusive))
        {
            return Some(&l.raises);
        }
        if let Some(h) = &self.high
            && (r > h.value || (r == h.value && !h.inclusive))
        {
            return Some(&h.raises);
        }
        None
    }
}

/// `gases.toml`, `[gas_test]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasTestSettings {
    pub valid_for_minutes: u32,
    /// Whether a gas report on a level or the site also marks that space's
    /// own shape Unsafe, and such a space may be tested to clear it
    /// (competency design §5.4). Absent (false) in packs before
    /// facility-maintenance 0.5.0.
    #[serde(default)]
    pub mark_floor: bool,
}

impl TransitionName {
    /// Every transition, in declaration order.
    pub const ALL: [TransitionName; 12] = [
        TransitionName::Request,
        TransitionName::Approve,
        TransitionName::Reject,
        TransitionName::Issue,
        TransitionName::Suspend,
        TransitionName::Resume,
        TransitionName::Complete,
        TransitionName::Close,
        TransitionName::Cancel,
        TransitionName::Handover,
        TransitionName::AcceptHandover,
        TransitionName::WithdrawHandover,
    ];
}

impl From<TransitionName> for SignableAction {
    fn from(t: TransitionName) -> Self {
        match t {
            TransitionName::Request => SignableAction::Request,
            TransitionName::Approve => SignableAction::Approve,
            TransitionName::Reject => SignableAction::Reject,
            TransitionName::Issue => SignableAction::Issue,
            TransitionName::Suspend => SignableAction::Suspend,
            TransitionName::Resume => SignableAction::Resume,
            TransitionName::Complete => SignableAction::Complete,
            TransitionName::Close => SignableAction::Close,
            TransitionName::Cancel => SignableAction::Cancel,
            TransitionName::Handover => SignableAction::Handover,
            TransitionName::AcceptHandover => SignableAction::AcceptHandover,
            TransitionName::WithdrawHandover => SignableAction::WithdrawHandover,
        }
    }
}

/// `statements.toml`, `[[statement]]`: the plain-language text a person signs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatementDef {
    pub id: String,
    pub action: SignableAction,
    pub version: u32,
    pub text: String,
}

/// Lowercase hex SHA-256 of the exact UTF-8 statement text.
pub fn statement_hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// `overrides.toml`: bounds of a safety override.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverrideRules {
    pub max_override_minutes: u32,
    pub categories: BTreeSet<String>,
}

/// `permit_types.toml`, `[[permit_type]]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermitTypeDef {
    pub id: String,
    pub work_type: WorkTypeId,
    #[serde(default)]
    pub approvals: BTreeMap<TransitionName, BTreeSet<RoleId>>,
    pub max_duration_hours: u32,
    #[serde(default)]
    pub isolation: IsolationRule,
    #[serde(default)]
    pub gas_test: GasTestRule,
    /// Courses the permit holder must hold current.
    #[serde(default)]
    pub holder_requires: Vec<CourseId>,
}

/// A fully loaded pack (work type ids already namespaced).
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pub manifest: PackManifest,
    pub hazards: Vec<HazardDef>,
    pub work_types: Vec<WorkTypeDef>,
    pub matrix: Vec<MatrixRule>,
    pub controls: Vec<ControlDef>,
    pub roles: Vec<RoleDef>,
    pub permit_types: Vec<PermitTypeDef>,
    pub statements: Vec<StatementDef>,
    pub overrides: Option<OverrideRules>,
    pub gases: Vec<GasDef>,
    pub gas_test: Option<GasTestSettings>,
    pub courses: Vec<CourseDef>,
}

impl Pack {
    /// The control kind confirmed by gas-test evidence, if the pack has one.
    pub fn gas_test_control(&self) -> Option<&ControlKindId> {
        self.controls
            .iter()
            .find(|c| c.evidence == Some(EvidenceKind::GasTest))
            .map(|c| &c.kind)
    }
}
