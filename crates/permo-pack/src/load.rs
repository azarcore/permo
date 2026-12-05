//! Loads a pack directory into a [`Pack`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use permo_core::{AREA_CLOSED, HazardTag, WorkTypeId};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::schema::{
    ControlDef, CourseDef, GasDef, GasTestSettings, HazardDef, MatrixRule, OverrideRules, Pack,
    PackManifest, PermitTypeDef, RoleDef, StatementDef, Vocabulary, VocabularyFile, WorkTypeDef,
};

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("{}: cannot read: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error("{}: invalid local id {id:?} (must be non-empty and contain no '/')", path.display())]
    InvalidId { path: PathBuf, id: String },
}

/// Pack file name (for example `"pack.toml"`) to file content.
pub type PackSources = BTreeMap<String, String>;

const PACK_FILES: [&str; 7] = [
    "pack.toml",
    "hazards.toml",
    "work_types.toml",
    "matrix.toml",
    "controls.toml",
    "roles.toml",
    "permit_types.toml",
];

/// Optional pack files; absent means no statements / no override rules / no gases / no courses.
const OPTIONAL_PACK_FILES: [&str; 4] = [
    "statements.toml",
    "overrides.toml",
    "gases.toml",
    "courses.toml",
];

fn parse<T: DeserializeOwned>(name: &str, text: &str) -> Result<T, PackError> {
    toml::from_str(text).map_err(|e| PackError::Parse {
        path: PathBuf::from(name),
        message: e.to_string(),
    })
}

fn read<T: DeserializeOwned>(sources: &PackSources, name: &str) -> Result<T, PackError> {
    let text = sources.get(name).ok_or_else(|| PackError::Io {
        path: PathBuf::from(name),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "required pack file missing"),
    })?;
    parse(name, text)
}

/// Parses a vocabulary TOML text. `name` is used only in error messages.
pub fn load_vocabulary_from_str(name: &str, toml: &str) -> Result<Vocabulary, PackError> {
    let file: VocabularyFile = parse(name, toml)?;
    Ok(Vocabulary {
        tags: file.hazard.into_iter().map(|e| e.tag).collect(),
    })
}

pub fn load_vocabulary(path: &Path) -> Result<Vocabulary, PackError> {
    let text = std::fs::read_to_string(path).map_err(|source| PackError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    load_vocabulary_from_str(&path.display().to_string(), &text)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HazardsFile {
    #[serde(default)]
    hazard: Vec<HazardDef>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkTypesFile {
    #[serde(default)]
    work_type: Vec<WorkTypeDef>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MatrixFile {
    #[serde(default)]
    rule: Vec<MatrixRule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlsFile {
    #[serde(default)]
    control: Vec<ControlDef>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RolesFile {
    #[serde(default)]
    role: Vec<RoleDef>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PermitTypesFile {
    #[serde(default)]
    permit_type: Vec<PermitTypeDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatementsFile {
    #[serde(default)]
    statement: Vec<StatementDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GasesFile {
    #[serde(default)]
    gas: Vec<GasDef>,
    #[serde(default)]
    gas_test: Option<GasTestSettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CoursesFile {
    #[serde(default)]
    course: Vec<CourseDef>,
}

fn namespace(pack: &str, local: &WorkTypeId, file: &str) -> Result<WorkTypeId, PackError> {
    let l = local.as_str();
    if l.is_empty() || l.contains('/') {
        return Err(PackError::InvalidId {
            path: PathBuf::from(file),
            id: l.to_string(),
        });
    }
    Ok(WorkTypeId::namespaced(pack, l))
}

/// Reads the seven required pack files from `dir` (a missing one is an error)
/// plus `statements.toml`, `overrides.toml` and `gases.toml` when present.
pub fn read_pack_sources(dir: &Path) -> Result<PackSources, PackError> {
    let mut sources = PackSources::new();
    for name in PACK_FILES {
        let path = dir.join(name);
        let text =
            std::fs::read_to_string(&path).map_err(|source| PackError::Io { path, source })?;
        sources.insert(name.to_string(), text);
    }
    for name in OPTIONAL_PACK_FILES {
        let path = dir.join(name);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                sources.insert(name.to_string(), text);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(PackError::Io { path, source }),
        }
    }
    Ok(sources)
}

/// Loads `pack.toml`, `hazards.toml`, `work_types.toml`, `matrix.toml`,
/// `controls.toml`, `roles.toml` and `permit_types.toml` (and the optional
/// `statements.toml`, `overrides.toml` and `gases.toml`) from `dir`.
pub fn load_pack(dir: &Path) -> Result<Pack, PackError> {
    load_pack_from_sources(&read_pack_sources(dir)?)
}

/// Loads a pack from in-memory file contents keyed by file name. All seven
/// files are required, `statements.toml`, `overrides.toml` and `gases.toml` are optional, and
/// no other file name is accepted.
pub fn load_pack_from_sources(sources: &PackSources) -> Result<Pack, PackError> {
    if let Some(extra) = sources
        .keys()
        .find(|k| !PACK_FILES.contains(&k.as_str()) && !OPTIONAL_PACK_FILES.contains(&k.as_str()))
    {
        return Err(PackError::Parse {
            path: PathBuf::from(extra),
            message: "unknown pack file".to_string(),
        });
    }
    let manifest: PackManifest = read(sources, "pack.toml")?;
    let hazards = read::<HazardsFile>(sources, "hazards.toml")?.hazard;

    let mut work_types = read::<WorkTypesFile>(sources, "work_types.toml")?.work_type;
    for wt in &mut work_types {
        wt.id = namespace(&manifest.id, &wt.id, "work_types.toml")?;
        wt.sensitive_to.insert(HazardTag::new(AREA_CLOSED));
    }

    let mut matrix = read::<MatrixFile>(sources, "matrix.toml")?.rule;
    for r in &mut matrix {
        r.a = namespace(&manifest.id, &r.a, "matrix.toml")?;
        r.b = namespace(&manifest.id, &r.b, "matrix.toml")?;
    }

    let controls = read::<ControlsFile>(sources, "controls.toml")?.control;
    let roles = read::<RolesFile>(sources, "roles.toml")?.role;

    let mut permit_types = read::<PermitTypesFile>(sources, "permit_types.toml")?.permit_type;
    for p in &mut permit_types {
        p.work_type = namespace(&manifest.id, &p.work_type, "permit_types.toml")?;
    }

    let statements = match sources.get("statements.toml") {
        Some(_) => read::<StatementsFile>(sources, "statements.toml")?.statement,
        None => Vec::new(),
    };
    let overrides = match sources.get("overrides.toml") {
        Some(_) => Some(read::<OverrideRules>(sources, "overrides.toml")?),
        None => None,
    };

    let (gases, gas_test) = match sources.get("gases.toml") {
        Some(_) => {
            let f = read::<GasesFile>(sources, "gases.toml")?;
            (f.gas, f.gas_test)
        }
        None => (Vec::new(), None),
    };
    let courses = match sources.get("courses.toml") {
        Some(_) => read::<CoursesFile>(sources, "courses.toml")?.course,
        None => Vec::new(),
    };

    Ok(Pack {
        manifest,
        hazards,
        work_types,
        matrix,
        controls,
        roles,
        permit_types,
        statements,
        overrides,
        gases,
        gas_test,
        courses,
    })
}
