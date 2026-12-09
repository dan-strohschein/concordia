//! The material vertex stage (M21 21.13, ADR-0441): a shader graph's World Position Offset moves
//! a surface's vertices after skinning and instancing, and every pass follows it: the forward
//! pass, both shadow techniques' casters, motion vectors (last frame's offset at last frame's
//! time) and culling (bounds grown by the material's bound). The GPU matches the CPU oracle.

mod common;

use common::{Scene, grid, renderer, with_meshlets};
use concordia_assets::{Material, MeshData, MeshRenderer, Slab, read_material};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat3, Mat4, Quat, Vec3};
use concordia_material::MaterialProgram;
use concordia_material_graph::ShaderIn;
use concordia_render::shadow::CascadeSettings;
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{
    Camera, DirectionalLight, Image, MotionImage, Msaa, Projection, Renderer, Tonemap, View,
};

/// `slab` (RON) under a shader graph offsetting by `offset` (a node list whose `off` node is the
/// offset), bounded by `bound` metres.
fn offset_material(slab: &str, unlit: bool, nodes: &str, bound: f32) -> Material {
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab(({slab})) }},
    root: "surface",
    unlit: {unlit},
    max_world_position_offset: {bound:?},
    shader: (
        nodes: {{ {nodes} }},
        drives: {{ "vertex.world_position_offset": Link("off", "out") }},
    ),
)"#
    ))
    .expect("an offset material")
}

/// `amplitude` × (1, 0, 0) × a sine of period 2 s: +amplitude at 0.5 s, −amplitude at 1.5 s.
fn sway(amplitude: f32) -> String {
    format!(
        r#""wave": (op: "input.time_sine", inputs: {{"period": Value(Float(2.0))}}),
        "off": (op: "math.mul", inputs: {{"a": Link("wave", "out"), "b": Value(Vec3(({amplitude:?}, 0.0, 0.0)))}}),"#
    )
}

/// A constant offset.
fn constant(v: [f32; 3]) -> String {
    format!(
        r#""off": (op: "const.vec3", inputs: {{"value": Value(Vec3(({:?}, {:?}, {:?})))}}),"#,
        v[0], v[1], v[2]
    )
}

const WHITE: &str = "base_color: (1.0, 1.0, 1.0, 1.0), metallic: 1.0";
const GREY: &str = "base_color: (0.7, 0.7, 0.7, 1.0), roughness: 0.9";
const LEAF: &str = "base_color: (0.2, 0.6, 0.2, 1.0), roughness: 0.9";

/// Sets the world's simulated time.
fn at_time(s: &mut Scene, time: f64) {
    s.world.insert_resource(concordia_terra::SimClock {
        time,
        ..concordia_terra::SimClock::new(concordia_core::time::TickRate::HZ_60)
    });
}

