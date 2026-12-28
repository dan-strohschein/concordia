//! Fade shapes (ADR-0282 point 4): a fade's progress (0..1) to a blend weight (0..1), as Unreal's
//! `EAlphaBlendOption` shapes (the standard easing closed forms) or a custom curve.

use concordia_assets::FadeCurve;
use concordia_core::math::portable;

use crate::curve::{Curve, CurveError, CurveKey, Interp, Tangent};
use crate::tween::{Ease, Transition, ease};

/// A fade curve ready to evaluate: a closed-form shape, or a custom curve bound to M12's keyed
/// curve (cubic, user slopes; R16: one Hermite).
#[derive(Debug, Clone, PartialEq)]
pub enum BoundFade {
    /// A closed-form shape (any `FadeCurve` but `Curve`).
    Shape(FadeCurve),
    /// A custom curve.
    Curve(Curve),
}

impl BoundFade {
    /// `curve` bound for evaluation; a custom curve's points must make a valid curve.
    pub fn bind(curve: &FadeCurve) -> Result<Self, CurveError> {
        Ok(match curve {
            FadeCurve::Curve(points) => {
                let keys = points
                    .iter()
                    .map(|p| CurveKey {
                        x: p.x,
                        value: p.y,
                        interp: Interp::Cubic,
                        tangent: Tangent::User(p.left, p.right),
                    })
                    .collect();
                Self::Curve(Curve::new(keys)?)
            }
            shape => Self::Shape(shape.clone()),
        })
    }

    /// The weight at progress `x`: `x` is held to 0..1 (NaN reads as 0), and so is the result.
    pub fn weight(&self, x: f32) -> f32 {
        let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
        let w = match self {
            Self::Curve(c) => c.sample(x),
            Self::Shape(shape) => closed_form(shape, x),
        };
        w.clamp(0.0, 1.0)
    }
}

/// The shape's closed form at `x` in 0..=1 (formulas in ADR-0282 point 4); exactly 0 at 0 and 1 at 1.
fn closed_form(shape: &FadeCurve, x: f32) -> f32 {
    match shape {
        FadeCurve::Linear | FadeCurve::Curve(_) => x,
        FadeCurve::Smooth | FadeCurve::HermiteCubic => x * x * (3.0 - 2.0 * x),
        FadeCurve::Cubic => ease(Transition::Cubic, Ease::In, x),
        FadeCurve::Sinusoidal => ease(Transition::Sine, Ease::InOut, x),
        FadeCurve::QuadraticInOut => ease(Transition::Quad, Ease::InOut, x),
        FadeCurve::CubicInOut => ease(Transition::Cubic, Ease::InOut, x),
        FadeCurve::QuarticInOut => ease(Transition::Quart, Ease::InOut, x),
        FadeCurve::QuinticInOut => ease(Transition::Quint, Ease::InOut, x),
        FadeCurve::CircularIn => ease(Transition::Circ, Ease::In, x),
        FadeCurve::CircularOut => ease(Transition::Circ, Ease::Out, x),
        FadeCurve::CircularInOut => ease(Transition::Circ, Ease::InOut, x),
        FadeCurve::ExpIn => exp_in(x),
        FadeCurve::ExpOut => 1.0 - exp_in(1.0 - x),
        FadeCurve::ExpInOut if x < 0.5 => exp_in(2.0 * x) / 2.0,
        FadeCurve::ExpInOut => 1.0 - exp_in(2.0 - 2.0 * x) / 2.0,
    }
}

/// The standard exponential ease-in, 2^(10x − 10), without Godot's tween offsets.
fn exp_in(x: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else {
        portable::powf(2.0, 10.0 * x - 10.0)
    }
}
