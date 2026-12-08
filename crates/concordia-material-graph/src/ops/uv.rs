//! UV operations: tiling, offset, rotation, panning over time and polar coordinates.

use crate::spec::{EvalFn, Fallback, InSpec, OpSpec, PinTy, Res, float, out, pin, reads};
use crate::value::Value;

fn uv() -> InSpec {
    reads("uv", PinTy::Vec2, Fallback::Uv0)
}

fn v2(name: &'static str, x: f32, y: f32) -> InSpec {
    pin(name, PinTy::Vec2, [x, y, 0.0, 0.0])
}

fn op(
    op: &'static str,
    docs: &'static str,
    inputs: Vec<InSpec>,
    eval: EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family: "uv",
        docs,
        inputs,
        result: Res::Fixed(2),
        outputs: out(),
        eval,
        slang,
    }
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        op(
            "uv.tile",
            "UVs repeated `scale` times.",
            vec![uv(), v2("scale", 1.0, 1.0)],
            |_, a| Value::zip(&a[0], &a[1], 2, |u, s| u * s),
            "({uv} * {scale})",
        ),
        op(
            "uv.offset",
            "UVs shifted by `offset`.",
            vec![uv(), v2("offset", 0.0, 0.0)],
            |_, a| Value::zip(&a[0], &a[1], 2, |u, o| u + o),
            "({uv} + {offset})",
        ),
        op(
            "uv.rotate",
            "UVs turned by `angle` radians about `center`.",
            vec![uv(), v2("center", 0.5, 0.5), float("angle", 0.0)],
            |_, a| {
                let (s, c) = a[2].x().sin_cos();
                let d = [a[0].at(0) - a[1].at(0), a[0].at(1) - a[1].at(1)];
                Value::of(
                    [
                        c * d[0] - s * d[1] + a[1].at(0),
                        s * d[0] + c * d[1] + a[1].at(1),
                        0.0,
                        0.0,
                    ],
                    2,
                )
            },
            "sg_rotate_uv({uv}, {center}, {angle})",
        ),
        op(
            "uv.pan",
            "UVs sliding at `speed` per second (flowing water, lava, scrolling).",
            vec![
                uv(),
                v2("speed", 0.1, 0.0),
                reads("time", PinTy::Float, Fallback::Time),
            ],
            |_, a| Value::build(2, |i| a[0].at(i) + a[1].at(i) * a[2].x()),
            "({uv} + {speed} * {time})",
        ),
        op(
            "uv.polar",
            "UVs as (angle 0..1, distance from `center` × 2): swirls and radial patterns.",
            vec![uv(), v2("center", 0.5, 0.5)],
            |_, a| {
                let d = [a[0].at(0) - a[1].at(0), a[0].at(1) - a[1].at(1)];
                let angle = d[1].atan2(d[0]) / std::f32::consts::TAU + 0.5;
                Value::of(
                    [angle, 2.0 * (d[0] * d[0] + d[1] * d[1]).sqrt(), 0.0, 0.0],
                    2,
                )
            },
            "sg_polar({uv}, {center})",
        ),
    ]
}