/// Places `mesh` with `material` (its shadow cast when `casts`).
fn put(
    s: &mut Scene,
    mesh: concordia_assets::AssetRef,
    material: concordia_assets::AssetRef,
    at: (Vec3, Quat, Vec3),
    casts: bool,
) -> EntityId {
    let id = s.entity(at.0, at.1, at.2);
    let renderer = MeshRenderer {
        mesh,
        material,
        cast_shadows: casts,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
    id
}

/// Adds a camera seeing as `view` does: manual exposure, no post, no MSAA (call once per scene).
fn look(s: &mut Scene, view: &View) {
    let camera = Camera {
        projection: view.projection,
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    s.camera(view.eye, view.target, camera);
}

/// Renders `s` (with its camera from [`look`]) at `size`.
fn render_view(r: &mut Renderer, s: &mut Scene, size: (u32, u32)) -> Image {
    s.render(r, size.0, size.1)
}

/// Writes `image` under `target/m21/21.13/` when `CONCORDIA_SCREENSHOTS=1`.
fn screenshot(name: &str, image: &Image) {
    if std::env::var("CONCORDIA_SCREENSHOTS").as_deref() != Ok("1") {
        return;
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.13");
    std::fs::create_dir_all(&dir).expect("screenshot folder");
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).expect("screenshot file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&image.rgba).expect("png data");
}

/// The pixels where `shadowed` is darker than `lit` (the swaying plane's shadow), as (x, y).
fn shadow_pixels(lit: &Image, shadowed: &Image) -> Vec<(u32, u32)> {
    (0..lit.height)
        .flat_map(|y| (0..lit.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (a, b) = (common::pixel(lit, x, y), common::pixel(shadowed, x, y));
            i32::from(b[0]) + 25 < i32::from(a[0])
        })
        .collect()
}

fn mean_x(pixels: &[(u32, u32)]) -> f32 {
    pixels.iter().map(|p| p.0 as f32).sum::<f32>() / pixels.len().max(1) as f32
}

const SHOT: (u32, u32) = (320, 240);

fn shot_view() -> View {
    View {
        eye: Vec3::new(0.0, 9.0, 7.0),
        target: Vec3::new(0.0, 0.0, 0.0),
        projection: Projection::default(),
    }
}

/// A floor, the sun casting through `technique`, and a plane hovering 1.5 m over the floor that
/// sways ±1.2 m along x (its shadow cast when `casts`), at `time`.
fn swaying_scene(time: f64, casts: bool) -> Scene {
    let mut s = Scene::new();
    let floor = s.material(
        "floor",
        read_material(&format!(
            r#"(nodes: {{ "surface": Slab(({GREY})) }}, root: "surface")"#
        ))
        .unwrap(),
    );
    let plane: concordia_assets::AssetRef = "builtin:mesh/plane".parse().unwrap();
    put(
        &mut s,
        plane.clone(),
        floor,
        (Vec3::ZERO, Quat::IDENTITY, Vec3::splat(14.0)),
        true,
    );
    let leaf = s.material("leaf", offset_material(LEAF, false, &sway(1.2), 1.5));
    put(
        &mut s,
        plane,
        leaf,
        (Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, Vec3::splat(1.6)),
        casts,
    );
    let sun = Vec3::new(0.15, -1.0, -0.35);
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, sun.normalize()),
        Vec3::ONE,
    );
    let shadows = Some(CascadeSettings {
        cascades: 2,
        resolution: 1024,
        ..CascadeSettings::default()
    });
    let light = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: 50_000.0,
        shadows,
        ..Default::default()
    };
    s.world.insert(id, light).unwrap();
    at_time(&mut s, time);
    look(&mut s, &shot_view());
    s
}

/// A plane whose offset sways over time moves on screen, and its shadow on the floor moves with
/// it, through cascades and virtual shadow maps; on VSM the next frame after only the time changed
/// redraws its pages (a swaying caster is dynamic).
#[test]
fn a_swaying_plane_and_its_shadow_move_over_time() {
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        let Some(mut r) = renderer() else { return };
        r.set_shadows(technique);
        let mut frame = |time: f64, casts: bool| {
            let mut s = swaying_scene(time, casts);
            render_view(&mut r, &mut s, SHOT)
        };
        // Casting at both times back to back (only the time changes), then without its shadow.
        let (a, c) = (frame(0.5, true), frame(1.5, true));
        let (b, d) = (frame(0.5, false), frame(1.5, false));
        if r.stats().shadows.technique != technique {
            eprintln!("{technique:?} not supported here; skipped");
            continue;
        }
        let name = format!("{technique:?}").to_lowercase();
        screenshot(&format!("{name}_sway_t0.5"), &a);
        screenshot(&format!("{name}_sway_t1.5"), &c);
        let moved = common::differing(&b, &d, 24);
        assert!(
            moved > 400,
            "{technique:?}: the plane moved on screen: {moved} px"
        );
        let (before, after) = (shadow_pixels(&b, &a), shadow_pixels(&d, &c));
        assert!(
            before.len() > 150 && after.len() > 150,
            "{technique:?}: shadows {} and {} px",
            before.len(),
            after.len()
        );
        let (x0, x1) = (mean_x(&before), mean_x(&after));
        assert!(
            x0 > x1 + 30.0,
            "{technique:?}: the shadow follows the sway (+x at 0.5 s, −x at 1.5 s): {x0} vs {x1}"
        );
        // A fresh renderer at 1.5 s draws the same shadow: nothing stale was kept.
        let Some(mut fresh) = renderer() else { return };
        fresh.set_shadows(technique);
        let mut s = swaying_scene(1.5, true);
        let again = render_view(&mut fresh, &mut s, SHOT);
        let stale = common::differing(&again, &c, 24);
        assert!(
            stale < 40,
            "{technique:?}: {stale} px differ from a fresh frame"
        );
    }
}

