//! Textures and normals: sampling (by UV or world-aligned triplanar), normal maps, normals from
//! a height map, and blending normals (whiteout, after Barré-Brisebois and Hill).

use super::snorm;
use crate::spec::{Cx, EvalFn, Fallback, InSpec, OpSpec, PinTy, Res, Sel, float, outs, pin, reads};
use crate::value::Value;

fn texture() -> InSpec {
    reads("texture", PinTy::Texture, Fallback::Required)
}

fn uv() -> InSpec {
    reads("uv", PinTy::Vec2, Fallback::Uv0)
}

/// The texture index a texture input carries.
fn index(v: &Value) -> usize {
    v.x() as usize
}

fn uv_of(v: &Value) -> [f32; 2] {
    [v.at(0), v.at(1)]
}

fn colour_outputs() -> Vec<crate::spec::OutSpec> {
    outs(&[
        ("rgba", Sel::All),
        ("rgb", Sel::Xyz),
        ("r", Sel::Comp(0)),
        ("g", Sel::Comp(1)),
        ("b", Sel::Comp(2)),
        ("a", Sel::Comp(3)),
    ])
}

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
        outputs: outs(&[("out", Sel::All)]),
        eval,
        slang,
    }
}

/// Triplanar weights: |n|^sharpness, summing to 1.
pub(crate) fn triplanar_weights(n: [f32; 3], sharpness: f32) -> [f32; 3] {
    let w = n.map(|x| x.abs().powf(sharpness.max(1.0)));
    let sum = w[0] + w[1] + w[2];
    if sum > 0.0 {
        w.map(|x| x / sum)
    } else {
        [1.0 / 3.0; 3]
    }
}

fn triplanar(c: &Cx, a: &[Value]) -> Value {
    let xyz = |v: &Value| [v.at(0), v.at(1), v.at(2)];
    let (t, p, n) = (index(&a[0]), xyz(&a[1]), xyz(&a[2]));
    let s = a[3].x();
    let w = triplanar_weights(n, a[4].x());
    let taps =
        [[p[1], p[2]], [p[0], p[2]], [p[0], p[1]]].map(|uv| (c.sample)(t, uv.map(|x| x * s)));
    Value::build(4, |i| (0..3).map(|k| taps[k][i] * w[k]).sum())
}

fn normal_map(c: &Cx, a: &[Value]) -> Value {
    let t = (c.sample)(index(&a[0]), uv_of(&a[1]));
    let k = a[2].x();
    let n = snorm([
        (t[0] * 2.0 - 1.0) * k,
        (t[1] * 2.0 - 1.0) * k,
        t[2] * 2.0 - 1.0,
    ]);
    Value::of([n[0], n[1], n[2], 0.0], 3)
}

fn from_height(c: &Cx, a: &[Value]) -> Value {
    let (t, uv, k, step) = (index(&a[0]), uv_of(&a[1]), a[2].x(), a[3].x());
    let h = |du: f32, dv: f32| (c.sample)(t, [uv[0] + du, uv[1] + dv])[0];
    let h0 = h(0.0, 0.0);
    let n = snorm([(h0 - h(step, 0.0)) * k, (h0 - h(0.0, step)) * k, 1.0]);
    Value::of([n[0], n[1], n[2], 0.0], 3)
}

pub(super) fn ops() -> Vec<OpSpec> {
    let flat = |name| pin(name, PinTy::Vec3, [0.0, 0.0, 1.0, 0.0]);
    vec![
        OpSpec {
            outputs: colour_outputs(),
            ..op(
                "texture.sample",
                "texture",
                "A texture's colour at a UV.",
                vec![texture(), uv()],
                Res::Fixed(4),
                |c, a| Value::of((c.sample)(index(&a[0]), uv_of(&a[1])), 4),
                "sg_sample_tex(cx, {texture}, {uv})",
            )
        },
        OpSpec {
            outputs: colour_outputs(),
            ..op(
                "texture.triplanar",
                "texture",
                "A texture projected from three sides in world space: no UVs and no stretching (rock, terrain).",
                vec![
                    texture(),
                    reads("position", PinTy::Vec3, Fallback::World),
                    reads("normal", PinTy::Vec3, Fallback::Normal),
                    float("scale", 1.0),
                    float("sharpness", 4.0),
                ],
                Res::Fixed(4),
                triplanar,
                "sg_sample_triplanar(cx, {texture}, {position}, {normal}, {scale}, {sharpness})",
            )
        },
        op(
            "texture.normal",
            "normal",
            "A normal map's tangent-space normal, `strength` scaling its bumps.",
            vec![texture(), uv(), float("strength", 1.0)],
            Res::Fixed(3),
            normal_map,
            "sg_sample_normal(cx, {texture}, {uv}, {strength})",
        ),
        op(
            "normal.from_height",
            "normal",
            "A tangent-space normal from a height map's red channel (bumps without a normal map).",
            vec![
                texture(),
                uv(),
                float("strength", 1.0),
                float("step", 0.002),
            ],
            Res::Fixed(3),
            from_height,
            "sg_normal_from_height(cx, {texture}, {uv}, {strength}, {step})",
        ),
        op(
            "normal.blend",
            "normal",
            "Two tangent-space normals combined (detail on top of a base).",
            vec![flat("a"), flat("b")],
            Res::Fixed(3),
            |_, a| {
                let n = snorm([
                    a[0].at(0) + a[1].at(0),
                    a[0].at(1) + a[1].at(1),
                    a[0].at(2) * a[1].at(2),
                ]);
                Value::of([n[0], n[1], n[2], 0.0], 3)
            },
            "sg_snorm(float3({a}.xy + {b}.xy, {a}.z * {b}.z))",
        ),
        op(
            "normal.strength",
            "normal",
            "A tangent-space normal's bumps scaled by `strength` (0 = flat).",
            vec![flat("n"), float("strength", 1.0)],
            Res::Fixed(3),
            |_, a| {
                let k = a[1].x();
                let n = snorm([a[0].at(0) * k, a[0].at(1) * k, a[0].at(2)]);
                Value::of([n[0], n[1], n[2], 0.0], 3)
            },
            "sg_snorm(float3({n}.xy * {strength}, {n}.z))",
        ),
    ]
}
