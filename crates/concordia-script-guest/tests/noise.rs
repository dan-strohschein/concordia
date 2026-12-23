//! M21 21.29: `noise::FastNoiseLite` against Godot 4.7's own (`tests/fixtures/godot_noise.json`,
//! made by `just godot-noise-oracle`): every noise type, fractal, cellular option, offset and
//! domain warp the oracle samples agrees with Godot bit for bit, as do `get_image`'s bytes.

use concordia_script_guest::image::ImageFormat;
use concordia_script_guest::noise::{
    CellularDistance, CellularReturn, DomainWarpFractal, DomainWarpType, FastNoiseLite,
    FractalType, NoiseSettings, NoiseType,
};
use serde_json::Value;

fn oracle() -> Value {
    serde_json::from_str(include_str!("fixtures/godot_noise.json")).unwrap()
}

fn f(v: &Value) -> f32 {
    v.as_f64().unwrap() as f32
}

fn i(v: &Value) -> i64 {
    v.as_f64().unwrap() as i64
}

/// Godot's property dictionary as settings.
fn settings(godot: &Value) -> NoiseSettings {
    let mut s = NoiseSettings::default();
    for (key, v) in godot.as_object().unwrap() {
        match key.as_str() {
            "seed" => s.seed = i(v) as i32,
            "frequency" => s.frequency = f(v),
            "offset" => s.offset = [0, 1, 2].map(|k| f(&v[k])),
            "noise_type" => {
                s.noise_type = [
                    NoiseType::Simplex,
                    NoiseType::SimplexSmooth,
                    NoiseType::Cellular,
                    NoiseType::Perlin,
                    NoiseType::ValueCubic,
                    NoiseType::Value,
                ][i(v) as usize]
            }
            "fractal_type" => {
                s.fractal_type = [
                    FractalType::None,
                    FractalType::Fbm,
                    FractalType::Ridged,
                    FractalType::PingPong,
                ][i(v) as usize]
            }
            "fractal_octaves" => s.fractal_octaves = i(v) as i32,
            "fractal_lacunarity" => s.fractal_lacunarity = f(v),
            "fractal_gain" => s.fractal_gain = f(v),
            "fractal_weighted_strength" => s.fractal_weighted_strength = f(v),
            "fractal_ping_pong_strength" => s.fractal_ping_pong_strength = f(v),
            "cellular_distance_function" => {
                s.cellular_distance_function = [
                    CellularDistance::Euclidean,
                    CellularDistance::EuclideanSquared,
                    CellularDistance::Manhattan,
                    CellularDistance::Hybrid,
                ][i(v) as usize]
            }
            "cellular_return_type" => {
                s.cellular_return_type = [
                    CellularReturn::CellValue,
                    CellularReturn::Distance,
                    CellularReturn::Distance2,
                    CellularReturn::Distance2Add,
                    CellularReturn::Distance2Sub,
                    CellularReturn::Distance2Mul,
                    CellularReturn::Distance2Div,
                ][i(v) as usize]
            }
            "cellular_jitter" => s.cellular_jitter = f(v),
            "domain_warp_enabled" => s.domain_warp_enabled = v.as_bool().unwrap(),
            "domain_warp_type" => {
                s.domain_warp_type = [
                    DomainWarpType::Simplex,
                    DomainWarpType::SimplexReduced,
                    DomainWarpType::BasicGrid,
                ][i(v) as usize]
            }
            "domain_warp_amplitude" => s.domain_warp_amplitude = f(v),
            "domain_warp_frequency" => s.domain_warp_frequency = f(v),
            "domain_warp_fractal_type" => {
                s.domain_warp_fractal_type = [
                    DomainWarpFractal::None,
                    DomainWarpFractal::Progressive,
                    DomainWarpFractal::Independent,
                ][i(v) as usize]
            }
            "domain_warp_fractal_octaves" => s.domain_warp_fractal_octaves = i(v) as i32,
            other => panic!("the oracle set {other}, which the test doesn't map"),
        }
    }
    s
}