/// On a still mesh under a still camera, an offset that changes with time writes the motion it
/// made since last frame (its offset at last frame's time), so TAA and motion blur don't smear
/// it; the same mesh without the offset writes none.
#[test]
fn motion_vectors_follow_an_animated_offset() {
    let Some(mut r) = renderer() else { return };
    r.set_motion_readback(true);
    let size = (320, 180);
    let view = View {
        eye: Vec3::new(0.0, 0.0, 5.0),
        target: Vec3::ZERO,
        projection: Projection::default(),
    };
    let mut s = Scene::new();
    let mesh = s.assets.insert_mesh("grid", grid(4));
    let swaying = s.material("swaying", offset_material(WHITE, true, &sway(0.5), 1.0));
    let still = s.material(
        "still",
        read_material(&format!(
            r#"(nodes: {{ "surface": Slab(({WHITE})) }}, root: "surface", unlit: true)"#
        ))
        .unwrap(),
    );
    put(
        &mut s,
        mesh.clone(),
        swaying,
        (Vec3::new(-0.8, 0.0, 0.0), Quat::IDENTITY, Vec3::splat(1.2)),
        false,
    );
    put(
        &mut s,
        mesh,
        still,
        (Vec3::new(0.8, 0.0, 0.0), Quat::IDENTITY, Vec3::splat(1.2)),
        false,
    );
    look(&mut s, &view);
    let mut motion_at = |time: f64| -> MotionImage {
        at_time(&mut s, time);
        render_view(&mut r, &mut s, size);
        r.read_motion().expect("motion read back").clone()
    };
    let first = motion_at(0.0);
    let then = motion_at(0.1);
    let px = |p: Vec3| {
        view.project(p, size.0 as f32, size.1 as f32)
            .expect("in view")
    };
    // The swaying quad's centre: offset 0.5 sin(0) = 0 last frame, 0.5 sin(0.1 π) now.
    let (was, now) = (
        Vec3::new(-0.8, 0.0, 0.0),
        Vec3::new(-0.8 + 0.5 * (0.1f32 * std::f32::consts::PI).sin(), 0.0, 0.0),
    );
    let [x, y] = px(now);
    let want = [px(now)[0] - px(was)[0], px(now)[1] - px(was)[1]];
    let got = then.pixels(x as u32, y as u32);
    assert!(want[0] > 3.0, "a visible motion: {want:?}");
    assert!(
        (got[0] - want[0]).abs() < 0.05 && (got[1] - want[1]).abs() < 0.05,
        "the swaying quad moved {got:?}, want {want:?}"
    );
    let [sx, sy] = px(Vec3::new(0.8, 0.0, 0.0));
    assert_eq!(
        then.pixels(sx as u32, sy as u32),
        [0.0, 0.0],
        "the plain quad is still"
    );
    assert_eq!(
        first.pixels(x as u32, y as u32),
        [0.0, 0.0],
        "no history: no motion"
    );
}

/// A mesh whose bounds lie outside the view but whose offset brings it in is drawn (its bounds
/// grow by the material's bound), on the M1 path and for a mesh that would take the meshlet
/// path (a displaced draw stays off it, the meshlet bounds not knowing the offset). An offset
/// clamped to a zero bound moves nothing.
#[test]
fn a_displaced_mesh_at_the_frustum_edge_is_not_culled() {
    let Some(mut r) = renderer() else { return };
    let size = (160, 120);
    let view = View {
        eye: Vec3::new(0.0, 0.0, 5.0),
        target: Vec3::ZERO,
        projection: Projection::default(),
    };
    for (name, mesh) in [("m1", grid(4)), ("meshlets", with_meshlets(grid(48)))] {
        let mut shown = |bound: f32| {
            let mut s = Scene::new();
            let m = s.assets.insert_mesh(name, mesh.clone());
            let in_view = s.material(
                "in",
                offset_material(WHITE, true, &constant([-6.0, 0.0, 0.0]), bound),
            );
            // 6 m right of the view's centre, past its edge (about ±2.6 m at this depth).
            put(
                &mut s,
                m,
                in_view,
                (Vec3::new(6.0, 0.0, 0.0), Quat::IDENTITY, Vec3::splat(1.5)),
                false,
            );
            look(&mut s, &view);
            let image = render_view(&mut r, &mut s, size);
            image.rgba.chunks(4).filter(|p| p[0] > 200).count()
        };
        let drawn = shown(7.0);
        assert!(
            drawn > 500,
            "{name}: the displaced quad is drawn: {drawn} px"
        );
        assert_eq!(
            shown(0.0),
            0,
            "{name}: a zero bound keeps it where it is, out of view"
        );
    }
}

