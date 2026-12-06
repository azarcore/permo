//! Several packs active on one site.

use std::collections::{BTreeMap, BTreeSet};

use permo_core::{ControlKindId, CourseId, HazardTag, PackRef, RoleId, WorkTypeId};

use crate::schema::{
    ControlDef, CourseDef, HazardDef, MatrixRule, MatrixVerdict, OverrideRules, Pack,
    PermitTypeDef, RoleDef, SignableAction, StatementDef, Vocabulary, WorkTypeDef,
};
use crate::validate::{PackIssue, check_conditional_not_empty, pair_key, validate};

/// Result of a work-type pair lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatrixLookup<'a> {
    Rule(&'a MatrixVerdict),
    /// Work types of different packs with no cross-matrix rule.
    CrossPackUnspecified,
    /// Same pack, both work types known, but no rule (validated packs are
    /// complete, so this indicates an internal inconsistency).
    MissingSamePack,
    /// Either work type is not defined by any loaded pack.
    Unknown,
}

type Pair = (WorkTypeId, WorkTypeId);

#[derive(Clone, Debug)]
pub struct PackSet {
    packs: Vec<Pack>,
    refs: Vec<PackRef>,
    work_types: BTreeMap<WorkTypeId, (usize, usize)>,
    same_pack: BTreeMap<Pair, MatrixVerdict>,
    cross: BTreeMap<Pair, MatrixVerdict>,
}

fn merge_verdict(a: &MatrixVerdict, b: &MatrixVerdict) -> MatrixVerdict {
    match (a, b) {
        (MatrixVerdict::Forbidden, _) | (_, MatrixVerdict::Forbidden) => MatrixVerdict::Forbidden,
        (
            MatrixVerdict::Conditional { controls: x },
            MatrixVerdict::Conditional { controls: y },
        ) => MatrixVerdict::Conditional {
            controls: x.union(y).cloned().collect(),
        },
        (c @ MatrixVerdict::Conditional { .. }, _) | (_, c @ MatrixVerdict::Conditional { .. }) => {
            c.clone()
        }
        _ => MatrixVerdict::Allowed,
    }
}

