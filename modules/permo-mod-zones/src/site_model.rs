use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use permo_core::{SiteId, SpaceId};
use permo_spatial::{GeometryError, Level, LevelTable, Shape};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum ZonesError {
    #[error("cannot read site model: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot parse site model {name}: {source}")]
    Parse {
        name: String,
        source: toml::de::Error,
    },
    #[error("invalid shape for space {space:?}: {source}")]
    Shape {
        space: SpaceId,
        source: GeometryError,
    },
    #[error("duplicate space {0:?}")]
    DuplicateSpace(SpaceId),
    #[error("space {space:?} has missing parent {parent:?}")]
    MissingParent { space: SpaceId, parent: SpaceId },
    #[error("parent cycle involving space {0:?}")]
    ParentCycle(SpaceId),
    /// A new site's space id contains a character the log reserves
    /// (see [`SiteModel::check_new_site`]).
    #[error("space id {space:?} contains {ch:?}, which space ids of a new site may not contain")]
    ReservedCharacter { space: SpaceId, ch: char },
}

/// Characters a new site's space ids may not contain: recorded reason codes
/// join space ids with ',' after ':'-separated fields
/// (`atmosphere-unsafe:<tag>:<spaces>`).
pub const RESERVED_SPACE_ID_CHARS: [char; 2] = [',', ':'];

