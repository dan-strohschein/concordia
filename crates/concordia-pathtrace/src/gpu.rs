//! The GPU backend: the same algorithm as the CPU one, in Slang compute (`shaders/pathtrace.slang`),
//! over the scene packed into bindless buffers of `float4`/`uint4` rows (identical layout on every
//! backend). Samples run in batches so no dispatch is long enough for a GPU watchdog.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use concordia_assets::AlphaMode;
use concordia_bvh::hardware::HardwareAccel;
use concordia_core::math::{Mat3, Mat4, Vec3, Vec4};
use concordia_material::rows::{NO_TEXTURE, Row, drive_uses, material_rows, shader_section};
use concordia_render_types::Projection;
use concordia_rhi::{
    Buffer, Command, CommandList, ComputePipelineDesc, Device, Pipeline, transfer,
};
use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};

use concordia_bvh::GpuBvh;

use crate::PathTraceError;
use crate::cpu::{HdrImage, LightPaths, MAX_SIZE, Settings};
use crate::scene::{InstanceShading, Light, Scene};

/// Samples per dispatch.
const BATCH: u32 = 16;
/// Header rows.
const HEADER_ROWS: usize = 38;
/// Table rows per material (`pathtrace.slang`'s `MTAB_ROWS`).
const MTAB_ROWS: usize = 7;
/// A material without a shader graph.
const NO_GRAPH: u32 = u32::MAX;

/// The folder holding `pathtrace.slang`.
pub fn shader_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders"))
}

/// How the GPU tracer finds hits (M9 9.0c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Traversal {
    /// Its own BVH, walked in the kernel (every device).
    Software,
    /// The device's ray queries over acceleration structures built from the same scene.
    Hardware,
}

/// The GPU tracer: a device, its compiler, its compiled kernel and how it finds hits.
pub struct GpuTracer {
    device: Arc<dyn Device>,
    compiler: Arc<dyn ShaderCompiler>,
    pipeline: Pipeline,
    traversal: Traversal,
    /// Kernels with shader graphs (ADR-0386) or decals (M21 21.18), by the set of graph codes
    /// they run and whether they apply decals.
    variants: Mutex<BTreeMap<KernelKey, Pipeline>>,
}

impl std::fmt::Debug for GpuTracer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuTracer").finish_non_exhaustive()
    }
}

fn gpu(e: impl std::fmt::Display) -> PathTraceError {
    PathTraceError::Gpu(e.to_string())
}

impl GpuTracer {
    /// Compiles the kernel for `device` (it needs bindless buffers), finding hits in hardware
    /// where the device's ray tracing is accelerated, else in software.
    pub fn new(
        device: Arc<dyn Device>,
        compiler: Arc<dyn ShaderCompiler>,
    ) -> Result<Self, PathTraceError> {
        let caps = device.caps();
        let traversal = match caps.ray_tracing && caps.hw_ray_tracing {
            true => Traversal::Hardware,
            false => Traversal::Software,
        };
        Self::with_traversal(device, compiler, traversal)
    }

    /// [`GpuTracer::new`] with the traversal chosen (hardware needs the device's ray queries).
    pub fn with_traversal(
        device: Arc<dyn Device>,
        compiler: Arc<dyn ShaderCompiler>,
        traversal: Traversal,
    ) -> Result<Self, PathTraceError> {
        if !device.caps().bindless {
            return Err(gpu("the device has no bindless buffers"));
        }
        if traversal == Traversal::Hardware && !device.caps().ray_tracing {
            return Err(gpu("the device has no ray queries for hardware traversal"));
        }
        let pipeline = compile_kernel(
            device.as_ref(),
            compiler.as_ref(),
            traversal,
            None,
            Features::default(),
        )?;
        Ok(Self {
            device,
            compiler,
            pipeline,
            traversal,
            variants: Mutex::default(),
        })
    }

    /// How it finds hits.
    pub fn traversal(&self) -> Traversal {
        self.traversal
    }

    /// The kernel running `graphs` with `features`: the base one without either, else one
    /// compiled per set of graph codes (values are slots, so a changed literal reuses it) and
    /// features, so scenes without decals or custom lighting never compile their code.
    fn kernel(&self, graphs: &Graphs, features: Features) -> Result<Pipeline, PathTraceError> {
        if graphs.codes.is_empty() && features == Features::default() {
            return Ok(self.pipeline);
        }
        let key = (
            graphs.codes.iter().map(|g| g.hash).collect::<Vec<_>>(),
            features,
        );
        let mut variants = self
            .variants
            .lock()
            .map_err(|_| gpu("the kernel cache is poisoned"))?;
        if let Some(p) = variants.get(&key) {
            return Ok(*p);
        }
        let dir = match graphs.codes.is_empty() {
            true => None,
            false => Some(write_graphs(&graphs.codes)?),
        };
        let device = self.device.as_ref();
        let compiler = self.compiler.as_ref();
        let pipeline = compile_kernel(device, compiler, self.traversal, dir.as_deref(), features)?;
        variants.insert(key, pipeline);
        Ok(pipeline)
    }

