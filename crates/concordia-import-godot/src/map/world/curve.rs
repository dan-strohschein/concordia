//! Godot `Curve` resources (and the `CurveTexture`s holding them) sampled into `(x, value)`
//! keys: each segment is the cubic Hermite through its points with their stored tangents,
//! evaluated by `concordia_anim::curve`.

use concordia_anim::curve::{Curve, CurveKey, Interp, Tangent};

use super::res::Res;
use crate::text::GodotVariant;

/// Samples taken inside each segment, besides its ends.
const SAMPLES_PER_SEGMENT: usize = 8;

/// Numbers per point in a `Curve`'s `_data`: position, left and right tangents, left and right
/// tangent modes.
const POINT_WORDS: usize = 5;

/// The `Curve` a texture or curve resource holds (a `CurveTexture`'s `curve`), sampled.
pub(crate) fn sampled(r: &Res<'_>) -> Result<Vec<[f64; 2]>, String> {
    match r.type_name {
        "Curve" => sample(&curve(r)?),
        "CurveTexture" => {
            let inner = r.sub("curve").ok_or("the curve texture holds no curve")?;
            sample(&curve(&inner)?)
        }
        other => Err(format!("{other} is not a Curve or CurveTexture")),
    }
}

/// The curve a `Curve` resource's `_data` describes.
fn curve(r: &Res<'_>) -> Result<Curve, String> {
    let Some(GodotVariant::Array(data)) = r.get("_data") else {
        return Err("the curve has no point data".to_owned());
    };
    if data.is_empty() || data.len() % POINT_WORDS != 0 {
        return Err(format!(
            "the curve's data has {} values, not {POINT_WORDS} per point",
            data.len()
        ));
    }
    let keys = data
        .chunks(POINT_WORDS)
        .map(key)
        .collect::<Result<Vec<_>, _>>()?;
    Curve::new(keys).map_err(|e| format!("the curve's points: {e}"))
}

/// One point: `Vector2(x, y), left tangent, right tangent, left mode, right mode`.
fn key(point: &[GodotVariant]) -> Result<CurveKey, String> {
    let (GodotVariant::Vector2([x, y]), Some(left), Some(right)) = (
        &point[0],
        crate::map::value::number(&point[1]),
        crate::map::value::number(&point[2]),
    ) else {
        return Err("a curve point is not a position and two tangents".to_owned());
    };
    Ok(CurveKey {
        x: *x as f32,
        value: *y as f32,
        interp: Interp::Cubic,
        tangent: Tangent::User(left as f32, right as f32),
    })
}

/// The curve at each key and [`SAMPLES_PER_SEGMENT`] points inside each segment.
fn sample(c: &Curve) -> Result<Vec<[f64; 2]>, String> {
    let keys = c.keys();
    let mut out = Vec::with_capacity(keys.len() * (SAMPLES_PER_SEGMENT + 1));
    for pair in keys.windows(2) {
        let (a, b) = (pair[0].x, pair[1].x);
        for i in 0..=SAMPLES_PER_SEGMENT {
            let x = a + (b - a) * i as f32 / (SAMPLES_PER_SEGMENT + 1) as f32;
            out.push([f64::from(x), f64::from(c.sample(x))]);
        }
    }
    let last = keys[keys.len() - 1];
    out.push([f64::from(last.x), f64::from(last.value)]);
    match out.iter().all(|[x, y]| x.is_finite() && y.is_finite()) {
        true => Ok(out),
        false => Err("the curve samples to non-finite values".to_owned()),
    }
}
