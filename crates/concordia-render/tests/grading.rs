//! Colour grading on the GPU (M16 16.3b): the identity grade is bit for bit today's frame, the
//! grade runs on scene-referred HDR before the tonemapper, the LUT on display values after it, and
//! bad settings fail the frame naming the field. Skips without a GPU unless
//! CONCORDIA_REQUIRE_GPU=1.

mod common;

use common::{M1, Scene, renderer};
use concordia_assets::{AssetRef, parse_cube};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, Renderer, Tonemap, ViewMode};
use concordia_render_types::grading::{self, ColorCorrection, Grading, WhiteBalance};

/// Our own warm grade (`tools/fixtures/make_lut.py`, 16.3a).
const WARM: &str = include_str!("../../../tests/fixtures/lut/warm_17.cube");

/// A camera over an empty world: every pixel is `clear`, which lands in the HDR target as is
/// (pre-exposed), so each test knows the tonemap pass's input exactly.
fn flat(clear: [f32; 3], tonemap: Tonemap, grading: Grading) -> (Scene, EntityId) {
    let mut s = Scene::new();
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 3.0),
        Vec3::ZERO,
        Camera {
            clear: [clear[0], clear[1], clear[2], 1.0],
            msaa: Msaa::Off,
            tonemap,
            grading,
            ..Camera::reference()
        },
    );
    (s, camera)
}

/// The centre pixel's sRGB-encoded RGB of `scene`.
fn centre(r: &mut Renderer, scene: &mut Scene) -> [u8; 3] {
    let image = scene.render(r, 16, 16);
    let p = common::pixel(&image, 8, 8);
    [p[0], p[1], p[2]]
}

/// A linear display value as the sRGB target stores it.
fn encoded(display: [f32; 3]) -> [u8; 3] {
    display.map(|v| (concordia_render::tonemap::srgb_encode(v) * 255.0).round() as u8)
}

fn within(got: [u8; 3], want: [u8; 3], steps: u8) -> bool {
    (0..3).all(|k| got[k].abs_diff(want[k]) <= steps)
}

/// A warm, contrasty grade touching every operator.
fn warm_grade() -> Grading {
    Grading {
        white_balance: WhiteBalance {
            temperature: 9000.0,
            tint: 0.1,
        },
        global: ColorCorrection {
            saturation: [1.0, 1.0, 1.0, 1.2],
            contrast: [1.0, 1.0, 1.0, 1.1],
            ..ColorCorrection::default()
        },
        shadows: ColorCorrection {
            offset: [0.0, 0.0, 0.01, 0.0],
            ..ColorCorrection::default()
        },
        midtones: ColorCorrection {
            gamma: [1.05, 1.0, 0.95, 1.0],
            ..ColorCorrection::default()
        },
        highlights: ColorCorrection {
            gain: [1.0, 0.97, 0.9, 1.0],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    }
}

fn set_grading(scene: &mut Scene, camera: EntityId, grading: Grading) {
    let mut c = scene.world.get::<Camera>(camera).unwrap().clone();
    c.grading = grading;
    scene.world.insert(camera, c).unwrap();
}

/// A black room with warm and cool emissive panels on a grey floor (bloom's test room).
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

/// Settings that grade nothing (bounds moved, a LUT at intensity 0) leave the frame byte for byte
/// as it was; a real grade does change it (so the comparison means something).
#[test]
fn identity_grade_is_bitwise_unchanged() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    let today = scene.render(&mut r, 160, 120);
    let identity: AssetRef = "builtin:lut/identity".parse().unwrap();
    for grading in [
        Grading {
            shadows_max: 0.3,
            highlights_min: 0.8,
            ..Grading::default()
        },
        Grading {
            lut: Some(identity.clone()),
            lut_intensity: 0.0,
            ..Grading::default()
        },
    ] {
        set_grading(&mut scene, camera, grading.clone());
        let same = scene.render(&mut r, 160, 120);
        assert!(today.rgba == same.rgba, "{grading:?} changed the frame");
    }
    set_grading(&mut scene, camera, warm_grade());
    let graded = scene.render(&mut r, 160, 120);
    assert!(graded.rgba != today.rgba, "a grade changes the frame");
}

