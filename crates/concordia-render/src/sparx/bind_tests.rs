//! 11.10b: data interfaces bound into the GPU simulation: depth and SDF collision, a gameplay
//! field reaching particles on its tick's frame, `PerDistance` spawning, and the reference
//! simulator's interface mirrors against the GPU.

use std::collections::BTreeMap;

use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::{
    BufferDesc, BufferUsage, Command, Device, Format, MemoryLocation, Texture, TextureDesc,
    TextureDimension, TextureUsage,
};
use concordia_sparx::codegen::{KernelInputs, ModuleCode};
use concordia_sparx::engine::fixed_seed;
use concordia_sparx::format::{ParamValue, Value};
use concordia_sparx::interface::{
    FrameData, InstanceInputs, SceneDepthInputs, SdfClipLevel, SdfClipmapInputs,
};
use concordia_sparx::module::read_module;
use concordia_sparx::reference::ReferenceRun;

use super::bind::InterfaceResources;
use super::sim::{DefinitionId, FrameInput};
use super::tests::{
    DT, Rig, SliceState, compare, compare_emitter, effect, instance, module, rig, steps,
};
use crate::test_gpu;

/// A bindless sampled R32Float texture (2D, or 3D with `size[2] > 1`) holding `values`.
fn r32_texture(device: &dyn Device, size: [u32; 3], values: &[f32]) -> Texture {
    use std::num::{NonZeroU32, NonZeroU64};
    let texture = device
        .create_texture(&TextureDesc {
            width: NonZeroU32::new(size[0]).unwrap(),
            height: NonZeroU32::new(size[1]).unwrap(),
            depth: NonZeroU32::new(size[2]).unwrap(),
            dimension: match size[2] {
                1 => TextureDimension::D2,
                _ => TextureDimension::D3,
            },
            format: Format::R32Float,
            usage: TextureUsage::SAMPLED | TextureUsage::BINDLESS | TextureUsage::COPY_DST,
            label: "sparx interface test".into(),
            ..TextureDesc::default()
        })
        .unwrap();
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let staging = device
        .create_buffer(&BufferDesc {
            size: NonZeroU64::new(bytes.len() as u64).unwrap(),
            usage: BufferUsage::COPY_SRC,
            memory: MemoryLocation::Upload,
            label: "sparx interface test staging".into(),
        })
        .unwrap();
    device.write_buffer(staging, 0, &bytes).unwrap();
    test_gpu::run_commands(
        device,
        [Command::CopyBufferToTexture {
            src: staging,
            offset: 0,
            bytes_per_row: size[0] * 4,
            dst: texture,
            mip: 0,
            region: None,
        }],
    );
    device.destroy_buffer(staging);
    texture
}

/// A perspective view from `eye` toward `at`, and its depth image (`size`²) of the plane y = 0
/// (far depth where the view doesn't see it).
fn plane_view(eye: Vec3, at: Vec3, size: u32) -> SceneDepthInputs {
    let view = look_at_mat4(eye, at, Vec3::Y);
    let view_proj = directx::perspective(1.0, 1.0, 0.1, 50.0) * view;
    let inverse = view_proj.inverse();
    let mut texels = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let uv = [
                (x as f32 + 0.5) / size as f32,
                (y as f32 + 0.5) / size as f32,
            ];
            let ndc =
                |z: f32| inverse.project_point3(Vec3::new(uv[0] * 2.0 - 1.0, 1.0 - uv[1] * 2.0, z));
            let (near, far) = (ndc(0.0), ndc(1.0));
            let dir = far - near;
            let t = -near.y / dir.y;
            texels.push(match dir.y < 0.0 && t > 0.0 && t < 1.0 {
                true => view_proj.project_point3(near + dir * t).z,
                false => 1.0,
            });
        }
    }
    SceneDepthInputs {
        width: size,
        height: size,
        view_proj,
        camera: eye.to_array(),
        cpu: Some(concordia_sparx::interface::DepthImage {
            width: size,
            height: size,
            texels,
        }),
    }
}

/// One clipmap level over [-2, 2]³ (voxel 0.25 m, 16³) holding the plane y = 0's distance.
fn floor_clipmap() -> SdfClipmapInputs {
    let (voxel, res) = (0.25f32, 16u32);
    let mut values = vec![0.0; (res * res * res) as usize];
    for w in -8i32..8 {
        let i = w.rem_euclid(res as i32) as u32;
        let y = (w as f32 + 0.5) * voxel;
        for z in 0..res {
            for x in 0..res {
                values[((z * res + i) * res + x) as usize] = y;
            }
        }
    }
    SdfClipmapInputs {
        levels: vec![SdfClipLevel {
            voxel,
            res,
            trunc: 2.0,
            lo: [-2.0; 3],
            hi: [2.0; 3],
            cpu: Some(values),
        }],
    }
}

/// The frame's GPU side of `data`: its depth image and clipmap levels uploaded.
struct GpuFrame {
    data: FrameData,
    depth: Option<Texture>,
    sdf: Option<(Texture, concordia_rhi::Buffer)>,
    textures: BTreeMap<String, Texture>,
}

