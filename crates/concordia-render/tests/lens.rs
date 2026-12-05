//! Lens effects on the GPU (M16 16.6): each effect off is bit for bit today's frame, the frame
//! matches the CPU reference, grain is deterministic per frame index, chromatic aberration samples
//! the HDR input before the operator, dirt needs bloom, and bad settings fail the frame naming the
//! field. Skips without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use std::num::NonZeroU32;

use common::{M1, Scene, renderer, unlit};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Bloom, Camera, Image, Msaa, Renderer, Tonemap, ViewMode};
use concordia_render_types::bloom::HdrImage;
use concordia_render_types::lens::{
    self, ChromaticAberration, Grain, Lens, LensDirt, PassInputs, Vignette,
};
use concordia_render_types::{Grading, tonemap::srgb_encode};

/// A camera over an empty world: every pixel is `clear` in the HDR target (pre-exposed).
fn flat(clear: [f32; 3], tonemap: Tonemap, lens: Lens) -> Scene {
    flat_with_camera(clear, tonemap, lens).0
}

/// [`flat`] with its camera.
fn flat_with_camera(clear: [f32; 3], tonemap: Tonemap, lens: Lens) -> (Scene, EntityId) {
    let mut s = Scene::new();
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 3.0),
        Vec3::ZERO,
        Camera {
            clear: [clear[0], clear[1], clear[2], 1.0],
            msaa: Msaa::Off,
            tonemap,
            lens,
            ..Camera::reference()
        },
    );
    (s, camera)
}

/// A black room with warm and cool emissive panels on a grey floor (bloom's and grading's room).
fn room() -> (Scene, EntityId) {
    let mut s = Scene::new();
    let floor = s.material(
        "floor",
        M1 {
            base_color: [0.3, 0.3, 0.3, 1.0],
            emissive: [1.0, 1.0, 1.0],
            emissive_strength: 0.2,
            ..M1::default()
        },
    );
    let warm = s.material(
        "warm",
        M1 {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [1.0, 0.6, 0.3],
            emissive_strength: 40.0,
            ..M1::default()
        },
    );
    let cool = s.material(
        "cool",
        M1 {
            base_color: [0.2, 0.4, 0.8, 1.0],
            emissive: [0.3, 0.6, 1.0],
            emissive_strength: 8.0,
            ..M1::default()
        },
    );
    s.mesh("plane", floor, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(8.0));
    s.mesh(
        "cube",
        warm,
        Vec3::new(-0.8, 0.6, 0.0),
        Quat::IDENTITY,
        Vec3::new(0.15, 0.6, 0.15),
    );
    s.mesh(
        "sphere",
        cool,
        Vec3::new(0.7, 0.4, -0.3),
        Quat::IDENTITY,
        Vec3::splat(0.4),
    );
    let camera = s.camera(
        Vec3::new(0.0, 1.2, 3.0),
        Vec3::new(0.0, 0.4, 0.0),
        Camera {
            exposure_ev100: 4.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    (s, camera)
}

fn edit(scene: &mut Scene, camera: EntityId, f: impl FnOnce(&mut Camera)) {
    let mut c = scene.world.get::<Camera>(camera).unwrap().clone();
    f(&mut c);
    scene.world.insert(camera, c).unwrap();
}

/// Bloom as the dirt tests use it.
fn bloom() -> Bloom {
    Bloom {
        intensity: 0.3,
        ..Bloom::default()
    }
}

fn white() -> AssetRef {
    "builtin:texture/white".parse().unwrap()
}

/// Writes `image` as `<name>.ppm` under `CONCORDIA_REVIEW_DIR`, when set (before and after pairs
/// for review; never a golden).
fn review(name: &str, image: &Image) {
    let Ok(dir) = std::env::var("CONCORDIA_REVIEW_DIR") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut ppm = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
    image.rgba.chunks(4).for_each(|p| ppm.extend(&p[..3]));
    std::fs::write(dir.join(format!("{name}.ppm")), ppm).unwrap();
}

/// For the room with and without bloom: `zeroed` (the effect's settings at intensity 0) renders
/// today's frame byte for byte, and `on` changes it (so the comparison means something).
fn assert_off_is_bitwise(zeroed: Lens, on: Lens) {
    let Some(mut r) = renderer() else { return };
    for bloom_on in [false, true] {
        let (mut scene, camera) = room();
        edit(&mut scene, camera, |c| {
            c.bloom = if bloom_on { bloom() } else { Bloom::default() };
        });
        let today = scene.render(&mut r, 160, 120);
        edit(&mut scene, camera, |c| c.lens = zeroed.clone());
        let same = scene.render(&mut r, 160, 120);
        assert!(
            today.rgba == same.rgba,
            "bloom {bloom_on}: {zeroed:?} changed the frame"
        );
        if bloom_on {
            edit(&mut scene, camera, |c| c.lens = on.clone());
            let changed = scene.render(&mut r, 160, 120);
            assert!(changed.rgba != today.rgba, "{on:?} changes the frame");
        }
    }
}

#[test]
fn vignette_off_is_bitwise_unchanged() {
    assert_off_is_bitwise(
        Lens {
            vignette: Vignette { intensity: 0.0 },
            ..Lens::default()
        },
        Lens {
            vignette: Vignette { intensity: 0.6 },
            ..Lens::default()
        },
    );
}

#[test]
fn chromatic_aberration_off_is_bitwise_unchanged() {
    assert_off_is_bitwise(
        Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 0.0,
                start_offset: 0.4,
            },
            ..Lens::default()
        },
        Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 5.0,
                start_offset: 0.0,
            },
            ..Lens::default()
        },
    );
}

