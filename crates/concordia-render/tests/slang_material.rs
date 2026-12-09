//! The Slang material (M21 21.14a, ADR-0441): a hand-written `.slang` file implementing the
//! generated graphs' contract renders through every pass with no pipeline family of its own. Its
//! parameters are material data (an override changes the colour, not the code), its World
//! Position Offset moves the surface and its shadow, it draws under every blend mode, the GPU
//! matches its CPU stand-in within the declared tolerance, `slangc`'s refusals name its file and
//! line, and an edit rebuilds only its own pipelines.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{Scene, renderer};
use concordia_assets::{
    AlphaMode, AssetRef, Material, MeshRenderer, read_material, read_slang_module,
};
use concordia_core::math::{Quat, Vec3};
use concordia_material_graph::{ParamValue, SlangCompile, emit_slang};
use concordia_render::shadow::CascadeSettings;
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{
    Camera, DirectionalLight, Image, Msaa, Projection, Renderer, SlangMaterialCompiler, Tonemap,
    View,
};
use concordia_shaders::{CompileRequest, ShaderCompiler, ShaderError, ShaderModule, Target};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/slang");
const SLANG_FILE: &str = "materials/wobble.slang";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

/// The wobble fixture with `code` as its Slang, `overrides` on its parameters, drawn under
/// `alpha` (unlit when `unlit`), as an import leaves it.
fn wobble_with(
    code: &str,
    overrides: &[(&str, ParamValue)],
    alpha: AlphaMode,
    unlit: bool,
) -> Material {
    let mut m = read_material(&fixture("wobble.material.ron")).unwrap();
    let slang = m.slang.as_mut().unwrap();
    for (name, value) in overrides {
        slang.parameters.insert((*name).to_owned(), value.clone());
    }
    let module = read_slang_module(Path::new(SLANG_FILE), code).unwrap();
    m.slang.as_mut().unwrap().module = Some(module);
    m.alpha_mode = alpha;
    m.unlit = unlit;
    m.validate().unwrap();
    m
}

fn wobble(overrides: &[(&str, ParamValue)], alpha: AlphaMode, unlit: bool) -> Material {
    wobble_with(&fixture("wobble.slang"), overrides, alpha, unlit)
}

/// The material's CPU stand-in alone: its graph under its parameter values and the Slang's bound.
fn stand_in(m: &Material) -> Material {
    let slang = m.slang.clone().unwrap();
    Material {
        shader: Some(m.shader.as_ref().unwrap().with_parameters(&slang.values())),
        max_world_position_offset: m.displacement().unwrap_or(1.0),
        slang: None,
        ..m.clone()
    }
}

fn color(rgba: [f32; 4]) -> (&'static str, ParamValue) {
    ("tint", ParamValue::Color(rgba))
}

/// Sets the world's simulated time.
fn at_time(s: &mut Scene, time: f64) {
    s.world.insert_resource(concordia_terra::SimClock {
        time,
        ..concordia_terra::SimClock::new(concordia_core::time::TickRate::HZ_60)
    });
}

