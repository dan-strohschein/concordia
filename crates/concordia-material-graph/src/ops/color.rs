//! Colour: luminance, saturation, hue, contrast, posterizing and blend modes (the standard
//! formulas: Rec. 709 luma, Rodrigues rotation about grey, "pegtop" soft light).

use super::sat;
use crate::spec::{EvalFn, InSpec, OpSpec, PinTy, Res, float, num, out, pin};
use crate::value::Value;

/// Rec. 709 luma weights.
const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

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
        family: "color",
        docs,
        inputs,
        result,
        outputs: out(),
        eval,
        slang,
    }
}

fn rgb(name: &'static str) -> InSpec {
    pin(name, PinTy::Vec3, [1.0, 1.0, 1.0, 0.0])
}

fn luma(v: &Value) -> f32 {
    (0..3).map(|i| v.at(i) * LUMA[i]).sum()
}

/// `c` rotated about the grey axis by `turns` of a full turn.
pub(crate) fn hue_shift(c: [f32; 3], turns: f32) -> [f32; 3] {
    let k = 1.0 / 3f32.sqrt();
    let (s, co) = (turns * std::f32::consts::TAU).sin_cos();
    let d = k * (c[0] + c[1] + c[2]);
    let cross = [k * (c[2] - c[1]), k * (c[0] - c[2]), k * (c[1] - c[0])];
    [0, 1, 2].map(|i| c[i] * co + cross[i] * s + k * d * (1.0 - co))
}

fn overlay(a: f32, b: f32) -> f32 {
    if a < 0.5 {
        2.0 * a * b
    } else {
        1.0 - 2.0 * (1.0 - a) * (1.0 - b)
    }
}

fn soft_light(a: f32, b: f32) -> f32 {
    (1.0 - 2.0 * b) * a * a + 2.0 * b * a
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        op(
            "color.luminance",
            "How bright a colour looks (Rec. 709).",
            vec![rgb("color")],
            Res::Fixed(1),
            |_, a| Value::scalar(luma(&a[0])),
            "dot({color}, float3(0.2126, 0.7152, 0.0722))",
        ),
        op(
            "color.desaturate",
            "Moves a colour toward grey by `amount` (1 = fully grey).",
            vec![rgb("color"), float("amount", 1.0)],
            Res::Fixed(3),
            |_, a| {
                let (l, t) = (luma(&a[0]), a[1].x());
                Value::build(3, |i| a[0].at(i) + (l - a[0].at(i)) * t)
            },
            "lerp({color}, float3(dot({color}, float3(0.2126, 0.7152, 0.0722))), {amount})",
        ),
        op(
            "color.hue_shift",
            "Turns the hue by `shift` of a full turn.",
            vec![rgb("color"), float("shift", 0.0)],
            Res::Fixed(3),
            |_, a| {
                let c = hue_shift([a[0].at(0), a[0].at(1), a[0].at(2)], a[1].x());
                Value::of([c[0], c[1], c[2], 0.0], 3)
            },
            "sg_hue_shift({color}, {shift})",
        ),
        op(
            "color.contrast",
            "Pushes values away from 0.5 (`amount` 1 = unchanged).",
            vec![num("x", 0.5), float("amount", 1.0)],
            Res::Generic,
            |c, a| {
                let k = a[1].x();
                a[0].map(c.width, |x| (x - 0.5) * k + 0.5)
            },
            "(({x} - {G}(0.5)) * {amount} + {G}(0.5))",
        ),
        op(
            "color.posterize",
            "Snaps values to `steps` levels.",
            vec![num("x", 0.0), float("steps", 4.0)],
            Res::Generic,
            |c, a| {
                let s = a[1].x().max(1.0);
                a[0].map(c.width, |x| (x * s).floor() / s)
            },
            "(floor({x} * max({steps}, 1.0)) / max({steps}, 1.0))",
        ),
        op(
            "color.screen",
            "Screen blend: brightens, 1 − (1 − a)(1 − b).",
            vec![num("a", 0.0), num("b", 0.0)],
            Res::Generic,
            |c, a| Value::zip(&a[0], &a[1], c.width, |x, y| 1.0 - (1.0 - x) * (1.0 - y)),
            "({G}(1.0) - ({G}(1.0) - {a}) * ({G}(1.0) - {b}))",
        ),
        op(
            "color.overlay",
            "Overlay blend: multiplies darks, screens lights.",
            vec![num("a", 0.5), num("b", 0.5)],
            Res::Generic,
            |c, a| Value::zip(&a[0], &a[1], c.width, overlay),
            "sg_overlay({a}, {b})",
        ),
        op(
            "color.soft_light",
            "Soft-light blend: a gentle overlay.",
            vec![num("a", 0.5), num("b", 0.5)],
            Res::Generic,
            |c, a| Value::zip(&a[0], &a[1], c.width, soft_light),
            "sg_soft_light({a}, {b})",
        ),
        op(
            "color.height_lerp",
            "Blends a to b where `height` rises above the `t` threshold, sharpened by `contrast` (moss in crevices, paint on edges).",
            vec![
                num("a", 0.0),
                num("b", 1.0),
                float("height", 0.5),
                float("t", 0.5),
                float("contrast", 4.0),
            ],
            Res::Generic,
            |c, a| {
                let m = sat((a[2].x() - 1.0 + 2.0 * a[3].x()) * a[4].x());
                Value::zip(&a[0], &a[1], c.width, |x, y| x + (y - x) * m)
            },
            "lerp({a}, {b}, saturate(({height} - 1.0 + 2.0 * {t}) * {contrast}))",
        ),
    ]
}
