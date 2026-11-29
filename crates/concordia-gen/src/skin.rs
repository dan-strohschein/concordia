//! Wearers' skins (M8 8.11b): what a generated garment panel binds to. A skin is resolved by its
//! reference from the asset database before generating, so providers stay pure functions of
//! their request, seed and context.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{AssetDb, AssetRef};
use concordia_core::math::Mat4;
use concordia_reflect::TypeRegistry;

use crate::error::GenError;

/// One joint of a wearer's skin.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinJoint {
    /// Its bone name (panels bind by it).
    pub name: String,
    /// Its matrix at bind time in the wearer's model space (+Y up, metres; column-major).
    pub bind: [f32; 16],
}

/// A wearer's skin as a panel needs it: joints in skin order (vertex joint indices refer to
/// them) and the bind mesh's place in the wearer's model space.
#[derive(Debug, Clone, PartialEq)]
pub struct WearerSkin {
    /// The joints, in the skin's joint order.
    pub joints: Vec<SkinJoint>,
    /// The bind mesh's model matrix: its space (where vertices live) to model space.
    pub mesh: [f32; 16],
    /// The file the skin was imported from (project path, BLAKE3), part of a recipe's inputs.
    pub source: Option<(String, String)>,
}

impl WearerSkin {
    /// The skin index of the joint named `name`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// Where joint `index` sits at bind time, in model space.
    pub fn bind_position(&self, index: usize) -> Option<[f32; 3]> {
        let bind = Mat4::from_cols_array(&self.joints.get(index)?.bind);
        Some(bind.w_axis.truncate().to_array())
    }
}

/// Resolved skins by reference (`asset:<id>#skin/<n>`), handed to providers in their context.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Skins(BTreeMap<String, WearerSkin>);

/// No skins.
pub(crate) static NO_SKINS: Skins = Skins(BTreeMap::new());

impl Skins {
    /// Adds `skin` under `reference`.
    pub fn with(mut self, reference: &str, skin: WearerSkin) -> Self {
        self.0.insert(reference.to_owned(), skin);
        self
    }

    /// The skin `reference` names, if resolved.
    pub fn get(&self, reference: &str) -> Option<&WearerSkin> {
        self.0.get(reference)
    }

    /// Resolves every reference in `references` from `db` (the assets of `project`).
    pub fn resolve(
        project: &Path,
        db: &mut AssetDb,
        registry: &TypeRegistry,
        references: &[String],
    ) -> Result<Self, GenError> {
        references.iter().try_fold(Self::default(), |skins, r| {
            let skin = wearer_skin(project, db, registry, r)?;
            Ok(skins.with(r, skin))
        })
    }
}

/// The skin `reference` names (an imported `#skin/<n>` sub-asset), with its model's bind pose.
pub fn wearer_skin(
    project: &Path,
    db: &mut AssetDb,
    registry: &TypeRegistry,
    reference: &str,
) -> Result<WearerSkin, GenError> {
    let bad = |e: String| GenError::invalid("skin", format!("{reference}: {e}"));
    let skin: AssetRef = reference.parse().map_err(|e| bad(format!("{e}")))?;
    let AssetRef::Asset { id, .. } = &skin else {
        return Err(bad("a built-in is not a skin".to_owned()));
    };
    let skeleton =
        concordia_anim::load_skeleton(db, registry, &skin).map_err(|e| bad(e.to_string()))?;
    let mesh = skeleton.mesh().as_dmat4();
    let joints = skeleton
        .joints()
        .iter()
        .map(|j| SkinJoint {
            name: j.name.clone(),
            bind: (mesh * j.inverse_bind.as_dmat4().inverse())
                .as_mat4()
                .to_cols_array(),
        })
        .collect();
    let source = db.path_of(*id).map(|p| p.to_path_buf());
    let source = match source {
        Some(path) => Some(source_hash(project, &path).map_err(bad)?),
        None => None,
    };
    Ok(WearerSkin {
        joints,
        mesh: mesh.as_mat4().to_cols_array(),
        source,
    })
}

/// A source file's project path and the BLAKE3 of its bytes.
fn source_hash(root: &Path, path: &Path) -> Result<(String, String), String> {
    let bytes = std::fs::read(root.join(path)).map_err(|e| format!("{}: {e}", path.display()))?;
    let path = path.to_string_lossy().replace('\\', "/");
    Ok((path, blake3::hash(&bytes).to_hex().to_string()))
}
