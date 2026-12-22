//! M21 21.99's fidelity checks on the CPU references: Godot's ground fog, the sky-colour blend,
//! the display adjustment, glow's blends, level weights and cap, screen-space AO and the eased
//! spot cone. Each states Godot's documented behaviour as a number and measures the engine.

use concordia_core::math::Vec3;
use concordia_render_types::bloom::{
    Bloom, BloomBlend, capped, composite_pixel, display_blend, glow_scale, source,
};
use concordia_render_types::{AmbientOcclusion, DisplayAdjustment, HeightFog, SpotCone};

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

/// Godot's `fog_height_density` thickens fog below `fog_height`: 1 − e^((y − h)·ρ) at a point
/// `y` up, whatever its distance. The reference port: h 2, ρ 0.05.
#[test]
fn ground_fog_thickens_below_its_height_as_godot() {
    let fog = HeightFog {
        density: 0.0,
        height_falloff: 0.0,
        ground_height: 2.0,
        ground_density: 0.05,
        ..HeightFog::default()
    };
    fog.validate().unwrap();
    for (y, want) in [(-2.0, 0.181_269), (0.0, 0.095_163), (1.0, 0.048_771)] {
        let got = fog.ground_opacity(y);
        assert!(close(got, want, 1e-5), "y {y}: {got} vs Godot {want}");
    }
    assert_eq!(fog.ground_opacity(2.0), 0.0, "none at fog_height");
    assert_eq!(fog.ground_opacity(5.0), 0.0, "none above it");
    // Seen from 3 m up, 10 m away, at a point on the ground: the ground layer at y 0.
    let eye = Vec3::new(0.0, 3.0, 0.0);
    let to = Vec3::new(10.0, 0.0, 0.0) - eye;
    let a = fog.opacity(eye, to.normalize(), to.length());
    assert!(close(a, 0.095_163, 1e-5), "{a}");
    assert_eq!(
        fog.opacity(eye, Vec3::X, f32::INFINITY),
        0.0,
        "the sky has no ground"
    );
    let above = HeightFog {
        ground_density: -0.05,
        ..fog.clone()
    };
    assert!(
        close(above.ground_opacity(4.0), 0.095_163, 1e-5),
        "negative: above"
    );
    assert_eq!(above.ground_opacity(0.0), 0.0);
}

/// Godot's `fog_aerial_perspective` blends the fog's colour toward the sky's: 0.15 of the way.
#[test]
fn sky_colour_blend_reaches_toward_the_sky() {
    let fog = HeightFog {
        inscattering_color: [1.0, 0.0, 0.0],
        intensity: 10.0,
        sky_color_blend: 0.15,
        ..HeightFog::default()
    };
    let sky = Vec3::new(0.0, 0.0, 20.0);
    let c = fog.inscattering_with_sky(Vec3::X, None, sky);
    assert!(close(c.x, 8.5, 1e-4) && close(c.z, 3.0, 1e-4), "{c:?}");
    let none = HeightFog {
        sky_color_blend: 0.0,
        ..fog
    };
    assert_eq!(
        none.inscattering_with_sky(Vec3::X, None, sky),
        none.inscattering(Vec3::X, None),
        "0: the fog's own colour, exactly"
    );
}

/// Godot adjusts after the tonemapper on display values: the reference port's contrast 1.15 and
/// saturation 1.1 on a display value.
#[test]
fn display_adjustment_works_on_encoded_display_values() {
    let a = DisplayAdjustment {
        brightness: 1.0,
        contrast: 1.15,
        saturation: 1.1,
    };
    a.validate().unwrap();
    let encode = concordia_render_types::tonemap::srgb_encode;
    let decode = concordia_render_types::tonemap::srgb_decode;
    // Grey 0.2 linear: encoded 0.4845, contrast → 0.5 + (0.4845 − 0.5)·1.15 = 0.4822.
    let grey = a.apply([0.2; 3]);
    let e = 0.5 + (encode(0.2) - 0.5) * 1.15;
    assert!(close(grey[0], decode(e), 1e-5), "{grey:?}");
    assert!(close(grey[0], grey[2], 1e-6), "saturation leaves grey");
    assert_eq!(
        DisplayAdjustment::default().apply([0.2, 0.4, 0.6]),
        [0.2, 0.4, 0.6].map(|v| decode(encode(v)))
    );
    assert!(!DisplayAdjustment::default().adjusts() && a.adjusts());
}