/// Intensity without room to grow (start offset 1) is off too (mutant follow-up).
#[test]
fn chromatic_aberration_at_full_start_offset_is_bitwise_unchanged() {
    assert_off_is_bitwise(
        Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 3.0,
                start_offset: 1.0,
            },
            ..Lens::default()
        },
        Lens {
            chromatic_aberration: ChromaticAberration {
                intensity: 3.0,
                start_offset: 0.0,
            },
            ..Lens::default()
        },
    );
}

#[test]
fn grain_off_is_bitwise_unchanged() {
    assert_off_is_bitwise(
        Lens {
            grain: Grain {
                intensity: 0.0,
                response: 0.8,
                size: 3,
            },
            ..Lens::default()
        },
        Lens {
            grain: Grain {
                intensity: 0.2,
                ..Grain::default()
            },
            ..Lens::default()
        },
    );
}

/// Dirt at intensity 0, or without a mask, is off; dirt with a mask but bloom off shows nothing
/// (bloom drives it), so that frame is today's too.
#[test]
fn lens_dirt_off_is_bitwise_unchanged() {
    assert_off_is_bitwise(
        Lens {
            dirt: LensDirt {
                texture: Some(white()),
                intensity: 0.0,
            },
            ..Lens::default()
        },
        Lens {
            dirt: LensDirt {
                texture: Some(white()),
                intensity: 4.0,
            },
            ..Lens::default()
        },
    );
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    let today = scene.render(&mut r, 160, 120);
    for dirt in [
        LensDirt {
            texture: Some(white()),
            intensity: 4.0,
        },
        LensDirt {
            texture: None,
            intensity: 4.0,
        },
    ] {
        edit(&mut scene, camera, |c| c.lens.dirt = dirt.clone());
        let same = scene.render(&mut r, 160, 120);
        assert!(
            today.rgba == same.rgba,
            "{dirt:?} without bloom changed the frame"
        );
    }
}

