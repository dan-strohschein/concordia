//! A fog volume's density is extinction per metre (M21 21.124): a white unlit plane 5 m ahead
//! seen through a uniform box 1 or 2 m deep, with no light to scatter, dims by Beer–Lambert's
//! exp(−density × depth), at the froxel grid a Godot scene imports with (64 m, 64 slices, whose
//! slices near the box are about 0.4 m deep), and lies between that and Godot 4.6's measured
//! transmittance (the Mac's round 4B). Skips without a GPU unless CONCORDIA_REQUIRE_GPU=1.
//! Screenshots (`CONCORDIA_SCREENSHOTS=1`) go to `target/m21/21.124/`.

mod common;

use std::f32::consts::FRAC_PI_2;

use common::{Scene, linear_pixel, renderer, screenshot, unlit};
use concordia_core::math::{Quat, Vec3};
use concordia_render::fog::FogSettings;
use concordia_render::{Camera, FogShape, FogVolumeComponent, Msaa, Projection, Renderer, Tonemap};

const STEP: &str = "21.124";
const W: u32 = 64;
const H: u32 = 48;
/// The plane's distance from the camera, in metres.
const PLANE: f32 = 5.0;
/// The box's centre, halfway to the plane.
const BOX_AT: f32 = 2.5;
/// The plane's linear value (below 1, so the unfogged pixel isn't clamped).
const WHITE: f32 = 0.9;

/// (density, depth in metres, Godot 4.6.3's measured transmittance).
const CASES: [(f32, f32, f32); 4] = [
    (0.5, 1.0, 0.6533),
    (1.0, 1.0, 0.4250),
    (2.0, 1.0, 0.1805),
    (1.0, 2.0, 0.1780),
];

/// The engine's own margin on the exact transmittance: 8-bit sRGB output steps about 2.4% at
/// the darkest case (linear 0.12), so ±1.2% rounding on each of the two pixels compared; the
/// froxel column's centre ray against the pixel's own (both within a degree of the view axis,
/// under 0.02% of the path). Nothing is left for the froxels' depth slicing: it must be exact
/// along the ray.
const ENGINE_MARGIN: f32 = 0.03;
/// Godot's side of the bracket: the measurement's own 8-bit rounding (about 1%) and a little.
const GODOT_MARGIN: f32 = 0.02;

/// Exposure 1, linear tone mapping: pixels are radiance.
fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 0.8,
            near: 0.05,
            far: 100.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// The renderer at a Godot scene's default volumetric fog: 64 m reach, 64 slices.
fn godot_grid() -> Option<Renderer> {
    let mut r = renderer()?;
    r.set_fog(FogSettings {
        enabled: true,
        grid: [160, 90, 64],
        max_distance: 64.0,
    })
    .unwrap();
    Some(r)
}

/// The plane at `PLANE` (camera at the origin looking down −Z) behind a 4 × 4 × `depth` box of
/// white fog, `density` per metre, black emission, edge fade `edge_fade`; no box for `None`.
fn scene(volume: Option<(f32, f32)>, edge_fade: f32) -> Scene {
    let mut s = Scene::new();
    let white = s.material("plane", unlit([WHITE, WHITE, WHITE, 1.0]));
    s.mesh(
        "plane",
        white,
        Vec3::new(0.0, 0.0, -PLANE),
        Quat::from_rotation_x(FRAC_PI_2),
        Vec3::splat(20.0),
    );
    if let Some((density, depth)) = volume {
        let fog = s.material(
            "fog",
            concordia_assets::read_material(
                r#"(nodes: { "m": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }, root: "m",
                    domain: Fog)"#,
            )
            .unwrap(),
        );
        let id = s.entity(Vec3::new(0.0, 0.0, -BOX_AT), Quat::IDENTITY, Vec3::ONE);
        let component = FogVolumeComponent {
            material: fog,
            shape: FogShape::Box,
            size: [4.0, 4.0, depth],
            density,
            edge_fade,
        };
        s.world.insert(id, component).unwrap();
    }
    s.camera(Vec3::ZERO, Vec3::NEG_Z, camera());
    s
}

/// The centre pixel's transmittance through each case's box, against the unfogged plane.
fn transmittances(r: &mut Renderer, edge_fade: f32, name: &str) -> Vec<f32> {
    let centre = |r: &mut Renderer, volume, tag: &str| {
        let image = scene(volume, edge_fade).render(r, W, H);
        screenshot(STEP, &format!("{name}_{tag}"), &image);
        linear_pixel(&image, W / 2, H / 2)[1]
    };
    let clear = centre(r, None, "clear");
    assert!((clear - WHITE).abs() < 0.01, "the unfogged plane: {clear}");
    CASES
        .iter()
        .map(|&(density, depth, _)| {
            centre(r, Some((density, depth)), &format!("{density}_{depth}")) / clear
        })
        .collect()
}

#[test]
fn a_fog_volumes_density_is_beer_lambert_extinction_per_metre() {
    let Some(mut r) = godot_grid() else { return };
    let got = transmittances(&mut r, 0.0, "exact");
    let off: Vec<String> = CASES
        .iter()
        .zip(&got)
        .filter_map(|(&(density, depth, _), t)| {
            let want = (-density * depth).exp();
            eprintln!("density {density}, depth {depth} m: {t:.4} (Beer–Lambert {want:.4})");
            ((t / want - 1.0).abs() >= ENGINE_MARGIN).then(|| {
                format!("density {density}, depth {depth} m: {t}, exp(−density × depth) {want}")
            })
        })
        .collect();
    assert!(
        off.is_empty(),
        "beyond {ENGINE_MARGIN} of Beer–Lambert: {off:#?}"
    );
}

#[test]
fn a_fog_volume_is_between_beer_lambert_and_godots_measurement() {
    let Some(mut r) = godot_grid() else { return };
    // Godot's FogMaterial default edge fade, as measured.
    let got = transmittances(&mut r, 0.1, "godot");
    let off: Vec<String> = CASES
        .iter()
        .zip(&got)
        .filter_map(|(&(density, depth, godot), t)| {
            let exact = (-density * depth).exp();
            let (lo, hi) = (exact * (1.0 - ENGINE_MARGIN), godot * (1.0 + GODOT_MARGIN));
            eprintln!("density {density}, depth {depth} m: {t:.4} in [{lo:.4}, {hi:.4}]");
            (!(lo..=hi).contains(t)).then(|| {
                format!(
                    "density {density}, depth {depth} m: {t}, Beer–Lambert {exact}, Godot {godot}"
                )
            })
        })
        .collect();
    assert!(off.is_empty(), "outside Beer–Lambert..Godot: {off:#?}");
}
