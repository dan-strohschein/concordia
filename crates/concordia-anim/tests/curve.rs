//! Keyed scalar curves (M12 12.10a, R16): Hermite with `Auto` (clamped), `Flat` and `User`
//! tangents, holding outside the keys. Every expected value is hand-computed from the Hermite
//! basis h00 = 2s³ − 3s² + 1, h10 = s³ − 2s² + s, h01 = −2s³ + 3s², h11 = s³ − s².

use concordia_anim::curve::{Curve, CurveError, CurveKey, Hermite, Interp, Tangent};
use proptest::prelude::*;

const EPS: f32 = 1e-6;

fn key(x: f32, value: f32, interp: Interp, tangent: Tangent) -> CurveKey {
    CurveKey {
        x,
        value,
        interp,
        tangent,
    }
}

fn curve(keys: Vec<CurveKey>) -> Curve {
    Curve::new(keys).unwrap()
}

fn near(got: f32, want: f32) {
    assert!((got - want).abs() <= EPS, "got {got}, want {want}");
}

#[test]
fn hermite_basis_matches_its_polynomials() {
    let h = Hermite::at(0.5);
    assert_eq!((h.h00, h.h10, h.h01, h.h11), (0.5, 0.125, 0.5, -0.125));
    let h = Hermite::at(0.0);
    assert_eq!((h.h00, h.h10, h.h01, h.h11), (1.0, 0.0, 0.0, 0.0));
    // p0 = 1, m0 = 2, p1 = 3, m1 = 4 over a span of 2 at s = 0.5:
    // 0.5·1 + 2·0.125·2 + 0.5·3 + 2·(−0.125)·4 = 0.5 + 0.5 + 1.5 − 1 = 1.5.
    near(Hermite::at(0.5).blend(2.0, 1.0, 2.0, 3.0, 4.0), 1.5);
}

#[test]
fn curve_user_tangents_match_hand_computed_hermite() {
    use Interp::Cubic;
    use Tangent::User;
    // Unequal spacing (spans 1 and 3), as M13 13.1's points are.
    let c = curve(vec![
        key(0.0, 0.0, Cubic, User(0.0, 2.0)),
        key(1.0, 1.0, Cubic, User(1.0, 3.0)),
        key(4.0, 2.0, Cubic, User(-1.0, 0.0)),
    ]);
    // Span 1, s = 1/2, p0 0, m0 2 (key 0's out), p1 1, m1 1 (key 1's in):
    // 0.125·2 + 0.5·1 − 0.125·1 = 0.625.
    near(c.sample(0.5), 0.625);
    // Span 3, s = 1/2, p0 1, m0 3, p1 2, m1 −1: 0.5 + 3·0.125·3 + 1 + 3·0.125 = 3.0.
    near(c.sample(2.5), 3.0);
    // Span 3, s = 1/3: h = (20, 4, 7, −2)/27; 20/27 + 3·4/27·3 + 7/27·2 + 3·2/27 = 76/27.
    near(c.sample(2.0), 76.0 / 27.0);
    // Keys are hit exactly.
    assert_eq!(c.sample(1.0), 1.0);
    assert_eq!(c.sample(4.0), 2.0);
}

#[test]
fn curve_holds_outside_its_keys() {
    let c = curve(vec![
        key(1.0, 2.0, Interp::Cubic, Tangent::User(7.0, 7.0)),
        key(3.0, 5.0, Interp::Cubic, Tangent::User(-9.0, -9.0)),
    ]);
    for x in [-1e6, -10.0, 0.0, 0.999, 1.0] {
        assert_eq!(c.sample(x), 2.0, "before the first key ({x})");
    }
    for x in [3.0, 3.5, 1e6, f32::INFINITY] {
        assert_eq!(c.sample(x), 5.0, "after the last key ({x})");
    }
    assert_eq!(c.sample(f32::NEG_INFINITY), 2.0);
    assert_eq!(c.sample(f32::NAN), 2.0, "NaN holds the first key");
    let single = curve(vec![key(0.5, -4.0, Interp::Linear, Tangent::Auto)]);
    for x in [-1.0, 0.5, 2.0] {
        assert_eq!(single.sample(x), -4.0, "one key holds everywhere");
    }
}

