//! Noise and patterns: procedural detail without textures.

use crate::noise::{checker, fbm, gradient_noise, value_noise, voronoi};
use crate::spec::{
    EvalFn, Fallback, InSpec, OpSpec, PinTy, Res, Sel, float, out, outs, pin, reads,
};
use crate::value::Value;

fn op(
    op: &'static str,
    family: &'static str,
    docs: &'static str,
    inputs: Vec<InSpec>,
    result: Res,
    eval: EvalFn,
    slang: &'static str,
) -> OpSpec {
    OpSpec {
        op,
        family,
        docs,
        inputs,
        result,
        outputs: out(),
        eval,
        slang,
    }
}

fn position() -> InSpec {
    reads("position", PinTy::Point, Fallback::World)
}

fn uv() -> InSpec {
    reads("uv", PinTy::Vec2, Fallback::Uv0)
}

/// The point × scale.
fn scaled(a: &[Value]) -> [f32; 3] {
    a[0].point().map(|x| x * a[1].x())
}

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        op(
            "noise.value",
            "noise",
            "Blocky-smooth random values in 0..1.",
            vec![position(), float("scale", 1.0)],
            Res::Fixed(1),
            |_, a| Value::scalar(value_noise(scaled(a))),
            "sg_value_noise(sg_pad3({position}) * {scale})",
        ),
        op(
            "noise.gradient",
            "noise",
            "Smooth gradient (Perlin) noise in about 0..1.",
            vec![position(), float("scale", 1.0)],
            Res::Fixed(1),
            |_, a| Value::scalar(gradient_noise(scaled(a))),
            "sg_gradient_noise(sg_pad3({position}) * {scale})",
        ),
        op(
            "noise.fbm",
            "noise",
            "Layered gradient noise (fBm): clouds, dirt, rock. 1–8 octaves.",
            vec![
                position(),
                float("scale", 1.0),
                float("octaves", 4.0),
                float("lacunarity", 2.0),
                float("gain", 0.5),
            ],
            Res::Fixed(1),
            |_, a| Value::scalar(fbm(scaled(a), a[2].x(), a[3].x(), a[4].x())),
            "sg_fbm(sg_pad3({position}) * {scale}, {octaves}, {lacunarity}, {gain})",
        ),
        OpSpec {
            outputs: outs(&[("distance", Sel::Comp(0)), ("cell", Sel::Comp(1))]),
            ..op(
                "noise.voronoi",
                "noise",
                "Cells (Worley noise): the distance to the nearest cell centre, and a random value per cell.",
                vec![position(), float("scale", 1.0), float("jitter", 1.0)],
                Res::Fixed(2),
                |_, a| {
                    let [d, id] = voronoi(scaled(a), a[2].x());
                    Value::of([d, id, 0.0, 0.0], 2)
                },
                "sg_voronoi(sg_pad3({position}) * {scale}, {jitter})",
            )
        },
        op(
            "pattern.checker",
            "pattern",
            "A checkerboard of 0 and 1.",
            vec![
                reads("uv", PinTy::Point, Fallback::Uv0),
                float("scale", 8.0),
            ],
            Res::Fixed(1),
            |_, a| Value::scalar(checker(scaled(a))),
            "sg_checker(sg_pad3({uv}) * {scale})",
        ),
        op(
            "pattern.grid",
            "pattern",
            "Grid lines: 1 on the lines, 0 between.",
            vec![uv(), float("scale", 8.0), float("width", 0.05)],
            Res::Fixed(1),
            |_, a| {
                let (s, w) = (a[1].x(), a[2].x() * 0.5);
                let on = (0..2).any(|i| {
                    let g = a[0].at(i) * s;
                    let f = g - g.floor();
                    f.min(1.0 - f) < w
                });
                Value::scalar(if on { 1.0 } else { 0.0 })
            },
            "sg_grid({uv} * {scale}, {width})",
        ),
        op(
            "pattern.linear",
            "pattern",
            "A 0→1 ramp across the UVs at `angle` radians.",
            vec![uv(), float("angle", 0.0)],
            Res::Fixed(1),
            |_, a| {
                let (s, c) = a[1].x().sin_cos();
                Value::scalar(
                    ((a[0].at(0) - 0.5) * c + (a[0].at(1) - 0.5) * s + 0.5).clamp(0.0, 1.0),
                )
            },
            "saturate(dot({uv} - float2(0.5, 0.5), float2(cos({angle}), sin({angle}))) + 0.5)",
        ),
        op(
            "pattern.radial",
            "pattern",
            "1 at `center`, falling to 0 at `radius`.",
            vec![
                uv(),
                pin("center", PinTy::Vec2, [0.5, 0.5, 0.0, 0.0]),
                float("radius", 0.5),
            ],
            Res::Fixed(1),
            |_, a| {
                let d = [a[0].at(0) - a[1].at(0), a[0].at(1) - a[1].at(1)];
                let t = super::sdiv((d[0] * d[0] + d[1] * d[1]).sqrt(), a[2].x());
                Value::scalar((1.0 - t).clamp(0.0, 1.0))
            },
            "saturate(1.0 - sg_sdiv(length({uv} - {center}), {radius}))",
        ),
    ]
}
