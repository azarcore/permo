//! Loads a pack directory into a [`Pack`].

use std::path::{Path, PathBuf};

use permo_core::{AREA_CLOSED, HazardTag, WorkTypeId};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::schema::{
    ControlDef, HazardDef, MatrixRule, Pack, PackManifest, PermitTypeDef, RoleDef, Vocabulary,
    VocabularyFile, WorkTypeDef,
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

fn read<T: DeserializeOwned>(path: &Path) -> Result<T, PackError> {
    let text = std::fs::read_to_string(path).map_err(|source| PackError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    toml::from_str(&text).map_err(|e| PackError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

pub fn load_vocabulary(path: &Path) -> Result<Vocabulary, PackError> {
    let file: VocabularyFile = read(path)?;
    Ok(Vocabulary {
        tags: file.hazard.into_iter().map(|e| e.tag).collect(),
    })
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

fn namespace(pack: &str, local: &WorkTypeId, path: &Path) -> Result<WorkTypeId, PackError> {
    let l = local.as_str();
    if l.is_empty() || l.contains('/') {
        return Err(PackError::InvalidId {
            path: path.to_path_buf(),
            id: l.to_string(),
        });
    }
    Ok(WorkTypeId::namespaced(pack, l))
}

/// Loads `pack.toml`, `hazards.toml`, `work_types.toml`, `matrix.toml`,
/// `controls.toml`, `roles.toml` and `permit_types.toml` from `dir`.
pub fn load_pack(dir: &Path) -> Result<Pack, PackError> {
    let manifest: PackManifest = read(&dir.join("pack.toml"))?;
    let hazards = read::<HazardsFile>(&dir.join("hazards.toml"))?.hazard;

    let wt_path = dir.join("work_types.toml");
    let mut work_types = read::<WorkTypesFile>(&wt_path)?.work_type;
    for wt in &mut work_types {
        wt.id = namespace(&manifest.id, &wt.id, &wt_path)?;
        wt.sensitive_to.insert(HazardTag::new(AREA_CLOSED));
    }

    let m_path = dir.join("matrix.toml");
    let mut matrix = read::<MatrixFile>(&m_path)?.rule;
    for r in &mut matrix {
        r.a = namespace(&manifest.id, &r.a, &m_path)?;
        r.b = namespace(&manifest.id, &r.b, &m_path)?;
    }

    let controls = read::<ControlsFile>(&dir.join("controls.toml"))?.control;
    let roles = read::<RolesFile>(&dir.join("roles.toml"))?.role;

    let p_path = dir.join("permit_types.toml");
    let mut permit_types = read::<PermitTypesFile>(&p_path)?.permit_type;
    for p in &mut permit_types {
        p.work_type = namespace(&manifest.id, &p.work_type, &p_path)?;
    }

    Ok(Pack {
        manifest,
        hazards,
        work_types,
        matrix,
        controls,
        roles,
        permit_types,
    })
}
