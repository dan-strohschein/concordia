//! Slang materials (M21 21.14a, ADR-0441): a material whose GPU code is a hand-written `.slang`
//! file instead of a generated graph. The file starts with a header block declaring its
//! parameters, the drives it writes, its per-frame use and its World Position Offset bound; its
//! code fills those drives through the same `IShaderData` contract generated graphs use, so it
//! plugs into every pass unchanged. The material's graph is its CPU stand-in.

mod bind;
mod check;
mod emit;
mod source;

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use bind::{ParamSlot, SlangBindError, SlangPart, check_overrides};
pub use check::{LIGHT_SIGNATURE, PIXEL_SIGNATURE, VERTEX_SIGNATURE};
pub(crate) use emit::emit_material;
pub use emit::{LIGHT_FUNCTION, PIXEL_FUNCTION, VERTEX_FUNCTION, drive_field};
pub use source::{HEADER_END, HEADER_START, header_block};

/// A parameter's kind with its value (a default in the header, an override in a material).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "SlangParamValue")]
pub enum ParamValue {
    /// A number (`float`).
    Float(f32),
    /// Two numbers (`float2`).
    Vec2([f32; 2]),
    /// Three numbers (`float3`).
    Vec3([f32; 3]),
    /// Four numbers (`float4`).
    Vec4([f32; 4]),
    /// A linear colour with alpha (`float4`), shown as a colour picker.
    Color([f32; 4]),
    /// A texture reference (`asset:<id>` or `builtin:texture/<name>`), read with
    /// `cx.d.sample(p.<name>, uv)` (its index is a `uint`).
    Texture(String),
}

impl ParamValue {
    /// The kind's name, as the header spells it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Float(_) => "Float",
            Self::Vec2(_) => "Vec2",
            Self::Vec3(_) => "Vec3",
            Self::Vec4(_) => "Vec4",
            Self::Color(_) => "Color",
            Self::Texture(_) => "Texture",
        }
    }

    /// The Slang type of the parameter's field in `MaterialParams`.
    pub fn slang_type(&self) -> &'static str {
        match self {
            Self::Float(_) => "float",
            Self::Vec2(_) => "float2",
            Self::Vec3(_) => "float3",
            Self::Vec4(_) | Self::Color(_) => "float4",
            Self::Texture(_) => "uint",
        }
    }

    /// The value as a slot (unused components zero; `None` for a texture).
    pub fn slot(&self) -> Option<[f32; 4]> {
        match self {
            Self::Float(x) => Some([*x, 0.0, 0.0, 0.0]),
            Self::Vec2(v) => Some([v[0], v[1], 0.0, 0.0]),
            Self::Vec3(v) => Some([v[0], v[1], v[2], 0.0]),
            Self::Vec4(v) | Self::Color(v) => Some(*v),
            Self::Texture(_) => None,
        }
    }

    /// Whether every number is finite.
    pub fn is_finite(&self) -> bool {
        self.slot().is_none_or(|s| s.iter().all(|x| x.is_finite()))
    }

    /// `value` as a value of this one's kind (M21 21.40, Unreal's `Set*ParameterValue` by
    /// name): a number, 1 to 4 numbers (a colour of 3 takes alpha 1), a texture reference, or
    /// the tagged form (`{"Float": 1.0}`) of the same kind.
    pub fn shaped_like(&self, value: &serde_json::Value) -> Result<Self, String> {
        if value.is_object() {
            let tagged: Self = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            return match tagged.kind() == self.kind() {
                true => Ok(tagged),
                false => Err(format!(
                    "a {} parameter, not {}",
                    self.kind(),
                    tagged.kind()
                )),
            };
        }
        if let Self::Texture(_) = self {
            return value
                .as_str()
                .map(|t| Self::Texture(t.to_owned()))
                .ok_or_else(|| "a Texture parameter takes a texture reference".to_owned());
        }
        let numbers = numbers(value)
            .ok_or_else(|| format!("a {} parameter takes numbers, not {value}", self.kind()))?;
        let shaped = match (self, numbers.as_slice()) {
            (Self::Float(_), [x]) => Self::Float(*x),
            (Self::Vec2(_), [x, y]) => Self::Vec2([*x, *y]),
            (Self::Vec3(_), [x, y, z]) => Self::Vec3([*x, *y, *z]),
            (Self::Vec4(_), [x, y, z, w]) => Self::Vec4([*x, *y, *z, *w]),
            (Self::Color(_), [r, g, b]) => Self::Color([*r, *g, *b, 1.0]),
            (Self::Color(_), [r, g, b, a]) => Self::Color([*r, *g, *b, *a]),
            _ => {
                return Err(format!(
                    "a {} parameter doesn't take {} numbers",
                    self.kind(),
                    numbers.len()
                ));
            }
        };
        match shaped.is_finite() {
            true => Ok(shaped),
            false => Err("numbers must be finite".to_owned()),
        }
    }
}

