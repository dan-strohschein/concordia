//! Data interfaces (M11 11.10a): the six built-ins against their CPU mirrors on the GPU, curve
//! LUTs, last tick's transform, and a test-only interface plugged in through the trait alone.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_rhi::{Device, Format};
use concordia_sparx::codegen::{
    EmitterSource, KernelInputs, ModuleCode, assemble, compile_kernels, layout_for,
};
use concordia_sparx::format::{AttrType, Effect, ModuleUse, ParamValue, Value};
use concordia_sparx::interface::{
    CURVE_LUT_SIZE, CpuImage, CurveMirror, DataInterface, DepthImage, FrameData, FrameInputs,
    GameParamsMirror, InstanceInputs, InterfaceBinding, InterfaceError, InterfaceMirror,
    InterfaceParam, InterfaceRegistry, ResourceRef, SceneDepthInputs, SceneDepthMirror,
    SceneSdfMirror, SdfClipLevel, SdfClipmapInputs, TextureMirror, TransformHistory,
    TransformMirror, bake_curve, pack_table, parse_curve, resolve_table,
};
use concordia_sparx::module::{ModuleDescriptor, ModuleParam, Stage, pascal_case};
use concordia_sparx::reference::modules::{MirrorCtx, run_builtin};
use concordia_sparx::{InterfaceEnv, read_effect, validate_for};

mod support;

use support::{KernelRun, kernel_target, shared, storage, test_device, texture};

const SLOTS: u32 = 64;
const OUTS: [&str; 4] = ["o0", "o1", "o2", "o3"];

/// A probe module (Update stage) reading `position`, `age` and `lifetime` and writing `o0`–`o3`.
fn probe_module(
    name: &str,
    interfaces: &[&str],
    params: &[(&str, AttrType, Value)],
    body: &str,
) -> ModuleCode {
    let n = pascal_case(name);
    let attrs = |names: &[(&str, AttrType)]| {
        names
            .iter()
            .map(|(a, t)| ((*a).to_owned(), *t))
            .collect::<BTreeMap<_, _>>()
    };
    ModuleCode {
        name: name.to_owned(),
        file: format!("assets/vfx/modules/{name}.slang"),
        descriptor: ModuleDescriptor {
            stages: vec![Stage::Update],
            reads: attrs(&[
                ("position", AttrType::Float3),
                ("age", AttrType::F32),
                ("lifetime", AttrType::F32),
            ]),
            writes: attrs(&OUTS.map(|o| (o, AttrType::Float4))),
            zeroed: Vec::new(),
            params: params
                .iter()
                .map(|(p, ty, default)| {
                    let param = ModuleParam {
                        ty: *ty,
                        default: *default,
                        range: None,
                        doc: "A probe input.".to_owned(),
                    };
                    ((*p).to_owned(), param)
                })
                .collect(),
            interfaces: interfaces.iter().map(|i| (*i).to_owned()).collect(),
            doc: "A probe.".to_owned(),
        },
        source: format!(
            "void {name}(in {n}Reads r, inout {n}Writes w, {n}Params p, SparxCtx ctx)\n{{\n{body}\n}}\n"
        ),
    }
}

/// One probe: an effect whose emitter `probe` runs `module` once over 64 particles.
struct Probe {
    effect: Effect,
    module: ModuleCode,
    positions: Vec<[f32; 3]>,
    ages: Vec<f32>,
    frame: FrameData,
    instance: InstanceInputs,
    registry: InterfaceRegistry,
}

impl Probe {
    fn new(module: ModuleCode, args: BTreeMap<String, ParamValue>, params: &str) -> Self {
        let mut effect = read_effect(&format!(
            "Effect(version: 1, params: {{ {params} }}, emitters: {{ \"probe\": (capacity: {SLOTS}, \
             bounds: (min: (-10.0, -10.0, -10.0), max: (10.0, 10.0, 10.0)), \
             attributes: {{ \"o0\": Float4, \"o1\": Float4, \"o2\": Float4, \"o3\": Float4 }}) }})"
        ))
        .unwrap();
        effect.emitters.get_mut("probe").unwrap().update_stack = vec![ModuleUse {
            module: format!("asset:{}", module.name),
            args,
        }];
        Self {
            effect,
            module,
            positions: (0..SLOTS).map(|i| [i as f32 * 0.1, 0.0, 0.0]).collect(),
            ages: (0..SLOTS).map(|i| i as f32 / (SLOTS - 1) as f32).collect(),
            frame: FrameData::default(),
            instance: InstanceInputs::default(),
            registry: InterfaceRegistry::builtins(),
        }
    }

