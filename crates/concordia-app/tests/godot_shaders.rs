//! M21 21.14b acceptance: a Godot project of twelve shaders (an unshaded additive glow drawn from
//! both sides, a wind sway in `vertex()`, a textured normal-mapped surface with a `source_color`
//! tint, an instance uniform, a toon `light()`, a `SCREEN_TEXTURE` read, a pulse, a dissolve, a
//! gradient, glass, a flat colour, a world-space palette) and a canvas shader, imported through
//! `import.run`: each spatial shader becomes a `.slang` beside its material, unsupported features
//! are `NeedsAgent` naming the step that will cover them, and with `[render]` the project compiles
//! (slangc at import) and draws. Renders go to `target/m21/21.14b/` (untracked).

use std::path::{Path, PathBuf};

use base64::Engine as _;
use concordia_api::Engine;
use concordia_app::Project;
use concordia_core::id::SessionId;
use serde_json::{Value, json};

use crate::anim::device_factory;

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/shaders";
const SHADERS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../concordia-import-godot/tests/fixtures/shaders"
);

/// Each shader's material: its name, parameter lines and grid cell (x, z).
const MATERIALS: [(&str, &str, [i32; 2]); 13] = [
    ("flat_color", "", [0, 0]),
    ("glow_add", "shader_parameter/strength = 2.0\n", [-1, -1]),
    ("wind_sway", "shader_parameter/sway = 0.5\n", [0, -1]),
    (
        "brick",
        "shader_parameter/albedo_tex = ExtResource(\"tex_a\")\nshader_parameter/normal_tex = ExtResource(\"tex_n\")\nshader_parameter/tint = Color(1, 1, 1, 1)\n",
        [1, -1],
    ),
    ("instance_tint", "", [2, -1]),
    ("toon", "shader_parameter/bands = 3.0\n", [-2, 0]),
    ("heat_haze", "", [-1, 0]),
    ("pulse", "", [1, 0]),
    (
        "dissolve",
        "shader_parameter/noise = ExtResource(\"tex_a\")\nshader_parameter/threshold = 0.3\n",
        [2, 0],
    ),
    ("gradient", "", [-1, 1]),
    ("glass", "", [0, 1]),
    (
        "palette_world",
        "shader_parameter/palette = PackedVector3Array(1, 0, 0, 0, 1, 0, 0, 0, 1)\n",
        [1, 1],
    ),
    ("canvas", "", [2, 1]),
];

/// Cell spacing in metres.
const SPACING: f32 = 2.5;

/// An 8×8 PNG of `f(x, y)`.
fn png(f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 8, 8);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = (0..64).flat_map(|i| f(i % 8, i / 8)).collect();
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&data)
        .unwrap();
    out
}

fn material(name: &str, params: &str) -> String {
    let textures = if params.contains("tex_") {
        "[ext_resource type=\"Texture2D\" path=\"res://textures/checker.png\" id=\"tex_a\"]\n[ext_resource type=\"Texture2D\" path=\"res://textures/flat_normal.png\" id=\"tex_n\"]\n"
    } else {
        ""
    };
    format!(
        "[gd_resource type=\"ShaderMaterial\" format=3]\n\n[ext_resource type=\"Shader\" path=\"res://shaders/{name}.gdshader\" id=\"sh\"]\n{textures}\n[resource]\nshader = ExtResource(\"sh\")\n{params}"
    )
}

/// The scene: a camera looking straight down, a sun, and a 2 m plane per material.
fn scene() -> String {
    let mut text = String::from("[gd_scene format=3]\n\n");
    for (i, (name, _, _)) in MATERIALS.iter().enumerate() {
        text.push_str(&format!(
            "[ext_resource type=\"Material\" path=\"res://materials/{name}.tres\" id=\"m{i}\"]\n"
        ));
    }
    text.push_str(
        "\n[sub_resource type=\"PlaneMesh\" id=\"Plane\"]\nsize = Vector2(2, 2)\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Camera\" type=\"Camera3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 0, 1, 0, -1, 0, 0, 10, 0)\n\n[node name=\"Sun\" type=\"DirectionalLight3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 0.5, 0.866, 0, -0.866, 0.5, 0, 5, 0)\n\n",
    );
    for (i, (name, _, [x, z])) in MATERIALS.iter().enumerate() {
        let (x, z) = (*x as f32 * SPACING, *z as f32 * SPACING);
        text.push_str(&format!(
            "[node name=\"{name}\" type=\"MeshInstance3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, {x}, 0, {z})\nmesh = SubResource(\"Plane\")\nmaterial_override = ExtResource(\"m{i}\")\n\n"
        ));
    }
    text
}

fn source() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |rel: &str, bytes: &[u8]| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    write(
        "project.godot",
        b"config_version=5\n\n[application]\n\nconfig/name=\"Shaders\"\nconfig/features=PackedStringArray(\"4.7\")\n",
    );
    for (name, params, _) in MATERIALS {
        let code = std::fs::read(Path::new(SHADERS).join(format!("{name}.gdshader"))).unwrap();
        write(&format!("shaders/{name}.gdshader"), &code);
        write(
            &format!("materials/{name}.tres"),
            material(name, params).as_bytes(),
        );
    }
    let checker = png(|x, y| match (x + y) % 2 {
        0 => [230, 120, 60, 255],
        _ => [90, 40, 20, 255],
    });
    write("textures/checker.png", &checker);
    write(
        "textures/flat_normal.png",
        &png(|_, _| [128, 128, 255, 255]),
    );
    write("scenes/shaders.tscn", scene().as_bytes());
    dir
}

struct Stage {
    project: tempfile::TempDir,
    _godot: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    report: String,
}

