//! The M8 quarry (`examples/m8-quarry`, phase 8.11b), for its builder, its tests and the M8 gate:
//! the numbers it is made from, a fresh copy of the example restored through the Engine API, and
//! helpers to play it (fire the launcher, read the wall's fragments and the garments' status).

use std::path::{Path, PathBuf};

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_core::id::{EntityId, SessionId};
use concordia_gen::mesh::{ClothPanel, PanelForm};
use concordia_terra::World;
use serde_json::{Value, json};

/// The scene.
pub const SCENE: &str = "scenes/quarry.scene.ron";
/// The gate wall's fracture recipe.
pub const RECIPE: &str = "breakables/gate_wall.breakable.ron";
/// The launcher's graph.
pub const GRAPH: &str = "graphs/launcher.graph.ron";
/// The fixture mannequin, copied in from `tests/fixtures/character` (not in git).
pub const MODEL: &str = "assets/models/character.fbx";
/// The mannequin's asset id (fixed by the fixture's sidecar).
pub const MODEL_ID: &str = "01a20103-5d67-756e-88d8-b68de978aece";
/// Its skin.
pub const SKIN: &str = "asset:01a20103-5d67-756e-88d8-b68de978aece#skin/0";
/// Its walk.
pub const WALK: &str = "asset:01a20103-5d67-756e-88d8-b68de978aece#clip/Character|Walk";
/// The body proxies both garments collide with.
pub const PROXIES: &str = "garments/body.proxies.ron";
/// The cape: its generated render mesh and its garment.
pub const CAPE: (&str, &str) = ("assets/garments/cape.glb", "garments/cape.garment.ron");
/// The skirt: its generated render mesh and its garment.
pub const SKIRT: (&str, &str) = ("assets/garments/skirt.glb", "garments/skirt.garment.ron");
/// The action that fires the launcher.
pub const FIRE: &str = "fire";

/// The wall's size (m): 10 wide, 6.25 tall, a brick thick.
pub const WALL: [f32; 3] = [10.0, 6.25, 0.25];
/// A brick (m).
pub const BRICK: [f32; 3] = [0.25, 0.125, 0.25];
/// Pattern cells per course: 40 bricks, and one more for the offset courses' half bricks.
pub const COURSE: u32 = 41;
/// Courses.
pub const COURSES: u32 = 50;
/// The bricks: 25 courses of 40 and 25 of 41.
pub const BRICKS: usize = 2025;
/// The wall's pattern seed (bricks use none, but the recipe records one).
pub const WALL_SEED: u64 = 811;
/// The three k-means cluster levels above the bricks: (clusters, damage threshold), lowest first.
pub const LEVELS: [(u32, f32); 3] = [(256, 400.0), (32, 1600.0), (4, 6400.0)];
/// Bond strength per square metre of contact (a bed joint of half a brick holds 625 N·s).
pub const STRENGTH: f32 = 2.0e4;
/// Bricks' density (kg/m³).
pub const DENSITY: f32 = 2000.0;
/// How far from an impact bonds take damage (m).
pub const IMPACT_RADIUS: f32 = 1.0;
/// Where the wall stands: its centre, on the ground (y = 0), across x at z = 0.
pub const WALL_AT: [f32; 3] = [0.0, 3.125, 0.0];

/// The projectile's radius (m) and mass (kg).
pub const BALL: (f32, f32) = (0.3, 60.0);
/// Where it waits, weightless, in the launcher: 10 m in front of the wall, aimed at its middle.
pub const BALL_AT: [f32; 3] = [0.0, 2.0, 10.0];
/// The velocity the launcher gives it (m/s): towards the wall, rising a little against gravity.
pub const LAUNCH: [f32; 3] = [0.0, 2.0, -30.0];

/// Where the mannequin stands (its root), to the side of the launcher's line, facing +z.
pub const MANNEQUIN_AT: [f32; 3] = [-3.5, 0.0, 6.0];
/// The garments' simulation spec: (triangles, max error).
pub const SIM: (u32, f32) = (400, 0.01);
/// The band at each garment's top that stays skinned (m below its top).
pub const ANCHORED: f32 = 0.06;
/// How far a garment's free vertices may leave the skin (m).
pub const FREE: f32 = 1.0;
/// Velocity damping both garments use (per second; air slows real cloth).
pub const DAMPING: f32 = 2.0;

/// The cape: hung from the chest, across the shoulder blades and down to the knees, flaring back.
pub fn cape_panel() -> ClothPanel {
    ClothPanel {
        skin: SKIN.into(),
        joints: vec!["chest".into()],
        form: PanelForm::Cape {
            width: 0.5,
            length: 0.95,
            flare: 0.25,
        },
        segments: [10, 16],
        offset: [0.0, 0.12, -0.2],
    }
}

/// The skirt: around the hips, from the pelvis and both thighs, to above the knees.
pub fn skirt_panel() -> ClothPanel {
    ClothPanel {
        skin: SKIN.into(),
        joints: vec!["pelvis".into(), "thigh.L".into(), "thigh.R".into()],
        form: PanelForm::Skirt {
            top: 0.2,
            hem: 0.32,
            length: 0.42,
        },
        segments: [24, 8],
        offset: [0.0, 0.1, 0.0],
    }
}

/// The example's folder.
pub fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/m8-quarry")
}

