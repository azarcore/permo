#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use std::path::PathBuf;

use permo_core::{HazardTag, WorkTypeId};
use permo_pack::{
    MatrixVerdict, PackError, load_pack, load_pack_from_sources, load_vocabulary, read_pack_sources,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn loads_and_namespaces() {
    let pack = load_pack(&fixture("mini")).unwrap();
    assert_eq!(pack.manifest.id, "mini");
    let ids: Vec<_> = pack.work_types.iter().map(|w| w.id.as_str()).collect();
    assert_eq!(ids, ["mini/a", "mini/b"]);
    assert_eq!(pack.matrix.len(), 3);
    assert_eq!(pack.matrix[1].a, WorkTypeId::namespaced("mini", "a"));
    assert_eq!(pack.matrix[1].b, WorkTypeId::namespaced("mini", "b"));
    assert!(matches!(
        pack.matrix[1].verdict,
        MatrixVerdict::Conditional { ref controls } if controls.len() == 1
    ));
    assert_eq!(pack.matrix[2].verdict, MatrixVerdict::Forbidden);
    assert_eq!(pack.hazards[1].verdict, MatrixVerdict::Forbidden);
    assert_eq!(pack.hazards[0].reach.floors_up, 1);
    assert_eq!(
        pack.permit_types[0].work_type,
        WorkTypeId::namespaced("mini", "a")
    );
    assert_eq!(pack.permit_types[0].approvals.len(), 10);
}

#[test]
fn area_closed_added_to_sensitivities() {
    let pack = load_pack(&fixture("mini")).unwrap();
    for wt in &pack.work_types {
        assert!(wt.sensitive_to.contains(&HazardTag::new("area-closed")));
    }
    assert!(
        pack.work_types[0]
            .sensitive_to
            .contains(&HazardTag::new("y-hazard"))
    );
}

#[test]
fn bad_toml_reports_file() {
    let err = load_pack(&fixture("broken")).unwrap_err();
    assert!(err.to_string().contains("work_types.toml"), "{err}");
}

#[test]
fn unknown_field_rejected() {
    let err = load_pack(&fixture("unknown_field")).unwrap_err();
    assert!(err.to_string().contains("work_types.toml"), "{err}");
    assert!(err.to_string().contains("bogus"), "{err}");
}

#[test]
fn local_id_with_slash_rejected() {
    let err = load_pack(&fixture("bad_id")).unwrap_err();
    assert!(matches!(err, PackError::InvalidId { .. }), "{err}");
}

#[test]
fn loads_vocabulary() {
    let v = load_vocabulary(&fixture("vocabulary.toml")).unwrap();
    assert_eq!(v.tags.len(), 3);
    assert!(v.tags.contains(&HazardTag::new("area-closed")));
}

#[test]
fn missing_file_reports_path() {
    let err = load_pack(&fixture("nonexistent")).unwrap_err();
    assert!(err.to_string().contains("pack.toml"), "{err}");
}

#[test]
fn missing_reach_rejected() {
    let err = load_pack(&fixture("no_reach")).unwrap_err();
    assert!(err.to_string().contains("hazards.toml"), "{err}");
    assert!(err.to_string().contains("reach"), "{err}");
}

#[test]
fn missing_matrix_verdict_rejected() {
    let err = load_pack(&fixture("no_verdict")).unwrap_err();
    assert!(err.to_string().contains("matrix.toml"), "{err}");
    assert!(err.to_string().contains("verdict"), "{err}");
}

#[test]
fn sources_load_equals_dir_load() {
    let dir = fixture("mini");
    let from_sources = load_pack_from_sources(&read_pack_sources(&dir).unwrap()).unwrap();
    let from_dir = load_pack(&dir).unwrap();
    assert_eq!(format!("{from_sources:?}"), format!("{from_dir:?}"));
}

#[test]
fn missing_source_file_named() {
    let mut sources = read_pack_sources(&fixture("mini")).unwrap();
    sources.remove("matrix.toml");
    let err = load_pack_from_sources(&sources).unwrap_err();
    assert!(err.to_string().contains("matrix.toml"), "{err}");
}

#[test]
fn unknown_source_file_rejected() {
    let mut sources = read_pack_sources(&fixture("mini")).unwrap();
    sources.insert("extra.toml".into(), String::new());
    let err = load_pack_from_sources(&sources).unwrap_err();
    assert!(err.to_string().contains("extra.toml"), "{err}");
}
