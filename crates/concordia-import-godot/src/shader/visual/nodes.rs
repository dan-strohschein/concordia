//! Each `VisualShaderNode*` class as code (from Godot's class docs: each class's ports, enums and
//! the formula its description gives). A node returns its output ports' types and expressions;
//! `Err` names why it stands in.

use std::collections::BTreeMap;

use super::emit::{Arrival, Port, Shared};
use super::stage::{self, Stage};
use super::types::{Ty, convert, float, literal_as};
use crate::text::{GodotVariant, Property, PropertyList};

/// What lowering one node sees and adds to.
pub(super) struct NodeCx<'a> {
    pub id: i64,
    pub stage: Stage,
    pub props: &'a [Property],
    /// Input port → what reaches it.
    pub arrivals: BTreeMap<i64, Arrival>,
    /// Statements before its outputs are read.
    pub lines: Vec<String>,
    pub shared: &'a mut Shared,
}

/// A node's outputs: each port's type and expression.
type Outputs = Result<Vec<(Ty, String)>, String>;

impl NodeCx<'_> {
    /// Input `port` as `ty`: its connection, else its stored default, else `default`.
    fn arg(&self, port: i64, ty: Ty, default: &str) -> String {
        match self.arrivals.get(&port) {
            Some(Arrival::Value(p)) => convert(&p.expr, p.ty, ty).unwrap_or_else(|| ty.zero()),
            Some(Arrival::StoodIn) => ty.zero(),
            None => self
                .stored_default(port)
                .and_then(|v| literal_as(v, ty))
                .unwrap_or_else(|| default.to_owned()),
        }
    }

    /// The value `default_input_values` keeps for `port`.
    fn stored_default(&self, port: i64) -> Option<&GodotVariant> {
        let pairs = self.props.value("default_input_values")?.as_array()?;
        pairs
            .as_chunks::<2>()
            .0
            .iter()
            .find(|[k, _]| k.as_int() == Some(port))
            .map(|[_, v]| v)
    }

    /// The connected value at `port`, as it arrives.
    fn raw(&self, port: i64) -> Option<&Port> {
        match self.arrivals.get(&port) {
            Some(Arrival::Value(p)) => Some(p),
            _ => None,
        }
    }

    fn connected(&self, port: i64) -> bool {
        self.arrivals.contains_key(&port)
    }

    fn int(&self, key: &str, default: i64) -> i64 {
        self.props
            .value(key)
            .and_then(GodotVariant::as_int)
            .unwrap_or(default)
    }

    fn flag(&self, key: &str) -> bool {
        self.props
            .value(key)
            .and_then(GodotVariant::as_bool)
            .unwrap_or(false)
    }

    fn text(&self, key: &str) -> &str {
        self.props
            .value(key)
            .and_then(GodotVariant::as_str)
            .unwrap_or("")
    }

    /// A name unique to this node (`tex_frg_4`).
    fn unique(&self, base: &str) -> String {
        format!("{base}_{}_{}", self.stage.prefix(), self.id)
    }
}

