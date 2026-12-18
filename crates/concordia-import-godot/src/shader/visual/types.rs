//! Port types, their conversions and literals, as a VisualShader graph connects them.

use crate::text::GodotVariant;

/// A port's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ty {
    Float,
    Int,
    UInt,
    Bool,
    Vec2,
    Vec3,
    Vec4,
    Mat4,
    Sampler,
}

impl Ty {
    /// The shading-language spelling.
    pub fn glsl(self) -> &'static str {
        match self {
            Self::Float => "float",
            Self::Int => "int",
            Self::UInt => "uint",
            Self::Bool => "bool",
            Self::Vec2 => "vec2",
            Self::Vec3 => "vec3",
            Self::Vec4 => "vec4",
            Self::Mat4 => "mat4",
            Self::Sampler => "sampler2D",
        }
    }

    /// The float vector of `n` components (a float when 1).
    pub fn vec(n: usize) -> Self {
        match n {
            2 => Self::Vec2,
            3 => Self::Vec3,
            4 => Self::Vec4,
            _ => Self::Float,
        }
    }

    /// The component count of a float or float vector.
    pub fn width(self) -> Option<usize> {
        match self {
            Self::Float => Some(1),
            Self::Vec2 => Some(2),
            Self::Vec3 => Some(3),
            Self::Vec4 => Some(4),
            _ => None,
        }
    }

    /// Godot's `VisualShaderNode.PortType` (`None`: not a value port).
    pub fn port(n: i64) -> Option<Self> {
        Some(match n {
            0 => Self::Float,
            1 => Self::Int,
            2 => Self::UInt,
            3 => Self::Vec2,
            4 => Self::Vec3,
            5 => Self::Vec4,
            6 => Self::Bool,
            7 => Self::Mat4,
            8 => Self::Sampler,
            _ => return None,
        })
    }

    /// Its zero (a sampler has none).
    pub fn zero(self) -> String {
        match self {
            Self::Float => "0.0".to_owned(),
            Self::Int => "0".to_owned(),
            Self::UInt => "0u".to_owned(),
            Self::Bool => "false".to_owned(),
            Self::Mat4 => "mat4(1.0)".to_owned(),
            Self::Vec2 | Self::Vec3 | Self::Vec4 | Self::Sampler => {
                format!("{}(0.0)", Self::vec(self.width().unwrap_or(4)).glsl())
            }
        }
    }
}

/// `expr` of type `from` as `to`, as Godot converts across a connection (`None`: it can't).
pub(super) fn convert(expr: &str, from: Ty, to: Ty) -> Option<String> {
    use Ty::{Bool, Float, Int, Mat4, Sampler, UInt};
    if from == to {
        return Some(expr.to_owned());
    }
    Some(match (from, to) {
        (Sampler, _) | (_, Sampler) | (Mat4, _) | (_, Mat4) => return None,
        (Bool, _) => convert(&format!("({expr} ? 1.0 : 0.0)"), Float, to)?,
        (Int | UInt, Bool) => format!("({expr} != {})", from.zero()),
        (Int | UInt, _) => convert(&format!("float({expr})"), Float, to)?,
        (_, Bool) => format!("({} > 0.0)", convert(expr, from, Float)?),
        (_, Int | UInt) => format!("{}({})", to.glsl(), convert(expr, from, Float)?),
        _ => resize(expr, from.width()?, to.width()?),
    })
}

/// A float vector of `from` components as one of `to` (truncated, or padded with zeros).
fn resize(expr: &str, from: usize, to: usize) -> String {
    const XYZW: &str = "xyzw";
    match (from, to) {
        (1, _) => format!("{}({expr})", Ty::vec(to).glsl()),
        _ if to < from => format!("{expr}.{}", &XYZW[..to]),
        _ => {
            let zeros = vec!["0.0"; to - from].join(", ");
            format!("{}({expr}, {zeros})", Ty::vec(to).glsl())
        }
    }
}

/// A float literal the shading language reads (non-finite values become zero).
pub(super) fn float(f: f64) -> String {
    if !f.is_finite() {
        return "0.0".to_owned();
    }
    let s = format!("{f:?}");
    match s.split_once('e') {
        Some((m, e)) if !m.contains('.') => format!("{m}.0e{e}"),
        _ => s,
    }
}

/// A list of float literals.
fn floats(v: &[f64]) -> String {
    v.iter().map(|f| float(*f)).collect::<Vec<_>>().join(", ")
}

/// A Godot value as a literal and its type (`None`: not a port value).
pub(super) fn literal(v: &GodotVariant) -> Option<(Ty, String)> {
    Some(match v {
        GodotVariant::Bool(b) => (Ty::Bool, b.to_string()),
        GodotVariant::Int(i) => (Ty::Int, i.to_string()),
        GodotVariant::Float(f) => (Ty::Float, float(*f)),
        GodotVariant::Vector2(c) => (Ty::Vec2, format!("vec2({})", floats(c))),
        GodotVariant::Vector3(c) => (Ty::Vec3, format!("vec3({})", floats(c))),
        GodotVariant::Vector4(c) | GodotVariant::Quaternion(c) | GodotVariant::Color(c) => {
            (Ty::Vec4, format!("vec4({})", floats(c)))
        }
        GodotVariant::Transform3D(t) => {
            let col = |i: usize| floats(&[t[i], t[i + 3], t[i + 6], 0.0]);
            let origin = floats(&[t[9], t[10], t[11], 1.0]);
            (
                Ty::Mat4,
                format!(
                    "mat4(vec4({}), vec4({}), vec4({}), vec4({origin}))",
                    col(0),
                    col(1),
                    col(2)
                ),
            )
        }
        _ => return None,
    })
}

/// A literal of `v` typed `to` (converted when Godot stored another type).
pub(super) fn literal_as(v: &GodotVariant, to: Ty) -> Option<String> {
    let (ty, code) = literal(v)?;
    convert(&code, ty, to)
}