/// The CPU oracle (`MaterialProgram::world_position_offset`) and the GPU's vertex stage agree: a
/// sphere displaced on the GPU looks like the mesh displaced on the CPU and drawn plainly.
#[test]
fn the_gpu_offset_matches_the_cpu_oracle() {
    let Some(mut r) = renderer() else { return };
    let nodes = r#""nrm": (op: "input.normal"),
        "pos": (op: "input.position"),
        "bumps": (op: "noise.gradient", inputs: {"position": Link("pos", "out"), "scale": Value(Float(2.0))}),
        "rnd": (op: "input.object_random"),
        "wave": (op: "input.time_sine", inputs: {"period": Value(Float(2.0))}),
        "h": (op: "math.mul", inputs: {"a": Link("bumps", "out"), "b": Value(Float(0.35))}),
        "lean": (op: "math.mul", inputs: {"a": Link("wave", "out"), "b": Link("rnd", "out")}),
        "push": (op: "math.mul", inputs: {"a": Link("nrm", "out"), "b": Link("h", "out")}),
        "side": (op: "math.mul", inputs: {"a": Link("lean", "out"), "b": Value(Vec3((0.3, 0.1, 0.0)))}),
        "off": (op: "math.add", inputs: {"a": Link("push", "out"), "b": Link("side", "out")}),"#;
    let material = offset_material(WHITE, true, nodes, 0.4);
    let sphere = concordia_assets::shapes::sphere(0.5, 32, 16);
    let place = (
        Vec3::new(0.2, -0.1, 0.0),
        Quat::from_rotation_y(0.6),
        Vec3::new(1.5, 1.2, 1.5),
    );
    let view = View {
        eye: Vec3::new(0.0, 0.5, 4.0),
        target: Vec3::ZERO,
        projection: Projection::default(),
    };
    let size = (256, 256);
    let time = 0.4;
    let mut gpu = Scene::new();
    let ball = gpu.assets.insert_mesh("ball", sphere.clone());
    let m = gpu.material("displaced", material.clone());
    let entity = put(&mut gpu, ball, m, place, false);
    at_time(&mut gpu, time);
    look(&mut gpu, &view);
    let on_gpu = render_view(&mut r, &mut gpu, size);

    let program = MaterialProgram::compile(&material).unwrap();
    let random = concordia_material_graph::noise::object_random(entity.as_uuid().as_u128());
    let world = Mat4::from_scale_rotation_translation(place.2, place.1, place.0);
    let moved = displaced_on_cpu(&sphere, world, &program, (time as f32, random, view.eye));
    let mut cpu = Scene::new();
    let ball = cpu.assets.insert_mesh("ball_on_cpu", moved);
    let plain = Material {
        shader: None,
        ..material
    };
    let m = cpu.material("plain", plain);
    put(&mut cpu, ball, m, place, false);
    at_time(&mut cpu, time);
    look(&mut cpu, &view);
    let on_cpu = render_view(&mut r, &mut cpu, size);
    screenshot("oracle_gpu", &on_gpu);
    screenshot("oracle_cpu", &on_cpu);
    let covered = on_gpu.rgba.chunks(4).filter(|p| p[0] > 200).count();
    let off = common::differing(&on_gpu, &on_cpu, 8);
    assert!(covered > 5_000, "the ball is drawn: {covered} px");
    assert!(
        off * 400 < covered,
        "GPU and CPU offsets differ at {off} of {covered} px"
    );
}

/// `mesh` moved by `program`'s offset per vertex as the renderer's vertex stage computes it
/// (placed by `world`, at `time`, with the object's `random`, seen from `eye`), in object space.
fn displaced_on_cpu(
    mesh: &MeshData,
    world: Mat4,
    program: &MaterialProgram,
    (time, random, eye): (f32, f32, Vec3),
) -> MeshData {
    let linear = Mat3::from_mat4(world);
    let normals = linear.inverse().transpose();
    let mut out = mesh.clone();
    for (i, p) in out.positions.iter_mut().enumerate() {
        let object = Vec3::from_array(*p);
        let at = world.transform_point3(object);
        let n = Vec3::from_array(mesh.normals[i]);
        let input = ShaderIn {
            uv0: mesh.uv0[i],
            uv1: mesh.uv0[i],
            world: at.to_array(),
            object: object.to_array(),
            normal: (normals * n).normalize().to_array(),
            object_normal: n.normalize().to_array(),
            view: (eye - at).normalize().to_array(),
            camera: eye.to_array(),
            time,
            random,
        };
        let offset = Vec3::from_array(program.world_position_offset(&input).unwrap());
        *p = (object + linear.inverse() * offset).to_array();
    }
    out
}

