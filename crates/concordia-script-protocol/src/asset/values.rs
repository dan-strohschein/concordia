//! A material's parameter values read back (M21 21.49, ADR-0484): Unreal's
//! `UMaterialInstance::GetScalarParameterValue`, `GetVectorParameterValue` and
//! `GetTextureParameterValue`; Godot's `get_shader_parameter`, `albedo_color` and
//! `albedo_texture`.

use serde::{Deserialize, Serialize};

use super::{Param, ParamValue};

/// Every parameter a material answers to, with its current value: its named parameters (a Slang
/// file's, a graph's `param.*` nodes, a decal's) and each node's numeric, colour and texture fields
/// as `<node>.<field>` (`surface.base_color`, `surface.base_color_texture`), sorted by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MaterialValues {
    /// The parameters, by name.
    pub params: Vec<Param>,
}

impl MaterialValues {
    /// `params` sorted by name (later duplicates dropped).
    pub fn new(mut params: Vec<Param>) -> Self {
        params.sort_by(|a, b| a.name.cmp(&b.name));
        params.dedup_by(|b, a| a.name == b.name);
        Self { params }
    }

    /// Parameter `name`'s value.
    pub fn get(&self, name: &str) -> Option<&ParamValue> {
        self.params
            .binary_search_by(|p| p.name.as_str().cmp(name))
            .ok()
            .map(|i| &self.params[i].value)
    }

    /// Scalar parameter `name` (`GetScalarParameterValue`); a one-number vector reads too.
    pub fn scalar(&self, name: &str) -> Option<f32> {
        match self.get(name)? {
            ParamValue::Scalar(v) => Some(*v),
            ParamValue::Vector(v) if v.len() == 1 => Some(v[0]),
            _ => None,
        }
    }

    /// Vector or colour parameter `name` (`GetVectorParameterValue`), padded to four numbers
    /// (missing components 0, alpha 1, as Unreal's `FLinearColor` does for a `float3`).
    pub fn vector(&self, name: &str) -> Option<[f32; 4]> {
        match self.get(name)? {
            ParamValue::Vector(v) if !v.is_empty() && v.len() <= 4 => {
                let mut out = [0.0, 0.0, 0.0, 1.0];
                out[..v.len()].copy_from_slice(v);
                Some(out)
            }
            ParamValue::Scalar(v) => Some([*v, 0.0, 0.0, 1.0]),
            _ => None,
        }
    }

    /// Texture parameter `name` (`GetTextureParameterValue`): its reference, `""` when unset.
    pub fn texture(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            ParamValue::Texture(t) => Some(t),
            _ => None,
        }
    }

    /// The parameters' names, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.params.iter().map(|p| p.name.as_str())
    }
}

/// What a material instances (M21 21.61): Unreal's `UMaterialInstance::Parent` and
/// `UMaterialInterface::GetBaseMaterial`; Godot's `ShaderMaterial.shader.resource_path`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MaterialInfo {
    /// The material or shader it instances: a reference (`asset:…`, `builtin:…`, `transient:…`)
    /// or an imported source path (`res://….gdshader`); `None` for a base material.
    pub parent: Option<String>,
    /// The end of the parent chain (`GetBaseMaterial`): the last parent, else the material.
    pub base: String,
}

impl MaterialInfo {
    /// Whether it instances another material or a shader (Godot's `is ShaderMaterial`).
    pub fn is_instance(&self) -> bool {
        self.parent.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_by_kind_and_pad_vectors() {
        let v = MaterialValues::new(vec![
            Param::texture("surface.base_color_texture", ""),
            Param::vector("tint", &[0.5, 0.25, 1.0]),
            Param::scalar("glow", 2.0),
            Param::scalar("glow", 9.0),
        ]);
        assert_eq!(
            v.names().collect::<Vec<_>>(),
            ["glow", "surface.base_color_texture", "tint"]
        );
        assert_eq!(v.scalar("glow"), Some(2.0));
        assert_eq!(v.vector("tint"), Some([0.5, 0.25, 1.0, 1.0]));
        assert_eq!(v.texture("surface.base_color_texture"), Some(""));
        assert_eq!(v.texture("glow"), None);
        assert_eq!(v.scalar("missing"), None);
    }
}