impl Stage {
    fn new(manifest: &str) -> Self {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("concordia.toml"), manifest).unwrap();
        let godot = source();
        let loaded = Project::load(project.path()).unwrap();
        let mut engine = Engine::new(loaded.engine_config().unwrap()).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            project,
            _godot: godot,
            engine,
            session,
            report: String::new(),
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/start.scene.ron", "name": "Start", "actor": ACTOR}),
        );
        let from = stage._godot.path().to_string_lossy().into_owned();
        let run = stage.ok(
            "import.run",
            json!({"format": "godot", "source": from, "dest": DEST, "actor": ACTOR}),
        );
        assert_eq!(run["entries"]["blocked"], 0, "{run}");
        stage.report =
            std::fs::read_to_string(stage.project.path().join(DEST).join("import-report.ron"))
                .unwrap();
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn file(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.project.path().join(DEST).join(rel)).ok()
    }
}

/// The report's entries (canonical RON, one struct per entry) mentioning `text`.
fn entries_with<'r>(report: &'r str, text: &str) -> Vec<&'r str> {
    report
        .split("\n        (\n")
        .filter(|e| e.contains(text))
        .collect()
}

#[test]
fn imported_shaders_become_slang_materials_with_precise_hints() {
    let stage = Stage::new("[assets]\n");
    // Each spatial shader is a .slang beside the materials; its material names it.
    for (name, _, _) in MATERIALS.iter().filter(|(n, _, _)| *n != "canvas") {
        let slang = stage
            .file(&format!("materials/{name}.slang"))
            .unwrap_or_else(|| panic!("{name}.slang"));
        assert!(slang.starts_with("/* concordia:material"), "{name}");
        let material = stage
            .file(&format!("materials/{name}.material.ron"))
            .unwrap_or_else(|| panic!("{name}.material.ron"));
        assert!(
            material.contains(&format!("file: \"{name}.slang\"")),
            "{material}"
        );
    }
    // The tint's override and the textures reach the material's parameters.
    let brick = stage.file("materials/brick.material.ron").unwrap();
    assert!(
        brick.contains("albedo_tex") && brick.contains("asset:"),
        "{brick}"
    );
    // The instance uniform is a per-instance parameter (M21 21.10).
    let tint = stage.file("materials/instance_tint.material.ron").unwrap();
    assert!(tint.contains("instance.color"), "{tint}");
    // Scene reads map since 21.15 and a toon `light()` since 21.16, so neither reports a step.
    let light = entries_with(&stage.report, "feature: \"light\"");
    assert!(
        !light.iter().any(|e| e.contains("NeedsAgent")),
        "{light:#?}"
    );
    let toon = stage.file("materials/toon.slang").unwrap();
    assert!(toon.contains("material_light"), "{toon}");
    let screen = entries_with(&stage.report, "feature: \"hint_screen_texture\"");
    assert!(screen.is_empty(), "{screen:#?}");
    // A canvas_item shader is a UI material since 21.59, so no shader is a stand-in.
    let canvas = stage
        .file("materials/canvas.material.ron")
        .expect("canvas.material.ron");
    assert!(canvas.contains("domain: Ui"), "{canvas}");
    let custom = entries_with(&stage.report, "feature: \"custom_shader\"");
    assert!(custom.is_empty(), "no shader is a stand-in: {custom:#?}");
    // The sway is a bounded model-space offset since 21.84: mapped (Info), scaled per instance.
    let sway = entries_with(&stage.report, "wind_sway.gdshader");
    assert!(
        sway.iter()
            .any(|e| e.contains("severity: Info") && e.contains("World Position Offset bounded")),
        "{sway:#?}"
    );
    assert!(
        !sway.iter().any(|e| e.contains("Approximated")),
        "{sway:#?}"
    );
}

fn shots_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.14b")
}

fn pixels(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png_bytes.to_vec()))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    (info.width, info.height, rgba)
}

#[test]
fn the_imported_shaders_compile_and_draw() {
    if device_factory().is_none() {
        return;
    }
    let mut stage = Stage::new("[assets]\n\n[render]\n");
    assert!(
        entries_with(&stage.report, "slangc").is_empty(),
        "every translated shader compiles"
    );
    stage.ok(
        "scene.open",
        json!({"path": format!("{DEST}/scenes/shaders.scene.ron"), "discard": true}),
    );
    // Fixed exposure: auto exposure would keep adapting between the two captures.
    let rows = stage.ok("query.run", json!({"with": ["Camera"]}))["rows"].clone();
    let camera = rows[0]["id"].clone();
    stage.ok(
        "component.patch",
        json!({"entity": camera, "component": "Camera", "patch": {"exposure": {"mode": "Manual"}}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let shot = |stage: &mut Stage| {
        let s = stage.ok(
            "capture.screenshot",
            json!({"world": "play", "width": 640, "height": 480}),
        );
        base64::engine::general_purpose::STANDARD
            .decode(s["image"]["data_base64"].as_str().unwrap())
            .unwrap()
    };
    let early = shot(&mut stage);
    stage.ok("sim.step", json!({"ticks": 45}));
    let later = shot(&mut stage);
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("shaders_t0.png"), &early).unwrap();
    std::fs::write(shots_dir().join("shaders_t075.png"), &later).unwrap();
    let (w, h, a) = pixels(&early);
    let (_, _, b) = pixels(&later);
    let at = |rgba: &[u8], x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    // The flat colour is at the centre: reddish orange.
    let c = at(&a, w / 2, h / 2);
    assert!(
        c[0] > c[1] + 40 && c[1] >= c[2],
        "flat colour at the centre: {c:?}"
    );
    // The sway and the pulse change over time.
    let moved = a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
    assert!(moved > 300, "the sway and pulse animate ({moved} px)");
}