impl GpuFrame {
    fn new(device: &dyn Device, data: FrameData) -> Self {
        let depth = data.depth.as_ref().map(|d| {
            let image = d.cpu.as_ref().unwrap();
            r32_texture(device, [d.width, d.height, 1], &image.texels)
        });
        let sdf = data.sdf.as_ref().map(|s| {
            let l = &s.levels[0];
            let t = r32_texture(device, [l.res; 3], l.cpu.as_ref().unwrap());
            let rows = s.level_rows(&[device.texture_index(t).unwrap().0]);
            let bytes: Vec<u8> = rows.iter().flat_map(|w| w.to_le_bytes()).collect();
            (
                t,
                concordia_rhi::transfer::upload(device, &bytes, "test clipmap rows").unwrap(),
            )
        });
        Self {
            data,
            depth,
            sdf,
            textures: BTreeMap::new(),
        }
    }

    fn resources(&self) -> InterfaceResources<'_> {
        InterfaceResources {
            data: &self.data,
            scene_depth: self.depth,
            sdf_levels: self.sdf.map(|(_, b)| b),
            textures: &self.textures,
        }
    }

    fn destroy(self, device: &dyn Device) {
        if let Some(t) = self.depth {
            device.destroy_texture(t);
        }
        if let Some((t, b)) = self.sdf {
            device.destroy_texture(t);
            device.destroy_buffer(b);
        }
    }
}

fn y_of(p: &BTreeMap<String, Value>) -> f32 {
    match p["position"] {
        Value::Float3(v) => v[1],
        other => panic!("position is {other:?}"),
    }
}

/// Runs `def` for `ticks` (4 steps a frame) with `frame`'s interfaces; returns slice 0 after
/// every frame.
fn simulate(rig: &mut Rig, def: DefinitionId, frame: &GpuFrame, ticks: u64) -> Vec<SliceState> {
    let params = BTreeMap::new();
    let resources = frame.resources();
    let mut out = Vec::new();
    let mut tick = 1;
    while tick <= ticks {
        let n = (ticks + 1 - tick).min(4);
        rig.run(&FrameInput {
            steps: &steps(tick, n),
            instances: &[instance(1, def, &params)],
            view_proj: None,
            interfaces: Some(&resources),
        });
        out.push(rig.read(def).remove(0));
        tick += n;
    }
    out
}

/// A burst of `count` particles in a ball around `center`, falling under gravity, then `collide`.
fn falling(center: [f32; 3], up: f32, collide: &str) -> concordia_sparx::Effect {
    effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 256,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 3.0, 2.0)), spawn: [Burst(at: 0.0, count: 200)],
           spawn_stack: [{}, {}, {}],
           update_stack: [{}, {collide}]) }})"#,
        module(
            "spawn_sphere",
            &format!(
                "\"radius\": Lit(F32(0.3)), \"center\": Lit(Float3(({}, {}, {})))",
                center[0], center[1], center[2]
            )
        ),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(10.0)), \"longest\": Lit(F32(10.0))"
        ),
        module(
            "init_velocity_cone",
            &format!(
                "\"slowest\": Lit(F32({up})), \"fastest\": Lit(F32({up})), \"angle\": Lit(F32(0.3))"
            )
        ),
        module("gravity", ""),
    ))
}

#[test]
fn depth_collision_bounces_off_a_plane() {
    let Some(mut rig) = rig() else {
        return;
    };
    // The camera sees the floor under the particles; one depth texel there spans about
    // 2·d·tan(0.5) / 256 of the plane at distance d ≈ 5 m.
    let size = 256;
    let frame = GpuFrame::new(
        rig.device.as_ref(),
        FrameData {
            depth: Some(plane_view(Vec3::new(0.0, 3.0, 4.0), Vec3::ZERO, size)),
            ..FrameData::default()
        },
    );
    let texel = 2.0 * 5.0 * 0.5f32.tan() / size as f32;
    let effect = falling(
        [0.0, 1.0, 0.0],
        1.0,
        &module(
            "collide_depth",
            "\"restitution\": Lit(F32(0.5)), \"friction\": Lit(F32(0.1)), \"thickness\": Lit(F32(0.5))",
        ),
    );
    let def = rig.define(&effect);
    let states = simulate(&mut rig, def, &frame, 180);
    // A bounce: particles once moving down move up after reaching the floor.
    let bounced = states.iter().any(|s| {
        s.particles
            .iter()
            .any(|(_, p)| y_of(p) < 0.2 && matches!(p["velocity"], Value::Float3(v) if v[1] > 0.5))
    });
    assert!(bounced, "nothing bounced off the floor");
    // At rest (3 s), every particle lies on the analytic plane within one depth texel (plus the
    // one step of fall the glue moves after the stack).
    let landing = (1.0f32 + 2.0 * 9.8 * 1.3).sqrt();
    let lowest = states
        .iter()
        .flat_map(|s| s.particles.iter().map(|(_, p)| y_of(p)))
        .fold(f32::INFINITY, f32::min);
    assert!(
        lowest >= -(landing * DT + texel),
        "a particle went through: {lowest}"
    );
    let last = states.last().unwrap();
    assert_eq!(last.particles.len(), 200);
    let slack = texel + 9.8 * DT * DT;
    for (_, p) in &last.particles {
        let y = y_of(p);
        assert!(
            y.abs() <= slack,
            "y {y} is more than {slack} from the floor"
        );
    }
    frame.destroy(rig.device.as_ref());
}

