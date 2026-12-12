//! The Slang emitter (M18 18.27b, ADR-0386): every op's generated code compiles for Metal and
//! Vulkan at a single number and at three, and the code depends only on the program's shape.

mod support;

use std::collections::BTreeMap;

use concordia_graph::{Input, Literal};
use concordia_material_graph::{PinTy, Res, ShaderGraph, ShaderProgram, emit_slang, ops};
use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};
use support::{f, graph, link, node};

/// One node per op (all of them), each driving its own target; `wide` feeds each op's first
/// generic input three numbers.
pub fn every_op(wide: bool) -> (ShaderGraph, BTreeMap<String, u8>) {
    let texture = Input::Value(Literal::Text("asset:t".into()));
    let vec3 = Input::Value(Literal::Vec3([0.3, 0.6, 0.9]));
    let mut g = graph(
        &[
            ("tex", node("param.texture", &[("texture", texture)])),
            ("v3", node("const.vec3", &[("value", vec3)])),
        ],
        &[],
    );
    let mut targets = BTreeMap::new();
    for (i, op) in ops().iter().enumerate() {
        // The light family runs only in the light stage and sky and fog only in their domains
        // (M21 21.16 `tests/light.rs`, 21.17 `tests/domains.rs`, and the renderer's GPU tests).
        if op.result == Res::Texture || ["light", "sky", "fog"].contains(&op.family) {
            continue;
        }
        let mut inputs = BTreeMap::new();
        if let Some(t) = op.inputs.iter().find(|p| p.ty == PinTy::Texture) {
            inputs.insert(t.name.to_owned(), link("tex", "out"));
        }
        let generic = op.inputs.iter().find(|p| p.ty == PinTy::Num);
        if let (true, Some(p)) = (wide, generic) {
            inputs.insert(p.name.to_owned(), link("v3", "out"));
        }
        let name = format!("n{i}");
        let n = concordia_graph::Node {
            op: op.op.to_owned(),
            inputs,
        };
        g.nodes.insert(name.clone(), n);
        let out = op.outputs[0];
        let width = match op.result {
            Res::Generic => out.sel.width(if wide && generic.is_some() { 3 } else { 1 }),
            Res::Fixed(w) => out.sel.width(w),
            Res::Texture => unreachable!(),
        };
        let target = format!("t{i}.x");
        targets.insert(target.clone(), width);
        g.drives.insert(target, link(&name, out.name));
    }
    (g, targets)
}

/// The generated module for `g` and the folder holding it.
pub fn generated(
    g: &ShaderGraph,
    targets: &BTreeMap<String, u8>,
) -> (ShaderProgram, tempfile::TempDir) {
    let program = ShaderProgram::compile(g, targets).unwrap_or_else(|e| panic!("{e:?}"));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("shader_graph.slang"), emit_slang(&program)).unwrap();
    (program, dir)
}

/// The test entry over the generated module in `dir`.
pub fn request(dir: &std::path::Path, target: Target) -> CompileRequest {
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/shaders");
    CompileRequest {
        path: tests.join("run_graph.slang"),
        entry: "run_graph".into(),
        stage: Stage::Compute,
        target,
        defines: Default::default(),
        include_dirs: vec![
            concordia_shaders::builtin_dir(),
            dir.to_path_buf(),
            concordia_material_graph::shader_dir(),
        ],
    }
}

#[test]
fn every_op_compiles_for_metal_and_vulkan() {
    let compiler = concordia_testkit::shaders::shader_compiler();
    for wide in [false, true] {
        let (g, targets) = every_op(wide);
        let (_, dir) = generated(&g, &targets);
        for target in [Target::Msl, Target::SpirV] {
            compiler
                .compile(&request(dir.path(), target))
                .unwrap_or_else(|e| {
                    let code =
                        std::fs::read_to_string(dir.path().join("shader_graph.slang")).unwrap();
                    panic!("wide {wide}, {target:?}: {e}\n{code}")
                });
        }
    }
}

#[test]
fn the_code_depends_only_on_the_shape() {
    let at = |scale: f64| {
        let g = graph(
            &[("n", node("noise.fbm", &[("scale", f(scale))]))],
            &[("surface.roughness", link("n", "out"))],
        );
        emit_slang(&ShaderProgram::compile(&g, &support::targets()).unwrap())
    };
    assert_eq!(at(1.0), at(7.5), "values are slots, not code");
    let code = at(1.0);
    assert!(code.contains("cx.d.slot(0)"), "{code}");
    assert!(code.contains("// n (noise.fbm)"), "{code}");
}

