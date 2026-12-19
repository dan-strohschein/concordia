//! Uniforms as Slang material parameters: each value uniform becomes one parameter per element
//! (arrays and matrices are split), each `sampler2D` a texture parameter, and scene-read samplers
//! stand-ins. `source_color` values are converted from sRGB to linear, as Godot does. An
//! `instance uniform` of one to four floats is a per-instance parameter (M21 21.10): read from the
//! instance's block, declared by an `instance.*` node of the stand-in.

use std::collections::BTreeMap;

use concordia_material_graph::ParamValue;
use concordia_material_graph::slang::SlangParam;

use super::consts::{ConstEnv, Value};
use super::names::slang_name;
use super::notes::{Note, NoteKind, Unsupported};
use super::types::{SamplerKind, Scalar, Ty};
use crate::shader::ast::{Uniform, UniformScope};

/// How a texture is decoded, from its hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexUsage {
    /// `source_color`: sRGB.
    Color,
    /// No hint: linear data.
    Data,
    /// `hint_normal`: a normal map.
    Normal,
}

/// A scene read a sampler stands for (M21 21.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneTex {
    /// `hint_screen_texture`.
    Color,
    /// `hint_depth_texture`.
    Depth,
    /// `hint_normal_roughness_texture`.
    NormalRoughness,
}

impl SceneTex {
    /// What sampling it gives where the engine has no such read (the normal-roughness buffer).
    pub fn stand_in(self) -> &'static str {
        match self {
            Self::Color => "float4(0.0, 0.0, 0.0, 1.0)",
            Self::Depth => "float4(0.0)",
            Self::NormalRoughness => "float4(0.5, 0.5, 1.0, 1.0)",
        }
    }

    /// A read of it at screen point `uv` (Slang), as Godot's sampler returns it: the scene
    /// colour with alpha 1, or the reverse-Z device depth in red (`None`: no such read).
    pub fn read(self, uv: &str) -> Option<String> {
        match self {
            Self::Color => Some(format!("float4(gd_cx.d.scene_color({uv}), 1.0)")),
            Self::Depth => Some(format!("float4(gd_cx.d.scene_depth({uv}), 0.0, 0.0, 1.0)")),
            Self::NormalRoughness => None,
        }
    }

    /// Godot 3's built-in scene samplers (`SCREEN_TEXTURE`, `DEPTH_TEXTURE`), which Godot 4
    /// replaced with the uniform hints.
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "SCREEN_TEXTURE" => Some(Self::Color),
            "DEPTH_TEXTURE" => Some(Self::Depth),
            _ => None,
        }
    }
}

/// How a value uniform reads from its parameters.
#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    /// The parameter as is (`float`, `float2`, `float3`, `float4`).
    Plain,
    /// The first components of a colour (`vec3 : source_color` held as a colour).
    Narrow(&'static str),
    /// A conversion to an integer or boolean type (`int(p.x)`, `(p.x != 0.0)`).
    Convert(Ty),
    /// A matrix from its column parameters.
    Matrix(u8),
}

/// What a uniform became.
#[derive(Debug, Clone, PartialEq)]
pub enum UniformKind {
    /// Parameters holding its value: one per element of an array (`count` elements).
    Value {
        /// The parameters of each element (a matrix has one per column).
        params: Vec<Vec<String>>,
        /// How an element reads.
        read: Read,
        /// The array length (`None`: not an array).
        count: Option<usize>,
    },
    /// A per-instance parameter (`instance uniform`, M21 21.10).
    Instance(InstanceParam),
    /// A texture parameter.
    Texture {
        /// Its parameter.
        param: String,
        /// `repeat_disable`: UVs are clamped.
        clamp: bool,
        /// How its image decodes.
        usage: TexUsage,
        /// A texture array's layout parameter (M21 21.40: `sampler2DArray`).
        layout: Option<String>,
    },
    /// A scene read (not yet available).
    Scene(SceneTex),
    /// A sampler the engine can't sample (3D, cube, array).
    Unsampled,
}

