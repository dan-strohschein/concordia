//! Shaders and pipelines: forward shading (per sample count, culling, blending and program
//! shape) and tonemapping.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_rhi::{
    BlendMode, ColorWrites, CompareOp, ComputePipelineDesc, CullMode, DepthState, Device, Format,
    GraphicsPipelineDesc, MeshPipelineDesc, MeshStage, ObjectStage, Pipeline, RhiError,
    SampleCount, ShaderSource,
};
use concordia_shaders::{CompileRequest, ShaderCompiler, ShaderModule, Stage, Target};

use crate::RenderError;
use crate::post::grade::TonemapFeatures;
use crate::shape::{PassDrives, ProgramShape, ShaderShape};
use crate::surface_state::SurfaceState;

/// HDR scene color.
pub(crate) const HDR: Format = Format::Rgba16Float;
/// Depth (reverse-Z).
pub(crate) const DEPTH: Format = Format::Depth32Float;
/// Motion vectors (UV units, y down; M4 4.3b2), the forward pass's second color target.
pub(crate) const MOTION: Format = Format::Rg16Float;
/// Display output (sRGB-encoded on write).
pub(crate) const OUTPUT: Format = Format::Rgba8UnormSrgb;
/// The camera prepass's normals and roughness (M9 9.0b4): octahedral normal, roughness, and
/// 1 + the view distance where drawn (0 where not; M9 9.6a).
pub(crate) const PREPASS_NORMALS: Format = Format::Rgba16Float;
/// The prepass's lobes target (M9 9.7c): the second closure's octahedral normal and 1 + its
/// roughness (0: none), and ±(1 + the haze roughness) (+ on the first closure, − on the second).
pub(crate) const PREPASS_LOBES: Format = Format::Rgba16Float;

/// The render crate's Slang sources.
pub fn shader_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders"))
}

/// Where render shaders' imports resolve: the shader builtins, `concordia-material`'s
/// `material.slang` (the shared BSDF) and `concordia-bvh`'s `bvh.slang` (GI's rays).
pub fn include_dirs() -> Vec<PathBuf> {
    vec![
        concordia_shaders::builtin_dir(),
        concordia_material::shader_dir(),
        concordia_bvh::shader_dir(),
        concordia_material_graph::shader_dir(),
    ]
}

/// The folder `<root>/<name>` holding the generated material module `code` as
/// `shader_graph.slang` (written atomically on first use; `name` is the code's hash).
pub(crate) fn generated_module(
    root: &Path,
    name: &str,
    code: &str,
) -> Result<PathBuf, RenderError> {
    let dir = root.join(name);
    let file = dir.join("shader_graph.slang");
    if !file.is_file() {
        let fail = |e: std::io::Error| RenderError::Shader(format!("{}: {e}", file.display()));
        std::fs::create_dir_all(&dir).map_err(fail)?;
        let partial = dir.join(format!("shader_graph.{}.tmp", std::process::id()));
        std::fs::write(&partial, code).map_err(fail)?;
        std::fs::rename(&partial, &file).map_err(fail)?;
    }
    Ok(dir)
}

/// Compiles one entry point of a render shader for the device's backend.
pub(crate) fn compile(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    file: &str,
    entry: &str,
    stage: Stage,
) -> Result<ShaderModule, RenderError> {
    compile_with(device, compiler, file, entry, stage, BTreeMap::new())
}

/// A compute pipeline for `entry` of render shader `file`.
pub(crate) fn compute_pipeline(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    file: &str,
    entry: &str,
) -> Result<Pipeline, RenderError> {
    let module = compile(device, compiler, file, entry, Stage::Compute)?;
    kernel_of(device, &module, entry)
}

/// The compute pipeline of compiled kernel `module` (labelled `entry`).
fn kernel_of(
    device: &dyn Device,
    module: &ShaderModule,
    entry: &str,
) -> Result<Pipeline, RenderError> {
    let threads_per_group = module
        .reflection
        .threads_per_group
        .ok_or_else(|| RenderError::Shader(format!("{entry}: no thread group size")))?;
    Ok(device.create_compute_pipeline(&ComputePipelineDesc {
        shader: module.source(),
        threads_per_group,
        label: entry.into(),
    })?)
}

/// [`compute_pipeline`] with preprocessor defines (e.g. GI's ray-query trace, M4 4.8c).
pub(crate) fn compute_pipeline_with(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    file: &str,
    entry: &str,
    defines: BTreeMap<String, String>,
) -> Result<Pipeline, RenderError> {
    let module = compile_with(device, compiler, file, entry, Stage::Compute, defines)?;
    kernel_of(device, &module, entry)
}

/// [`compile`] with preprocessor defines.
fn compile_with(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    file: &str,
    entry: &str,
    stage: Stage,
    defines: BTreeMap<String, String>,
) -> Result<ShaderModule, RenderError> {
    compile_in(
        device,
        compiler,
        file,
        entry,
        stage,
        defines,
        include_dirs(),
    )
}

/// The request compiling `entry` (a `stage`) of render shader `file` for `target`, resolving
/// imports in `dirs` (the renderer's compiles and the shader inventory share it).
pub(crate) fn render_request(
    (file, entry, stage): (&str, &str, Stage),
    target: Target,
    defines: BTreeMap<String, String>,
    dirs: Vec<PathBuf>,
) -> CompileRequest {
    CompileRequest {
        path: shader_dir().join(file),
        entry: entry.into(),
        stage,
        target,
        defines,
        include_dirs: dirs,
    }
}

/// [`compile_with`] resolving imports in `dirs`.
fn compile_in(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    file: &str,
    entry: &str,
    stage: Stage,
    defines: BTreeMap<String, String>,
    dirs: Vec<PathBuf>,
) -> Result<ShaderModule, RenderError> {
    let request = render_request(
        (file, entry, stage),
        Target::from(device.caps().backend),
        defines,
        dirs,
    );
    compiler
        .compile(&request)
        .map_err(|e| RenderError::Shader(e.to_string()))
}

/// The camera prepass's normals fragment entries: without and with the lobes target.
pub(crate) const PREPASS_NORMALS_ENTRIES: [&str; 2] = ["prepass_normals_fs", "prepass_lobes_fs"];

/// A pass that runs a material's mask or tint outside the forward pass (M10 10.3; with a shader
/// graph, its drives too, ADR-0386): its `forward.slang` entries and pipeline state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum MaskPass {
    /// Cut-out casters' depth (and the depth prepass's masked draws).
    Cutout,
    /// Blended casters' optical depth into a cascade's layer.
    Optical,
    /// Cut-out casters into virtual-shadow-map pages.
    PageCutout,
    /// Blended casters into the pages' transmittance layer.
    PageTranslucent,
}