/// Copies the fixture mannequin (model and sidecar) into the project at `root`, unless the same
/// bytes are already there.
pub fn stage_character(root: &Path) -> std::io::Result<()> {
    let fixture = crate::repo_root().join("tests/fixtures/character");
    let models = root.join("assets/models");
    std::fs::create_dir_all(&models)?;
    for name in ["character.fbx", "character.fbx.import.ron"] {
        let (from, to) = (fixture.join(name), models.join(name));
        if std::fs::read(&to).ok() != Some(std::fs::read(&from)?) {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Copies the project at `from` to `to`, leaving out its DDC (`.concordia`).
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".concordia" {
            continue;
        }
        let target = to.join(&name);
        match entry.file_type()?.is_dir() {
            true => copy_tree(&entry.path(), &target)?,
            false => {
                std::fs::copy(entry.path(), target)?;
            }
        }
    }
    Ok(())
}

/// A fresh copy of the example, restored through the Engine API, with its scene open.
pub struct Quarry {
    /// The copy.
    pub dir: tempfile::TempDir,
    /// Its engine.
    pub engine: Engine,
    /// The session.
    pub session: SessionId,
    /// What `gen.restore` reported.
    pub restored: Value,
}

impl Quarry {
    /// Copies the example as git holds it (generated files left out), stages the mannequin,
    /// restores the generated files with `gen.restore` and opens the scene.
    pub fn fresh() -> Self {
        Self::fresh_with(|_| {}, |_| {})
    }

    /// [`Quarry::fresh`], with `prepare` run on the copy before its engine starts (e.g. to edit
    /// its manifest) and `configure` on the engine's config (e.g. its thread count).
    pub fn fresh_with(
        prepare: impl FnOnce(&Path),
        configure: impl FnOnce(&mut EngineConfig),
    ) -> Self {
        let dir = tempfile::tempdir().expect("a temporary folder");
        copy_tree(&project(), dir.path()).expect("the example copies");
        remove_generated(dir.path());
        stage_character(dir.path()).expect("the mannequin stages");
        prepare(dir.path());
        let (engine, session) = engine_with(dir.path(), configure);
        let mut q = Self {
            dir,
            engine,
            session,
            restored: Value::Null,
        };
        q.restored = q.ok("gen.restore", json!({"actor": "agent:gate"}));
        q.ok("scene.open", json!({"path": SCENE}));
        q
    }

    /// The copy's folder.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// Calls `method`, panicking on an error.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// Steps play `ticks` ticks (starting it first).
    pub fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks}));
    }

    /// Presses and releases the fire action at play tick `tick` (injected input).
    pub fn fire(&mut self, tick: u64) {
        self.ok(
            "input.inject",
            json!({"actor": "agent:gate", "events": [
                {"tick": tick, "event": {"Key": {"key": "F", "pressed": true}}},
                {"tick": tick + 1, "event": {"Key": {"key": "F", "pressed": false}}},
            ]}),
        );
    }

    /// The play world.
    pub fn play(&self) -> &World {
        self.engine.world(WorldSel::play).expect("a play world")
    }

    /// The edit world.
    pub fn edit(&self) -> &World {
        self.engine.world(WorldSel::edit).expect("an edit world")
    }

    /// Every entity named `name` in the edit world.
    pub fn named(&self, name: &str) -> EntityId {
        let world = self.edit();
        world
            .entity_ids_sorted()
            .into_iter()
            .find(|&e| {
                world
                    .get::<concordia_scene::builtin::Name>(e)
                    .is_some_and(|n| n.0 == name)
            })
            .unwrap_or_else(|| panic!("no entity named {name}"))
    }

    /// Rows of `query.run` in play: entities with `with`, selecting `select`.
    pub fn rows(&mut self, with: &[&str], select: &[&str]) -> Vec<Value> {
        let out = self.ok(
            "query.run",
            json!({"with": with, "select": select, "world": "play"}),
        );
        out["rows"].as_array().cloned().unwrap_or_default()
    }
}

/// Sets `[section]`'s body in the manifest at `root` to `body` (the section must be there).
pub fn set_section(root: &Path, section: &str, body: &str) {
    let path = root.join("concordia.toml");
    let text = std::fs::read_to_string(&path).expect("the quarry's manifest");
    let header = format!("[{section}]\n");
    assert_eq!(
        text.matches(&header).count(),
        1,
        "one {header:?} in the manifest"
    );
    let text = text.replace(&header, &format!("{header}{body}\n"));
    std::fs::write(path, text).expect("the manifest writes");
}

/// Removes the generated meshes and textures from a copy (git doesn't hold them), so a restore must
/// make them.
fn remove_generated(root: &Path) {
    for dir in ["assets/meshes", "assets/garments", "assets/textures"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for e in entries.flatten() {
            if e.path()
                .extension()
                .is_some_and(|x| x == "glb" || x == "png")
            {
                std::fs::remove_file(e.path()).expect("a generated file removes");
            }
        }
    }
}

/// An engine on the project at `root` (its modules; deterministic ids) and a session.
pub fn engine(root: &Path) -> (Engine, SessionId) {
    engine_with(root, |_| {})
}

/// [`engine`] with `configure` run on its config first.
pub fn engine_with(root: &Path, configure: impl FnOnce(&mut EngineConfig)) -> (Engine, SessionId) {
    let project = concordia_app::Project::load(root).expect("the quarry's manifest");
    let mut config: EngineConfig = project.engine_config().expect("the quarry's modules");
    config.deterministic_ids = Some(8);
    configure(&mut config);
    let mut engine = Engine::new(config).expect("an engine");
    let session = engine.open_session();
    (engine, session)
}
