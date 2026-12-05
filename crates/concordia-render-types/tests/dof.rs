//! Depth of field's thin lens (M16 16.4): the focal length from the field of view and the sensor,
//! the circle of confusion against hand-worked thin-lens values, and the settings' validation.

use concordia_render_types::{Camera, DepthOfField, DofError, Sensor, ev100_from_camera};

/// The vertical field of view of a `focal` mm lens on a sensor `height` mm tall.
fn fov_for(focal: f32, height: f32) -> f32 {
    2.0 * (height / (2.0 * focal)).atan()
}

fn close(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps * b.abs().max(1.0)
}

/// A 50 mm lens on the default 36 × 24 mm sensor is a 26.99° vertical field of view, and back;
/// a taller sensor at the same field of view is a longer lens.
#[test]
fn focal_length_follows_fov_and_sensor() {
    let dof = DepthOfField::default();
    assert_eq!(
        dof.sensor,
        Sensor {
            width: 36.0,
            height: 24.0
        }
    );
    for focal in [18.0f32, 35.0, 50.0, 85.0, 200.0] {
        let lens = dof.lens(fov_for(focal, 24.0)).unwrap();
        assert!(
            close(lens.focal_length_mm(), focal, 1e-4),
            "{focal} mm: {}",
            lens.focal_length_mm()
        );
    }
    let fov = 26.991_f32.to_radians();
    assert!(close(dof.lens(fov).unwrap().focal_length_mm(), 50.0, 1e-3));
    let tall = DepthOfField {
        sensor: Sensor {
            width: 36.0,
            height: 48.0,
        },
        ..dof
    };
    assert!(close(
        tall.lens(fov).unwrap().focal_length_mm(),
        100.0,
        1e-3
    ));
    // The width never changes the focal length (fov_y pairs with the height).
    let wide = DepthOfField {
        sensor: Sensor {
            width: 70.0,
            height: 24.0,
        },
        ..dof
    };
    assert_eq!(
        wide.lens(fov).unwrap().focal_length_mm(),
        dof.lens(fov).unwrap().focal_length_mm()
    );
}

/// The thin lens by hand: 50 mm at f/2 focused at 2 m, a point at 4 m blurs into
/// 25 · 50 · 2000 / (4000 · 1950) = 0.32051 mm, at 1 m into −25 · 50 · 1000 / (1000 · 1950) =
/// −0.64103 mm, at the focus into 0, and at infinity into 25 · 50 / 1950 = 0.64103 mm. On a 24 mm
/// tall sensor imaged by 1080 rows that is 14.423 px, −28.846 px and 28.846 px; at 0.5 m it is
/// −86.54 px, clamped to twice the largest radius (0.01 × 1920).
#[test]
fn coc_matches_thin_lens_reference() {
    let dof = DepthOfField {
        enabled: true,
        aperture: 2.0,
        focus_distance: 2.0,
        max_coc: 0.01,
        ..DepthOfField::default()
    };
    let lens = dof.lens(fov_for(50.0, 24.0)).unwrap();
    let mm = [
        (4.0, 0.320_513),
        (1.0, -0.641_026),
        (0.5, -1.923_077),
        (2.0, 0.0),
        (1e9, 0.641_026),
    ];
    for (z, want) in mm {
        let got = lens.coc_mm(z);
        assert!((got - want).abs() <= 1e-4, "z {z}: {got} mm, want {want}");
    }
    let terms = lens.terms(1920, 1080).unwrap();
    assert!(close(terms.scale, 28.846, 1e-3), "{terms:?}");
    assert_eq!(terms.focus, 2.0);
    assert!(close(terms.max_radius, 0.01 * 1920.0, 1e-6), "{terms:?}");
    assert!(close(terms.diameter(4.0), 14.423, 1e-3));
    assert_eq!(terms.diameter(2.0), 0.0);
    assert!(close(terms.diameter(1.0), -28.846, 1e-3));
    // 86.54 px wide in front, clamped to twice the largest radius (19.2 px).
    assert!(close(terms.diameter(0.5), -38.4, 1e-4));
    // Monotonic in depth, near negative and far positive, never past the clamp.
    let mut last = f32::NEG_INFINITY;
    for i in 1..400 {
        let z = i as f32 * 0.05;
        let d = terms.diameter(z);
        assert!(d >= last, "monotonic at {z}");
        assert!(d.abs() <= 2.0 * terms.max_radius + 1e-4);
        assert_eq!(d < 0.0, z < 2.0 - 1e-6, "sign at {z}");
        last = d;
    }
    // The pixel form is the millimetre form scaled by rows / sensor height.
    for z in [1.5f32, 2.5, 3.0, 10.0, 100.0] {
        assert!(close(
            terms.diameter(z),
            lens.coc_mm(z) / 24.0 * 1080.0,
            1e-4
        ));
    }
    assert_eq!(lens.coc_mm(0.0), 0.0, "no depth, no blur");
    assert!(lens.terms(0, 10).is_err());
}

