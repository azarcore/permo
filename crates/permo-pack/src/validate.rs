//! Pack validation: a broken rule set must never be allowed to decide.

use std::collections::BTreeSet;
use std::fmt;

use permo_core::{HazardTag, WorkTypeId};

use crate::schema::{MatrixVerdict, Pack, Vocabulary};

/// One validation finding, naming the pack file it concerns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackIssue {
    pub file: String,
    pub message: String,
}

impl PackIssue {
    pub(crate) fn new(file: &str, message: impl Into<String>) -> PackIssue {
        PackIssue {
            file: file.to_string(),
            message: message.into(),
        }
    }
}

impl fmt::Display for PackIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

/// Unordered pair key (smaller id first).
pub(crate) fn pair_key(a: &WorkTypeId, b: &WorkTypeId) -> (WorkTypeId, WorkTypeId) {
    if a <= b {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
    }
}

fn check_tag(
    pack_id: &str,
    vocab: &Vocabulary,
    tag: &HazardTag,
    file: &str,
    ctx: &str,
    issues: &mut Vec<PackIssue>,
) {
    if vocab.tags.contains(tag) {
        return;
    }
    if let Some((ns, _)) = tag.as_str().split_once(':')
        && ns == pack_id
    {
        return;
    }
    issues.push(PackIssue::new(
        file,
        format!(
            "{ctx}: hazard tag {:?} is not in the vocabulary and is not namespaced \"{pack_id}:<tag>\"",
            tag.as_str()
        ),
    ));
}

fn check_verdict_controls(
    verdict: &MatrixVerdict,
    kinds: &BTreeSet<&str>,
    file: &str,
    ctx: &str,
    issues: &mut Vec<PackIssue>,
) {
    if let MatrixVerdict::Conditional { controls } = verdict {
        for c in controls {
            if !kinds.contains(c.kind.as_str()) {
                issues.push(PackIssue::new(
                    file,
                    format!(
                        "{ctx}: control kind {:?} is not defined in controls.toml",
                        c.kind.as_str()
                    ),
                ));
            }
        }
    }
}

/// Validates one pack against the shared vocabulary; returns every issue found.
pub fn validate(pack: &Pack, vocab: &Vocabulary) -> Result<(), Vec<PackIssue>> {
    let pack_id = pack.manifest.id.as_str();
    let mut issues = Vec::new();

    let work_type_ids: BTreeSet<&WorkTypeId> = pack.work_types.iter().map(|w| &w.id).collect();
    let role_ids: BTreeSet<&str> = pack.roles.iter().map(|r| r.id.as_str()).collect();
    let control_kinds: BTreeSet<&str> = pack.controls.iter().map(|c| c.kind.as_str()).collect();
    let defined_hazards: BTreeSet<&HazardTag> = pack.hazards.iter().map(|h| &h.tag).collect();

    // Hazards: tags, reach sanity, controls.
    for h in &pack.hazards {
        let ctx = format!("hazard {:?}", h.tag.as_str());
        check_tag(pack_id, vocab, &h.tag, "hazards.toml", &ctx, &mut issues);
        for (name, v) in [
            ("horizontal", h.reach.horizontal),
            ("up", h.reach.up),
            ("down", h.reach.down),
        ] {
            if !v.is_finite() || v < 0.0 {
                issues.push(PackIssue::new(
                    "hazards.toml",
                    format!("{ctx}: reach.{name} = {v} must be finite and non-negative"),
                ));
            }
        }
        check_verdict_controls(
            &h.verdict,
            &control_kinds,
            "hazards.toml",
            &ctx,
            &mut issues,
        );
    }

    // Work types: tags, and every created hazard needs a definition.
    for wt in &pack.work_types {
        let ctx = format!("work type {:?}", wt.id.as_str());
        for tag in &wt.creates {
            check_tag(pack_id, vocab, tag, "work_types.toml", &ctx, &mut issues);
            if !defined_hazards.contains(tag) {
                issues.push(PackIssue::new(
                    "work_types.toml",
                    format!(
                        "{ctx}: created hazard {:?} has no definition in hazards.toml (reach unknown)",
                        tag.as_str()
                    ),
                ));
            }
        }
        for tag in &wt.sensitive_to {
            check_tag(pack_id, vocab, tag, "work_types.toml", &ctx, &mut issues);
        }
    }

    // Matrix: known work types, no duplicates, controls defined.
    let mut seen = BTreeSet::new();
    for r in &pack.matrix {
        let ctx = format!("rule ({}, {})", r.a.as_str(), r.b.as_str());
        for id in [&r.a, &r.b] {
            if !work_type_ids.contains(id) {
                issues.push(PackIssue::new(
                    "matrix.toml",
                    format!("{ctx}: unknown work type {:?}", id.as_str()),
                ));
            }
        }
        if !seen.insert(pair_key(&r.a, &r.b)) {
            issues.push(PackIssue::new(
                "matrix.toml",
                format!("{ctx}: duplicate rule for this pair"),
            ));
        }
        check_verdict_controls(&r.verdict, &control_kinds, "matrix.toml", &ctx, &mut issues);
    }

    // Completeness over all unordered pairs, self-pairs included.
    let ids: Vec<&WorkTypeId> = work_type_ids.iter().copied().collect();
    for (i, a) in ids.iter().enumerate() {
        for b in ids.iter().skip(i) {
            if !seen.contains(&pair_key(a, b)) {
                issues.push(PackIssue::new(
                    "matrix.toml",
                    format!("missing rule for pair ({}, {})", a.as_str(), b.as_str()),
                ));
            }
        }
    }

    // Controls: confirming roles exist.
    for c in &pack.controls {
        if !role_ids.contains(c.confirm_role.as_str()) {
            issues.push(PackIssue::new(
                "controls.toml",
                format!(
                    "control {:?}: unknown role {:?}",
                    c.kind.as_str(),
                    c.confirm_role.as_str()
                ),
            ));
        }
    }

    // Permit types.
    for p in &pack.permit_types {
        let ctx = format!("permit type {:?}", p.id);
        if !work_type_ids.contains(&p.work_type) {
            issues.push(PackIssue::new(
                "permit_types.toml",
                format!("{ctx}: unknown work type {:?}", p.work_type.as_str()),
            ));
        }
        if p.max_duration_hours == 0 {
            issues.push(PackIssue::new(
                "permit_types.toml",
                format!("{ctx}: max_duration_hours must be > 0"),
            ));
        }
        for (transition, roles) in &p.approvals {
            for role in roles {
                if !role_ids.contains(role.as_str()) {
                    issues.push(PackIssue::new(
                        "permit_types.toml",
                        format!(
                            "{ctx}: transition {transition:?}: unknown role {:?}",
                            role.as_str()
                        ),
                    ));
                }
            }
        }
    }

    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues)
    }
}