    fn inputs(&self) -> FrameInputs<'_> {
        FrameInputs {
            effect: &self.effect,
            emitter: "probe",
            instance: &self.instance,
            frame: &self.frame,
        }
    }

    fn kernel_inputs(&self) -> KernelInputs {
        let mut inputs = KernelInputs::builtins()
            .with_module(format!("asset:{}", self.module.name), self.module.clone());
        inputs.interfaces = self.registry.kernel_inputs();
        inputs
    }

    /// Runs the probe's Update kernel on the GPU: each slot's `o0`–`o3`, or `None` without a
    /// device.
    fn run(&self) -> Option<Vec<[[f32; 4]; 4]>> {
        let device = test_device()?;
        let device = device.as_ref();
        eprintln!(
            "probe `{}` on {:?}",
            self.module.name,
            device.caps().backend
        );
        let source = EmitterSource {
            effect_path: "assets/vfx/probe.vfx.ron",
            effect: &self.effect,
            emitter: "probe",
        };
        let inputs = self.kernel_inputs();
        let layout = layout_for(&source, &inputs).unwrap_or_else(|e| panic!("{e:#?}"));
        let kernels = assemble(&source, &layout, &inputs).unwrap_or_else(|e| panic!("{e:#?}"));
        let (compiler, store) = shared();
        let compiled = compile_kernels(&kernels, kernel_target(device), &store, &compiler)
            .unwrap_or_else(|e| panic!("{e:#?}"));
        let mut pool = vec![0u8; layout.pool_bytes() as usize];
        let mut put = |name: &str, slot: u32, words: &[f32]| {
            let r = layout.region(name).unwrap();
            let at = (r.offset + u64::from(slot) * u64::from(r.stride)) as usize;
            for (k, w) in words.iter().enumerate() {
                pool[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
            }
        };
        for slot in 0..SLOTS {
            put("position", slot, &self.positions[slot as usize]);
            put("age", slot, &[self.ages[slot as usize]]);
            put("lifetime", slot, &[1.0]);
        }
        // The interface buffer: one instance, the kernel's interfaces in slot order.
        let records: Vec<InterfaceBinding> = kernels
            .update
            .interfaces
            .iter()
            .map(|name| {
                self.registry
                    .get(name)
                    .unwrap()
                    .bind(&self.inputs())
                    .unwrap_or_else(|e| panic!("{name}: {e}"))
            })
            .collect();
        let table = pack_table(records.len(), &[records]).unwrap();
        let mut resources = Resources::default();
        let words = resolve_table(&table, |r| Ok(resources.index(device, r, &self.frame))).unwrap();
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let interfaces = storage(device, &bytes);
        let out = KernelRun {
            stage: Stage::Update,
            shader: &compiled.update,
            pool: &pool,
            effect: &self.effect,
            count: SLOTS,
            tick: 1,
            seed: 7,
            dt: 0.0,
            interfaces: device.buffer_index(interfaces).unwrap().0,
        }
        .run(device);
        device.destroy_buffer(interfaces);
        resources.destroy(device);
        let read = |name: &str, slot: u32| -> [f32; 4] {
            let r = layout.region(name).unwrap();
            let at = (r.offset + u64::from(slot) * u64::from(r.stride)) as usize;
            [0, 1, 2, 3]
                .map(|k| f32::from_le_bytes(out[at + 4 * k..at + 4 * k + 4].try_into().unwrap()))
        };
        Some((0..SLOTS).map(|slot| OUTS.map(|o| read(o, slot))).collect())
    }
}

/// The GPU resources a probe's bindings name, created on first use.
#[derive(Default)]
struct Resources {
    textures: Vec<concordia_rhi::Texture>,
    buffers: Vec<concordia_rhi::Buffer>,
}

