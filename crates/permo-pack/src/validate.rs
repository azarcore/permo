//! Pack validation: a broken rule set must never be allowed to decide.

use std::collections::BTreeSet;
use std::fmt;

use permo_core::{AREA_CLOSED, HazardTag, WorkTypeId};

use crate::schema::{
    EvidenceKind, GasTestRule, ISOLATION_AUTHORITY, IsolationRule, MatrixVerdict, Pack,
    SignableAction, Vocabulary,
};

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

/// A `conditional` verdict must list at least one control: an empty one would
/// let the work proceed with nothing to confirm, i.e. behave like `allowed`.
pub(crate) fn check_conditional_not_empty(
    verdict: &MatrixVerdict,
    file: &str,
    ctx: &str,
    issues: &mut Vec<PackIssue>,
) {
    if let MatrixVerdict::Conditional { controls } = verdict
        && controls.is_empty()
    {
        issues.push(PackIssue::new(
            file,
            format!("{ctx}: verdict \"conditional\" lists no controls"),
        ));
    }
}

/// Reports every id that occurs more than once in `ids`, once per id.
fn check_unique<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    file: &str,
    what: &str,
    issues: &mut Vec<PackIssue>,
) {
    let mut seen = BTreeSet::new();
    let mut reported = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) && reported.insert(id) {
            issues.push(PackIssue::new(file, format!("duplicate {what} id {id:?}")));
        }
    }
}

