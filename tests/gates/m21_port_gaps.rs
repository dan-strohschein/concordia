//! M21 gate (`just gate-tests M21`, step 21.23): a fixture Godot project using every M21 feature
//! (`tests/fixtures/godot/port_gaps`, with files reused from other fixtures) imports with no
//! Blocked entries and plays headless.
//!
//! 1. Import: one undoable, reproducible `import.run` with no Blocked entries; the external-buffer
//!    glTF staged, the nested project and the `.gdignore` folder skipped; every node maps to its
//!    M21 component (ArrayMesh and primitives, players and a tree, hidden, disabled and
//!    always-ticking nodes, instanced scatter, decal, 3D text and sprite, timer and
//!    signal links, per-instance parameters; the fog volume dropped, as volumetric fog is off) and
//!    the joypad bindings are kept.
//! 2. Materials: each translated shader lowers to the M21 state it asks for (additive blending,
//!    a vertex stage, scene colour and depth reads, a custom light function, the Sky domain, a
//!    per-instance parameter).
//! 3. Scripts: the fixture's GDScripts translate with their M21 calls Mapped.
//! 4. Play: the level plays headless with the engine-side versions of those scripts (a linked
//!    module standing in for their translation, as M5's port module does): a mesh, a material,
//!    a noise texture and instanced scatter made at run time, a save written and read back, a
//!    world trace, a tween, a gamepad binding, the value track and the tree; the same world hash
//!    at 1 and 8 threads.
//! 5. Pixels: the played level's captured frame shows each material where it should (the sky,
//!    additive glow, per-instance tint, vertex colours, the decal, the script's mesh).
//! 6. Goldens: that frame against `m21_port_gaps/level` (blessed only on Metal).

use std::path::Path;
use std::sync::Arc;

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::image::{ColorSpace, Image, ImageFormat};
use concordia_script_guest::material::{self, DEFAULT_MATERIAL};
use concordia_script_guest::noise::{FastNoiseLite, NoiseSettings};
use concordia_script_guest::scene::{MeshRenderer, Transform};
use concordia_script_guest::{
    InstanceData, MeshBuilder, Module, ModuleDesc, Phase, QueryFilter, RunCtx, SaveCache,
    describe_type, processor, value,
};
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use concordia_testkit::golden::RgbaImage;
use concordia_tests::repo_root;
use concordia_tests::scene_build::SceneBuilder;
use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::Maps;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::import_gate::{ACTOR, ImportGate, Sample, assert_goldens};

/// The fixture project, and the other fixtures' files it reuses: (source, path in the project).
const FIXTURE: &str = "tests/fixtures/godot/port_gaps";
const REUSED: [(&str, &str); 8] = [
    ("tests/fixtures/godot/external_gltf/models", "models"),
    ("tests/fixtures/godot/external_gltf/textures", "textures"),
    ("tests/fixtures/godot/nested_project/addons", "addons"),
    ("tests/fixtures/godot/nested_project/art", "art"),
    (
        "crates/concordia-import-godot/tests/fixtures/shaders/glow_add.gdshader",
        "shaders/glow_add.gdshader",
    ),
    (
        "crates/concordia-import-godot/tests/fixtures/shaders/wind_sway.gdshader",
        "shaders/wind_sway.gdshader",
    ),
    (
        "crates/concordia-import-godot/tests/fixtures/shaders/toon.gdshader",
        "shaders/toon.gdshader",
    ),
    (
        "crates/concordia-import-godot/tests/fixtures/shaders/instance_tint.gdshader",
        "shaders/instance_tint.gdshader",
    ),
];

/// The fixture as `import.run` sees it, and the modules its level needs.
const PORT_GAPS: Sample = Sample {
    format: "godot",
    source: FIXTURE,
    dest: "imported/gaps",
    manifest: "[physics]\n[assets]\n[anim]\n[ui]\n[vfx]\n[saves]\n[replay]\n\n[render]\ngi = \"off\"\n",
};
/// The imported level.
const SCENE: &str = "imported/gaps/scenes/main.scene.ron";
/// Ticks the level plays; the tick the gamepad's south button goes down.
const TICKS: u32 = 90;
const PRESS_TICK: u64 = 30;
/// The golden suite and the frame's size.
const SUITE: &str = "m21_port_gaps";
const SIZE: (u32, u32) = (640, 360);