/// Godot's screen blend is `a + g − a·g` on display values; its levels weigh as `glow_levels`.
#[test]
fn glow_blends_weights_and_cap() {
    assert_eq!(
        display_blend([0.5; 3], [0.4; 3], BloomBlend::Screen),
        [0.7; 3]
    );
    let soft = display_blend([0.5; 3], [0.25; 3], BloomBlend::Softlight);
    assert!(close(soft[0], 0.5 * 0.25 + 0.5 * 0.5, 1e-6), "{soft:?}");
    let add = Bloom {
        intensity: 0.3,
        blend: BloomBlend::Additive,
        ..Bloom::default()
    };
    assert_eq!(composite_pixel([1.0; 3], [2.0; 3], &add), [1.6; 3]);
    let replace = Bloom {
        intensity: 0.5,
        blend: BloomBlend::Replace,
        ..Bloom::default()
    };
    assert_eq!(composite_pixel([1.0; 3], [2.0; 3], &replace), [1.0; 3]);
    assert_eq!(capped([24.0, 12.0, 6.0], 12.0), [12.0, 6.0, 3.0]);
    assert_eq!(
        capped([24.0, 12.0, 6.0], 0.0),
        [24.0, 12.0, 6.0],
        "0: no cap"
    );
    let whole = Bloom {
        threshold: 1.4,
        knee: 0.0,
        whole_image: 0.15,
        ..Bloom::default()
    };
    assert_eq!(
        source([1.0; 3], &whole),
        [0.15; 3],
        "below the threshold: the whole share"
    );
    assert_eq!(glow_scale(6, &Bloom::default()), 1.0 / 6.0);
    let one = Bloom {
        level_weights: [3.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ..Bloom::default()
    };
    assert_eq!(glow_scale(1, &one), 3.0, "a lone level keeps its weight");
    let glow = Bloom {
        intensity: 1.5,
        blend: BloomBlend::Screen,
        ..Bloom::default()
    };
    assert!(
        glow.validate().is_ok(),
        "Godot's glow_intensity goes past 1"
    );
    let past = Bloom {
        intensity: 1.5,
        ..Bloom::default()
    };
    assert!(past.validate().is_err(), "the mix's share stops at 1");
}

/// Screen-space AO: a flat floor occludes nothing; a wall rising at the point's edge does.
#[test]
fn ssao_darkens_a_corner_and_leaves_a_flat_floor() {
    let ao = AmbientOcclusion {
        intensity: 3.0,
        radius: 1.5,
        power: 2.0,
        horizon: 0.06,
    };
    ao.validate().unwrap();
    let n = Vec3::Y;
    let flat: Vec<Vec3> = (0..12)
        .map(|i| {
            let t = AmbientOcclusion::tap(i, 1.0, 0.3);
            Vec3::new(t.x, 0.0, t.y)
        })
        .collect();
    assert_eq!(ao.visibility(Vec3::ZERO, n, &flat), 1.0);
    // Half the taps land on a wall 0.3 m away, 0.5 m up.
    let corner: Vec<Vec3> = (0..12)
        .map(|i| match i % 2 {
            0 => Vec3::new(0.3, 0.5, 0.0),
            _ => Vec3::new(-0.5, 0.0, 0.0),
        })
        .collect();
    let v = ao.visibility(Vec3::ZERO, n, &corner);
    let one = ao.occlusion(Vec3::ZERO, n, Vec3::new(0.3, 0.5, 0.0));
    let want = (1.0 - 3.0 * one * 0.5).clamp(0.0, 1.0).powf(2.0);
    assert!(close(v, want, 1e-6) && v < 0.5, "{v} vs {want}");
    assert!(!AmbientOcclusion::default().is_on());
    assert!(
        close(AmbientOcclusion::tap(0, 12.0, 0.0).length(), 0.5, 1e-6),
        "the first tap at r/24"
    );
    assert!(AmbientOcclusion::tap(11, 12.0, 0.0).length() <= 12.0);
}

/// Godot's spot fades as 1 − t^e over the whole cone (no inner cone); at 0.5 and 0.9 of the
/// reference port's 15° cone with Godot's default e = 1.
#[test]
fn eased_spot_cone_matches_godot_at_half_and_nine_tenths() {
    let outer = 15f32.to_radians();
    let eased = SpotCone::eased(outer, 1.0);
    let smooth = SpotCone::new(0.0, outer);
    let godot = |theta: f32| 1.0 - (1.0 - theta.cos()) / (1.0 - outer.cos());
    for (fraction, before) in [(0.5, 0.5609), (0.9, 0.0358)] {
        let theta = outer * fraction;
        let got = eased.attenuation(theta.cos());
        assert!(
            close(got, godot(theta), 1e-4),
            "{fraction}: {got} vs {}",
            godot(theta)
        );
        let old = smooth.attenuation(theta.cos());
        assert!(
            close(old, before, 1e-3),
            "today's smooth cone at {fraction}: {old}"
        );
    }
    assert_eq!(eased.attenuation(1.0), 1.0, "full on the axis");
    assert_eq!(eased.attenuation(outer.cos() - 1e-3), 0.0, "none outside");
    let steep = SpotCone::eased(outer, 4.0);
    let t: f32 = (1.0 - (outer * 0.5).cos()) / (1.0 - outer.cos());
    assert!(close(
        steep.attenuation((outer * 0.5).cos()),
        1.0 - t.powi(4),
        1e-4
    ));
    assert_eq!(SpotCone::of(0.1, outer, None), SpotCone::new(0.1, outer));
}
