use std::collections::BTreeSet;

use permo_core::{CertificateId, Reason, ReasonCode, Verdict};
use permo_engine::{Constraint, ConstraintError, ConstraintResult, EvalContext};

const ID: &str = "isolations.live";

/// Work that needs a system live is Red while any certificate holds that
/// system (design §5.4). Reads only the request's live systems and the
/// site's held systems; advisory checks name no systems and are unaffected.
pub struct LiveNeedConstraint;

impl Constraint for LiveNeedConstraint {
    fn id(&self) -> &str {
        ID
    }

    fn evaluate(&self, ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
        let mut verdict = Verdict::Green;
        let mut reasons = Vec::new();
        let live: BTreeSet<_> = ctx.request.live_systems.iter().collect();
        for system in live {
            let Some(certificates) = ctx.held_systems.get(system) else {
                continue;
            };
            if certificates.is_empty() {
                continue;
            }
            verdict = Verdict::Red;
            reasons.push(Reason {
                code: ReasonCode::SystemLockedOut {
                    system: system.clone(),
                    certificates: certificates.clone(),
                },
                source: ID.into(),
                message: locked_out_message(system.as_str(), certificates),
                related: vec![],
            });
        }
        Ok(ConstraintResult { verdict, reasons })
    }
}

/// The message of a `SystemLockedOut` reason: "System {system} is locked
/// out under certificate {c1, c2}". The engine names the system by its id
/// (the recorded message); views name it by its display name.
pub fn locked_out_message(system: &str, certificates: &[CertificateId]) -> String {
    let ids: Vec<&str> = certificates.iter().map(|c| c.as_str()).collect();
    format!(
        "System {system} is locked out under certificate {}",
        ids.join(", ")
    )
}
