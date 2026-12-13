//! Material instances (Unreal's Dynamic Material Instance shape): a parent material with
//! parameter overrides, resolved into a whole `Material` when made or changed.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::TransientError;
use crate::AssetRef;
use crate::material::Material;

/// Material fields an instance may override directly (the render state, not the structure).
const MATERIAL_FIELDS: [&str; 5] = ["alpha_mode", "cull", "depth_test", "depth_write", "unlit"];

/// A parent material and the parameters it overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MaterialInstance {
    /// The material it derives from: imported, built-in or another transient material.
    pub parent: AssetRef,
    /// Overrides by name: `<node>.<field>` sets one node's field (e.g. `surface.base_color`,
    /// `surface.base_color_texture`, `blend.mix`); a bare name sets a material field
    /// (`alpha_mode`, `cull`, `depth_test`, `depth_write`, `unlit`) or, otherwise, a named
    /// parameter (M21 21.40: a Slang parameter or a graph `param.*` node, shaped by its kind).
    /// Values are the field's JSON.
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
}

impl MaterialInstance {
    /// `parent` with every override applied, checked like any material.
    pub(crate) fn resolve(&self, parent: &Material) -> Result<Material, TransientError> {
        let mut json = serde_json::to_value(parent)
            .map_err(|e| TransientError::material("parent", e.to_string()))?;
        let (fields, named): (Vec<_>, Vec<_>) =
            self.parameters.iter().partition(|(name, _)| is_field(name));
        for (name, value) in fields {
            *slot(&mut json, name)? = value.clone();
        }
        let mut material: Material = serde_json::from_value(json)
            .map_err(|e| TransientError::material("parameters", e.to_string()))?;
        for (name, value) in named {
            material
                .set_parameter(name, value)
                .map_err(|why| TransientError::material(name.clone(), why))?;
        }
        material
            .validate()
            .map_err(|e| TransientError::material("parameters", e.to_string()))?;
        Ok(material)
    }

    /// Merges `changes` into the overrides: a `null` value removes one, others set it.
    pub(crate) fn merged(&self, changes: &BTreeMap<String, Value>) -> Self {
        let mut parameters = self.parameters.clone();
        for (name, value) in changes {
            match value {
                Value::Null => parameters.remove(name),
                _ => parameters.insert(name.clone(), value.clone()),
            };
        }
        Self {
            parent: self.parent.clone(),
            parameters,
        }
    }
}

/// Whether override `name` sets a field (`<node>.<field>` or a material field) rather than a
/// named parameter.
fn is_field(name: &str) -> bool {
    name.contains('.') || MATERIAL_FIELDS.contains(&name)
}

/// The JSON slot field override `name` sets in a serialized material.
fn slot<'a>(material: &'a mut Value, name: &str) -> Result<&'a mut Value, TransientError> {
    let unknown = |why: String| TransientError::material(name, why);
    let Some((node, field)) = name.split_once('.') else {
        return match MATERIAL_FIELDS.contains(&name) {
            true => material
                .get_mut(name)
                .ok_or_else(|| unknown("missing from the parent".into())),
            false => Err(unknown(format!(
                "not a field; use <node>.<field> or one of {}",
                MATERIAL_FIELDS.join(", ")
            ))),
        };
    };
    let variant = material
        .get_mut("nodes")
        .and_then(|nodes| nodes.get_mut(node))
        .and_then(Value::as_object_mut)
        .and_then(|n| n.values_mut().next())
        .ok_or_else(|| unknown(format!("the parent has no node {node:?}")))?;
    let fields = variant
        .as_object_mut()
        .ok_or_else(|| unknown(format!("node {node:?} has no fields")))?;
    let names = fields.keys().cloned().collect::<Vec<_>>().join(", ");
    fields.get_mut(field).ok_or_else(|| {
        unknown(format!(
            "node {node:?} has no field {field:?} (it has {names})"
        ))
    })
}