/// A stop more aperture (a smaller f-number) is a wider circle; aperture never touches exposure.
#[test]
fn aperture_widens_the_circle_but_not_the_exposure() {
    let fov = fov_for(50.0, 24.0);
    let at = |aperture| {
        let dof = DepthOfField {
            aperture,
            focus_distance: 3.0,
            ..DepthOfField::default()
        };
        dof.lens(fov).unwrap().coc_mm(10.0)
    };
    assert!(at(4.0) > 0.0, "a far point blurs");
    assert!(close(at(2.0), 2.0 * at(4.0), 1e-5));
    let camera = Camera::default();
    let open = Camera {
        depth_of_field: DepthOfField {
            enabled: true,
            aperture: 1.4,
            ..DepthOfField::default()
        },
        ..camera.clone()
    };
    assert_eq!(camera.exposure(), open.exposure());
}

/// Each bad setting is refused with an error naming its field: by `validate`, by `lens`, and by
/// the reflected schema an agent's `component.set` goes through.
#[test]
fn bad_dof_settings_are_errors_naming_the_field() {
    let good = DepthOfField::default();
    good.validate().unwrap();
    let cases: [(&str, DepthOfField); 9] = [
        (
            "aperture",
            DepthOfField {
                aperture: 0.0,
                ..good
            },
        ),
        (
            "aperture",
            DepthOfField {
                aperture: f32::NAN,
                ..good
            },
        ),
        (
            "focus_distance",
            DepthOfField {
                focus_distance: -1.0,
                ..good
            },
        ),
        (
            "focus_distance",
            DepthOfField {
                focus_distance: f32::INFINITY,
                ..good
            },
        ),
        (
            "sensor.width",
            DepthOfField {
                sensor: Sensor {
                    width: 0.0,
                    height: 24.0,
                },
                ..good
            },
        ),
        (
            "sensor.height",
            DepthOfField {
                sensor: Sensor {
                    width: 36.0,
                    height: 500.0,
                },
                ..good
            },
        ),
        (
            "max_coc",
            DepthOfField {
                max_coc: 0.0,
                ..good
            },
        ),
        (
            "max_coc",
            DepthOfField {
                max_coc: 0.5,
                ..good
            },
        ),
        (
            "max_coc",
            DepthOfField {
                max_coc: f32::NAN,
                ..good
            },
        ),
    ];
    for (field, dof) in cases {
        let err = dof.validate().expect_err(field);
        let text = err.to_string();
        assert!(
            text.contains(&format!("depth_of_field.{field}")),
            "{field}: {text}"
        );
        assert!(
            matches!(err, DofError::OutOfRange { .. }),
            "{field}: {err:?}"
        );
        // Compared as text: an error carrying NaN never equals itself.
        let by_lens = dof.lens(1.0).expect_err(field);
        assert_eq!(by_lens.to_string(), text, "lens validates too");
    }
    // A focus inside the focal length can't be focused.
    let close_focus = DepthOfField {
        focus_distance: 0.02,
        ..good
    };
    let err = close_focus.lens(fov_for(50.0, 24.0)).unwrap_err();
    assert!(
        err.to_string().contains("depth_of_field.focus_distance"),
        "{err}"
    );
    for fov in [0.0, -1.0, std::f32::consts::PI, f32::NAN] {
        assert!(
            matches!(good.lens(fov), Err(DofError::FieldOfView(_))),
            "{fov}"
        );
    }
    // The reflected schema refuses the same values with the field's path.
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_render_types::register_components(&mut registry).unwrap();
    let name = registry
        .get::<Camera>()
        .expect("Camera is registered")
        .info()
        .name;
    for (pointer, value) in [
        ("aperture", serde_json::json!({ "aperture": 0.1 })),
        (
            "focus_distance",
            serde_json::json!({ "focus_distance": 0.0 }),
        ),
        ("max_coc", serde_json::json!({ "max_coc": 0.9 })),
        (
            "sensor/height",
            serde_json::json!({ "sensor": { "height": 0.5 } }),
        ),
    ] {
        let json = serde_json::json!({ "depth_of_field": value });
        let err = match registry.from_json(name, json) {
            Ok(_) => panic!("{pointer} accepted"),
            Err(e) => e,
        };
        assert_eq!(err.path(), format!("/depth_of_field/{pointer}"), "{err}");
    }
    let json = serde_json::json!({ "depth_of_field": { "enabled": true, "aperture": 2.8 } });
    assert!(
        registry.from_json(name, json).is_ok(),
        "a partial setting fills its defaults"
    );
}