impl MaskPass {
    /// Every mask pass.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 4] = [
        Self::Cutout,
        Self::Optical,
        Self::PageCutout,
        Self::PageTranslucent,
    ];

    /// The drives its fragments read.
    pub(crate) fn drives(self) -> PassDrives {
        match self {
            Self::Cutout | Self::PageCutout => PassDrives::Mask,
            Self::Optical | Self::PageTranslucent => PassDrives::Tint,
        }
    }

    /// Its vertex and fragment entries.
    pub(crate) fn entries(self) -> (&'static str, &'static str) {
        match self {
            Self::Cutout => ("shadow_material_vs", "shadow_cutout_fs"),
            Self::Optical => ("shadow_material_vs", "shadow_optical_fs"),
            Self::PageCutout => ("vsm_page_material_vs", "vsm_page_cutout_fs"),
            Self::PageTranslucent => ("vsm_page_material_vs", "vsm_page_translucent_fs"),
        }
    }

    /// Its pipeline over `vertex` and `fragment`: depth for cut-outs, additive optical depth for
    /// a cascade's layer, no target for pages (their fragments write the pool).
    fn desc(
        self,
        vertex: ShaderSource,
        fragment: ShaderSource,
        shaped: bool,
    ) -> GraphicsPipelineDesc {
        let (colors, depth, blend, label) = match self {
            Self::Cutout => (
                Vec::new(),
                Some(DepthState {
                    format: DEPTH,
                    compare: CompareOp::GreaterEqual,
                    write: true,
                }),
                BlendMode::Opaque,
                "shadow cut-out depth",
            ),
            Self::Optical => (
                vec![crate::shadow_layer::OPTICAL],
                None,
                BlendMode::Additive,
                "shadow layer optical depth",
            ),
            Self::PageCutout => (
                Vec::new(),
                None,
                BlendMode::Opaque,
                "vsm page cut-out casters",
            ),
            Self::PageTranslucent => (
                Vec::new(),
                None,
                BlendMode::Opaque,
                "vsm page translucent casters",
            ),
        };
        GraphicsPipelineDesc {
            vertex,
            fragment: Some(fragment),
            color_formats: colors,
            depth,
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend,
            color_writes: concordia_rhi::ColorWrites::ALL,
            label: match shaped {
                true => format!("{label} shader graph"),
                false => label.into(),
            },
        }
    }
}

/// Where a forward draw's vertices come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Geometry {
    /// The mesh's index and vertex streams (`vs`, the M1 path).
    Mesh,
    /// Meshlet entries drawn indirectly (`meshlet_vs`, ADR-0100).
    Meshlets,
    /// Meshlets drawn by the object and mesh stages (`meshlet_object`, `meshlet_mesh`; 4.3b).
    MeshTasks,
}

impl Geometry {
    /// Where a meshlet route's draws take their vertices from.
    pub(crate) fn of(route: crate::meshlet::Route) -> Self {
        match route {
            crate::meshlet::Route::ComputeIndirect => Self::Meshlets,
            crate::meshlet::Route::MeshTasks => Self::MeshTasks,
        }
    }
}

/// The mesh-shader path's stages, compiled when the device takes the path (4.3b).
/// Caster pipelines writing virtual-shadow-map pages, one page per pair (no targets; fragments
/// write the pool), and the binning that makes the pairs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VsmCasters {
    /// M1 draws (`vsm_page_vs`, `vsm_page_fs`).
    pub(crate) m1: Pipeline,
    /// The levels' meshlet survivors (`meshlet_vsm_page_vs`, `vsm_page_fs`).
    pub(crate) meshlets: Pipeline,
    /// Cut-out M1 draws (`vsm_page_material_vs`, `vsm_page_cutout_fs`; M10 10.3).
    pub(crate) cutout: Pipeline,
    /// Blended M1 draws into the transmittance layer (`vsm_page_translucent_fs`; M10 10.3).
    pub(crate) translucent: Pipeline,
    /// Binning casters to pages.
    pub(crate) bin: crate::vsm::BinPipelines,
}

/// Every virtual-shadow-map pipeline: the page work and the casters.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VsmSet {
    pub(crate) page: crate::vsm::VsmPipelines,
    pub(crate) casters: VsmCasters,
}

/// Compiles the virtual shadow maps' pipelines.
fn vsm_set(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    scan: crate::scan::ScanPipelines,
) -> Result<VsmSet, RenderError> {
    let kernel = |file: &str, entry: &str| compute_pipeline(device, compiler, file, entry);
    let source = |file: &str, entry: &str, stage: Stage| {
        compile(device, compiler, file, entry, stage).map(|m| m.source())
    };
    let page = crate::vsm::VsmPipelines::create(|e| kernel("vsm_page.slang", e), scan)?;
    let page_writer = |vertex: ShaderSource, fragment: ShaderSource, label: &str| {
        device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex,
            fragment: Some(fragment),
            color_formats: Vec::new(),
            depth: None,
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend: BlendMode::Opaque,
            color_writes: concordia_rhi::ColorWrites::ALL,
            label: label.into(),
        })
    };
    let fragment = source("forward.slang", "vsm_page_fs", Stage::Fragment)?;
    let m1 = page_writer(
        source("forward.slang", "vsm_page_vs", Stage::Vertex)?,
        fragment.clone(),
        "vsm page casters",
    )?;
    let meshlets = page_writer(
        source("meshlet.slang", "meshlet_vsm_page_vs", Stage::Vertex)?,
        fragment,
        "vsm page meshlets",
    )?;
    let material_vs = source("forward.slang", "vsm_page_material_vs", Stage::Vertex)?;
    let base_mask = |pass: MaskPass, vertex: ShaderSource| -> Result<Pipeline, RenderError> {
        let fragment = source("forward.slang", pass.entries().1, Stage::Fragment)?;
        Ok(device.create_graphics_pipeline(&pass.desc(vertex, fragment, false))?)
    };
    let cutout = base_mask(MaskPass::PageCutout, material_vs.clone())?;
    let translucent = base_mask(MaskPass::PageTranslucent, material_vs)?;
    let bin = crate::vsm::BinPipelines {
        unit_count: kernel("vsm_page.slang", "vsm_unit_count")?,
        unit_emit: kernel("vsm_page.slang", "vsm_unit_emit")?,
        unit_args: kernel("vsm_page.slang", "vsm_unit_args")?,
        meshlet_count: kernel("meshlet.slang", "meshlet_vsm_count")?,
        meshlet_emit: kernel("meshlet.slang", "meshlet_vsm_emit")?,
        meshlet_args: kernel("meshlet.slang", "meshlet_vsm_args")?,
        meshlet_ranks: kernel("meshlet.slang", "meshlet_vsm_ranks")?,
        zero: page.zero,
        scan,
    };
    Ok(VsmSet {
        page,
        casters: VsmCasters {
            m1,
            meshlets,
            cutout,
            translucent,
            bin,
        },
    })
}

struct MeshStages {
    object: ObjectStage,
    mesh: MeshStage,
    /// Depth-only mesh pipeline for meshlet shadow casters (`meshlet_shadow_mesh`).
    shadow: Pipeline,
}

/// What a forward-pass pipeline is, apart from where its vertices come from.
struct Raster {
    /// The mesh path's vertex stage when it isn't `vs` (a World Position Offset's, M21 21.13).
    vertex: Option<ShaderSource>,
    fragment: Option<ShaderSource>,
    /// Its colour targets (the forward pass's HDR and motion, or the prepass's normals).
    colors: Vec<Format>,
    depth: DepthState,
    samples: SampleCount,
    cull: CullMode,
    blend: BlendMode,
    color_writes: ColorWrites,
    label: String,
}

/// The forward pass's color target only (blended draws, debug views and the grid leave motion as
/// the opaque surfaces wrote it).
fn color_only() -> ColorWrites {
    ColorWrites::only(&[0]).expect("target 0 exists")
}

