//! `MaterialParams` (M21 21.10, ADR-0440 point 3): one entity's values for the per-instance
//! parameters its material declares (`instance.*` shader-graph nodes; Godot's `instance uniform`,
//! Unreal's Per-Instance Custom Data), plus four numbers of custom data (`input.instance_custom`,
//! Godot's `INSTANCE_CUSTOM`). The material, its shader and its draw batch stay shared.

use std::collections::BTreeMap;

use concordia_material_graph::{InstanceParam, ShaderProgram};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// One per-instance parameter's value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "MaterialParamValue")]
pub enum ParamValue {
    /// For an `instance.float`.
    Float(f32),
    /// For an `instance.vec2`.
    Vec2([f32; 2]),
    /// For an `instance.vec3`.
    Vec3([f32; 3]),
    /// For an `instance.color` (linear RGBA).
    Color([f32; 4]),
}

impl ParamValue {
    /// Its width: 1–4.
    pub fn width(&self) -> u8 {
        match self {
            Self::Float(_) => 1,
            Self::Vec2(_) => 2,
            Self::Vec3(_) => 3,
            Self::Color(_) => 4,
        }
    }

    /// Its components, the rest zero.
    pub fn components(&self) -> [f32; 4] {
        match *self {
            Self::Float(x) => [x, 0.0, 0.0, 0.0],
            Self::Vec2([x, y]) => [x, y, 0.0, 0.0],
            Self::Vec3([x, y, z]) => [x, y, z, 0.0],
            Self::Color(c) => c,
        }
    }

    /// The variant a parameter `width` wide takes, by name (its key in the JSON form); `None`
    /// outside 1–4.
    pub fn variant_name(width: u8) -> Option<&'static str> {
        (1..=4).contains(&width).then(|| Self::kind_for(width))
    }

    /// The variant a parameter `width` wide takes, by name.
    fn kind_for(width: u8) -> &'static str {
        match width {
            1 => "Float",
            2 => "Vec2",
            3 => "Vec3",
            _ => "Color",
        }
    }
}

/// Per-entity values of its material's per-instance parameters (missing ones keep the
/// material's defaults), and its custom data.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default)]
#[serde(deny_unknown_fields)]
pub struct MaterialParams {
    /// Values by parameter name (the material's `instance.*` node names).
    #[serde(default)]
    pub values: BTreeMap<String, ParamValue>,
    /// Four numbers the material reads with `input.instance_custom`.
    #[serde(default)]
    pub custom: [f32; 4],
}

/// Why an entity's `MaterialParams` doesn't fit its material.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MaterialParamsError {
    /// The material declares no per-instance parameter by that name.
    #[error("{name:?} is not a per-instance parameter of the material; it has: {known}")]
    Unknown {
        /// The name.
        name: String,
        /// The names it declares (or "none").
        known: String,
    },
    /// The value's type is not the parameter's.
    #[error("{name:?} takes a {want} value, not a {got}")]
    WrongType {
        /// The name.
        name: String,
        /// The variant the parameter takes.
        want: &'static str,
        /// The variant given.
        got: &'static str,
    },
    /// A value is NaN or infinite.
    #[error("{name:?} is not finite")]
    NotFinite {
        /// The parameter's name, or `custom`.
        name: String,
    },
}

impl MaterialParams {
    /// Values only, no custom data.
    pub fn with_values(values: impl IntoIterator<Item = (String, ParamValue)>) -> Self {
        Self {
            values: values.into_iter().collect(),
            custom: [0.0; 4],
        }
    }

    /// Every problem against `program` (the material's shader graph; `None`: it has none), in
    /// name order, custom data first. Empty when every value lands.
    pub fn problems(&self, program: Option<&ShaderProgram>) -> Vec<MaterialParamsError> {
        let mut out = Vec::new();
        if self.custom.iter().any(|x| !x.is_finite()) {
            out.push(MaterialParamsError::NotFinite {
                name: "custom".into(),
            });
        }
        let declared = program.map_or(&[][..], ShaderProgram::instance_params);
        for (name, value) in &self.values {
            if let Err(e) = check_value(name, value, declared) {
                out.push(e);
            }
        }
        out
    }

    /// [`Self::problems`]' first, as a result.
    pub fn check(&self, program: Option<&ShaderProgram>) -> Result<(), MaterialParamsError> {
        self.problems(program)
            .into_iter()
            .next()
            .map_or(Ok(()), Err)
    }

    /// The value it gives `param`, if it holds one that fits (others keep the default).
    pub fn value_for(&self, param: &InstanceParam) -> Option<[f32; 4]> {
        self.values
            .get(&param.name)
            .filter(|v| v.width() == param.width)
            .map(ParamValue::components)
            .filter(|c| c.iter().all(|x| x.is_finite()))
    }
}

/// The drawn instance's block for `program` with `params` (none: custom data zero, every
/// parameter its default); empty when the program reads no per-instance data.
pub fn instance_block(params: Option<&MaterialParams>, program: &ShaderProgram) -> Vec<[f32; 4]> {
    let custom = params.map_or([0.0; 4], |p| p.custom);
    program.instance_block(custom, &|param| params.and_then(|p| p.value_for(param)))
}

/// Whether `value` fits the parameter `name` of `declared`.
fn check_value(
    name: &str,
    value: &ParamValue,
    declared: &[InstanceParam],
) -> Result<(), MaterialParamsError> {
    let Some(param) = declared.iter().find(|p| p.name == name) else {
        let known: Vec<&str> = declared.iter().map(|p| p.name.as_str()).collect();
        return Err(MaterialParamsError::Unknown {
            name: name.to_owned(),
            known: match known.is_empty() {
                true => "none".into(),
                false => known.join(", "),
            },
        });
    };
    if value.width() != param.width {
        return Err(MaterialParamsError::WrongType {
            name: name.to_owned(),
            want: ParamValue::kind_for(param.width),
            got: ParamValue::kind_for(value.width()),
        });
    }
    match value.components().iter().all(|x| x.is_finite()) {
        true => Ok(()),
        false => Err(MaterialParamsError::NotFinite {
            name: name.to_owned(),
        }),
    }
}