/// A per-instance parameter: an `instance.*` node of the stand-in, named like the uniform.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceParam {
    /// The `instance.*` op declaring it.
    pub op: &'static str,
    /// Its default (`source_color` linear, with alpha).
    pub default: ParamValue,
    /// How it reads from its block row.
    pub read: &'static str,
}

impl InstanceParam {
    /// The parameter `u` is, if its type is one (float, vec2, vec3 or vec4, not an array).
    fn of(u: &Uniform, base: &Ty, default: ParamValue) -> Option<Self> {
        if u.scope != UniformScope::Instance || u.ty.array.is_some() {
            return None;
        }
        let color = matches!(default, ParamValue::Color(_));
        let (op, read) = match base {
            Ty::Scalar(Scalar::Float) => ("instance.float", ".x"),
            Ty::Vector(Scalar::Float, 2) => ("instance.vec2", ".xy"),
            Ty::Vector(Scalar::Float, 3) if color => ("instance.color", ".xyz"),
            Ty::Vector(Scalar::Float, 3) => ("instance.vec3", ".xyz"),
            Ty::Vector(Scalar::Float, 4) => ("instance.color", ""),
            _ => return None,
        };
        let default = match default {
            ParamValue::Vec4(v) => ParamValue::Color(v),
            d => d,
        };
        Some(Self { op, default, read })
    }

    /// The node's default literal.
    pub fn literal(&self) -> concordia_graph::Literal {
        use concordia_graph::Literal;
        match &self.default {
            ParamValue::Float(x) => Literal::Float(f64::from(*x)),
            ParamValue::Vec2(v) => Literal::Vec2(*v),
            ParamValue::Vec3(v) => Literal::Vec3(*v),
            ParamValue::Color(v) | ParamValue::Vec4(v) => Literal::Vec4(*v),
            _ => Literal::Float(0.0),
        }
    }
}

/// One uniform, as translated.
#[derive(Debug, Clone, PartialEq)]
pub struct UniformInfo {
    /// The Godot name.
    pub name: String,
    /// Its shading-language type.
    pub ty: Ty,
    /// What it became.
    pub kind: UniformKind,
    /// `source_color`.
    pub color: bool,
}

/// The shader's uniforms and the header parameters they declare.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Params {
    /// By Godot name.
    pub uniforms: BTreeMap<String, UniformInfo>,
    /// The header's parameters, by Slang name.
    pub header: BTreeMap<String, SlangParam>,
}

impl Params {
    /// The parameters of `uniforms`, with notes for what they can't keep.
    pub fn build(
        uniforms: &[Uniform],
        consts: &ConstEnv,
        notes: &mut Vec<Note>,
    ) -> Result<Self, Unsupported> {
        let mut out = Self::default();
        for u in uniforms {
            let info = out.uniform(u, consts, notes)?;
            scope_note(u, &info.kind, notes);
            out.uniforms.insert(u.name.clone(), info);
        }
        Ok(out)
    }

    fn uniform(
        &mut self,
        u: &Uniform,
        consts: &ConstEnv,
        notes: &mut Vec<Note>,
    ) -> Result<UniformInfo, Unsupported> {
        let count = match &u.ty.array {
            None => None,
            Some(Some(n)) => Some(consts.length(n).ok_or_else(|| {
                Unsupported::new(u.at, "uniform", "an array size that isn't a constant")
            })?),
            Some(None) => {
                return Err(Unsupported::new(
                    u.at,
                    "uniform",
                    format!("uniform `{}`: an array without a size", u.name),
                ));
            }
        };
        let base = Ty::named(&u.ty.name);
        let ty = match count {
            Some(n) => Ty::Array(Box::new(base.clone()), Some(n)),
            None => base.clone(),
        };
        let color = u.has_hint("source_color");
        let kind = match base {
            Ty::Sampler(kind) => self.sampler(u, kind, count, notes)?,
            _ => self.value(u, &base, count, consts, notes)?,
        };
        Ok(UniformInfo {
            name: u.name.clone(),
            ty,
            kind,
            color,
        })
    }