/// Compiled shaders and lazily created pipelines.
pub(crate) struct Pipelines {
    /// Kept to compile a forward fragment variant per program shape on first use.
    compiler: std::sync::Arc<dyn ShaderCompiler>,
    /// Where generated shader-graph modules are written (ADR-0386): one folder per code hash.
    material_shaders: PathBuf,
    forward: (ShaderSource, ShaderSource),
    /// `meshlet_vs`, paired with the forward fragment shaders.
    meshlet_vs: ShaderSource,
    /// The forward fragment shader specialized to each layered program shape seen.
    shaped: BTreeMap<ProgramShape, ShaderSource>,
    tonemap: (ShaderSource, ShaderSource),
    /// The tonemap family's fragment shaders by features (the plain entry is `tonemap.1`).
    tonemap_post: BTreeMap<TonemapFeatures, ShaderSource>,
    /// Its pipelines by features and output format.
    tonemaps: BTreeMap<(TonemapFeatures, u8), Pipeline>,
    /// Bloom's chain, compiled on the first frame that blooms (M16 16.1: frames without bloom
    /// never pay).
    bloom: Option<crate::bloom::BloomPipelines>,
    overlay: (ShaderSource, ShaderSource),
    overlays: BTreeMap<u8, Pipeline>,
    ui: (ShaderSource, ShaderSource),
    uis: BTreeMap<(u8, u8), Pipeline>,
    shadow: Pipeline,
    /// Cut-out casters' depth and blended casters' optical depth (M10 10.3).
    shadow_layers: (Pipeline, Pipeline),
    meshlet_shadow: Pipeline,
    cull: crate::meshlet_pass::CullPipelines,
    /// The HZB build (`hzb.slang`; two-pass occlusion).
    hzb: Pipeline,
    /// Whether the device runs virtual shadow maps (M4 4.7).
    vsm_supported: bool,
    /// Their pipelines, compiled on the first frame that uses them (4.7b: CSM projects never pay).
    vsm: Option<VsmSet>,
    /// Depth of field's kernels (M16 16.4), compiled on the first frame that uses them.
    dof: Option<crate::post::dof::DofPipelines>,
    /// The `coc` view's kernel (`dof_coc_view`, M16 16.7a), compiled on first use.
    dof_coc: Option<Pipeline>,
    /// Motion blur's kernels (M16 16.5), compiled on the first frame that uses them.
    motion_blur: Option<crate::post::motion_blur::MotionBlurPipelines>,
    /// The own temporal resolve (`temporal.slang`; M4 4.6).
    temporal: crate::temporal::own::OwnPipelines,
    /// Auto-exposure's metering kernels, compiled on the first metered frame (M16 16.2).
    exposure: Option<crate::exposure::ExposurePipelines>,
    /// The mesh-shader path's stages, when the device takes it.
    mesh_stages: Option<MeshStages>,
    sky: (ShaderSource, ShaderSource),
    /// The `hzb` view's fragment shader (drawn with `sky`'s vertex shader).
    hzb_view: ShaderSource,
    /// The prepass's normals-and-roughness fragment shaders (M9 9.0b4), without and with the
    /// lobes target (M9 9.7c), compiled on first use.
    prepass_normals_fs: [Option<ShaderSource>; 2],
    /// Their pipelines by vertex source, whether they write the lobes, and shader graph.
    prepass_normals: BTreeMap<(Geometry, bool, Option<ShaderShape>), Pipeline>,
    /// `forward.slang` entries specialized to a shader graph's pass shape (ADR-0386).
    pass_stages: BTreeMap<(&'static str, ShaderShape), ShaderSource>,
    /// The mask passes' pipelines per shader graph's pass shape.
    mask_shaped: BTreeMap<(MaskPass, ShaderShape), Pipeline>,
    /// The surface cache's capture fragment shader per program shape (M9 9.3b), compiled on use.
    capture_shaped: BTreeMap<Option<ProgramShape>, ShaderSource>,
    /// Its pipelines by face culling and shape.
    captures: BTreeMap<(CullMode, Option<ProgramShape>), Pipeline>,
    /// The pipeline clearing a card's rectangle.
    capture_clear: Option<Pipeline>,
    /// Full-screen pipelines by fragment shader and sample count.
    skies: BTreeMap<(Fullscreen, u8), Pipeline>,
    /// Sky materials' full-screen pipelines (M21 21.17) by sample count and graph.
    sky_materials: BTreeMap<(u8, Option<ShaderShape>), Pipeline>,
    /// Render-target draws' pipelines (M21 21.57) by whether the target is sRGB, and graph.
    draw_targets: BTreeMap<(Format, BlendMode, Option<ShaderShape>), Pipeline>,
    /// The particles' fragment stage per material graph (M21 21.47).
    sprite_fragments: BTreeMap<ShaderShape, crate::sparx::draw::ShadedFragment>,
    /// Material-specialized kernels (M21 21.17: fog volumes) by entry, graph and extra defines.
    material_kernels: MaterialKernels,
    grid: (ShaderSource, ShaderSource),
    grids: BTreeMap<u8, Pipeline>,
    variants: BTreeMap<(u8, SurfaceState, Option<ProgramShape>, Geometry), Pipeline>,
    debug: BTreeMap<(u8, bool, Geometry), Pipeline>,
}

/// Material-specialized kernels by (file, entry), graph and extra defines.
type MaterialKernels = BTreeMap<
    (
        (&'static str, &'static str),
        Option<ShaderShape>,
        BTreeMap<String, String>,
    ),
    Pipeline,
>;

/// What a full-screen pipeline draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fullscreen {
    /// The environment's sky.
    Sky,
    /// The `hzb` view.
    HzbView,
}

