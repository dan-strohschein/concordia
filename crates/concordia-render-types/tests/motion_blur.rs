//! Motion blur's settings and the CPU reference of its tile passes (M16 16.5): validation, the
//! shutter, tile max and neighbour max. The GPU is held to this reference in `concordia-render`.

use std::num::NonZeroU32;

use concordia_render_types::motion_blur::{
    BlurTerms, TILE, VectorField, clamp_length, internal_pixel, neighbour_max, tile_count,
    tile_max, velocity,
};
use concordia_render_types::{Camera, MotionBlur, MotionBlurError};

fn nz(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}

fn on(amount: f32) -> MotionBlur {
    MotionBlur {
        amount,
        ..MotionBlur::default()
    }
}

/// A field of `w` × `h` from `f(x, y)`.
fn field(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 2]) -> VectorField {
    let values = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| f(x, y))
        .collect();
    VectorField::new(nz(w), nz(h), values).unwrap()
}

/// Terms with a shutter of 1 (radius = half the motion) and the given longest radius.
fn terms(max_radius: f32) -> BlurTerms {
    BlurTerms {
        half_shutter: 0.5,
        max_radius,
    }
}

#[test]
fn motion_blur_is_off_by_default() {
    let d = MotionBlur::default();
    assert_eq!((d.amount, d.max, d.target_fps), (0.0, 0.05, None));
    assert!(!d.is_on());
    assert!(on(0.5).is_on());
    assert!(
        !MotionBlur {
            max: 0.0,
            ..on(0.5)
        }
        .is_on(),
        "no room to blur is off"
    );
    assert_eq!(Camera::default().motion_blur, d);
    let old: Camera = serde_json::from_str(r#"{"exposure_ev100": 12.0}"#).unwrap();
    assert_eq!(old.motion_blur, d, "cameras saved before 16.5 read as off");
}

#[test]
fn bad_motion_blur_settings_are_errors_naming_the_field() {
    assert_eq!(MotionBlur::default().validate(), Ok(()));
    let fps = |f| MotionBlur {
        target_fps: Some(f),
        ..on(0.5)
    };
    let max = |m| MotionBlur { max: m, ..on(0.5) };
    let bad = [
        ("amount", on(-0.1)),
        ("amount", on(1.5)),
        ("amount", on(f32::NAN)),
        ("max", max(-0.01)),
        ("max", max(1.01)),
        ("max", max(f32::INFINITY)),
        ("target_fps", fps(0.0)),
        ("target_fps", fps(-30.0)),
        ("target_fps", fps(1000.5)),
        ("target_fps", fps(f32::NAN)),
    ];
    for (field, settings) in bad {
        let err = settings.validate().unwrap_err();
        assert!(
            matches!(err, MotionBlurError::OutOfRange { field: f, .. } if f == field),
            "{settings:?}: {err}"
        );
        assert!(err.to_string().contains(field), "{err}");
        assert!(settings.terms(nz(64), 1.0 / 60.0).is_err(), "{settings:?}");
    }
    for good in [on(1.0), on(0.0), max(1.0), max(0.0), fps(1.0), fps(1000.0)] {
        assert_eq!(good.validate(), Ok(()), "{good:?}: bounds are inclusive");
    }
}

/// The shutter is `amount` of the real frame, or with a target frame rate `amount` of the
/// target's frame: half the frame rate doubles it.
#[test]
fn shutter_follows_the_target_frame_rate() {
    let s = on(0.5);
    assert_eq!(s.shutter(1.0 / 60.0), Ok(0.5));
    assert_eq!(s.shutter(1.0 / 144.0), Ok(0.5));
    let at = |fps: f32, frame: f32| {
        MotionBlur {
            target_fps: Some(fps),
            ..s
        }
        .shutter(frame)
        .unwrap()
    };
    assert!((at(30.0, 1.0 / 60.0) - 1.0).abs() < 1e-6);
    assert!((at(120.0, 1.0 / 60.0) - 0.25).abs() < 1e-6);
    assert!((at(60.0, 1.0 / 60.0) - 0.5).abs() < 1e-6);
    for frame in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(
            matches!(s.shutter(frame), Err(MotionBlurError::FrameSeconds(_))),
            "{frame}"
        );
    }
}

/// Half the shutter turns motion into a radius; the longest radius is half `max` of the width,
/// and the reach covers it in tiles.
#[test]
fn terms_give_half_the_shutter_and_the_longest_radius() {
    let t = MotionBlur {
        max: 0.1,
        ..on(0.5)
    }
    .terms(nz(200), 1.0 / 60.0)
    .unwrap();
    assert_eq!(t, terms(10.0).with_half_shutter(0.25));
    assert_eq!(t.reach(), 1);
    let hd = on(0.5).terms(nz(1920), 1.0 / 60.0).unwrap();
    assert!((hd.max_radius - 48.0).abs() < 1e-4);
    assert_eq!(hd.reach(), 3);
    assert_eq!(terms(TILE as f32).reach(), 1);
    assert_eq!(terms(TILE as f32 + 0.5).reach(), 2);
    assert_eq!(terms(0.0).reach(), 1);
}

trait WithHalfShutter {
    fn with_half_shutter(self, h: f32) -> Self;
}