#[test]
fn sdf_collision_bounces_off_geometry_outside_the_view() {
    let Some(mut rig) = rig() else {
        return;
    };
    // The camera looks up, away from the floor: last frame's depth holds nothing of it.
    let up_view = plane_view(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 10.0, 0.5), 64);
    assert!(
        up_view
            .cpu
            .as_ref()
            .unwrap()
            .texels
            .iter()
            .all(|&z| z == 1.0),
        "the floor is off screen"
    );
    let frame = GpuFrame::new(
        rig.device.as_ref(),
        FrameData {
            depth: Some(up_view),
            sdf: Some(floor_clipmap()),
            ..FrameData::default()
        },
    );
    let lowest = |states: &[SliceState]| {
        states
            .iter()
            .flat_map(|s| s.particles.iter().map(|(_, p)| y_of(p)))
            .fold(f32::INFINITY, f32::min)
    };
    let depth = falling(
        [0.0, 0.6, 0.0],
        2.0,
        &module("collide_depth", "\"restitution\": Lit(F32(0.4))"),
    );
    let def = rig.define(&depth);
    let through = lowest(&simulate(&mut rig, def, &frame, 120));
    assert!(through < -1.0, "scene_depth can't see the floor: {through}");

    let sdf = falling(
        [0.0, 0.6, 0.0],
        2.0,
        &module("collide_sdf", "\"restitution\": Lit(F32(0.4))"),
    );
    let def = rig.define(&sdf);
    let states = simulate(&mut rig, def, &frame, 180);
    // No particle passes the floor by more than the one step it falls after the stack runs (at
    // most its landing speed, √(2² + 2·9.8·0.9) m/s, times dt).
    let landing = (4.0f32 + 2.0 * 9.8 * 0.9).sqrt();
    let held = lowest(&states);
    assert!(
        held >= -landing * DT,
        "scene_sdf let a particle through: {held}"
    );
    // At rest, they lie on it within the field's filtering (exact on a plane up to the 8-bit
    // trilinear weights: 1/256 of a voxel) plus a resting particle's hop: one step of fall below
    // the floor before the push-out, and the restitution's rebound above it.
    let slack = 0.25 / 256.0 + 2.0 * 9.8 * DT * DT;
    for (_, p) in &states.last().unwrap().particles {
        let y = y_of(p);
        assert!(
            y.abs() <= slack,
            "y {y} is more than {slack} from the floor"
        );
    }
    let bounced = states.iter().any(|s| {
        s.particles
            .iter()
            .any(|(_, p)| y_of(p) < 0.2 && matches!(p["velocity"], Value::Float3(v) if v[1] > 0.3))
    });
    assert!(bounced, "nothing bounced off the off-screen floor");
    frame.destroy(rig.device.as_ref());
}

/// A gameplay component the effect binds to.
#[derive(
    Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
)]
#[serde(deny_unknown_fields)]
struct Heat {
    /// How hot.
    level: f32,
}

#[test]
fn game_param_binding_follows_a_component_field() {
    use concordia_sparx::engine::{EffectCull, EffectInstance, VfxEffect, VfxRuntime};
    use concordia_terra::World;

    let Some(mut rig) = rig() else {
        return;
    };
    // `heat` reaches particles two ways: a `Param` argument (the parameter block) and the
    // `game_params` interface's API.
    let probe = ModuleCode {
        name: "heat_probe".to_owned(),
        file: "assets/vfx/modules/heat_probe.slang".to_owned(),
        descriptor: read_module(
            r#"ModuleDescriptor(doc: "Records the heat.", interfaces: ["game_params"],
               params: { "heat": (ty: F32, default: F32(0.0), range: None, doc: "The heat.") },
               reads: {}, stages: [Update], writes: { "h": F32, "g": F32 })"#,
        )
        .unwrap(),
        source: "void heat_probe(in HeatProbeReads r, inout HeatProbeWrites w, HeatProbeParams p, SparxCtx ctx)\n{\n    w.h = p.heat;\n    w.g = sparx_game_param(ctx, 0u).x;\n}\n".to_owned(),
    };
    let file = effect(&format!(
        r#"Effect(version: 1, params: {{ "heat": F32(1.0) }}, emitters: {{ "e": (capacity: 16,
           bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)), spawn: [Burst(at: 0.0, count: 8)],
           attributes: {{ "h": F32, "g": F32 }},
           spawn_stack: [{}],
           update_stack: [(module: "asset:heat_probe", args: {{ "heat": Param(name: "heat") }})]) }})"#,
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(10.0)), \"longest\": Lit(F32(10.0))"
        ),
    ));
    let inputs = KernelInputs::builtins().with_module("asset:heat_probe", probe);
    let def = rig.define_with(&file, &inputs);

    let mut world = World::new();
    let entity = "0193c1d2-0000-7000-8000-000000000001".parse().unwrap();
    world.spawn_with_id(entity).unwrap();
    world
        .insert(
            entity,
            VfxEffect {
                effect: "builtin:vfx/heat".parse().unwrap(),
                playing: true,
                params: BTreeMap::from([(
                    "heat".to_owned(),
                    ParamValue::Bind("Heat/level".to_owned()),
                )]),
                seed: Some(1),
                cull: EffectCull::Simulate,
                finish: Default::default(),
                prewarm: true,
            },
        )
        .unwrap();
    world.insert(entity, VfxRuntime::default()).unwrap();
    let frame = FrameData::default();
    let gpu = GpuFrame::new(rig.device.as_ref(), frame);
    let resources = gpu.resources();
    for tick in 1..=6u64 {
        // Gameplay writes the field on tick N; tick N's frame simulates with it.
        let level = tick as f32 * 0.5;
        world.insert(entity, Heat { level }).unwrap();
        let extracted = EffectInstance::extract(&world, entity, Mat4::IDENTITY).unwrap();
        let instance_inputs =
            concordia_sparx::engine::instance_inputs(&file, &extracted, Mat4::IDENTITY, DT);
        let mut sim = instance(1, def, &instance_inputs.params);
        sim.inputs = Some(&instance_inputs);
        rig.run(&FrameInput {
            steps: &steps(tick, 1),
            instances: &[sim],
            view_proj: None,
            interfaces: Some(&resources),
        });
        let slice = rig.read(def).remove(0);
        assert_eq!(slice.particles.len(), 8, "tick {tick}");
        for (_, p) in &slice.particles {
            assert_eq!(
                p["h"],
                Value::F32(level),
                "tick {tick}: the parameter block"
            );
            assert_eq!(p["g"], Value::F32(level), "tick {tick}: game_params");
        }
    }
    gpu.destroy(rig.device.as_ref());
}