    /// Renders `scene` on the GPU, shader graphs included.
    pub fn render(&self, scene: &Scene, settings: &Settings) -> Result<HdrImage, PathTraceError> {
        validate(settings)?;
        let graphs = Graphs::of(scene);
        let pipeline = self.kernel(&graphs, Features::of(scene))?;
        let device = self.device.as_ref();
        let packed = Packed::of(scene, &graphs)?;
        let mut owned = Vec::new();
        let mut upload = |rows: &[u8]| -> Result<u32, PathTraceError> {
            let b = upload(device, rows)?;
            let index = device.buffer_index(b).map_err(gpu)?.0;
            owned.push(b);
            Ok(index)
        };
        let ids = [
            &packed.nodes,
            &packed.order,
            &packed.tris,
            &packed.normals,
            &packed.meshes,
            &packed.instances,
            &packed.mtab,
            &packed.mrows,
            &packed.lights,
            &packed.emitters,
            &packed.ecdf,
            &packed.tables,
            &packed.env,
            &packed.erows,
            &packed.ecols,
            &packed.uvs,
            &packed.ttab,
            &packed.texels,
            &packed.shading,
            &packed.colors,
            &packed.decals,
        ]
        .into_iter()
        .map(|bytes| upload(bytes))
        .collect::<Result<Vec<u32>, _>>()?;
        // Hardware traversal: the scene's acceleration structures, for this render only.
        let mut hardware = HardwareAccel::default();
        let tlas = match self.traversal {
            Traversal::Hardware => hardware.sync(device, &scene.accel, 0).map_err(gpu)?,
            Traversal::Software => u32::MAX,
        };
        let header = upload(&bytes_of(&packed.header(&ids, scene, settings, tlas)))?;
        let pixels = settings.width as usize * settings.height as usize;
        let out = upload(&vec![0u8; pixels * 16])?;
        let out_buffer = *owned.last().ok_or_else(|| gpu("no output buffer"))?;
        let groups = [settings.width.div_ceil(8), settings.height.div_ceil(8), 1];
        let mut first = 0;
        while first < settings.spp {
            let count = BATCH.min(settings.spp - first);
            let mut list = CommandList::new("path trace");
            list.push(Command::SetPipeline(pipeline))
                .push(push(&[header, first, count, out]))
                .push(Command::Dispatch { groups });
            submit(device, &list)?;
            first += count;
        }
        let sums = download(device, out_buffer, (pixels * 16) as u64)?;
        for b in owned {
            device.destroy_buffer(b);
        }
        hardware.clear(device);
        let scale = scene.camera.exposure / settings.spp as f32;
        let pixels = sums
            .as_chunks::<16>()
            .0
            .iter()
            .map(|p| {
                [0, 4, 8].map(|o| f32::from_le_bytes([p[o], p[o + 1], p[o + 2], p[o + 3]]) * scale)
            })
            .collect();
        Ok(HdrImage {
            width: settings.width,
            height: settings.height,
            pixels,
        })
    }
}

/// The path-tracing kernel for `device`, finding hits by `traversal`; with `graphs`, the folder of
/// a scene's generated shader graphs.
fn compile_kernel(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    traversal: Traversal,
    graphs: Option<&Path>,
    features: Features,
) -> Result<Pipeline, PathTraceError> {
    let target = Target::from(device.caps().backend);
    let request = kernel_request(target, traversal, graphs, features);
    let module = compiler.compile(&request).map_err(gpu)?;
    device
        .create_compute_pipeline(&ComputePipelineDesc {
            shader: module.source(),
            threads_per_group: module.reflection.threads_per_group.unwrap_or([8, 8, 1]),
            label: "path tracer".into(),
        })
        .map_err(gpu)
}

/// A kernel variant: its graph codes' hashes and its features.
type KernelKey = (Vec<[u8; 32]>, Features);

/// What a scene needs of the kernel beyond its graphs, each compiled only for scenes using it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Features {
    /// It has decals (M21 21.18).
    decals: bool,
    /// A material is custom-lit (M21 21.16).
    lights: bool,
    /// The sky is a material (M21 21.17).
    sky: bool,
}

impl Features {
    fn of(scene: &Scene) -> Self {
        Self {
            decals: !scene.decals.is_empty(),
            lights: scene.materials.iter().any(|m| m.program.custom_lit()),
            sky: scene.sky.is_some(),
        }
    }
}

