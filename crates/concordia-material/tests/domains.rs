//! The CPU oracle of sky and fog materials (M21 21.17): a sky material's radiance per view
//! direction (and the equirect panorama captured from it), and a fog material's medium per point.

use concordia_assets::{Material, read_material};
use concordia_material::{MaterialProgram, fog_point, sky_radiance, sky_texels};
use concordia_material_graph::{FogIn, IDENTITY4, SkyIn, equirect_dir, equirect_uv};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/sky");

fn fixture(name: &str) -> Material {
    read_material(&std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()).unwrap()
}

fn sky_in(eye: [f32; 3]) -> SkyIn {
    SkyIn {
        eye,
        sun_direction: [0.0, 0.6, -0.8],
        sun_color: [3.0, 2.5, 2.0],
        camera: [0.0; 3],
        time: 0.0,
    }
}

fn white(_: usize, _: [f32; 2]) -> [f32; 4] {
    [1.0; 4]
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4)
}

#[test]
fn the_procedural_sky_is_a_gradient_with_a_sun_disc() {
    let program = MaterialProgram::compile(&fixture("procedural_sky.material.ron")).unwrap();
    let zenith = sky_radiance(&program, &sky_in([0.0, 1.0, 0.0]), &white);
    assert!(near(zenith, [0.15, 0.3, 0.7]), "{zenith:?}");
    let horizon = sky_radiance(&program, &sky_in([1.0, 0.0, 0.0]), &white);
    assert!(near(horizon, [0.8, 0.7, 0.6]), "{horizon:?}");
    let sun = sky_radiance(&program, &sky_in([0.0, 0.6, -0.8]), &white);
    // At the sun: the gradient at height 0.6 plus the sun's colour.
    let at = |a: f32, b: f32| a + (b - a) * 0.6;
    let want = [at(0.8, 0.15) + 3.0, at(0.7, 0.3) + 2.5, at(0.6, 0.7) + 2.0];
    assert!(near(sun, want), "{sun:?} vs {want:?}");
}

#[test]
fn the_capture_averages_each_texel_of_the_panorama() {
    let program = MaterialProgram::compile(&fixture("procedural_sky.material.ron")).unwrap();
    let (w, h) = (16, 8);
    let texels = sky_texels(&program, &sky_in([0.0, 0.0, -1.0]), &white, (w, h));
    assert_eq!(texels.len(), w * h);
    // The top row looks almost straight up, the bottom row down (the gradient's horizon end).
    assert!(texels[0][2] > 0.6, "{:?}", texels[0]);
    assert!(
        near(texels[w * h - 1], [0.8, 0.7, 0.6]),
        "{:?}",
        texels[w * h - 1]
    );
    for uv in [[0.1, 0.2], [0.5, 0.5], [0.9, 0.7]] {
        let back = equirect_uv(equirect_dir(uv));
        assert!((back[0] - uv[0]).abs() < 1e-4 && (back[1] - uv[1]).abs() < 1e-4);
    }
}

fn fog_in(uvw: [f32; 3]) -> FogIn {
    FogIn {
        world: uvw,
        object: uvw,
        model: IDENTITY4,
        uvw,
        size: [1.0; 3],
        sdf: -0.1,
        camera: [0.0, 0.0, 5.0],
        time: 0.0,
    }
}

#[test]
fn a_fog_material_gives_its_density_albedo_and_emission() {
    let program = MaterialProgram::compile(&fixture("fog_gradient.material.ron")).unwrap();
    let left = fog_point(&program, &fog_in([0.0, 0.5, 0.5]), &white);
    let right = fog_point(&program, &fog_in([1.0, 0.5, 0.5]), &white);
    assert!((left.density - 0.2).abs() < 1e-5, "{left:?}");
    assert!((right.density - 1.0).abs() < 1e-5, "{right:?}");
    assert_eq!(left.albedo, [1.0; 3]);
    assert_eq!(left.emission, [0.0; 3]);
    let plain = MaterialProgram::compile(
        &read_material(
            r#"(nodes: {"m": Slab((base_color: (0.5, 0.25, 1.0, 1.0), emissive: (1.0, 2.0, 3.0), emissive_strength: 2.0))}, root: "m", domain: Fog)"#,
        )
        .unwrap(),
    )
    .unwrap();
    let p = fog_point(&plain, &fog_in([0.5; 3]), &white);
    assert_eq!(p.density, 1.0, "undriven density is 1");
    assert_eq!(p.albedo, [0.5, 0.25, 1.0]);
    assert_eq!(p.emission, [2.0, 4.0, 6.0]);
}
