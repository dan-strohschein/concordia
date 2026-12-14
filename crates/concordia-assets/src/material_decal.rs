//! A decal material's named parameters (M21 21.45, ADR-0480): Unreal's decal material instanced
//! with `CreateDynamicMaterialInstance` and given textures by name, with the names Godot's
//! `Decal` uses. Each sets its root slab's texture slots; a decal material has no graph or Slang.

use std::collections::BTreeMap;

use concordia_material_graph::ParamValue;

use crate::AssetRef;
use crate::material::{Material, MaterialNode, Slab};

/// The texture parameters, as Godot's `Decal` names them.
pub const DECAL_TEXTURES: [&str; 4] = [
    "texture_albedo",
    "texture_normal",
    "texture_orm",
    "texture_emission",
];

/// The base colour parameter (the slab's `base_color`, multiplied by the albedo texture).
pub const DECAL_ALBEDO: &str = "albedo";

impl Material {
    /// A decal material's parameters with their current values (none for other materials).
    pub(crate) fn decal_parameters(&self) -> BTreeMap<String, ParamValue> {
        let Some(slab) = self.decal_slab() else {
            return BTreeMap::new();
        };
        let texture = |t: &Option<AssetRef>| {
            ParamValue::Texture(t.as_ref().map(ToString::to_string).unwrap_or_default())
        };
        let values = [
            texture(&slab.base_color_texture),
            texture(&slab.normal_texture),
            texture(&slab.metallic_roughness_texture),
            texture(&slab.emissive_texture),
        ];
        DECAL_TEXTURES
            .iter()
            .map(|n| (*n).to_owned())
            .zip(values)
            .chain([(DECAL_ALBEDO.to_owned(), ParamValue::Color(slab.base_color))])
            .collect()
    }

    /// Whether it is a plain decal material (Decal domain, a slab root, no graph or Slang),
    /// whose parameters are [`DECAL_TEXTURES`] and [`DECAL_ALBEDO`].
    pub(crate) fn is_plain_decal(&self) -> bool {
        self.decal_slab().is_some()
    }

    /// Sets decal parameter `name` (already shaped by its kind); an empty texture clears the
    /// slot. An emission texture on a slab with no emissive colour makes it white, as Godot's
    /// decal emission is the texture itself.
    pub(crate) fn set_decal_parameter(
        &mut self,
        name: &str,
        value: &ParamValue,
    ) -> Result<(), String> {
        let slab = self
            .decal_slab_mut()
            .ok_or_else(|| format!("{name} is a decal parameter; this isn't a decal material"))?;
        match (name, value) {
            (DECAL_ALBEDO, ParamValue::Color(c)) => slab.base_color = *c,
            (_, ParamValue::Texture(t)) => {
                let texture = match t.trim() {
                    "" => None,
                    t => Some(t.parse::<AssetRef>().map_err(|e| format!("{name}: {e}"))?),
                };
                set_texture(slab, name, texture)?;
            }
            _ => return Err(format!("{name} doesn't take a {}", value.kind())),
        }
        Ok(())
    }

    /// The root slab of a plain decal material.
    fn decal_slab(&self) -> Option<&Slab> {
        if !self.is_decal() || self.shader.is_some() || self.slang.is_some() {
            return None;
        }
        match self.nodes.get(&self.root) {
            Some(MaterialNode::Slab(s)) => Some(s),
            _ => None,
        }
    }

    fn decal_slab_mut(&mut self) -> Option<&mut Slab> {
        self.decal_slab()?;
        match self.nodes.get_mut(&self.root) {
            Some(MaterialNode::Slab(s)) => Some(s),
            _ => None,
        }
    }
}

/// Puts `texture` in the slots texture parameter `name` drives.
fn set_texture(slab: &mut Slab, name: &str, texture: Option<AssetRef>) -> Result<(), String> {
    match name {
        "texture_albedo" => slab.base_color_texture = texture,
        "texture_normal" => slab.normal_texture = texture,
        "texture_orm" => {
            slab.metallic_roughness_texture = texture.clone();
            slab.occlusion_texture = texture;
        }
        "texture_emission" => {
            if texture.is_some() && slab.emissive == [0.0; 3] {
                slab.emissive = [1.0; 3];
            }
            slab.emissive_texture = texture;
        }
        _ => return Err(format!("{name} is not a decal parameter")),
    }
    Ok(())
}