impl Resources {
    fn index(&mut self, device: &dyn Device, r: &ResourceRef, frame: &FrameData) -> u32 {
        let words = |v: &[f32]| -> Vec<u8> { v.iter().flat_map(|x| x.to_le_bytes()).collect() };
        match r {
            ResourceRef::SceneDepth => {
                let d = frame.depth.as_ref().unwrap();
                let image = d.cpu.as_ref().unwrap();
                let t = texture(
                    device,
                    [d.width, d.height, 1],
                    Format::R32Float,
                    &words(&image.texels),
                );
                self.textures.push(t);
                device.texture_index(t).unwrap().0
            }
            ResourceRef::SdfClipmap => {
                let sdf = frame.sdf.as_ref().unwrap();
                let indices: Vec<u32> = sdf
                    .levels
                    .iter()
                    .map(|l| {
                        let t = texture(
                            device,
                            [l.res; 3],
                            Format::R32Float,
                            &words(l.cpu.as_ref().unwrap()),
                        );
                        self.textures.push(t);
                        device.texture_index(t).unwrap().0
                    })
                    .collect();
                let rows: Vec<u8> = sdf
                    .level_rows(&indices)
                    .iter()
                    .flat_map(|w| w.to_le_bytes())
                    .collect();
                let b = storage(device, &rows);
                self.buffers.push(b);
                device.buffer_index(b).unwrap().0
            }
            ResourceRef::Texture(name) => {
                let image = &frame.textures[name];
                let bytes: Vec<u8> = image
                    .texels
                    .iter()
                    .flatten()
                    .map(|c| (c * 255.0).round() as u8)
                    .collect();
                let t = texture(
                    device,
                    [image.width, image.height, 1],
                    Format::Rgba8Unorm,
                    &bytes,
                );
                self.textures.push(t);
                device.texture_index(t).unwrap().0
            }
            ResourceRef::Data { bytes, .. } => {
                let b = storage(device, bytes);
                self.buffers.push(b);
                device.buffer_index(b).unwrap().0
            }
        }
    }

    fn destroy(self, device: &dyn Device) {
        for t in self.textures {
            device.destroy_texture(t);
        }
        for b in self.buffers {
            device.destroy_buffer(b);
        }
    }
}

fn close(gpu: [f32; 4], cpu: [f32; 4], tolerance: f32, what: &str) {
    for k in 0..4 {
        assert!(
            (gpu[k] - cpu[k]).abs() <= tolerance,
            "{what}: GPU {gpu:?} against the mirror's {cpu:?} (tolerance {tolerance})"
        );
    }
}

fn v4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

/// A perspective camera at (0, 3, 6) looking at the origin, and the depth image (`size`²) of the
/// plane y = 0 it sees (far depth where it sees none).
fn plane_depth(size: u32) -> SceneDepthInputs {
    use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
    let camera = Vec3::new(0.0, 3.0, 6.0);
    let view = look_at_mat4(camera, Vec3::ZERO, Vec3::Y);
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
        camera: camera.to_array(),
        cpu: Some(DepthImage {
            width: size,
            height: size,
            texels,
        }),
    }
}

