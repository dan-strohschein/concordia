//! Named material parameters (M21 21.40, ADR-0455): Unreal's scalar, vector and texture
//! parameters by name. A material's parameters are its Slang file's declared parameters and its
//! shader graph's `param.*` nodes; an instance sets one by name and its kind shapes the value.

use std::collections::BTreeMap;

use concordia_material_graph::ParamValue;

use crate::material::Material;

/// The `param.*` op of each parameter kind a graph declares.
const GRAPH_PARAMS: [(&str, &str); 3] = [
    ("param.float", "Float"),
    ("param.color", "Color"),
    ("param.texture", "Texture"),
];

impl Material {
    /// The material's named parameters with their current values: the Slang file's (when read)
    /// and the graph's `param.*` nodes (which a Slang material's stand-in shares).
    pub fn parameters(&self) -> BTreeMap<String, ParamValue> {
        let mut out = self.graph_parameters();
        if let Some(slang) = &self.slang {
            out.extend(slang.values());
        }
        out.extend(self.decal_parameters());
        out
    }

    /// Sets parameter `name` to `value` shaped by its kind (a number, 1–4 numbers, a texture
    /// reference, or the tagged value); errors name the parameters there are.
    pub fn set_parameter(&mut self, name: &str, value: &serde_json::Value) -> Result<(), String> {
        let known = self.parameters();
        let Some(current) = known.get(name) else {
            let names = known.keys().cloned().collect::<Vec<_>>().join(", ");
            return Err(format!(
                "the material has no parameter {name:?} (it has: {})",
                if names.is_empty() { "none" } else { &names }
            ));
        };
        let shaped = current.shaped_like(value)?;
        if self.is_plain_decal() {
            return self.set_decal_parameter(name, &shaped);
        }
        let one = BTreeMap::from([(name.to_owned(), shaped.clone())]);
        if let Some(shader) = &self.shader {
            self.shader = Some(shader.with_parameters(&one));
        }
        if let Some(slang) = &mut self.slang
            && slang
                .module
                .as_ref()
                .is_none_or(|m| m.header.parameters.contains_key(name))
        {
            slang.parameters.insert(name.to_owned(), shaped);
        }
        Ok(())
    }

    /// The graph's `param.*` nodes' values, by node name.
    fn graph_parameters(&self) -> BTreeMap<String, ParamValue> {
        let Some(shader) = &self.shader else {
            return BTreeMap::new();
        };
        shader
            .nodes
            .iter()
            .filter_map(|(name, node)| {
                let (_, kind) = GRAPH_PARAMS.iter().find(|(op, _)| *op == node.op)?;
                Some((name.clone(), graph_value(kind, node)))
            })
            .collect()
    }
}

/// A `param.*` node's value (its default when unset).
fn graph_value(kind: &str, node: &concordia_graph::Node) -> ParamValue {
    use concordia_graph::{Input, Literal};
    let literal = |pin: &str| match node.inputs.get(pin) {
        Some(Input::Value(l)) => Some(l.clone()),
        _ => None,
    };
    match kind {
        "Texture" => match literal("texture") {
            Some(Literal::Text(t)) => ParamValue::Texture(t),
            _ => ParamValue::Texture(String::new()),
        },
        "Color" => match literal("value") {
            Some(Literal::Vec4(v)) => ParamValue::Color(v),
            Some(Literal::Vec3(v)) => ParamValue::Color([v[0], v[1], v[2], 1.0]),
            _ => ParamValue::Color([1.0; 4]),
        },
        _ => match literal("value") {
            Some(Literal::Float(x)) => ParamValue::Float(x as f32),
            _ => ParamValue::Float(0.5),
        },
    }
}