/// The fixture project with the reused files in place.
fn assemble() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = repo_root();
    concordia_tests::copy_project(&root.join(FIXTURE), dir.path()).unwrap();
    for (from, to) in REUSED {
        let (from, to) = (root.join(from), dir.path().join(to));
        if from.is_dir() {
            concordia_tests::copy_project(&from, &to).unwrap();
        } else {
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(&from, &to).unwrap();
        }
    }
    dir
}

/// The fixture imported into a fresh project, as the gate's agent.
fn imported() -> (tempfile::TempDir, ImportGate) {
    let source = assemble();
    let mut gate = ImportGate::from_dir(PORT_GAPS, source.path().to_path_buf());
    let run = gate.import();
    assert_eq!(run["entries"]["blocked"], 0, "{run:#}");
    gate.b.save().unwrap();
    (source, gate)
}

// ---- 1. Import ----

#[test]
fn m21_port_gaps_imports_with_no_blocked_entries() {
    let source = assemble();
    let mut gate = ImportGate::from_dir(PORT_GAPS, source.path().to_path_buf());
    let written = gate.assert_one_undoable_reproducible_import();
    let dest = PORT_GAPS.dest;
    let report = gate.read_written("import-report.ron");
    // 21.1: the text glTF's external buffer and image are staged with it.
    for staged in ["tri+data.bin", "tri.png"] {
        assert!(
            written
                .keys()
                .any(|k| k.starts_with(dest) && k.ends_with(staged)),
            "{staged} staged: {:?}",
            written.keys()
        );
    }
    // 21.2: the vendored project and the `.gdignore` folder are skipped, and said so.
    for skipped in ["addons/lib/test/project", "art/source"] {
        assert!(report.contains(skipped), "{skipped} reported:\n{report}");
        assert!(
            !written.keys().any(|k| k.contains("sketch")),
            "nothing under {skipped} imported"
        );
    }
    gate.open(SCENE);
    let named = |gate: &mut ImportGate, name: &str, component: &str| -> Value {
        let rows = gate.b.rows(&["Name", component]).unwrap();
        rows.iter()
            .find(|r| r["components"]["Name"] == name)
            .unwrap_or_else(|| panic!("{name} has {component}: {rows:#?}"))["components"][component]
            .clone()
    };
    // 21.4: the inline ArrayMesh and the primitives are generated meshes.
    for (node, mesh) in [("Sign", "Sign"), ("Glow", "Ball"), ("Team", "Block")] {
        let drawn = named(&mut gate, node, "MeshRenderer");
        assert!(
            drawn["mesh"].as_str().unwrap().starts_with("asset:"),
            "{drawn}"
        );
        let file = format!("{dest}/meshes/{mesh}.glb");
        assert!(written.contains_key(&file), "{file}: {:?}", written.keys());
    }
    // 21.5: the player and the tree play.
    named(&mut gate, "CratePlayer", "AnimPlayer");
    named(&mut gate, "FanTree", "AnimGraphPlayer");
    // 21.6 and 21.27: hidden, disabled and always-ticking nodes (21.48: a disabled node's ticks
    // stop while it stays visible: `PauseMode` Disabled, no longer `Inactive`).
    named(&mut gate, "Ghost", "Hidden");
    let sleeper = named(&mut gate, "Sleeper", "PauseMode");
    assert_eq!(sleeper["mode"], "Disabled", "{sleeper}");
    let watcher = named(&mut gate, "Watcher", "PauseMode");
    assert_eq!(watcher["mode"], "Always", "{watcher}");
    // 21.10 and 21.11: per-instance parameters and instanced scatter.
    named(&mut gate, "Team", "MaterialParams");
    let rocks = named(&mut gate, "Rocks", "InstancedMesh");
    assert_eq!(
        rocks["instances"].as_array().map(Vec::len),
        Some(3),
        "{rocks}"
    );
    // 21.17, 21.18, 21.19: fog volume, decal, 3D text and a sprite. The level's Environment
    // leaves volumetric fog off, so Godot draws no fog volume: dropped, said so (21.119).
    let rows = gate.b.rows(&["Name", "FogVolume"]).unwrap();
    assert!(
        !rows.iter().any(|r| r["components"]["Name"] == "Mist"),
        "{rows:#?}"
    );
    assert!(
        report.contains("volumetric_fog_enabled"),
        "the dropped fog volume is reported:\n{report}"
    );
    named(&mut gate, "Splat", "Decal");
    let title = named(&mut gate, "Title", "TextRender");
    assert_eq!(title["text"], "Port gaps", "{title}");
    named(&mut gate, "Marker", "Billboard");
    // 21.25: the timer and its scene connections.
    named(&mut gate, "Reseed", "Timer");
    let links = named(&mut gate, "Reseed", "SignalLinks").to_string();
    for method in ["_on_timer_timeout", "bounce"] {
        assert!(links.contains(method), "{method} linked: {links}");
    }
    // 21.7: the joypad bindings are kept in the imported input map.
    let map = gate.read(&format!("{dest}/project.input.ron"));
    for binding in ["GamepadButton", "GamepadAxis"] {
        assert!(map.contains(binding), "{binding} kept:\n{map}");
    }
    // 21.20: the value track keys the crate's position.
    let clip = written
        .keys()
        .find(|k| k.ends_with("bob.clip.ron"))
        .unwrap_or_else(|| panic!("the bob clip: {:?}", written.keys()))
        .clone();
    let clip = gate.read(&clip);
    assert!(clip.contains("properties"), "a property track:\n{clip}");
}

