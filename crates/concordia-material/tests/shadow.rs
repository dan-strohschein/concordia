//! What a blended surface lets through to a shadow ray (M10 10.3, ADR-0221): its hue (its colour
//! over its brightest channel) × (1 − alpha), so grey and black surfaces pass 1 − alpha.

use concordia_core::math::Vec3;
use concordia_material::blended_transmittance;

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() <= 1e-6
}

#[test]
fn grey_and_black_surfaces_pass_one_minus_alpha() {
    for grey in [0.0, 0.1, 0.5, 1.0] {
        let got = blended_transmittance(Vec3::splat(grey), 0.3);
        assert!(close(got, Vec3::splat(0.7)), "grey {grey}: {got}");
    }
}

#[test]
fn coloured_surfaces_pass_their_hue() {
    let got = blended_transmittance(Vec3::new(0.9, 0.3, 0.1), 0.4);
    assert!(
        close(got, Vec3::new(0.6, 0.2, 0.6 / 9.0)),
        "red glass: {got}"
    );
    // Premultiplied colour (the covered program's) has the same hue.
    let premultiplied = blended_transmittance(Vec3::new(0.9, 0.3, 0.1) * 0.4, 0.4);
    assert!(close(got, premultiplied), "{got} vs {premultiplied}");
}

#[test]
fn alpha_is_clamped_to_coverage() {
    assert!(close(blended_transmittance(Vec3::ONE, 1.5), Vec3::ZERO));
    assert!(close(blended_transmittance(Vec3::ONE, -0.5), Vec3::ONE));
    assert!(close(
        blended_transmittance(Vec3::ONE, f32::NAN),
        Vec3::ZERO
    ));
}