fn put(s: &mut Scene, material: AssetRef, at: Vec3, scale: f32, casts: bool) {
    let id = s.entity(at, Quat::IDENTITY, Vec3::splat(scale));
    let renderer = MeshRenderer {
        mesh: "builtin:mesh/plane".parse().unwrap(),
        material,
        cast_shadows: casts,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
}

fn look(s: &mut Scene, eye: Vec3) {
    let camera = Camera {
        projection: Projection::default(),
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    s.camera(eye, Vec3::ZERO, camera);
}

/// Writes `image` under `target/m21/21.14a/` when `CONCORDIA_SCREENSHOTS=1`.
fn screenshot(name: &str, image: &Image) {
    if std::env::var("CONCORDIA_SCREENSHOTS").as_deref() != Ok("1") {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.14a");
    std::fs::create_dir_all(&dir).expect("screenshot folder");
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).expect("screenshot file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&image.rgba).expect("png data");
}

const SIZE: (u32, u32) = (200, 150);

/// An unlit plane of `material` seen from above at `time`, over a dark grey floor.
fn plane_scene(material: Material, time: f64) -> Scene {
    let mut s = Scene::new();
    let floor = s.material("floor", common::unlit([0.05, 0.05, 0.05, 1.0]));
    put(&mut s, floor, Vec3::new(0.0, -0.5, 0.0), 20.0, false);
    let m = s.material("slang", material);
    put(&mut s, m, Vec3::ZERO, 1.5, false);
    at_time(&mut s, time);
    look(&mut s, Vec3::new(0.0, 4.0, 0.01));
    s
}

fn render(r: &mut Renderer, mut s: Scene) -> Image {
    s.render(r, SIZE.0, SIZE.1)
}

fn centre(image: &Image) -> [u8; 4] {
    common::pixel(image, image.width / 2, image.height / 2)
}

/// Pixels differing by more than `tolerance` (a fraction of full scale) per channel.
fn off_by(a: &Image, b: &Image, tolerance: f32) -> usize {
    common::differing(a, b, (tolerance * 255.0).round() as u8)
}

#[test]
fn a_slang_material_renders_its_colour_and_wobbles_over_time() {
    let Some(mut r) = renderer() else { return };
    let m = wobble(&[], AlphaMode::Opaque, true);
    let early = render(&mut r, plane_scene(m.clone(), 0.0));
    let late = render(&mut r, plane_scene(m, std::f64::consts::FRAC_PI_4));
    screenshot("wobble_t0", &early);
    screenshot("wobble_t0.79", &late);
    // The override's blue tint, unlit (linear 0.1, 0.4, 0.9 on screen as the frame encodes it).
    let c = centre(&early);
    assert!(c[2] > c[1] && c[1] > c[0] && c[2] > 200, "tinted: {c:?}");
    // sin(0) = 0, then sin(π/2) moves it 0.25 m along x.
    let moved = common::differing(&early, &late, 24);
    assert!(moved > 300, "it sways: {moved} px");
}

#[test]
fn an_instance_override_changes_the_colour_not_the_code() {
    let Some(mut r) = renderer() else { return };
    let blue = render(
        &mut r,
        plane_scene(wobble(&[], AlphaMode::Opaque, true), 0.0),
    );
    let pipelines = r.forward_pipelines();
    let red = wobble(&[color([0.9, 0.1, 0.05, 1.0])], AlphaMode::Opaque, true);
    let red = render(&mut r, plane_scene(red, 0.0));
    screenshot("override_red", &red);
    let (b, c) = (centre(&blue), centre(&red));
    assert!(
        c[0] > 200 && c[2] < 100 && b[2] > 200,
        "blue {b:?}, then red {c:?}"
    );
    assert_eq!(
        r.forward_pipelines(),
        pipelines,
        "values are data: no new pipeline"
    );
}

/// A lit plane swaying 0.5 m along x over a floor under the sun, its shadow cast through
/// `technique`'s casters.
fn shadow_scene(time: f64, casts: bool) -> Scene {
    let mut s = Scene::new();
    let floor = s.material(
        "floor",
        read_material(r#"(nodes: { "surface": Slab((base_color: (0.7, 0.7, 0.7, 1.0), roughness: 0.9)) }, root: "surface")"#).unwrap(),
    );
    put(&mut s, floor, Vec3::ZERO, 14.0, true);
    let leaf = s.material(
        "leaf",
        wobble(
            &[
                ("amplitude", ParamValue::Float(0.5)),
                ("speed", ParamValue::Float(std::f32::consts::PI)),
            ],
            AlphaMode::Opaque,
            false,
        ),
    );
    put(&mut s, leaf, Vec3::new(0.0, 1.5, 0.0), 1.6, casts);
    let sun = Vec3::new(0.15, -1.0, -0.35);
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, sun.normalize()),
        Vec3::ONE,
    );
    let light = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: 50_000.0,
        shadows: Some(CascadeSettings {
            cascades: 2,
            resolution: 1024,
            ..CascadeSettings::default()
        }),
        ..Default::default()
    };
    s.world.insert(id, light).unwrap();
    at_time(&mut s, time);
    let view = View {
        eye: Vec3::new(0.0, 9.0, 7.0),
        target: Vec3::ZERO,
        projection: Projection::default(),
    };
    let camera = Camera {
        projection: view.projection,
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    s.camera(view.eye, view.target, camera);
    s
}

fn shadow_x(lit: &Image, shadowed: &Image) -> (usize, f32) {
    let pixels: Vec<u32> = (0..lit.height)
        .flat_map(|y| (0..lit.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (a, b) = (common::pixel(lit, x, y), common::pixel(shadowed, x, y));
            i32::from(b[0]) + 25 < i32::from(a[0])
        })
        .map(|(x, _)| x)
        .collect();
    let mean = pixels.iter().map(|x| *x as f32).sum::<f32>() / pixels.len().max(1) as f32;
    (pixels.len(), mean)
}

#[test]
fn its_shadow_follows_the_world_position_offset() {
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        let Some(mut r) = renderer() else { return };
        r.set_shadows(technique);
        let mut frame = |time: f64, casts: bool| {
            let mut s = shadow_scene(time, casts);
            s.render(&mut r, 320, 240)
        };
        // sin(π t): +0.5 m at t = 0.5, −0.5 m at t = 1.5.
        let (a, c) = (frame(0.5, true), frame(1.5, true));
        let (b, d) = (frame(0.5, false), frame(1.5, false));
        if r.stats().shadows.technique != technique {
            eprintln!("{technique:?} not supported here; skipped");
            continue;
        }
        let name = format!("{technique:?}").to_lowercase();
        screenshot(&format!("{name}_shadow_t0.5"), &a);
        screenshot(&format!("{name}_shadow_t1.5"), &c);
        let ((n0, x0), (n1, x1)) = (shadow_x(&b, &a), shadow_x(&d, &c));
        assert!(
            n0 > 150 && n1 > 150,
            "{technique:?}: shadows of {n0} and {n1} px"
        );
        assert!(
            x0 > x1 + 15.0,
            "{technique:?}: the shadow follows the sway: {x0} vs {x1}"
        );
    }
}

#[test]
fn it_draws_under_every_blend_mode_as_its_stand_in_does() {
    let Some(mut r) = renderer() else { return };
    let half = color([0.1, 0.4, 0.9, 0.5]);
    for (name, alpha) in [
        ("opaque", AlphaMode::Opaque),
        ("mask", AlphaMode::Mask { cutoff: 0.3 }),
        ("blend", AlphaMode::Blend),
        ("additive", AlphaMode::Additive),
        ("premultiplied", AlphaMode::Premultiplied),
    ] {
        let m = wobble(std::slice::from_ref(&half), alpha, true);
        let gpu = render(&mut r, plane_scene(m.clone(), 0.3));
        let cpu = render(&mut r, plane_scene(stand_in(&m), 0.3));
        screenshot(&format!("blend_{name}"), &gpu);
        let tolerance = m.slang.as_ref().unwrap().stand_in.tolerance().unwrap();
        let off = off_by(&gpu, &cpu, tolerance);
        assert!(off < 20, "{name}: {off} px differ from the stand-in");
        let c = centre(&gpu);
        assert!(c[2] > 30, "{name}: drawn ({c:?})");
    }
}

/// The oracle: the material's GPU Slang against its CPU stand-in (drawn through the generated
/// graph, which ADR-0386's op tests hold to the CPU evaluator) at `times`, within the tolerance
/// the material declares; `Err` with the reason when the stand-in is declared approximate.
fn oracle(r: &mut Renderer, m: &Material, times: &[f64]) -> Result<usize, String> {
    let declared = &m.slang.as_ref().unwrap().stand_in;
    let Some(tolerance) = declared.tolerance() else {
        return Err(format!("{declared:?}"));
    };
    let mut worst = 0;
    for (i, t) in times.iter().enumerate() {
        let gpu = render(r, plane_scene(m.clone(), *t));
        let cpu = render(r, plane_scene(stand_in(m), *t));
        if i == 0 {
            screenshot("oracle_slang", &gpu);
            screenshot("oracle_stand_in", &cpu);
        }
        worst = worst.max(off_by(&gpu, &cpu, tolerance));
    }
    Ok(worst)
}

#[test]
fn the_gpu_slang_matches_its_cpu_stand_in_within_the_declared_tolerance() {
    let Some(mut r) = renderer() else { return };
    let times = [0.0, 0.4, 1.1, 2.7];
    for unlit in [true, false] {
        let m = wobble(&[], AlphaMode::Opaque, unlit);
        let off = oracle(&mut r, &m, &times).expect("declared matching");
        assert!(off < 20, "unlit {unlit}: {off} px beyond the tolerance");
    }
    // The CPU evaluator gives the stand-in's drives with the material's values.
    let m = wobble(&[], AlphaMode::Opaque, true);
    let program = concordia_material::MaterialProgram::compile(&m).unwrap();
    let driven = program
        .shader()
        .unwrap()
        .eval(&Default::default(), &|_, _| [1.0; 4]);
    let values: Vec<(&str, [f32; 4])> = driven
        .iter()
        .map(|d| (d.target.as_str(), d.value.c))
        .collect();
    assert_eq!(values[0], ("surface.base_color", [0.1, 0.4, 0.9, 1.0]));
    assert_eq!(values[1], ("surface.roughness", [0.6, 0.0, 0.0, 0.0]));
    // A Slang that drifts from its stand-in is caught.
    let drifted = fixture("wobble.slang").replace(
        "o.surface_base_color = p.tint;",
        "o.surface_base_color = p.tint.bgra;",
    );
    let off = oracle(
        &mut r,
        &wobble_with(&drifted, &[], AlphaMode::Opaque, true),
        &times[..1],
    )
    .unwrap();
    assert!(off > 1000, "the drift is seen: {off} px");
    // An approximate stand-in is reported, not compared.
    let mut approximate = wobble(&[], AlphaMode::Opaque, true);
    approximate.slang.as_mut().unwrap().stand_in = concordia_material_graph::StandIn::Approximate {
        reason: "no sway on the CPU".to_owned(),
    };
    let reported = oracle(&mut r, &approximate, &times).unwrap_err();
    eprintln!("approximate stand-in reported: {reported}");
    assert!(reported.contains("no sway on the CPU"));
}

/// The import compiler over `inner` for the backend under test.
fn import_compiler(inner: Box<dyn ShaderCompiler>) -> SlangMaterialCompiler {
    let dir = std::env::temp_dir().join("concordia-slang-material-tests");
    SlangMaterialCompiler::new(inner, Target::from(common::backend()), dir)
}

fn compiled(code: &str) -> Result<(), Vec<String>> {
    let m = wobble_with(code, &[], AlphaMode::Opaque, false);
    let program = m.shader_program().unwrap().unwrap();
    import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()))
        .compile(&emit_slang(&program), program.vertex_drive().is_some())
        .map_err(|p| p.iter().map(ToString::to_string).collect())
}

