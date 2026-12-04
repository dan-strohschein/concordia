//! Godot's `@GlobalScope` math the scripts call, from the class reference
//! (docs.godotengine.org, stable): `deg_to_rad`, `move_toward`, `wrapf`.

/// `deg_to_rad(deg)`.
pub fn deg_to_rad(deg: f64) -> f64 {
    deg * (core::f64::consts::PI / 180.0)
}

/// `move_toward(from, to, delta)`: `from` moved toward `to` by at most `delta`.
pub fn move_toward(from: f64, to: f64, delta: f64) -> f64 {
    if (to - from).abs() <= delta {
        to
    } else {
        from + (to - from).signum() * delta
    }
}

/// `wrapf(value, min, max)`: `value` wrapped into `[min, max)`; `min` when the range is empty.
pub fn wrapf(value: f64, min: f64, max: f64) -> f64 {
    let range = max - min;
    if range.abs() < 1e-12 {
        return min;
    }
    value - range * concordia_script_guest::math::floor((value - min) / range)
}

/// `Engine.physics_ticks_per_second` (an `int`) for a tick of `dt` seconds; `None` if `dt` isn't
/// a positive length.
pub fn physics_ticks_per_second(dt: f32) -> Option<core::num::NonZeroU32> {
    if !(dt.is_finite() && dt > 0.0) {
        return None;
    }
    let rate = concordia_script_guest::math::round(1.0 / f64::from(dt));
    core::num::NonZeroU32::new(rate as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_rate_is_a_whole_number() {
        let sixty = core::num::NonZeroU32::new(60);
        assert_eq!(physics_ticks_per_second(1.0 / 60.0), sixty);
        assert_eq!(
            physics_ticks_per_second(1.0 / 30.0).map(|n| n.get()),
            Some(30)
        );
        for bad in [0.0, -1.0 / 60.0, f32::NAN, f32::INFINITY] {
            assert_eq!(physics_ticks_per_second(bad), None, "{bad}");
        }
    }

    #[test]
    fn global_scope_math_matches_the_class_reference() {
        assert_eq!(move_toward(0.0, -1.0, 0.25), -0.25);
        assert_eq!(move_toward(-0.9, -1.0, 0.25), -1.0);
        assert_eq!(move_toward(1.0, 1.0, 0.0), 1.0);
        let pi = core::f64::consts::PI;
        assert!((wrapf(4.0 * pi / 3.0, -pi, pi) + 2.0 * pi / 3.0).abs() < 1e-12);
        assert_eq!(wrapf(0.5, -pi, pi), 0.5);
        assert_eq!(wrapf(3.0, 1.0, 1.0), 1.0);
        assert!((deg_to_rad(180.0) - pi).abs() < 1e-15);
    }
}