impl Pipelines {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: Box<dyn ShaderCompiler>,
    ) -> Result<Self, RenderError> {
        let compile = |file: &str, entry: &str, stage: Stage| {
            compile(device, compiler.as_ref(), file, entry, stage).map(|m| m.source())
        };
        let forward = (
            compile("forward.slang", "vs", Stage::Vertex)?,
            compile("forward.slang", "fs", Stage::Fragment)?,
        );
        let grid = (
            compile("forward.slang", "grid_vs", Stage::Vertex)?,
            compile("forward.slang", "grid_fs", Stage::Fragment)?,
        );
        let overlay = (
            compile("overlay.slang", "overlay_vs", Stage::Vertex)?,
            compile("overlay.slang", "overlay_fs", Stage::Fragment)?,
        );
        let ui = (
            compile("ui.slang", "ui_vs", Stage::Vertex)?,
            compile("ui.slang", "ui_fs", Stage::Fragment)?,
        );
        let tonemap = (
            compile("tonemap.slang", "fullscreen", Stage::Vertex)?,
            compile("tonemap.slang", "tonemap", Stage::Fragment)?,
        );
        let shadow_depth = |vertex: ShaderSource, fragment: Option<ShaderSource>, label: &str| {
            device.create_graphics_pipeline(&GraphicsPipelineDesc {
                vertex,
                fragment,
                color_formats: Vec::new(),
                depth: Some(DepthState {
                    format: DEPTH,
                    compare: CompareOp::GreaterEqual,
                    write: true,
                }),
                samples: SampleCount::X1,
                cull: CullMode::None,
                blend: BlendMode::Opaque,
                color_writes: concordia_rhi::ColorWrites::ALL,
                label: label.into(),
            })
        };
        let shadow = shadow_depth(
            compile("forward.slang", "shadow_vs", Stage::Vertex)?,
            None,
            "shadow depth",
        )?;
        let meshlet_shadow = shadow_depth(
            compile("meshlet.slang", "meshlet_shadow_vs", Stage::Vertex)?,
            None,
            "meshlet shadow depth",
        )?;
        let material_vs = compile("forward.slang", "shadow_material_vs", Stage::Vertex)?;
        let base_mask = |pass: MaskPass, vertex: ShaderSource| -> Result<Pipeline, RenderError> {
            let fragment = compile("forward.slang", pass.entries().1, Stage::Fragment)?;
            Ok(device.create_graphics_pipeline(&pass.desc(vertex, fragment, false))?)
        };
        let shadow_cutout = base_mask(MaskPass::Cutout, material_vs.clone())?;
        let shadow_optical = base_mask(MaskPass::Optical, material_vs)?;
        let kernel =
            |file: &str, entry: &str| compute_pipeline(device, compiler.as_ref(), file, entry);
        let cull = crate::meshlet_pass::CullPipelines {
            cull: kernel("meshlet.slang", "meshlet_cull")?,
            compact: kernel("meshlet.slang", "meshlet_compact")?,
            scan: crate::scan::ScanPipelines {
                groups: kernel("scan.slang", "scan_groups")?,
                add: kernel("scan.slang", "scan_add")?,
            },
            tally: kernel("cull_tally.slang", "cull_tally")?,
            count_drawn: kernel("cull_tally.slang", "count_drawn")?,
        };
        let hzb = kernel("hzb.slang", "hzb_build")?;
        let temporal = crate::temporal::own::OwnPipelines {
            resolve: kernel("temporal.slang", "taa_resolve")?,
            keep_depth: kernel("temporal.slang", "taa_keep_depth")?,
            reactive_mask: kernel("temporal.slang", "taa_reactive_mask")?,
        };
        let meshlet_vs = compile("meshlet.slang", "meshlet_vs", Stage::Vertex)?;
        let mesh_stages = match crate::meshlet::route(device.caps(), crate::ViewMode::lit) {
            crate::meshlet::Route::MeshTasks => Some(mesh_stages(device, compiler.as_ref())?),
            crate::meshlet::Route::ComputeIndirect => None,
        };
        let sky = (
            compile("forward.slang", "sky_vs", Stage::Vertex)?,
            compile("forward.slang", "sky_fs", Stage::Fragment)?,
        );
        let hzb_view = compile("forward.slang", "hzb_view_fs", Stage::Fragment)?;
        Ok(Self {
            compiler: compiler.into(),
            forward,
            meshlet_vs,
            shaped: BTreeMap::new(),
            material_shaders: std::env::temp_dir().join("concordia-material-shaders"),
            tonemap,
            tonemap_post: BTreeMap::new(),
            tonemaps: BTreeMap::new(),
            bloom: None,
            shadow,
            shadow_layers: (shadow_cutout, shadow_optical),
            meshlet_shadow,
            cull,
            hzb,
            vsm_supported: crate::vsm::supported(device.caps()).is_ok(),
            vsm: None,
            dof: None,
            dof_coc: None,
            motion_blur: None,
            temporal,
            exposure: None,
            mesh_stages,
            sky,
            hzb_view,
            prepass_normals_fs: [None, None],
            prepass_normals: BTreeMap::new(),
            pass_stages: BTreeMap::new(),
            mask_shaped: BTreeMap::new(),
            capture_shaped: BTreeMap::new(),
            captures: BTreeMap::new(),
            capture_clear: None,
            skies: BTreeMap::new(),
            sky_materials: BTreeMap::new(),
            draw_targets: BTreeMap::new(),
            sprite_fragments: BTreeMap::new(),
            material_kernels: BTreeMap::new(),
            overlay,
            overlays: BTreeMap::new(),
            ui,
            uis: BTreeMap::new(),
            grid,
            grids: BTreeMap::new(),
            variants: BTreeMap::new(),
            debug: BTreeMap::new(),
        })
    }

    /// The tonemap pipeline composing `features`, writing `format` (sRGB RGBA for captures, BGRA
    /// for window surfaces); with no feature, the plain `tonemap` entry (M16 16.3b).
    pub(crate) fn tonemap(
        &mut self,
        device: &dyn Device,
        format: Format,
        features: TonemapFeatures,
    ) -> Result<Pipeline, RenderError> {
        let key = (features, format as u8);
        if let Some(p) = self.tonemaps.get(&key) {
            return Ok(*p);
        }
        let label = match features.is_empty() {
            true => format!("tonemap {format:?}"),
            false => format!("tonemap {features:?} {format:?}"),
        };
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex: self.tonemap.0.clone(),
            fragment: Some(self.tonemap_fragment(device, features)?),
            color_formats: vec![format],
            depth: None,
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend: BlendMode::Opaque,
            color_writes: concordia_rhi::ColorWrites::ALL,
            label,
        })?;
        self.tonemaps.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The family's fragment shader for `features`, compiled on first use.
    pub(crate) fn tonemap_fragment(
        &mut self,
        device: &dyn Device,
        features: TonemapFeatures,
    ) -> Result<ShaderSource, RenderError> {
        if features.is_empty() {
            return Ok(self.tonemap.1.clone());
        }
        if let Some(source) = self.tonemap_post.get(&features) {
            return Ok(source.clone());
        }
        let source = compile_with(
            device,
            self.compiler.as_ref(),
            "tonemap.slang",
            features.entry(),
            Stage::Fragment,
            features.defines(),
        )?
        .source();
        self.tonemap_post.insert(features, source.clone());
        Ok(source)
    }

    /// The plain `tonemap` entry's fragment shader, compiled at startup.
    #[cfg(test)]
    pub(crate) fn plain_tonemap_fragment(&self) -> ShaderSource {
        self.tonemap.1.clone()
    }

    /// Bloom's chain pipelines (M16 16.1), compiled once.
    pub(crate) fn bloom(
        &mut self,
        device: &dyn Device,
    ) -> Result<crate::bloom::BloomPipelines, RenderError> {
        if let Some(set) = self.bloom {
            return Ok(set);
        }
        let compiler = self.compiler.as_ref();
        let chain = crate::bloom::BloomPipelines {
            down: compute_pipeline(device, compiler, "bloom.slang", "bloom_down")?,
            up: compute_pipeline(device, compiler, "bloom.slang", "bloom_up")?,
        };
        self.bloom = Some(chain);
        Ok(chain)
    }

    /// The editor-overlay pipeline writing `format` (premultiplied alpha over the image).
    pub(crate) fn overlay(
        &mut self,
        device: &dyn Device,
        format: Format,
    ) -> Result<Pipeline, RenderError> {
        let key = format as u8;
        if let Some(p) = self.overlays.get(&key) {
            return Ok(*p);
        }
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex: self.overlay.0.clone(),
            fragment: Some(self.overlay.1.clone()),
            color_formats: vec![format],
            depth: None,
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend: BlendMode::PremultipliedAlpha,
            color_writes: concordia_rhi::ColorWrites::ALL,
            label: format!("overlay {format:?}"),
        })?;
        self.overlays.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The in-game UI pipeline writing `format`, blending as `blend` says (premultiplied alpha
    /// over the image for a mix; M21 21.93 adds add and subtract).
    pub(crate) fn ui(
        &mut self,
        device: &dyn Device,
        format: Format,
        blend: concordia_api::UiBlend,
    ) -> Result<Pipeline, RenderError> {
        let key = (format as u8, blend as u8);
        if let Some(p) = self.uis.get(&key) {
            return Ok(*p);
        }
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex: self.ui.0.clone(),
            fragment: Some(self.ui.1.clone()),
            color_formats: vec![format],
            depth: None,
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend: crate::ui_pass::blend_mode(blend),
            color_writes: concordia_rhi::ColorWrites::ALL,
            label: format!("ui {format:?} {blend:?}"),
        })?;
        self.uis.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The skybox pipeline for a sample count (drawn first, no depth test or write).
    pub(crate) fn sky(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
    ) -> Result<Pipeline, RenderError> {
        self.fullscreen(device, samples, Fullscreen::Sky)
    }

    /// The `hzb` view's full-screen pipeline for a sample count (M4 4.4b).
    pub(crate) fn hzb_view(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
    ) -> Result<Pipeline, RenderError> {
        self.fullscreen(device, samples, Fullscreen::HzbView)
    }

    /// A full-screen pipeline into the forward targets, untested against depth.
    fn fullscreen(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
        which: Fullscreen,
    ) -> Result<Pipeline, RenderError> {
        if let Some(p) = self.skies.get(&(which, samples.get())) {
            return Ok(*p);
        }
        let fragment = match which {
            Fullscreen::Sky => self.sky.1.clone(),
            Fullscreen::HzbView => self.hzb_view.clone(),
        };
        let pipeline =
            self.fullscreen_pipeline(device, samples, fragment, &format!("{which:?}"))?;
        self.skies.insert((which, samples.get()), pipeline);
        Ok(pipeline)
    }

    /// A full-screen pipeline drawing `fragment` into the forward targets, untested against depth.
    fn fullscreen_pipeline(
        &self,
        device: &dyn Device,
        samples: SampleCount,
        fragment: ShaderSource,
        label: &str,
    ) -> Result<Pipeline, RenderError> {
        let depth = Some(DepthState {
            format: DEPTH,
            compare: CompareOp::Always,
            write: false,
        });
        self.fullscreen_into(device, (samples, vec![HDR, MOTION], depth), fragment, label)
    }

    /// A full-screen triangle (`sky_vs`) drawing `fragment` into `color_formats` (and `depth`,
    /// untested) at `samples`.
    fn fullscreen_into(
        &self,
        device: &dyn Device,
        targets: (SampleCount, Vec<Format>, Option<DepthState>),
        fragment: ShaderSource,
        label: &str,
    ) -> Result<Pipeline, RenderError> {
        self.fullscreen_blended(device, targets, (fragment, BlendMode::Opaque), label)
    }

    /// [`fullscreen_into`](Self::fullscreen_into) blending by `blend` (M21 21.111).
    fn fullscreen_blended(
        &self,
        device: &dyn Device,
        (samples, color_formats, depth): (SampleCount, Vec<Format>, Option<DepthState>),
        (fragment, blend): (ShaderSource, BlendMode),
        label: &str,
    ) -> Result<Pipeline, RenderError> {
        Ok(device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex: self.sky.0.clone(),
            fragment: Some(fragment),
            color_formats,
            depth,
            samples,
            cull: CullMode::None,
            blend,
            color_writes: concordia_rhi::ColorWrites::ALL,
            label: format!("{label} x{}", samples.get()),
        })?)
    }

    /// A render-target draw's pipeline (`draw_target.slang`, M21 21.57): a `Ui` material's graph
    /// (`None`: its base colour alone) into one `format` target (RGBA8, or the HDR colour for a
    /// post-process material, M21 21.61), blended by `blend` (premultiplied alpha for a stamp,
    /// M21 21.111).
    pub(crate) fn draw_target(
        &mut self,
        device: &dyn Device,
        (format, blend): (Format, BlendMode),
        shader: Option<&ShaderShape>,
    ) -> Result<Pipeline, RenderError> {
        let key = (format, blend, shader.cloned());
        if let Some(p) = self.draw_targets.get(&key) {
            return Ok(*p);
        }
        let fragment = self.material_stage(
            device,
            ("draw_target.slang", "draw_target_fs", Stage::Fragment),
            shader,
            BTreeMap::new(),
        )?;
        let pipeline = self.fullscreen_blended(
            device,
            (SampleCount::X1, vec![format], None),
            (fragment.source(), blend),
            "draw target",
        )?;
        self.draw_targets.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The sky material's full-screen pipeline (`sky.slang`, M21 21.17) for a sample count and
    /// the material's graph (`None`: its slab's emission alone).
    pub(crate) fn sky_material(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
        shader: Option<&ShaderShape>,
    ) -> Result<Pipeline, RenderError> {
        let key = (samples.get(), shader.cloned());
        if let Some(p) = self.sky_materials.get(&key) {
            return Ok(*p);
        }
        let fragment = self.material_stage(
            device,
            ("sky.slang", "sky_material_fs", Stage::Fragment),
            shader,
            BTreeMap::new(),
        )?;
        let pipeline =
            self.fullscreen_pipeline(device, samples, fragment.source(), "sky material")?;
        self.sky_materials.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The particles' fragment stage (`sparx_draw.slang`'s `sparx_sprite_fs`) running `shader`, a
    /// particle material's graph (M21 21.47), compiled on first use.
    pub(crate) fn sprite_fragment(
        &mut self,
        device: &dyn Device,
        shader: &ShaderShape,
    ) -> Result<crate::sparx::draw::ShadedFragment, RenderError> {
        if let Some(f) = self.sprite_fragments.get(shader) {
            return Ok(f.clone());
        }
        let module = self.material_stage(
            device,
            ("sparx_draw.slang", "sparx_sprite_fs", Stage::Fragment),
            Some(shader),
            BTreeMap::new(),
        )?;
        let f = crate::sparx::draw::ShadedFragment {
            name: format!("{}-{}", shader.name(), self.sprite_fragments.len()),
            fragment: module.source(),
        };
        self.sprite_fragments.insert(shader.clone(), f.clone());
        Ok(f)
    }

    /// Compute kernel `entry` of `file` specialized to a material's graph plus `defines`,
    /// compiled on first use (M21 21.17: fog volumes).
    pub(crate) fn material_kernel(
        &mut self,
        device: &dyn Device,
        (file, entry): (&'static str, &'static str),
        shader: Option<&ShaderShape>,
        defines: BTreeMap<String, String>,
    ) -> Result<Pipeline, RenderError> {
        let key = ((file, entry), shader.cloned(), defines);
        if let Some(p) = self.material_kernels.get(&key) {
            return Ok(*p);
        }
        let module =
            self.material_stage(device, (file, entry, Stage::Compute), shader, key.2.clone())?;
        let pipeline = kernel_of(device, &module, entry)?;
        self.material_kernels.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The editor grid pipeline for a sample count (depth-tested, no depth write, blended).
    pub(crate) fn grid(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
    ) -> Result<Pipeline, RenderError> {
        if let Some(p) = self.grids.get(&samples.get()) {
            return Ok(*p);
        }
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex: self.grid.0.clone(),
            fragment: Some(self.grid.1.clone()),
            color_formats: vec![HDR, MOTION],
            depth: Some(DepthState {
                format: DEPTH,
                compare: CompareOp::GreaterEqual,
                write: false,
            }),
            samples,
            cull: CullMode::None,
            blend: BlendMode::PremultipliedAlpha,
            color_writes: color_only(),
            label: format!("grid x{}", samples.get()),
        })?;
        self.grids.insert(samples.get(), pipeline);
        Ok(pipeline)
    }

    /// How many shape-specialized forward fragment shaders have been compiled.
    pub(crate) fn material_variants(&self) -> usize {
        self.shaped.len()
    }

    /// How many forward pipelines exist: one per surface state, shape, sample count and vertex
    /// source in use.
    pub(crate) fn forward_pipelines(&self) -> usize {
        self.variants.len()
    }

    /// The forward fragment shader for `shape` (the base shader for one-slab programs).
    fn fragment(
        &mut self,
        device: &dyn Device,
        shape: Option<&ProgramShape>,
    ) -> Result<ShaderSource, RenderError> {
        let Some(shape) = shape else {
            return Ok(self.forward.1.clone());
        };
        if let Some(source) = self.shaped.get(shape) {
            return Ok(source.clone());
        }
        let source = self.compile_fragment(device, "fs", Some(shape))?;
        self.shaped.insert(shape.clone(), source.clone());
        Ok(source)
    }

    /// `forward.slang`'s fragment entry `entry`, specialized to `shape` (none: the base shader).
    fn compile_fragment(
        &self,
        device: &dyn Device,
        entry: &str,
        shape: Option<&ProgramShape>,
    ) -> Result<ShaderSource, RenderError> {
        let defines = shape.map(ProgramShape::defines).unwrap_or_default();
        let mut dirs = include_dirs();
        if let Some(shader) = shape.and_then(ProgramShape::shader) {
            dirs.push(self.generated_dir(shader)?);
        }
        let module = compile_in(
            device,
            self.compiler.as_ref(),
            "forward.slang",
            entry,
            Stage::Fragment,
            defines,
            dirs,
        )?;
        Ok(module.source())
    }

    /// `entry` of render shader `file` specialized to a material's graph (its generated module on
    /// the include path and `SHAPE_SHADER` with its drive table) plus `defines` (M21 21.17: the
    /// sky and fog-volume materials).
    fn material_stage(
        &self,
        device: &dyn Device,
        (file, entry, stage): (&str, &str, Stage),
        shader: Option<&ShaderShape>,
        mut defines: BTreeMap<String, String>,
    ) -> Result<ShaderModule, RenderError> {
        let mut dirs = include_dirs();
        if let Some(shader) = shader {
            dirs.push(self.generated_dir(shader)?);
            defines.extend(shader.defines());
        }
        compile_in(
            device,
            self.compiler.as_ref(),
            file,
            entry,
            stage,
            defines,
            dirs,
        )
    }

    /// The folder holding `shader`'s generated `shader_graph.slang` (written on first use).
    fn generated_dir(&self, shader: &crate::shape::ShaderShape) -> Result<PathBuf, RenderError> {
        generated_module(&self.material_shaders, &shader.name(), shader.code())
    }

    /// Where generated shader-graph modules go (the project DDC's `material-shaders`).
    pub(crate) fn set_material_shader_dir(&mut self, dir: PathBuf) {
        self.material_shaders = dir;
    }

    /// The surface cache's capture pipeline (M9 9.3b) for M1 draws of a program `shape`: the
    /// atlas's three targets, single-sample, depth-tested, the material's `cull`, the forward
    /// pass's push constants.
    pub(crate) fn card_capture(
        &mut self,
        device: &dyn Device,
        cull: CullMode,
        shape: Option<&ProgramShape>,
    ) -> Result<Pipeline, RenderError> {
        let key = (cull, shape.cloned());
        if let Some(p) = self.captures.get(&key) {
            return Ok(*p);
        }
        let fragment = match self.capture_shaped.get(&key.1) {
            Some(f) => f.clone(),
            None => {
                let f = self.compile_fragment(device, "card_capture_fs", shape)?;
                self.capture_shaped.insert(key.1.clone(), f.clone());
                f
            }
        };
        let raster = Raster {
            vertex: self.mesh_vertex(device, shape.and_then(ProgramShape::shader))?,
            fragment: Some(fragment),
            colors: crate::gi::photon::surface_cache::CacheTarget::CAPTURED
                .map(|t| t.format())
                .to_vec(),
            depth: DepthState {
                format: DEPTH,
                compare: CompareOp::GreaterEqual,
                write: true,
            },
            samples: SampleCount::X1,
            cull,
            blend: BlendMode::Opaque,
            color_writes: ColorWrites::ALL,
            label: format!(
                "card capture{}",
                if shape.is_some() { " layered" } else { "" }
            ),
        };
        let pipeline = self.create(device, Geometry::Mesh, raster)?;
        self.captures.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The pipeline clearing a card's rectangle: a full-screen triangle writing zeros to the
    /// atlas's targets and far depth.
    pub(crate) fn card_clear(&mut self, device: &dyn Device) -> Result<Pipeline, RenderError> {
        if let Some(p) = self.capture_clear {
            return Ok(p);
        }
        let fragment = self.compile_fragment(device, "card_clear_fs", None)?;
        let pipeline = device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex: self.sky.0.clone(),
            fragment: Some(fragment),
            color_formats: crate::gi::photon::surface_cache::CacheTarget::CAPTURED
                .map(|t| t.format())
                .to_vec(),
            depth: Some(DepthState {
                format: DEPTH,
                compare: CompareOp::Always,
                write: true,
            }),
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend: BlendMode::Opaque,
            color_writes: ColorWrites::ALL,
            label: "card clear".into(),
        })?;
        self.capture_clear = Some(pipeline);
        Ok(pipeline)
    }

    /// The camera prepass's pipeline writing depth, normals and roughness (M9 9.0b4), and with
    /// `lobes` the lobes target too (M9 9.7c), for draws from `geometry`: single-sample, both
    /// faces (as the depth-only prepass), the forward pass's push constants.
    pub(crate) fn prepass_normals(
        &mut self,
        device: &dyn Device,
        geometry: Geometry,
        lobes: bool,
        shader: Option<&ShaderShape>,
    ) -> Result<Pipeline, RenderError> {
        let key = (geometry, lobes, shader.cloned());
        if let Some(p) = self.prepass_normals.get(&key) {
            return Ok(*p);
        }
        let slot = usize::from(lobes);
        let entry = PREPASS_NORMALS_ENTRIES[slot];
        let fragment = match (shader, &self.prepass_normals_fs[slot]) {
            (Some(shape), _) => self.pass_stage(device, entry, Stage::Fragment, shape)?,
            (None, Some(f)) => f.clone(),
            (None, None) => {
                let module = compile(
                    device,
                    self.compiler.as_ref(),
                    "forward.slang",
                    entry,
                    Stage::Fragment,
                )?;
                self.prepass_normals_fs[slot]
                    .insert(module.source())
                    .clone()
            }
        };
        let mut colors = vec![PREPASS_NORMALS];
        colors.extend(lobes.then_some(PREPASS_LOBES));
        let vertex = match geometry {
            Geometry::Mesh => self.mesh_vertex(device, shader)?,
            Geometry::Meshlets | Geometry::MeshTasks => None,
        };
        let raster = Raster {
            vertex,
            fragment: Some(fragment),
            colors,
            depth: DepthState {
                format: DEPTH,
                compare: CompareOp::GreaterEqual,
                write: true,
            },
            samples: SampleCount::X1,
            cull: CullMode::None,
            blend: BlendMode::Opaque,
            color_writes: ColorWrites::ALL,
            label: format!(
                "prepass normals {geometry:?} lobes {lobes}{}",
                if shader.is_some() {
                    " shader graph"
                } else {
                    ""
                }
            ),
        };
        let pipeline = self.create(device, geometry, raster)?;
        self.prepass_normals.insert(key, pipeline);
        Ok(pipeline)
    }

    /// `pass`'s pipeline running the shader graph part `shader` (ADR-0386), compiled on first use.
    pub(crate) fn mask_pass(
        &mut self,
        device: &dyn Device,
        pass: MaskPass,
        shader: &ShaderShape,
    ) -> Result<Pipeline, RenderError> {
        let key = (pass, shader.clone());
        if let Some(p) = self.mask_shaped.get(&key) {
            return Ok(*p);
        }
        let (vs, fs) = pass.entries();
        let vertex = self.pass_stage(device, vs, Stage::Vertex, shader)?;
        let fragment = self.pass_stage(device, fs, Stage::Fragment, shader)?;
        let pipeline = device.create_graphics_pipeline(&pass.desc(vertex, fragment, true))?;
        self.mask_shaped.insert(key, pipeline);
        Ok(pipeline)
    }

    /// `forward.slang`'s `entry` specialized to a shader graph's pass shape, compiled once.
    fn pass_stage(
        &mut self,
        device: &dyn Device,
        entry: &'static str,
        stage: Stage,
        shader: &ShaderShape,
    ) -> Result<ShaderSource, RenderError> {
        let key = (entry, shader.clone());
        if let Some(source) = self.pass_stages.get(&key) {
            return Ok(source.clone());
        }
        let mut dirs = include_dirs();
        dirs.push(self.generated_dir(shader)?);
        let module = compile_in(
            device,
            self.compiler.as_ref(),
            "forward.slang",
            entry,
            stage,
            shader.defines(),
            dirs,
        )?;
        self.pass_stages.insert(key, module.source());
        Ok(module.source())
    }

    /// The mesh path's vertex stage running `shader`'s World Position Offset (M21 21.13), compiled
    /// once per graph (`None`: the graph offsets nothing, so `vs` as compiled without one).
    fn mesh_vertex(
        &mut self,
        device: &dyn Device,
        shader: Option<&ShaderShape>,
    ) -> Result<Option<ShaderSource>, RenderError> {
        shader
            .and_then(ShaderShape::vertex)
            .map(|v| self.pass_stage(device, "vs", Stage::Vertex, &v))
            .transpose()
    }

    /// The program shape forward pipeline `forward` was made for (`None`: the base shader, or
    /// not a forward pipeline).
    pub(crate) fn shape_of(&self, forward: Pipeline) -> Option<&ProgramShape> {
        self.variants
            .iter()
            .find(|(_, p)| **p == forward)
            .and_then(|(key, _)| key.2.as_ref())
    }

    /// Depth-only pipeline for shadow casters.
    pub(crate) fn shadow(&self) -> Pipeline {
        self.shadow
    }

    /// The cascades' caster pipelines: opaque depth, cut-out depth, blended optical depth.
    pub(crate) fn shadow_pipelines(&self) -> crate::shadow_pass::ShadowPipelines {
        crate::shadow_pass::ShadowPipelines {
            depth: self.shadow,
            cutout: self.shadow_layers.0,
            optical: self.shadow_layers.1,
        }
    }

    /// Depth-only pipeline for meshlet shadow casters (`meshlet_shadow_vs`).
    pub(crate) fn meshlet_shadow(&self) -> Pipeline {
        self.meshlet_shadow
    }

    /// Depth-only mesh pipeline for meshlet shadow casters on the mesh-shader path, if the device
    /// takes it.
    pub(crate) fn meshlet_shadow_mesh(&self) -> Option<Pipeline> {
        self.mesh_stages.as_ref().map(|m| m.shadow)
    }

    /// The HZB build's compute pipeline.
    pub(crate) fn hzb(&self) -> Pipeline {
        self.hzb
    }

    /// Whether the device runs virtual shadow maps.
    pub(crate) fn vsm_supported(&self) -> bool {
        self.vsm_supported
    }

    /// Virtual shadow maps' page work and caster pipelines, compiled on first use (`None` where
    /// the device can't run them).
    pub(crate) fn vsm(&mut self, device: &dyn Device) -> Result<Option<VsmSet>, RenderError> {
        if self.vsm.is_none() && self.vsm_supported {
            self.vsm = Some(vsm_set(device, self.compiler.as_ref(), self.cull.scan)?);
        }
        Ok(self.vsm)
    }

    /// Auto-exposure's metering kernels (`exposure.slang`), compiled on first use.
    pub(crate) fn exposure(
        &mut self,
        device: &dyn Device,
    ) -> Result<crate::exposure::ExposurePipelines, RenderError> {
        if let Some(p) = self.exposure {
            return Ok(p);
        }
        let compiler = self.compiler.as_ref();
        let pipelines = crate::exposure::ExposurePipelines {
            clear: compute_pipeline(device, compiler, "exposure.slang", "exposure_clear")?,
            histogram: compute_pipeline(device, compiler, "exposure.slang", "exposure_histogram")?,
        };
        self.exposure = Some(pipelines);
        Ok(pipelines)
    }

    /// Depth of field's pipelines, compiled on first use.
    /// The `coc` view's kernel (M16 16.7a), compiled once.
    pub(crate) fn dof_coc(&mut self, device: &dyn Device) -> Result<Pipeline, RenderError> {
        if let Some(p) = self.dof_coc {
            return Ok(p);
        }
        let p = compute_pipeline(device, self.compiler.as_ref(), "dof.slang", "dof_coc_view")?;
        self.dof_coc = Some(p);
        Ok(p)
    }

    pub(crate) fn dof(
        &mut self,
        device: &dyn Device,
    ) -> Result<crate::post::dof::DofPipelines, RenderError> {
        match self.dof {
            Some(p) => Ok(p),
            None => {
                let p = crate::post::dof::DofPipelines::new(device, self.compiler.as_ref())?;
                Ok(*self.dof.insert(p))
            }
        }
    }

    /// Motion blur's pipelines, compiled on first use.
    pub(crate) fn motion_blur(
        &mut self,
        device: &dyn Device,
    ) -> Result<crate::post::motion_blur::MotionBlurPipelines, RenderError> {
        match self.motion_blur {
            Some(p) => Ok(p),
            None => {
                let p = crate::post::motion_blur::MotionBlurPipelines::new(
                    device,
                    self.compiler.as_ref(),
                )?;
                Ok(*self.motion_blur.insert(p))
            }
        }
    }

    /// The shader compiler (pipelines built on demand elsewhere, e.g. GI's).
    pub(crate) fn compiler(&self) -> &dyn ShaderCompiler {
        self.compiler.as_ref()
    }

    /// [`Pipelines::compiler`], to hold while the pipelines change.
    pub(crate) fn shared_compiler(&self) -> std::sync::Arc<dyn ShaderCompiler> {
        std::sync::Arc::clone(&self.compiler)
    }

    /// The own temporal resolve's compute pipelines.
    pub(crate) fn temporal(&self) -> crate::temporal::own::OwnPipelines {
        self.temporal
    }

    /// The `meshlet.cull` pass's compute pipelines.
    pub(crate) fn cull(&self) -> crate::meshlet_pass::CullPipelines {
        self.cull
    }

    /// Creates `raster` with `geometry`'s vertex source: a vertex shader, or the object and mesh
    /// stages (an error when the device doesn't take the mesh-shader path).
    fn create(
        &self,
        device: &dyn Device,
        geometry: Geometry,
        raster: Raster,
    ) -> Result<Pipeline, RenderError> {
        debug_assert!(
            geometry == Geometry::Mesh || raster.vertex.is_none(),
            "only the mesh path offsets vertices"
        );
        let vertex = match geometry {
            Geometry::Mesh => raster.vertex.unwrap_or_else(|| self.forward.0.clone()),
            Geometry::Meshlets => self.meshlet_vs.clone(),
            Geometry::MeshTasks => {
                let stages = self.mesh_stages.as_ref().ok_or_else(|| {
                    RhiError::Unsupported(format!("{}: no mesh-shader path", raster.label))
                })?;
                return Ok(device.create_mesh_pipeline(&MeshPipelineDesc {
                    object: Some(stages.object.clone()),
                    mesh: stages.mesh.clone(),
                    fragment: raster.fragment,
                    color_formats: raster.colors,
                    depth: Some(raster.depth),
                    samples: raster.samples,
                    cull: raster.cull,
                    blend: raster.blend,
                    color_writes: raster.color_writes,
                    label: raster.label,
                })?);
            }
        };
        Ok(device.create_graphics_pipeline(&GraphicsPipelineDesc {
            vertex,
            fragment: raster.fragment,
            color_formats: raster.colors,
            depth: Some(raster.depth),
            samples: raster.samples,
            cull: raster.cull,
            blend: raster.blend,
            color_writes: raster.color_writes,
            label: raster.label,
        })?)
    }

    /// The forward pipeline for the wireframe (`additive` false) and overdraw (`additive` true) view
    /// modes: every face of every surface, no depth test or write.
    pub(crate) fn debug(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
        additive: bool,
        geometry: Geometry,
    ) -> Result<Pipeline, RenderError> {
        let key = (samples.get(), additive, geometry);
        if let Some(p) = self.debug.get(&key) {
            return Ok(*p);
        }
        let raster = Raster {
            vertex: None,
            fragment: Some(self.forward.1.clone()),
            colors: vec![HDR, MOTION],
            depth: DepthState {
                format: DEPTH,
                compare: CompareOp::Always,
                write: false,
            },
            samples,
            cull: CullMode::None,
            blend: if additive {
                BlendMode::Additive
            } else {
                BlendMode::Opaque
            },
            color_writes: color_only(),
            label: format!(
                "forward x{} {} {geometry:?}",
                samples.get(),
                if additive { "overdraw" } else { "wireframe" }
            ),
        };
        let pipeline = self.create(device, geometry, raster)?;
        self.debug.insert(key, pipeline);
        Ok(pipeline)
    }

    /// The pipeline a draw uses in `view_mode`: the debug pipelines for wireframe and overdraw,
    /// else the forward variant.
    pub(crate) fn for_view(
        &mut self,
        device: &dyn Device,
        view_mode: crate::ViewMode,
        variant: (SampleCount, SurfaceState),
        shape: Option<&ProgramShape>,
        geometry: Geometry,
    ) -> Result<Pipeline, RenderError> {
        match view_mode {
            crate::ViewMode::wireframe => self.debug(device, variant.0, false, geometry),
            crate::ViewMode::overdraw => self.debug(device, variant.0, true, geometry),
            // The scene adds nothing in the particles' overdraw view (`fs` returns zero there).
            crate::ViewMode::vfx_overdraw => self.debug(device, variant.0, true, geometry),
            _ => self.forward(device, variant, shape, geometry),
        }
    }

    /// The forward pipeline for a sample count, a material's surface state (culling, blending,
    /// depth), program shape and vertex source; one per combination used (ADR-0162's typed key).
    pub(crate) fn forward(
        &mut self,
        device: &dyn Device,
        (samples, state): (SampleCount, SurfaceState),
        shape: Option<&ProgramShape>,
        geometry: Geometry,
    ) -> Result<Pipeline, RenderError> {
        let key = (samples.get(), state, shape.cloned(), geometry);
        if let Some(p) = self.variants.get(&key) {
            return Ok(*p);
        }
        let fragment = self.fragment(device, shape)?;
        let vertex = match geometry {
            Geometry::Mesh => self.mesh_vertex(device, shape.and_then(ProgramShape::shader))?,
            Geometry::Meshlets | Geometry::MeshTasks => None,
        };
        let raster = Raster {
            vertex,
            fragment: Some(fragment),
            colors: vec![HDR, MOTION],
            depth: DepthState {
                format: DEPTH,
                compare: match state.depth_test {
                    true => CompareOp::GreaterEqual,
                    false => CompareOp::Always,
                },
                write: state.depth_write,
            },
            samples,
            cull: state.cull,
            blend: state.blend,
            color_writes: match (state.blended(), state.writes_color()) {
                (true, _) => color_only(),
                (false, true) => ColorWrites::ALL,
                (false, false) => ColorWrites::only(&[]).expect("no targets"),
            },
            label: forward_label(samples, state, shape.is_some(), geometry),
        };
        let pipeline = self.create(device, geometry, raster)?;
        self.variants.insert(key, pipeline);
        Ok(pipeline)
    }
}