#[derive(Debug, Clone, PartialEq)]
pub struct Space {
    pub id: SpaceId,
    pub name: String,
    pub parent: Option<SpaceId>,
    pub shape: Shape,
    pub level: bool,
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SiteModel {
    pub site: SiteId,
    pub name: String,
    pub spaces: BTreeMap<SpaceId, Space>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteHeader {
    id: SiteId,
    name: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpaceEntry {
    id: SpaceId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<SpaceId>,
    #[serde(default)]
    level: bool,
    #[serde(default)]
    tags: BTreeSet<String>,
    shape: Shape,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteFile {
    site: SiteHeader,
    #[serde(default)]
    space: Vec<SpaceEntry>,
}

impl SiteModel {
    fn from_file(file: SiteFile) -> Result<SiteModel, ZonesError> {
        let mut spaces = BTreeMap::new();
        for e in file.space {
            e.shape.validate().map_err(|source| ZonesError::Shape {
                space: e.id.clone(),
                source,
            })?;
            let space = Space {
                id: e.id.clone(),
                name: e.name,
                parent: e.parent,
                shape: e.shape,
                level: e.level,
                tags: e.tags,
            };
            if spaces.insert(e.id.clone(), space).is_some() {
                return Err(ZonesError::DuplicateSpace(e.id));
            }
        }
        for space in spaces.values() {
            if let Some(parent) = &space.parent
                && !spaces.contains_key(parent)
            {
                return Err(ZonesError::MissingParent {
                    space: space.id.clone(),
                    parent: parent.clone(),
                });
            }
        }
        // Every parent exists, so a chain longer than the space count must loop.
        for space in spaces.values() {
            let mut cur = space;
            let mut steps = 0usize;
            while let Some(parent) = cur.parent.as_ref().and_then(|p| spaces.get(p)) {
                steps += 1;
                if steps > spaces.len() {
                    return Err(ZonesError::ParentCycle(space.id.clone()));
                }
                cur = parent;
            }
        }
        Ok(SiteModel {
            site: file.site.id,
            name: file.site.name,
            spaces,
        })
    }

    /// The rules only a new site's model must meet, checked when a site is
    /// created, never on replay (a recorded site keeps loading): no space
    /// id contains a [`RESERVED_SPACE_ID_CHARS`] character.
    pub fn check_new_site(&self) -> Result<(), ZonesError> {
        for id in self.spaces.keys() {
            if let Some(ch) = id
                .as_str()
                .chars()
                .find(|c| RESERVED_SPACE_ID_CHARS.contains(c))
            {
                return Err(ZonesError::ReservedCharacter {
                    space: id.clone(),
                    ch,
                });
            }
        }
        Ok(())
    }

    /// Parses and validates a site model from TOML text. `name` (for example
    /// a file name) is used only in error messages.
    pub fn from_toml_str(name: &str, toml: &str) -> Result<SiteModel, ZonesError> {
        let file = toml::from_str(toml).map_err(|source| ZonesError::Parse {
            name: name.to_string(),
            source,
        })?;
        SiteModel::from_file(file)
    }

    #[cfg(test)]
    fn to_file(&self) -> SiteFile {
        SiteFile {
            site: SiteHeader {
                id: self.site.clone(),
                name: self.name.clone(),
            },
            space: self
                .spaces
                .values()
                .map(|s| SpaceEntry {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    parent: s.parent.clone(),
                    level: s.level,
                    tags: s.tags.clone(),
                    shape: s.shape.clone(),
                })
                .collect(),
        }
    }

    /// Level table from spaces with `level = true` (z range of their AABB).
    pub fn levels(&self) -> Result<LevelTable, GeometryError> {
        let levels = self
            .spaces
            .values()
            .filter(|s| s.level)
            .map(|s| {
                let b = s.shape.aabb();
                Level {
                    space: s.id.clone(),
                    z_min: b.min.z,
                    z_max: b.max.z,
                }
            })
            .collect();
        LevelTable::new(levels)
    }

    pub fn space_shape(&self, id: &SpaceId) -> Option<&Shape> {
        self.spaces.get(id).map(|s| &s.shape)
    }
}

/// Loads and validates a site model from TOML (`[site]` + `[[space]]`).
pub fn load_site_model(path: &Path) -> Result<SiteModel, ZonesError> {
    let text = std::fs::read_to_string(path)?;
    SiteModel::from_toml_str(&path.display().to_string(), &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/sites/demo-building.toml")
    }

    const BOX: &str =
        r#"{ type = "box", min = { x = 0, y = 0, z = 0 }, max = { x = 1, y = 1, z = 1 } }"#;

    fn doc(spaces: &[(&str, Option<&str>)]) -> String {
        let mut s = String::from("[site]\nid = \"t\"\nname = \"T\"\n");
        for (id, parent) in spaces {
            s.push_str(&format!("[[space]]\nid = \"{id}\"\nname = \"{id}\"\n"));
            if let Some(p) = parent {
                s.push_str(&format!("parent = \"{p}\"\n"));
            }
            s.push_str(&format!("shape = {BOX}\n"));
        }
        s
    }

    #[test]
    fn loads_demo_building() {
        let m = load_site_model(&demo_path()).unwrap();
        assert_eq!(m.site, SiteId::new("demo"));
        assert_eq!(m.spaces.len(), 8);
        let levels = m.levels().unwrap();
        assert_eq!(levels.extend_down(5.0, 1), 0.0);
        let count = m.spaces.values().filter(|s| s.level).count();
        assert_eq!(count, 3);
        assert!(m.space_shape(&SpaceId::new("L3-roof-access")).is_some());
        assert!(m.space_shape(&SpaceId::new("nope")).is_none());
    }

    #[test]
    fn site_model_from_str_equals_file() {
        let text = std::fs::read_to_string(demo_path()).unwrap();
        let from_str = SiteModel::from_toml_str("demo-building.toml", &text).unwrap();
        assert_eq!(from_str, load_site_model(&demo_path()).unwrap());
    }

    #[test]
    fn demo_building_round_trips_through_serde() {
        let m = load_site_model(&demo_path()).unwrap();
        let text = toml::to_string(&m.to_file()).unwrap();
        let again = SiteModel::from_toml_str("t", &text).unwrap();
        assert_eq!(m, again);
    }

    #[test]
    fn unknown_fields_rejected() {
        let text = format!("{}bogus = 1\n", doc(&[("a", None)]));
        assert!(matches!(
            SiteModel::from_toml_str("t", &text),
            Err(ZonesError::Parse { .. })
        ));
    }

    #[test]
    fn missing_parent_rejected() {
        let r = SiteModel::from_toml_str("t", &doc(&[("a", Some("ghost"))]));
        assert!(matches!(r, Err(ZonesError::MissingParent { .. })));
    }

    #[test]
    fn parent_cycle_rejected() {
        let r = SiteModel::from_toml_str("t", &doc(&[("a", Some("b")), ("b", Some("a"))]));
        assert!(matches!(r, Err(ZonesError::ParentCycle(_))));
        let r = SiteModel::from_toml_str("t", &doc(&[("a", Some("a"))]));
        assert!(matches!(r, Err(ZonesError::ParentCycle(_))));
    }

    #[test]
    fn invalid_shape_and_duplicate_rejected() {
        let bad = doc(&[("a", None)]).replace("max = { x = 1,", "max = { x = -1,");
        assert!(matches!(
            SiteModel::from_toml_str("t", &bad),
            Err(ZonesError::Shape { .. })
        ));
        let r = SiteModel::from_toml_str("t", &doc(&[("a", None), ("a", None)]));
        assert!(matches!(r, Err(ZonesError::DuplicateSpace(_))));
    }
}
