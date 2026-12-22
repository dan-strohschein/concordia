//! An entity's own culling bounds (M21 21.100): Godot's `custom_aabb` replaces a mesh's bounds
//! (a zero box keeps them) and `extra_cull_margin` grows them.

use concordia_core::math::Vec3;
use concordia_render_types::CullBounds;

const MESH: (Vec3, Vec3) = (Vec3::new(-0.5, 0.0, -0.05), Vec3::new(0.5, 0.0, 0.05));

/// A strip whose shader wraps it around a post (the reference port's checkpoint ribbon): Godot
/// culls it by the custom box its script sets, 2.4 × 3.6 × 2.4 m, not by the flat strip.
#[test]
fn a_custom_box_replaces_the_mesh_bounds() {
    let c = CullBounds {
        custom_min: Vec3::new(-1.2, -0.5, -1.2),
        custom_max: Vec3::new(1.2, 3.1, 1.2),
        ..CullBounds::default()
    };
    assert_eq!(c.validate(), Ok(()));
    assert_eq!(c.apply(MESH), (c.custom_min, c.custom_max));
}

#[test]
fn a_margin_grows_either_box_and_zero_keeps_the_mesh() {
    assert_eq!(CullBounds::default().apply(MESH), MESH);
    let grown = CullBounds {
        margin: 2.0,
        ..CullBounds::default()
    }
    .apply(MESH);
    assert_eq!(
        grown,
        (MESH.0 - Vec3::splat(2.0), MESH.1 + Vec3::splat(2.0))
    );
}

#[test]
fn bad_bounds_are_refused() {
    let bad = [
        CullBounds {
            margin: -1.0,
            ..CullBounds::default()
        },
        CullBounds {
            margin: f32::NAN,
            ..CullBounds::default()
        },
        CullBounds {
            custom_min: Vec3::ONE,
            custom_max: Vec3::ZERO,
            ..CullBounds::default()
        },
    ];
    for c in bad {
        assert!(c.validate().is_err(), "{c:?}");
    }
}
