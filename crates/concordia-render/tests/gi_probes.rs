//! The probe update on the GPU (M4 4.8b): what probes converge to in scenes with known answers.

mod common;

use concordia_assets::{AssetRef, Material, Slab, shapes};
use concordia_core::math::{Mat4, UVec3, Vec3};
use concordia_render::gi::{GiInputs, GiInstance, GiLight, GiProbes, GiScene, GiSun, ProbeGrid};

fn mesh_ref(name: &str) -> AssetRef {
    format!("builtin:mesh/{name}").parse().unwrap()
}

fn mat_ref(name: &str) -> AssetRef {
    format!("asset:0193a1c2-7e40-7000-8000-00006d656d6f#material/{name}")
        .parse()
        .unwrap()
}

fn probes(device: &dyn concordia_rhi::Device) -> GiProbes {
    let compiler = concordia_testkit::shaders::shader_compiler();
    GiProbes::new(device, &compiler).expect("the GI kernels build")
}

/// Six boxes closing the room [-2, 2]³ (walls 0.2 thick), each `material`.
fn room(scene: &mut GiScene, material: &AssetRef) -> Vec<GiInstance> {
    let walls = [
        ([0.0, -2.1, 0.0], [4.4, 0.2, 4.4]),
        ([0.0, 2.1, 0.0], [4.4, 0.2, 4.4]),
        ([-2.1, 0.0, 0.0], [0.2, 4.4, 4.4]),
        ([2.1, 0.0, 0.0], [0.2, 4.4, 4.4]),
        ([0.0, 0.0, -2.1], [4.4, 4.4, 0.2]),
        ([0.0, 0.0, 2.1], [4.4, 4.4, 0.2]),
    ];
    walls
        .iter()
        .enumerate()
        .map(|(i, (at, size))| {
            let mesh = mesh_ref(&format!("wall{i}"));
            scene.add_mesh(&mesh, &shapes::cube(*size)).unwrap();
            GiInstance {
                mesh,
                material: material.clone(),
                world: Mat4::from_translation(Vec3::from(*at)),
            }
        })
        .collect()
}

#[test]
fn gi_furnace_test_no_energy_gain() {
    let Some(device) = common::device() else {
        return;
    };
    // Every wall emits 1 nit and reflects half: the infinite-bounce radiance is 1 / (1 − ½) = 2,
    // so every probe's irradiance, in every direction, converges to π · 2 and never exceeds it.
    let mut scene = GiScene::default();
    let glow = mat_ref("furnace");
    scene.add_material(
        &glow,
        &Material::from_slab(Slab {
            base_color: [0.5, 0.5, 0.5, 1.0],
            metallic: 0.0,
            emissive: [1.0, 1.0, 1.0],
            emissive_strength: 1.0,
            ..Default::default()
        }),
    );
    let instances = room(&mut scene, &glow);
    scene.update(&instances);
    let mut gi = probes(device.as_ref());
    let grid = ProbeGrid {
        origin: Vec3::splat(-1.0),
        counts: UVec3::splat(3),
        spacing: 1.0,
    };
    let expected = std::f32::consts::PI * 2.0;
    let mut low = f32::INFINITY;
    for frame in 0..120 {
        let inputs = GiInputs {
            grid,
            rays: 128,
            frame,
            ..Default::default()
        };
        gi.update(device.as_ref(), &scene, &inputs).unwrap();
        if frame >= 100 {
            for probe in 0..27 {
                for e in gi.irradiance(device.as_ref(), probe).unwrap() {
                    for c in e.to_array() {
                        assert!(c <= expected * 1.02, "energy gained: {c} > {expected}");
                        low = low.min(c);
                    }
                }
            }
        }
    }
    assert!(low >= expected * 0.9, "converged to {low}, not {expected}");
}