#[test]
fn per_distance_spawns_as_the_reference_on_the_gpu() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 512,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [PerDistance(per_metre: Lit(F32(7.0)))],
           spawn_stack: [{}, {}], update_stack: [{}]) }})"#,
        module("spawn_sphere", "\"radius\": Lit(F32(0.2))"),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(10.0)), \"longest\": Lit(F32(10.0))"
        ),
        module("gravity", ""),
    ));
    let def = rig.define(&file);
    // The entity moves 0.13 m a tick along x; the GPU sees it one step a frame.
    let stride = Mat4::from_translation(Vec3::new(0.13, 0.0, 0.0));
    let params = BTreeMap::new();
    let mut cpu = concordia_sparx::reference::ReferenceSim::new(
        &file,
        &ReferenceRun {
            seed: super::tests::SEED,
            instance: InstanceInputs {
                world: stride,
                previous_world: Mat4::IDENTITY,
                tick_dt: DT,
                ..InstanceInputs::default()
            },
            ..ReferenceRun::new(0)
        },
    )
    .unwrap();
    let mut spawned = 0;
    for tick in 1..=40u64 {
        let at = |k: u64| Mat4::from_translation(Vec3::new(0.13 * k as f32, 0.0, 0.0));
        let inputs = InstanceInputs {
            world: at(tick),
            previous_world: at(tick - 1),
            tick_dt: DT,
            ..InstanceInputs::default()
        };
        let mut sim = instance(1, def, &params);
        sim.inputs = Some(&inputs);
        rig.run(&FrameInput {
            steps: &steps(tick, 1),
            instances: &[sim],
            view_proj: None,
            interfaces: None,
        });
        // A `World` emitter spawns at the entity, so the reference moves with it.
        cpu.set_instance(inputs.clone()).unwrap();
        cpu.step(&BTreeMap::new()).unwrap();
        if tick % 10 == 0 {
            let gpu = rig.read(def).remove(0);
            let err = compare(&gpu, &cpu, 1.0);
            assert!(err.absolute < 1e-4, "tick {tick}: {err:?}");
            spawned = gpu.counters[2];
        }
    }
    // 40 ticks × 0.13 m × 7 per metre.
    assert_eq!(spawned, (40.0f64 * 0.13 * 7.0).floor() as u32);
}

#[test]
fn gpu_matches_cpu_reference_with_interfaces() {
    let Some(mut rig) = rig() else {
        return;
    };
    // `inherit_velocity` (transform) and a `Curve` argument (curve), against the reference's
    // interface mirrors.
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 1024,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [Rate(per_second: Lit(F32(240.0)))],
           spawn_stack: [{}, {}, {}, {}],
           update_stack: [{}, {}, {}]) }})"#,
        module("spawn_sphere", "\"radius\": Lit(F32(0.4))"),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.5)), \"longest\": Random(min: F32(0.8), max: F32(1.2))"
        ),
        module(
            "init_velocity_cone",
            "\"slowest\": Lit(F32(0.5)), \"fastest\": Lit(F32(1.5))"
        ),
        module("inherit_velocity", "\"factor\": Lit(F32(0.5))"),
        module("gravity", ""),
        module(
            "color_over_life",
            "\"end\": Curve(\"0.0: (1.0, 0.8, 0.3, 1.0), 0.6: (1.0, 0.3, 0.0, 0.8), 1.0: (0.2, 0.0, 0.0, 0.0)\")"
        ),
        module("kill_by_age", ""),
    ));
    let inputs = InstanceInputs {
        world: Mat4::from_translation(Vec3::new(0.02, 0.0, -0.01)),
        previous_world: Mat4::IDENTITY,
        tick_dt: DT,
        ..InstanceInputs::default()
    };
    let worst = worst_with_interfaces(&mut rig, &file, &inputs, 120);
    eprintln!("gpu_matches_cpu_reference_with_interfaces: worst relative error {worst:.2e}");
    assert!(worst <= 1e-4, "{worst}");
}