/// White balance alone is a grade: the frame changes (mutant follow-up).
#[test]
fn white_balance_alone_grades_the_frame() {
    let Some(mut r) = renderer() else { return };
    let (mut plain, _) = flat([0.4; 3], Tonemap::AgX, Grading::default());
    let balanced = Grading {
        white_balance: WhiteBalance {
            temperature: 4000.0,
            tint: 0.0,
        },
        ..Grading::default()
    };
    let (mut cool, _) = flat([0.4; 3], Tonemap::AgX, balanced.clone());
    let (a, b) = (centre(&mut r, &mut plain), centre(&mut r, &mut cool));
    assert!(
        b[2] > a[2] && b[0] < a[0],
        "4000 K cools grey: {a:?} → {b:?}"
    );
    let want = encoded(grading::display(&balanced, Tonemap::AgX, None, [0.4; 3]));
    assert!(within(b, want, 1), "{b:?} against {want:?}");
}

/// The grade acts on pre-exposed HDR before the operator: with the linear clamp, 3.2 and 6.4 both
/// clip to white ungraded, but graded down by a quarter they come back as 0.8 and 1.0.
#[test]
fn grading_runs_before_tonemap() {
    let Some(mut r) = renderer() else { return };
    let quarter = Grading {
        global: ColorCorrection {
            gain: [1.0, 1.0, 1.0, 0.25],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    };
    let mut frame = |clear: f32, grading: &Grading| {
        let (mut s, _) = flat([clear; 3], Tonemap::Linear, grading.clone());
        centre(&mut r, &mut s)
    };
    assert_eq!(frame(3.2, &Grading::default()), [255; 3]);
    assert_eq!(frame(6.4, &Grading::default()), [255; 3]);
    let (low, high) = (frame(3.2, &quarter), frame(6.4, &quarter));
    assert!(within(low, encoded([0.8; 3]), 1), "{low:?}");
    assert_eq!(high, [255; 3]);
}

/// The grade, the operator and the LUT on a frame match the CPU reference's composition.
#[test]
fn graded_frame_matches_cpu_reference() {
    let Some(mut r) = renderer() else { return };
    for (clear, tonemap) in [
        ([0.6, 0.3, 0.1], Tonemap::AgX),
        ([0.02, 0.05, 0.03], Tonemap::AcesFitted),
        ([4.0, 2.5, 1.0], Tonemap::KhronosPbrNeutral),
    ] {
        let (mut s, _) = flat(clear, tonemap, warm_grade());
        let got = centre(&mut r, &mut s);
        let want = encoded(grading::display(&warm_grade(), tonemap, None, clear));
        assert!(
            within(got, want, 1),
            "{clear:?} {tonemap:?}: {got:?} against {want:?}"
        );
    }
}

/// The LUT samples the tonemapped (display) value, blended by `lut_intensity`.
#[test]
fn lut_applies_after_tonemap_with_intensity() {
    let Some(mut r) = renderer() else { return };
    let warm = parse_cube(WARM).unwrap();
    let clear = [0.5, 0.35, 0.25];
    for intensity in [1.0, 0.5] {
        let (mut s, camera) = flat(clear, Tonemap::AgX, Grading::default());
        let lut = s.assets.insert_lut("warm", warm.clone());
        let grading = Grading {
            lut: Some(lut),
            lut_intensity: intensity,
            ..Grading::default()
        };
        set_grading(&mut s, camera, grading.clone());
        let got = centre(&mut r, &mut s);
        let want = encoded(grading::display(&grading, Tonemap::AgX, Some(&warm), clear));
        assert!(
            within(got, want, 1),
            "at {intensity}: {got:?} against {want:?}"
        );
        let plain = encoded(grading::display(
            &Grading::default(),
            Tonemap::AgX,
            None,
            clear,
        ));
        assert!(
            got[0] > plain[0] && got[2] < plain[2],
            "warmer than {plain:?}: {got:?}"
        );
    }
}

/// 16.3a's committed warm LUT applied to a frame reproduces the reference image: the same frame
/// without it, run through the CPU trilinear reference on its sRGB-encoded pixels.
#[test]
fn known_lut_reproduces_reference_image() {
    let Some(mut r) = renderer() else { return };
    let warm = parse_cube(WARM).unwrap();
    let (mut scene, camera) = room();
    let before = scene.render(&mut r, 160, 120);
    let lut = scene.assets.insert_lut("warm", warm.clone());
    set_grading(
        &mut scene,
        camera,
        Grading {
            lut: Some(lut),
            ..Grading::default()
        },
    );
    let after = scene.render(&mut r, 160, 120);
    review("grading_lut_before", &before);
    review("grading_lut_after", &after);
    let reference: Vec<u8> = before
        .rgba
        .chunks(4)
        .flat_map(|p| {
            let rgb = warm.sample([p[0], p[1], p[2]].map(|v| f32::from(v) / 255.0));
            let [r, g, b] = rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            [r, g, b, p[3]]
        })
        .collect();
    let reference = Image {
        rgba: reference,
        ..before.clone()
    };
    // The reference reads 8-bit values (half a step off at most) and the GPU filters with 8-bit
    // weights: two steps.
    let off = common::differing(&reference, &after, 2);
    assert_eq!(off, 0, "{off} pixels differ by more than 2 steps");
    assert!(after.rgba != before.rgba, "the LUT changed the frame");
}

/// Bad settings on the camera fail the frame with an error naming the field.
#[test]
fn bad_grading_settings_are_errors_naming_the_field() {
    let Some(mut r) = renderer() else { return };
    let bad = Grading {
        midtones: ColorCorrection {
            gamma: [1.0, -2.0, 1.0, 1.0],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    };
    let (scene, _) = flat([0.5; 3], Tonemap::AgX, bad);
    let err = render_error(&mut r, scene);
    assert!(err.contains("midtones.gamma[1]"), "{err}");
}

/// A LUT the assets don't hold fails the frame naming it.
#[test]
fn a_missing_lut_is_an_error_naming_it() {
    let Some(mut r) = renderer() else { return };
    // A reference minted by other assets, so the scene's don't hold it.
    let missing = concordia_render::MemoryAssets::default()
        .insert_lut("elsewhere", concordia_assets::LutData::identity(2).unwrap());
    let grading = Grading {
        lut: Some(missing.clone()),
        ..Grading::default()
    };
    let (scene, _) = flat([0.5; 3], Tonemap::AgX, grading);
    let err = render_error(&mut r, scene);
    assert!(err.contains(&missing.to_string()), "{err}");
}

/// Debug views show their data as is: no grade, no LUT.
#[test]
fn debug_view_modes_skip_grading() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    let plain = scene.render_mode(&mut r, 96, 72, ViewMode::albedo);
    set_grading(&mut scene, camera, warm_grade());
    let graded = scene.render_mode(&mut r, 96, 72, ViewMode::albedo);
    assert!(plain.rgba == graded.rgba, "the albedo view is not graded");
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

/// Before and after captures for review: identity, the warm grade, and the grade plus the warm
/// LUT (written only under `CONCORDIA_REVIEW_DIR`; never a golden).
#[test]
fn grading_review_captures() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = room();
    let identity = scene.render(&mut r, 256, 192);
    set_grading(&mut scene, camera, warm_grade());
    let graded = scene.render(&mut r, 256, 192);
    let lut = scene.assets.insert_lut("warm", parse_cube(WARM).unwrap());
    set_grading(
        &mut scene,
        camera,
        Grading {
            lut: Some(lut),
            ..warm_grade()
        },
    );
    let with_lut = scene.render(&mut r, 256, 192);
    review("grading_identity", &identity);
    review("grading_warm", &graded);
    review("grading_warm_lut", &with_lut);
    assert!(identity.rgba != graded.rgba && graded.rgba != with_lut.rgba);
}