/// Node class `class` lowered.
pub(super) fn lower(class: &str, cx: &mut NodeCx<'_>) -> Outputs {
    let Some(name) = class.strip_prefix("VisualShaderNode") else {
        return Err(format!("{class} isn't a VisualShader node"));
    };
    match name {
        "Input" => input(cx),
        "FloatConstant"
        | "IntConstant"
        | "UIntConstant"
        | "BooleanConstant"
        | "ColorConstant"
        | "Vec2Constant"
        | "Vec3Constant"
        | "Vec4Constant"
        | "Transform3DConstant" => constant(name, cx),
        "FloatParameter" | "IntParameter" | "UIntParameter" | "BooleanParameter"
        | "ColorParameter" | "Vec2Parameter" | "Vec3Parameter" | "Vec4Parameter" => {
            parameter(name, cx)
        }
        "Texture2DParameter" => texture_parameter(cx),
        "Texture" => texture(cx),
        "FloatOp" => float_op(cx),
        "IntOp" => int_op(cx),
        "VectorOp" => vector_op(cx),
        "FloatFunc" => float_func(cx),
        "VectorFunc" => vector_func(cx),
        "ColorOp" => color_op(cx),
        "UVFunc" => uv_func(cx),
        "Clamp" => clamp(cx),
        "Step" | "SmoothStep" | "Mix" => interpolate(name, cx),
        "DotProduct" => Ok(vec![(
            Ty::Float,
            format!(
                "dot({}, {})",
                cx.arg(0, Ty::Vec3, "vec3(0.0)"),
                cx.arg(1, Ty::Vec3, "vec3(0.0)")
            ),
        )]),
        "VectorLen" | "VectorDistance" | "VectorCompose" | "VectorDecompose" => vector(name, cx),
        "Compare" => compare(cx),
        "If" => if_node(cx),
        "Switch" => switch(cx),
        "Remap" => remap(cx),
        "Fresnel" => Ok(vec![(Ty::Float, fresnel(cx))]),
        "Billboard" => billboard(cx),
        "ProximityFade" => proximity_fade(cx),
        "LinearSceneDepth" => linear_scene_depth(cx),
        "Expression" => expression(cx),
        "GlobalExpression" => {
            let code = cx.text("expression").to_owned();
            cx.shared.global(code);
            Ok(Vec::new())
        }
        "Reroute" => Ok(cx
            .raw(0)
            .map(|p| vec![(p.ty, p.expr.clone())])
            .unwrap_or_else(|| vec![(Ty::Float, "0.0".to_owned())])),
        "Comment" | "Frame" => Ok(Vec::new()),
        _ => Err(format!("{class} isn't translated")),
    }
}

fn input(cx: &NodeCx<'_>) -> Outputs {
    let name = cx.text("input_name");
    let (builtin, ty) =
        stage::input(name).ok_or_else(|| format!("input \"{name}\" isn't known"))?;
    Ok(vec![(ty, builtin)])
}

fn constant(name: &str, cx: &NodeCx<'_>) -> Outputs {
    let ty = match name {
        "FloatConstant" => Ty::Float,
        "IntConstant" => Ty::Int,
        "UIntConstant" => Ty::UInt,
        "BooleanConstant" => Ty::Bool,
        "Vec2Constant" => Ty::Vec2,
        "Vec3Constant" => Ty::Vec3,
        "Transform3DConstant" => Ty::Mat4,
        _ => Ty::Vec4,
    };
    let code = match cx.props.value("constant") {
        Some(v) => literal_as(v, ty).ok_or("its constant isn't readable")?,
        None if name == "ColorConstant" => "vec4(1.0)".to_owned(),
        None => ty.zero(),
    };
    let code = if ty == Ty::UInt && !code.ends_with('u') {
        format!("{code}u")
    } else {
        code
    };
    Ok(vec![(ty, code)])
}

fn parameter(name: &str, cx: &mut NodeCx<'_>) -> Outputs {
    let (ty, hint) = match name {
        "FloatParameter" => (Ty::Float, range_hint(cx)),
        "IntParameter" => (Ty::Int, range_hint(cx)),
        "UIntParameter" => (Ty::UInt, String::new()),
        "BooleanParameter" => (Ty::Bool, String::new()),
        "ColorParameter" => (Ty::Vec4, " : source_color".to_owned()),
        "Vec2Parameter" => (Ty::Vec2, String::new()),
        "Vec3Parameter" => (Ty::Vec3, String::new()),
        _ => (Ty::Vec4, String::new()),
    };
    let uniform = param_name(cx)?;
    let default = match cx.props.value("default_value") {
        Some(v) if cx.flag("default_value_enabled") => literal_as(v, ty)
            .map(|d| format!(" = {d}"))
            .unwrap_or_default(),
        _ => String::new(),
    };
    let qualifier = qualifier(cx);
    cx.shared.global(format!(
        "{qualifier}uniform {} {uniform}{hint}{default};",
        ty.glsl()
    ));
    Ok(vec![(ty, uniform)])
}

/// `hint_range` of a float or int parameter (`hint` 1: range, 2: range with step).
fn range_hint(cx: &NodeCx<'_>) -> String {
    let num = |k: &str, d: f64| {
        cx.props
            .value(k)
            .and_then(GodotVariant::as_float)
            .unwrap_or(d)
    };
    match cx.int("hint", 0) {
        1 => format!(
            " : hint_range({}, {})",
            float(num("min", 0.0)),
            float(num("max", 1.0))
        ),
        2 => format!(
            " : hint_range({}, {}, {})",
            float(num("min", 0.0)),
            float(num("max", 1.0)),
            float(num("step", 0.1))
        ),
        _ => String::new(),
    }
}