/// Runs `file` on the GPU (4 steps per frame, the instance at `inputs`, every interface bound)
/// beside the reference with the same inputs for `ticks`; the worst relative error (floor 1e-2).
fn worst_with_interfaces(
    rig: &mut Rig,
    file: &concordia_sparx::Effect,
    inputs: &InstanceInputs,
    ticks: u64,
) -> f64 {
    worst_of_emitter(rig, file, "e", inputs, ticks)
}

/// [`worst_with_interfaces`] for emitter `emitter` of `file`.
fn worst_of_emitter(
    rig: &mut Rig,
    file: &concordia_sparx::Effect,
    emitter: &str,
    inputs: &InstanceInputs,
    ticks: u64,
) -> f64 {
    worst_of_emitter_with(rig, file, emitter, inputs, ticks, 1e-2)
}

/// [`worst_of_emitter`], each difference relative to the reference value or `floor`, whichever
/// is larger.
fn worst_of_emitter_with(
    rig: &mut Rig,
    file: &concordia_sparx::Effect,
    emitter: &str,
    inputs: &InstanceInputs,
    ticks: u64,
    floor: f64,
) -> f64 {
    let def = rig.define_emitter(file, emitter, &KernelInputs::builtins());
    let mut cpu = concordia_sparx::reference::ReferenceSim::new(
        file,
        &ReferenceRun {
            seed: super::tests::SEED,
            instance: inputs.clone(),
            ..ReferenceRun::new(0)
        },
    )
    .unwrap();
    // A fresh instance warms up first on both (none without a warmup).
    cpu.warm_up().unwrap();
    let params = BTreeMap::new();
    let none = FrameData::default();
    let textures = BTreeMap::new();
    let resources = InterfaceResources {
        data: &none,
        scene_depth: None,
        sdf_levels: None,
        textures: &textures,
    };
    let mut worst = 0.0f64;
    let mut tick = 1;
    while tick <= ticks {
        let mut sim = instance(1, def, &params);
        sim.seed = fixed_seed(super::tests::SEED, emitter);
        sim.inputs = Some(inputs);
        rig.run(&FrameInput {
            steps: &steps(tick, 4),
            instances: &[sim],
            view_proj: None,
            interfaces: Some(&resources),
        });
        for _ in 0..4 {
            cpu.step(&BTreeMap::new()).unwrap();
        }
        tick += 4;
        let err = compare_emitter(&rig.read(def)[0], &cpu, emitter, floor);
        worst = worst.max(err.relative);
    }
    worst
}

/// M21 21.22: `radial_velocity` (a `Random` speed shaped by a `Curve`, from a pivot following a
/// moving World emitter through `transform`) and `limit_speed` (a `Curve` limit) on the GPU
/// match their CPU mirrors.
#[test]
fn gpu_matches_cpu_reference_for_radial_velocity_and_speed_limits() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 1024, sim_space: World,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [Rate(per_second: Lit(F32(240.0)))],
           spawn_stack: [{}, {}, {}],
           update_stack: [{}, {}, {}, {}]) }})"#,
        module("spawn_sphere", "\"radius\": Lit(F32(0.4))"),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.6)), \"longest\": Lit(F32(1.2))"
        ),
        module(
            "init_velocity_cone",
            "\"slowest\": Lit(F32(2.0)), \"fastest\": Lit(F32(6.0)), \"angle\": Lit(F32(1.0))"
        ),
        module("gravity", ""),
        module(
            "limit_speed",
            "\"limit\": Curve(\"0.0: (5.0), 0.5: (2.0), 1.0: (0.5)\")"
        ),
        module(
            "radial_velocity",
            "\"follow\": Lit(U32(1)), \"pivot\": Lit(Float3((0.0, 0.1, 0.0))), \"speed\": Random(min: F32(-1.0), max: F32(2.0)), \"scale\": Curve(\"0.0: (1.0), 1.0: (0.25)\")"
        ),
        module("kill_by_age", ""),
    ));
    let inputs = InstanceInputs {
        world: Mat4::from_translation(Vec3::new(1.0, 0.5, -0.5)),
        previous_world: Mat4::from_translation(Vec3::new(0.97, 0.5, -0.5)),
        tick_dt: DT,
        ..InstanceInputs::default()
    };
    let worst = worst_with_interfaces(&mut rig, &file, &inputs, 120);
    eprintln!("radial velocity and speed limits: worst relative error {worst:.2e}");
    assert!(worst <= 1e-4, "{worst}");
}

