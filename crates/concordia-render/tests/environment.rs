//! Image-based lighting and the skybox on the GPU (M1 phase 1.6). Skips without a GPU unless
//! CONCORDIA_REQUIRE_GPU=1.

mod common;

use common::{M1, Scene, golden, pixel, renderer};
use concordia_assets::{AssetRef, ImageSettings};
use concordia_core::math::{Quat, Vec3};
use concordia_render::shadow::CascadeSettings;
use concordia_render::{
    Camera, DirectionalLight, Environment, Msaa, RenderError, RenderRequest, RenderWorld,
};

fn sky(s: &mut Scene) -> AssetRef {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/hdri/kloofendal_48d_partly_cloudy_puresky_512.hdr"
    ))
    .unwrap();
    let texture = concordia_assets::decode_image(&bytes, &ImageSettings::default()).unwrap();
    s.assets.insert_texture("sky", texture)
}

fn environment(s: &mut Scene, skybox: bool) {
    let map = sky(s);
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(
            id,
            Environment {
                map,
                intensity: 1.0,
                skybox,
                material: None,
                background: None,
                ambient: Default::default(),
            },
        )
        .unwrap();
}

#[test]
fn pbr_spheres_with_ibl_golden() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    environment(&mut s, true);
    for (i, (metallic, roughness)) in [
        (0.0, 0.1),
        (0.0, 0.5),
        (0.0, 1.0),
        (1.0, 0.05),
        (1.0, 0.35),
        (1.0, 0.8),
    ]
    .into_iter()
    .enumerate()
    {
        let m = s.material(
            &format!("m{i}"),
            M1 {
                base_color: [0.95, 0.64, 0.54, 1.0],
                metallic,
                roughness,
                ..M1::default()
            },
        );
        let at = Vec3::new(
            (i % 3) as f32 * 2.2 - 2.2,
            if i < 3 { 1.1 } else { -1.1 },
            0.0,
        );
        s.mesh("sphere", m, at, Quat::IDENTITY, Vec3::ONE);
    }
    s.camera(
        Vec3::new(0.0, 0.5, 7.0),
        Vec3::new(0.0, 0.3, 0.0),
        Camera {
            exposure_ev100: 0.0,
            ..Camera::reference()
        },
    );
    let image = s.render(&mut r, 384, 256);
    let top = pixel(&image, 192, 4);
    assert!(top[2] > 60, "the skybox fills the background: {top:?}");
    golden("pbr_spheres_ibl", &image);
}

#[test]
fn ibl_lights_the_side_the_sun_does_not_reach() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    environment(&mut s, false);
    let m = s.material(
        "white",
        M1 {
            base_color: [0.8; 4],
            metallic: 0.0,
            roughness: 0.8,
            ..M1::default()
        },
    );
    s.mesh("sphere", m, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    let sun = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(1.0, -0.2, 0.0).normalize()),
        Vec3::ONE,
    );
    s.world
        .insert(
            sun,
            DirectionalLight {
                color: [1.0; 3],
                illuminance_lux: 3.0,
                shadows: Some(CascadeSettings::default()),
                ..Default::default()
            },
        )
        .unwrap();
    s.camera(
        Vec3::new(0.0, 0.0, 6.0),
        Vec3::ZERO,
        Camera {
            exposure_ev100: 0.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    let image = s.render(&mut r, 128, 128);
    // The sphere spans about ±18 px around the center; the sun comes from the left.
    let (sunny, shaded) = (pixel(&image, 52, 64), pixel(&image, 76, 64));
    assert!(
        shaded[0] > 25,
        "sky light reaches the side facing away from the sun: {shaded:?}"
    );
    assert!(
        sunny[0] > shaded[0],
        "the sunlit side stays brighter: {sunny:?} vs {shaded:?}"
    );
}

#[test]
fn environment_with_a_missing_map_names_it() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let ghost: AssetRef = "asset:0193a1c2-7e40-7000-8000-0000000051e7"
        .parse()
        .unwrap();
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(
            id,
            Environment {
                map: ghost,
                intensity: 1.0,
                skybox: true,
                material: None,
                background: None,
                ambient: Default::default(),
            },
        )
        .unwrap();
    s.camera(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Camera::reference());
    let rw = RenderWorld::extract(&s.world);
    let err = r
        .render(
            &rw,
            &mut s.assets,
            &RenderRequest {
                camera: None,
                view: None,
                width: 8,
                height: 8,
                overlays: None,
                view_mode: Default::default(),
                debug: Vec::new(),
                rigs: Vec::new(),
                ui: Default::default(),
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, RenderError::Asset { .. }) && err.to_string().contains("0000000051e7"),
        "{err}"
    );
}