/// The physical exposure helper importers use: f/1, 1 s, ISO 100 is EV100 0; f/16 at 1/100 s
/// and ISO 100 is the sunny-16 rule's 14.64; each doubling of ISO is a stop down.
#[test]
fn ev100_from_camera_matches_lagarde() {
    assert!((ev100_from_camera(1.0, 1.0, 100.0).unwrap()).abs() < 1e-6);
    let sunny = ev100_from_camera(16.0, 0.01, 100.0).unwrap();
    assert!((sunny - 14.644).abs() < 1e-3, "{sunny}");
    let faster = ev100_from_camera(16.0, 0.01, 200.0).unwrap();
    assert!((sunny - faster - 1.0).abs() < 1e-5);
    for (field, (n, t, s)) in [
        ("aperture", (0.0, 0.01, 100.0)),
        ("shutter", (2.0, -1.0, 100.0)),
        ("iso", (2.0, 0.01, f32::NAN)),
    ] {
        let err = ev100_from_camera(n, t, s).unwrap_err().to_string();
        assert!(err.contains(field), "{field}: {err}");
    }
}

/// A focus exactly at the focal length is refused (the circle there is infinite: `s − f = 0`),
/// found at a field of view whose focal length survives the metre round trip exactly.
#[test]
fn focus_at_the_focal_length_is_an_error() {
    let good = DepthOfField::default();
    let exact = (0..4000)
        .map(|i| fov_for(20.0 + i as f32 * 0.01, 24.0))
        .find_map(|fov| {
            let focal = good.lens(fov).ok()?.focal_length_mm();
            let focus = focal / 1000.0;
            (focus * 1000.0 == focal).then_some((fov, focus))
        })
        .expect("a focal length that round-trips through metres");
    let at = DepthOfField {
        focus_distance: exact.1,
        ..good
    };
    let err = at.lens(exact.0).unwrap_err();
    assert!(matches!(err, DofError::FocusInsideLens { .. }), "{err:?}");
}

/// A depth that isn't positive (none, behind the eye, NaN) has no circle, before and after the
/// clamp.
#[test]
fn coc_of_no_depth_is_zero() {
    let dof = DepthOfField {
        aperture: 2.0,
        focus_distance: 2.0,
        ..DepthOfField::default()
    };
    let lens = dof.lens(fov_for(50.0, 24.0)).unwrap();
    let terms = lens.terms(1920, 1080).unwrap();
    for z in [0.0f32, -0.0, -1.0, f32::NAN] {
        assert_eq!(terms.diameter(z), 0.0, "diameter at {z}");
        assert_eq!(lens.coc_mm(z), 0.0, "coc_mm at {z}");
    }
}