/// M21 21.94: a jittered rate, a scaled torus, a steering curl noise with a drawn strength and a
/// life curve, followed forces (a moving World emitter through `transform`) and a flipbook
/// playing passes over each life on the GPU match their CPU mirrors.
#[test]
fn gpu_matches_cpu_reference_for_particle_fidelity_modules() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 1024, sim_space: World,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)),
           spawn: [Rate(per_second: Lit(F32(240.0)), jitter: 0.8)],
           attributes: {{ "frame": U32 }},
           spawn_stack: [{}, {}, {}],
           update_stack: [{}, {}, {}, {}, {}, {}]) }})"#,
        module(
            "spawn_torus",
            "\"axis\": Lit(Float3((0.2, 1.0, 0.1))), \"radius\": Lit(F32(0.8)), \"tube_radius\": Lit(F32(0.2)), \"arc\": Lit(Float2((0.1, 0.9))), \"scale\": Lit(Float3((1.5, 1.0, 0.5)))"
        ),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.6)), \"longest\": Lit(F32(1.2))"
        ),
        module(
            "init_velocity_cone",
            "\"slowest\": Lit(F32(1.0)), \"fastest\": Lit(F32(3.0)), \"angle\": Lit(F32(0.8))"
        ),
        module(
            "curl_noise_force",
            "\"strength\": Random(min: F32(0.5), max: F32(2.0)), \"frequency\": Lit(F32(0.7)), \"by_speed\": Lit(U32(1)), \"life_scale\": Curve(\"0.0: (1.0), 1.0: (0.2)\")"
        ),
        module(
            "point_attractor",
            "\"target\": Lit(Float3((0.0, 4.0, 0.0))), \"strength\": Lit(F32(2.0)), \"follow\": Lit(U32(1))"
        ),
        module(
            "vortex_force",
            "\"strength\": Lit(F32(1.5)), \"pull\": Lit(F32(0.3)), \"follow\": Lit(U32(1))"
        ),
        module(
            "collide_plane",
            "\"origin\": Lit(Float3((0.0, -0.5, 0.0))), \"restitution\": Lit(F32(0.5)), \"follow\": Lit(U32(1))"
        ),
        module(
            "flipbook_frame",
            "\"frames\": Lit(U32(8)), \"passes\": Lit(F32(2.5))"
        ),
        module("kill_by_age", ""),
    ));
    let inputs = InstanceInputs {
        world: Mat4::from_rotation_y(0.4) * Mat4::from_translation(Vec3::new(1.0, 0.5, -0.5)),
        previous_world: Mat4::from_translation(Vec3::new(0.97, 0.5, -0.5)),
        tick_dt: DT,
        ..InstanceInputs::default()
    };
    // Relative to 1 m below a metre, as the ring emission is: the torus's sin/cos on the GPU
    // differ from Rust's in the last bits (about 2e-6 m with no forces at all).
    let worst = worst_of_emitter_with(&mut rig, &file, "e", &inputs, 120, 1.0);
    eprintln!("particle fidelity modules: worst relative error {worst:.2e}");
    assert!(worst <= 1e-4, "{worst}");
}

/// M21 21.22: the base-attribute modules (`init_color` and `init_size` drawn and scaled over
/// life by `scale_color` and `scale_size` curves), the added velocities, a random flipbook cell
/// and a delayed start on the GPU match their CPU mirrors.
#[test]
fn gpu_matches_cpu_reference_for_base_attributes_and_added_velocities() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 1024, delay: Some(0.1),
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [Rate(per_second: Lit(F32(240.0)))],
           attributes: {{ "base_color": Float4, "base_size": Float2, "frame": U32 }},
           spawn_stack: [{}, {}, {}, {}, {}, {}, {}],
           update_stack: [{}, {}, {}, {}]) }})"#,
        module("spawn_sphere", "\"radius\": Lit(F32(0.4))"),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.6)), \"longest\": Lit(F32(1.2))"
        ),
        module(
            "init_velocity_box",
            "\"low\": Lit(Float3((-1.0, 0.5, -1.0))), \"high\": Lit(Float3((1.0, 2.0, 1.0)))"
        ),
        module(
            "init_velocity_from_point",
            "\"origin\": Lit(Float3((0.0, -0.2, 0.0))), \"slowest\": Lit(F32(0.5)), \"fastest\": Lit(F32(2.0))"
        ),
        module(
            "init_color",
            "\"low\": Lit(Float4((1.0, 0.2, 0.0, 1.0))), \"high\": Lit(Float4((0.2, 0.6, 1.0, 0.5)))"
        ),
        module(
            "init_size",
            "\"smallest\": Lit(Float2((0.1, 0.2))), \"largest\": Lit(Float2((0.4, 0.3))), \"per_axis\": Lit(U32(1))"
        ),
        module("init_frame", "\"frames\": Lit(U32(6))"),
        module("drag", "\"coefficient\": Lit(F32(0.5))"),
        module(
            "scale_color",
            "\"factor\": Curve(\"0.0: (1.0, 1.0, 1.0, 1.0), 0.5: (2.0, 1.5, 1.0, 0.5), 1.0: (0.5, 0.5, 0.5, 0.0)\")"
        ),
        module(
            "scale_size",
            "\"factor\": Curve(\"0.0: (0.5, 1.0), 1.0: (2.0, 0.25)\")"
        ),
        module("kill_by_age", ""),
    ));
    let worst = worst_with_interfaces(&mut rig, &file, &standing(Mat4::IDENTITY), 120);
    eprintln!("base attributes and added velocities: worst relative error {worst:.2e}");
    assert!(worst <= 1e-4, "{worst}");
}

