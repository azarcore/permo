#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use std::path::PathBuf;

use permo_core::{ControlKindId, HazardTag, WorkTypeId};
use permo_pack::{MatrixLookup, MatrixVerdict, PackSet, load_pack, load_vocabulary};

fn packs_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs"))
}

#[test]
fn shipped_packs_validate() {
    let root = packs_dir();
    let vocab = load_vocabulary(&root.join("_vocabulary/hazards.toml")).unwrap();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "_vocabulary"))
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    for dir in &dirs {
        let pack = load_pack(dir).unwrap();
        let set = PackSet::new(vec![pack], &vocab, vec![])
            .unwrap_or_else(|e| panic!("{}: {e:?}", dir.display()));

        if dir.ends_with("facility-maintenance") {
            let wt = |l: &str| WorkTypeId::namespaced("facility-maintenance", l);
            assert!(matches!(
                set.matrix(&wt("hot-work"), &wt("gas-line-work")),
                MatrixLookup::Rule(MatrixVerdict::Forbidden)
            ));
            match set.matrix(&wt("hot-work"), &wt("hot-work")) {
                MatrixLookup::Rule(MatrixVerdict::Conditional { controls }) => {
                    assert!(
                        controls
                            .iter()
                            .any(|c| c.kind == ControlKindId::new("fire-watch"))
                    );
                }
                _ => panic!("hot-work x hot-work must be conditional"),
            }
            let sparks = set.hazard(&HazardTag::new("sparks")).unwrap();
            assert_eq!(sparks.reach.horizontal, 11.0);
            assert_eq!(sparks.reach.floors_down, 1);
        }
    }
}