#[test]
fn constant_linear_and_cubic_sample_to_reference_values() {
    use Interp::{Constant, Cubic, Linear};
    use Tangent::{Auto, Flat};
    // A key's interpolation shapes the segment after it.
    let c = curve(vec![
        key(0.0, 1.0, Constant, Auto),
        key(2.0, 3.0, Linear, Flat),
        key(4.0, 0.0, Cubic, Flat),
        key(6.0, 2.0, Cubic, Auto),
    ]);
    assert_eq!(c.sample(1.0), 1.0, "constant holds the key");
    assert_eq!(c.sample(1.999), 1.0);
    assert_eq!(c.sample(2.0), 3.0);
    near(c.sample(3.0), 1.5);
    near(c.sample(3.5), 0.75);
    // Flat out of key 2, Auto at the last key is flat; s = 1/4: h01 = 10/64, so 2·10/64.
    near(c.sample(4.5), 0.3125);
    near(c.sample(5.0), 1.0);

    // Auto, interior: the Catmull-Rom slope (p2 − p0)/(x2 − x0) = 3/3 = 1; ends are flat.
    // Span 1, s = 1/2: 0.5·1 − 0.125·1 = 0.375.
    let auto = curve(vec![
        key(0.0, 0.0, Cubic, Auto),
        key(1.0, 1.0, Cubic, Auto),
        key(3.0, 3.0, Cubic, Auto),
    ]);
    near(auto.sample(0.5), 0.375);
    // Auto, clamped: Catmull-Rom gives 10/1.1, limited to 3 × the smaller secant (0.1) = 0.3.
    // Span 1, s = 1/2: 0.5·0.1 − 0.125·0.3 = 0.0125.
    let clamped = curve(vec![
        key(0.0, 0.0, Cubic, Auto),
        key(1.0, 0.1, Cubic, Auto),
        key(1.1, 10.0, Cubic, Auto),
    ]);
    near(clamped.sample(0.5), 0.0125);
    // Auto at a local extremum is flat: span 1, s = 1/2: 0.5·0 + 0.5·1 = 0.5 both sides.
    let peak = curve(vec![
        key(0.0, 0.0, Cubic, Auto),
        key(1.0, 1.0, Cubic, Auto),
        key(2.0, 0.0, Cubic, Auto),
    ]);
    near(peak.sample(0.5), 0.5);
    near(peak.sample(1.5), 0.5);
    // Flat where Auto would not be (key 1 is no extremum; Auto's slope there is 1):
    // span 1, s = 1/2, slopes 0 and 0: 0.5·1 = 0.5.
    let flat = curve(vec![
        key(0.0, 0.0, Cubic, Auto),
        key(1.0, 1.0, Cubic, Flat),
        key(3.0, 3.0, Cubic, Auto),
    ]);
    near(flat.sample(0.5), 0.5);
}

#[test]
fn curves_reject_bad_keys() {
    let ok = |x| key(x, 0.0, Interp::Linear, Tangent::Auto);
    assert_eq!(Curve::new(vec![]), Err(CurveError::NoKeys));
    assert!(matches!(
        Curve::new(vec![ok(1.0), ok(1.0)]),
        Err(CurveError::NotIncreasing { index: 1, .. })
    ));
    assert!(matches!(
        Curve::new(vec![ok(f32::NAN)]),
        Err(CurveError::NotFinite { index: 0 })
    ));
    assert!(matches!(
        Curve::new(vec![key(0.0, f32::NAN, Interp::Linear, Tangent::Auto)]),
        Err(CurveError::NotFinite { index: 0 })
    ));
    let bad_slope = key(0.0, 0.0, Interp::Cubic, Tangent::User(f32::INFINITY, 0.0));
    assert!(matches!(
        Curve::new(vec![bad_slope]),
        Err(CurveError::NotFinite { index: 0 })
    ));
}

/// 2–8 cubic auto keys at increasing x (gaps 0.05–10), values from a small set so neighbours
/// are often equal.
fn auto_keys() -> impl Strategy<Value = Vec<CurveKey>> {
    prop::collection::vec((0.05f32..10.0, -3i32..=3), 2..8).prop_map(|steps| {
        let mut x = 0.0;
        steps
            .into_iter()
            .map(|(gap, v)| {
                x += gap;
                key(x, v as f32 * 0.5, Interp::Cubic, Tangent::Auto)
            })
            .collect()
    })
}

proptest! {
    #[test]
    fn cubic_auto_tangents_never_overshoot_between_equal_keys(keys in auto_keys()) {
        let c = curve(keys.clone());
        for w in keys.windows(2) {
            let (lo, hi) = (w[0].value.min(w[1].value), w[0].value.max(w[1].value));
            for i in 0..=32 {
                let x = w[0].x + (w[1].x - w[0].x) * i as f32 / 32.0;
                let v = c.sample(x);
                if lo == hi {
                    // Flat, up to the basis weights' rounding (h00 + h01 = 1 in exact arithmetic).
                    prop_assert!((v - lo).abs() <= 1e-6, "equal keys stay flat: {} at x = {}", v, x);
                } else {
                    prop_assert!(
                        v >= lo - 1e-5 && v <= hi + 1e-5,
                        "{} outside [{}, {}] at x = {}", v, lo, hi, x
                    );
                }
            }
        }
    }
}
