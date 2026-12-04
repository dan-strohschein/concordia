//! Godot `Curve` resources as fade curves: `TANGENT_LINEAR` points resolved to slopes, the domain
//! normalized to 0..1, and cross-fade curves mirrored (ADR-0282 point 4).

use concordia_assets::{CurvePoint, FadeCurve};

use crate::map::resource::ResourceView;
use crate::map::value::number;
use crate::text::GodotVariant;

/// `Curve.TangentMode.TANGENT_LINEAR`: the tangent points at the neighbouring point.
const TANGENT_LINEAR: i64 = 1;
/// Floats per point in `_data`: position, left and right tangents, left and right modes.
const STRIDE: usize = 5;

/// One point as Godot stores it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct GodotPoint {
    x: f64,
    y: f64,
    left: f64,
    right: f64,
    left_linear: bool,
    right_linear: bool,
}

/// The fade curve of `curve` (none: linear), as Godot's one-shot fades read it.
pub fn fade_curve(curve: Option<&ResourceView<'_>>) -> Result<FadeCurve, String> {
    let Some(curve) = curve else {
        return Ok(FadeCurve::Linear);
    };
    if curve.type_name != "Curve" {
        return Err(format!("a {} is not a Curve", curve.type_name));
    }
    let points = points(curve)?;
    let (min, max) = domain(curve)?;
    Ok(FadeCurve::Curve(slopes(&points, min, max)))
}

/// `curve` read the other way round: 1 − c(1 − p) (Godot shapes a cross-fade's outgoing
/// weight, the engine the incoming one). Linear stays linear.
pub fn mirrored(curve: FadeCurve) -> FadeCurve {
    match curve {
        FadeCurve::Curve(points) => FadeCurve::Curve(
            points
                .iter()
                .rev()
                .map(|p| CurvePoint {
                    x: 1.0 - p.x,
                    y: 1.0 - p.y,
                    left: p.right,
                    right: p.left,
                })
                .collect(),
        ),
        other => other,
    }
}

fn points(curve: &ResourceView<'_>) -> Result<Vec<GodotPoint>, String> {
    let data = match curve.get("_data") {
        Some(GodotVariant::Array(items)) => items,
        None => return Err("the curve has no points".into()),
        Some(_) => return Err("_data should be an array".into()),
    };
    if data.is_empty() || !data.len().is_multiple_of(STRIDE) {
        return Err(format!(
            "_data has {} items, not points of {STRIDE}",
            data.len()
        ));
    }
    data.chunks(STRIDE)
        .map(|p| {
            let GodotVariant::Vector2([x, y]) = p[0] else {
                return Err("a point's position should be a Vector2".to_owned());
            };
            let tangent = |v: &GodotVariant| number(v).ok_or("a tangent should be a number");
            let linear = |v: &GodotVariant| v.as_int() == Some(TANGENT_LINEAR);
            Ok(GodotPoint {
                x,
                y,
                left: tangent(&p[1])?,
                right: tangent(&p[2])?,
                left_linear: linear(&p[3]),
                right_linear: linear(&p[4]),
            })
        })
        .collect()
}

/// `min_domain`..`max_domain` (Godot's defaults 0 and 1).
fn domain(curve: &ResourceView<'_>) -> Result<(f64, f64), String> {
    let get = |k: &str, d: f64| curve.get(k).and_then(number).unwrap_or(d);
    let (min, max) = (get("min_domain", 0.0), get("max_domain", 1.0));
    match max > min {
        true => Ok((min, max)),
        false => Err(format!("the domain {min}..{max} is empty")),
    }
}

/// Points on 0..1 with every tangent a slope: linear tangents point at their neighbour (at the
/// ends, with no neighbour, the stored value stays, as Godot leaves it), and slopes scale with
/// the domain.
fn slopes(points: &[GodotPoint], min: f64, max: f64) -> Vec<CurvePoint> {
    let width = max - min;
    let slope = |a: &GodotPoint, b: &GodotPoint| match b.x > a.x {
        true => (b.y - a.y) / (b.x - a.x),
        false => 0.0,
    };
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let left = match (p.left_linear, i.checked_sub(1)) {
                (true, Some(b)) => slope(&points[b], p),
                _ => p.left,
            };
            let right = match (p.right_linear, points.get(i + 1)) {
                (true, Some(n)) => slope(p, n),
                _ => p.right,
            };
            CurvePoint {
                x: ((p.x - min) / width) as f32,
                y: p.y as f32,
                left: (left * width) as f32,
                right: (right * width) as f32,
            }
        })
        .collect()
}
