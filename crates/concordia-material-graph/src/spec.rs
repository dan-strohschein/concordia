//! What an op is: typed inputs with fallbacks, a result, outputs read from the result, a CPU
//! evaluation and the Slang expression the emitter writes. Both sides compute the same thing.

use crate::eval::ShaderIn;
use crate::value::Value;

/// An input pin's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinTy {
    /// One float.
    Float,
    /// Two floats.
    Vec2,
    /// Three floats.
    Vec3,
    /// Four floats.
    Vec4,
    /// Any width; the op's generic width is the widest such input (scalars splat).
    Num,
    /// Any width, read as a 3D point (missing components zero).
    Point,
    /// A texture.
    Texture,
}

impl PinTy {
    /// The fixed width, if any.
    pub fn width(self) -> Option<u8> {
        match self {
            Self::Float => Some(1),
            Self::Vec2 => Some(2),
            Self::Vec3 => Some(3),
            Self::Vec4 => Some(4),
            Self::Num | Self::Point | Self::Texture => None,
        }
    }
}

/// What an unconnected input reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fallback {
    /// A constant (splatting for generic pins).
    Const([f32; 4]),
    /// The surface's first UV set.
    Uv0,
    /// The world position.
    World,
    /// The world normal.
    Normal,
    /// Time in seconds.
    Time,
    /// The pixel's screen UV (M21 21.15).
    ScreenUv,
    /// Nothing: the input must be connected or given a value.
    Required,
}

/// An input pin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InSpec {
    /// Name.
    pub name: &'static str,
    /// Type.
    pub ty: PinTy,
    /// Unconnected value.
    pub fallback: Fallback,
}

/// The width of an op's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Res {
    /// The generic width.
    Generic,
    /// A fixed width.
    Fixed(u8),
    /// A texture (passed along, never computed).
    Texture,
}

/// Which part of the result an output is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sel {
    /// All of it.
    All,
    /// One component.
    Comp(u8),
    /// The first two.
    Xy,
    /// The first three.
    Xyz,
}

impl Sel {
    /// The output's width for a result of `width`.
    pub fn width(self, width: u8) -> u8 {
        match self {
            Self::All => width,
            Self::Comp(_) => 1,
            Self::Xy => 2,
            Self::Xyz => 3,
        }
    }

    /// The output from the result.
    pub fn read(self, v: &Value) -> Value {
        match self {
            Self::All => *v,
            Self::Comp(i) => Value::scalar(v.c[usize::from(i)]),
            Self::Xy => Value::of(v.c, 2),
            Self::Xyz => Value::of(v.c, 3),
        }
    }

    /// The Slang suffix that reads the output.
    pub fn swizzle(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Comp(0) => ".x",
            Self::Comp(1) => ".y",
            Self::Comp(2) => ".z",
            Self::Comp(_) => ".w",
            Self::Xy => ".xy",
            Self::Xyz => ".xyz",
        }
    }
}

/// An output pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutSpec {
    /// Name.
    pub name: &'static str,
    /// Which part of the result.
    pub sel: Sel,
}

/// What evaluation sees: the surface point, the widths and the textures.
pub struct Cx<'a> {
    /// The surface point.
    pub input: &'a ShaderIn,
    /// The op's generic width.
    pub generic: u8,
    /// The op's result width.
    pub width: u8,
    /// Texture `k` of the program at a UV.
    pub sample: &'a dyn Fn(usize, [f32; 2]) -> [f32; 4],
    /// The scene behind the pixel (M21 21.15).
    pub scene: &'a dyn crate::eval::SceneSource,
}

/// An op's CPU evaluation on its inputs (textures arrive as their index in `c[0]`).
pub type EvalFn = fn(&Cx, &[Value]) -> Value;

/// One op of the library.
#[derive(Clone)]
pub struct OpSpec {
    /// Stable id, `<family>.<name>`.
    pub op: &'static str,
    /// Palette family.
    pub family: &'static str,
    /// What it does.
    pub docs: &'static str,
    /// Inputs.
    pub inputs: Vec<InSpec>,
    /// The result's width.
    pub result: Res,
    /// Outputs.
    pub outputs: Vec<OutSpec>,
    /// CPU evaluation.
    pub eval: EvalFn,
    /// Slang: `{pin}` for each input, `{G}` and `{T}` for the generic and result types.
    pub slang: &'static str,
}

impl std::fmt::Debug for OpSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.op)
    }
}

impl OpSpec {
    /// Input `name`.
    pub fn input(&self, name: &str) -> Option<&InSpec> {
        self.inputs.iter().find(|p| p.name == name)
    }

    /// Output `name`'s index.
    pub fn output(&self, name: &str) -> Option<usize> {
        self.outputs.iter().position(|o| o.name == name)
    }
}

/// An input with a constant fallback of `width` components.
pub fn pin(name: &'static str, ty: PinTy, c: [f32; 4]) -> InSpec {
    InSpec {
        name,
        ty,
        fallback: Fallback::Const(c),
    }
}

/// A generic input, `d` when unconnected.
pub fn num(name: &'static str, d: f32) -> InSpec {
    pin(name, PinTy::Num, [d; 4])
}

/// A float input, `d` when unconnected.
pub fn float(name: &'static str, d: f32) -> InSpec {
    pin(name, PinTy::Float, [d, 0.0, 0.0, 0.0])
}

/// An input that reads `fallback` when unconnected.
pub fn reads(name: &'static str, ty: PinTy, fallback: Fallback) -> InSpec {
    InSpec { name, ty, fallback }
}

/// The single output `out`, all of the result.
pub fn out() -> Vec<OutSpec> {
    vec![OutSpec {
        name: "out",
        sel: Sel::All,
    }]
}

/// Outputs named after their selections.
pub fn outs(list: &[(&'static str, Sel)]) -> Vec<OutSpec> {
    list.iter()
        .map(|&(name, sel)| OutSpec { name, sel })
        .collect()
}