fn check_verdict_controls(
    verdict: &MatrixVerdict,
    kinds: &BTreeSet<&str>,
    file: &str,
    ctx: &str,
    issues: &mut Vec<PackIssue>,
) {
    check_conditional_not_empty(verdict, file, ctx, issues);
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

/// Statements: unique ids, sane versions and text, and exactly one statement
/// for every signable action the pack can reach: always `activate_packs`,
/// `override` with override rules, and the permit types' actions.
fn check_statements(pack: &Pack, issues: &mut Vec<PackIssue>) {
    const FILE: &str = "statements.toml";
    check_unique(
        pack.statements.iter().map(|s| s.id.as_str()),
        FILE,
        "statement",
        issues,
    );
    for s in &pack.statements {
        let ctx = format!("statement {:?}", s.id);
        if s.version == 0 {
            issues.push(PackIssue::new(FILE, format!("{ctx}: version must be >= 1")));
        }
        let len = s.text.chars().count();
        if s.text.trim().is_empty() || !(1..=2000).contains(&len) {
            issues.push(PackIssue::new(
                FILE,
                format!("{ctx}: text must be 1..=2000 characters and not blank (is {len})"),
            ));
        }
    }
    let mut count: std::collections::BTreeMap<SignableAction, usize> =
        std::collections::BTreeMap::new();
    for s in &pack.statements {
        *count.entry(s.action).or_default() += 1;
    }
    for (action, n) in &count {
        if *n > 1 {
            issues.push(PackIssue::new(
                FILE,
                format!("action {action:?} has more than one statement"),
            ));
        }
    }
    // Every pack can be activated, and activation is signed with the
    // statement of the active packs (ruling S22): without one, every later
    // activation of the site would be recorded as StatementMismatch.
    let mut required: BTreeSet<SignableAction> = BTreeSet::from([SignableAction::ActivatePacks]);
    // Override rules (or the role) are a signable path even without permit types.
    if pack.overrides.is_some()
        || pack
            .roles
            .iter()
            .any(|r| r.id.as_str() == "override-authority")
    {
        required.insert(SignableAction::Override);
    }
    if !pack.permit_types.is_empty() {
        required.extend([
            SignableAction::ConfirmControl,
            SignableAction::AcceptHandover,
            SignableAction::WithdrawHandover,
        ]);
    }
    // Isolation actions are signable once the pack has the role or needs one.
    if pack
        .roles
        .iter()
        .any(|r| r.id.as_str() == ISOLATION_AUTHORITY)
        || pack
            .permit_types
            .iter()
            .any(|p| p.isolation == IsolationRule::Required)
    {
        required.extend([
            SignableAction::DefineSystem,
            SignableAction::RetireSystem,
            SignableAction::PlanIsolation,
            SignableAction::LockPoint,
            SignableAction::VerifyIsolation,
            SignableAction::JoinIsolation,
            SignableAction::LeaveIsolation,
            SignableAction::RemoveIsolation,
            SignableAction::ReportIsolationLost,
        ]);
    }
    if !pack.gases.is_empty() {
        required.extend([SignableAction::RecordGasTest, SignableAction::ReportGas]);
    }
    if !pack.courses.is_empty() {
        required.extend([
            SignableAction::RecordTraining,
            SignableAction::WithdrawTraining,
        ]);
    }
    for p in &pack.permit_types {
        required.extend(p.approvals.keys().map(|t| SignableAction::from(*t)));
    }
    for action in required {
        if !count.contains_key(&action) {
            issues.push(PackIssue::new(
                FILE,
                format!("action {action:?} has no statement"),
            ));
        }
    }
}

/// Gases: unique ids, at least one limit each, known tags; the evidence
/// control, its settings and the permit types that require a test agree.
fn check_gases(pack: &Pack, vocab: &Vocabulary, issues: &mut Vec<PackIssue>) {
    const FILE: &str = "gases.toml";
    check_unique(
        pack.gases.iter().map(|g| g.id.as_str()),
        FILE,
        "gas",
        issues,
    );
    for g in &pack.gases {
        let ctx = format!("gas {:?}", g.id.as_str());
        if g.low.is_none() && g.high.is_none() {
            issues.push(PackIssue::new(
                FILE,
                format!("{ctx}: needs a low or a high limit"),
            ));
        }
        for l in [&g.low, &g.high].into_iter().flatten() {
            check_tag(
                pack.manifest.id.as_str(),
                vocab,
                &l.raises,
                FILE,
                &ctx,
                issues,
            );
        }
        if let (Some(lo), Some(hi)) = (&g.low, &g.high)
            && lo.value > hi.value
        {
            issues.push(PackIssue::new(
                FILE,
                format!("{ctx}: low limit is above the high limit"),
            ));
        }
    }
    if !pack.gases.is_empty() && pack.gas_test.is_none() {
        issues.push(PackIssue::new(
            FILE,
            "gases are defined but [gas_test] settings are missing",
        ));
    }
    if pack.gas_test.is_some_and(|s| s.valid_for_minutes == 0) {
        issues.push(PackIssue::new(
            FILE,
            "gas_test valid_for_minutes must be > 0",
        ));
    }
    let evidence: Vec<&str> = pack
        .controls
        .iter()
        .filter(|c| c.evidence == Some(EvidenceKind::GasTest))
        .map(|c| c.kind.as_str())
        .collect();
    if evidence.len() > 1 {
        issues.push(PackIssue::new(
            "controls.toml",
            format!("more than one control has evidence = \"gas-test\": {evidence:?}"),
        ));
    }
    if !evidence.is_empty() && pack.gases.is_empty() {
        issues.push(PackIssue::new(
            "controls.toml",
            "a control has evidence = \"gas-test\" but the pack defines no gases",
        ));
    }
    for p in &pack.permit_types {
        if p.gas_test == GasTestRule::Required && evidence.len() != 1 {
            issues.push(PackIssue::new(
                "permit_types.toml",
                format!(
                    "permit type {:?}: gas_test is required but the pack has {} controls with evidence = \"gas-test\" (need exactly one)",
                    p.id,
                    evidence.len()
                ),
            ));
        }
    }
}

/// Courses: unique ids, a positive validity; role and holder requirements
/// name courses of this pack.
fn check_courses(pack: &Pack, issues: &mut Vec<PackIssue>) {
    const FILE: &str = "courses.toml";
    check_unique(
        pack.courses.iter().map(|c| c.id.as_str()),
        FILE,
        "course",
        issues,
    );
    for c in &pack.courses {
        if c.valid_for_months == Some(0) {
            issues.push(PackIssue::new(
                FILE,
                format!("course {:?}: valid_for_months must be > 0", c.id.as_str()),
            ));
        }
    }
    let known: BTreeSet<&str> = pack.courses.iter().map(|c| c.id.as_str()).collect();
    for r in &pack.roles {
        for c in r.requires.iter().filter(|c| !known.contains(c.as_str())) {
            issues.push(PackIssue::new(
                "roles.toml",
                format!(
                    "role {:?}: requires unknown course {:?}",
                    r.id.as_str(),
                    c.as_str()
                ),
            ));
        }
    }
    for p in &pack.permit_types {
        for c in p
            .holder_requires
            .iter()
            .filter(|c| !known.contains(c.as_str()))
        {
            issues.push(PackIssue::new(
                "permit_types.toml",
                format!(
                    "permit type {:?}: holder_requires unknown course {:?}",
                    p.id,
                    c.as_str()
                ),
            ));
        }
    }
}

/// `overrides.toml` and the `override-authority` role stand or fall together.
fn check_overrides(pack: &Pack, issues: &mut Vec<PackIssue>) {
    const FILE: &str = "overrides.toml";
    let has_role = pack
        .roles
        .iter()
        .any(|r| r.id.as_str() == "override-authority");
    match (&pack.overrides, has_role) {
        (None, true) => issues.push(PackIssue::new(
            FILE,
            "role \"override-authority\" is defined but overrides.toml is missing",
        )),
        (Some(_), false) => issues.push(PackIssue::new(
            FILE,
            "overrides.toml exists but role \"override-authority\" is not defined in roles.toml",
        )),
        _ => {}
    }
    if let Some(o) = &pack.overrides {
        if o.max_override_minutes == 0 {
            issues.push(PackIssue::new(FILE, "max_override_minutes must be > 0"));
        }
        if o.categories.is_empty() {
            issues.push(PackIssue::new(FILE, "categories must not be empty"));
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

    // Ids are unique within their file: a duplicate would silently first-win.
    check_unique(
        pack.work_types.iter().map(|w| w.id.as_str()),
        "work_types.toml",
        "work type",
        &mut issues,
    );
    check_unique(
        pack.hazards.iter().map(|h| h.tag.as_str()),
        "hazards.toml",
        "hazard tag",
        &mut issues,
    );
    check_unique(
        pack.controls.iter().map(|c| c.kind.as_str()),
        "controls.toml",
        "control kind",
        &mut issues,
    );
    check_unique(
        pack.roles.iter().map(|r| r.id.as_str()),
        "roles.toml",
        "role",
        &mut issues,
    );
    check_unique(
        pack.permit_types.iter().map(|p| p.id.as_str()),
        "permit_types.toml",
        "permit type",
        &mut issues,
    );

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
        // An allowed or conditional area-closed would make closures a no-op.
        if h.tag.as_str() == AREA_CLOSED && h.verdict != MatrixVerdict::Forbidden {
            issues.push(PackIssue::new(
                "hazards.toml",
                format!("{ctx}: verdict must be \"forbidden\""),
            ));
        }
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
        if p.isolation == IsolationRule::Required && !role_ids.contains(ISOLATION_AUTHORITY) {
            issues.push(PackIssue::new(
                "permit_types.toml",
                format!(
                    "{ctx}: isolation is required but the pack has no {ISOLATION_AUTHORITY} role"
                ),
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

    check_gases(pack, vocab, &mut issues);
    check_courses(pack, &mut issues);
    check_statements(pack, &mut issues);
    check_overrides(pack, &mut issues);

    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues)
    }
}