/// A flat frame with vignette, chromatic aberration and grain on matches the CPU reference's
/// whole pass (the HDR input is the clear colour, known exactly), within one 8-bit step.
#[test]
fn lens_frame_matches_cpu_reference() {
    let Some(mut r) = renderer() else { return };
    let lens = Lens {
        vignette: Vignette { intensity: 0.8 },
        chromatic_aberration: ChromaticAberration {
            intensity: 2.0,
            start_offset: 0.1,
        },
        grain: Grain {
            intensity: 0.15,
            response: 0.5,
            size: 2,
        },
        ..Lens::default()
    };
    let (w, h) = (48, 32);
    for (clear, tonemap) in [
        ([0.4, 0.25, 0.1], Tonemap::AgX),
        ([0.6; 3], Tonemap::Linear),
    ] {
        let mut scene = flat(clear, tonemap, lens.clone());
        let frame = r.frames() as u32;
        let image = scene.render(&mut r, w, h);
        let hdr = HdrImage::new(
            NonZeroU32::new(w).unwrap(),
            NonZeroU32::new(h).unwrap(),
            vec![clear; (w * h) as usize],
        )
        .unwrap();
        let want = lens::tonemap_pass(
            &lens,
            &PassInputs {
                hdr: &hdr,
                bloom: &Bloom::default(),
                dirt: None,
                grading: &Grading::default(),
                lut: None,
                tonemap,
                frame,
            },
        );
        let off: Vec<_> = image
            .rgba
            .chunks(4)
            .zip(&want)
            .enumerate()
            .filter(|(_, (got, want))| {
                (0..3).any(|k| {
                    let w = (srgb_encode(want[k]) * 255.0).round() as u8;
                    got[k].abs_diff(w) > 1
                })
            })
            .map(|(i, (got, want))| (i, got.to_vec(), *want))
            .collect();
        assert!(
            off.is_empty(),
            "{tonemap:?}: {} pixels off, e.g. {:?}",
            off.len(),
            &off[..off.len().min(3)]
        );
    }
}

/// Grain is seeded by the frame index: two renderers' first frames are identical, and a later
/// frame of the same renderer differs.
#[test]
fn grain_is_deterministic_per_frame_index() {
    let (Some(mut a), Some(mut b)) = (renderer(), renderer()) else {
        return;
    };
    let lens = Lens {
        grain: Grain {
            intensity: 0.2,
            ..Grain::default()
        },
        ..Lens::default()
    };
    let mut scene = flat([0.3; 3], Tonemap::AgX, lens);
    assert_eq!(a.frames(), b.frames());
    let first = scene.render(&mut a, 64, 48);
    let again = scene.render(&mut b, 64, 48);
    assert!(
        first.rgba == again.rgba,
        "the same index gives the same image"
    );
    let next = scene.render(&mut a, 64, 48);
    assert!(next.rgba != first.rgba, "another index gives another image");
    let mut plain = flat([0.3; 3], Tonemap::AgX, Lens::default());
    let (p0, p1) = (plain.render(&mut a, 64, 48), plain.render(&mut a, 64, 48));
    assert!(p0.rgba == p1.rgba, "without grain frames don't vary");
}