impl WithHalfShutter for BlurTerms {
    fn with_half_shutter(self, half_shutter: f32) -> Self {
        Self {
            half_shutter,
            ..self
        }
    }
}

#[test]
fn velocity_is_motion_times_half_the_shutter_in_output_pixels() {
    let out = [nz(200), nz(100)];
    let v = velocity([0.1, -0.05], out, &terms(1e9).with_half_shutter(0.25));
    assert!(
        (v[0] - 5.0).abs() < 1e-5 && (v[1] + 1.25).abs() < 1e-5,
        "{v:?}"
    );
    assert_eq!(clamp_length([3.0, 4.0], 10.0), [3.0, 4.0]);
    let c = clamp_length([30.0, 40.0], 10.0);
    assert!(
        (c[0] - 6.0).abs() < 1e-5 && (c[1] - 8.0).abs() < 1e-5,
        "{c:?}"
    );
}

#[test]
fn internal_pixels_scale_with_the_output() {
    let (out, same, half) = ([nz(40), nz(20)], [nz(40), nz(20)], [nz(20), nz(10)]);
    assert_eq!(internal_pixel([0, 0], out, same), [0, 0]);
    assert_eq!(internal_pixel([39, 19], out, same), [39, 19]);
    assert_eq!(internal_pixel([3, 5], out, half), [1, 2]);
    assert_eq!(internal_pixel([39, 19], out, half), [19, 9]);
}

/// Each tile keeps its longest vector, partial tiles at the edges included; on a tie the first in
/// row order wins.
#[test]
fn tile_max_keeps_each_tiles_longest_velocity() {
    let (w, h) = (TILE * 2 + 5, TILE + 3);
    let out = [nz(w), nz(h)];
    assert_eq!(tile_count(out), [3, 2]);
    // UV units: x · w pixels; with a shutter of 1 the radius is half of it.
    let px = |x: f32, y: f32| [x / w as f32, y / h as f32];
    let motion = field(w, h, |x, y| match (x, y) {
        (3, 4) => px(4.0, 0.0),
        (7, 9) => px(0.0, -6.0),
        (25, 1) => px(-2.0, 0.0),
        (30, 2) => px(0.0, 2.0),
        (42, 21) => px(10.0, 10.0),
        (1, 22) => px(3.0, 0.0),
        _ => [0.0, 0.0],
    });
    let tiles = tile_max(&motion, out, &terms(1.0));
    assert_eq!((tiles.width(), tiles.height()), (3, 2));
    let close = |got: [f32; 2], want: [f32; 2]| {
        assert!(
            (got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4,
            "{got:?} != {want:?}"
        );
    };
    close(tiles.at(0, 0), [0.0, -3.0]);
    close(tiles.at(1, 0), [-1.0, 0.0]);
    close(tiles.at(2, 0), [0.0, 0.0]);
    close(tiles.at(0, 1), [1.5, 0.0]);
    close(tiles.at(1, 1), [0.0, 0.0]);
    close(tiles.at(2, 1), [5.0, 5.0]);
}

/// With the internal size half the output, each output pixel reads the internal pixel it covers.
#[test]
fn tile_max_reads_internal_pixels_for_an_upscaled_output() {
    let out = [nz(TILE * 2), nz(TILE)];
    let motion = field(TILE, TILE / 2, |x, y| match (x, y) {
        (12, 3) => [0.25, 0.0],
        _ => [0.0, 0.0],
    });
    let tiles = tile_max(&motion, out, &terms(1.0));
    assert_eq!(tiles.at(0, 0), [0.0, 0.0]);
    let v = tiles.at(1, 0);
    assert!((v[0] - 5.0).abs() < 1e-4 && v[1] == 0.0, "{v:?}");
}

/// The neighbour max spreads each tile's longest vector to the tiles within reach, clamped to the
/// longest radius; farther tiles don't see it.
#[test]
fn neighbour_max_spreads_the_longest_tile_within_reach_and_clamps() {
    let tiles = field(6, 4, |x, y| match (x, y) {
        (1, 1) => [3.0, 0.0],
        (4, 2) => [0.0, -30.0],
        _ => [0.5, 0.0],
    });
    let near = neighbour_max(&tiles, &terms(10.0));
    assert_eq!(near.at(0, 0), [3.0, 0.0]);
    assert_eq!(near.at(2, 2), [3.0, 0.0]);
    assert_eq!(near.at(3, 3), [0.0, -10.0], "clamped to the longest radius");
    assert_eq!(near.at(5, 0), [0.5, 0.0], "nothing longer within reach");
    assert_eq!(near.at(0, 2), [3.0, 0.0]);
    assert_eq!(near.at(0, 3), [0.5, 0.0], "(1, 1) is two rows away");
    // A reach of two tiles carries the long vector farther.
    let far = neighbour_max(&tiles, &terms(TILE as f32 * 1.5));
    assert_eq!(far.at(2, 0), [0.0, -30.0]);
    assert_eq!(far.at(1, 3), [3.0, 0.0], "(4, 2) is three tiles away");
}

#[test]
fn field_refuses_values_that_dont_fill_it() {
    let err = VectorField::new(nz(3), nz(2), vec![[0.0; 2]; 5]).unwrap_err();
    assert_eq!(
        err,
        MotionBlurError::FieldSize {
            width: 3,
            height: 2,
            expected: 6,
            got: 5
        }
    );
}
