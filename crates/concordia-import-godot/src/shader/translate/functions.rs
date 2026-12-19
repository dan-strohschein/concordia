//! The shading language's built-in functions in Slang: the same function, a renamed intrinsic, or
//! a small rewrite where the semantics differ (`mod` floors where `fmod` truncates; `mix` with a
//! boolean selects; vector comparisons are functions).

use super::types::{Scalar, Ty, arithmetic};

/// How a built-in's result type follows from its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ret {
    /// The arithmetic combination of every argument (`min(vec3, float)` is a `vec3`).
    Args,
    /// The first argument's.
    First,
    /// `float`.
    Float,
    /// `vec3`.
    Vec3,
    /// `bool`.
    Bool,
    /// The first argument's shape as booleans.
    BoolLike,
    /// The first argument's shape as `int`.
    IntLike,
    /// The first argument's shape as `uint`.
    UintLike,
    /// The first argument's shape as `float`.
    FloatLike,
}

/// A built-in that maps to one Slang function: its Slang name and result rule.
fn direct(name: &str) -> Option<(&'static str, Ret)> {
    use Ret::*;
    Some(match name {
        "radians" => ("radians", First),
        "degrees" => ("degrees", First),
        "sin" => ("sin", First),
        "cos" => ("cos", First),
        "tan" => ("tan", First),
        "asin" => ("asin", First),
        "acos" => ("acos", First),
        "sinh" => ("sinh", First),
        "cosh" => ("cosh", First),
        "tanh" => ("tanh", First),
        "pow" => ("pow", Args),
        "exp" => ("exp", First),
        "log" => ("log", First),
        "exp2" => ("exp2", First),
        "log2" => ("log2", First),
        "sqrt" => ("sqrt", First),
        "inversesqrt" => ("rsqrt", First),
        "abs" => ("abs", First),
        "floor" => ("floor", First),
        "trunc" => ("trunc", First),
        "round" | "roundEven" => ("round", First),
        "ceil" => ("ceil", First),
        "fract" => ("frac", First),
        "min" => ("min", Args),
        "max" => ("max", Args),
        "clamp" => ("clamp", Args),
        "step" => ("step", Args),
        "smoothstep" => ("smoothstep", Args),
        "isnan" => ("isnan", BoolLike),
        "isinf" => ("isinf", BoolLike),
        "floatBitsToInt" => ("asint", IntLike),
        "floatBitsToUint" => ("asuint", UintLike),
        "intBitsToFloat" | "uintBitsToFloat" => ("asfloat", FloatLike),
        "fma" => ("mad", Args),
        "modf" => ("modf", First),
        "frexp" => ("frexp", First),
        "ldexp" => ("ldexp", First),
        "length" => ("length", Float),
        "distance" => ("distance", Float),
        "dot" => ("dot", Float),
        "cross" => ("cross", Vec3),
        "normalize" => ("normalize", First),
        "reflect" => ("reflect", First),
        "refract" => ("refract", First),
        "faceforward" => ("faceforward", First),
        "transpose" => ("transpose", First),
        "determinant" => ("determinant", Float),
        "any" => ("any", Bool),
        "all" => ("all", Bool),
        "dFdx" => ("ddx", First),
        "dFdy" => ("ddy", First),
        "dFdxCoarse" => ("ddx_coarse", First),
        "dFdyCoarse" => ("ddy_coarse", First),
        "dFdxFine" => ("ddx_fine", First),
        "dFdyFine" => ("ddy_fine", First),
        "fwidth" | "fwidthCoarse" | "fwidthFine" => ("fwidth", First),
        "bitCount" => ("countbits", IntLike),
        "bitfieldReverse" => ("reversebits", First),
        _ => return None,
    })
}

/// Built-ins that take screen-space derivatives (pixel stage only).
pub fn is_derivative(name: &str) -> bool {
    name.starts_with("dFd") || name.starts_with("fwidth")
}