/// The test Metal device, or `None` where none opens (required with CONCORDIA_REQUIRE_GPU=1).
fn device() -> Option<Box<dyn concordia_rhi::Device>> {
    match concordia_rhi_metal::new_headless() {
        Ok(d) => Some(d),
        Err(e) => {
            assert!(
                !concordia_testkit::gpu_required(),
                "CONCORDIA_REQUIRE_GPU=1 but {e}"
            );
            None
        }
    }
}

/// `count` surface points spread over UVs, positions, normals and views, deterministically.
fn points(count: usize) -> Vec<concordia_material_graph::ShaderIn> {
    let mut seed = 0x9e37_79b9_u32;
    let mut next = move || {
        seed = concordia_material_graph::noise::hash(seed.wrapping_add(1));
        concordia_material_graph::noise::unit(seed) * 2.0 - 1.0
    };
    (0..count)
        .map(|_| {
            let n = [next(), next(), next() + 1.5];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let v = [next() * 0.5, next() * 0.5, 1.0];
            let vl = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            concordia_material_graph::ShaderIn {
                uv0: [next() * 2.0, next() * 2.0],
                uv1: [next(), next()],
                world: [next() * 5.0, next() * 5.0, next() * 5.0],
                object: [0.0; 3],
                normal: n.map(|x| x / len),
                object_normal: [0.0; 3],
                view: v.map(|x| x / vl),
                camera: [next() * 9.0, 4.0, 9.0],
                time: next().abs() * 10.0,
                random: next().abs(),
                // As `run_graph.slang`'s `TestData::instance` reads every point's block.
                instance: std::array::from_fn(|k| [k as f32 * 0.125 + 0.0625, 0.25, 0.5, 0.75]),
                color: [next().abs(), next().abs(), next().abs(), next().abs()],
                model: std::array::from_fn(|_| [next(), next(), next(), next()]),
                model_normal: std::array::from_fn(|_| [next(), next(), next()]),
                view_matrix: std::array::from_fn(|_| [next(), next(), next(), next()]),
                inv_view_matrix: std::array::from_fn(|_| [next(), next(), next(), next()]),
                projection: std::array::from_fn(|_| [next(), next(), next(), next()]),
                inv_projection: std::array::from_fn(|_| [next(), next(), next(), next()]),
                viewport: [next().abs() * 1000.0, next().abs() * 1000.0],
                pixel: [next().abs() * 1000.0, next().abs() * 1000.0],
                light: Default::default(),
                domain: std::array::from_fn(|_| [next(), next(), next(), next()]),
            }
        })
        .map(|mut p| {
            p.object = p.world;
            p.object_normal = p.normal;
            p
        })
        .collect()
}