/// The kernel's compile request: `PT_RAY_QUERY` for hardware traversal, `PT_GRAPHS` and the
/// graphs' folder (`pt_graphs.slang`) with shader graphs, `PT_DECALS` with decals,
/// `PT_CUSTOM_LIGHT` with custom-lit materials, `PT_SKY_MATERIAL` with a sky material.
fn kernel_request(
    target: Target,
    traversal: Traversal,
    graphs: Option<&Path>,
    features: Features,
) -> CompileRequest {
    let mut defines = BTreeMap::new();
    if features.decals {
        defines.insert("PT_DECALS".to_owned(), "1".to_owned());
    }
    if features.lights {
        defines.insert("PT_CUSTOM_LIGHT".to_owned(), "1".to_owned());
    }
    if features.sky {
        defines.insert("PT_SKY_MATERIAL".to_owned(), "1".to_owned());
    }
    if traversal == Traversal::Hardware {
        defines.insert("PT_RAY_QUERY".to_owned(), "1".to_owned());
    }
    let mut include_dirs = vec![
        concordia_shaders::builtin_dir(),
        concordia_bvh::shader_dir(),
        concordia_material::shader_dir(),
    ];
    if let Some(dir) = graphs {
        defines.insert("PT_GRAPHS".to_owned(), "1".to_owned());
        include_dirs.extend([concordia_material_graph::shader_dir(), dir.to_path_buf()]);
    }
    CompileRequest {
        path: shader_dir().join("pathtrace.slang"),
        entry: "trace_pixels".into(),
        stage: Stage::Compute,
        target,
        defines,
        include_dirs,
    }
}

/// One shader graph's generated module (`emit_stand_in_slang`: a Slang material's CPU stand-in, so
/// the kernels shade it as the CPU tracer does), named by its hash.
#[derive(Debug)]
struct GraphCode {
    hash: [u8; 32],
    code: String,
    /// Its drives (at least 1: `SHADER_DRIVE_SLOTS`).
    drives: usize,
    /// Whether it has a light function (`shader_light`, M21 21.16).
    lights: bool,
}

impl GraphCode {
    /// The module's file name.
    fn file(&self) -> String {
        format!("graph_{}.slang", hex(&self.hash))
    }
}

/// A scene's distinct shader graphs, ordered by hash (so a set compiles once in any order), and
/// each material's index among them.
#[derive(Debug, Default)]
struct Graphs {
    codes: Vec<GraphCode>,
    of_material: Vec<Option<u32>>,
}

impl Graphs {
    fn of(scene: &Scene) -> Self {
        let emitted: Vec<Option<GraphCode>> = scene
            .materials
            .iter()
            .map(|m| {
                m.program.shader().map(|shader| {
                    let code = concordia_material_graph::emit_stand_in_slang(shader);
                    GraphCode {
                        hash: *blake3::hash(code.as_bytes()).as_bytes(),
                        code,
                        drives: shader.drives().len().max(1),
                        lights: shader.lights(),
                    }
                })
            })
            .collect();
        let mut codes: Vec<GraphCode> = Vec::new();
        for g in emitted.iter().flatten() {
            if !codes.iter().any(|c| c.hash == g.hash) {
                codes.push(GraphCode {
                    hash: g.hash,
                    code: g.code.clone(),
                    drives: g.drives,
                    lights: g.lights,
                });
            }
        }
        codes.sort_by_key(|c| c.hash);
        let of_material = emitted
            .iter()
            .map(|g| {
                let g = g.as_ref()?;
                codes
                    .iter()
                    .position(|c| c.hash == g.hash)
                    .map(|i| i as u32)
            })
            .collect();
        Self { codes, of_material }
    }
}

/// `pt_graphs.slang`: each graph's module included under its own names, `run_graph`, which
/// runs graph `g` into `GRAPH_DRIVES` values (the rest zero), and `run_light`, graph `g`'s light
/// function (M21 21.16; zero without one).
fn dispatcher(codes: &[GraphCode]) -> String {
    const NAMES: [&str; 7] = [
        // The light function (M21 21.16).
        "shader_light",
        "shader_run",
        "SHADER_DRIVES",
        "SHADER_TEXTURES",
        "SHADER_DRIVE_SLOTS",
        // A World Position Offset's (M21 21.13; baked into the geometry, never run here).
        "shader_wpo",
        "SHADER_WPO_BOUND",
    ];
    let mut out = String::from(
        "// Generated by concordia-pathtrace (`gpu.rs`): the scene's shader graphs; do not edit.\n",
    );
    for (i, g) in codes.iter().enumerate() {
        for name in NAMES {
            out += &format!("#define {name} {name}_{i}\n");
        }
        out += &format!("#include \"{}\"\n", g.file());
        for name in NAMES {
            out += &format!("#undef {name}\n");
        }
    }
    let drives = codes.iter().map(|g| g.drives).max().unwrap_or(1);
    out += &format!("\nstatic const uint GRAPH_DRIVES = {drives};\n\n");
    out +=
        "void run_graph<D : IShaderData>(uint g, ShaderCx<D> cx, out float4 d[GRAPH_DRIVES])\n{\n";
    out +=
        "    for (uint k = 0; k < GRAPH_DRIVES; k++) { d[k] = float4(0.0); }\n    switch (g) {\n";
    for i in 0..codes.len() {
        out += &format!(
            "    case {i}: {{ float4 t[SHADER_DRIVE_SLOTS_{i}]; shader_run_{i}(cx, t); \
             for (uint k = 0; k < SHADER_DRIVE_SLOTS_{i}; k++) {{ d[k] = t[k]; }} break; }}\n"
        );
    }
    out += "    default: break;\n    }\n}\n";
    out += "\nvoid run_light<D : IShaderData>(uint g, ShaderCx<D> cx, ShaderLight li, out float3 \
            diffuse, out float3 specular)\n{\n";
    out += "    diffuse = float3(0.0);\n    specular = float3(0.0);\n    switch (g) {\n";
    for (i, _) in codes.iter().enumerate().filter(|(_, g)| g.lights) {
        out +=
            &format!("    case {i}: {{ shader_light_{i}(cx, li, diffuse, specular); break; }}\n");
    }
    out += "    default: break;\n    }\n}\n";
    out
}