/// A built-in call over lowered `args` (`(code, type)`), as Slang; `None` when it isn't one.
pub fn call(name: &str, args: &[(String, Ty)]) -> Option<(String, Ty)> {
    let first = args.first().map(|a| a.1.clone()).unwrap_or(Ty::Unknown);
    let list = || {
        args.iter()
            .map(|a| a.0.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if let Some(found) = rewritten(name, args, &first) {
        return Some(found);
    }
    let (slang, ret) = direct(name)?;
    let ty = match ret {
        Ret::Args => args
            .iter()
            .fold(Ty::Unknown, |acc, a| arithmetic(&acc, &a.1)),
        Ret::First => first.clone(),
        Ret::Float => Ty::FLOAT,
        Ret::Vec3 => Ty::vec(3),
        Ret::Bool => Ty::BOOL,
        Ret::BoolLike => first.with_scalar(Scalar::Bool),
        Ret::IntLike => first.with_scalar(Scalar::Int),
        Ret::UintLike => first.with_scalar(Scalar::Uint),
        Ret::FloatLike => first.with_scalar(Scalar::Float),
    };
    Some((format!("{slang}({})", list()), ty))
}

/// Built-ins whose Slang form isn't a plain call.
fn rewritten(name: &str, args: &[(String, Ty)], first: &Ty) -> Option<(String, Ty)> {
    let a = |i: usize| args.get(i).map_or("0.0", |a| a.0.as_str());
    let compare = |op: &str| {
        Some((
            format!("({} {op} {})", a(0), a(1)),
            first.with_scalar(Scalar::Bool),
        ))
    };
    match (name, args.len()) {
        ("mod", 2) => {
            let ty = arithmetic(&args[0].1, &args[1].1);
            Some((format!("gd_mod({}, {})", a(0), a(1)), ty))
        }
        ("atan", 2) => Some((format!("atan2({}, {})", a(0), a(1)), first.clone())),
        ("atan", 1) => Some((format!("atan({})", a(0)), first.clone())),
        ("mix", 3) if args[2].1.scalar() == Some(Scalar::Bool) => {
            let ty = arithmetic(&args[0].1, &args[1].1);
            Some((format!("select({}, {}, {})", a(2), a(1), a(0)), ty))
        }
        ("mix", 3) => {
            let ty = args
                .iter()
                .fold(Ty::Unknown, |acc, x| arithmetic(&acc, &x.1));
            Some((format!("lerp({}, {}, {})", a(0), a(1), a(2)), ty))
        }
        ("sign", 1) => Some((
            format!("(({})sign({}))", first.slang(), a(0)),
            first.clone(),
        )),
        ("lessThan", 2) => compare("<"),
        ("lessThanEqual", 2) => compare("<="),
        ("greaterThan", 2) => compare(">"),
        ("greaterThanEqual", 2) => compare(">="),
        ("equal", 2) => compare("=="),
        ("notEqual", 2) => compare("!="),
        ("not", 1) => Some((format!("(!{})", a(0)), first.clone())),
        ("matrixCompMult", 2) => Some((format!("({} * {})", a(0), a(1)), first.clone())),
        ("inverse", 1) => match first {
            Ty::Matrix(n) => Some((format!("gd_inverse{n}({})", a(0)), first.clone())),
            _ => None,
        },
        ("asinh", 1) => Some((format!("gd_asinh({})", a(0)), first.clone())),
        ("acosh", 1) => Some((format!("gd_acosh({})", a(0)), first.clone())),
        ("atanh", 1) => Some((format!("gd_atanh({})", a(0)), first.clone())),
        _ => None,
    }
}

/// The helpers a call's Slang names (emitted once each).
pub fn helpers_of(code: &str) -> impl Iterator<Item = &'static str> + '_ {
    HELPERS
        .iter()
        .filter(move |(name, _)| code.contains(&format!("{name}(")))
        .map(|(name, _)| *name)
}

/// The helpers' Slang source, by name.
pub fn helper_source(name: &str) -> Option<&'static str> {
    HELPERS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// Helpers the translation may call, in dependency order.
const HELPERS: &[(&str, &str)] = &[
    (
        "gd_mod",
        "// Godot's mod: x - y * floor(x / y).\n\
         float gd_mod(float x, float y) { return x - y * floor(x / y); }\n\
         float2 gd_mod(float2 x, float2 y) { return x - y * floor(x / y); }\n\
         float3 gd_mod(float3 x, float3 y) { return x - y * floor(x / y); }\n\
         float4 gd_mod(float4 x, float4 y) { return x - y * floor(x / y); }\n\
         float2 gd_mod(float2 x, float y) { return x - y * floor(x / y); }\n\
         float3 gd_mod(float3 x, float y) { return x - y * floor(x / y); }\n\
         float4 gd_mod(float4 x, float y) { return x - y * floor(x / y); }\n",
    ),
    (
        "gd_diag2",
        "float2x2 gd_diag2(float s) { return float2x2(s, 0.0, 0.0, s); }\n",
    ),
    (
        "gd_diag3",
        "float3x3 gd_diag3(float s) { return float3x3(s, 0.0, 0.0, 0.0, s, 0.0, 0.0, 0.0, s); }\n",
    ),
    (
        "gd_diag4",
        "float4x4 gd_diag4(float s) { return float4x4(s, 0.0, 0.0, 0.0, 0.0, s, 0.0, 0.0, 0.0, 0.0, s, 0.0, 0.0, 0.0, 0.0, s); }\n",
    ),
    (
        "gd_frame_normal",
        "// A written view-space normal as the surface's tangent-space normal input, in the vertex\n\
         // frame the input is read in (M21 21.66; Unreal's Normal with Tangent Space Normal off),\n\
         // perturbed by tangent-space map m as Godot applies NORMAL_MAP over a written NORMAL.\n\
         float3 gd_frame_normal(ShaderIn i, float3 nv, float3 m) { float3 nw = normalize(mul(float4(nv, 0.0), i.inv_view_matrix).xyz); float3 g = normalize(i.normal); float3 t = i.tangent.xyz - g * dot(g, i.tangent.xyz); t = dot(t, t) > 1e-12 ? normalize(t) : gd_tangent(g); float3 b = cross(g, t) * (i.tangent.w < 0.0 ? -1.0 : 1.0); float3 n = float3(dot(nw, t), dot(nw, b), dot(nw, g)); return normalize(float3(m.xy, 0.0) + n * m.z); }\n",
    ),
    (
        "gd_light_pass",
        "// Set while light() runs (M21 21.66): functions then sample textures at their full-size level.\n\
         static bool gd_light_pass = false;\n",
    ),
    (
        "gd_tangent",
        "// A unit vector perpendicular to n (the tangent frame isn't in the context).\n\
         float3 gd_tangent(float3 n) { float3 a = abs(n.y) < 0.99 ? float3(0.0, 1.0, 0.0) : float3(1.0, 0.0, 0.0); return normalize(cross(a, n)); }\n",
    ),
    (
        "gd_projection",
        "// Godot's PROJECTION_MATRIX: the camera's, flipped to Vulkan's downward clip y.\n\
         float4x4 gd_projection(float4x4 p) { return mul(p, float4x4(1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0)); }\n",
    ),
    (
        "gd_inv_projection",
        "// Godot's INV_PROJECTION_MATRIX: the inverse of gd_projection's.\n\
         float4x4 gd_inv_projection(float4x4 q) { return mul(float4x4(1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0), q); }\n",
    ),
    (
        "gd_clip_world",
        "// A clip-space position (Godot's POSITION) in the world (M21 21.71): through the inverse\n\
         // projection and view, divided by w; one at or behind the eye (w <= 0) keeps the vertex's own.\n\
         float3 gd_clip_world(ShaderIn i, float4 p) { if (!(p.w > 0.0)) { return i.world; } float4 v = mul(p, gd_inv_projection(i.inv_projection)); if (v.w == 0.0) { return i.world; } return mul(v / v.w, i.inv_view_matrix).xyz; }\n",
    ),
    (
        "gd_depth_offset",
        "// A written DEPTH (reverse-Z device depth) as a Pixel Depth Offset (M21 21.71): the view depth\n\
         // at that device depth on this pixel's ray less the surface's own, held at 0 or more.\n\
         float gd_depth_offset(ShaderIn i, float depth) { float4 v = mul(float4(i.world, 1.0), i.view_matrix); float4 c = mul(v, i.projection); float2 ndc = c.w == 0.0 ? float2(0.0) : c.xy / c.w; float4 q = mul(float4(ndc, depth, 1.0), i.inv_projection); float d = q.w == 0.0 ? -v.z : -q.z / q.w; return max(d + v.z, 0.0); }\n",
    ),
    (
        "gd_fragcoord",
        "// Godot's FRAGCOORD: the pixel (top-left origin), its reverse-Z device depth and 1/w.\n\
         float4 gd_fragcoord(ShaderIn i) { float4 c = mul(mul(float4(i.world, 1.0), i.view_matrix), i.projection); float w = c.w == 0.0 ? 1.0 : c.w; return float4(i.pixel, c.z / w, 1.0 / w); }\n",
    ),
    (
        "gd_inverse2",
        "float2x2 gd_inverse2(float2x2 m) { float d = determinant(m); d = d == 0.0 ? 0.0 : 1.0 / d; return float2x2(m[1][1], -m[0][1], -m[1][0], m[0][0]) * d; }\n",
    ),
    (
        "gd_inverse3",
        "float3x3 gd_inverse3(float3x3 m) { float3 a = m[0], b = m[1], c = m[2]; float3 r0 = cross(b, c), r1 = cross(c, a), r2 = cross(a, b); float d = dot(a, r0); d = d == 0.0 ? 0.0 : 1.0 / d; return transpose(float3x3(r0, r1, r2)) * d; }\n",
    ),
    (
        "gd_inverse4",
        "float4x4 gd_inverse4(float4x4 m) {\n\
         \x20   float4 a = m[0], b = m[1], c = m[2], e = m[3];\n\
         \x20   float3 s0 = cross(a.xyz, b.xyz), s1 = cross(c.xyz, e.xyz);\n\
         \x20   float3 u = a.xyz * b.w - b.xyz * a.w, v = c.xyz * e.w - e.xyz * c.w;\n\
         \x20   float d = dot(s0, v) + dot(s1, u); d = d == 0.0 ? 0.0 : 1.0 / d;\n\
         \x20   s0 *= d; s1 *= d; u *= d; v *= d;\n\
         \x20   float3 r0 = cross(b.xyz, v) + s1 * b.w, r1 = cross(v, a.xyz) - s1 * a.w;\n\
         \x20   float3 r2 = cross(e.xyz, u) + s0 * e.w, r3 = cross(u, c.xyz) - s0 * c.w;\n\
         \x20   return transpose(float4x4(float4(r0, -dot(b.xyz, s1)), float4(r1, dot(a.xyz, s1)), float4(r2, -dot(e.xyz, s0)), float4(r3, dot(c.xyz, s0))));\n\
         }\n",
    ),
    (
        "gd_asinh",
        "float gd_asinh(float x) { return log(x + sqrt(x * x + 1.0)); }\n",
    ),
    (
        "gd_acosh",
        "float gd_acosh(float x) { return log(x + sqrt(x * x - 1.0)); }\n",
    ),
    (
        "gd_atanh",
        "float gd_atanh(float x) { return 0.5 * log((1.0 + x) / (1.0 - x)); }\n",
    ),
];