/// Runs `program` (generated in `dir`) on the GPU at `at`: each point's drive values.
fn run_gpu(
    device: &dyn concordia_rhi::Device,
    program: &ShaderProgram,
    dir: &std::path::Path,
    at: &[concordia_material_graph::ShaderIn],
) -> Vec<[f32; 4]> {
    use concordia_rhi::{
        BufferDesc, BufferUsage, Command, CommandList, ComputePipelineDesc, MemoryLocation,
        QueueKind, Submit,
    };
    use std::num::NonZeroU64;
    let compiler = concordia_testkit::shaders::shader_compiler();
    let module = compiler
        .compile(&request(dir, Target::from(device.caps().backend)))
        .unwrap();
    let pipeline = device
        .create_compute_pipeline(&ComputePipelineDesc {
            shader: module.source(),
            threads_per_group: [64, 1, 1],
            label: "shader graph test".into(),
        })
        .unwrap();
    let floats = |rows: &[[f32; 4]]| -> Vec<u8> {
        rows.iter()
            .flatten()
            .flat_map(|x| x.to_le_bytes())
            .collect()
    };
    let mut owned = Vec::new();
    let mut put = |bytes: &[u8], usage: BufferUsage| {
        let size = NonZeroU64::new(bytes.len().max(16) as u64).unwrap();
        let b = device
            .create_buffer(&BufferDesc {
                size,
                usage: usage | BufferUsage::STORAGE | BufferUsage::BINDLESS,
                memory: MemoryLocation::Upload,
                label: "shader graph test".into(),
            })
            .unwrap();
        let mut data = bytes.to_vec();
        data.resize(size.get() as usize, 0);
        device.write_buffer(b, 0, &data).unwrap();
        owned.push(b);
        (b, device.buffer_index(b).unwrap().0)
    };
    let rows: Vec<[f32; 4]> = at
        .iter()
        .flat_map(|p| {
            [
                [p.uv0[0], p.uv0[1], p.uv1[0], p.uv1[1]],
                [p.world[0], p.world[1], p.world[2], p.time],
                [p.normal[0], p.normal[1], p.normal[2], p.random],
                [p.view[0], p.view[1], p.view[2], 0.0],
                [p.camera[0], p.camera[1], p.camera[2], 0.0],
                p.color,
            ]
            .into_iter()
            .chain(p.model)
            .chain(p.view_matrix)
            .chain(p.inv_view_matrix)
            .chain(p.projection)
            .chain(p.inv_projection)
            .chain(p.model_normal.map(|c| [c[0], c[1], c[2], 0.0]))
            .chain([[p.viewport[0], p.viewport[1], p.pixel[0], p.pixel[1]]])
            .chain(p.domain)
        })
        .collect();
    let (_, slots) = put(&floats(program.slots()), BufferUsage::empty());
    let (_, pts) = put(&floats(&rows), BufferUsage::empty());
    let size = (at.len() * program.drives().len() * 16) as u64;
    let (out, out_id) = put(&vec![0u8; size as usize], BufferUsage::COPY_SRC);
    let readback = device
        .create_buffer(&BufferDesc {
            size: NonZeroU64::new(size).unwrap(),
            usage: BufferUsage::COPY_DST,
            memory: MemoryLocation::Readback,
            label: "shader graph readback".into(),
        })
        .unwrap();
    let push: Vec<u8> = [slots, pts, out_id, at.len() as u32]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let mut list = CommandList::new("shader graph test");
    list.push(Command::SetPipeline(pipeline))
        .push(Command::PushConstants(push))
        .push(Command::Dispatch {
            groups: [(at.len() as u32).div_ceil(64), 1, 1],
        })
        .push(Command::CopyBuffer {
            src: out,
            src_offset: 0,
            dst: readback,
            dst_offset: 0,
            size,
        });
    device
        .submit(Submit {
            queue: QueueKind::Graphics,
            commands: &list,
            wait: &[],
            signal: &[],
        })
        .unwrap();
    device.wait_idle().unwrap();
    let bytes = device.read_buffer(readback, 0, size).unwrap();
    for b in owned {
        device.destroy_buffer(b);
    }
    device.destroy_buffer(readback);
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|c| {
            std::array::from_fn(|i| f32::from_le_bytes(c[i * 4..i * 4 + 4].try_into().unwrap()))
        })
        .collect()
}

/// The scene behind every point, as `run_graph.slang`'s `TestData` reads it (M21 21.15).
struct TestScene;

impl concordia_material_graph::SceneSource for TestScene {
    fn color(&self, uv: [f32; 2]) -> [f32; 3] {
        [uv[0] * 0.5, uv[1] * 0.25, 0.75]
    }

    fn depth(&self, uv: [f32; 2]) -> f32 {
        0.25 + uv[0] * 0.5
    }
}

#[test]
fn every_op_on_the_gpu_matches_the_cpu() {
    let Some(device) = device() else { return };
    let at = points(64);
    let sample = |k: usize, uv: [f32; 2]| [uv[0], uv[1], k as f32 * 0.25, 1.0];
    for wide in [false, true] {
        let (g, targets) = every_op(wide);
        let (program, dir) = generated(&g, &targets);
        let gpu = run_gpu(device.as_ref(), &program, dir.path(), &at);
        let drives = program.drives().len();
        let mut bad: BTreeMap<String, usize> = BTreeMap::new();
        let mut example: BTreeMap<String, String> = BTreeMap::new();
        for (p, point) in at.iter().enumerate() {
            for (k, d) in program
                .eval_in(point, &sample, &TestScene)
                .iter()
                .enumerate()
            {
                let got = gpu[p * drives + k];
                let width = usize::from(program.drives()[k].width);
                let off = (0..width).any(|i| {
                    let (c, g) = (d.value.c[i], got[i]);
                    (c - g).abs() > 1e-3 * (1.0 + c.abs())
                });
                if off {
                    let op = g.nodes[&format!("n{}", &d.target[1..d.target.len() - 2])]
                        .op
                        .clone();
                    *bad.entry(op.clone()).or_default() += 1;
                    example
                        .entry(op)
                        .or_insert(format!("cpu {:?} gpu {:?}", d.value.c, got));
                }
            }
        }
        // Noise and steps are discontinuous: a rounding difference at a cell edge may flip one
        // point in a while, never many.
        let failing: Vec<String> = bad
            .iter()
            .filter(|(_, n)| **n > 1)
            .map(|(op, n)| format!("{op}: {n}/64, e.g. {}", example[op]))
            .collect();
        assert!(failing.is_empty(), "wide {wide}:\n{}", failing.join("\n"));
    }
}
