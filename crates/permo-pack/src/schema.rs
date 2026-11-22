//! Serde structs mirroring the pack TOML files. Ids in files are local;
//! the loader namespaces work type ids as `"<pack-id>/<local>"`.

use std::collections::{BTreeMap, BTreeSet};

use permo_core::{Control, ControlKindId, HazardTag, RoleId, Verdict, WorkTypeId};
use permo_spatial::Reach;
use serde::Deserialize;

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
    #[serde(default)]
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
    verdict: Option<VerdictKind>,
    controls: Option<Vec<Control>>,
}

impl TryFrom<RawRule> for MatrixRule {
    type Error = String;
    fn try_from(r: RawRule) -> Result<Self, String> {
        Ok(MatrixRule {
            a: r.a,
            b: r.b,
            verdict: build_verdict(r.verdict, r.controls)?,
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
}

/// `roles.toml`, `[[role]]`. `"override-authority"` is reserved for Plan 3.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleDef {
    pub id: RoleId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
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
}
