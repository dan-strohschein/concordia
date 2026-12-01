//! `game_params`: gameplay state in effects. An effect parameter is bound to a component field on
//! its entity with `Bind("Health/current")` in `VfxEffect.params`: the component's reflected
//! name, then a JSON Pointer into it (RFC 6901). [`check_bind_path`] resolves the path through
//! reflection (a bad path is a `Schema` diagnostic naming the field); extraction reads the value
//! with [`read_bound_json`] every tick, so a field changed on tick N is in that tick's frame. The
//! binding reads simulation state into presentation, never the other way (ADR-0242 item 3).
//!
//! The interface's record is every effect parameter as the instance resolves it this frame
//! (`codegen::param_words`, the simulation's own parameter block), uploaded once per frame; `Param(..)` arguments read the same values.

use concordia_core::id::EntityId;
use concordia_reflect::{Primitive, Shape, TypeInfo, TypeRegistry};
use concordia_terra::World;

use super::{
    DataInterface, FrameInputs, InterfaceBinding, InterfaceError, InterfaceMirror, InterfaceParam,
    mirror_any,
};
use crate::codegen::{PARAM_WORDS, param_words};
use crate::format::{AttrType, Value};

const API: &str = include_str!("slang/game_params.slang");

/// A binding path that doesn't resolve, or a value that can't be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BindError {
    /// No `/` between the component and the field.
    #[error("`{0}` is not `Component/field` (a component name, then a JSON Pointer into it)")]
    Shape(String),
    /// No component of that name is registered.
    #[error("no component is named `{0}`")]
    UnknownComponent(String),
    /// The pointer leaves the component's fields.
    #[error("`{component}` has no field `{field}` (at `{path}`)")]
    UnknownField {
        /// The component.
        component: String,
        /// The first token that doesn't resolve.
        field: String,
        /// The whole path.
        path: String,
    },
    /// The field isn't a number or a vector of the parameter's type.
    #[error("`{path}` is {found}, the parameter is {expected:?}")]
    Type {
        /// The path.
        path: String,
        /// What the field holds.
        found: String,
        /// The parameter's type.
        expected: AttrType,
    },
    /// The entity lacks the component this tick.
    #[error("the entity has no `{0}`")]
    Absent(String),
}

/// Splits `Component/a/b` into the component and the pointer `/a/b`.
fn split(path: &str) -> Result<(&str, String), BindError> {
    match path.split_once('/') {
        Some((c, rest)) if !c.is_empty() && !rest.is_empty() => Ok((c, format!("/{rest}"))),
        _ => Err(BindError::Shape(path.to_owned())),
    }
}

/// Unescapes one JSON Pointer token.
fn token(t: &str) -> String {
    t.replace("~1", "/").replace("~0", "~")
}

/// What a leaf shape holds, as an attribute type.
fn leaf_type(info: &TypeInfo) -> Option<AttrType> {
    match &info.shape {
        Shape::Primitive(Primitive::F32 | Primitive::F64) => Some(AttrType::F32),
        Shape::Primitive(Primitive::U8 | Primitive::U16 | Primitive::U32) => Some(AttrType::U32),
        Shape::Primitive(Primitive::I8 | Primitive::I16 | Primitive::I32) => Some(AttrType::I32),
        Shape::Array { elem, len } if leaf_type(elem.info()) == Some(AttrType::F32) => match len {
            2 => Some(AttrType::Float2),
            3 => Some(AttrType::Float3),
            4 => Some(AttrType::Float4),
            _ => None,
        },
        Shape::Newtype { inner, .. } => leaf_type(inner.info()),
        _ => None,
    }
}

/// Checks that `path` names a field of a registered component whose value is `expected`.
pub fn check_bind_path(
    registry: &TypeRegistry,
    path: &str,
    expected: AttrType,
) -> Result<(), BindError> {
    let (component, pointer) = split(path)?;
    let registration = registry
        .get_by_name(component)
        .ok_or_else(|| BindError::UnknownComponent(component.to_owned()))?;
    let mut info = registration.info();
    for raw in pointer.split('/').skip(1) {
        let t = token(raw);
        let unknown = || BindError::UnknownField {
            component: component.to_owned(),
            field: t.clone(),
            path: path.to_owned(),
        };
        info = match &info.shape {
            Shape::Struct { fields, .. } => fields
                .iter()
                .find(|f| f.name == t)
                .map(|f| f.ty.info())
                .ok_or_else(unknown)?,
            Shape::Array { elem, len } => match t.parse::<usize>() {
                Ok(i) if i < *len => elem.info(),
                _ => return Err(unknown()),
            },
            Shape::List(elem) if t.parse::<usize>().is_ok() => elem.info(),
            Shape::Map { value } => value.info(),
            Shape::Newtype { inner, .. } => inner.info(),
            _ => return Err(unknown()),
        };
        while let Shape::Newtype { inner, .. } | Shape::Option(inner) = &info.shape {
            if leaf_type(info).is_some() {
                break;
            }
            info = inner.info();
        }
    }
    match leaf_type(info) {
        Some(found) if found == expected => Ok(()),
        found => Err(BindError::Type {
            path: path.to_owned(),
            found: found.map_or_else(|| format!("a {}", info.name), |f| format!("{f:?}")),
            expected,
        }),
    }
}

