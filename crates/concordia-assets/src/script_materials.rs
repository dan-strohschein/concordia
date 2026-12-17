//! Material parameter values for gameplay scripts (M21 21.49, ADR-0484): the play world's
//! `MaterialService`. Unreal's `UMaterialInstance::GetScalarParameterValue`,
//! `GetVectorParameterValue` and `GetTextureParameterValue`; Godot's `get_shader_parameter`,
//! `albedo_color` and `albedo_texture`. Imported and built-in materials come from the import
//! artifacts; transient instances from a copy of the session's materials taken each time asset
//! commands are applied, so a run reads what the commands before its tick left (replays alike).

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use concordia_core::transient::TransientId;
use concordia_script_protocol::asset::values::{MaterialInfo, MaterialValues};
use concordia_script_protocol::query::MaterialService;
use concordia_terra::World;

use crate::lazy_db::LazyDb;
use crate::material::Material;
use crate::transient::{MaterialInstance, TransientSession};
use crate::{AssetRef, Builtin, BuiltinAsset};

/// The session's transient materials as last applied.
#[derive(Debug, Default)]
struct Shared {
    version: Option<(u64, usize)>,
    materials: BTreeMap<TransientId, Arc<(MaterialInstance, Material)>>,
}

/// Reads materials' parameter values for scripts.
#[derive(Debug, Clone)]
pub struct ScriptMaterials {
    db: Arc<LazyDb>,
    transient: Arc<RwLock<Shared>>,
}

/// The play world's handle on its [`ScriptMaterials`]' transient copy.
#[derive(Debug, Clone)]
pub(crate) struct MaterialMirror(Arc<RwLock<Shared>>);

impl ScriptMaterials {
    /// A service reading imported materials through `db`, and its mirror for the play world.
    pub(crate) fn sharing(db: Arc<LazyDb>) -> (Self, MaterialMirror) {
        let transient = Arc::new(RwLock::new(Shared::default()));
        let mirror = MaterialMirror(Arc::clone(&transient));
        (Self { db, transient }, mirror)
    }

    fn material(&self, reference: &AssetRef) -> Result<Material, String> {
        match reference {
            AssetRef::Transient(id) => {
                let shared = self
                    .transient
                    .read()
                    .map_err(|_| "material reads poisoned")?;
                shared
                    .materials
                    .get(id)
                    .map(|m| m.1.clone())
                    .ok_or_else(|| format!("{reference} is not a live transient material"))
            }
            AssetRef::Builtin { .. } => match Builtin::of(reference) {
                Some(BuiltinAsset::Material(m)) => Ok(m),
                _ => Err(format!("{reference} is not a built-in material")),
            },
            AssetRef::Asset { .. } => self
                .db
                .with(|db| Ok(db.load_material(reference).map_err(|e| e.to_string())))?,
        }
    }

    /// The material `reference` instances: a live transient's parent, else the material's own
    /// `parent` (an imported instance's shader or parent material).
    fn parent(&self, reference: &AssetRef) -> Result<Option<String>, String> {
        if let AssetRef::Transient(id) = reference {
            let shared = self
                .transient
                .read()
                .map_err(|_| "material reads poisoned")?;
            if let Some(m) = shared.materials.get(id) {
                return Ok(Some(m.0.parent.to_string()));
            }
        }
        Ok(self.material(reference)?.parent)
    }
}

/// The longest parent chain walked before it's taken as a loop.
const MAX_CHAIN: usize = 64;

impl MaterialService for ScriptMaterials {
    fn values(&self, reference: &AssetRef) -> Result<MaterialValues, String> {
        Ok(self.material(reference)?.values())
    }

    fn info(&self, reference: &AssetRef) -> Result<MaterialInfo, String> {
        let parent = self.parent(reference)?;
        let mut base = parent.clone().unwrap_or_else(|| reference.to_string());
        for _ in 0..MAX_CHAIN {
            // A source path (`res://…`) or an unreadable parent ends the chain.
            let Ok(at) = base.parse::<AssetRef>() else {
                break;
            };
            match self.parent(&at) {
                Ok(Some(next)) if next != base => base = next,
                _ => break,
            }
        }
        Ok(MaterialInfo { parent, base })
    }
}

/// Copies the play world's transient materials into its scripts' view when they changed.
pub(crate) fn publish_materials(world: &World) {
    let (Some(mirror), Some(session)) = (
        world.resource::<MaterialMirror>(),
        world.resource::<TransientSession>(),
    ) else {
        return;
    };
    let version = session.assets.version();
    let Ok(mut shared) = mirror.0.write() else {
        return;
    };
    if shared.version != Some(version) {
        shared.materials = session.assets.materials();
        shared.version = Some(version);
    }
}