    fn sampler(
        &mut self,
        u: &Uniform,
        kind: SamplerKind,
        count: Option<usize>,
        notes: &mut Vec<Note>,
    ) -> Result<UniformKind, Unsupported> {
        if let Some(scene) = scene_hint(u) {
            if scene == SceneTex::NormalRoughness {
                notes.push(Note::new(
                    u.at,
                    NoteKind::NeedsAgent,
                    hint_name(scene),
                    format!(
                        "uniform `{}` reads the scene's normals and roughness ({}), which the \
                         engine doesn't keep; samples read {}",
                        u.name,
                        hint_name(scene),
                        scene.stand_in()
                    ),
                ));
            }
            return Ok(UniformKind::Scene(scene));
        }
        if count.is_some() {
            return Err(Unsupported::new(
                u.at,
                "uniform",
                format!(
                    "uniform `{}`: arrays of samplers have no engine equivalent",
                    u.name
                ),
            ));
        }
        if kind == SamplerKind::Other {
            notes.push(Note::new(
                u.at,
                NoteKind::NeedsAgent,
                u.ty.name.clone(),
                format!(
                    "uniform `{}`: materials sample 2D textures, texture arrays and \
                     volumes only; samples read zero",
                    u.name
                ),
            ));
            return Ok(UniformKind::Unsampled);
        }
        filter_notes(u, notes);
        let param = slang_name(&u.name);
        self.header.insert(
            param.clone(),
            SlangParam {
                default: ParamValue::Texture(default_texture(u).to_owned()),
                label: None,
                docs: None,
                min: None,
                max: None,
            },
        );
        let layout = matches!(kind, SamplerKind::Array2D | SamplerKind::Volume3D)
            .then(|| self.array_layout(&param));
        Ok(UniformKind::Texture {
            layout,
            param,
            clamp: u.has_hint("repeat_disable"),
            usage: match (u.has_hint("source_color"), u.has_hint("hint_normal")) {
                (true, _) => TexUsage::Color,
                (_, true) => TexUsage::Normal,
                _ => TexUsage::Data,
            },
        })
    }

    /// Declares texture array `param`'s layout parameter (layers, rows per layer, gutter rows,
    /// mips); its name.
    fn array_layout(&mut self, param: &str) -> String {
        let layout = concordia_script_protocol::asset::array::layout_name(param);
        self.header.insert(
            layout.clone(),
            SlangParam {
                default: ParamValue::Vec4([1.0, 1.0, 1.0, 1.0]),
                label: None,
                docs: Some(
                    "The texture array's layers, rows per layer, gutter rows and mips.".to_owned(),
                ),
                min: None,
                max: None,
            },
        );
        layout
    }

    fn value(
        &mut self,
        u: &Uniform,
        base: &Ty,
        count: Option<usize>,
        consts: &ConstEnv,
        notes: &mut Vec<Note>,
    ) -> Result<UniformKind, Unsupported> {
        let color = u.has_hint("source_color");
        let shape = Shape::of(base, color).ok_or_else(|| {
            Unsupported::new(
                u.at,
                "uniform",
                format!(
                    "uniform `{}`: type {} can't be a parameter",
                    u.name, u.ty.name
                ),
            )
        })?;
        let defaults = self.defaults(u, &shape, count, consts, notes);
        if let Some(p) = defaults
            .first()
            .and_then(|e| e.first())
            .and_then(|d| InstanceParam::of(u, base, d.clone()))
        {
            return Ok(UniformKind::Instance(p));
        }
        let (min, max) = range(u, consts);
        let name = slang_name(&u.name);
        let mut params = Vec::new();
        for (k, element) in defaults.iter().enumerate() {
            let element_name = match count {
                Some(_) => format!("{name}_{k}"),
                None => name.clone(),
            };
            let mut columns = Vec::new();
            for (c, value) in element.iter().enumerate() {
                let param = match shape.columns {
                    1 => element_name.clone(),
                    _ => format!("{element_name}_c{c}"),
                };
                self.header.insert(
                    param.clone(),
                    SlangParam {
                        default: value.clone(),
                        label: None,
                        docs: None,
                        min: min.filter(|_| matches!(value, ParamValue::Float(_))),
                        max: max.filter(|_| matches!(value, ParamValue::Float(_))),
                    },
                );
                columns.push(param);
            }
            params.push(columns);
        }
        Ok(UniformKind::Value {
            params,
            read: shape.read,
            count,
        })
    }

