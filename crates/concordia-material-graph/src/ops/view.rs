//! View-dependent effects: Fresnel (Schlick's approximation) and fading with distance.

use super::{sat, sdiv, snorm};
use crate::spec::{Fallback, OpSpec, PinTy, Res, float, out, reads};
use crate::value::Value;

pub(super) fn ops() -> Vec<OpSpec> {
    vec![
        OpSpec {
            op: "view.fresnel",
            family: "view",
            docs: "Stronger where the surface turns away from the camera: rims, sheen, edge glow.",
            inputs: vec![
                float("exponent", 5.0),
                float("base", 0.04),
                reads("normal", PinTy::Vec3, Fallback::Normal),
            ],
            result: Res::Fixed(1),
            outputs: out(),
            eval: |c, a| {
                let n = snorm([a[2].at(0), a[2].at(1), a[2].at(2)]);
                let v = c.input.view;
                let cos = sat(n[0] * v[0] + n[1] * v[1] + n[2] * v[2]);
                let base = a[1].x();
                Value::scalar(base + (1.0 - base) * (1.0 - cos).powf(a[0].x().max(0.0)))
            },
            slang: "sg_fresnel({normal}, cx.i.view, {exponent}, {base})",
        },
        OpSpec {
            op: "view.distance_fade",
            family: "view",
            docs: "0 nearer than `near`, rising to 1 at `far` from the camera.",
            inputs: vec![float("near", 1.0), float("far", 10.0)],
            result: Res::Fixed(1),
            outputs: out(),
            eval: |c, a| {
                let d = [0, 1, 2].map(|i| c.input.camera[i] - c.input.world[i]);
                let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                Value::scalar(sat(sdiv(dist - a[0].x(), a[1].x() - a[0].x())))
            },
            slang: "saturate(sg_sdiv(length(cx.i.camera - cx.i.world) - {near}, {far} - {near}))",
        },
    ]
}