/// A JSON number or array of numbers as `f32`s.
fn numbers(value: &serde_json::Value) -> Option<Vec<f32>> {
    match value {
        serde_json::Value::Number(n) => Some(vec![n.as_f64()? as f32]),
        serde_json::Value::Array(items) => {
            items.iter().map(|v| v.as_f64().map(|x| x as f32)).collect()
        }
        _ => None,
    }
}

/// A declared parameter: its default and how the editor shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SlangParam {
    /// The kind and default value.
    pub default: ParamValue,
    /// The editor's label (the name when absent).
    #[serde(default)]
    pub label: Option<String>,
    /// A one-line description (the editor's tooltip).
    #[serde(default)]
    pub docs: Option<String>,
    /// The slider's lowest value (a `Float` only).
    #[serde(default)]
    pub min: Option<f32>,
    /// The slider's highest value (a `Float` only).
    #[serde(default)]
    pub max: Option<f32>,
}

/// A Slang material's header block: what the code declares, read before it compiles.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct SlangHeader {
    /// Parameters by name (a Slang identifier); their values are material data.
    pub parameters: BTreeMap<String, SlangParam>,
    /// The drive targets the code writes, as `<node>.<field>` (`vertex.world_position_offset`
    /// for the vertex function, `light.diffuse` and `light.specular` for the light function).
    pub drives: Vec<String>,
    /// The code changes between frames on a still surface (also found from its reads of
    /// `cx.i.time`, `cx.i.camera` and `cx.i.view`).
    pub per_frame: bool,
    /// The longest World Position Offset in metres (the material's own bound when absent).
    pub max_world_position_offset: Option<f32>,
    /// How the bound follows each instance (M21 21.84; world units by default).
    pub offset_scaling: crate::OffsetScaling,
}

/// A Slang material's source as imported: its file, its text and its header.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SlangModule {
    /// The project-relative path diagnostics name.
    pub file: String,
    /// The whole file (the header is a comment in it).
    pub code: String,
    /// The parsed header.
    pub header: SlangHeader,
}

impl SlangModule {
    /// Whether the code changes between frames on a still surface: declared, or reading the
    /// per-frame inputs generated graphs' templates read.
    pub fn per_frame(&self) -> bool {
        self.header.per_frame
            || crate::program::PER_FRAME_INPUTS
                .iter()
                .any(|i| self.code.contains(i))
    }

    /// The effective parameter values: each default, overridden by `overrides`.
    pub fn values(&self, overrides: &BTreeMap<String, ParamValue>) -> BTreeMap<String, ParamValue> {
        self.header
            .parameters
            .iter()
            .map(|(name, p)| {
                let value = overrides.get(name).unwrap_or(&p.default);
                (name.clone(), value.clone())
            })
            .collect()
    }
}

/// How the CPU stand-in (the material's graph) compares with its Slang on the GPU.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum StandIn {
    /// It computes the same drives: the oracle checks the GPU against it within `tolerance`
    /// (per colour channel).
    Matches {
        /// The largest per-channel difference allowed.
        #[reflect(range(min = 0.0, max = 1.0))]
        tolerance: f32,
    },
    /// It only approximates the Slang (the CPU, the path tracer and the oracle say so).
    Approximate {
        /// What it leaves out.
        reason: String,
    },
}

impl Default for StandIn {
    fn default() -> Self {
        Self::Approximate {
            reason: String::new(),
        }
    }
}

impl StandIn {
    /// The oracle's tolerance (`None`: approximate, so the oracle reports instead of comparing).
    pub fn tolerance(&self) -> Option<f32> {
        match self {
            Self::Matches { tolerance } => Some(*tolerance),
            Self::Approximate { .. } => None,
        }
    }
}

/// A problem in a Slang material's source, at its file, line and column (1-based).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{file}:{line}:{col}: {message}")]
pub struct SlangProblem {
    /// The project-relative file.
    pub file: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// What's wrong.
    pub message: String,
}

/// Compiles a Slang material's generated module for every stage it runs in (the toolchain lives
/// outside this crate: the renderer implements it over `slangc`).
pub trait SlangCompile: Send + Sync {
    /// Compiles `code` (an `emit_slang` module); `vertex` when it has `shader_wpo`. The
    /// compiler's errors, each at its file and line.
    fn compile(&self, code: &str, vertex: bool) -> Result<(), Vec<SlangProblem>>;
}