    /// Each element's default (one value per column), from the uniform's initializer.
    fn defaults(
        &self,
        u: &Uniform,
        shape: &Shape,
        count: Option<usize>,
        consts: &ConstEnv,
        notes: &mut Vec<Note>,
    ) -> Vec<Vec<ParamValue>> {
        let elements = count.unwrap_or(1);
        let width = usize::from(shape.width) * usize::from(shape.columns);
        let flat = match &u.default {
            None => vec![0.0; width * elements],
            Some(e) => match consts.eval(e).map(Value::flatten) {
                Some(v) if v.len() == width * elements => v,
                Some(v) if v.len() == 1 => vec![v[0]; width * elements],
                _ => {
                    notes.push(Note::new(
                        u.at,
                        NoteKind::Approximated,
                        "uniform_default",
                        format!(
                            "uniform `{}`: its default isn't a constant this reads; zero is used",
                            u.name
                        ),
                    ));
                    vec![0.0; width * elements]
                }
            },
        };
        flat.chunks(width)
            .map(|element| {
                element
                    .chunks(usize::from(shape.width))
                    .map(|column| shape.value(column))
                    .collect()
            })
            .collect()
    }
}

/// A value uniform's parameter shape: the kind of each column and how it reads back.
struct Shape {
    width: u8,
    columns: u8,
    color: bool,
    read: Read,
}

impl Shape {
    fn of(ty: &Ty, color: bool) -> Option<Self> {
        let shape = |width, columns, read| Self {
            width,
            columns,
            color,
            read,
        };
        Some(match ty {
            Ty::Scalar(Scalar::Float) => shape(1, 1, Read::Plain),
            Ty::Vector(Scalar::Float, 3) if color => shape(3, 1, Read::Narrow(".xyz")),
            Ty::Vector(Scalar::Float, n) => shape(*n, 1, Read::Plain),
            Ty::Scalar(_) | Ty::Vector(..) => {
                let width = ty.width()?;
                shape(width, 1, Read::Convert(ty.clone()))
            }
            Ty::Matrix(n) => shape(*n, *n, Read::Matrix(*n)),
            _ => return None,
        })
    }

    /// One column's value (`source_color` converted to linear).
    fn value(&self, column: &[f64]) -> ParamValue {
        let f = |i: usize| column.get(i).copied().unwrap_or(0.0) as f32;
        if self.color {
            let c =
                |i| crate::map::value::srgb_to_linear(column.get(i).copied().unwrap_or(0.0)) as f32;
            let alpha = column.get(3).map_or(1.0, |a| *a as f32);
            return ParamValue::Color([c(0), c(1), c(2), alpha]);
        }
        match self.width {
            1 => ParamValue::Float(f(0)),
            2 => ParamValue::Vec2([f(0), f(1)]),
            3 => ParamValue::Vec3([f(0), f(1), f(2)]),
            _ => ParamValue::Vec4([f(0), f(1), f(2), f(3)]),
        }
    }
}

