//! An `.ixbundle` on disk: the manifest checked against the bundle's JSON Schema and against the
//! files it lists (sizes and SHA-256), then every JSON file validated and read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use concordia_interchange::IxDocument;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::blueprint::Blueprint;
use crate::error::UnrealError;
use crate::sidecar::{
    Manifest, ManifestLevel, MaterialFile, MeshInfo, PhysicalMaterialFile, TextureInfo,
};

/// The bundle schema (`tools/unreal-exporter/schema/ixbundle-v1.schema.json`).
pub const SCHEMA: &str =
    include_str!("../../../tools/unreal-exporter/schema/ixbundle-v1.schema.json");
/// The bundle layout major version this importer reads.
pub const SUPPORTED_MAJOR: &str = "1";
/// The manifest's `format`.
pub const FORMAT: &str = "concordia-ixbundle";

/// A level: its manifest entry and its interchange document (Unreal space, raw components).
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// The manifest's entry.
    pub entry: ManifestLevel,
    /// The document.
    pub document: IxDocument,
}

/// A validated bundle with its JSON files read.
#[derive(Debug, Clone, PartialEq)]
pub struct Bundle {
    /// The bundle folder.
    pub root: PathBuf,
    /// `bundle.json`.
    pub manifest: Manifest,
    /// Levels, in manifest order.
    pub levels: Vec<Level>,
    /// Materials and material instances by object path.
    pub materials: BTreeMap<String, MaterialFile>,
    /// Static mesh sidecars by object path.
    pub meshes: BTreeMap<String, MeshInfo>,
    /// Texture sidecars by object path.
    pub textures: BTreeMap<String, TextureInfo>,
    /// Physical materials by object path.
    pub physical_materials: BTreeMap<String, PhysicalMaterialFile>,
    /// Blueprint dumps by object path.
    pub blueprints: BTreeMap<String, Blueprint>,
}

impl Bundle {
    /// Opens and validates the bundle at `root`.
    pub fn open(root: &Path) -> Result<Self, UnrealError> {
        let manifest_value = read_json(root, "bundle.json")?;
        validate("bundle.json", &manifest_value, "Manifest")?;
        let manifest: Manifest = typed("bundle.json", manifest_value)?;
        check_version(&manifest)?;
        let mut bundle = Self {
            root: root.to_path_buf(),
            manifest,
            levels: Vec::new(),
            materials: BTreeMap::new(),
            meshes: BTreeMap::new(),
            textures: BTreeMap::new(),
            physical_materials: BTreeMap::new(),
            blueprints: BTreeMap::new(),
        };
        for file in bundle.manifest.files.clone() {
            let bytes = read_bytes(root, &file.path)?;
            check_file(&file, &bytes)?;
            bundle.read_file(&file.kind, &file.path, &bytes)?;
        }
        bundle.read_levels()?;
        Ok(bundle)
    }

    /// The absolute path of a bundle-relative file.
    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    /// Why `object_path` wasn't exported, if the manifest says.
    pub fn skipped(&self, object_path: &str) -> Option<&str> {
        self.manifest
            .skipped
            .iter()
            .find(|s| s.object_path == object_path)
            .map(|s| s.reason.as_str())
    }

    fn read_file(&mut self, kind: &str, path: &str, bytes: &[u8]) -> Result<(), UnrealError> {
        let def = match kind {
            "material" | "material_instance" => "Material",
            "mesh_info" => "MeshInfo",
            "texture_info" => "TextureInfo",
            "physical_material" => "PhysicalMaterial",
            "blueprint" => "Blueprint",
            "oracle" => "Bounds",
            _ => return Ok(()),
        };
        let value = parse_json(path, bytes)?;
        validate(path, &value, def)?;
        match kind {
            "material" | "material_instance" => {
                let m: MaterialFile = typed(path, value)?;
                self.materials.insert(m.object_path.clone(), m);
            }
            "mesh_info" => {
                let m: MeshInfo = typed(path, value)?;
                self.meshes.insert(m.object_path.clone(), m);
            }
            "texture_info" => {
                let t: TextureInfo = typed(path, value)?;
                self.textures.insert(t.object_path.clone(), t);
            }
            "physical_material" => {
                let p: PhysicalMaterialFile = typed(path, value)?;
                self.physical_materials.insert(p.object_path.clone(), p);
            }
            "blueprint" => {
                let b = Blueprint::from_value(path, value)?;
                self.blueprints.insert(b.object_path.clone(), b);
            }
            _ => {}
        }
        Ok(())
    }