#[test]
fn the_viewport_does_not_wait_for_an_environment_to_prefilter() {
    // Made first so it drops last: the engine or renderer still presents to it until it drops.
    let layer = common::test_surface(64, 64);
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let grey = s.material("grey", M1::default());
    s.mesh("cube", grey, Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    environment(&mut s, true);
    s.camera(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, Camera::reference());
    // SAFETY: the layer outlives the surface, which the renderer releases when dropped.
    let surface = unsafe { r.create_surface(layer.target) }.unwrap();
    let rw = RenderWorld::extract(&s.world);
    let request = RenderRequest {
        camera: None,
        view: None,
        width: 64,
        height: 64,
        overlays: None,
        view_mode: Default::default(),
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    };
    r.present(&rw, &mut s.assets, &request, surface).unwrap();
    assert!(
        r.stats().environment_pending,
        "the first frame does not block on prefiltering"
    );
    let start = std::time::Instant::now();
    while r.stats().environment_pending {
        assert!(
            start.elapsed() < std::time::Duration::from_secs(120),
            "prefiltering finishes"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        r.present(&rw, &mut s.assets, &request, surface).unwrap();
    }
    assert!(!r.has_pending_work());
}

/// A still ground filling the view (no depth edge: a continuous surface, as a shadow's trail is
/// on) under the sky (`intensity`), a sun and fog (`density`) (M10 10.5 follow-up).
fn relit_scene(intensity: f32, density: f32) -> Scene {
    let mut s = Scene::new();
    let map = sky(&mut s);
    let sky_id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let environment = Environment {
        map,
        intensity,
        skybox: false,
        material: None,
        background: None,
        ambient: Default::default(),
    };
    s.world.insert(sky_id, environment).unwrap();
    let fog = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let fog_settings = concordia_render::Fog {
        density,
        albedo: [0.9; 3],
        ..Default::default()
    };
    s.world.insert(fog, fog_settings).unwrap();
    let m = s.material(
        "white",
        M1 {
            base_color: [0.7; 4],
            metallic: 0.0,
            roughness: 0.8,
            ..M1::default()
        },
    );
    let size = Vec3::new(40.0, 1.0, 40.0);
    s.mesh("plane", m, Vec3::ZERO, Quat::IDENTITY, size);
    s.sun(Vec3::new(-0.4, -1.0, -0.3), 3.0);
    s.camera(
        Vec3::new(0.0, 6.0, 4.0),
        Vec3::new(0.0, 0.0, -2.0),
        Camera {
            exposure_ev100: 0.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    s
}

/// The temporal lag after the sky or the fog changes under a still scene: 20 still frames, the
/// change, 4 more frames; the mean error per pixel (RGB summed, 0–765) against the changed scene
/// converged, over the pixels the change altered, and a control's (the changed scene all along).
fn relit_lag(before: (f32, f32), after: (f32, f32), still_rejection: bool) -> Option<(f32, f32)> {
    use concordia_render::temporal::{Temporal, TemporalBackend, TemporalSwitches};
    let fresh = |temporal: bool| {
        let mut r = renderer()?;
        r.set_temporal_switches(TemporalSwitches {
            still_rejection,
            ..Default::default()
        });
        if temporal {
            r.set_temporal(Temporal {
                backend: TemporalBackend::own,
                ..Temporal::default()
            });
        }
        Some(r)
    };
    let (w, h) = (320, 180);
    let mut plain = fresh(false)?;
    let a = relit_scene(before.0, before.1).render(&mut plain, w, h);
    let b = relit_scene(after.0, after.1).render(&mut plain, w, h);
    let changed: Vec<usize> = (0..(w * h) as usize)
        .filter(|i| {
            (0..3)
                .map(|c| a.rgba[i * 4 + c].abs_diff(b.rgba[i * 4 + c]) as u32)
                .sum::<u32>()
                > 24
        })
        .collect();
    assert!(changed.len() > 1000, "the change shows: {}", changed.len());
    let mut converged = fresh(true)?;
    let mut scene = relit_scene(after.0, after.1);
    let truth = (0..40).map(|_| scene.render(&mut converged, w, h)).last()?;
    let mut control = fresh(true)?;
    let still = (0..24).map(|_| scene.render(&mut control, w, h)).last()?;
    let mut relit = fresh(true)?;
    let mut scene = relit_scene(before.0, before.1);
    (0..20).for_each(|_| drop(scene.render(&mut relit, w, h)));
    let mut scene = relit_scene(after.0, after.1);
    let lagged = (0..4).map(|_| scene.render(&mut relit, w, h)).last()?;
    let error = |image: &concordia_render::Image| {
        changed
            .iter()
            .map(|i| {
                (0..3)
                    .map(|c| f32::from(image.rgba[i * 4 + c].abs_diff(truth.rgba[i * 4 + c])))
                    .sum::<f32>()
            })
            .sum::<f32>()
            / changed.len() as f32
    };
    Some((error(&lagged), error(&still)))
}

/// Still rejection covers lighting that changes without anything moving (M10 10.5 follow-up): 4
/// frames after the sky brightens 4× or the fog thickens over a still ground, at most a tenth of
/// the lag with still rejection off is left (which must be there: over 5). Not the yard trail's
/// "control + 1": what is left is variance clipping's box along the sky's and fog's gradients
/// (history clipped each frame to within σ of its 3 × 3; measured 1.16 and 3.63 of 51 and 120).
#[test]
fn sky_and_fog_changes_leave_no_lag_under_taa() {
    let mut failures = Vec::new();
    for (name, before, after) in [
        ("sky", (1.0, 0.0), (4.0, 0.0)),
        ("fog", (1.0, 0.0), (1.0, 0.15)),
    ] {
        let (Some(on), Some(off)) = (
            relit_lag(before, after, true),
            relit_lag(before, after, false),
        ) else {
            return;
        };
        println!(
            "{name}: lag {:.2} (control {:.2}); still rejection off {:.2}",
            on.0, on.1, off.0
        );
        if on.0 > 0.1 * off.0 {
            failures.push(format!(
                "{name}: lag {} against {} with still rejection off (control {})",
                on.0, off.0, on.1
            ));
        }
        if off.0 <= 5.0 {
            failures.push(format!("{name}: the companion shows no lag: {}", off.0));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
