//! Arithmetic and vectors. Generic ops work at the widest input's width; scalars splat.

use super::{sdiv, snorm};
use crate::spec::{Cx, EvalFn, InSpec, OpSpec, PinTy, Res, Sel, float, num, out, outs, pin};
use crate::value::Value;

fn op(
    op: &'static str,
    docs: &'static str,
    inputs: Vec<InSpec>,
    result: Res,
    eval: EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family: "math",
        docs,
        inputs,
        result,
        outputs: out(),
        eval,
        slang,
    }
}

/// A generic op of one input `x`.
fn unary(name: &'static str, docs: &'static str, eval: EvalFn, slang: &'static str) -> OpSpec {
    op(name, docs, vec![num("x", 0.0)], Res::Generic, eval, slang)
}

/// A generic op of `a` and `b`.
fn binary(
    name: &'static str,
    docs: &'static str,
    d: (f32, f32),
    eval: EvalFn,
    slang: &'static str,
) -> OpSpec {
    op(
        name,
        docs,
        vec![num("a", d.0), num("b", d.1)],
        Res::Generic,
        eval,
        slang,
    )
}

fn x3(v: &Value) -> [f32; 3] {
    [v.at(0), v.at(1), v.at(2)]
}

fn v3(v: [f32; 3]) -> Value {
    Value::of([v[0], v[1], v[2], 0.0], 3)
}

/// Σ aᵢbᵢ over the generic width.
fn dot(c: &Cx, a: &Value, b: &Value) -> f32 {
    (0..usize::from(c.generic)).map(|i| a.at(i) * b.at(i)).sum()
}

