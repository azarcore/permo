use std::collections::{BTreeMap, BTreeSet};

use permo_core::ModuleId;
use permo_engine::{Constraint, Engine, EngineError};
use permo_pack::PackSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleManifest {
    pub id: ModuleId,
    pub version: semver::Version,
    pub depends_on: Vec<(ModuleId, semver::VersionReq)>,
}

/// A module contributes constraints; it can only add restriction.
pub trait Module: Send + Sync {
    fn manifest(&self) -> ModuleManifest;
    fn constraints(&self, packs: &PackSet) -> Vec<Box<dyn Constraint>>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    #[error("duplicate module {0:?}")]
    Duplicate(ModuleId),
    #[error("module {module:?} needs missing module {needs:?}")]
    Missing { module: ModuleId, needs: ModuleId },
    #[error("module {module:?} needs version {needs}, found {found}")]
    Version {
        module: ModuleId,
        needs: semver::VersionReq,
        found: semver::Version,
    },
    #[error("dependency cycle among modules {0:?}")]
    Cycle(Vec<ModuleId>),
}

pub struct ModuleRegistry {
    modules: BTreeMap<ModuleId, Box<dyn Module>>,
    order: Vec<ModuleId>,
}

impl ModuleRegistry {
    pub fn new(modules: Vec<Box<dyn Module>>) -> Result<ModuleRegistry, RegistryError> {
        let mut by_id: BTreeMap<ModuleId, (ModuleManifest, Box<dyn Module>)> = BTreeMap::new();
        for module in modules {
            let manifest = module.manifest();
            let id = manifest.id.clone();
            if by_id.contains_key(&id) {
                return Err(RegistryError::Duplicate(id));
            }
            by_id.insert(id, (manifest, module));
        }

        // Validate dependencies and build the graph.
        let mut indegree: BTreeMap<ModuleId, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<ModuleId, Vec<ModuleId>> = BTreeMap::new();
        for (id, (manifest, _)) in &by_id {
            let deps: BTreeSet<&ModuleId> = manifest.depends_on.iter().map(|(d, _)| d).collect();
            for (dep, req) in &manifest.depends_on {
                let Some((dep_manifest, _)) = by_id.get(dep) else {
                    return Err(RegistryError::Missing {
                        module: id.clone(),
                        needs: dep.clone(),
                    });
                };
                if !req.matches(&dep_manifest.version) {
                    return Err(RegistryError::Version {
                        module: id.clone(),
                        needs: req.clone(),
                        found: dep_manifest.version.clone(),
                    });
                }
            }
            indegree.insert(id.clone(), deps.len());
            for dep in deps {
                dependents.entry(dep.clone()).or_default().push(id.clone());
            }
        }

        // Kahn's algorithm; the ready set is a BTreeSet so ties break by id.
        let mut ready: BTreeSet<ModuleId> = indegree
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let mut order = Vec::with_capacity(by_id.len());
        while let Some(id) = ready.pop_first() {
            if let Some(children) = dependents.get(&id) {
                for child in children {
                    if let Some(n) = indegree.get_mut(child) {
                        *n -= 1;
                        if *n == 0 {
                            ready.insert(child.clone());
                        }
                    }
                }
            }
            order.push(id);
        }
        if order.len() != by_id.len() {
            let placed: BTreeSet<&ModuleId> = order.iter().collect();
            let cycle = by_id
                .keys()
                .filter(|id| !placed.contains(id))
                .cloned()
                .collect();
            return Err(RegistryError::Cycle(cycle));
        }

        let modules = by_id.into_iter().map(|(id, (_, m))| (id, m)).collect();
        Ok(ModuleRegistry { modules, order })
    }

    pub fn order(&self) -> &[ModuleId] {
        &self.order
    }

    pub fn build_engine(&self, packs: &PackSet) -> Result<Engine, EngineError> {
        let constraints = self
            .order
            .iter()
            .filter_map(|id| self.modules.get(id))
            .flat_map(|m| m.constraints(packs))
            .collect();
        Engine::new(constraints)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use permo_core::Verdict;
    use permo_engine::{ConstraintError, ConstraintResult, EvalContext};
    use permo_pack::{load_pack, load_vocabulary};

    use super::*;

    struct Stub {
        id: &'static str,
        version: &'static str,
        deps: Vec<(&'static str, &'static str)>,
        constraints: usize,
    }

    fn stub(id: &'static str, deps: &[&'static str]) -> Box<dyn Module> {
        Box::new(Stub {
            id,
            version: "1.2.0",
            deps: deps.iter().map(|d| (*d, "*")).collect(),
            constraints: 0,
        })
    }