/// M21 21.47: a warmup, a repeating burst, a partial sphere surface, the spawn velocity kept and
/// rescaled over life, a plane bouncing particles by their size, the dynamic material parameter
/// and a circle following a moving World emitter, on the GPU, match their CPU mirrors.
#[test]
fn gpu_matches_cpu_reference_for_niagara_parity_modules() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, warmup: Some(0.3), emitters: {{
           "a": (capacity: 1024, sim_space: World,
             bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)),
             spawn: [Rate(per_second: Lit(F32(120.0))), Burst(at: 0.05, count: 20, every: Some(0.25))],
             attributes: {{ "base_size": Float2, "base_velocity": Float3, "dynamic_param": Float4 }},
             spawn_stack: [{}, {}, {}, {}, {}, {}],
             update_stack: [{}, {}, {}, {}, {}]),
           "b": (capacity: 1024, sim_space: World,
             bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)),
             spawn: [Rate(per_second: Lit(F32(60.0)))],
             spawn_stack: [{}],
             update_stack: [{}, {}]) }})"#,
        module(
            "spawn_sphere",
            "\"radius\": Lit(F32(0.4)), \"surface\": Lit(U32(1)), \"coverage\": Lit(Float2((0.75, 0.4)))"
        ),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.6)), \"longest\": Lit(F32(1.2))"
        ),
        module(
            "init_size",
            "\"smallest\": Lit(Float2((0.1, 0.1))), \"largest\": Lit(Float2((0.4, 0.4)))"
        ),
        module(
            "init_rotation",
            "\"smallest\": Lit(F32(-1.0)), \"largest\": Lit(F32(1.0))"
        ),
        module(
            "init_velocity_cone",
            "\"slowest\": Lit(F32(1.0)), \"fastest\": Lit(F32(3.0))"
        ),
        module("keep_velocity", "\"world\": Lit(U32(1))"),
        module(
            "scale_velocity",
            "\"factor\": Curve(\"0.0: (1.0, 1.0, 1.0), 1.0: (0.2, -0.5, 0.2)\")"
        ),
        module("gravity", ""),
        module(
            "collide_plane",
            "\"origin\": Lit(Float3((0.0, 0.2, 0.0))), \"size_reach\": Lit(F32(0.5)), \"restitution\": Lit(F32(0.6))"
        ),
        module(
            "dynamic_parameter",
            "\"life_channels\": Lit(U32(1)), \"value\": Curve(\"0.0: (0.0, 0.0, 1.0, 2.0), 1.0: (0.0, 0.0, 3.0, -1.0)\")"
        ),
        module("kill_by_age", ""),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(0.5)), \"longest\": Lit(F32(1.0))"
        ),
        module(
            "orbit",
            "\"follow\": Lit(U32(1)), \"radius\": Lit(F32(0.7)), \"rate\": Lit(F32(0.8)), \"phase\": Random(min: F32(0.0), max: F32(1.0)), \"x_axis\": Lit(Float3((1.0, 0.0, 0.0))), \"y_axis\": Lit(Float3((0.0, 0.0, 1.0)))"
        ),
        module("kill_by_age", ""),
    ));
    let inputs = InstanceInputs {
        world: Mat4::from_translation(Vec3::new(1.0, 0.5, -0.5)),
        previous_world: Mat4::from_translation(Vec3::new(0.97, 0.5, -0.5)),
        tick_dt: DT,
        ..InstanceInputs::default()
    };
    for emitter in ["a", "b"] {
        let worst = worst_of_emitter(&mut rig, &file, emitter, &inputs, 120);
        eprintln!("niagara parity modules, emitter {emitter}: worst relative error {worst:.2e}");
        assert!(worst <= 1e-4, "{emitter}: {worst}");
    }
}

/// The `Float3` attribute `name` of a particle.
fn f3(p: &BTreeMap<String, Value>, name: &str) -> Vec3 {
    match p[name] {
        Value::Float3(v) => Vec3::from(v),
        other => panic!("{name} is {other:?}"),
    }
}

/// The instance inputs of an entity standing still at `world`.
fn standing(world: Mat4) -> InstanceInputs {
    InstanceInputs {
        world,
        previous_world: world,
        tick_dt: DT,
        ..InstanceInputs::default()
    }
}

