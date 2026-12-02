//! What translucent surfaces let through to shadow rays (M10 10.3, ADR-0221).

use concordia_core::math::Vec3;

/// What a blended surface of (unlit) `color` and coverage `alpha` lets a shadow ray through: its
/// hue (the colour over its brightest channel; white when black) × (1 − alpha). A NaN alpha
/// covers fully.
pub fn blended_transmittance(color: Vec3, alpha: f32) -> Vec3 {
    let top = color.max_element();
    let hue = match top > 0.0 && top.is_finite() {
        true => color / top,
        false => Vec3::ONE,
    };
    let through = match alpha.is_nan() {
        true => 0.0,
        false => (1.0 - alpha).clamp(0.0, 1.0),
    };
    hue * through
}