/// One clipmap level over [-2, 2]³ (voxel 0.25 m, 16³) holding a unit sphere's distance.
fn sphere_clipmap() -> SdfClipmapInputs {
    let (voxel, res) = (0.25f32, 16u32);
    let mut values = vec![0.0; (res * res * res) as usize];
    let world = |i: u32| {
        let w = (-8i32..8)
            .find(|w| w.rem_euclid(res as i32) as u32 == i)
            .unwrap();
        (w as f32 + 0.5) * voxel
    };
    for z in 0..res {
        for y in 0..res {
            for x in 0..res {
                let p = Vec3::new(world(x), world(y), world(z));
                values[((z * res + y) * res + x) as usize] = p.length() - 1.0;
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

fn grid(f: impl Fn(u32) -> [f32; 3]) -> Vec<[f32; 3]> {
    (0..SLOTS).map(f).collect()
}

fn mirror<'a, T: InterfaceMirror>(
    set: &'a concordia_sparx::interface::MirrorSet,
    name: &str,
) -> &'a T {
    set.get::<T>(name)
        .unwrap_or_else(|| panic!("no `{name}` mirror"))
}

#[test]
fn each_interface_matches_its_cpu_mirror() {
    let none = BTreeMap::new();

    // transform: this tick's point, the velocity from last tick, a passed entity, last tick.
    let mut probe = Probe::new(
        probe_module(
            "probe_transform",
            &["transform"],
            &[("who", AttrType::U32, Value::U32(0))],
            "    w.o0 = float4(sparx_transform_point(ctx, r.position), 0.0);\n    \
             w.o1 = float4(sparx_transform_velocity(ctx), 0.0);\n    \
             w.o2 = float4(sparx_transform_entity_position(ctx, p.who), 0.0);\n    \
             w.o3 = float4(sparx_transform_previous_position(ctx), 0.0);",
        ),
        BTreeMap::from([(
            "who".to_owned(),
            ParamValue::Param {
                name: "target".to_owned(),
                scale: 1.0,
            },
        )]),
        "\"target\": U32(0)",
    );
    probe.positions = grid(|i| [i as f32 * 0.25 - 8.0, (i % 5) as f32, -(i as f32) * 0.1]);
    probe.instance = InstanceInputs {
        world: Mat4::from_rotation_translation(
            Quat::from_rotation_y(0.7),
            Vec3::new(1.0, 2.0, 3.0),
        ),
        previous_world: Mat4::from_translation(Vec3::new(0.0, 2.0, 3.5)),
        tick_dt: 0.5,
        entities: BTreeMap::from([(
            "target".to_owned(),
            Mat4::from_translation(Vec3::new(5.0, -1.0, 0.25)),
        )]),
        params: BTreeMap::new(),
    };
    let set = probe
        .registry
        .mirrors(["transform"], &probe.inputs())
        .unwrap();
    let t: &TransformMirror = mirror(&set, "transform");
    if let Some(gpu) = probe.run() {
        for (slot, o) in gpu.iter().enumerate() {
            let p = probe.positions[slot];
            close(o[0], v4(t.point(p), 0.0), 1e-4, "transform point");
            close(o[1], v4(t.velocity(), 0.0), 1e-4, "transform velocity");
            close(o[2], v4(t.entity_position(0), 0.0), 0.0, "transform entity");
            close(
                o[3],
                v4(t.previous_position(), 0.0),
                0.0,
                "transform previous",
            );
        }
    }

    // scene_depth: projection, the texel's surface and depth, its normal, unprojection.
    let mut probe = Probe::new(
        probe_module(
            "probe_depth",
            &["scene_depth"],
            &[],
            "    float2 uv;\n    float z;\n    bool on = sparx_depth_project(ctx, r.position, uv, z);\n    \
             w.o0 = float4(uv, z, on ? 1.0 : 0.0);\n    uint2 px = sparx_depth_texel(ctx, uv);\n    \
             w.o1 = float4(sparx_depth_surface(ctx, px), sparx_depth_at(ctx, px));\n    \
             w.o2 = float4(sparx_depth_normal(ctx, px), float(px.x * 1000u + px.y));\n    \
             w.o3 = float4(sparx_depth_world(ctx, uv, z), 0.0);",
        ),
        none.clone(),
        "",
    );
    probe.frame.depth = Some(plane_depth(64));
    probe.positions = grid(|i| {
        [
            (i % 8) as f32 - 3.5,
            ((i / 8) % 2) as f32 * 0.3 - 0.1,
            (i / 8) as f32 * 0.6 - 2.0,
        ]
    });
    probe.positions[63] = [40.0, 0.0, 0.0];
    let set = probe
        .registry
        .mirrors(["scene_depth"], &probe.inputs())
        .unwrap();
    let d: &SceneDepthMirror = mirror(&set, "scene_depth");
    if let Some(gpu) = probe.run() {
        for (slot, o) in gpu.iter().enumerate() {
            let p = probe.positions[slot];
            let projected = d.project(p);
            assert_eq!(
                o[0][3] == 1.0,
                projected.is_some(),
                "slot {slot}: on screen"
            );
            let Some((uv, z)) = projected else {
                continue;
            };
            close(o[0], [uv[0], uv[1], z, 1.0], 1e-5, "depth projection");
            let px = d.texel(uv);
            assert_eq!(o[2][3], (px[0] * 1000 + px[1]) as f32, "slot {slot}: texel");
            close(
                o[1],
                v4(d.surface(px), d.depth_at(px)),
                2e-3,
                "depth surface",
            );
            close(o[2], v4(d.normal(px), o[2][3]), 2e-3, "depth normal");
            close(o[3], v4(d.world(uv, z), 0.0), 2e-3, "depth unprojection");
        }
    }

    // scene_sdf: distance and gradient through `clipmap.slang`.
    let mut probe = Probe::new(
        probe_module(
            "probe_sdf",
            &["scene_sdf"],
            &[],
            "    w.o0 = float4(sparx_sdf_distance(ctx, r.position), 0.0, 0.0, 0.0);\n    \
             w.o1 = float4(sparx_sdf_gradient(ctx, r.position), 0.0);",
        ),
        none.clone(),
        "",
    );
    probe.frame.sdf = Some(sphere_clipmap());
    probe.positions = grid(|i| {
        let a = i as f32 * 0.7;
        let r = 0.4 + (i % 7) as f32 * 0.2;
        [r * a.cos(), (i % 5) as f32 * 0.3 - 0.6, r * a.sin()]
    });
    probe.positions[63] = [9.0, 0.0, 0.0];
    let set = probe
        .registry
        .mirrors(["scene_sdf"], &probe.inputs())
        .unwrap();
    let s: &SceneSdfMirror = mirror(&set, "scene_sdf");
    if let Some(gpu) = probe.run() {
        for (slot, o) in gpu.iter().enumerate() {
            let p = probe.positions[slot];
            // Hardware trilinear weights carry 8 fractional bits: within 1/256 of a texel step.
            close(
                o[0],
                [s.distance(p), 0.0, 0.0, 0.0],
                0.25 / 256.0 * 3.0 + 1e-5,
                "sdf distance",
            );
            close(o[1], v4(s.gradient(p), 0.0), 2e-2, "sdf gradient");
        }
    }

    // curve: `Curve(..)` arguments over normalized age (one F32, one Float4) and the API itself.
    let a = "0.0: 0.0, 0.3: 1.0, 1.0: 0.25";
    let g = "0.0: (1.0, 0.0, 0.0, 1.0), 1.0: (0.0, 0.5, 1.0, 0.0)";
    let mut probe = Probe::new(
        probe_module(
            "probe_curve",
            &["curve"],
            &[
                ("a", AttrType::F32, Value::F32(0.0)),
                ("g", AttrType::Float4, Value::Float4([0.0; 4])),
            ],
            "    w.o0 = float4(p.a, 0.0, 0.0, 0.0);\n    w.o1 = p.g;\n    \
             w.o2 = sparx_curve(ctx, 1u, r.position.x);\n    w.o3 = sparx_curve(ctx, 5u, 0.5);",
        ),
        BTreeMap::from([
            ("a".to_owned(), ParamValue::Curve(a.to_owned())),
            ("g".to_owned(), ParamValue::Curve(g.to_owned())),
        ]),
        "",
    );
    probe.positions = grid(|i| [i as f32 / 50.0 - 0.1, 0.0, 0.0]);
    let set = probe.registry.mirrors(["curve"], &probe.inputs()).unwrap();
    let c: &CurveMirror = mirror(&set, "curve");
    if let Some(gpu) = probe.run() {
        for (slot, o) in gpu.iter().enumerate() {
            let age = probe.ages[slot];
            close(
                o[0],
                [c.at_age(0, age, 1.0)[0], 0.0, 0.0, 0.0],
                1e-5,
                "curve argument",
            );
            close(o[1], c.at_age(1, age, 1.0), 1e-5, "gradient argument");
            close(
                o[2],
                c.sample(1, probe.positions[slot][0]),
                1e-5,
                "curve API",
            );
            close(o[3], [0.0; 4], 0.0, "curve slot out of range");
        }
    }

    // texture: a `Texture(..)` argument's slot, sampled bilinearly with wrapping.
    let mut probe = Probe::new(
        probe_module(
            "probe_texture",
            &["texture"],
            &[("tex", AttrType::U32, Value::U32(0))],
            "    w.o0 = sparx_texture_sample(ctx, p.tex, r.position.xy);\n    \
             w.o1 = sparx_texture_sample(ctx, 3u, r.position.xy);",
        ),
        BTreeMap::from([(
            "tex".to_owned(),
            ParamValue::Texture("asset:checker".to_owned()),
        )]),
        "",
    );
    let texels: Vec<[f32; 4]> = (0..16u32)
        .map(|i| {
            [
                (i * 16) as f32,
                (255 - i * 13) as f32,
                ((i * 37) % 256) as f32,
                255.0,
            ]
            .map(|c| c / 255.0)
        })
        .collect();
    probe.frame.textures.insert(
        "asset:checker".to_owned(),
        CpuImage {
            width: 4,
            height: 4,
            texels,
        },
    );
    probe.positions = grid(|i| [i as f32 * 0.037 - 0.3, (i % 9) as f32 * 0.13, 0.0]);
    let set = probe
        .registry
        .mirrors(["texture"], &probe.inputs())
        .unwrap();
    let t: &TextureMirror = mirror(&set, "texture");
    if let Some(gpu) = probe.run() {
        for (slot, o) in gpu.iter().enumerate() {
            let p = probe.positions[slot];
            close(
                o[0],
                t.sample(0, [p[0], p[1]]),
                1.0 / 256.0 + 1e-4,
                "texture",
            );
            close(o[1], [0.0; 4], 0.0, "texture slot out of range");
        }
    }

    // game_params: every parameter as the instance resolves it.
    let mut probe = Probe::new(
        probe_module(
            "probe_params",
            &["game_params"],
            &[],
            "    w.o0 = sparx_game_param(ctx, 0u);\n    \
             w.o1 = asfloat(sparx_game_param_bits(ctx, 1u));\n    \
             w.o2 = sparx_game_param(ctx, 2u);\n    w.o3 = sparx_game_param(ctx, 3u);",
        ),
        none.clone(),
        "\"heat\": F32(1.5), \"sparks\": U32(7), \"tint\": Float3((0.25, 0.5, 1.0))",
    );
    probe.instance.params = BTreeMap::from([("heat".to_owned(), Value::F32(2.5))]);
    let set = probe
        .registry
        .mirrors(["game_params"], &probe.inputs())
        .unwrap();
    let g: &GameParamsMirror = mirror(&set, "game_params");
    assert_eq!(g.get(0), [2.5, 0.0, 0.0, 0.0]);
    assert_eq!(g.bits(1), [7, 0, 0, 0]);
    if let Some(gpu) = probe.run() {
        for o in &gpu {
            assert_eq!(o[0], g.get(0));
            assert_eq!(o[1].map(f32::to_bits), g.bits(1));
            assert_eq!(o[2], g.get(2));
            assert_eq!(o[3], [0.0; 4], "an index out of range");
        }
    }
}

#[test]
fn curve_lut_matches_the_curve() {
    let curves = [
        "0.0: 0.0, 1.0: 1.0",
        "0.0: 0.0, 0.3: 1.0, 0.31: -2.0, 1.0: 0.25",
        "0.1: (1.0, 0.0, 0.5), 0.5: (0.0, 2.0, 0.5), 0.9: (3.0, -1.0, 0.0)",
        "0.5: (0.2, 0.4, 0.6, 0.8)",
    ];
    let h = 1.0 / (CURVE_LUT_SIZE - 1) as f64;
    for text in curves {
        let curve = parse_curve(text).unwrap();
        let lut = bake_curve(&curve);
        assert_eq!(lut, bake_curve(&curve), "{text}: the bake is deterministic");
        assert_eq!(lut.entries.len(), CURVE_LUT_SIZE);
        // Linear interpolation of a piecewise-linear curve errs only in cells holding a key,
        // by at most the slope change there times h / 4.
        let slopes: Vec<[f64; 4]> = curve
            .keys
            .windows(2)
            .map(|w| {
                [0, 1, 2, 3].map(|c| f64::from(w[1].1[c] - w[0].1[c]) / f64::from(w[1].0 - w[0].0))
            })
            .collect();
        let mut kink = [0.0f64; 4];
        for c in 0..4 {
            let mut padded = vec![0.0];
            padded.extend(slopes.iter().map(|s| s[c]));
            padded.push(0.0);
            kink[c] = padded
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f64::max);
        }
        let mut worst = 0.0f64;
        for i in 0..=10_000 {
            let t = i as f32 / 10_000.0;
            let (exact, sampled) = (curve.eval(t), lut.sample(t));
            for c in 0..4 {
                let bound = kink[c] * h / 4.0 * 2.0 + 1e-5;
                let err = f64::from((exact[c] - sampled[c]).abs());
                worst = worst.max(err);
                assert!(
                    err <= bound,
                    "{text}: t {t}, component {c}: error {err} > {bound}"
                );
            }
        }
        eprintln!("curve `{text}`: worst LUT error {worst:.2e}");
    }
    // Bad text is an error naming the problem.
    for (bad, says) in [
        ("", "at least one key"),
        ("0.5: 1.0, 0.2: 0.0", "doesn't increase"),
        ("0.0: 1.0, 1.0: (1.0, 2.0)", "components"),
        ("1.5: 1.0", "outside"),
        ("0.0 1.0", "time: value"),
    ] {
        let e = parse_curve(bad).unwrap_err().to_string();
        assert!(e.contains(says), "{bad:?}: {e}");
    }
}

#[test]
fn inherit_velocity_uses_last_tick_transform() {
    let entity = "0193c1d2-0000-7000-8000-000000000001".parse().unwrap();
    let at = |x: f32| Mat4::from_translation(Vec3::new(x, 0.0, 0.0));
    let mut history = TransformHistory::default();
    history.observe(entity, 1, 0.5, at(0.0));
    history.observe(entity, 2, 0.5, at(1.0));
    history.observe(entity, 3, 0.5, at(3.0));
    // Seen again on tick 3 (a second frame in one tick): last tick stays tick 2.
    history.observe(entity, 3, 0.5, at(3.0));
    let (world, previous, dt) = history.get(entity).unwrap();
    assert_eq!((world, previous, dt), (at(3.0), at(1.0), 0.5));

    let mirror = TransformMirror {
        world,
        previous,
        dt,
        entities: Vec::new(),
    };
    assert_eq!(
        mirror.velocity(),
        [4.0, 0.0, 0.0],
        "(3 − 1) / 0.5, not (3 − 0) / 1"
    );
    assert_eq!(mirror.travelled(), 2.0, "for `PerDistance` spawning");
    let mut set = concordia_sparx::interface::MirrorSet::default();
    set.insert("transform", Box::new(mirror));
    let ctx = MirrorCtx {
        interfaces: Some(&set),
        ..MirrorCtx::default()
    };
    let mut particle = BTreeMap::from([("velocity".to_owned(), Value::Float3([0.0, 1.0, 0.0]))]);
    let args = BTreeMap::from([("factor".to_owned(), Value::F32(0.5))]);
    run_builtin("inherit_velocity", &mut particle, &args, &ctx).unwrap();
    assert_eq!(particle["velocity"], Value::Float3([2.0, 1.0, 0.0]));

    // A gap in the ticks (or the first tick) has no last tick: no velocity.
    history.observe(entity, 5, 0.5, at(9.0));
    let (world, previous, dt) = history.get(entity).unwrap();
    assert_eq!((world, previous, dt), (at(9.0), at(9.0), 0.0));

    // The generated Spawn kernel reads the same through the real `transform` binding.
    let Some(device) = test_device() else {
        return;
    };
    let device = device.as_ref();
    let mut effect = read_effect(
        "Effect(version: 1, emitters: { \"puff\": (capacity: 64, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
           spawn_stack: [(module: \"builtin:vfx-module/inherit_velocity\", args: { \"factor\": Lit(F32(0.5)) })]) })",
    )
    .unwrap();
    effect.params.clear();
    let source = EmitterSource {
        effect_path: "assets/vfx/puff.vfx.ron",
        effect: &effect,
        emitter: "puff",
    };
    let inputs = KernelInputs::builtins();
    let layout = layout_for(&source, &inputs).unwrap();
    let kernels = assemble(&source, &layout, &inputs).unwrap();
    assert_eq!(kernels.spawn.interfaces, ["transform"]);
    let (compiler, store) = shared();
    let compiled = compile_kernels(&kernels, kernel_target(device), &store, &compiler).unwrap();
    let instance = InstanceInputs {
        world: at(3.0),
        previous_world: at(1.0),
        tick_dt: 0.5,
        ..InstanceInputs::default()
    };
    let frame = FrameData::default();
    let record = InterfaceRegistry::builtins()
        .get("transform")
        .unwrap()
        .bind(&FrameInputs {
            effect: &effect,
            emitter: "puff",
            instance: &instance,
            frame: &frame,
        })
        .unwrap();
    let table = pack_table(1, &[vec![record]]).unwrap();
    let words = resolve_table(&table, |r| Err(format!("{r:?}"))).unwrap();
    let interfaces = storage(
        device,
        &words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect::<Vec<_>>(),
    );
    let out = KernelRun {
        stage: Stage::Spawn,
        shader: &compiled.spawn,
        pool: &vec![0; layout.pool_bytes() as usize],
        effect: &effect,
        count: 64,
        tick: 3,
        seed: 1,
        dt: 0.5,
        interfaces: device.buffer_index(interfaces).unwrap().0,
    }
    .run(device);
    device.destroy_buffer(interfaces);
    let v = layout.region("velocity").unwrap();
    for slot in 0..64u64 {
        let at = (v.offset + slot * u64::from(v.stride)) as usize;
        let read =
            |k: usize| f32::from_le_bytes(out[at + 4 * k..at + 4 * k + 4].try_into().unwrap());
        assert_eq!([read(0), read(1), read(2)], [2.0, 0.0, 0.0], "slot {slot}");
    }
}

/// A test-only interface: a constant wind, which the codegen knows nothing about.
#[derive(Debug)]
struct Wind([f32; 3]);

#[derive(Debug)]
struct WindMirror([f32; 3]);

impl InterfaceMirror for WindMirror {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl DataInterface for Wind {
    fn name(&self) -> &str {
        "wind"
    }

    fn version(&self) -> u32 {
        1
    }

    fn slang_api(&self) -> String {
        "static const uint sparx_wind_slot = SPARX_INTERFACE_SLOT;\n\
         float3 sparx_wind(SparxCtx ctx)\n{\n    uint* r = sparx_interface(ctx, sparx_wind_slot);\n    \
         return asfloat(uint3(r[0u], r[1u], r[2u]));\n}\n"
            .to_owned()
    }

    fn params(&self) -> Vec<InterfaceParam> {
        vec![InterfaceParam {
            name: "sparx_wind".to_owned(),
            signature: "float3 sparx_wind(SparxCtx ctx)".to_owned(),
            doc: "The wind.".to_owned(),
        }]
    }

    fn bind(&self, _: &FrameInputs) -> Result<InterfaceBinding, InterfaceError> {
        let mut b = InterfaceBinding::default();
        b.floats(&self.0);
        Ok(b)
    }

    fn cpu_mirror(&self, _: &FrameInputs) -> Result<Box<dyn InterfaceMirror>, InterfaceError> {
        Ok(Box::new(WindMirror(self.0)))
    }
}

#[test]
fn new_interface_needs_no_codegen_change() {
    let mut probe = Probe::new(
        probe_module(
            "gust",
            &["transform", "wind"],
            &[],
            "    w.o0 = float4(sparx_wind(ctx), 1.0);\n    w.o1 = float4(sparx_transform_position(ctx), 0.0);",
        ),
        BTreeMap::new(),
        "",
    );
    probe.registry.insert(Arc::new(Wind([0.5, -1.0, 2.0])));
    probe.instance.world = Mat4::from_translation(Vec3::new(7.0, 8.0, 9.0));
    // Validation finds the interface through the registry, and only there.
    let descriptor = probe.module.descriptor.clone();
    let resolver =
        move |_: &str| -> Result<Option<ModuleDescriptor>, String> { Ok(Some(descriptor.clone())) };
    let with = InterfaceEnv::of(&probe.registry, &BTreeSet::new());
    assert!(validate_for(&probe.effect, &resolver, &with).is_empty());
    let without = InterfaceEnv::of(&InterfaceRegistry::builtins(), &BTreeSet::new());
    let found = validate_for(&probe.effect, &resolver, &without);
    assert!(
        found.iter().any(|d| d.message.contains("`wind`")),
        "{found:#?}"
    );
    // The kernel includes its API in its slot like any built-in.
    let source = EmitterSource {
        effect_path: "assets/vfx/probe.vfx.ron",
        effect: &probe.effect,
        emitter: "probe",
    };
    let inputs = probe.kernel_inputs();
    let layout = layout_for(&source, &inputs).unwrap();
    let kernels = assemble(&source, &layout, &inputs).unwrap();
    assert_eq!(kernels.update.interfaces, ["transform", "wind"]);
    assert!(
        kernels
            .update
            .source
            .contains("#define SPARX_INTERFACE_SLOT 1u\nstatic const uint sparx_wind_slot")
    );
    let (compiler, store) = shared();
    for target in [
        concordia_sparx::codegen::KernelTarget::Msl,
        concordia_sparx::codegen::KernelTarget::SpirV,
    ] {
        compile_kernels(&kernels, target, &store, &compiler)
            .unwrap_or_else(|e| panic!("{target:?}: {e:#?}"));
    }
    let set = probe
        .registry
        .mirrors(["wind", "transform"], &probe.inputs())
        .unwrap();
    let wind: &WindMirror = mirror(&set, "wind");
    let t: &TransformMirror = mirror(&set, "transform");
    if let Some(gpu) = probe.run() {
        for o in &gpu {
            assert_eq!(o[0], v4(wind.0, 1.0));
            assert_eq!(o[1], v4(t.position(), 0.0));
        }
    }
}