    fn read_levels(&mut self) -> Result<(), UnrealError> {
        for entry in self.manifest.levels.clone() {
            if !self.manifest.files.iter().any(|f| f.path == entry.file) {
                return Err(UnrealError::Manifest(format!(
                    "level {} is not among the listed files",
                    entry.file
                )));
            }
            let text = String::from_utf8(read_bytes(&self.root, &entry.file)?).map_err(|e| {
                UnrealError::Level {
                    path: entry.file.clone(),
                    reason: e.to_string(),
                }
            })?;
            let loaded =
                concordia_interchange::from_json(&text).map_err(|e| UnrealError::Level {
                    path: entry.file.clone(),
                    reason: e.to_string(),
                })?;
            self.levels.push(Level {
                entry,
                document: loaded.document,
            });
        }
        Ok(())
    }
}

fn check_version(m: &Manifest) -> Result<(), UnrealError> {
    let major = m.bundle_version.split('.').next().unwrap_or_default();
    match major == SUPPORTED_MAJOR {
        true => Ok(()),
        false => Err(UnrealError::Manifest(format!(
            "bundle_version {} is not supported; this importer reads {SUPPORTED_MAJOR}.x",
            m.bundle_version
        ))),
    }
}

fn check_file(file: &crate::sidecar::ManifestFile, bytes: &[u8]) -> Result<(), UnrealError> {
    if bytes.len() as u64 != file.size {
        return Err(UnrealError::Manifest(format!(
            "{} is {} bytes; the manifest lists {}",
            file.path,
            bytes.len(),
            file.size
        )));
    }
    let hash: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    match hash == file.sha256 {
        true => Ok(()),
        false => Err(UnrealError::Manifest(format!(
            "{} has SHA-256 {hash}; the manifest lists {}",
            file.path, file.sha256
        ))),
    }
}

fn read_bytes(root: &Path, relative: &str) -> Result<Vec<u8>, UnrealError> {
    let safe = !relative.is_empty()
        && !relative.starts_with('/')
        && relative
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..");
    if !safe {
        return Err(UnrealError::Manifest(format!(
            "{relative:?} is not a bundle-relative path"
        )));
    }
    std::fs::read(root.join(relative)).map_err(|e| UnrealError::Io {
        path: relative.to_owned(),
        reason: e.to_string(),
    })
}

fn parse_json(path: &str, bytes: &[u8]) -> Result<Value, UnrealError> {
    serde_json::from_slice(bytes).map_err(|e| UnrealError::Json {
        path: path.to_owned(),
        reason: e.to_string(),
    })
}

fn read_json(root: &Path, relative: &str) -> Result<Value, UnrealError> {
    parse_json(relative, &read_bytes(root, relative)?)
}

fn typed<T: DeserializeOwned>(path: &str, value: Value) -> Result<T, UnrealError> {
    serde_json::from_value(value).map_err(|e| UnrealError::Json {
        path: path.to_owned(),
        reason: e.to_string(),
    })
}

/// The schema's root with `oneOf` swapped for one definition.
fn schema_for(def: &str) -> Result<Value, String> {
    let mut root: Value = serde_json::from_str(SCHEMA).map_err(|e| e.to_string())?;
    let object = root.as_object_mut().ok_or("the schema is not an object")?;
    object.remove("oneOf");
    object.insert("$ref".into(), Value::String(format!("#/$defs/{def}")));
    Ok(root)
}

/// The compiled validators, by definition name.
fn validators() -> &'static Result<BTreeMap<&'static str, jsonschema::Validator>, String> {
    static VALIDATORS: OnceLock<Result<BTreeMap<&'static str, jsonschema::Validator>, String>> =
        OnceLock::new();
    VALIDATORS.get_or_init(|| {
        let defs = [
            "Manifest",
            "Material",
            "MeshInfo",
            "TextureInfo",
            "PhysicalMaterial",
            "Blueprint",
            "Bounds",
        ];
        defs.into_iter()
            .map(|d| {
                let schema = schema_for(d)?;
                let v = jsonschema::draft202012::new(&schema).map_err(|e| e.to_string())?;
                Ok((d, v))
            })
            .collect()
    })
}

/// Checks `value` against the schema's definition `def`.
pub(crate) fn validate(path: &str, value: &Value, def: &str) -> Result<(), UnrealError> {
    let schema_error = |problems: String| UnrealError::Schema {
        path: path.to_owned(),
        problems,
    };
    let validators = validators().as_ref().map_err(|e| schema_error(e.clone()))?;
    let validator = validators
        .get(def)
        .ok_or_else(|| schema_error(format!("no schema definition {def}")))?;
    let problems: Vec<String> = validator
        .iter_errors(value)
        .map(|e| format!("  {e} at {}", e.instance_path()))
        .collect();
    match problems.is_empty() {
        true => Ok(()),
        false => Err(schema_error(problems.join("\n"))),
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn another_bundle_major_is_refused_even_past_the_schema() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/unreal/sample.ixbundle/bundle.json");
        let mut m: Manifest =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(check_version(&m).is_ok());
        m.bundle_version = "2.0".into();
        let err = check_version(&m).unwrap_err().to_string();
        assert!(err.contains("bundle_version 2.0 is not supported"), "{err}");
    }
}