fn param_name(cx: &NodeCx<'_>) -> Result<String, String> {
    let name = cx.text("parameter_name");
    let ok = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| name.to_owned())
        .ok_or_else(|| format!("parameter name \"{name}\" isn't an identifier"))
}

/// `instance ` or `global ` (`qualifier` 2 and 1), or nothing.
fn qualifier(cx: &NodeCx<'_>) -> &'static str {
    match cx.int("qualifier", 0) {
        1 => "global ",
        2 => "instance ",
        _ => "",
    }
}

fn texture_parameter(cx: &mut NodeCx<'_>) -> Outputs {
    let uniform = param_name(cx)?;
    let mut hints: Vec<&str> = Vec::new();
    hints.extend(match cx.int("texture_type", 0) {
        1 => Some("source_color"),
        2 => Some("hint_normal"),
        3 => Some("hint_anisotropy"),
        _ => None,
    });
    hints.extend(match cx.int("color_default", 0) {
        1 => Some("hint_default_black"),
        2 => Some("hint_default_transparent"),
        _ => None,
    });
    hints.extend(match cx.int("texture_filter", 0) {
        1 => Some("filter_nearest"),
        2 => Some("filter_linear"),
        3 => Some("filter_nearest_mipmap"),
        4 => Some("filter_linear_mipmap"),
        5 => Some("filter_nearest_mipmap_anisotropic"),
        6 => Some("filter_linear_mipmap_anisotropic"),
        _ => None,
    });
    hints.extend(match cx.int("texture_repeat", 0) {
        1 => Some("repeat_enable"),
        2 => Some("repeat_disable"),
        _ => None,
    });
    hints.extend(match cx.int("texture_source", 0) {
        1 => Some("hint_screen_texture"),
        2 => Some("hint_depth_texture"),
        3 => Some("hint_normal_roughness_texture"),
        _ => None,
    });
    let hint = if hints.is_empty() {
        String::new()
    } else {
        format!(" : {}", hints.join(", "))
    };
    cx.shared.global(format!(
        "{}uniform sampler2D {uniform}{hint};",
        qualifier(cx)
    ));
    Ok(vec![(Ty::Sampler, uniform)])
}

/// `Texture`: a sample of its own texture, the screen, the depth buffer or a sampler port.
fn texture(cx: &mut NodeCx<'_>) -> Outputs {
    let source = cx.int("source", 0);
    let sampler = match source {
        0 => {
            let name = cx.unique("tex");
            let hint = match cx.int("texture_type", 0) {
                1 => " : source_color",
                2 => " : hint_normal",
                _ => "",
            };
            cx.shared.global(format!("uniform sampler2D {name}{hint};"));
            if let Some(GodotVariant::Resource(r)) = cx.props.value("texture") {
                cx.shared.textures.push((name.clone(), r.clone()));
            }
            name
        }
        1 | 4 | 6 => {
            let (base, hint) = match source {
                1 => ("screen_tex", "hint_screen_texture"),
                4 => ("depth_tex", "hint_depth_texture"),
                _ => ("normal_roughness_tex", "hint_normal_roughness_texture"),
            };
            let name = cx.unique(base);
            cx.shared
                .global(format!("uniform sampler2D {name} : {hint};"));
            name
        }
        2 => "TEXTURE".to_owned(),
        3 => "NORMAL_TEXTURE".to_owned(),
        5 => match cx.raw(2) {
            Some(p) if p.ty == Ty::Sampler => p.expr.clone(),
            _ => return Ok(vec![(Ty::Vec4, "vec4(0.0)".to_owned())]),
        },
        n => return Err(format!("texture source {n} isn't known")),
    };
    let uv_default = if source == 1 || source == 4 {
        "SCREEN_UV"
    } else {
        "UV"
    };
    let uv = cx.arg(0, Ty::Vec2, uv_default);
    let sample = if cx.connected(1) {
        format!(
            "textureLod({sampler}, {uv}, {})",
            cx.arg(1, Ty::Float, "0.0")
        )
    } else {
        format!("texture({sampler}, {uv})")
    };
    Ok(vec![(Ty::Vec4, sample)])
}

/// A binary operator's code over `a` and `b`, by Godot's operator enum (shared by float and vector ops).
fn binary(op: i64, a: &str, b: &str) -> Result<String, String> {
    Ok(match op {
        0 => format!("{a} + {b}"),
        1 => format!("{a} - {b}"),
        2 => format!("{a} * {b}"),
        3 => format!("{a} / {b}"),
        4 => format!("mod({a}, {b})"),
        5 => format!("pow({a}, {b})"),
        6 => format!("max({a}, {b})"),
        7 => format!("min({a}, {b})"),
        _ => return Err(format!("operator {op} isn't known")),
    })
}

fn float_op(cx: &NodeCx<'_>) -> Outputs {
    let (a, b) = (cx.arg(0, Ty::Float, "0.0"), cx.arg(1, Ty::Float, "0.0"));
    let code = match cx.int("operator", 0) {
        8 => format!("atan({a}, {b})"),
        9 => format!("step({a}, {b})"),
        op => binary(op, &a, &b)?,
    };
    Ok(vec![(Ty::Float, code)])
}

fn int_op(cx: &NodeCx<'_>) -> Outputs {
    let (a, b) = (cx.arg(0, Ty::Int, "0"), cx.arg(1, Ty::Int, "0"));
    let sym = match cx.int("operator", 0) {
        0 => "+",
        1 => "-",
        2 => "*",
        3 => "/",
        4 => "%",
        5 => return Ok(vec![(Ty::Int, format!("max({a}, {b})"))]),
        6 => return Ok(vec![(Ty::Int, format!("min({a}, {b})"))]),
        7 => "&",
        8 => "|",
        9 => "^",
        10 => "<<",
        11 => ">>",
        op => return Err(format!("operator {op} isn't known")),
    };
    Ok(vec![(Ty::Int, format!("{a} {sym} {b}"))])
}

/// The vector type of `op_type` (`VECTOR_2D`, `VECTOR_3D`, `VECTOR_4D`; 3D by default).
fn vector_ty(cx: &NodeCx<'_>) -> Ty {
    match cx.int("op_type", 1) {
        0 => Ty::Vec2,
        2 => Ty::Vec4,
        _ => Ty::Vec3,
    }
}

fn vector_op(cx: &NodeCx<'_>) -> Outputs {
    let ty = vector_ty(cx);
    let zero = ty.zero();
    let (a, b) = (cx.arg(0, ty, &zero), cx.arg(1, ty, &zero));
    let code = match cx.int("operator", 0) {
        8 if ty == Ty::Vec3 => format!("cross({a}, {b})"),
        8 => return Err("cross of a non-3D vector".to_owned()),
        9 => format!("atan({a}, {b})"),
        10 => format!("reflect({a}, {b})"),
        11 => format!("step({a}, {b})"),
        op => binary(op, &a, &b)?,
    };
    Ok(vec![(ty, code)])
}

/// A unary function's code over `x`, by name (`saturate`, `negate`, `reciprocal`, `oneminus` are
/// spelled out).
fn unary(f: &str, x: &str) -> String {
    match f {
        "saturate" => format!("clamp({x}, 0.0, 1.0)"),
        "negate" => format!("-({x})"),
        "reciprocal" => format!("1.0 / ({x})"),
        "oneminus" => format!("1.0 - ({x})"),
        _ => format!("{f}({x})"),
    }
}

/// `FloatFunc.Function`, in enum order.
const FLOAT_FUNCS: [&str; 32] = [
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "sinh",
    "cosh",
    "tanh",
    "log",
    "exp",
    "sqrt",
    "abs",
    "sign",
    "floor",
    "round",
    "ceil",
    "fract",
    "saturate",
    "negate",
    "acosh",
    "asinh",
    "atanh",
    "degrees",
    "exp2",
    "inversesqrt",
    "log2",
    "radians",
    "reciprocal",
    "roundEven",
    "trunc",
    "oneminus",
];

/// `VectorFunc.Function`, in enum order.
const VECTOR_FUNCS: [&str; 33] = [
    "normalize",
    "saturate",
    "negate",
    "reciprocal",
    "abs",
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atanh",
    "ceil",
    "cos",
    "cosh",
    "degrees",
    "exp",
    "exp2",
    "floor",
    "fract",
    "inversesqrt",
    "log",
    "log2",
    "radians",
    "round",
    "roundEven",
    "sign",
    "sin",
    "sinh",
    "sqrt",
    "tan",
    "tanh",
    "trunc",
    "oneminus",
];

/// The function `f` names in `table`.
fn func(table: &[&'static str], f: i64) -> Result<&'static str, String> {
    usize::try_from(f)
        .ok()
        .and_then(|i| table.get(i).copied())
        .ok_or_else(|| format!("function {f} isn't known"))
}

fn float_func(cx: &NodeCx<'_>) -> Outputs {
    let f = cx.int("function", 13);
    let name = func(&FLOAT_FUNCS, f)?;
    Ok(vec![(Ty::Float, unary(name, &cx.arg(0, Ty::Float, "0.0")))])
}

fn vector_func(cx: &NodeCx<'_>) -> Outputs {
    let ty = vector_ty(cx);
    let f = cx.int("function", 0);
    let name = func(&VECTOR_FUNCS, f)?;
    Ok(vec![(ty, unary(name, &cx.arg(0, ty, &ty.zero())))])
}

/// `ColorOp`: the blends with one-line formulas (screen, difference, darken, lighten).
fn color_op(cx: &NodeCx<'_>) -> Outputs {
    let (a, b) = (
        cx.arg(0, Ty::Vec3, "vec3(0.0)"),
        cx.arg(1, Ty::Vec3, "vec3(0.0)"),
    );
    let code = match cx.int("operator", 0) {
        0 => format!("vec3(1.0) - (vec3(1.0) - {a}) * (vec3(1.0) - {b})"),
        1 => format!("abs({a} - {b})"),
        2 => format!("min({a}, {b})"),
        3 => format!("max({a}, {b})"),
        op => return Err(format!("color operator {op} isn't translated")),
    };
    Ok(vec![(Ty::Vec3, code)])
}

/// `UVFunc`: panning (`offset * scale + uv`) or scaling about a pivot (`(uv - pivot) * scale + pivot`).
fn uv_func(cx: &NodeCx<'_>) -> Outputs {
    let uv = cx.arg(0, Ty::Vec2, "UV");
    let scale = cx.arg(1, Ty::Vec2, "vec2(1.0)");
    let third = cx.arg(2, Ty::Vec2, "vec2(0.0)");
    let code = match cx.int("function", 0) {
        0 => format!("{third} * {scale} + {uv}"),
        1 => format!("({uv} - {third}) * {scale} + {third}"),
        f => return Err(format!("UV function {f} isn't known")),
    };
    Ok(vec![(Ty::Vec2, code)])
}

/// `Clamp.OpType`: float, int, uint, vec2, vec3, vec4.
fn clamp(cx: &NodeCx<'_>) -> Outputs {
    let ty = match cx.int("op_type", 0) {
        1 => Ty::Int,
        2 => Ty::UInt,
        3 => Ty::Vec2,
        4 => Ty::Vec3,
        5 => Ty::Vec4,
        _ => Ty::Float,
    };
    let one = convert("1.0", Ty::Float, ty).unwrap_or_else(|| ty.zero());
    let (x, lo, hi) = (
        cx.arg(0, ty, &ty.zero()),
        cx.arg(1, ty, &ty.zero()),
        cx.arg(2, ty, &one),
    );
    Ok(vec![(ty, format!("clamp({x}, {lo}, {hi})"))])
}

/// `Step`, `SmoothStep` and `Mix`: scalar, or vectors with vector or scalar edges/weight
/// (`OpType` scalar, vec2, vec2-scalar, vec3, vec3-scalar, vec4, vec4-scalar).
fn interpolate(name: &str, cx: &NodeCx<'_>) -> Outputs {
    let (ty, scalar) = match cx.int("op_type", 0) {
        1 => (Ty::Vec2, false),
        2 => (Ty::Vec2, true),
        3 => (Ty::Vec3, false),
        4 => (Ty::Vec3, true),
        5 => (Ty::Vec4, false),
        6 => (Ty::Vec4, true),
        _ => (Ty::Float, false),
    };
    let side = if scalar { Ty::Float } else { ty };
    let lit = |t: Ty, v: &str| convert(v, Ty::Float, t).unwrap_or_else(|| t.zero());
    let code = match name {
        "Step" => format!(
            "step({}, {})",
            cx.arg(0, side, &lit(side, "0.0")),
            cx.arg(1, ty, &lit(ty, "0.0"))
        ),
        "SmoothStep" => format!(
            "smoothstep({}, {}, {})",
            cx.arg(0, side, &lit(side, "0.0")),
            cx.arg(1, side, &lit(side, "1.0")),
            cx.arg(2, ty, &lit(ty, "0.5"))
        ),
        _ => format!(
            "mix({}, {}, {})",
            cx.arg(0, ty, &lit(ty, "0.0")),
            cx.arg(1, ty, &lit(ty, "1.0")),
            cx.arg(2, side, &lit(side, "0.5"))
        ),
    };
    Ok(vec![(ty, code)])
}

/// `VectorLen`, `VectorDistance`, `VectorCompose` and `VectorDecompose`.
fn vector(name: &str, cx: &NodeCx<'_>) -> Outputs {
    let ty = vector_ty(cx);
    let n = ty.width().unwrap_or(3);
    Ok(match name {
        "VectorLen" => vec![(Ty::Float, format!("length({})", cx.arg(0, ty, &ty.zero())))],
        "VectorDistance" => vec![(
            Ty::Float,
            format!(
                "distance({}, {})",
                cx.arg(0, ty, &ty.zero()),
                cx.arg(1, ty, &ty.zero())
            ),
        )],
        "VectorCompose" => {
            let parts: Vec<String> = (0..n).map(|i| cx.arg(i as i64, Ty::Float, "0.0")).collect();
            vec![(ty, format!("{}({})", ty.glsl(), parts.join(", ")))]
        }
        _ => {
            let v = cx.arg(0, ty, &ty.zero());
            let v = if super::emit::is_plain(&v) {
                v
            } else {
                format!("({v})")
            };
            "xyzw"
                .chars()
                .take(n)
                .map(|c| (Ty::Float, format!("{v}.{c}")))
                .collect()
        }
    })
}

/// `Compare`: `ComparisonType` (float, int, uint, vec2, vec3, vec4, bool), `Function` and, for
/// vectors, `Condition` (all or any).
fn compare(cx: &NodeCx<'_>) -> Outputs {
    let ty = match cx.int("type", 0) {
        1 => Ty::Int,
        2 => Ty::UInt,
        3 => Ty::Vec2,
        4 => Ty::Vec3,
        5 => Ty::Vec4,
        6 => Ty::Bool,
        7 => return Err("a transform comparison isn't translated".to_owned()),
        _ => Ty::Float,
    };
    let (a, b) = (cx.arg(0, ty, &ty.zero()), cx.arg(1, ty, &ty.zero()));
    let f = cx.int("function", 0);
    let code = if ty.width().is_some_and(|w| w > 1) {
        let name = [
            "equal",
            "notEqual",
            "greaterThan",
            "greaterThanEqual",
            "lessThan",
            "lessThanEqual",
        ]
        .get(usize::try_from(f).unwrap_or(usize::MAX))
        .ok_or_else(|| format!("comparison {f} isn't known"))?;
        let all = if cx.int("condition", 0) == 1 {
            "any"
        } else {
            "all"
        };
        format!("{all}({name}({a}, {b}))")
    } else if ty == Ty::Float && f <= 1 {
        let tolerance = cx.arg(2, Ty::Float, "0.00001");
        let sym = if f == 0 { "<" } else { ">=" };
        format!("(abs({a} - {b}) {sym} {tolerance})")
    } else {
        let sym = ["==", "!=", ">", ">=", "<", "<="]
            .get(usize::try_from(f).unwrap_or(usize::MAX))
            .ok_or_else(|| format!("comparison {f} isn't known"))?;
        format!("({a} {sym} {b})")
    };
    Ok(vec![(Ty::Bool, code)])
}

/// `If`: `a == b` (within the tolerance), `a > b` or `a < b` picks one of three vectors.
fn if_node(cx: &mut NodeCx<'_>) -> Outputs {
    let (a, b) = (cx.arg(0, Ty::Float, "0.0"), cx.arg(1, Ty::Float, "0.0"));
    let tolerance = cx.arg(2, Ty::Float, "0.00001");
    let [eq, gt, lt] = [3, 4, 5].map(|p| cx.arg(p, Ty::Vec3, "vec3(0.0)"));
    let out = format!("n_out{}p0", cx.id);
    cx.lines.push(format!("vec3 {out};"));
    cx.lines.push(format!(
        "if (abs({a} - {b}) < {tolerance}) {{ {out} = {eq}; }} else if ({a} < {b}) {{ {out} = {lt}; }} else {{ {out} = {gt}; }}"
    ));
    Ok(vec![(Ty::Vec3, out)])
}

/// `Switch`: `OpType` float, int, uint, vec2, vec3, vec4, bool, transform.
fn switch(cx: &NodeCx<'_>) -> Outputs {
    let ty = match cx.int("op_type", 0) {
        1 => Ty::Int,
        2 => Ty::UInt,
        3 => Ty::Vec2,
        4 => Ty::Vec3,
        5 => Ty::Vec4,
        6 => Ty::Bool,
        7 => Ty::Mat4,
        _ => Ty::Float,
    };
    let one = convert("1.0", Ty::Float, ty).unwrap_or_else(|| ty.zero());
    let (c, t, f) = (
        cx.arg(0, Ty::Bool, "false"),
        cx.arg(1, ty, &one),
        cx.arg(2, ty, &ty.zero()),
    );
    Ok(vec![(ty, format!("({c} ? {t} : {f})"))])
}

/// `Remap`: `value` from `[input_min, input_max]` to `[output_min, output_max]` (scalars).
fn remap(cx: &NodeCx<'_>) -> Outputs {
    let [v, i0, i1, o0, o1] = [(0, "0.5"), (1, "0.0"), (2, "1.0"), (3, "0.0"), (4, "1.0")]
        .map(|(p, d)| cx.arg(p, Ty::Float, d));
    Ok(vec![(
        Ty::Float,
        format!("{o0} + ({o1} - {o0}) * (({v} - {i0}) / ({i1} - {i0}))"),
    )])
}

/// `Fresnel`: `pow(1 - saturate(dot(normal, view)), power)`, or without the `1 -` when inverted.
fn fresnel(cx: &NodeCx<'_>) -> String {
    let (n, v) = (cx.arg(0, Ty::Vec3, "NORMAL"), cx.arg(1, Ty::Vec3, "VIEW"));
    let power = cx.arg(3, Ty::Float, "1.0");
    let facing = format!("clamp(dot({n}, {v}), 0.0, 1.0)");
    match cx.arg(2, Ty::Bool, "false").as_str() {
        "false" => format!("pow(1.0 - {facing}, {power})"),
        "true" => format!("pow({facing}, {power})"),
        inv => format!("({inv} ? pow({facing}, {power}) : pow(1.0 - {facing}, {power}))"),
    }
}

/// `Billboard`: the model-view matrix that faces the camera (`BillboardType` disabled, enabled,
/// fixed Y, particles), keeping the model's scale when `keep_scale`.
fn billboard(cx: &NodeCx<'_>) -> Outputs {
    const FACING: &str = "VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3])";
    let base = match cx.int("billboard_type", 1) {
        0 => return Ok(vec![(Ty::Mat4, "MODELVIEW_MATRIX".to_owned())]),
        2 => "VIEW_MATRIX * mat4(vec4(normalize(cross(vec3(0.0, 1.0, 0.0), INV_VIEW_MATRIX[2].xyz)), 0.0), \
              vec4(0.0, 1.0, 0.0, 0.0), vec4(normalize(cross(INV_VIEW_MATRIX[0].xyz, vec3(0.0, 1.0, 0.0))), 0.0), MODEL_MATRIX[3])"
            .to_owned(),
        3 => format!(
            "{FACING} * mat4(vec4(cos(INSTANCE_CUSTOM.x), -sin(INSTANCE_CUSTOM.x), 0.0, 0.0), \
             vec4(sin(INSTANCE_CUSTOM.x), cos(INSTANCE_CUSTOM.x), 0.0, 0.0), vec4(0.0, 0.0, 1.0, 0.0), vec4(0.0, 0.0, 0.0, 1.0))"
        ),
        1 => FACING.to_owned(),
        t => return Err(format!("billboard type {t} isn't known")),
    };
    let code = if cx.flag("keep_scale") {
        format!(
            "{base} * mat4(vec4(length(MODEL_MATRIX[0].xyz), 0.0, 0.0, 0.0), vec4(0.0, length(MODEL_MATRIX[1].xyz), 0.0, 0.0), \
             vec4(0.0, 0.0, length(MODEL_MATRIX[2].xyz), 0.0), vec4(0.0, 0.0, 0.0, 1.0))"
        )
    } else {
        base
    };
    Ok(vec![(Ty::Mat4, code)])
}

/// The view-space position of the scene behind the pixel (declaring the depth uniform), as lines
/// ending in a `vec4` local; its name.
fn scene_position(cx: &mut NodeCx<'_>) -> String {
    let tex = cx.unique("depth_tex");
    cx.shared
        .global(format!("uniform sampler2D {tex} : hint_depth_texture;"));
    let (d, p) = (format!("n_depth{}", cx.id), format!("n_pos{}", cx.id));
    cx.lines
        .push(format!("float {d} = texture({tex}, SCREEN_UV).r;"));
    cx.lines.push(format!(
        "vec4 {p} = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, {d}, 1.0);"
    ));
    cx.lines.push(format!("{p}.xyz /= {p}.w;"));
    p
}

/// `ProximityFade`: 0 where the surface meets the scene behind it, rising to 1 over `distance`.
fn proximity_fade(cx: &mut NodeCx<'_>) -> Outputs {
    let distance = cx.arg(0, Ty::Float, "1.0");
    let p = scene_position(cx);
    Ok(vec![(
        Ty::Float,
        format!("clamp(1.0 - smoothstep({p}.z + {distance}, {p}.z, VERTEX.z), 0.0, 1.0)"),
    )])
}

/// `LinearSceneDepth`: the scene's distance in front of the camera.
fn linear_scene_depth(cx: &mut NodeCx<'_>) -> Outputs {
    let p = scene_position(cx);
    Ok(vec![(Ty::Float, format!("-{p}.z"))])
}

/// The ports `input_ports` or `output_ports` declares (`index,type,name;`).
fn ports(spec: &str) -> Result<Vec<(Ty, String)>, String> {
    spec.split(';')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let mut parts = s.splitn(3, ',');
            let (_, ty, name) = (parts.next(), parts.next(), parts.next());
            let ty = ty.and_then(|t| t.trim().parse().ok()).and_then(Ty::port);
            match (ty, name.map(str::trim)) {
                (Some(ty), Some(name)) if !name.is_empty() => Ok((ty, name.to_owned())),
                _ => Err(format!("port \"{s}\" isn't readable")),
            }
        })
        .collect()
}

/// `Expression`: its code in a block, with its inputs as locals and its outputs read back.
fn expression(cx: &mut NodeCx<'_>) -> Outputs {
    let inputs = ports(cx.text("input_ports"))?;
    let outputs = ports(cx.text("output_ports"))?;
    let mut block = vec!["{".to_owned()];
    for (k, (ty, name)) in inputs.iter().enumerate() {
        block.push(format!(
            "\t{} {name} = {};",
            ty.glsl(),
            cx.arg(k as i64, *ty, &ty.zero())
        ));
    }
    for (ty, name) in &outputs {
        block.push(format!("\t{} {name} = {};", ty.glsl(), ty.zero()));
    }
    block.extend(cx.text("expression").lines().map(|l| format!("\t{l}")));
    let mut out = Vec::new();
    for (k, (ty, name)) in outputs.iter().enumerate() {
        let local = format!("n_out{}p{k}", cx.id);
        cx.lines.push(format!("{} {local};", ty.glsl()));
        block.push(format!("\t{local} = {name};"));
        out.push((*ty, local));
    }
    block.push("}".to_owned());
    cx.lines.extend(block);
    Ok(out)
}
