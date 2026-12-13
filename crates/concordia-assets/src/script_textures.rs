//! Imported textures for gameplay scripts (M21 21.29): the play world's `TextureService`, so a
//! script reads a texture's texels (Unreal's `FImage` source data, Godot's
//! `Texture2D.get_image`) from its baked import artifact, never from the GPU. The service opens
//! its own read handle on the project's database on first use (a play session that reads no
//! texture opens none); imported content is fixed during play, so a replay reads the same texels.

use std::sync::{Arc, Mutex};

use concordia_script_protocol::QueryServices;
use concordia_script_protocol::asset::{PixelFormat, TextureImage};
use concordia_script_protocol::query::TextureService;
use concordia_terra::World;

use crate::AssetRef;
use crate::data::{TextureData, TextureFormat};
use crate::db::AssetDb;
use crate::module::AssetsModule;

/// Reads imported textures for scripts through a database of the module's project.
pub struct ScriptTextures {
    module: AssetsModule,
    db: Mutex<Option<AssetDb>>,
}

impl std::fmt::Debug for ScriptTextures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptTextures")
            .field("module", &self.module)
            .finish_non_exhaustive()
    }
}

impl ScriptTextures {
    /// A service over `module`'s project (opened on the first read).
    pub fn new(module: AssetsModule) -> Self {
        Self {
            module,
            db: Mutex::new(None),
        }
    }

    /// Runs `f` on the read handle, opened on first use (M21 21.39: meshes share it).
    pub(crate) fn with_db<R>(&self, f: impl FnOnce(&mut AssetDb) -> R) -> Result<R, String> {
        let mut db = self.db.lock().unwrap_or_else(|p| p.into_inner());
        if db.is_none() {
            *db = Some(self.module.open_db().map_err(|e| e.to_string())?);
        }
        match db.as_mut() {
            Some(db) => Ok(f(db)),
            None => Err("the asset database is unavailable".into()),
        }
    }

    fn load(&self, reference: &AssetRef) -> Result<TextureData, String> {
        self.with_db(|db| db.load_texture(reference).map_err(|e| e.to_string()))?
    }
}

impl TextureService for ScriptTextures {
    fn texture(&self, reference: &str) -> Result<TextureImage, String> {
        let parsed: AssetRef = reference.parse().map_err(|e| format!("{e}"))?;
        if matches!(parsed, AssetRef::Transient(_)) {
            return Err(format!(
                "{reference} is a transient texture: keep the image the script made it from"
            ));
        }
        mip0(reference, self.load(&parsed)?)
    }
}

/// Mip 0 of `texture` as the protocol's texture.
fn mip0(reference: &str, texture: TextureData) -> Result<TextureImage, String> {
    let format = match texture.format {
        TextureFormat::Rgba8Srgb => PixelFormat::Rgba8Srgb,
        TextureFormat::Rgba8Linear => PixelFormat::Rgba8Linear,
        TextureFormat::Rgba16Float => PixelFormat::Rgba16Float,
        TextureFormat::R8 => PixelFormat::R8,
    };
    let bytes = texture
        .mips
        .into_iter()
        .next()
        .ok_or_else(|| format!("{reference} has no mips"))?;
    Ok(TextureImage {
        width: texture.width,
        height: texture.height,
        format,
        bytes,
    })
}

/// Gives the play world's scripts `textures` (imported textures and, M21 21.39, meshes) and
/// `data` (keeping the other modules' services).
pub(crate) fn serve(world: &mut World, textures: ScriptTextures, data: crate::ScriptData) {
    let mut services = world
        .resource::<QueryServices>()
        .cloned()
        .unwrap_or_default();
    let imports = Arc::new(textures);
    services.meshes = Some(imports.clone());
    services.textures = Some(imports);
    services.data = Some(Arc::new(data));
    world.insert_resource(services);
}