/// A `World` emitter spawns where its entity is (ADR-0240): the Spawn glue places the stack's
/// emitter-relative position and velocity by the instance's transform. An entity at (10, 0, 0),
/// turned a quarter about z, bursts a ball of radius 0.5 whose cone points up in its own space:
/// on the GPU and in the reference every particle is within the ball around the entity, and its
/// velocity points along the entity's turned up (−x).
#[test]
fn world_space_particles_spawn_at_the_entity() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 64, sim_space: World,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [Burst(at: 0.0, count: 48)],
           spawn_stack: [{}, {}, {}], update_stack: []) }})"#,
        module("spawn_sphere", "\"radius\": Lit(F32(0.5))"),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(10.0)), \"longest\": Lit(F32(10.0))"
        ),
        module(
            "init_velocity_cone",
            "\"slowest\": Lit(F32(1.0)), \"fastest\": Lit(F32(1.0)), \"angle\": Lit(F32(0.2))"
        ),
    ));
    let def = rig.define(&file);
    let entity = Vec3::new(10.0, 0.0, 0.0);
    let world = Mat4::from_rotation_translation(
        concordia_core::math::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        entity,
    );
    let inputs = standing(world);
    let params = BTreeMap::new();
    let mut sim = instance(1, def, &params);
    sim.world = world;
    sim.inputs = Some(&inputs);
    rig.run(&FrameInput {
        steps: &steps(1, 1),
        instances: &[sim],
        view_proj: None,
        interfaces: None,
    });
    let mut cpu = concordia_sparx::reference::ReferenceSim::new(
        &file,
        &ReferenceRun {
            seed: super::tests::SEED,
            instance: inputs.clone(),
            ..ReferenceRun::new(0)
        },
    )
    .unwrap();
    cpu.step(&BTreeMap::new()).unwrap();
    let gpu = rig.read(def).remove(0);
    assert_eq!(gpu.particles.len(), 48);
    let reference = cpu.particles().emitters["e"]
        .particles
        .iter()
        .map(|p| p.attributes.clone())
        .collect::<Vec<_>>();
    let gpu_particles = gpu.particles.iter().map(|(_, a)| a.clone()).collect();
    for (side, particles) in [("gpu", gpu_particles), ("reference", reference)] {
        for p in &particles {
            let (at, v) = (f3(p, "position"), f3(p, "velocity"));
            // Moved by its velocity for the one step it was updated on.
            let spawn = at - v * DT;
            assert!(
                spawn.distance(entity) <= 0.5 + 1e-4,
                "{side}: spawned at {spawn}, not within 0.5 m of the entity at {entity}"
            );
            assert!(
                v.normalize().dot(Vec3::NEG_X) > 0.97,
                "{side}: the velocity {v} points along the entity's turned up (-x)"
            );
        }
    }
    let err = compare(&gpu, &cpu, 1.0);
    assert!(err.absolute < 1e-4, "gpu against the reference: {err:?}");
}

/// `World` particles stay where they were spawned when their entity moves on: an entity moving
/// 0.1 m a tick along x spawns one still particle a tick, each at the entity's position on its
/// spawn tick, and a particle's position never changes afterwards (GPU and reference).
#[test]
fn world_space_particles_stay_behind_a_moving_entity() {
    let Some(mut rig) = rig() else {
        return;
    };
    let file = effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 64, sim_space: World,
           bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 2.0, 2.0)), spawn: [Rate(per_second: Lit(F32(60.0)))],
           spawn_stack: [{}, {}], update_stack: []) }})"#,
        module("spawn_point", ""),
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(10.0)), \"longest\": Lit(F32(10.0))"
        ),
    ));
    let def = rig.define(&file);
    let at = |k: u64| Mat4::from_translation(Vec3::new(0.1 * k as f32, 0.0, 0.0));
    let mut cpu = concordia_sparx::reference::ReferenceSim::new(
        &file,
        &ReferenceRun {
            seed: super::tests::SEED,
            ..ReferenceRun::new(0)
        },
    )
    .unwrap();
    let params = BTreeMap::new();
    let mut first: BTreeMap<u32, Vec3> = BTreeMap::new();
    for tick in 1..=30u64 {
        let inputs = InstanceInputs {
            world: at(tick),
            previous_world: at(tick - 1),
            tick_dt: DT,
            ..InstanceInputs::default()
        };
        let mut sim = instance(1, def, &params);
        sim.world = at(tick);
        sim.inputs = Some(&inputs);
        rig.run(&FrameInput {
            steps: &steps(tick, 1),
            instances: &[sim],
            view_proj: None,
            interfaces: None,
        });
        cpu.set_instance(inputs.clone()).unwrap();
        cpu.step(&BTreeMap::new()).unwrap();
        let gpu = rig.read(def).remove(0);
        let err = compare(&gpu, &cpu, 1.0);
        assert!(err.absolute < 1e-5, "tick {tick}: {err:?}");
        for (_, p) in &gpu.particles {
            let (id, x) = (super::tests::id_of(p), f3(p, "position"));
            let was = *first.entry(id).or_insert(x);
            assert_eq!(x, was, "tick {tick}: particle {id} moved with the entity");
        }
    }
    assert_eq!(first.len(), 30, "one particle a tick");
    // Particle k was spawned on tick k + 1, where the entity was then.
    for (id, x) in &first {
        let expected = Vec3::new(0.1 * (*id + 1) as f32, 0.0, 0.0);
        assert!(
            x.distance(expected) < 1e-5,
            "particle {id} at {x}, spawned where the entity was ({expected})"
        );
    }
}