pub(super) fn ops() -> Vec<OpSpec> {
    let mut v = vec![
        binary(
            "math.add",
            "a + b.",
            (0.0, 0.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, |x, y| x + y),
            "({a} + {b})",
        ),
        binary(
            "math.sub",
            "a − b.",
            (0.0, 0.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, |x, y| x - y),
            "({a} - {b})",
        ),
        binary(
            "math.mul",
            "a × b.",
            (1.0, 1.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, |x, y| x * y),
            "({a} * {b})",
        ),
        binary(
            "math.div",
            "a ÷ b (0 where b is 0).",
            (1.0, 1.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, sdiv),
            "sg_sdiv({a}, {b})",
        ),
        binary(
            "math.min",
            "The smaller of a and b.",
            (0.0, 0.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, f32::min),
            "min({a}, {b})",
        ),
        binary(
            "math.max",
            "The larger of a and b.",
            (0.0, 0.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, f32::max),
            "max({a}, {b})",
        ),
        binary(
            "math.fmod",
            "The remainder of a ÷ b, with a's sign (0 where b is 0).",
            (0.0, 1.0),
            |c, a| Value::zip(&a[0], &a[1], c.width, |x, y| x - y * sdiv(x, y).trunc()),
            "({a} - {b} * trunc(sg_sdiv({a}, {b})))",
        ),
        op(
            "math.pow",
            "x to the power e (x below 0 counts as 0).",
            vec![num("x", 1.0), num("e", 1.0)],
            Res::Generic,
            |c, a| Value::zip(&a[0], &a[1], c.width, |x, e| x.max(0.0).powf(e)),
            "pow(max({x}, {G}(0.0)), {e})",
        ),
        unary(
            "math.sqrt",
            "√x (x below 0 counts as 0).",
            |c, a| a[0].map(c.width, |x| x.max(0.0).sqrt()),
            "sqrt(max({x}, {G}(0.0)))",
        ),
        unary(
            "math.abs",
            "|x|.",
            |c, a| a[0].map(c.width, f32::abs),
            "abs({x})",
        ),
        unary(
            "math.neg",
            "−x.",
            |c, a| a[0].map(c.width, |x| -x),
            "(-{x})",
        ),
        unary(
            "math.one_minus",
            "1 − x (inverts a mask).",
            |c, a| a[0].map(c.width, |x| 1.0 - x),
            "({G}(1.0) - {x})",
        ),
        unary(
            "math.frac",
            "The fractional part, x − ⌊x⌋.",
            |c, a| a[0].map(c.width, |x| x - x.floor()),
            "({x} - floor({x}))",
        ),
        unary(
            "math.floor",
            "⌊x⌋.",
            |c, a| a[0].map(c.width, f32::floor),
            "floor({x})",
        ),
        unary(
            "math.ceil",
            "⌈x⌉.",
            |c, a| a[0].map(c.width, f32::ceil),
            "ceil({x})",
        ),
        unary(
            "math.round",
            "The nearest whole number (halves round up).",
            |c, a| a[0].map(c.width, |x| (x + 0.5).floor()),
            "floor({x} + {G}(0.5))",
        ),
        unary(
            "math.sign",
            "−1, 0 or 1.",
            |c, a| {
                a[0].map(c.width, |x| {
                    if x > 0.0 {
                        1.0
                    } else if x < 0.0 {
                        -1.0
                    } else {
                        0.0
                    }
                })
            },
            "{G}(sign({x}))",
        ),
        unary(
            "math.sin",
            "sin x (radians).",
            |c, a| a[0].map(c.width, f32::sin),
            "sin({x})",
        ),
        unary(
            "math.cos",
            "cos x (radians).",
            |c, a| a[0].map(c.width, f32::cos),
            "cos({x})",
        ),
        unary(
            "math.saturate",
            "x clamped to 0..1.",
            |c, a| a[0].map(c.width, |x| x.clamp(0.0, 1.0)),
            "saturate({x})",
        ),
        op(
            "math.lerp",
            "a + (b − a) × t: blends a toward b.",
            vec![num("a", 0.0), num("b", 1.0), num("t", 0.5)],
            Res::Generic,
            |c, a| Value::zip3(&a[0], &a[1], &a[2], c.width, |x, y, t| x + (y - x) * t),
            "lerp({a}, {b}, {t})",
        ),
        op(
            "math.clamp",
            "x kept between lo and hi.",
            vec![num("x", 0.0), num("lo", 0.0), num("hi", 1.0)],
            Res::Generic,
            |c, a| Value::zip3(&a[0], &a[1], &a[2], c.width, |x, lo, hi| x.max(lo).min(hi)),
            "min(max({x}, {lo}), {hi})",
        ),
        op(
            "math.step",
            "1 where x ≥ edge, else 0.",
            vec![num("edge", 0.5), num("x", 0.0)],
            Res::Generic,
            |c, a| Value::zip(&a[0], &a[1], c.width, |e, x| if x >= e { 1.0 } else { 0.0 }),
            "step({edge}, {x})",
        ),
        op(
            "math.smoothstep",
            "A smooth 0→1 ramp as x goes from lo to hi.",
            vec![num("lo", 0.0), num("hi", 1.0), num("x", 0.0)],
            Res::Generic,
            |c, a| Value::zip3(&a[0], &a[1], &a[2], c.width, smooth),
            "sg_ssmooth({lo}, {hi}, {x})",
        ),
        op(
            "math.remap",
            "x moved from the range in_lo..in_hi to out_lo..out_hi.",
            vec![
                num("x", 0.0),
                num("in_lo", 0.0),
                num("in_hi", 1.0),
                num("out_lo", 0.0),
                num("out_hi", 1.0),
            ],
            Res::Generic,
            remap,
            "({out_lo} + sg_sdiv(({x} - {in_lo}) * ({out_hi} - {out_lo}), {in_hi} - {in_lo}))",
        ),
        op(
            "math.if",
            "gt where a > b, eq where they are equal, lt where a < b.",
            vec![
                float("a", 0.0),
                float("b", 0.0),
                num("gt", 1.0),
                num("eq", 0.0),
                num("lt", 0.0),
            ],
            Res::Generic,
            |c, a| {
                let pick = if a[0].x() > a[1].x() {
                    2
                } else if a[0].x() == a[1].x() {
                    3
                } else {
                    4
                };
                a[pick].map(c.width, |x| x)
            },
            "({a} > {b} ? {gt} : ({a} == {b} ? {eq} : {lt}))",
        ),
    ];
    v.extend(vectors());
    v
}

fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    if hi == lo {
        return if x >= lo { 1.0 } else { 0.0 };
    }
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn remap(c: &Cx, a: &[Value]) -> Value {
    Value::build(c.width, |i| {
        let [x, il, ih, ol, oh] = [0, 1, 2, 3, 4].map(|k| a[k].at(i));
        ol + sdiv((x - il) * (oh - ol), ih - il)
    })
}

fn vector(
    name: &'static str,
    docs: &'static str,
    inputs: Vec<InSpec>,
    result: Res,
    eval: EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        family: "vector",
        ..op(name, docs, inputs, result, eval, slang)
    }
}

fn vectors() -> Vec<OpSpec> {
    let v3pin = |name| pin(name, PinTy::Vec3, [0.0, 0.0, 1.0, 0.0]);
    vec![
        vector(
            "vector.dot",
            "a · b.",
            vec![num("a", 0.0), num("b", 0.0)],
            Res::Fixed(1),
            |c, a| Value::scalar(dot(c, &a[0], &a[1])),
            "sg_vdot({a}, {b})",
        ),
        vector(
            "vector.length",
            "The length of v.",
            vec![num("v", 0.0)],
            Res::Fixed(1),
            |c, a| Value::scalar(dot(c, &a[0], &a[0]).sqrt()),
            "sg_vlength({v})",
        ),
        vector(
            "vector.distance",
            "The distance from a to b.",
            vec![num("a", 0.0), num("b", 0.0)],
            Res::Fixed(1),
            |c, a| {
                let d = Value::zip(&a[0], &a[1], c.generic, |x, y| x - y);
                Value::scalar(dot(c, &d, &d).sqrt())
            },
            "sg_vlength({a} - {b})",
        ),
        vector(
            "vector.normalize",
            "v at unit length (zero stays zero).",
            vec![num("v", 0.0)],
            Res::Generic,
            |c, a| {
                let len = dot(c, &a[0], &a[0]).sqrt();
                a[0].map(c.width, |x| if len > 0.0 { x / len } else { 0.0 })
            },
            "sg_snorm({v})",
        ),
        vector(
            "vector.cross",
            "a × b.",
            vec![v3pin("a"), v3pin("b")],
            Res::Fixed(3),
            |_, a| {
                let (p, q) = (x3(&a[0]), x3(&a[1]));
                v3([
                    p[1] * q[2] - p[2] * q[1],
                    p[2] * q[0] - p[0] * q[2],
                    p[0] * q[1] - p[1] * q[0],
                ])
            },
            "cross({a}, {b})",
        ),
        vector(
            "vector.reflect",
            "Direction d reflected about normal n.",
            vec![v3pin("d"), v3pin("n")],
            Res::Fixed(3),
            |_, a| {
                let (d, n) = (x3(&a[0]), snorm(x3(&a[1])));
                let k = 2.0 * (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]);
                v3([d[0] - k * n[0], d[1] - k * n[1], d[2] - k * n[2]])
            },
            "reflect({d}, sg_snorm({n}))",
        ),
        OpSpec {
            outputs: outs(&[
                ("x", Sel::Comp(0)),
                ("y", Sel::Comp(1)),
                ("z", Sel::Comp(2)),
                ("w", Sel::Comp(3)),
            ]),
            ..vector(
                "vector.split",
                "v's components (missing ones are 0).",
                vec![num("v", 0.0)],
                Res::Fixed(4),
                |_, a| {
                    Value::build(4, |i| {
                        if i < usize::from(a[0].width) {
                            a[0].c[i]
                        } else {
                            0.0
                        }
                    })
                },
                "sg_pad4({v})",
            )
        },
        OpSpec {
            outputs: outs(&[("xy", Sel::Xy), ("xyz", Sel::Xyz), ("xyzw", Sel::All)]),
            ..vector(
                "vector.combine",
                "A vector from its components.",
                vec![
                    float("x", 0.0),
                    float("y", 0.0),
                    float("z", 0.0),
                    float("w", 0.0),
                ],
                Res::Fixed(4),
                |_, a| Value::build(4, |i| a[i].x()),
                "float4({x}, {y}, {z}, {w})",
            )
        },
    ]
}