/// Materials without an offset keep the base vertex stage: an offset adds one forward pipeline,
/// and a second offset material of the same graph shape shares it.
#[test]
fn only_offset_materials_get_a_vertex_variant() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let plane: concordia_assets::AssetRef = "builtin:mesh/plane".parse().unwrap();
    let plain = s.material("plain", Material::from_slab(Slab::default()));
    put(
        &mut s,
        plane.clone(),
        plain,
        (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE),
        false,
    );
    s.camera(
        Vec3::new(0.0, 3.0, 3.0),
        Vec3::ZERO,
        Camera {
            msaa: Msaa::Off,
            tonemap: Tonemap::Linear,
            ..Camera::reference()
        },
    );
    s.render(&mut r, 64, 64);
    let base = r.forward_pipelines();
    let a = s.material("a", offset_material(GREY, false, &sway(0.3), 1.0));
    put(
        &mut s,
        plane.clone(),
        a,
        (Vec3::X, Quat::IDENTITY, Vec3::ONE),
        false,
    );
    s.render(&mut r, 64, 64);
    assert_eq!(r.forward_pipelines(), base + 1, "one vertex variant");
    let b = s.material("b", offset_material(WHITE, false, &sway(0.7), 1.0));
    put(
        &mut s,
        plane,
        b,
        (Vec3::NEG_X, Quat::IDENTITY, Vec3::ONE),
        false,
    );
    s.render(&mut r, 64, 64);
    assert_eq!(r.forward_pipelines(), base + 1, "values are data: shared");
}

/// Reports (never asserts, V10) the forward pass's GPU time drawing 64 dense grids (about 3.2 M
/// vertex invocations) with a swaying, noise-driven offset against the same grids without one,
/// and the cost per vertex. Run with `--ignored`.
#[test]
#[ignore = "a measurement (V10): run by hand with --ignored --nocapture"]
fn offset_cost_is_reported() {
    let Some(mut r) = renderer() else { return };
    r.set_perf_mode(true);
    let nodes = r#""pos": (op: "input.position"),
        "n": (op: "noise.gradient", inputs: {"position": Link("pos", "out")}),
        "wave": (op: "input.time_sine"),
        "k": (op: "math.mul", inputs: {"a": Link("n", "out"), "b": Link("wave", "out")}),
        "off": (op: "math.mul", inputs: {"a": Link("k", "out"), "b": Value(Vec3((0.0, 0.05, 0.0)))}),"#;
    let dense = grid(64);
    let invocations = dense.indices.len() * 64;
    let mut timed = |material: Material| {
        let mut s = Scene::new();
        let mesh = s.assets.insert_mesh("dense", dense.clone());
        let m = s.material("m", material);
        for i in 0..64 {
            let at = Vec3::new((i % 8) as f32 - 3.5, (i / 8) as f32 - 3.5, 0.0);
            put(
                &mut s,
                mesh.clone(),
                m.clone(),
                (at, Quat::IDENTITY, Vec3::splat(0.9)),
                false,
            );
        }
        s.camera(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Camera::reference());
        at_time(&mut s, 0.3);
        common::median_pass_times(&mut r, &mut s, (1280, 720), 60)
    };
    let without = timed(Material::from_slab(Slab::default()));
    let with = timed(offset_material("", false, nodes, 0.1));
    let forward =
        |t: &std::collections::BTreeMap<String, f64>| t.get("forward").copied().unwrap_or(f64::NAN);
    let extra = forward(&with) - forward(&without);
    eprintln!(
        "World Position Offset ({:?}): forward {:.3} ms with, {:.3} ms without over {invocations} vertex invocations: {:.2} ns per vertex; frame {:.3} against {:.3} ms",
        common::backend(),
        forward(&with),
        forward(&without),
        extra * 1.0e6 / invocations as f64,
        with["frame"],
        without["frame"],
    );
}