/// Writes the graphs' modules and their dispatcher to a folder named by the dispatcher's hash
/// (under the temporary directory; each file written once, atomically).
fn write_graphs(codes: &[GraphCode]) -> Result<PathBuf, PathTraceError> {
    let main = dispatcher(codes);
    let dir = std::env::temp_dir()
        .join("concordia-pathtrace-graphs")
        .join(hex(blake3::hash(main.as_bytes()).as_bytes()));
    let files = codes
        .iter()
        .map(|g| (g.file(), g.code.as_str()))
        .chain([("pt_graphs.slang".to_owned(), main.as_str())]);
    for (name, text) in files {
        write_once(&dir, &name, text)?;
    }
    Ok(dir)
}

/// Writes `text` to `dir/name` unless it is there (through a temporary file and a rename, so a
/// reader never sees part of it).
fn write_once(dir: &Path, name: &str, text: &str) -> Result<(), PathTraceError> {
    let file = dir.join(name);
    if file.is_file() {
        return Ok(());
    }
    let fail = |e: std::io::Error| gpu(format!("{}: {e}", file.display()));
    std::fs::create_dir_all(dir).map_err(fail)?;
    let partial = dir.join(format!("{name}.{}.tmp", std::process::id()));
    std::fs::write(&partial, text).map_err(fail)?;
    std::fs::rename(&partial, &file).map_err(fail)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn validate(s: &Settings) -> Result<(), PathTraceError> {
    let bad = |m: String| Err(PathTraceError::Settings(m));
    if !(1..=MAX_SIZE).contains(&s.width) || !(1..=MAX_SIZE).contains(&s.height) {
        return bad(format!(
            "size {}×{} must be 1..={MAX_SIZE}",
            s.width, s.height
        ));
    }
    if s.spp == 0 || s.max_bounces == 0 {
        return bad("spp and max_bounces must be at least 1".into());
    }
    Ok(())
}

/// The scene as row buffers (bytes), in the kernel's layout.
#[derive(Debug, Default)]
struct Packed {
    nodes: Vec<u8>,
    order: Vec<u8>,
    tris: Vec<u8>,
    normals: Vec<u8>,
    meshes: Vec<u8>,
    /// `concordia-bvh`'s instance rows (world → object, mesh).
    instances: Vec<u8>,
    /// Per instance: the normal matrix (3 rows), `[mesh, material]` and object → world (3 rows).
    shading: Vec<u8>,
    mtab: Vec<u8>,
    mrows: Vec<u8>,
    lights: Vec<u8>,
    emitters: Vec<u8>,
    ecdf: Vec<u8>,
    tables: Vec<u8>,
    env: Vec<u8>,
    erows: Vec<u8>,
    ecols: Vec<u8>,
    /// Corner texture coordinates (uv0 in xy, uv1 in zw), parallel to `tris`.
    uvs: Vec<u8>,
    /// Corner vertex colours parallel to `tris` (empty when no mesh has any: white everywhere).
    colors: Vec<u8>,
    /// Per texture: first texel, width, height.
    ttab: Vec<u8>,
    /// Every texture's linear RGBA texels, rows from the top.
    texels: Vec<u8>,
    /// Decals' `decal.slang` rows, lowest order first (M21 21.18).
    decals: Vec<u8>,
    tlas_node: u32,
    tlas_order: u32,
}

fn f4(v: [f32; 4]) -> Row {
    v.map(f32::to_bits)
}

fn bytes_of(rows: &[Row]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

impl Packed {
    fn of(scene: &Scene, graphs: &Graphs) -> Result<Self, PathTraceError> {
        let geometry = GpuBvh::pack(&scene.accel);
        let (mut normals, mut uvs, mut colors) = (Vec::new(), Vec::new(), Vec::new());
        let colored = scene.colors.iter().any(|c| !c.is_empty());
        for (m, bvh) in scene.accel.meshes().iter().enumerate() {
            for n in &scene.normals[m] {
                normals.extend(n.map(|v| f4([v.x, v.y, v.z, 0.0])));
            }
            for prim in 0..bvh.triangles().len() {
                let uv0 = scene.uvs[m].get(prim).copied().unwrap_or_default();
                let uv1 = scene.uv1s[m].get(prim).copied().unwrap_or(uv0);
                uvs.extend((0..3).map(|k| f4([uv0[k].x, uv0[k].y, uv1[k].x, uv1[k].y])));
                if colored {
                    let c = scene.colors[m].get(prim).copied().unwrap_or([Vec4::ONE; 3]);
                    colors.extend(c.map(|v| f4(v.to_array())));
                }
            }
        }
        let (mtab, mut mrows) = material_rows_of(scene, graphs)?;
        let shading = shading_rows(scene, &mut mrows);
        let decals = decal_rows(scene, &mtab);
        let emitters: Vec<Row> = scene
            .emitters
            .iter()
            .flat_map(|e| {
                let [a, b, c] = e.v;
                [
                    [a.x.to_bits(), a.y.to_bits(), a.z.to_bits(), e.instance],
                    [b.x.to_bits(), b.y.to_bits(), b.z.to_bits(), e.prim],
                    f4([c.x, c.y, c.z, 0.0]),
                ]
            })
            .collect();
        let (env, erows, ecols) = match &scene.environment {
            Some(env) => {
                let (rows, cols) = env.distributions();
                let texels: Vec<Row> = env
                    .texels()
                    .iter()
                    .map(|t| f4([t.x, t.y, t.z, 0.0]))
                    .collect();
                (bytes_of(&texels), floats(rows), floats(cols))
            }
            None => (Vec::new(), Vec::new(), Vec::new()),
        };
        let (mut ttab, mut texels) = (Vec::new(), Vec::new());
        for t in &scene.textures {
            ttab.push([(texels.len()) as u32, t.width, t.height, 0]);
            texels.extend(t.texels.iter().map(|&c| f4(c)));
        }
        Ok(Self {
            nodes: bytes_of(&geometry.nodes),
            order: geometry
                .order
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect(),
            tris: bytes_of(&geometry.tris),
            normals: bytes_of(&normals),
            meshes: bytes_of(&geometry.meshes),
            instances: bytes_of(&geometry.instances),
            shading: bytes_of(&shading),
            mtab: bytes_of(&mtab),
            mrows: bytes_of(&mrows),
            lights: bytes_of(&light_rows(&scene.lights)),
            emitters: bytes_of(&emitters),
            ecdf: floats(&scene.emitter_cdf),
            tables: bytes_of(&table_rows()),
            env,
            erows,
            ecols,
            uvs: bytes_of(&uvs),
            colors: bytes_of(&colors),
            ttab: bytes_of(&ttab),
            texels: bytes_of(&texels),
            decals: bytes_of(&decals),
            tlas_node: geometry.tlas_node,
            tlas_order: geometry.tlas_order,
        })
    }

    /// The header: buffer indices, counts, the camera and the settings (`pathtrace.slang` `context`).
    fn header(&self, ids: &[u32], scene: &Scene, s: &Settings, tlas: u32) -> [Row; HEADER_ROWS] {
        let cam = &scene.camera;
        let v = &scene.view;
        let cols = |m: &Mat4, c: usize| f4(m.col(c).to_array());
        let rows = |r: usize| {
            let m = cam.world;
            f4([m.x_axis[r], m.y_axis[r], m.z_axis[r], m.w_axis[r]])
        };
        let (kind, param) = match cam.projection {
            Projection::Perspective { fov_y, .. } => (0, (fov_y / 2.0).tan()),
            Projection::Orthographic { height, .. } => (1, height / 2.0),
        };
        let (env_w, env_h) = scene.environment.as_ref().map_or((1, 1), |e| e.size());
        let flags = u32::from(scene.environment.is_some()) | (u32::from(scene.sky_visible) << 1);
        let fog = fog_rows(scene);
        let sky = sky_rows(scene);
        let area: f32 = scene
            .emitters
            .iter()
            .map(|e| e.area)
            .sum::<f32>()
            .max(f32::MIN_POSITIVE);
        [
            [ids[0], ids[1], ids[2], ids[3]],
            [ids[4], ids[5], ids[6], ids[7]],
            [ids[8], ids[9], ids[10], ids[11]],
            [ids[12], ids[13], ids[14], flags],
            [
                self.tlas_node,
                self.tlas_order,
                scene.lights.len() as u32,
                scene.emitters.len() as u32,
            ],
            [env_w, env_h, s.width, s.height],
            [
                s.spp,
                s.seed,
                s.max_bounces,
                s.firefly_cap
                    .map_or(0.0, |c| c.nits(cam.exposure))
                    .to_bits(),
            ],
            rows(0),
            rows(1),
            rows(2),
            [
                kind,
                param.to_bits(),
                cam.exposure.to_bits(),
                area.to_bits(),
            ],
            f4([cam.clear.x, cam.clear.y, cam.clear.z, 0.0]),
            [ids[15], ids[16], ids[17], scene.textures.len() as u32],
            [
                ids[18],
                tlas,
                u32::from(s.light == LightPaths::Indirect),
                scene.time.to_bits(),
            ],
            fog[0],
            fog[1],
            [
                ids[19],
                u32::from(!self.colors.is_empty()),
                scene
                    .active_fog()
                    .map_or(1.0, |f| f.ambient_scale)
                    .to_bits(),
                0,
            ],
            // What shader graphs read of the camera (`ViewInputs`): columns of the view, its
            // inverse, the projection and its inverse, then the viewport.
            cols(&v.view, 0),
            cols(&v.view, 1),
            cols(&v.view, 2),
            cols(&v.view, 3),
            cols(&v.inv_view, 0),
            cols(&v.inv_view, 1),
            cols(&v.inv_view, 2),
            cols(&v.inv_view, 3),
            cols(&v.projection, 0),
            cols(&v.projection, 1),
            cols(&v.projection, 2),
            cols(&v.projection, 3),
            cols(&v.inv_projection, 0),
            cols(&v.inv_projection, 1),
            cols(&v.inv_projection, 2),
            cols(&v.inv_projection, 3),
            f4([v.viewport[0], v.viewport[1], 0.0, 0.0]),
            // Decals (M21 21.18): their rows and count.
            [ids[20], scene.decals.len() as u32, 0, 0],
            // The sky material (M21 21.17): index + 1, intensity, and the sun it reads.
            sky[0],
            sky[1],
            sky[2],
        ]
    }
}

/// `DECAL_ROWS` rows per decal, in the scene's order, naming its material's first row in `mrows`
/// (`mtab`'s first word for it).
fn decal_rows(scene: &Scene, mtab: &[Row]) -> Vec<Row> {
    let eye = scene.camera.world.transform_point3(Vec3::ZERO);
    scene
        .decals
        .iter()
        .flat_map(|d| {
            let first = mtab
                .get(d.material as usize * MTAB_ROWS)
                .map_or(0, |r| r[0]);
            d.projector.rows(&d.decal, eye, first).map(f4)
        })
        .collect()
}

/// The sky material's three header rows: [index + 1, intensity], sun direction, sun colour.
fn sky_rows(scene: &Scene) -> [Row; 3] {
    match &scene.sky {
        Some(s) => [
            [s.material.0 + 1, s.intensity.to_bits(), 0, 0],
            f4([
                s.input.sun_direction[0],
                s.input.sun_direction[1],
                s.input.sun_direction[2],
                0.0,
            ]),
            f4([
                s.input.sun_color[0],
                s.input.sun_color[1],
                s.input.sun_color[2],
                0.0,
            ]),
        ],
        None => [[0; 4]; 3],
    }
}

/// The fog's two header rows: [density, falloff, base height, anisotropy], [albedo, active].
fn fog_rows(scene: &Scene) -> [Row; 2] {
    match scene.active_fog() {
        Some(f) => [
            f4([f.density, f.height_falloff, f.base_height, f.anisotropy]),
            [
                f.albedo[0].to_bits(),
                f.albedo[1].to_bits(),
                f.albedo[2].to_bits(),
                1,
            ],
        ],
        None => [[0; 4]; 2],
    }
}

/// Eight rows per instance: the normal matrix (3), `[mesh, material, random, block]`, object →
/// world (3) and the instance colour (M21 21.11). `block` is the instance's per-instance block's first row in `mrows` + 1 (0: none;
/// M21 21.10), appended to `mrows` here.
fn shading_rows(scene: &Scene, mrows: &mut Vec<Row>) -> Vec<Row> {
    let mut rows = Vec::new();
    for (placed, shading) in scene.accel.instances().iter().zip(&scene.instances) {
        let mut normal = (0..3)
            .map(|r| f4(row3(&shading.normals, r)))
            .collect::<Vec<_>>();
        // Row 0's w: 1 keeps decals off the instance (M21 21.18).
        normal[0][3] = f32::from(u8::from(!shading.receives_decals)).to_bits();
        rows.extend(normal);
        let block = instance_block_row(scene, shading, mrows);
        rows.push([
            placed.mesh,
            shading.material,
            shading.random.to_bits(),
            block,
        ]);
        let world = placed.world.transpose();
        rows.extend([world.x_axis, world.y_axis, world.z_axis].map(|r| f4(r.to_array())));
        rows.push(f4(shading.color.to_array()));
    }
    rows
}

/// Appends `shading`'s per-instance block to `mrows` when its material reads one: its first
/// row + 1, else 0.
fn instance_block_row(scene: &Scene, shading: &InstanceShading, mrows: &mut Vec<Row>) -> u32 {
    let rows = scene
        .materials
        .get(shading.material as usize)
        .and_then(|m| m.program.shader())
        .map_or(0, |p| p.instance_rows());
    if rows == 0 {
        return 0;
    }
    let first = mrows.len() as u32 + 1;
    mrows.extend(shading.instance.iter().take(rows).map(|v| f4(*v)));
    first
}

fn row3(m: &Mat3, r: usize) -> [f32; 4] {
    [m.x_axis[r], m.y_axis[r], m.z_axis[r], 0.0]
}

/// [`MTAB_ROWS`] table rows per material, and the shared material rows, each material's followed by
/// its drive uses (`[drive, closure or op, field, 0]`).
fn material_rows_of(
    scene: &Scene,
    graphs: &Graphs,
) -> Result<(Vec<Row>, Vec<Row>), PathTraceError> {
    let (mut table, mut rows) = (Vec::new(), Vec::new());
    for (m, graph) in scene.materials.iter().zip(&graphs.of_material) {
        let encoded = material_rows(&m.source, &m.program, &|r| {
            Some(scene.texture_ids.get(r).copied().unwrap_or(NO_TEXTURE))
        })
        .map_err(PathTraceError::Material)?;
        let (mode, cutoff) = match m.alpha {
            AlphaMode::Opaque => (0, 0.0),
            AlphaMode::Mask { cutoff } => (1, cutoff),
            AlphaMode::Blend => (2, 0.0),
            AlphaMode::Additive => (3, 0.0),
            AlphaMode::Premultiplied => (4, 0.0),
            AlphaMode::Modulate => (5, 0.0),
        };
        let shown = m.program.unlit();
        let mut lobes = [0.0f32; 8];
        for (k, a) in m.lobes.iter().take(8).enumerate() {
            lobes[k] = *a;
        }
        table.push([
            rows.len() as u32,
            m.lobes.len().min(8) as u32,
            mode,
            u32::from(m.unlit),
        ]);
        table.push([
            cutoff.to_bits(),
            shown.alpha.to_bits(),
            // Decals make every material vary per point (M21 21.18).
            u32::from(m.textured || !scene.decals.is_empty()),
            0,
        ]);
        table.push(f4([m.emission.x, m.emission.y, m.emission.z, 0.0]));
        table.push(f4([shown.color.x, shown.color.y, shown.color.z, 0.0]));
        table.push(f4([lobes[0], lobes[1], lobes[2], lobes[3]]));
        table.push(f4([lobes[4], lobes[5], lobes[6], lobes[7]]));
        let uses = drive_uses(&m.program);
        let slots = shader_section(&m.program).map_or(0, |s| s.slots);
        table.push([
            graph.unwrap_or(NO_GRAPH),
            slots as u32,
            encoded.len() as u32,
            uses.len() as u32,
        ]);
        rows.extend(encoded);
        rows.extend(uses.iter().map(|u| [u.drive, u.at, u.field, 0]));
    }
    debug_assert_eq!(table.len(), scene.materials.len() * MTAB_ROWS);
    Ok((table, rows))
}

/// Five rows per light (`pathtrace.slang`'s `LIGHT_ROWS`): position + range, axis or travel +
/// kind, intensity, cone, and its indirect, specular and volumetric scales and falloff exponent
/// (M21 21.81).
fn light_rows(lights: &[Light]) -> Vec<Row> {
    lights
        .iter()
        .flat_map(|l| {
            let s = l.scales();
            let falloff = match *l {
                Light::Point { falloff, .. } | Light::Spot { falloff, .. } => falloff,
                Light::Sun { .. } => concordia_render_types::INVERSE_SQUARE,
            };
            let [a, b, c, d] = light_shape(l);
            [
                a,
                b,
                c,
                d,
                f4([s.indirect, s.specular, s.volumetric, falloff]),
            ]
        })
        .collect()
}

/// A light's first four rows: position + range, axis or travel + kind, intensity, cone and the
/// shadows' near distance.
fn light_shape(light: &Light) -> [Row; 4] {
    let kind = |k: u32| f32::from_bits(k);
    match *light {
        Light::Point {
            position,
            intensity,
            range,
            radius,
            near,
            ..
        } => [
            f4([position.x, position.y, position.z, range]),
            f4([0.0, 0.0, 0.0, kind(0)]),
            f4([intensity.x, intensity.y, intensity.z, radius]),
            f4([0.0, 1.0, near, 0.0]),
        ],
        Light::Spot {
            position,
            axis,
            intensity,
            range,
            cone,
            radius,
            near,
            ..
        } => [
            f4([position.x, position.y, position.z, range]),
            f4([axis.x, axis.y, axis.z, kind(1)]),
            f4([intensity.x, intensity.y, intensity.z, radius]),
            f4([cone.scale, cone.offset, near, 0.0]),
        ],
        Light::Sun {
            travel,
            illuminance,
            angular_radius,
            ..
        } => [
            f4([0.0; 4]),
            f4([travel.x, travel.y, travel.z, kind(2)]),
            f4([illuminance.x, illuminance.y, illuminance.z, angular_radius]),
            f4([0.0; 4]),
        ],
    }
}

/// The direct-lobe (A, B) and sheen albedo tables, one row per (roughness, N·V) texel.
fn table_rows() -> Vec<Row> {
    let (direct, sheen) = (
        concordia_material::dfg::direct_lut_cached(),
        concordia_material::dfg::sheen_lut_cached(),
    );
    direct
        .iter()
        .zip(sheen)
        .map(|(ab, s)| f4([ab[0], ab[1], *s, 0.0]))
        .collect()
}

/// A bindless GPU buffer holding `data` (at least 16 bytes, so every index is valid).
fn upload(device: &dyn Device, data: &[u8]) -> Result<Buffer, PathTraceError> {
    transfer::upload(device, data, "path tracer data").map_err(gpu)
}

fn download(device: &dyn Device, buffer: Buffer, size: u64) -> Result<Vec<u8>, PathTraceError> {
    transfer::download(device, buffer, size).map_err(gpu)
}

fn submit(device: &dyn Device, list: &CommandList) -> Result<(), PathTraceError> {
    transfer::submit_and_wait(device, list).map_err(gpu)
}

fn push(words: &[u32]) -> Command {
    Command::PushConstants(words.iter().flat_map(|w| w.to_le_bytes()).collect())
}

#[cfg(test)]
mod tests {
    use concordia_assets::{MeshData, read_material};
    use concordia_core::math::Mat4;

    use super::*;
    use crate::SceneBuilder;

    /// One quad per material text.
    fn scene(materials: &[&str]) -> Scene {
        let mut b = SceneBuilder::new();
        let quad = b
            .mesh(&MeshData {
                positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                normals: vec![[0.0, 1.0, 0.0]; 3],
                indices: vec![0, 2, 1],
                ..MeshData::default()
            })
            .unwrap();
        for text in materials {
            let m = b.material(&read_material(text).unwrap()).unwrap();
            b.instance(quad, Mat4::IDENTITY, m);
        }
        b.camera(Mat4::IDENTITY, &concordia_render_types::Camera::default());
        b.build().unwrap()
    }

    fn driven(op: &str, value: f32) -> String {
        format!(
            r#"(nodes: {{ "s": Slab(()) }}, root: "s", shader: (
                nodes: {{ "n": (op: "{op}", inputs: {{ "x": Value(Float({value:?})) }}) }},
                drives: {{ "s.roughness": Link("n", "out") }},
            ))"#
        )
    }

    const PLAIN: &str = r#"(nodes: { "s": Slab(()) }, root: "s")"#;

    #[test]
    fn graphs_are_shared_by_code_and_ordered_by_hash() {
        let (a, b) = (driven("math.sin", 0.5), driven("math.cos", 0.5));
        let one = Graphs::of(&scene(&[&a, PLAIN, &b, &driven("math.sin", 0.25)]));
        assert_eq!(one.codes.len(), 2, "a changed literal is the same code");
        assert_eq!(one.of_material[1], None);
        assert_eq!(one.of_material[0], one.of_material[3]);
        assert_ne!(one.of_material[0], one.of_material[2]);
        let other = Graphs::of(&scene(&[&b, &a]));
        let hashes = |g: &Graphs| g.codes.iter().map(|c| c.hash).collect::<Vec<_>>();
        assert_eq!(hashes(&one), hashes(&other), "the same set in any order");
        assert!(Graphs::of(&scene(&[PLAIN])).codes.is_empty());
    }

    #[test]
    fn shader_graph_kernels_compile_for_metal_and_vulkan() {
        let graphs = Graphs::of(&scene(&[
            &driven("math.sin", 0.5),
            &driven("math.cos", 0.5),
        ]));
        let dir = write_graphs(&graphs.codes).unwrap();
        let compiler = concordia_testkit::shaders::shader_compiler();
        for target in [Target::Msl, Target::SpirV] {
            for traversal in [Traversal::Software, Traversal::Hardware] {
                let all = Features {
                    decals: true,
                    lights: true,
                    sky: true,
                };
                // Every feature with and without graphs (a sky material needs no graph).
                for graphs in [Some(dir.as_path()), None] {
                    let request = kernel_request(target, traversal, graphs, all);
                    if let Err(e) = compiler.compile(&request) {
                        panic!("{target:?} {traversal:?} graphs {}: {e}", graphs.is_some());
                    }
                }
            }
        }
    }
}