    struct StubConstraint(String);

    impl Constraint for StubConstraint {
        fn id(&self) -> &str {
            &self.0
        }
        fn evaluate(&self, _ctx: &EvalContext<'_>) -> Result<ConstraintResult, ConstraintError> {
            Ok(ConstraintResult {
                verdict: Verdict::Green,
                reasons: vec![],
            })
        }
    }

    impl Module for Stub {
        fn manifest(&self) -> ModuleManifest {
            ModuleManifest {
                id: ModuleId::new(self.id),
                version: self.version.parse().unwrap(),
                depends_on: self
                    .deps
                    .iter()
                    .map(|(d, r)| (ModuleId::new(*d), r.parse().unwrap()))
                    .collect(),
            }
        }
        fn constraints(&self, _packs: &PackSet) -> Vec<Box<dyn Constraint>> {
            (0..self.constraints)
                .map(|i| {
                    Box::new(StubConstraint(format!("{}-{i}", self.id))) as Box<dyn Constraint>
                })
                .collect()
        }
    }

    fn ids(r: &ModuleRegistry) -> Vec<&str> {
        r.order().iter().map(ModuleId::as_str).collect()
    }

    #[test]
    fn orders_by_dependency() {
        let r = ModuleRegistry::new(vec![
            stub("c", &["b"]),
            stub("b", &["a"]),
            stub("a", &[]),
            stub("d", &[]),
        ])
        .unwrap();
        assert_eq!(ids(&r), ["a", "b", "c", "d"]);
    }

    #[test]
    fn missing_dependency_rejected() {
        let err = ModuleRegistry::new(vec![stub("a", &["zones"])])
            .err()
            .unwrap();
        assert_eq!(
            err,
            RegistryError::Missing {
                module: ModuleId::new("a"),
                needs: ModuleId::new("zones")
            }
        );
    }

    #[test]
    fn version_mismatch_rejected() {
        let a: Box<dyn Module> = Box::new(Stub {
            id: "a",
            version: "1.2.0",
            deps: vec![("b", ">=2.0.0")],
            constraints: 0,
        });
        let err = ModuleRegistry::new(vec![a, stub("b", &[])]).err().unwrap();
        assert_eq!(
            err,
            RegistryError::Version {
                module: ModuleId::new("a"),
                needs: ">=2.0.0".parse().unwrap(),
                found: "1.2.0".parse().unwrap()
            }
        );
    }

    #[test]
    fn cycle_rejected() {
        let err = ModuleRegistry::new(vec![stub("a", &["b"]), stub("b", &["a"]), stub("c", &[])])
            .err()
            .unwrap();
        assert_eq!(
            err,
            RegistryError::Cycle(vec![ModuleId::new("a"), ModuleId::new("b")])
        );
    }

    #[test]
    fn duplicate_rejected() {
        let err = ModuleRegistry::new(vec![stub("a", &[]), stub("a", &[])])
            .err()
            .unwrap();
        assert_eq!(err, RegistryError::Duplicate(ModuleId::new("a")));
    }

    #[test]
    fn engine_built_from_constraints() {
        const MINI: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../permo-pack/tests/fixtures/mini"
        );
        const VOCAB: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../permo-pack/tests/fixtures/vocabulary.toml"
        );
        let vocab = load_vocabulary(Path::new(VOCAB)).unwrap();
        let pack = load_pack(Path::new(MINI)).unwrap();
        let packs = PackSet::new(vec![pack], &vocab, vec![]).unwrap();

        let none = ModuleRegistry::new(vec![stub("a", &[])]).unwrap();
        assert!(matches!(
            none.build_engine(&packs),
            Err(EngineError::NoConstraints)
        ));

        let with: Box<dyn Module> = Box::new(Stub {
            id: "a",
            version: "1.0.0",
            deps: vec![],
            constraints: 2,
        });
        let r = ModuleRegistry::new(vec![with]).unwrap();
        assert!(r.build_engine(&packs).is_ok());
    }
}