/// The JSON value at `path` on `entity` this tick (extraction reads it; [`bound_value`] types it).
pub fn read_bound_json(
    world: &World,
    entity: EntityId,
    path: &str,
) -> Result<serde_json::Value, BindError> {
    let (component, pointer) = split(path)?;
    let json = world
        .get_json(entity, component)
        .map_err(|_| BindError::Absent(component.to_owned()))?;
    json.pointer(&pointer)
        .cloned()
        .ok_or_else(|| BindError::UnknownField {
            component: component.to_owned(),
            field: pointer.clone(),
            path: path.to_owned(),
        })
}

/// A bound field's JSON as a value of `ty`.
pub fn bound_value(
    field: &serde_json::Value,
    path: &str,
    ty: AttrType,
) -> Result<Value, BindError> {
    let wrong = || BindError::Type {
        path: path.to_owned(),
        found: field.to_string(),
        expected: ty,
    };
    let floats = |n: usize| -> Result<Vec<f32>, BindError> {
        let a = field
            .as_array()
            .filter(|a| a.len() == n)
            .ok_or_else(wrong)?;
        a.iter()
            .map(|v| v.as_f64().map(|x| x as f32).ok_or_else(wrong))
            .collect()
    };
    Ok(match ty {
        AttrType::F32 => Value::F32(field.as_f64().ok_or_else(wrong)? as f32),
        AttrType::U32 => Value::U32(
            field
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(wrong)?,
        ),
        AttrType::I32 => Value::I32(
            field
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or_else(wrong)?,
        ),
        AttrType::Float2 => Value::Float2(floats(2)?.try_into().map_err(|_| wrong())?),
        AttrType::Float3 => Value::Float3(floats(3)?.try_into().map_err(|_| wrong())?),
        AttrType::Float4 => Value::Float4(floats(4)?.try_into().map_err(|_| wrong())?),
    })
}

/// The `game_params` interface.
#[derive(Debug, Clone, Copy, Default)]
pub struct GameParamsInterface;

impl GameParamsInterface {
    /// Its name.
    pub const NAME: &'static str = "game_params";

    /// The instance's parameter block, as `concordia-render`'s simulation uploads it
    /// (`codegen::param_words`: four words per parameter in name order).
    fn words(inputs: &FrameInputs) -> Vec<u32> {
        param_words(inputs.effect, &inputs.instance.params)
    }
}

impl DataInterface for GameParamsInterface {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn version(&self) -> u32 {
        1
    }

    fn slang_api(&self) -> String {
        API.to_owned()
    }

    fn params(&self) -> Vec<InterfaceParam> {
        vec![
            InterfaceParam {
                name: "sparx_game_param".to_owned(),
                signature: "float4 sparx_game_param(SparxCtx ctx, uint index)".to_owned(),
                doc: "Effect parameter `index` (by name order) as this instance resolves it this \
                      frame, bindings to component fields included."
                    .to_owned(),
            },
            InterfaceParam {
                name: "sparx_game_param_bits".to_owned(),
                signature: "uint4 sparx_game_param_bits(SparxCtx ctx, uint index)".to_owned(),
                doc: "The same parameter's words (for `U32` and `I32` parameters).".to_owned(),
            },
        ]
    }

    fn bind(&self, inputs: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let mut b = InterfaceBinding::default();
        b.word(inputs.effect.params.len() as u32);
        for w in Self::words(inputs) {
            b.word(w);
        }
        Ok(b)
    }

    fn cpu_mirror(&self, inputs: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        Ok(Box::new(GameParamsMirror {
            count: inputs.effect.params.len() as u32,
            words: Self::words(inputs),
        }))
    }
}

/// The CPU mirror of `game_params`.
#[derive(Debug, Clone, PartialEq)]
pub struct GameParamsMirror {
    /// The parameter count.
    pub count: u32,
    /// The parameter block (four words per parameter, name order).
    pub words: Vec<u32>,
}

mirror_any!(GameParamsMirror);

impl GameParamsMirror {
    /// `sparx_game_param_bits`.
    pub fn bits(&self, index: u32) -> [u32; 4] {
        if index >= self.count {
            return [0; 4];
        }
        let at = (PARAM_WORDS * index) as usize;
        [0, 1, 2, 3].map(|k| self.words.get(at + k).copied().unwrap_or(0))
    }

    /// `sparx_game_param`.
    pub fn get(&self, index: u32) -> [f32; 4] {
        self.bits(index).map(f32::from_bits)
    }
}