#[test]
fn probes_see_a_sunlit_floor_and_its_shadow() {
    let Some(device) = common::device() else {
        return;
    };
    // A white floor (albedo 0.8) under a sun of 1000 lux from straight above; a roof over x < 0.
    let mut scene = GiScene::default();
    let white = mat_ref("white");
    scene.add_material(
        &white,
        &Material::from_slab(Slab {
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            ..Default::default()
        }),
    );
    scene
        .add_mesh(&mesh_ref("floor"), &shapes::cube([200.0, 0.2, 200.0]))
        .unwrap();
    scene
        .add_mesh(&mesh_ref("roof"), &shapes::cube([100.0, 0.2, 200.0]))
        .unwrap();
    let place = |mesh: &str, at: [f32; 3]| GiInstance {
        mesh: mesh_ref(mesh),
        material: white.clone(),
        world: Mat4::from_translation(Vec3::from(at)),
    };
    // The roof's top is lit too, but probes under it see only its dark underside and the floor.
    scene.update(&[
        place("floor", [0.0, -0.1, 0.0]),
        place("roof", [-50.0, 6.0, 0.0]),
    ]);
    let mut gi = probes(device.as_ref());
    // A row of probes 1 m above the floor, 4 m apart: the first under the roof (x = -4), the
    // last in the sun far from it (x = 56), so its upper half sees only sky. (Spacing matters:
    // relocation keeps probes 0.2 spacings from surfaces.)
    let grid = ProbeGrid {
        origin: Vec3::new(-4.0, 1.0, 0.0),
        counts: UVec3::new(16, 1, 1),
        spacing: 4.0,
    };
    for frame in 0..60 {
        let inputs = GiInputs {
            grid,
            rays: 256,
            frame,
            sun: Some(GiSun {
                direction: Vec3::NEG_Y,
                illuminance: Vec3::splat(1000.0),
            }),
            ..Default::default()
        };
        gi.update(device.as_ref(), &scene, &inputs).unwrap();
    }
    // The texel looking straight down sees the lit floor: E = π · (ρ/π · E_sun) = 800 lux.
    // Looking up it sees the black sky: the texel nearest +Y leans 8° off it, so its lobe catches
    // a sliver of floor at the horizon, about (1 − cos 8°) / 2 ≈ 0.5% of 800.
    let down = concordia_render::gi::octa::texel_of(Vec3::NEG_Y, 8);
    let up = concordia_render::gi::octa::texel_of(Vec3::Y, 8);
    let texel = |e: &[Vec3], t: concordia_core::math::UVec2| e[(t.y * 8 + t.x) as usize];
    // By world cell (slots are cells modulo the counts since 4.8d's scrolling): x = -4 is cell -1,
    // x = 56 is cell 14.
    let sunny = gi
        .irradiance(device.as_ref(), gi.probe_at(&grid, [14, 0, 0]).unwrap())
        .unwrap();
    let shaded = gi
        .irradiance(device.as_ref(), gi.probe_at(&grid, [-1, 0, 0]).unwrap())
        .unwrap();
    let lit = texel(&sunny, down).x;
    assert!((lit - 800.0).abs() < 80.0, "sunlit floor: {lit}");
    let sky = texel(&sunny, up).x;
    assert!(sky < 0.02 * lit, "the sky is black: {sky}");
    let dark = texel(&shaded, down).x;
    assert!(
        dark < 0.3 * lit,
        "the roof shades the floor: {dark} vs {lit}"
    );
}

