//! `.rig.ron` → a validated `Rig` artifact in the DDC (12.1); the `rig` module registers it (12.6b).
//!
//! The rig's skeleton is a dependency: when its skin is imported, every bone the rig names is
//! checked against the skin's joint names; when it isn't, the bones wait for the compiler (12.2).

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, SkinData,
    decode, encode,
};

use crate::format::{Rig, read_rig_shape};
use crate::unit::{BuiltinUnits, UnitCatalog};
use crate::validate::{BoneSet, RigDiagnostic, validate_with};

/// The rig importer: `*.rig.ron`, no settings, one main `Rig` artifact.
#[derive(Clone)]
pub struct RigImporter {
    units: Arc<dyn UnitCatalog + Send + Sync>,
}

impl RigImporter {
    /// An importer resolving custom units through `units`.
    pub fn new(units: Arc<dyn UnitCatalog + Send + Sync>) -> Self {
        Self { units }
    }
}

impl Default for RigImporter {
    fn default() -> Self {
        Self::new(Arc::new(BuiltinUnits))
    }
}

impl fmt::Debug for RigImporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RigImporter").finish_non_exhaustive()
    }
}

impl Importer for RigImporter {
    fn name(&self) -> &'static str {
        "rig"
    }

    fn version(&self) -> u32 {
        1
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["rig.ron"]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::Value::Object(Default::default())
    }

    fn dependencies(&self, _path: &Path, bytes: &[u8]) -> Vec<AssetRef> {
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| read_rig_shape(text).ok())
            .map(|rig| vec![rig.skeleton])
            .unwrap_or_default()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let rig = read_rig_shape(text).map_err(|problems| fail(describe(&problems)))?;
        let bones = skeleton_bones(&rig, input.dependencies).map_err(fail)?;
        let problems = validate_with(&rig, bones.as_ref(), self.units.as_ref());
        if !problems.is_empty() {
            return Err(fail(describe(&problems)));
        }
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::Rig,
                bytes: encode(&rig)?,
            },
        );
        Ok(output)
    }
}

/// The bones of the rig's skeleton, when its skin is imported.
fn skeleton_bones(
    rig: &Rig,
    dependencies: &BTreeMap<AssetRef, Artifact>,
) -> Result<Option<BoneSet>, String> {
    let Some(artifact) = dependencies.get(&rig.skeleton) else {
        return Ok(None);
    };
    if artifact.kind != AssetKind::Skin {
        return Err(format!(
            "{} is a {:?}, not a skin",
            rig.skeleton, artifact.kind
        ));
    }
    let skin: SkinData = decode(&artifact.bytes).map_err(|e| e.to_string())?;
    Ok(Some(BoneSet::new(skin.joint_names)))
}

/// One line per diagnostic: `path: message (suggestion)`.
fn describe(problems: &[RigDiagnostic]) -> String {
    let lines: Vec<String> = problems
        .iter()
        .map(|p| {
            let at = if p.path.is_empty() { "/" } else { &p.path };
            match &p.suggestion {
                Some(fix) => format!("{at}: {} ({fix})", p.message),
                None => format!("{at}: {}", p.message),
            }
        })
        .collect();
    format!("{} problem(s):\n{}", problems.len(), lines.join("\n"))
}
