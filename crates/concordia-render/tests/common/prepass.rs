//! Comparing the camera prepass's normals and roughness (M9 9.0b4) with the forward pass's views.

use concordia_render::{Image, PrepassImage};

/// An sRGB-encoded byte as linear.
fn linear(byte: u8) -> f32 {
    let s = f32::from(byte) / 255.0;
    match s <= 0.04045 {
        true => s / 12.92,
        false => ((s + 0.055) / 1.055).powf(2.4),
    }
}

/// Linear `v` as the sRGB byte the output stores.
fn srgb_byte(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = match v <= 0.003_130_8 {
        true => v * 12.92,
        false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
    };
    (s * 255.0).round() as u8
}

/// The normal the `normals` view shows at pixel `i` (`n * 0.5 + 0.5`, sRGB-encoded).
fn view_normal(view: &Image, i: usize) -> [f32; 3] {
    let px = &view.rgba[i * 4..i * 4 + 3];
    [0, 1, 2].map(|c| linear(px[c]) * 2.0 - 1.0)
}

fn angle_deg(a: [f32; 3], b: [f32; 3]) -> f32 {
    let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (len(a) * len(b));
    dot.clamp(-1.0, 1.0).acos().to_degrees()
}

/// The prepass's normals are within `degrees` of the `normals` view on `share` of the covered
/// pixels (some covered at all).
pub fn assert_normals_match(prepass: &PrepassImage, view: &Image, degrees: f32, share: f32) {
    assert_eq!((prepass.width, prepass.height), (view.width, view.height));
    let covered: Vec<usize> = (0..prepass.covered.len())
        .filter(|&i| prepass.covered[i])
        .collect();
    assert!(covered.len() > 100, "the prepass covers the model");
    let close = covered
        .iter()
        .filter(|&&i| angle_deg(prepass.normals[i], view_normal(view, i)) <= degrees)
        .count();
    let got = close as f32 / covered.len() as f32;
    assert!(
        got >= share,
        "{close} of {} covered pixels within {degrees}°",
        covered.len()
    );
}

/// The prepass's roughness is the `roughness_metallic` view's green channel within one step on
/// `share` of the covered pixels.
pub fn assert_roughness_matches(prepass: &PrepassImage, view: &Image, share: f32) {
    let covered: Vec<usize> = (0..prepass.covered.len())
        .filter(|&i| prepass.covered[i])
        .collect();
    assert!(covered.len() > 100, "the prepass covers the scene");
    let close = covered
        .iter()
        .filter(|&&i| srgb_byte(prepass.roughness[i]).abs_diff(view.rgba[i * 4 + 1]) <= 1)
        .count();
    let got = close as f32 / covered.len() as f32;
    assert!(
        got >= share,
        "{close} of {} covered pixels within 1/255",
        covered.len()
    );
}
