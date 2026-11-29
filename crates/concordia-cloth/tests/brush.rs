//! The garment paint brush's math (M8 8.10c): falloff, mirror, painting, erasing, smoothing over
//! the simulation mesh's neighbours, and finding the surface under a ray.

use concordia_cloth::{Brush, BrushFalloff, BrushMode, dab, hit, mirror_x, neighbours, stroke};
use concordia_core::math::{Mat4, Quat, Vec3};

/// A strip of quads along x: vertex i at (i, 0, 0) and vertex n + i at (i, 1, 0).
fn strip(n: u32) -> (Vec<Vec3>, Vec<u32>) {
    let mut positions: Vec<Vec3> = (0..n).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
    positions.extend((0..n).map(|i| Vec3::new(i as f32, 1.0, 0.0)));
    let mut indices = Vec::new();
    for i in 0..n - 1 {
        indices.extend([i, i + 1, n + i + 1, i, n + i + 1, n + i]);
    }
    (positions, indices)
}

fn brush(mode: BrushMode, value: f32, radius: f32, falloff: BrushFalloff) -> Brush {
    Brush {
        mode,
        value,
        radius,
        falloff,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn falloffs_fade_from_one_at_the_centre_to_nothing_at_the_rim() {
    let r = 2.0;
    for f in [
        BrushFalloff::Smooth,
        BrushFalloff::Linear,
        BrushFalloff::Constant,
    ] {
        assert!(close(f.weight(0.0, r), 1.0), "{f:?} is 1 at the centre");
        assert_eq!(f.weight(2.01, r), 0.0, "{f:?} is 0 outside");
    }
    assert!(close(BrushFalloff::Smooth.weight(1.0, r), 0.5));
    assert!(close(BrushFalloff::Smooth.weight(2.0, r), 0.0));
    assert!(BrushFalloff::Smooth.weight(0.2, r) > BrushFalloff::Linear.weight(0.2, r));
    assert!(close(BrushFalloff::Linear.weight(0.5, r), 0.75));
    assert!(close(BrushFalloff::Constant.weight(1.99, r), 1.0));
    let samples: Vec<f32> = (0..=20)
        .map(|k| BrushFalloff::Smooth.weight(k as f32 * 0.1, r))
        .collect();
    assert!(
        samples.windows(2).all(|w| w[1] <= w[0]),
        "never rises: {samples:?}"
    );
}

#[test]
fn brushes_need_a_finite_value_and_a_positive_radius() {
    let ok = brush(BrushMode::Paint, 0.1, 0.15, BrushFalloff::Smooth);
    assert!(ok.validate().is_ok());
    for bad in [
        Brush { radius: 0.0, ..ok },
        Brush { radius: -1.0, ..ok },
        Brush {
            radius: f32::INFINITY,
            ..ok
        },
        Brush {
            value: f32::NAN,
            ..ok
        },
    ] {
        let e = bad.validate().unwrap_err();
        assert!(
            e.to_string().contains("radius") || e.to_string().contains("value"),
            "{e}"
        );
    }
}

#[test]
fn neighbours_follow_the_triangles_edges() {
    let n = neighbours(4, &[0, 1, 2, 0, 2, 3]).unwrap();
    assert_eq!(
        n,
        vec![vec![1, 2, 3], vec![0, 2], vec![0, 1, 3], vec![0, 2]]
    );
    assert!(neighbours(3, &[0, 1, 3]).is_err(), "an index past the end");
    assert!(neighbours(3, &[0, 1]).is_err(), "not whole triangles");
}

#[test]
fn mirror_reflects_through_the_wearers_side_plane() {
    assert_eq!(
        mirror_x(Vec3::new(1.0, 2.0, 3.0), Mat4::IDENTITY),
        Vec3::new(-1.0, 2.0, 3.0)
    );
    // A wearer standing at x = 5, turned a quarter about y: its sides are along world z.
    let frame = Mat4::from_rotation_translation(
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        Vec3::new(5.0, 0.0, 0.0),
    );
    let p = Vec3::new(5.0, 1.0, 0.7);
    let m = mirror_x(p, frame);
    assert!(m.distance(Vec3::new(5.0, 1.0, -0.7)) < 1e-5, "{m}");
    assert!(mirror_x(m, frame).distance(p) < 1e-5, "twice is no change");
    let on_plane = Vec3::new(5.0, 1.0, 0.0);
    assert!(mirror_x(on_plane, frame).distance(on_plane) < 1e-5);
}

#[test]
fn painting_moves_values_under_the_brush_towards_its_value() {
    let (positions, indices) = strip(5);
    let near = neighbours(positions.len(), &indices).unwrap();
    let mut values = vec![0.25; positions.len()];
    let b = brush(BrushMode::Paint, 0.0, 1.5, BrushFalloff::Constant);
    let changed = dab(&mut values, &positions, &near, Vec3::ZERO, &b, 0.0).unwrap();
    // Within 1.5 of the origin: (0,0), (1,0), (0,1) and (1,1).
    assert_eq!(changed, 4, "{values:?}");
    for v in [0, 1, 5, 6] {
        assert_eq!(values[v], 0.0, "vertex {v}: {values:?}");
    }
    assert!(
        values[2] == 0.25 && values[7] == 0.25,
        "outside: {values:?}"
    );
    // A soft brush paints its value only at the centre, part way within.
    let mut soft = vec![0.25; positions.len()];
    let b = brush(BrushMode::Paint, 0.0, 2.0, BrushFalloff::Linear);
    dab(&mut soft, &positions, &near, Vec3::ZERO, &b, 0.0).unwrap();
    assert_eq!(soft[0], 0.0);
    assert!(close(soft[1], 0.125), "half way: {soft:?}");
}

#[test]
fn erasing_returns_values_to_the_maps_default() {
    let (positions, indices) = strip(3);
    let near = neighbours(positions.len(), &indices).unwrap();
    let mut values = vec![0.25; positions.len()];
    let b = brush(BrushMode::Erase, 0.9, 0.5, BrushFalloff::Constant);
    let changed = dab(
        &mut values,
        &positions,
        &near,
        Vec3::new(2.0, 0.0, 0.0),
        &b,
        0.01,
    )
    .unwrap();
    assert_eq!(changed, 1);
    assert_eq!(
        values[2], 0.01,
        "erased to the default, not the brush's value"
    );
}

#[test]
fn smoothing_averages_each_vertex_with_its_neighbours() {
    let (positions, indices) = strip(5);
    let near = neighbours(positions.len(), &indices).unwrap();
    let mut values = vec![0.0; positions.len()];
    values[2] = 1.0;
    let b = brush(BrushMode::Smooth, 0.0, 100.0, BrushFalloff::Constant);
    dab(&mut values, &positions, &near, Vec3::ZERO, &b, 0.0).unwrap();
    assert_eq!(values[2], 0.0, "the spike takes its neighbours' mean");
    for &v in &near[2] {
        let expected = 1.0 / near[v as usize].len() as f32;
        assert!(
            close(values[v as usize], expected),
            "neighbour {v}: {} != {expected} (from the values before the dab)",
            values[v as usize]
        );
    }
    assert_eq!(values[0], 0.0, "far from the spike, unchanged");
}

#[test]
fn a_mirrored_stroke_paints_both_sides() {
    let (mut positions, indices) = strip(5);
    for p in &mut positions {
        p.x -= 2.0; // x from -2 to 2
    }
    let near = neighbours(positions.len(), &indices).unwrap();
    let b = brush(BrushMode::Paint, 0.0, 0.5, BrushFalloff::Constant);
    let mut plain = vec![0.25; positions.len()];
    let at = [Vec3::new(2.0, 0.0, 0.0)];
    stroke(&mut plain, &positions, &near, &at, &b, 0.0, None).unwrap();
    assert_eq!((plain[4], plain[0]), (0.0, 0.25));
    let mut mirrored = vec![0.25; positions.len()];
    let changed = stroke(
        &mut mirrored,
        &positions,
        &near,
        &at,
        &b,
        0.0,
        Some(Mat4::IDENTITY),
    )
    .unwrap();
    assert_eq!((mirrored[4], mirrored[0]), (0.0, 0.0), "{mirrored:?}");
    assert_eq!(changed, 2);
}

#[test]
fn dabs_refuse_mismatched_inputs() {
    let (positions, indices) = strip(3);
    let near = neighbours(positions.len(), &indices).unwrap();
    let b = brush(BrushMode::Paint, 0.0, 1.0, BrushFalloff::Smooth);
    let mut short = vec![0.0; 2];
    assert!(dab(&mut short, &positions, &near, Vec3::ZERO, &b, 0.0).is_err());
    let bad = Brush { radius: 0.0, ..b };
    let mut values = vec![0.0; positions.len()];
    assert!(dab(&mut values, &positions, &near, Vec3::ZERO, &bad, 0.0).is_err());
    assert!(dab(&mut values, &positions, &near, Vec3::NAN, &b, 0.0).is_err());
}

#[test]
fn the_surface_under_a_ray_is_its_nearest_hit() {
    // Two quads, at z = 0 and z = 1.
    let positions = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ]
    .iter()
    .chain(&[
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ])
    .map(|p| Vec3::from_array(*p))
    .collect::<Vec<_>>();
    let indices = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
    let origin = Vec3::new(0.2, 0.3, 5.0);
    let h = hit(&positions, &indices, origin, Vec3::new(0.0, 0.0, -2.0)).expect("a hit");
    assert!(h.point.distance(Vec3::new(0.2, 0.3, 1.0)) < 1e-5, "{h:?}");
    assert!(close(h.distance, 4.0), "{h:?}");
    assert!(h.normal.distance(Vec3::Z) < 1e-5, "faces the ray: {h:?}");
    let from_below = hit(&positions, &indices, Vec3::new(0.2, 0.3, -1.0), Vec3::Z).unwrap();
    assert!(
        from_below.normal.distance(-Vec3::Z) < 1e-5,
        "{from_below:?}"
    );
    assert!(hit(&positions, &indices, Vec3::new(3.0, 3.0, 5.0), -Vec3::Z).is_none());
    assert!(hit(&positions, &indices, origin, Vec3::ZERO).is_none());
}
