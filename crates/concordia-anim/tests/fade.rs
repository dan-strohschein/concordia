//! Fade shapes (ADR-0282 point 4, M13 13.1b): Unreal's `EAlphaBlendOption` shapes as the standard
//! easing closed forms, and custom curves evaluated on 0..1 with their output clamped to 0..1.
//! Every expected value is hand-computed from the closed forms in ADR-0282.

use concordia_anim::BoundFade;
use concordia_assets::{CurvePoint, FadeCurve};

const EPS: f32 = 1e-6;
const XS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

#[test]
fn fade_shapes_match_their_closed_forms() {
    let cases: [(FadeCurve, [f32; 5]); 15] = [
        (FadeCurve::Linear, [0.0, 0.25, 0.5, 0.75, 1.0]),
        // HermiteCubic, and `Smooth` (its name before ADR-0282): x²(3 − 2x).
        (FadeCurve::Smooth, [0.0, 0.156_25, 0.5, 0.843_75, 1.0]),
        (FadeCurve::HermiteCubic, [0.0, 0.156_25, 0.5, 0.843_75, 1.0]),
        // Cubic (cubic in): x³.
        (FadeCurve::Cubic, [0.0, 0.015_625, 0.125, 0.421_875, 1.0]),
        // Sinusoidal: (1 − cos πx) / 2.
        (
            FadeCurve::Sinusoidal,
            [0.0, 0.146_446_6, 0.5, 0.853_553_4, 1.0],
        ),
        // In-out powers: 2^(p−1)·x^p below ½, 1 − (2 − 2x)^p / 2 above.
        (FadeCurve::QuadraticInOut, [0.0, 0.125, 0.5, 0.875, 1.0]),
        (FadeCurve::CubicInOut, [0.0, 0.0625, 0.5, 0.9375, 1.0]),
        (FadeCurve::QuarticInOut, [0.0, 0.031_25, 0.5, 0.968_75, 1.0]),
        (
            FadeCurve::QuinticInOut,
            [0.0, 0.015_625, 0.5, 0.984_375, 1.0],
        ),
        // Circular in: 1 − √(1 − x²); out: √(1 − (x − 1)²); in-out: the halves of each.
        (
            FadeCurve::CircularIn,
            [0.0, 0.031_754_2, 0.133_974_6, 0.338_562_2, 1.0],
        ),
        (
            FadeCurve::CircularOut,
            [0.0, 0.661_437_8, 0.866_025_4, 0.968_245_8, 1.0],
        ),
        (
            FadeCurve::CircularInOut,
            [0.0, 0.066_987_3, 0.5, 0.933_012_7, 1.0],
        ),
        // Exp in: 2^(10x − 10) (0 at 0); out: 1 − 2^(−10x) (1 at 1); in-out: the halves.
        (
            FadeCurve::ExpIn,
            [0.0, 0.005_524_3, 0.031_25, 0.176_776_7, 1.0],
        ),
        (
            FadeCurve::ExpOut,
            [0.0, 0.823_223_3, 0.968_75, 0.994_475_7, 1.0],
        ),
        (FadeCurve::ExpInOut, [0.0, 0.015_625, 0.5, 0.984_375, 1.0]),
    ];
    for (curve, want) in cases {
        let fade = BoundFade::bind(&curve).unwrap();
        for (x, w) in XS.iter().zip(want) {
            let got = fade.weight(*x);
            assert!((got - w).abs() < EPS, "{curve:?} at {x}: {got} != {w}");
        }
        // The ends are exact (ExpIn's 2^(10x − 10) alone would be 0.000977 at 0).
        assert_eq!(fade.weight(0.0), 0.0, "{curve:?} at 0");
        assert_eq!(fade.weight(1.0), 1.0, "{curve:?} at 1");
        // Progress outside 0..1 is held at the ends.
        assert_eq!(fade.weight(-0.5), 0.0, "{curve:?} before 0");
        assert_eq!(fade.weight(1.5), 1.0, "{curve:?} after 1");
    }
}

#[test]
fn custom_curve_output_is_clamped() {
    // (0, 0) leaving at slope −4, up to (0.5, 1.3), down to (1, 1): it dips below 0 near the start
    // and overshoots 1 in the middle.
    let points = vec![
        CurvePoint {
            x: 0.0,
            y: 0.0,
            left: 0.0,
            right: -4.0,
        },
        CurvePoint {
            x: 0.5,
            y: 1.3,
            left: 0.0,
            right: 0.0,
        },
        CurvePoint {
            x: 1.0,
            y: 1.0,
            left: 0.0,
            right: 0.0,
        },
    ];
    let fade = BoundFade::bind(&FadeCurve::Curve(points)).unwrap();
    // At x = 0.05 (s = 0.1 of the first span): 0.028·1.3 + 0.081·(−4·0.5) = −0.1256 → 0.
    assert_eq!(fade.weight(0.05), 0.0);
    // At x = 0.25 (s = ½): ½·1.3 + ⅛·(−2) = 0.4, inside 0..1 and kept.
    assert!((fade.weight(0.25) - 0.4).abs() < EPS);
    // 1.3 at x = 0.5 and above 1 after it → 1.
    assert_eq!(fade.weight(0.5), 1.0);
    assert_eq!(fade.weight(0.75), 1.0);
    // The curve is read on 0..1: progress past either end holds that end.
    assert_eq!(fade.weight(-1.0), 0.0);
    assert_eq!(fade.weight(2.0), 1.0);
}

#[test]
fn a_bad_custom_curve_does_not_bind() {
    let backwards = vec![
        CurvePoint {
            x: 0.5,
            y: 0.0,
            left: 0.0,
            right: 0.0,
        },
        CurvePoint {
            x: 0.25,
            y: 1.0,
            left: 0.0,
            right: 0.0,
        },
    ];
    assert!(BoundFade::bind(&FadeCurve::Curve(backwards)).is_err());
}