#[test]
fn slangc_refusals_name_the_slang_file_and_line() {
    let wobble = fixture("wobble.slang");
    let with = |from: &str, to: &str| compiled(&wobble.replace(from, to));
    compiled(&wobble).expect("the fixture compiles");
    let roughness = "o.surface_roughness = 0.6;";
    with(roughness, "o.surface_roughness = 0.6 + fwidth(cx.i.uv0.x);")
        .expect("derivatives are fine per pixel");
    let syntax = with(roughness, "o.surface_roughness = 0.6").unwrap_err();
    assert!(
        syntax
            .iter()
            .any(|p| p.starts_with(&format!("{SLANG_FILE}:2"))),
        "{syntax:?}"
    );
    let typed = with(roughness, "o.surface_roughness = float3(0.6);").unwrap_err();
    assert!(
        typed
            .iter()
            .any(|p| p.starts_with(&format!("{SLANG_FILE}:24:")) && p.contains("type")),
        "{typed:?}"
    );
    // Past the import's own check, the vertex stage's compile refuses a derivative too.
    let vertex = with("sin(cx.i.time * p.speed)", "ddx(cx.i.world.x)").unwrap_err();
    assert!(!vertex.is_empty(), "{vertex:?}");
    let missing = with("void material_pixel", "void colour").unwrap_err();
    assert!(!missing.is_empty(), "{missing:?}");
}