/// Chromatic aberration samples the pre-exposed HDR input, before the operator: on a bright
/// (8.0) background beside a black block under the linear clamp, the fringes saturate where
/// sampling clamped display values would give a fraction. The HDR input is recovered from the
/// same frame at clear 0.5 without the effect (each pixel is a blend of black and the clear).
#[test]
fn chromatic_aberration_runs_before_tonemap() {
    let Some(mut r) = renderer() else { return };
    let (w, h) = (96u32, 64u32);
    let ca = ChromaticAberration {
        intensity: 5.0,
        start_offset: 0.0,
    };
    let scene = |clear: f32, lens: Lens| {
        let mut s = flat([clear; 3], Tonemap::Linear, lens);
        let black = s.material("black", unlit([0.0, 0.0, 0.0, 1.0]));
        s.mesh(
            "cube",
            black,
            Vec3::new(-1.2, 0.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(1.0, 4.0, 0.2),
        );
        s
    };
    let mask = scene(0.5, Lens::default()).render(&mut r, w, h);
    let lit = Lens {
        chromatic_aberration: ca,
        ..Lens::default()
    };
    let got = scene(8.0, lit).render(&mut r, w, h);
    let coverage: Vec<f32> = mask
        .rgba
        .chunks(4)
        .map(|p| concordia_render_types::tonemap::srgb_decode(f32::from(p[1]) / 255.0) / 0.5)
        .collect();
    let image = |scale: f32, clamp: bool| {
        let pixels = coverage
            .iter()
            .map(|c| {
                let v = c * scale;
                [if clamp { v.min(1.0) } else { v }; 3]
            })
            .collect();
        HdrImage::new(
            NonZeroU32::new(w).unwrap(),
            NonZeroU32::new(h).unwrap(),
            pixels,
        )
        .unwrap()
    };
    let (hdr, display) = (image(8.0, false), image(8.0, true));
    let encode = |v: f32| (srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    let (mut before_off, mut after_off) = (0, 0);
    for y in 0..h {
        for x in 0..w {
            let px = &got.rgba[((y * w + x) * 4) as usize..][..3];
            let before = lens::chromatic_aberration(&ca, &hdr, [x, y]).map(encode);
            let after = lens::chromatic_aberration(&ca, &display, [x, y]).map(encode);
            before_off += usize::from((0..3).any(|k| px[k].abs_diff(before[k]) > 3));
            after_off += usize::from((0..3).any(|k| px[k].abs_diff(after[k]) > 3));
        }
    }
    assert_eq!(before_off, 0, "the frame matches CA on the HDR input");
    assert!(
        after_off > 0,
        "CA on display values would differ (the test can tell)"
    );
}

/// Dirt adds bloom's glow through the mask: brighter wherever there is glow, more with a higher
/// intensity, and nothing with bloom off (see `lens_dirt_off_is_bitwise_unchanged`).
#[test]
fn lens_dirt_frame_scales_with_bloom() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    edit(&mut scene, camera, |c| c.bloom = bloom());
    let clean = scene.render(&mut r, 160, 120);
    let mut dirty = |intensity: f32| {
        edit(&mut scene, camera, |c| {
            c.lens.dirt = LensDirt {
                texture: Some(white()),
                intensity,
            }
        });
        scene.render(&mut r, 160, 120)
    };
    let (two, four) = (dirty(2.0), dirty(4.0));
    let sum = |i: &Image| i.rgba.iter().map(|&v| u64::from(v)).sum::<u64>();
    assert!(
        clean.rgba.iter().zip(&two.rgba).all(|(c, d)| d >= c),
        "dirt only adds"
    );
    assert!(sum(&two) > sum(&clean) && sum(&four) > sum(&two));
}

/// Debug views show their data as is: no lens effects.
#[test]
fn debug_view_modes_skip_lens() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    let plain = scene.render_mode(&mut r, 96, 72, ViewMode::albedo);
    edit(&mut scene, camera, |c| {
        c.lens.vignette.intensity = 1.0;
        c.lens.grain.intensity = 0.5;
    });
    let after = scene.render_mode(&mut r, 96, 72, ViewMode::albedo);
    assert!(
        plain.rgba == after.rgba,
        "the albedo view has no lens effects"
    );
}

/// Bad settings on the camera fail the frame with an error naming the field.
#[test]
fn bad_lens_settings_are_errors_naming_the_field() {
    let Some(mut r) = renderer() else { return };
    let bad = Lens {
        grain: Grain {
            response: 2.0,
            ..Grain::default()
        },
        ..Lens::default()
    };
    let err = render_error(&mut r, flat([0.5; 3], Tonemap::AgX, bad));
    assert!(err.contains("grain.response"), "{err}");
}

/// A dirt mask the assets don't hold fails the frame naming it.
#[test]
fn a_missing_dirt_texture_is_an_error_naming_it() {
    let Some(mut r) = renderer() else { return };
    let missing = concordia_render::MemoryAssets::default().insert_texture(
        "elsewhere",
        concordia_assets::TextureData {
            width: 1,
            height: 1,
            format: concordia_assets::TextureFormat::Rgba8Srgb,
            mips: vec![vec![255; 4]],
        },
    );
    let (mut scene, camera) = flat_with_camera([0.5; 3], Tonemap::AgX, Lens::default());
    edit(&mut scene, camera, |c| {
        c.bloom = bloom();
        c.lens.dirt = LensDirt {
            texture: Some(missing.clone()),
            intensity: 1.0,
        };
    });
    let err = render_error(&mut r, scene);
    assert!(err.contains(&missing.to_string()), "{err}");
}

