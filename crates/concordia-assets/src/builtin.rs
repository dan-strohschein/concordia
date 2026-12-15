//! Built-in assets with fixed names (`builtin:mesh/cube`, ...), generated in code.

use crate::AssetRef;
use crate::data::{MeshData, TextureData, TextureFormat};
use crate::lut::{IDENTITY_LUT_SIZE, LutData};
use crate::material::{Material, MaterialDomain, Slab};
use crate::shapes;

/// The empty mesh (M21 21.49): a `MeshRenderer` holding a material before a script gives it a
/// mesh (Unreal's mesh component with no mesh set). Nothing draws it.
pub const NO_MESH: &str = "builtin:mesh/none";

const NO_MESH_NAME: &str = "none";

/// Whether `reference` is [`NO_MESH`].
pub fn is_no_mesh(reference: &AssetRef) -> bool {
    matches!(reference, AssetRef::Builtin { kind, name } if kind == "mesh" && name == NO_MESH_NAME)
}

/// A built-in asset's data.
#[derive(Debug, Clone, PartialEq)]
pub enum BuiltinAsset {
    /// A mesh.
    Mesh(MeshData),
    /// A texture.
    Texture(TextureData),
    /// A material.
    Material(Material),
    /// A 3D colour LUT.
    Lut(LutData),
}

/// Lookup of built-in assets.
#[derive(Debug, Clone, Copy)]
pub struct Builtin;

impl Builtin {
    /// The built-in a reference names, if any.
    pub fn of(reference: &AssetRef) -> Option<BuiltinAsset> {
        let AssetRef::Builtin { kind, name } = reference else {
            return None;
        };
        match kind.as_str() {
            "mesh" => Self::mesh(name).map(BuiltinAsset::Mesh),
            "texture" => Self::texture(name).map(BuiltinAsset::Texture),
            "material" if name == "default" => {
                Some(BuiltinAsset::Material(Material::from_slab(Slab {
                    base_color: [1.0; 4],
                    ..Slab::default()
                })))
            }
            "material" if name == "decal" => Some(BuiltinAsset::Material(Material {
                domain: MaterialDomain::Decal,
                ..Material::from_slab(Slab {
                    base_color: [0.05, 0.05, 0.05, 1.0],
                    ..Slab::default()
                })
            })),
            "material" if name == "decal_textured" => Some(BuiltinAsset::Material(Material {
                domain: MaterialDomain::Decal,
                ..Material::from_slab(Slab {
                    base_color: [1.0; 4],
                    metallic: 1.0,
                    roughness: 1.0,
                    ..Slab::default()
                })
            })),
            "material" if name == "fog" => Some(BuiltinAsset::Material(Material {
                domain: MaterialDomain::Fog,
                ..Material::from_slab(Slab {
                    base_color: [1.0; 4],
                    ..Slab::default()
                })
            })),
            "lut" => Self::lut(name).map(BuiltinAsset::Lut),
            _ => None,
        }
    }

    /// `identity` (size [`IDENTITY_LUT_SIZE`] over 0..1).
    pub fn lut(name: &str) -> Option<LutData> {
        match name {
            "identity" => LutData::identity(IDENTITY_LUT_SIZE).ok(),
            _ => None,
        }
    }

    /// `cube` (1 m), `plane` (1 m, +Y up), `quad` (1 m on XY facing +Z, v down; billboards),
    /// `sphere` (radius 0.5) or `none` (empty, [`NO_MESH`]).
    pub fn mesh(name: &str) -> Option<MeshData> {
        match name {
            "cube" => Some(shapes::cube([1.0; 3])),
            "plane" => Some(shapes::plane([1.0, 1.0])),
            "quad" => crate::Primitive::Plane {
                size: [1.0, 1.0],
                subdivide: [0, 0],
                center_offset: [0.0; 3],
                facing: crate::PlaneFacing::Z,
            }
            .build()
            .ok(),
            "sphere" => Some(shapes::sphere(0.5, 32, 16)),
            NO_MESH_NAME => Some(MeshData::default()),
            _ => None,
        }
    }

    /// `white`, `black` or `normal_flat` (1×1 linear RGBA8).
    pub fn texture(name: &str) -> Option<TextureData> {
        let pixel = match name {
            "white" => [255, 255, 255, 255],
            "black" => [0, 0, 0, 255],
            "normal_flat" => [128, 128, 255, 255],
            _ => return None,
        };
        Some(TextureData {
            width: 1,
            height: 1,
            format: TextureFormat::Rgba8Linear,
            mips: vec![pixel.to_vec()],
        })
    }
}
