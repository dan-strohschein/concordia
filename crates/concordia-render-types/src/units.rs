//! Photometric units shared by the renderer and the path tracer.

/// Luminous intensity (cd) of `lumens` radiated uniformly (spots are not concentrated by their cone).
pub fn candela(lumens: f32) -> f32 {
    lumens / (4.0 * std::f32::consts::PI)
}

/// Luminous power (lm) of a uniform source of `candela` (the inverse of [`candela`]).
pub fn lumens(candela: f32) -> f32 {
    candela * 4.0 * std::f32::consts::PI
}

/// Inverse-square falloff windowed smoothly to zero at `range`: (1 − (d²/r²)²)² / d², the
/// renderer's `distance_attenuation` (d² floored at 1e-4).
pub fn distance_window(d2: f32, range: f32) -> f32 {
    let r = d2 / (range * range);
    let w = (1.0 - r * r).clamp(0.0, 1.0);
    w * w / d2.max(1e-4)
}

/// Falloff by distance^-`exponent` windowed to zero at `range` (M21 21.81): the renderer's
/// `distance_attenuation_pow` (2 is [`distance_window`]; 0 an even brightness out to the window).
pub fn distance_window_pow(d2: f32, range: f32, exponent: f32) -> f32 {
    if exponent == 2.0 {
        return distance_window(d2, range);
    }
    let r = d2 / (range * range);
    let w = (1.0 - r * r).clamp(0.0, 1.0);
    w * w * d2.max(1e-4).powf(-0.5 * exponent)
}

/// A spot light's cone: attenuation saturate(cos θ · scale + offset)², full inside the inner
/// half-angle and zero outside the outer one. A negative `scale` marks Godot's eased cone (M21
/// 21.99): 1 − t^offset with t = (1 − cos θ) · −scale, so the GPU rows keep their layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotCone {
    /// 1 / (cos inner − cos outer); eased: −1 / (1 − cos outer).
    pub scale: f32,
    /// −cos outer · scale; eased: the curve's exponent.
    pub offset: f32,
}

impl SpotCone {
    /// The cone between half-angles `inner` and `outer` (radians).
    pub fn new(inner: f32, outer: f32) -> Self {
        let (ci, co) = (inner.cos(), outer.cos());
        let scale = 1.0 / (ci - co).max(1e-4);
        Self {
            scale,
            offset: -co * scale,
        }
    }

    /// Godot's cone out to half-angle `outer` (M21 21.99): it fades as 1 − t^`exponent` over the
    /// whole cone, t = (1 − cos θ) / (1 − cos outer) (`spot_angle_attenuation`; no inner cone).
    pub fn eased(outer: f32, exponent: f32) -> Self {
        Self {
            scale: -1.0 / (1.0 - outer.cos()).max(1e-6),
            offset: exponent.max(1e-3),
        }
    }

    /// The cone of a spot with half-angles `inner` and `outer` and, if set, Godot's eased fade.
    pub fn of(inner: f32, outer: f32, eased: Option<f32>) -> Self {
        match eased {
            Some(e) => Self::eased(outer, e),
            None => Self::new(inner, outer),
        }
    }

    /// The attenuation at `cos_theta` from the spot's axis.
    pub fn attenuation(&self, cos_theta: f32) -> f32 {
        if self.scale < 0.0 {
            let t = ((1.0 - cos_theta) * -self.scale).clamp(0.0, 1.0);
            return 1.0 - t.powf(self.offset);
        }
        let t = (cos_theta * self.scale + self.offset).clamp(0.0, 1.0);
        t * t
    }
}