/// The error message of rendering `scene`.
fn render_error(r: &mut Renderer, scene: Scene) -> String {
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let mut assets = scene.assets;
    r.render(
        &rw,
        &mut assets,
        &concordia_render::RenderRequest {
            camera: None,
            view: None,
            width: 32,
            height: 32,
            overlays: None,
            view_mode: ViewMode::lit,
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        },
    )
    .unwrap_err()
    .to_string()
}

/// Before and after captures for review (written only under `CONCORDIA_REVIEW_DIR`; never a
/// golden): vignette and grain; chromatic aberration; dirt with bloom.
#[test]
fn lens_review_captures() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    let plain = scene.render(&mut r, 256, 192);
    review("lens_plain", &plain);
    let looks = [
        (
            "lens_vignette_grain",
            Bloom::default(),
            Lens {
                vignette: Vignette { intensity: 0.6 },
                grain: Grain {
                    intensity: 0.08,
                    response: 0.5,
                    size: 1,
                },
                ..Lens::default()
            },
        ),
        (
            "lens_chromatic_aberration",
            Bloom::default(),
            Lens {
                chromatic_aberration: ChromaticAberration {
                    intensity: 4.0,
                    start_offset: 0.2,
                },
                ..Lens::default()
            },
        ),
        ("lens_bloom", bloom(), Lens::default()),
        (
            "lens_bloom_dirt",
            bloom(),
            Lens {
                dirt: LensDirt {
                    texture: Some(white()),
                    intensity: 4.0,
                },
                ..Lens::default()
            },
        ),
    ];
    for (name, b, lens) in looks {
        edit(&mut scene, camera, |c| {
            c.bloom = b;
            c.lens = lens;
        });
        let image = scene.render(&mut r, 256, 192);
        review(name, &image);
        assert!(image.rgba != plain.rgba, "{name} changes the frame");
    }
}

/// On a flat frame with bloom 0.3 and a white mask, dirt adds exactly the glow bloom adds times the
/// dirt intensity, as the CPU reference's pass (mutant follow-up: bloom intensity ≠ 1, so a
/// glow not scaled by it shows).
#[test]
fn lens_dirt_frame_matches_cpu_reference() {
    let Some(mut r) = renderer() else { return };
    let clear = [0.1, 0.05, 0.02];
    let lens = Lens {
        dirt: LensDirt {
            texture: Some(white()),
            intensity: 2.0,
        },
        ..Lens::default()
    };
    let (mut scene, camera) = flat_with_camera(clear, Tonemap::Linear, lens.clone());
    edit(&mut scene, camera, |c| c.bloom = bloom());
    let image = scene.render(&mut r, 32, 32);
    let side = NonZeroU32::new(32).unwrap();
    let hdr = HdrImage::new(side, side, vec![clear; 1024]).unwrap();
    let mask = HdrImage::new(NonZeroU32::MIN, NonZeroU32::MIN, vec![[1.0; 3]]).unwrap();
    let want = lens::tonemap_pass(
        &lens,
        &PassInputs {
            hdr: &hdr,
            bloom: &bloom(),
            dirt: Some(&mask),
            grading: &Grading::default(),
            lut: None,
            tonemap: Tonemap::Linear,
            frame: 0,
        },
    );
    let p = common::pixel(&image, 16, 16);
    let w = want[16 * 32 + 16].map(|v| (srgb_encode(v) * 255.0).round() as u8);
    assert!(
        (0..3).all(|k| p[k].abs_diff(w[k]) <= 1),
        "{p:?} against {w:?}"
    );
}