/// A forward pipeline's debug label, naming the state that isn't the opaque default.
fn forward_label(
    samples: SampleCount,
    state: SurfaceState,
    layered: bool,
    geometry: Geometry,
) -> String {
    let opaque = SurfaceState::OPAQUE;
    let mut label = format!("forward x{}", samples.get());
    if state.cull != opaque.cull {
        label.push_str(&format!(" cull {:?}", state.cull));
    }
    if state.blend != opaque.blend {
        label.push_str(&format!(" {:?}", state.blend));
    }
    if !state.depth_test {
        label.push_str(" untested");
    }
    // Opaque surfaces write depth and blended ones don't, unless the material says otherwise.
    if state.depth_write == state.blended() {
        label.push_str(match state.depth_write {
            true => " depth-written",
            false => " depth-unwritten",
        });
    }
    if state.alpha_prepass {
        label.push_str(" alpha-prepass");
    }
    if layered {
        label.push_str(" layered");
    }
    format!("{label} {geometry:?}")
}

/// Compiles the mesh-shader path's stages and creates its shadow pipeline (4.3b).
fn mesh_stages(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
) -> Result<MeshStages, RenderError> {
    let stage = |entry: &str, stage: Stage| -> Result<(ShaderSource, [u32; 3]), RenderError> {
        let module = compile(device, compiler, "meshlet.slang", entry, stage)?;
        let threads = module
            .reflection
            .threads_per_group
            .ok_or_else(|| RenderError::Shader(format!("{entry}: no thread group size")))?;
        Ok((module.source(), threads))
    };
    let (object, threads) = stage("meshlet_object", Stage::Amplification)?;
    let object = ObjectStage {
        shader: object,
        threads_per_group: threads,
        payload_bytes: crate::meshlet::OBJECT_ENTRIES * 8,
    };
    let mesh_stage = |entry: &str| -> Result<MeshStage, RenderError> {
        let (shader, threads) = stage(entry, Stage::Mesh)?;
        Ok(MeshStage {
            shader,
            threads_per_group: threads,
            max_vertices: crate::meshlet::MESH_OUTPUTS,
            max_primitives: crate::meshlet::MESH_OUTPUTS,
        })
    };
    let mesh = mesh_stage("meshlet_mesh")?;
    let shadow = device.create_mesh_pipeline(&MeshPipelineDesc {
        object: Some(object.clone()),
        mesh: mesh_stage("meshlet_shadow_mesh")?,
        fragment: None,
        color_formats: Vec::new(),
        depth: Some(DepthState {
            format: DEPTH,
            compare: CompareOp::GreaterEqual,
            write: true,
        }),
        samples: SampleCount::X1,
        cull: CullMode::None,
        blend: BlendMode::Opaque,
        color_writes: concordia_rhi::ColorWrites::ALL,
        label: "meshlet shadow depth (mesh)".into(),
    })?;
    Ok(MeshStages {
        object,
        mesh,
        shadow,
    })
}
