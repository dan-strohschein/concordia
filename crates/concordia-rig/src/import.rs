//! `.rig.ron` → a validated `Rig` artifact in the DDC (12.1); the `rig` module registers it (12.6b).
//!
//! The rig's skeleton is a dependency (its skin and the skin's model): when they are imported,
//! every bone the rig names is checked against the skeleton, and the bound skeleton is stored as
//! the rig's `skeleton` sub-artifact, which clip baking reads (12.11); when they aren't, the
//! bones wait for the compiler (12.2).

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use concordia_anim::{Skeleton, skeleton_of};
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, SkinData,
    decode, encode, prefab_doc,
};
use concordia_reflect::TypeRegistry;

use crate::format::{Rig, read_rig_shape};
use crate::unit::{BuiltinUnits, UnitCatalog};
use crate::validate::{BoneSet, RigDiagnostic, validate_with};

/// The sub-asset holding a rig's bound skeleton (`AssetKind::Skeleton`), when its skin is imported.
pub const SKELETON_SUB: &str = "skeleton";

/// The reference to the bound skeleton of the rig `rig` refers to.
pub fn rig_skeleton(rig: &AssetRef) -> Option<AssetRef> {
    match rig {
        AssetRef::Asset { id, .. } => Some(AssetRef::Asset {
            id: *id,
            sub: Some(SKELETON_SUB.to_owned()),
        }),
        AssetRef::Builtin { .. } | AssetRef::Transient(_) => None,
    }
}

/// The types a model's prefab holds (scene built-ins and asset components).
static PREFAB_TYPES: LazyLock<TypeRegistry> = LazyLock::new(|| {
    let mut registry = TypeRegistry::new();
    let registered = concordia_scene::builtin::register(&mut registry)
        .and_then(|()| concordia_assets::register_types(&mut registry));
    debug_assert!(registered.is_ok(), "{registered:?}");
    registry
});

/// The rig importer: `*.rig.ron`, no settings, a main `Rig` artifact and, once its skin is
/// imported, a `skeleton` sub-artifact.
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
        2
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<crate::format::Rig as concordia_reflect::Reflect>::type_info()]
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
            .map(|rig| skeleton_assets(&rig.skeleton))
            .unwrap_or_default()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        };
        let text = std::str::from_utf8(input.bytes).map_err(|e| fail(e.to_string()))?;
        let rig = read_rig_shape(text).map_err(|problems| fail(describe(&problems)))?;
        let skin = skin_data(&rig, input.dependencies).map_err(&fail)?;
        let skeleton = match &skin {
            Some(data) => bound_skeleton(&rig.skeleton, data, input.dependencies).map_err(&fail)?,
            None => None,
        };
        let bones = skin.map(|data| BoneSet::new(data.joint_names));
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
        if let Some(skeleton) = skeleton {
            input.sub_ids.id(SKELETON_SUB);
            output.artifacts.insert(
                SKELETON_SUB.to_owned(),
                Artifact {
                    kind: AssetKind::Skeleton,
                    bytes: encode(&skeleton)?,
                },
            );
        }
        Ok(output)
    }
}

/// What a rig's skeleton is made of: its skin and, for a skin sub-asset, the skin's model.
fn skeleton_assets(skin: &AssetRef) -> Vec<AssetRef> {
    match skin {
        AssetRef::Asset { id, sub: Some(_) } => {
            vec![skin.clone(), AssetRef::Asset { id: *id, sub: None }]
        }
        other => vec![other.clone()],
    }
}

/// The rig's skin, when it is imported.
fn skin_data(
    rig: &Rig,
    dependencies: &BTreeMap<AssetRef, Artifact>,
) -> Result<Option<SkinData>, String> {
    let Some(artifact) = dependencies.get(&rig.skeleton) else {
        return Ok(None);
    };
    if artifact.kind != AssetKind::Skin {
        return Err(format!(
            "{} is a {:?}, not a skin",
            rig.skeleton, artifact.kind
        ));
    }
    decode(&artifact.bytes).map(Some).map_err(|e| e.to_string())
}

/// The skeleton of `skin` bound to its model, when the model is imported.
fn bound_skeleton(
    skin: &AssetRef,
    data: &SkinData,
    dependencies: &BTreeMap<AssetRef, Artifact>,
) -> Result<Option<Skeleton>, String> {
    let Some(model) = skeleton_assets(skin).into_iter().nth(1) else {
        return Ok(None);
    };
    let Some(artifact) = dependencies.get(&model) else {
        return Ok(None);
    };
    let prefab = prefab_doc(&model, artifact.kind, artifact.bytes.clone(), &PREFAB_TYPES)
        .map_err(|e| e.to_string())?;
    skeleton_of(data, &prefab, skin)
        .map(Some)
        .map_err(|e| format!("the skeleton of {skin}: {e}"))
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