impl PackSet {
    pub fn new(
        packs: Vec<Pack>,
        vocab: &Vocabulary,
        cross_matrix: Vec<MatrixRule>,
    ) -> Result<PackSet, Vec<PackIssue>> {
        let mut issues = Vec::new();
        let mut ids = BTreeSet::new();
        for p in &packs {
            if let Err(mut i) = validate(p, vocab) {
                for issue in &mut i {
                    issue.file = format!("{}/{}", p.manifest.id, issue.file);
                }
                issues.append(&mut i);
            }
            if !ids.insert(p.manifest.id.as_str()) {
                issues.push(PackIssue::new(
                    "pack.toml",
                    format!("duplicate pack id {:?}", p.manifest.id),
                ));
            }
        }

        // A control kind may be defined by several packs only when every
        // definition is identical, so the confirming role and validity are
        // never ambiguous.
        let mut first_def: BTreeMap<&str, (&str, &ControlDef)> = BTreeMap::new();
        for p in &packs {
            for c in &p.controls {
                let pack_id = p.manifest.id.as_str();
                match first_def.get(c.kind.as_str()) {
                    None => {
                        first_def.insert(c.kind.as_str(), (pack_id, c));
                    }
                    // The whole definitions are compared, so a field added
                    // to `ControlDef` later can never be silently ignored;
                    // the message then names the first differing field.
                    Some((other_id, other)) if *other_id != pack_id && *other != c => {
                        let field = if other.confirm_role != c.confirm_role {
                            "confirm_role"
                        } else if other.valid_for_minutes != c.valid_for_minutes {
                            "valid_for_minutes"
                        } else {
                            "definition"
                        };
                        issues.push(PackIssue::new(
                            "controls.toml",
                            format!(
                                "control kind {:?} is defined differently by packs {:?} and {:?}: {field} differs",
                                c.kind.as_str(),
                                other_id,
                                pack_id
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }

        // Likewise a statement for one action: identical definitions merge,
        // differing ones would make the signed text ambiguous.
        let mut first_stmt: BTreeMap<SignableAction, (&str, &StatementDef)> = BTreeMap::new();
        for p in &packs {
            for s in &p.statements {
                let pack_id = p.manifest.id.as_str();
                match first_stmt.get(&s.action) {
                    None => {
                        first_stmt.insert(s.action, (pack_id, s));
                    }
                    Some((other_id, other)) if *other_id != pack_id && *other != s => {
                        let field = if other.id != s.id {
                            "id"
                        } else if other.version != s.version {
                            "version"
                        } else if other.text != s.text {
                            "text"
                        } else {
                            "definition"
                        };
                        issues.push(PackIssue::new(
                            "statements.toml",
                            format!(
                                "statement for action {:?} is defined differently by packs {:?} and {:?}: {field} differs",
                                s.action, other_id, pack_id
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }

        // One statement id names exactly one action across packs.
        let mut id_action: BTreeMap<&str, (&str, SignableAction)> = BTreeMap::new();
        for p in &packs {
            for s in &p.statements {
                let pack_id = p.manifest.id.as_str();
                match id_action.get(s.id.as_str()) {
                    None => {
                        id_action.insert(s.id.as_str(), (pack_id, s.action));
                    }
                    Some((other_id, action)) if *action != s.action => {
                        issues.push(PackIssue::new(
                            "statements.toml",
                            format!(
                                "statement id {:?} is used for different actions by packs {:?} and {:?}",
                                s.id, other_id, pack_id
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }

        // And a course: packs defining one agree, so its validity is never
        // ambiguous.
        let mut first_course: BTreeMap<&str, (&str, &CourseDef)> = BTreeMap::new();
        for p in &packs {
            for c in &p.courses {
                let pack_id = p.manifest.id.as_str();
                match first_course.get(c.id.as_str()) {
                    None => {
                        first_course.insert(c.id.as_str(), (pack_id, c));
                    }
                    Some((other_id, other)) if *other_id != pack_id && *other != c => {
                        let field = if other.name != c.name {
                            "name"
                        } else {
                            "valid_for_months"
                        };
                        issues.push(PackIssue::new(
                            "courses.toml",
                            format!(
                                "course {:?} is defined differently by packs {:?} and {:?}: {field} differs",
                                c.id.as_str(),
                                other_id,
                                pack_id
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }

        let mut work_types = BTreeMap::new();
        let mut same_pack = BTreeMap::new();
        for (pi, p) in packs.iter().enumerate() {
            for (wi, w) in p.work_types.iter().enumerate() {
                work_types.entry(w.id.clone()).or_insert((pi, wi));
            }
            for r in &p.matrix {
                same_pack
                    .entry(pair_key(&r.a, &r.b))
                    .or_insert_with(|| r.verdict.clone());
            }
        }

        let mut cross = BTreeMap::new();
        let known_controls: BTreeSet<&str> = packs
            .iter()
            .flat_map(|p| p.controls.iter())
            .map(|c| c.kind.as_str())
            .collect();
        for r in cross_matrix {
            let ctx = format!("cross rule ({}, {})", r.a.as_str(), r.b.as_str());
            let pa = work_types.get(&r.a).map(|(pi, _)| *pi);
            let pb = work_types.get(&r.b).map(|(pi, _)| *pi);
            match (pa, pb) {
                (Some(x), Some(y)) if x != y => {}
                (Some(_), Some(_)) => {
                    issues.push(PackIssue::new(
                        "cross-matrix",
                        format!("{ctx}: work types must belong to different packs"),
                    ));
                    continue;
                }
                _ => {
                    issues.push(PackIssue::new(
                        "cross-matrix",
                        format!("{ctx}: unknown work type"),
                    ));
                    continue;
                }
            }
            check_conditional_not_empty(&r.verdict, "cross-matrix", &ctx, &mut issues);
            if let MatrixVerdict::Conditional { controls } = &r.verdict {
                for c in controls {
                    if !known_controls.contains(c.kind.as_str()) {
                        issues.push(PackIssue::new(
                            "cross-matrix",
                            format!(
                                "{ctx}: control kind {:?} is not defined by any pack",
                                c.kind.as_str()
                            ),
                        ));
                    }
                }
            }
            if cross.insert(pair_key(&r.a, &r.b), r.verdict).is_some() {
                issues.push(PackIssue::new(
                    "cross-matrix",
                    format!("{ctx}: duplicate rule for this pair"),
                ));
            }
        }

        if issues.is_empty() {
            let refs = packs
                .iter()
                .map(|p| PackRef {
                    id: p.manifest.id.clone(),
                    version: p.manifest.version.clone(),
                })
                .collect();
            Ok(PackSet {
                packs,
                refs,
                work_types,
                same_pack,
                cross,
            })
        } else {
            Err(issues)
        }
    }

    pub fn work_type(&self, id: &WorkTypeId) -> Option<&WorkTypeDef> {
        let (pi, wi) = self.work_types.get(id)?;
        self.packs.get(*pi)?.work_types.get(*wi)
    }

    /// Every work type, in pack order; for an id several packs define, the
    /// definition [`PackSet::work_type`] returns (the first).
    pub fn work_types(&self) -> Vec<&WorkTypeDef> {
        self.packs
            .iter()
            .enumerate()
            .flat_map(|(pi, p)| {
                p.work_types
                    .iter()
                    .enumerate()
                    .filter(move |(wi, w)| self.work_types.get(&w.id) == Some(&(pi, *wi)))
                    .map(|(_, w)| w)
            })
            .collect()
    }

    /// Merged definition across packs: component-wise max reach, most
    /// restrictive verdict (Conditional controls unioned).
    pub fn hazard(&self, tag: &HazardTag) -> Option<HazardDef> {
        let mut out: Option<HazardDef> = None;
        for h in self
            .packs
            .iter()
            .flat_map(|p| p.hazards.iter())
            .filter(|h| &h.tag == tag)
        {
            out = Some(match out {
                None => h.clone(),
                Some(m) => {
                    let mut reach = m.reach;
                    reach.horizontal = reach.horizontal.max(h.reach.horizontal);
                    reach.up = reach.up.max(h.reach.up);
                    reach.down = reach.down.max(h.reach.down);
                    reach.floors_up = reach.floors_up.max(h.reach.floors_up);
                    reach.floors_down = reach.floors_down.max(h.reach.floors_down);
                    HazardDef {
                        tag: m.tag,
                        reach,
                        verdict: merge_verdict(&m.verdict, &h.verdict),
                    }
                }
            });
        }
        out
    }

    pub fn matrix(&self, a: &WorkTypeId, b: &WorkTypeId) -> MatrixLookup<'_> {
        if !self.work_types.contains_key(a) || !self.work_types.contains_key(b) {
            return MatrixLookup::Unknown;
        }
        let key = pair_key(a, b);
        let same = matches!((a.pack(), b.pack()), (Some(x), Some(y)) if x == y);
        if same {
            match self.same_pack.get(&key) {
                Some(v) => MatrixLookup::Rule(v),
                None => MatrixLookup::MissingSamePack,
            }
        } else {
            match self.cross.get(&key) {
                Some(v) => MatrixLookup::Rule(v),
                None => MatrixLookup::CrossPackUnspecified,
            }
        }
    }

    /// The definition of `kind`; packs defining it agree (checked in `new`).
    pub fn control(&self, kind: &ControlKindId) -> Option<&ControlDef> {
        self.packs
            .iter()
            .flat_map(|p| p.controls.iter())
            .find(|c| &c.kind == kind)
    }

    /// Every control kind's definition, in pack order: the one
    /// [`PackSet::control`] returns for it (the first).
    pub fn controls(&self) -> Vec<&ControlDef> {
        let mut seen = BTreeSet::new();
        self.packs
            .iter()
            .flat_map(|p| p.controls.iter())
            .filter(|c| seen.insert(&c.kind))
            .collect()
    }

    /// The definition of course `id`; packs defining it agree (checked in `new`).
    pub fn course(&self, id: &CourseId) -> Option<&CourseDef> {
        self.packs
            .iter()
            .flat_map(|p| p.courses.iter())
            .find(|c| &c.id == id)
    }

    /// Every course's definition, in id order: the one
    /// [`PackSet::course`] returns for it.
    pub fn courses(&self) -> Vec<&CourseDef> {
        let mut by_id: BTreeMap<&CourseId, &CourseDef> = BTreeMap::new();
        for c in self.packs.iter().flat_map(|p| p.courses.iter()) {
            by_id.entry(&c.id).or_insert(c);
        }
        by_id.into_values().collect()
    }

    /// Every role the active packs define, in id order.
    pub fn role_ids(&self) -> BTreeSet<RoleId> {
        self.packs
            .iter()
            .flat_map(|p| p.roles.iter().map(|r| r.id.clone()))
            .collect()
    }

    /// The definition of role `id` in the first active pack that defines
    /// it.
    pub fn role(&self, id: &RoleId) -> Option<&RoleDef> {
        self.packs
            .iter()
            .flat_map(|p| p.roles.iter())
            .find(|r| &r.id == id)
    }

    /// Every course the role requires, unioned across the active packs.
    pub fn role_requires(&self, role: &RoleId) -> BTreeSet<CourseId> {
        self.packs
            .iter()
            .flat_map(|p| p.roles.iter())
            .filter(|r| &r.id == role)
            .flat_map(|r| r.requires.iter().cloned())
            .collect()
    }

    /// The statement for `action` with the pack that defines it; packs
    /// defining one agree (checked in `new`).
    pub fn statement(&self, action: SignableAction) -> Option<(&PackRef, &StatementDef)> {
        self.packs.iter().zip(self.refs.iter()).find_map(|(p, r)| {
            p.statements
                .iter()
                .find(|s| s.action == action)
                .map(|s| (r, s))
        })
    }

    /// The active statement of every action that has one, in action order:
    /// the one [`PackSet::statement`] returns for it.
    pub fn statements(&self) -> Vec<(&PackRef, &StatementDef)> {
        let mut by_action: BTreeMap<SignableAction, (&PackRef, &StatementDef)> = BTreeMap::new();
        for (p, r) in self.packs.iter().zip(self.refs.iter()) {
            for s in &p.statements {
                by_action.entry(s.action).or_insert((r, s));
            }
        }
        by_action.into_values().collect()
    }

    /// Strictest override rules across packs: the minimum of the maximum
    /// minutes and the union of categories. `None` if no pack defines any.
    pub fn override_rules(&self) -> Option<OverrideRules> {
        let mut out: Option<OverrideRules> = None;
        for o in self.packs.iter().filter_map(|p| p.overrides.as_ref()) {
            out = Some(match out {
                None => o.clone(),
                Some(mut m) => {
                    m.max_override_minutes = m.max_override_minutes.min(o.max_override_minutes);
                    m.categories.extend(o.categories.iter().cloned());
                    m
                }
            });
        }
        out
    }

    /// `id` is namespaced: `"<pack-id>/<permit-type-id>"`.
    pub fn permit_type(&self, id: &str) -> Option<(&PackRef, &PermitTypeDef)> {
        let (pack_id, local) = id.split_once('/')?;
        let idx = self.packs.iter().position(|p| p.manifest.id == pack_id)?;
        let pack = self.packs.get(idx)?;
        let pt = pack.permit_types.iter().find(|p| p.id == local)?;
        self.refs.get(idx).map(|r| (r, pt))
    }

    /// Every permit type with the pack that defines it, in pack order; for
    /// a local id a pack defines twice, the definition
    /// [`PackSet::permit_type`] returns (the first). Its namespaced id is
    /// `"<pack-id>/<permit-type-id>"`.
    pub fn permit_types(&self) -> Vec<(&PackRef, &PermitTypeDef)> {
        self.packs
            .iter()
            .zip(self.refs.iter())
            .flat_map(|(p, r)| {
                let mut seen = BTreeSet::new();
                p.permit_types
                    .iter()
                    .filter(move |pt| seen.insert(pt.id.as_str()))
                    .map(move |pt| (r, pt))
            })
            .collect()
    }

    pub fn refs(&self) -> Vec<PackRef> {
        self.refs.clone()
    }

    /// The first pack, in pack order, that defines gases, with its ref.
    /// The site runtime's activation refuses sets where more than one pack
    /// defines gases (ruling P2).
    pub fn gas_pack(&self) -> Option<(&PackRef, &Pack)> {
        self.gas_packs().into_iter().next()
    }

    /// Every pack that defines gases, with its ref, in pack order.
    pub fn gas_packs(&self) -> Vec<(&PackRef, &Pack)> {
        self.packs
            .iter()
            .zip(self.refs.iter())
            .filter(|(p, _)| !p.gases.is_empty())
            .map(|(p, r)| (r, p))
            .collect()
    }
}