// ---- 2. Materials ----

#[test]
fn m21_port_gaps_materials_lower_to_their_m21_state() {
    let (_source, gate) = imported();
    // Each ShaderMaterial is written under its sub-resource's id, its translation beside it.
    let checks: [(&str, &[&str]); 8] = [
        // 21.12 and 21.14: additive blending, both sides, from the translated Slang.
        (
            "GlowMat.material.ron",
            &["alpha_mode: Additive", "cull: Disabled", "glow_add.slang"],
        ),
        // 21.13: a vertex stage (World Position Offset).
        ("SwayMat.material.ron", &["vertex.world_position_offset"]),
        // 21.16: `light()` as a custom light function.
        (
            "ToonMat.material.ron",
            &["diffuse: Function", "light.diffuse"],
        ),
        // 21.10: the instance uniform read per instance.
        ("TintMat.material.ron", &["op: \"instance.color\""]),
        // 21.15: scene colour and depth reads, drawn blended as Godot draws scene readers.
        (
            "ShoreMat.material.ron",
            &["alpha_mode: Blend", "op: \"scene.color\""],
        ),
        ("shore.slang", &["scene_depth", "scene_color"]),
        // 21.17: the Sky domain.
        ("DuskMat.material.ron", &["domain: Sky"]),
        // 21.119: no Fog-domain file here: the level's only fog volume is dropped (volumetric fog
        // off), so its material is unused; `godot_map/domains.rs` covers the Fog domain.
        // 21.18: the decal's material in the Decal domain.
        ("decal-tri.material.ron", &["domain: Decal"]),
    ];
    let mut failures = Vec::new();
    for (file, needles) in checks {
        let text = gate.read(&format!("{}/materials/{file}", PORT_GAPS.dest));
        for needle in needles {
            if !text.contains(needle) {
                failures.push(format!("{file} lacks {needle:?}:\n{text}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

// ---- 3. Scripts ----

/// Each fixture script and the M21 calls it makes that must translate Mapped.
const SCRIPTS: [(&str, &[&str]); 7] = [
    (
        "builder.gd",
        &[
            "SurfaceTool.commit",
            "StandardMaterial3D.new",
            "MultiMesh.set_instance_transform",
            "MultiMeshInstance3D.new",
        ],
    ),
    (
        "keeper.gd",
        &["FileAccess.open", "JSON.stringify", "ConfigFile.save"],
    ),
    (
        "prober.gd",
        &[
            "PhysicsDirectSpaceState3D.intersect_ray",
            "PhysicsRayQueryParameters3D.create",
        ],
    ),
    (
        "listener.gd",
        &[
            "InputEvent.is_action_pressed",
            "Viewport.set_input_as_handled",
            "Camera3D.unproject_position",
            "Input.is_joy_button_pressed",
        ],
    ),
    (
        "terrain.gd",
        &[
            "Noise.get_noise_2d",
            "Image.set_pixel",
            "ImageTexture.create_from_image",
        ],
    ),
    (
        "bouncer.gd",
        &["Node.create_tween", "Tween.tween_property", "Tween.chain"],
    ),
    (
        "gauge.gd",
        &[
            "CanvasItem.queue_redraw",
            "CanvasItem.draw_rect",
            "CanvasItem.draw_arc",
            "CanvasItem.draw_circle",
            "CanvasItem.draw_line",
        ],
    ),
];

#[test]
fn m21_port_gaps_scripts_translate_as_mapped() {
    let maps = Maps::builtin().unwrap();
    let mut failures = Vec::new();
    for (file, calls) in SCRIPTS {
        let path = repo_root().join(FIXTURE).join("scripts").join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        let s = structure(&text, &maps.api).unwrap_or_else(|e| panic!("{file}: {e}"));
        for key in calls {
            match s.api_calls.iter().find(|c| c.godot == *key) {
                Some(c) if c.status == ApiStatus::Mapped => {}
                Some(c) => failures.push(format!("{file}: {key} is {:?}", c.status)),
                None => failures.push(format!("{file}: no call to {key}: {:#?}", s.api_calls)),
            }
        }
        for c in &s.api_calls {
            if matches!(c.status, ApiStatus::Unmapped | ApiStatus::Unresolved) {
                failures.push(format!("{file}: {} is {:?}", c.godot, c.status));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ---- 4. Play: the engine-side scripts ----

/// The builder's state (on `Builder`): what it made and read, once made.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "gaps.Stage", default)]
struct Stage {
    /// The ramp mesh (`transient:mesh/…`).
    mesh: String,
    /// Its material instance.
    material: String,
    /// The noise mask's texture.
    texture: String,
    /// The mask's first texel (0..1).
    noise: f32,
    /// Stones saved, as read back from the slot.
    stones: i64,
    /// Height above the ground, by a line trace (−1: no hit).
    ground: f32,
    /// The bounce tween's handle.
    tween: u64,
    /// Whether the game read as paused.
    paused: bool,
}

/// Marks the instanced field the builder scatters stones onto.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "gaps.Scatter", default)]
struct Scatter {
    /// Stones to add.
    count: u32,
}

/// Counts the timer's `timeout`s on the timer (the handler its `SignalLinks` names).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "gaps.Reseeds", default)]
struct Reseeds {
    /// Fires seen.
    fires: u32,
}

/// The engine's `Timer`, mirrored (M21 21.25).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Timer")]
struct Timer {
    /// Seconds until the next fire.
    remaining: f64,
    /// Seconds between fires.
    period: Option<f64>,
    /// Fires on the latest tick.
    fired: u32,
    /// A one-shot that fired.
    done: bool,
}

/// What `keeper.gd` saves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Progress {
    stones: i64,
}

/// The ramp's place and colour, and the save slot.
const RAMP_AT: [f32; 3] = [-1.0, 2.6, 5.0];
const RAMP: [f32; 4] = [0.05, 0.9, 0.1, 1.0];
const SLOT: &str = "progress";
/// The mask's size and noise settings (`terrain.gd`).
const MASK: u32 = 16;

/// The fixture's scripts, as their translation would run them.
struct Gaps;

impl Module for Gaps {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "gaps".into(),
            version: 1,
            components: vec![
                describe_type::<Stage>(),
                describe_type::<Scatter>(),
                describe_type::<Reseeds>(),
            ],
            processors: vec![
                processor("gaps.build", Phase::PostPhysics)
                    .writes::<Stage>()
                    .writes::<SaveCache>()
                    .build(),
                processor("gaps.scatter", Phase::PostPhysics)
                    .reads::<Scatter>()
                    .build(),
                processor("gaps.reseed", Phase::PostPhysics)
                    .reads::<Timer>()
                    .writes::<Reseeds>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "gaps.build" => build(ctx),
            "gaps.scatter" => scatter(ctx),
            "gaps.reseed" => reseed(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

/// `builder.gd`'s ramp, `terrain.gd`'s mask, `keeper.gd`'s save, `bouncer.gd`'s tween once;
/// `prober.gd`'s trace every tick.
fn build(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let mut stages: Vec<Stage> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (id, stage) in ids.into_iter().zip(stages.iter_mut()) {
        if stage.mesh.is_empty() {
            make(ctx, id, stage)?;
        }
        let from = Vec3::new(0.0, 3.0, 0.0);
        let hit = ctx.line_trace(from, from - Vec3::Y * 10.0, &QueryFilter::default())?;
        stage.ground = hit.map_or(-1.0, |h| h.distance);
        stage.paused = ctx.is_paused();
    }
    ctx.write(&stages)
}

/// The run-time content, the save and the tween.
fn make(
    ctx: &mut RunCtx<'_>,
    owner: concordia_script_guest::EntityId,
    stage: &mut Stage,
) -> Result<(), String> {
    let mut ramp = MeshBuilder::new();
    for corner in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        ramp.set_normal([0.0, 0.0, 1.0]);
        ramp.add_vertex(corner);
    }
    let mesh = ramp.commit(ctx)?;
    let params = vec![
        material::albedo(RAMP),
        material::unlit(true),
        material::cull(material::Cull::Disabled),
    ];
    let surface = ctx.create_material(DEFAULT_MATERIAL, params)?;
    let at = Transform {
        translation: Vec3::from(RAMP_AT),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let renderer = MeshRenderer::new(mesh.to_string(), surface.to_string());
    ctx.spawn(vec![value(&at)?, value(&renderer)?]);
    (stage.mesh, stage.material) = (mesh.to_string(), surface.to_string());

    let noise = FastNoiseLite::new(NoiseSettings {
        seed: 21,
        frequency: 0.1,
        ..NoiseSettings::default()
    });
    let mut mask = Image::new(MASK, MASK, ImageFormat::L8).map_err(|e| e.to_string())?;
    for y in 0..MASK {
        for x in 0..MASK {
            let h = noise.get_noise_2d(x as f32, y as f32) * 0.5 + 0.5;
            mask.set_pixel(i64::from(x), i64::from(y), [h, h, h, 1.0])
                .map_err(|e| e.to_string())?;
        }
    }
    stage.noise = mask.pixel(0, 0).map_err(|e| e.to_string())?[0];
    let texture = mask
        .to_texture(ColorSpace::Linear)
        .map_err(|e| e.to_string())?;
    stage.texture = ctx.create_texture(texture)?.to_string();

    ctx.save_json_to_slot(SLOT, 0, &Progress { stones: 8 })?;
    stage.stones = ctx
        .load_json_from_slot::<Progress>(SLOT, 0)?
        .map_or(-1, |p| p.stones);

    let mut bounce = ctx.create_tween();
    bounce
        .tween_property(None, "Transform", "/translation", &[0.0, 1.0, 0.0], 0.25)
        .relative();
    bounce
        .chain()
        .tween_property(None, "Transform", "/translation", &[0.0, -1.0, 0.0], 0.25)
        .relative();
    stage.tween = ctx.play_tween(owner, &bounce)?;
    Ok(())
}

/// The timer's `timeout` handler: counts each fire.
fn reseed(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let timers: Vec<Timer> = ctx.read()?;
    let mut counts: Vec<Reseeds> = ctx.read()?;
    for (timer, count) in timers.iter().zip(counts.iter_mut()) {
        count.fires += timer.fired;
    }
    ctx.write(&counts)
}

/// `builder.gd`'s stones: added to each field on the first tick.
fn scatter(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    if ctx.tick() != 0 {
        return Ok(());
    }
    let fields: Vec<Scatter> = ctx.read()?;
    let ids = ctx.ids().to_vec();
    for (id, field) in ids.into_iter().zip(fields) {
        let stones = (0..field.count)
            .map(|i| InstanceData {
                translation: [i as f32 - 3.5, 0.25, -2.0],
                scale: [0.3; 3],
                color: [0.6, 0.6, 0.6, 1.0],
                ..InstanceData::default()
            })
            .collect();
        ctx.add_instances(id, stones)?;
    }
    Ok(())
}

/// A copy of the imported project played at `threads` with [`Gaps`] linked, the level open and
/// the scripts' components on their nodes.
struct Level {
    _dir: tempfile::TempDir,
    b: SceneBuilder,
}

impl Level {
    fn open(imported: &Path, threads: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        concordia_tests::copy_project(imported, dir.path()).unwrap();
        let root = dir.path().to_path_buf();
        let loaded = concordia_app::Project::load(&root).unwrap();
        let mut b = SceneBuilder::open_configured(loaded, ACTOR, "m21-gate", |config| {
            config.threads = std::num::NonZeroUsize::new(threads).unwrap();
            config.deterministic_ids = Some(21);
            config.journal.sync = false;
            let scripts = ScriptsModule::new(ScriptsConfig::for_project(&root, 21)).link::<Gaps>();
            config.modules.push(Arc::new(scripts));
        })
        .unwrap_or_else(|e| panic!("opening the level: {e}"));
        b.call("scene.open", json!({"path": SCENE})).unwrap();
        let mut level = Self { _dir: dir, b };
        let builder = level.id("Builder", "edit");
        level.ok(
            "component.set",
            json!({"entity": builder, "component": "gaps.Stage", "value": Stage::default(), "actor": ACTOR}),
        );
        let rocks = level.id("Rocks", "edit");
        level.ok(
            "component.set",
            json!({"entity": rocks, "component": "gaps.Scatter", "value": {"count": 8}, "actor": ACTOR}),
        );
        let timer = level.id("Reseed", "edit");
        level.ok(
            "component.set",
            json!({"entity": timer, "component": "gaps.Reseeds", "value": {"fires": 0}, "actor": ACTOR}),
        );
        let listener = level.id("Listener", "edit");
        level.ok(
            "component.set",
            json!({"entity": listener, "component": "InputActions", "value": {"watch": ["jump", "steer"]}, "actor": ACTOR}),
        );
        level
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.b
            .call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e}"))
    }

    /// The id of the entity named `name` in `world`.
    fn id(&mut self, name: &str, world: &str) -> String {
        let rows = self.ok(
            "query.run",
            json!({"with": ["Name"], "select": ["Name"], "world": world, "limit": 1000}),
        );
        let rows = rows["rows"].as_array().unwrap();
        let found: Vec<&Value> = rows
            .iter()
            .filter(|r| r["components"]["Name"] == name)
            .collect();
        assert_eq!(found.len(), 1, "one {name} in {world}: {rows:#?}");
        found[0]["id"].as_str().unwrap().to_owned()
    }

    /// Component `component` of the entity named `name` in the play world.
    fn get(&mut self, name: &str, component: &str) -> Value {
        self.get_in(name, component, "play")
    }

    /// Component `component` of the entity named `name` in `world`.
    fn get_in(&mut self, name: &str, component: &str, world: &str) -> Value {
        let id = self.id(name, world);
        self.ok(
            "component.get",
            json!({"entity": id, "component": component, "world": world}),
        )["value"]
            .clone()
    }

    /// Presses the pad's south button (bound to `jump`) at [`PRESS_TICK`], plays [`TICKS`]
    /// ticks; the world hash.
    fn play(&mut self) -> String {
        let events = json!([
            {"tick": PRESS_TICK, "event": {"GamepadButton": {"gamepad": 0, "button": "South", "pressed": true}}},
        ]);
        self.ok("input.inject", json!({"events": events}));
        let step = self.ok("sim.step", json!({"ticks": TICKS}));
        step["world_hash"].as_str().unwrap().to_owned()
    }

    /// Error lines logged so far.
    fn errors(&mut self) -> Vec<Value> {
        let tail = self.ok("log.tail", json!({"level": "error", "limit": 100}));
        tail["records"].as_array().cloned().unwrap_or_default()
    }

    /// The frame through the level's camera at `SIZE`; None with no GPU here.
    fn capture(&mut self) -> Option<RgbaImage> {
        let camera = self.id("Camera", "play");
        let params = json!({"camera": camera, "width": SIZE.0, "height": SIZE.1, "world": "play"});
        match self.b.screenshot(params) {
            Ok(image) => Some(image),
            Err(e) if e.to_string().contains("GpuUnavailable") => {
                assert!(
                    !concordia_testkit::gpu_required(),
                    "capture failed on a required GPU: {e}"
                );
                None
            }
            Err(e) => panic!("capture.screenshot: {e}"),
        }
    }
}

#[test]
fn m21_port_gaps_plays_headless_the_same_at_1_and_8_threads() {
    let (_source, gate) = imported();
    let mut one = Level::open(gate.root(), 1);
    let crate_at = one.get_in("Crate", "Transform", "edit")["translation"].clone();
    let hash = one.play();
    assert_eq!(one.errors(), Vec::<Value>::new(), "no error logs");

    let stage: Stage = serde_json::from_value(one.get("Builder", "gaps.Stage")).unwrap();
    assert!(stage.mesh.starts_with("transient:mesh/"), "{stage:?}");
    assert!(
        stage.material.starts_with("transient:material/"),
        "{stage:?}"
    );
    assert!(stage.texture.starts_with("transient:texture/"), "{stage:?}");
    assert!((0.0..=1.0).contains(&stage.noise), "{stage:?}");
    assert_eq!(stage.stones, 8, "the save reads back at once: {stage:?}");
    assert!(
        (stage.ground - 3.0).abs() < 0.05,
        "3 m above the ground: {stage:?}"
    );
    assert!(stage.tween != 0 && !stage.paused, "{stage:?}");
    let made = one.ok(
        "query.run",
        json!({"with": ["MeshRenderer"], "select": ["MeshRenderer"], "world": "play", "limit": 1000}),
    );
    assert!(
        made["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["components"]["MeshRenderer"]["mesh"] == stage.mesh.as_str()),
        "the ramp draws: {made:#}"
    );
    let rocks = one.get("Rocks", "InstancedMesh");
    assert_eq!(
        rocks["instances"].as_array().map(Vec::len),
        Some(3 + 8),
        "the stones join the imported rocks: {rocks}"
    );
    // The value track moved the crate; the tree turned the fan; the pad pressed `jump`.
    assert_ne!(
        one.get("Crate", "Transform")["translation"],
        crate_at,
        "the crate bobs"
    );
    let fan = one.get("Fan", "Transform")["rotation"].clone();
    assert_ne!(fan, json!([0.0, 0.0, 0.0, 1.0]), "the fan turns: {fan}");
    // The 0.5 s timer fired every half second of the 1.5 s played, and its handler heard each.
    let fires = one.get("Reseed", "gaps.Reseeds");
    assert!(
        fires["fires"].as_u64().unwrap() >= 2,
        "the timer fires: {fires}"
    );
    let actions = one.get("Listener", "InputActions");
    assert_eq!(actions["states"]["jump"]["pressed"], true, "{actions}");

    let mut eight = Level::open(gate.root(), 8);
    assert_eq!(eight.play(), hash, "8 threads play to the same hash");
    assert_eq!(eight.errors(), Vec::<Value>::new());
}

// ---- 5 and 6. Pixels and goldens ----

/// The level after its played ticks, captured; None with no GPU here.
fn frame() -> Option<RgbaImage> {
    if !concordia_tests::has_device() && !concordia_testkit::gpu_required() {
        return None;
    }
    let (_source, gate) = imported();
    let mut level = Level::open(gate.root(), 1);
    level.play();
    let image = level.capture();
    if let Some(image) = &image {
        screenshot(image);
    }
    image
}

/// Saves `image` under `target/m21/21.23` when `CONCORDIA_SCREENSHOTS=1`.
fn screenshot(image: &RgbaImage) {
    if std::env::var("CONCORDIA_SCREENSHOTS").as_deref() != Ok("1") {
        return;
    }
    let dir = repo_root().join("target/m21/21.23");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join("level.png")).unwrap();
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.pixels()).unwrap();
}

/// The mean colour (0..255) of the `r`-pixel square around (`x`, `y`), as fractions of the frame.
fn mean(image: &RgbaImage, (x, y): (f32, f32), r: i32) -> [f32; 3] {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let (cx, cy) = ((x * w as f32) as i32, (y * h as f32) as i32);
    let mut sum = [0.0f32; 3];
    let mut n = 0.0;
    for py in (cy - r).max(0)..=(cy + r).min(h - 1) {
        for px in (cx - r).max(0)..=(cx + r).min(w - 1) {
            let at = ((py * w + px) * 4) as usize;
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f32::from(image.pixels()[at + c]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

#[test]
fn m21_port_gaps_materials_render_where_they_should() {
    let Some(image) = frame() else { return };
    let at = |name: &str| -> [f32; 3] {
        let (_, point) = SPOTS.iter().find(|(n, _)| *n == name).unwrap();
        mean(&image, *point, 3)
    };
    let [ground, low_sky, high_sky] = [at("ground"), at("low sky"), at("high sky")];
    let mut failures = Vec::new();
    let mut check = |what: &str, ok: bool, seen: [f32; 3]| {
        if !ok {
            failures.push(format!("{what}: {seen:?}"));
        }
    };
    // 21.17: the dusk sky, warm low and bluer overhead.
    check(
        "the sky is warm at the horizon",
        low_sky[0] > low_sky[2] + 40.0,
        low_sky,
    );
    check(
        "the sky is bluer overhead",
        high_sky[2] > high_sky[1] + 15.0
            && high_sky[2] - high_sky[0] > low_sky[2] - low_sky[0] + 30.0,
        high_sky,
    );
    // 21.12: the additive glow adds its orange to the ground behind it.
    let glow = at("glow");
    check(
        "the glow adds onto the ground",
        glow[0] > ground[0] + 100.0 && glow[1] > ground[1] + 100.0 && glow[0] > glow[2] + 80.0,
        glow,
    );
    // 21.10: the instance uniform's blue, set on the node.
    let team = at("team");
    check(
        "the team colour is per instance",
        team[2] > team[0] + 120.0 && team[2] > team[1] + 120.0,
        team,
    );
    // 21.4: the inline ArrayMesh with its material.
    let sign = at("sign");
    check(
        "the ArrayMesh sign draws amber",
        sign[0] > sign[2] + 100.0 && sign[0] > sign[1] + 50.0,
        sign,
    );
    // 21.9: the script's ramp, its own mesh and material.
    let ramp = at("ramp");
    check(
        "the script's ramp draws green",
        ramp[1] > ramp[0] + 120.0 && ramp[1] > ramp[2] + 100.0,
        ramp,
    );
    // 21.18: the decal's red on the grey ground.
    let decal = at("decal");
    check(
        "the decal tints the ground",
        decal[0] > ground[0] + 60.0 && decal[0] > decal[1] + 80.0,
        decal,
    );
    // 21.15: the shore tints what it reads behind it with its water.
    let shore = at("shore");
    check(
        "the shore reads the scene as water",
        shore[2] > shore[0] + 80.0,
        shore,
    );
    // 21.16: the toon ball lit by its light function in its own blue.
    let toon = at("toon");
    check(
        "the toon ball is lit",
        toon[2] > toon[0] + 80.0 && toon[2] > 150.0,
        toon,
    );
    // 21.19: the camera-facing sprite shows its texture.
    let sprite = at("sprite");
    check(
        "the sprite shows its texture",
        sprite[0] > sprite[1] + 100.0,
        sprite,
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Where each subject sits in the frame (fractions of its width and height), from the level's
/// layout seen through its camera.
const SPOTS: [(&str, (f32, f32)); 11] = [
    ("high sky", (0.5, 0.05)),
    ("low sky", (0.5, 0.5)),
    ("ground", (0.2, 0.75)),
    ("glow", (0.2, 0.583)),
    ("team", (0.6, 0.633)),
    ("sign", (0.5, 0.583)),
    ("ramp", (0.42, 0.32)),
    ("decal", (0.5, 0.744)),
    ("shore", (0.727, 0.6)),
    ("toon", (0.403, 0.583)),
    ("sprite", (0.206, 0.456)),
];

#[test]
fn m21_port_gaps_level_matches_golden() {
    let Some(image) = frame() else { return };
    assert_goldens(SUITE, &[("level", image)]);
}