/// A compiler recording every request it is given.
struct Recording {
    inner: Box<dyn ShaderCompiler>,
    seen: Arc<Mutex<Vec<CompileRequest>>>,
}

impl ShaderCompiler for Recording {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        self.seen.lock().unwrap().push(request.clone());
        self.inner.compile(request)
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// The generated module folder a material's pipelines compile with (its code's hash).
fn module_dir(m: &Material) -> String {
    let program = concordia_material::MaterialProgram::compile(m).unwrap();
    blake3::hash(emit_slang(program.shader().unwrap()).as_bytes())
        .to_hex()
        .to_string()
}

#[test]
fn editing_the_slang_rebuilds_only_its_own_pipelines() {
    let Some(device) = common::device() else {
        return;
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let compiler = Recording {
        inner: Box::new(concordia_testkit::shaders::shader_compiler()),
        seen: seen.clone(),
    };
    let mut r = Renderer::new(device, Box::new(compiler)).expect("renderer");
    let lit = wobble(&[], AlphaMode::Opaque, false);
    let graph = stand_in(&wobble(
        &[color([0.2, 0.8, 0.2, 1.0])],
        AlphaMode::Opaque,
        false,
    ));
    let mut s = shadow_scene(0.5, true);
    let other = s.material("graph", graph.clone());
    put(&mut s, other, Vec3::new(-3.0, 0.5, 0.0), 1.0, true);
    let slang = s.material("slang", lit.clone());
    put(&mut s, slang, Vec3::new(3.0, 0.5, 0.0), 1.0, true);
    let before = s.render(&mut r, 160, 120);
    let pipelines = r.forward_pipelines();
    seen.lock().unwrap().clear();
    let edited = wobble_with(
        &fixture("wobble.slang")
            .replace("o.surface_roughness = 0.6;", "o.surface_roughness = 0.2;"),
        &[],
        AlphaMode::Opaque,
        false,
    );
    s.material("slang", edited.clone());
    let after = s.render(&mut r, 160, 120);
    let requests = seen.lock().unwrap().clone();
    let (fresh, old, kept) = (module_dir(&edited), module_dir(&lit), module_dir(&graph));
    let dir_of = |q: &CompileRequest| {
        q.include_dirs
            .last()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
    };
    assert!(!requests.is_empty(), "the edit compiled its variants");
    for q in &requests {
        assert_eq!(
            dir_of(q).as_deref(),
            Some(fresh.as_str()),
            "{} {} recompiled",
            q.path.display(),
            q.entry
        );
    }
    assert!(fresh != old && fresh != kept);
    assert_eq!(
        r.forward_pipelines(),
        pipelines + 1,
        "one new forward variant"
    );
    assert!(common::differing(&before, &after, 2) > 0, "the edit shows");
    eprintln!(
        "the edit compiled {} entries, all in its own module",
        requests.len()
    );
}

/// Reports (never asserts, V10) a Slang material's forward and frame time against its
/// equivalent graph material (64 swaying grids), and the import's check and compile times. Run
/// with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement (V10): run by hand with --ignored --nocapture"]
fn slang_cost_and_compile_time_are_reported() {
    let Some(mut r) = renderer() else { return };
    r.set_perf_mode(true);
    let dense = common::grid(64);
    let mut timed = |material: Material| {
        let mut s = Scene::new();
        let mesh = s.assets.insert_mesh("dense", dense.clone());
        let m = s.material("m", material);
        for i in 0..64 {
            let at = Vec3::new((i % 8) as f32 - 3.5, (i / 8) as f32 - 3.5, 0.0);
            let id = s.entity(at, Quat::IDENTITY, Vec3::splat(0.9));
            let renderer = MeshRenderer {
                mesh: mesh.clone(),
                material: m.clone(),
                cast_shadows: false,
                ..Default::default()
            };
            s.world.insert(id, renderer).unwrap();
        }
        s.camera(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Camera::reference());
        at_time(&mut s, 0.3);
        common::median_pass_times(&mut r, &mut s, (1280, 720), 60)
    };
    let m = wobble(&[], AlphaMode::Opaque, false);
    let graph = timed(stand_in(&m));
    let slang = timed(m.clone());
    let graph_again = timed(stand_in(&m));
    let at = |t: &std::collections::BTreeMap<String, f64>, k: &str| {
        t.get(k).copied().unwrap_or(f64::NAN)
    };
    eprintln!(
        "Slang material ({:?}): forward {:.3} ms (graph {:.3} / {:.3} ms), frame {:.3} ms (graph {:.3} / {:.3} ms)",
        common::backend(),
        at(&slang, "forward"),
        at(&graph, "forward"),
        at(&graph_again, "forward"),
        at(&slang, "frame"),
        at(&graph, "frame"),
        at(&graph_again, "frame"),
    );
    let code = fixture("wobble.slang");
    let start = std::time::Instant::now();
    let module = read_slang_module(Path::new(SLANG_FILE), &code).unwrap();
    let problems = module.check(&m.shader_targets());
    let checked = start.elapsed();
    assert!(problems.is_empty());
    let program = m.shader_program().unwrap().unwrap();
    let generated = emit_slang(&program);
    let toolchain = concordia_shaders::SlangToolchain::locate().unwrap();
    let cold = import_compiler(Box::new(concordia_shaders::SlangcCompiler::new(toolchain)));
    let start = std::time::Instant::now();
    cold.compile(&generated, true).unwrap();
    let compile = start.elapsed();
    let cached = import_compiler(Box::new(concordia_testkit::shaders::shader_compiler()));
    cached.compile(&generated, true).unwrap();
    let start = std::time::Instant::now();
    cached.compile(&generated, true).unwrap();
    let hit = start.elapsed();
    eprintln!(
        "import: header and checks {:.3} ms; slangc (pixel + vertex entries) {:.1} ms cold, {:.3} ms from the DDC",
        checked.as_secs_f64() * 1e3,
        compile.as_secs_f64() * 1e3,
        hit.as_secs_f64() * 1e3
    );
}