/// A uniform's value from the material, as its parameters' values (`None`: not a value this
/// reads). `values` are the flat components Godot saved.
pub fn material_values(info: &UniformInfo, values: &[f64]) -> Option<Vec<(String, ParamValue)>> {
    let UniformKind::Value { params, .. } = &info.kind else {
        return None;
    };
    let base = match &info.ty {
        Ty::Array(inner, _) => (**inner).clone(),
        t => t.clone(),
    };
    let shape = Shape::of(&base, info.color)?;
    let width = usize::from(shape.width);
    let mut out = Vec::new();
    for (element, columns) in params.iter().enumerate() {
        for (c, param) in columns.iter().enumerate() {
            let start = (element * columns.len() + c) * width;
            let column = values.get(start..start + width)?;
            out.push((param.clone(), shape.value(column)));
        }
    }
    Some(out)
}

/// The `hint_range(min, max[, step])` bounds of a float uniform.
pub(super) fn range(u: &Uniform, consts: &ConstEnv) -> (Option<f32>, Option<f32>) {
    let Some(h) = u.hints.iter().find(|h| h.name == "hint_range") else {
        return (None, None);
    };
    let bound = |k: usize| {
        let v = consts.eval(h.args.get(k)?)?.flatten();
        Some(*v.first()? as f32)
    };
    match (bound(0), bound(1)) {
        (Some(lo), Some(hi)) if lo <= hi => (Some(lo), Some(hi)),
        _ => (None, None),
    }
}

fn scene_hint(u: &Uniform) -> Option<SceneTex> {
    [
        ("hint_screen_texture", SceneTex::Color),
        ("hint_depth_texture", SceneTex::Depth),
        ("hint_normal_roughness_texture", SceneTex::NormalRoughness),
    ]
    .into_iter()
    .find(|(h, _)| u.has_hint(h))
    .map(|(_, s)| s)
}

fn hint_name(scene: SceneTex) -> &'static str {
    match scene {
        SceneTex::Color => "hint_screen_texture",
        SceneTex::Depth => "hint_depth_texture",
        SceneTex::NormalRoughness => "hint_normal_roughness_texture",
    }
}

/// The texture a sampler reads before the material sets one (Godot's `hint_default_*`).
fn default_texture(u: &Uniform) -> &'static str {
    if u.has_hint("hint_normal") {
        "builtin:texture/normal_flat"
    } else if u.has_hint("hint_default_black") || u.has_hint("hint_default_transparent") {
        "builtin:texture/black"
    } else {
        "builtin:texture/white"
    }
}

/// Filter and anisotropy hints: the engine's samplers are trilinear and repeat.
fn filter_notes(u: &Uniform, notes: &mut Vec<Note>) {
    for h in &u.hints {
        let filtered = h.name.starts_with("filter_") && !h.name.starts_with("filter_linear");
        if filtered || h.name == "hint_anisotropy" {
            notes.push(Note::new(
                u.at,
                NoteKind::Approximated,
                h.name.clone(),
                format!(
                    "uniform `{}`: `{}` isn't kept; materials sample with trilinear filtering",
                    u.name, h.name
                ),
            ));
        }
    }
}

/// `global` uniforms, and `instance` ones per-instance parameters can't hold, are material
/// parameters.
fn scope_note(u: &Uniform, kind: &UniformKind, notes: &mut Vec<Note>) {
    let note = match u.scope {
        UniformScope::Material => return,
        UniformScope::Instance if matches!(kind, UniformKind::Instance(_)) => return,
        UniformScope::Instance => Note::new(
            u.at,
            NoteKind::NeedsAgent,
            "instance_uniform",
            format!(
                "instance uniform `{}` ({}) is a material parameter (every instance shares its \
                 value): per-instance parameters are float, vec2, vec3 or vec4",
                u.name, u.ty.name
            ),
        ),
        UniformScope::Global => Note::new(
            u.at,
            NoteKind::NeedsAgent,
            "global_uniform",
            format!(
                "global uniform `{}` is a material parameter with its default (the project's \
                 global shader parameters aren't imported)",
                u.name
            ),
        ),
    };
    notes.push(note);
}