#[test]
fn samples_match_godot_bit_for_bit() {
    let oracle = oracle();
    let cases = oracle["cases"].as_array().unwrap();
    assert!(cases.len() >= 16, "the oracle covers every option");
    let mut checked = 0;
    let mut wrong = Vec::new();
    for case in cases {
        let noise = FastNoiseLite::new(settings(&case["settings"]));
        for s in case["samples"].as_array().unwrap() {
            let [x, y, z] = [0, 1, 2].map(|k| f(&s["at"][k]));
            let got = [
                noise.get_noise_1d(x),
                noise.get_noise_2d(x, y),
                noise.get_noise_3d(x, y, z),
            ];
            let want = [f(&s["n1"]), f(&s["n2"]), f(&s["n3"])];
            for d in 0..3 {
                if got[d].to_bits() != want[d].to_bits() {
                    wrong.push(format!(
                        "{} {}D at {:?}: {} vs Godot {}",
                        case["settings"],
                        d + 1,
                        [x, y, z],
                        got[d],
                        want[d]
                    ));
                }
            }
            checked += 3;
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {checked}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(checked > 300);
}

#[test]
fn get_image_matches_godot_bytes() {
    let oracle = oracle();
    for case in oracle["images"].as_array().unwrap() {
        let noise = FastNoiseLite::new(settings(&case["settings"]));
        let image = noise
            .get_image(
                i(&case["width"]) as u32,
                i(&case["height"]) as u32,
                case["invert"].as_bool().unwrap(),
                case["in_3d_space"].as_bool().unwrap(),
                case["normalize"].as_bool().unwrap(),
            )
            .unwrap();
        let want: Vec<u8> = case["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| i(b) as u8)
            .collect();
        assert_eq!(image.format(), ImageFormat::L8);
        assert_eq!(image.data(), want.as_slice(), "{case}");
    }
}

#[test]
fn defaults_are_godots() {
    let s = NoiseSettings::default();
    assert_eq!(
        (
            s.noise_type,
            s.seed,
            s.frequency,
            s.fractal_type,
            s.fractal_octaves
        ),
        (NoiseType::SimplexSmooth, 0, 0.01, FractalType::Fbm, 5)
    );
    assert_eq!(
        (
            s.domain_warp_amplitude,
            s.domain_warp_frequency,
            s.domain_warp_fractal_lacunarity
        ),
        (30.0, 0.05, 6.0)
    );
}

#[test]
fn settings_round_trip_and_rebuild_the_sampler() {
    let mut noise = FastNoiseLite::default();
    let before = noise.get_noise_2d(12.5, -3.0);
    let changed = NoiseSettings {
        seed: 99,
        ..NoiseSettings::default()
    };
    noise.set_settings(changed.clone());
    assert_eq!(noise.settings(), &changed);
    assert_ne!(
        noise.get_noise_2d(12.5, -3.0),
        before,
        "a new seed, new noise"
    );
    let copy = noise.clone();
    assert_eq!(
        copy.get_noise_3d(1.0, 2.0, 3.0),
        noise.get_noise_3d(1.0, 2.0, 3.0)
    );
    let json = serde_json::to_string(&changed).unwrap();
    assert_eq!(
        serde_json::from_str::<NoiseSettings>(&json).unwrap(),
        changed
    );
}

#[test]
fn odd_settings_never_panic() {
    for octaves in [-5, 0, 1, 64] {
        let noise = FastNoiseLite::new(NoiseSettings {
            fractal_octaves: octaves,
            frequency: f32::NAN,
            domain_warp_enabled: true,
            domain_warp_fractal_octaves: octaves,
            ..NoiseSettings::default()
        });
        let _ = noise.get_noise_2d(f32::INFINITY, -1.0);
        let _ = noise.get_noise_3d(1e30, f32::NAN, 0.0);
    }
    assert!(
        FastNoiseLite::default()
            .get_image(0, 4, false, false, true)
            .is_err()
    );
}

/// A terrain-sized field (the port's height fields are a few hundred cells a side): 256² samples
/// of 3-octave smooth simplex stay well inside a level build's budget, even unoptimized.
#[test]
fn a_terrain_field_samples_quickly() {
    let noise = FastNoiseLite::new(NoiseSettings {
        seed: 1234,
        frequency: 0.006,
        fractal_octaves: 3,
        fractal_gain: 0.45,
        ..NoiseSettings::default()
    });
    let started = std::time::Instant::now();
    let mut sum = 0.0f64;
    for y in 0..256 {
        for x in 0..256 {
            sum += f64::from(noise.get_noise_2d(x as f32, y as f32));
        }
    }
    let took = started.elapsed();
    assert!(sum.is_finite());
    assert!(
        took < std::time::Duration::from_secs(2),
        "65536 samples took {took:?}"
    );
}

/// M21 21.94 fidelity check (Godot's `Noise` class reference: the default seamless image
/// "requests an oversized image", "reverses the quadrants of the image, then uses the strips of
/// extra width to blend over the seams"). Expected for 64 × 32 at skirt 0.1 (strips of 6 and 3):
/// away from the middle seams every texel is the plain image's texel half a size away, the
/// image wraps with no bigger step than inside it, and the strip meets the middle seam smoothly.
/// The strip's weights are checked against Godot's own images below (21.104). Before: the far
/// edges were cross-faded in place (texels unmoved, seams at the edges).
#[test]
fn seamless_images_follow_the_documented_method() {
    let noise = FastNoiseLite::new(NoiseSettings {
        seed: 3,
        frequency: 0.05,
        ..NoiseSettings::default()
    });
    let (w, h) = (64u32, 32u32);
    let plain = noise.get_image(w + 6, h + 3, false, false, false).unwrap();
    let seamless = noise
        .get_seamless_image([w, h], false, false, 0.1, false)
        .unwrap();
    let at = |img: &concordia_script_guest::image::Image, x: u32, y: u32| {
        i32::from(img.data()[(y * img.width() + x) as usize])
    };
    let mut moved = 0;
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = ((x + w / 2) % w, (y + h / 2) % h);
            if sx >= 6 && sy >= 3 {
                assert_eq!(at(&seamless, x, y), at(&plain, sx, sy), "({x}, {y})");
                moved += 1;
            }
        }
    }
    assert!(moved > (w * h) as usize * 3 / 4);
    let step =
        |a: (u32, u32), b: (u32, u32)| (at(&seamless, a.0, a.1) - at(&seamless, b.0, b.1)).abs();
    let inside = (0..h)
        .flat_map(|y| (1..w).map(move |x| (x, y)))
        .map(|(x, y)| step((x, y), (x - 1, y)))
        .max()
        .unwrap();
    let wrap = (0..h).map(|y| step((0, y), (w - 1, y))).max().unwrap();
    let seam = (0..h)
        .map(|y| step((w / 2, y), (w / 2 - 1, y)))
        .max()
        .unwrap();
    eprintln!(
        "seamless 64x32: largest step inside {inside}, across the wrap {wrap}, the middle seam {seam}"
    );
    assert!(wrap <= inside, "it tiles: {wrap} > {inside}");
    assert!(
        seam <= inside,
        "the strip hides the middle seam: {seam} > {inside}"
    );
}

/// Godot's own 64 × 32 L8 images (`tests/fixtures/seamless_noise.txt`, normalize off), by name.
fn measured(name: &str) -> Vec<u8> {
    let text = include_str!("fixtures/seamless_noise.txt");
    let header = format!("## {name} ");
    let mut lines = text.lines().skip_while(|l| !l.starts_with(&header));
    lines.next().unwrap_or_else(|| panic!("no {name} image"));
    let bytes: Vec<u8> = lines
        .take_while(|l| !l.starts_with('#'))
        .flat_map(|l| l.split_whitespace().map(|v| v.parse::<u8>().unwrap()))
        .collect();
    assert_eq!(bytes.len(), 64 * 32, "{name}");
    bytes
}

/// M21 21.104 fidelity check against Godot's NoiseTexture2D (Perlin, frequency 0.03, 3 octaves,
/// the rest default). The seamless-off image is equal byte for byte. Seamless at skirt 0.1 and
/// 0.5: before (a linear blend over the strip) at most 9 and 12 levels off, 90.9% and 51.2% of
/// texels within one; after (a smootherstep) at most 1 and 2, 100% and 99.9% within one.
#[test]
fn seamless_images_match_godots_within_a_grey_level() {
    let noise = FastNoiseLite::new(NoiseSettings {
        noise_type: NoiseType::Perlin,
        frequency: 0.03,
        fractal_octaves: 3,
        ..NoiseSettings::default()
    });
    let off = noise.get_image(64, 32, false, false, false).unwrap();
    assert_eq!(off.data(), measured("off").as_slice(), "seamless off");
    for (skirt, name, worst) in [(0.1, "skirt0.1", 1), (0.5, "skirt0.5", 2)] {
        let ours = noise
            .get_seamless_image([64, 32], false, false, skirt, false)
            .unwrap();
        let errors: Vec<i32> = ours
            .data()
            .iter()
            .zip(measured(name))
            .map(|(a, b)| (i32::from(*a) - i32::from(b)).abs())
            .collect();
        let max = *errors.iter().max().unwrap();
        let within = errors.iter().filter(|e| **e <= 1).count() as f64 / errors.len() as f64;
        eprintln!(
            "{name}: largest error {max}, {:.2}% within one level",
            within * 100.0
        );
        assert!(max <= worst, "{name}: largest error {max}");
        assert!(within >= 0.99, "{name}: {within} within one level");
    }
}

/// M21 21.108 fidelity check against Godot 4.6.3's NoiseTexture3D (32 × 32 × 8, skirt 0.5, the
/// 21.104 noise): depth rolls by half as x and y do, so where nothing blends (x, y < 16, z < 4)
/// a seamless texel is exactly the plain one at (x + 16, y + 16, z + 4); depth blends in layers
/// 4 to 7 along the same smootherstep. Godot's own levels (texels and layer sums, taken from its
/// images) match within 2 levels, before and after alike (the fold already rolled depth).
#[test]
fn seamless_volumes_roll_and_blend_depth_as_godot() {
    let noise = FastNoiseLite::new(NoiseSettings {
        noise_type: NoiseType::Perlin,
        frequency: 0.03,
        fractal_octaves: 3,
        ..NoiseSettings::default()
    });
    let off = noise.get_image_3d([32, 32, 8], false, false).unwrap();
    let on = noise
        .get_seamless_image_3d([32, 32, 8], false, 0.5, false)
        .unwrap();
    let at = |slices: &[concordia_script_guest::image::Image], x: usize, y: usize, z: usize| {
        i32::from(slices[z].data()[y * 32 + x])
    };
    for z in 0..4 {
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(
                    at(&on, x, y, z),
                    at(&off, x + 16, y + 16, z + 4),
                    "({x}, {y}, {z})"
                );
            }
        }
    }
    // Unblended in depth, layer 4 would be plain layer 0 rolled; Godot blends it (by up to 38).
    let unblended = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .map(|(x, y)| (at(&on, x, y, 4) - at(&off, x + 16, y + 16, 0)).abs())
        .max()
        .unwrap();
    assert!(unblended > 10, "depth blends layer 4: {unblended}");
    let texels = [
        (0, 0),
        (5, 27),
        (10, 10),
        (15, 20),
        (16, 16),
        (20, 3),
        (27, 30),
        (31, 31),
    ];
    let godot: [(usize, i32, [i32; 8]); 4] = [
        (0, 132_639, [129, 120, 125, 134, 130, 115, 150, 134]),
        (3, 135_139, [136, 132, 129, 135, 132, 126, 145, 137]),
        (4, 136_031, [139, 136, 131, 136, 133, 126, 143, 139]),
        (7, 132_364, [129, 120, 125, 136, 130, 110, 150, 133]),
    ];
    for (z, sum, levels) in godot {
        let ours: i32 = on[z].data().iter().map(|v| i32::from(*v)).sum();
        eprintln!("layer {z}: sum {ours} vs Godot {sum}");
        // Measured: +26, −2, +16, +82 (layer 7 runs 0.08 level high: its best single weight is
        // 0.076 against smootherstep's 0.104).
        assert!((ours - sum).abs() <= 96, "layer {z}: sum {ours} vs {sum}");
        for ((x, y), level) in texels.into_iter().zip(levels) {
            let ours = at(&on, x, y, z);
            assert!(
                (ours - level).abs() <= 2,
                "layer {z} ({x}, {y}): {ours} vs {level}"
            );
        }
    }
}