/// A spell light appearing over a dark floor: probes near it reach 90% of their converged
/// irradiance within 4 updates (the light event), and with the light steady they hold within
/// ±1% (`adaptive_hysteresis_reacts_within_4_frames_to_spell_light`, the GPU half). Open ground,
/// not a closed room: each update adds one bounce, so in a room of 70% walls (converged ≈ 3.3 ×
/// the first bounce) no update scheme reaches 90% in four.
#[test]
fn adaptive_hysteresis_reacts_within_4_frames_to_spell_light() {
    let Some(device) = common::device() else {
        return;
    };
    let mut scene = GiScene::default();
    let white = mat_ref("white");
    scene.add_material(
        &white,
        &Material::from_slab(Slab {
            base_color: [0.7, 0.7, 0.7, 1.0],
            metallic: 0.0,
            ..Default::default()
        }),
    );
    scene
        .add_mesh(&mesh_ref("ground"), &shapes::cube([40.0, 0.2, 40.0]))
        .unwrap();
    scene.update(&[GiInstance {
        mesh: mesh_ref("ground"),
        material: white.clone(),
        world: Mat4::from_translation(Vec3::new(0.0, -1.1, 0.0)),
    }]);
    let mut gi = probes(device.as_ref());
    let grid = ProbeGrid {
        origin: Vec3::new(-1.0, 0.0, -1.0),
        counts: UVec3::new(3, 1, 3),
        spacing: 1.0,
    };
    let light = GiLight {
        position: Vec3::new(0.5, 0.5, 0.5),
        range: 10.0,
        direction: Vec3::NEG_Y,
        intensity: Vec3::splat(200.0),
        spot: (0.0, 1.0),
        shadow_near: None,
        falloff_exponent: 2.0,
    };
    let inputs = |frame: u32, lit: bool, event: bool| GiInputs {
        grid,
        frame,
        lights: if lit { vec![light] } else { Vec::new() },
        light_events: if event {
            vec![light.position]
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    // Dark and settled.
    for f in 0..20 {
        gi.update(device.as_ref(), &scene, &inputs(f, false, false))
            .unwrap();
    }
    // The probe at the centre (world cell (0, 0, 0)), its mean irradiance over all texels.
    let centre = gi.probe_at(&grid, [0, 0, 0]).unwrap();
    let mean = |gi: &GiProbes| {
        let e = gi.irradiance(device.as_ref(), centre).unwrap();
        e.iter().map(|c| c.x).sum::<f32>() / e.len() as f32
    };
    let mut after = Vec::new();
    for f in 20..24 {
        gi.update(device.as_ref(), &scene, &inputs(f, true, f == 20))
            .unwrap();
        after.push(mean(&gi));
    }
    // Converge with the light steady, then watch it hold.
    for f in 24..160 {
        gi.update(device.as_ref(), &scene, &inputs(f, true, false))
            .unwrap();
    }
    let converged = mean(&gi);
    let mut drift = 0.0f32;
    for f in 160..200 {
        gi.update(device.as_ref(), &scene, &inputs(f, true, false))
            .unwrap();
        drift = drift.max((mean(&gi) / converged - 1.0).abs());
    }
    println!("after the light: {after:?}; converged {converged}; drift {drift}");
    assert!(
        after[3] >= 0.9 * converged,
        "90% within 4 updates: {after:?} of {converged}"
    );
    assert!(drift <= 0.01, "steady within ±1%: {drift}");
}

/// Moving the lattice by whole cells scrolls it (M4 4.8d): probes still inside keep what they
/// learned (no reset, no warm-up); only the cells that entered start over.
#[test]
fn scrolling_keeps_probes_that_stay_in_the_volume() {
    let Some(device) = common::device() else {
        return;
    };
    let mut scene = GiScene::default();
    let glow = mat_ref("furnace");
    scene.add_material(
        &glow,
        &Material::from_slab(Slab {
            base_color: [0.5, 0.5, 0.5, 1.0],
            metallic: 0.0,
            emissive: [1.0, 1.0, 1.0],
            emissive_strength: 1.0,
            ..Default::default()
        }),
    );
    let instances = room(&mut scene, &glow);
    scene.update(&instances);
    let mut gi = probes(device.as_ref());
    let at = |x: f32| ProbeGrid {
        origin: Vec3::new(x, -1.0, -1.0),
        counts: UVec3::splat(3),
        spacing: 1.0,
    };
    for frame in 0..60 {
        let inputs = GiInputs {
            grid: at(-1.0),
            frame,
            ..Default::default()
        };
        gi.update(device.as_ref(), &scene, &inputs).unwrap();
    }
    // The probe at world cell (0, 0, 0) before and after the lattice moves +1 cell in x.
    let centre = |gi: &GiProbes, grid: &ProbeGrid| {
        let e = gi
            .irradiance(device.as_ref(), gi.probe_at(grid, [0, 0, 0]).unwrap())
            .unwrap();
        e.iter().map(|c| c.x).sum::<f32>() / e.len() as f32
    };
    let before = centre(&gi, &at(-1.0));
    assert!(
        !gi.resets_for(&at(0.0)),
        "a move by whole cells scrolls, not resets"
    );
    gi.update(
        device.as_ref(),
        &scene,
        &GiInputs {
            grid: at(0.0),
            frame: 60,
            ..Default::default()
        },
    )
    .unwrap();
    let after = centre(&gi, &at(0.0));
    assert!(
        (after / before - 1.0).abs() < 0.02,
        "kept: {before} → {after}"
    );
    // A cell that left the lattice is gone; one that entered (x = 2) has a probe of its own.
    assert!(gi.probe_at(&at(0.0), [-1, 0, 0]).is_none());
    assert!(gi.probe_at(&at(0.0), [2, 0, 0]).is_some());
    // Counts or spacing changing still resets.
    let denser = ProbeGrid {
        spacing: 0.5,
        ..at(0.0)
    };
    assert!(gi.resets_for(&denser));
}

/// A 5 × 3 × 5 lattice (spacing 1, x and z in [-2, 2], y in [0, 2]) over a floor, with a 0.3 m
/// wall at x = `wall_x`; settled with relocation on. Returns the probes, scene and wall material.
fn settled_lattice(
    device: &dyn concordia_rhi::Device,
    wall_x: f32,
) -> (GiProbes, GiScene, Vec<GiInstance>, ProbeGrid) {
    let mut scene = GiScene::default();
    let grey = mat_ref("grey");
    scene.add_material(&grey, &Material::from_slab(Slab::default()));
    scene
        .add_mesh(&mesh_ref("floor"), &shapes::cube([8.0, 0.2, 8.0]))
        .unwrap();
    scene
        .add_mesh(&mesh_ref("wall"), &shapes::cube([0.3, 4.0, 6.0]))
        .unwrap();
    let instances = vec![
        GiInstance {
            mesh: mesh_ref("floor"),
            material: grey.clone(),
            world: Mat4::from_translation(Vec3::new(0.0, -0.6, 0.0)),
        },
        GiInstance {
            mesh: mesh_ref("wall"),
            material: grey,
            world: Mat4::from_translation(Vec3::new(wall_x, 1.0, 0.0)),
        },
    ];
    scene.update(&instances);
    let grid = ProbeGrid {
        origin: Vec3::new(-2.0, 0.0, -2.0),
        counts: UVec3::new(5, 3, 5),
        spacing: 1.0,
    };
    let mut gi = probes(device);
    for frame in 0..12 {
        let inputs = GiInputs {
            grid,
            rays: 64,
            frame,
            relocate: true,
            ..Default::default()
        };
        gi.update(device, &scene, &inputs).unwrap();
    }
    (gi, scene, instances, grid)
}

/// Slides the wall to x = 0 and runs `updates` updates with the scene's changed bounds marked.
fn slide_wall(
    device: &dyn concordia_rhi::Device,
    (gi, scene, instances, grid): (&mut GiProbes, &mut GiScene, &mut [GiInstance], ProbeGrid),
    updates: u32,
) {
    instances[1].world = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
    let changed = scene.update(instances).changed;
    assert!(!changed.is_empty(), "the move is reported");
    for frame in 0..updates {
        let inputs = GiInputs {
            grid,
            rays: 64,
            frame: 100 + frame,
            relocate: false,
            moved: changed.clone(),
            ..Default::default()
        };
        gi.update(device, scene, &inputs).unwrap();
    }
}

/// M9 9.0b5: a wall slides onto the lattice's x = 0 column; those probes end outside it.
#[test]
fn probes_relocate_after_a_wall_moves_into_them() {
    let Some(device) = common::device() else {
        return;
    };
    let (mut gi, mut scene, mut instances, grid) = settled_lattice(device.as_ref(), 6.0);
    slide_wall(
        device.as_ref(),
        (&mut gi, &mut scene, &mut instances, grid),
        8,
    );
    let states = gi.probe_states(device.as_ref()).unwrap();
    for y in 0..3 {
        for z in -2..=2 {
            let probe = gi.probe_at(&grid, [0, y, z]).unwrap();
            let x = states[probe as usize].x;
            assert!(
                x.abs() > 0.15,
                "probe (0, {y}, {z}) left the wall: offset x {x}"
            );
        }
    }
}

/// Probes away from the moved wall's bounds (grown by a spacing) keep their offsets bit for bit.
#[test]
fn relocation_after_a_move_is_local() {
    let Some(device) = common::device() else {
        return;
    };
    let (mut gi, mut scene, mut instances, grid) = settled_lattice(device.as_ref(), 6.0);
    let before = gi.probe_states(device.as_ref()).unwrap();
    slide_wall(
        device.as_ref(),
        (&mut gi, &mut scene, &mut instances, grid),
        8,
    );
    let after = gi.probe_states(device.as_ref()).unwrap();
    for x in [-2, 2] {
        for y in 0..3 {
            for z in -2..=2 {
                let probe = gi.probe_at(&grid, [x, y, z]).unwrap() as usize;
                assert_eq!(
                    before[probe].to_array().map(f32::to_bits),
                    after[probe].to_array().map(f32::to_bits),
                    "probe ({x}, {y}, {z}) is untouched"
                );
            }
        }
    }
}

/// Probes that take turns light a scene the same whether only the turn's probes are dispatched or
/// all are and the rest skip (a light event far away asks for that), on a lattice whose rows don't
/// divide into turns, with something moving; and every probe gets its turn.
#[test]
fn probes_taking_turns_match_a_full_dispatch() {
    let Some(device) = common::device() else {
        return;
    };
    let grid = ProbeGrid {
        origin: Vec3::new(-1.5, -1.0, -1.25),
        counts: UVec3::new(7, 5, 6),
        spacing: 0.5,
    };
    let light = |events: Vec<Vec3>| {
        let mut scene = GiScene::default();
        let glow = mat_ref("glow");
        let slab = Slab {
            base_color: [0.5, 0.5, 0.5, 1.0],
            metallic: 0.0,
            emissive: [1.0, 1.0, 1.0],
            emissive_strength: 1.0,
            ..Default::default()
        };
        scene.add_material(&glow, &Material::from_slab(slab));
        let room = room(&mut scene, &glow);
        scene.update(&room);
        let mut gi = probes(device.as_ref());
        for frame in 0..24 {
            let inputs = GiInputs {
                grid,
                rays: 32,
                frame,
                turns: 4,
                light_events: events.clone(),
                moved: vec![(Vec3::splat(-0.3), Vec3::splat(0.3))],
                ..Default::default()
            };
            gi.update(device.as_ref(), &scene, &inputs).unwrap();
        }
        (0..grid.counts.element_product())
            .map(|p| gi.irradiance(device.as_ref(), p).unwrap())
            .collect::<Vec<_>>()
    };
    let (turns, full) = (light(Vec::new()), light(vec![Vec3::splat(1e6)]));
    for (probe, (a, b)) in turns.iter().zip(&full).enumerate() {
        assert!(a.iter().all(|e| e.x > 0.0), "probe {probe} never updated");
        assert_eq!(a, b, "probe {probe}");
    }
}

/// Light beside a lamp stays steady: a probe's few rays find the lit surfaces around it only now
/// and then, and mustn't make its light jump from update to update, nor settle too dark (M19).
#[test]
fn light_beside_a_lamp_stays_steady() {
    let Some(device) = common::device() else {
        return;
    };
    let grey = mat_ref("grey");
    let mut scene = GiScene::default();
    scene.add_material(&grey, &Material::from_slab(Slab::default()));
    let mut post = |name: &str, size: [f32; 3], at: Vec3| {
        let mesh = mesh_ref(name);
        scene.add_mesh(&mesh, &shapes::cube(size)).unwrap();
        GiInstance {
            mesh,
            material: grey.clone(),
            world: Mat4::from_translation(at),
        }
    };
    let instances = [
        post("ground", [20.0, 0.2, 20.0], Vec3::new(0.0, -0.1, 0.0)),
        post("cap", [0.5, 0.1, 0.5], Vec3::new(0.0, 3.1, 0.0)),
    ];
    scene.update(&instances);
    let lamp = GiLight {
        position: Vec3::new(0.0, 2.95, 0.0),
        range: 14.0,
        direction: Vec3::NEG_Y,
        intensity: Vec3::splat(300.0),
        spot: (0.0, 1.0),
        shadow_near: Some(0.05),
        falloff_exponent: 2.0,
    };
    let grid = ProbeGrid {
        origin: Vec3::new(-3.0, 0.75, -3.0),
        counts: UVec3::new(5, 3, 5),
        spacing: 1.5,
    };
    // Each probe's light over the last updates: its mean, and its largest change between updates.
    let settle = |rays: u32| {
        let mut gi = probes(device.as_ref());
        let mut last = Vec::<f32>::new();
        let mut sums = vec![0.0f32; grid.counts.element_product() as usize];
        let mut worst = 0.0f32;
        for frame in 0..480 {
            let inputs = GiInputs {
                grid,
                rays,
                frame,
                lights: vec![lamp],
                turns: 4,
                relocate: frame < 40,
                ..Default::default()
            };
            gi.update(device.as_ref(), &scene, &inputs).unwrap();
            if frame < 320 {
                continue;
            }
            let light: Vec<f32> = (0..grid.counts.element_product())
                .map(|p| {
                    let e = gi.irradiance(device.as_ref(), p).unwrap();
                    e.iter().map(|e| e.x).sum::<f32>() / e.len() as f32
                })
                .collect();
            for (now, before) in light.iter().zip(&last) {
                worst = worst.max((now - before).abs() / now.max(*before));
            }
            sums.iter_mut()
                .zip(&light)
                .for_each(|(s, l)| *s += l / 160.0);
            last = light;
        }
        (sums, worst)
    };
    let ((few, worst), (many, _)) = (settle(128), settle(512));
    let level = few.iter().sum::<f32>() / many.iter().sum::<f32>();
    println!("the largest change between updates: {worst:.4}; brightness {level:.3} of the truth");
    assert!(worst < 0.05, "a probe's light jumped by {worst}");
    assert!(
        (level - 1.0).abs() < 0.05,
        "light settles at {level} of the truth"
    );
}

/// Lighting a lamp or its burning out changes the light around it once, without back and forth
/// (M19).
#[test]
fn light_changes_smoothly_when_a_lamp_switches() {
    let Some(device) = common::device() else {
        return;
    };
    let grey = mat_ref("grey");
    let mut scene = GiScene::default();
    scene.add_material(&grey, &Material::from_slab(Slab::default()));
    let mut block = |name: &str, size: [f32; 3], at: Vec3| {
        let mesh = mesh_ref(name);
        scene.add_mesh(&mesh, &shapes::cube(size)).unwrap();
        GiInstance {
            mesh,
            material: grey.clone(),
            world: Mat4::from_translation(at),
        }
    };
    let instances = [
        block("ground", [20.0, 0.2, 20.0], Vec3::new(0.0, -0.1, 0.0)),
        block("cap", [0.5, 0.1, 0.5], Vec3::new(1.5, 3.1, 0.0)),
        block("other_cap", [0.5, 0.1, 0.5], Vec3::new(-1.5, 3.1, 0.0)),
        block("wall", [6.0, 4.0, 0.2], Vec3::new(0.0, 2.0, -3.5)),
    ];
    scene.update(&instances);
    let lamp = |x: f32, intensity: f32| GiLight {
        position: Vec3::new(x, 2.95, 0.0),
        range: 14.0,
        direction: Vec3::NEG_Y,
        intensity: Vec3::splat(intensity),
        spot: (0.0, 1.0),
        shadow_near: Some(0.05),
        falloff_exponent: 2.0,
    };
    let grid = ProbeGrid {
        origin: Vec3::new(-3.0, 0.75, -3.0),
        counts: UVec3::new(5, 3, 5),
        spacing: 1.5,
    };
    let count = grid.counts.element_product();
    // The frames a switch is watched for.
    const SHOWN: usize = 40;
    const SWITCH: u32 = 240;
    // Each probe's light from the frame before the second lamp goes from `from` to `to`, and its
    // settled light long after.
    let switch = |from: f32, to: f32, seed: u32| {
        let mut gi = probes(device.as_ref());
        let mut switching = Vec::<Vec<f32>>::new();
        let mut settled = vec![0.0f32; count as usize];
        for frame in 0..600 {
            let now = if frame < SWITCH { from } else { to };
            let inputs = GiInputs {
                grid,
                rays: 128,
                frame: frame + seed,
                lights: vec![lamp(-1.5, 300.0), lamp(1.5, now)],
                light_changes: match frame {
                    SWITCH => vec![(Vec3::new(1.5, 2.95, 0.0), 14.0)],
                    _ => Vec::new(),
                },
                turns: 4,
                relocate: frame < 40,
                ..Default::default()
            };
            gi.update(device.as_ref(), &scene, &inputs).unwrap();
            let shown = frame + 1 >= SWITCH && switching.len() <= SHOWN;
            if !shown && frame < 560 {
                continue;
            }
            let probes = gi.irradiances(device.as_ref()).unwrap();
            let light = probes[..count as usize]
                .iter()
                .map(|e| e.iter().map(|e| e.x).sum::<f32>() / e.len() as f32);
            match shown {
                true => switching.push(light.collect()),
                false => settled
                    .iter_mut()
                    .zip(light)
                    .for_each(|(s, l)| *s += l / 40.0),
            }
        }
        (switching, settled)
    };
    for (name, from, to) in [("lit", 0.0, 300.0), ("out", 300.0, 0.0)] {
        // Per probe, how far its light went back and forth rather than straight to its new level;
        // and how much of the change is still to come after half a second.
        let (mut wobble, mut worst, mut left) = (0.0f32, 0.0f32, 0.0f32);
        let seeds = [0, 10_000, 20_000];
        for seed in seeds {
            let (switching, settled) = switch(from, to, seed);
            for p in 0..count as usize {
                let steps = switching.windows(2).map(|w| w[1][p] - w[0][p]);
                let path: f32 = steps.map(f32::abs).sum();
                let straight = (switching[SHOWN][p] - switching[0][p]).abs();
                let back = (path - straight) / settled[p];
                wobble += back / (count as usize * seeds.len()) as f32;
                worst = worst.max(back);
            }
            let total = |f: &[f32]| f.iter().sum::<f32>();
            let gap = |f: &[f32]| (total(f) - total(&settled)).abs();
            left += gap(&switching[30]) / gap(&switching[0]) / seeds.len() as f32;
        }
        println!("{name}: back and forth {wobble:.4}, worst {worst:.4}; {left:.3} left after 30");
        assert!(
            wobble < 0.01,
            "{name}: light goes back and forth by {wobble}"
        );
        assert!(
            worst < 0.15,
            "{name}: a probe goes back and forth by {worst}"
        );
        assert!(left < 0.1, "{name}: {left} of the change is left");
    }
}
