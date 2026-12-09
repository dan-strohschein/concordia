//! Where renderers get CPU asset data by reference: the project's `AssetDb`, or any other source
//! (the renderer's in-memory assets, test fixtures). Shared by the renderer and the path tracer.

use crate::{
    AssetDb, AssetKind, AssetRef, Builtin, BuiltinAsset, LutData, Material, MeshData, TextureData,
};

/// Loads mesh, material and texture data by reference (errors are human-readable).
pub trait AssetSource {
    /// Any other artifact's postcard bytes, which must be of `kind` (Sparx effects and modules,
    /// M11 11.8). Sources without such artifacts refuse.
    fn artifact(&mut self, reference: &AssetRef, kind: AssetKind) -> Result<Vec<u8>, String> {
        Err(format!(
            "{reference}: this asset source holds no {kind:?} artifacts"
        ))
    }
    /// A mesh.
    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String>;
    /// A material.
    fn material(&mut self, reference: &AssetRef) -> Result<Material, String>;
    /// A texture.
    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String>;
    /// A 3D colour LUT (M16 16.3a). Sources without imported LUTs serve only the built-ins.
    fn lut(&mut self, reference: &AssetRef) -> Result<LutData, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Lut(lut)) => Ok(lut),
            _ => Err(format!("{reference}: this asset source holds no such LUT")),
        }
    }
}

/// The built-ins alone (a source without a project).
impl AssetSource for Builtin {
    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Mesh(mesh)) => Ok(mesh),
            _ => Err(format!("{reference} is not a built-in mesh")),
        }
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Material(material)) => Ok(material),
            _ => Err(format!("{reference} is not a built-in material")),
        }
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Texture(texture)) => Ok(texture),
            _ => Err(format!("{reference} is not a built-in texture")),
        }
    }
}

impl AssetSource for AssetDb {
    fn artifact(&mut self, reference: &AssetRef, kind: AssetKind) -> Result<Vec<u8>, String> {
        let (found, bytes) = self.load_artifact(reference).map_err(|e| e.to_string())?;
        match found == kind {
            true => Ok(bytes),
            false => Err(format!("{reference} is a {found:?}, not a {kind:?}")),
        }
    }

    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        self.load_mesh(reference).map_err(|e| e.to_string())
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        self.load_material(reference).map_err(|e| e.to_string())
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        self.load_texture(reference).map_err(|e| e.to_string())
    }

    fn lut(&mut self, reference: &AssetRef) -> Result<LutData, String> {
        self.load_lut(reference).map_err(|e| e.to_string())
    }
}
