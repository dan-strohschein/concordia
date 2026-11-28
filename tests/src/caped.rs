//! A caped mannequin (M8 8.10a), shared by the cloth play tests and the cape golden: the fixture
//! character (`tests/fixtures/character`) imported and instantiated through the Engine API, a cape
//! skinned to its upper back (each cape vertex takes the skin of the nearest body vertex),
//! `cloth.create` and `cloth.set_map` to free all but its top band (and its damping raised in the
//! garment's text), `cloth.proxies` for its body,
//! and a cape entity wearing it (`WornGarment`). The cape is authored blown back, so in play it
//! falls and drapes over the back.

use std::path::{Path, PathBuf};

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_assets::{AssetDb, AssetRef, ClothRenderer, MeshData, vertex_normals};
use concordia_cloth::{ClothStatus, SimSpec};
use concordia_core::id::{EntityId, SessionId};
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::world_transform;
use concordia_terra::World;
use serde_json::{Value, json};

/// Who edits.
pub const ACTOR: &str = "agent:tech-artist";
/// The cape's garment.
pub const GARMENT: &str = "garments/cape.garment.ron";
/// The mannequin's body proxies.
pub const PROXIES: &str = "garments/body.proxies.ron";
/// The cape's render mesh (a derived mesh the fixture makes).
pub const CAPE: &str = "asset:0193a1c2-7e40-7000-8000-00000000ca9e#mesh/cape";
/// Quads along each side of the cape.
pub const QUADS: u32 = 12;
/// The cape's simulation spec.
pub const SPEC: SimSpec = SimSpec {
    triangles: 200,
    max_error: 0.01,
};
/// The least the cape's top row sits behind the back (m).
pub const BEHIND: f32 = 0.01;
/// The band at the cape's top that is skinned exactly (m below its top row).
pub const ANCHORED: f32 = 0.1;
/// Velocity damping the fixture gives the cape (per second; air slows a real one).
pub const DAMPING: f32 = 2.0;
/// How far a free cape vertex may leave its skinned place (m).
pub const FREE: f32 = 1.0;

/// The fixture character's file `name`.
pub fn character(name: &str) -> PathBuf {
    crate::repo_root()
        .join("tests/fixtures/character")
        .join(name)
}

/// A project with the caped mannequin in its open scene (not yet playing).
pub struct Caped {
    /// The project folder.
    pub dir: tempfile::TempDir,
    /// Its engine.
    pub engine: Engine,
    /// The session.
    pub session: SessionId,
    /// The character model's asset id.
    pub model: String,
    /// The mannequin's posed entity.
    pub body: Value,
    /// The cape's entity.
    pub cape: Value,
    /// The body's meshes as one (positions and skin).
    pub body_mesh: MeshData,
    /// The cape's render mesh, in the bind mesh's space.
    pub cape_mesh: MeshData,
    /// Its simulation mesh (as `cloth.create` derives it).
    pub sim: MeshData,
    /// The simulation vertices skinned exactly (its top band).
    pub anchors: Vec<usize>,
    /// The bind mesh's space to the world, when the mannequin stands where it was placed.
    pub to_world: Mat4,
}

impl Caped {
    /// A project whose `concordia.toml` holds `[assets]`, `[anim]`, `[physics]` and `sections`
    /// (which must hold `[cloth]`), with the caped mannequin.
    pub fn new(sections: &str) -> Self {
        let mut rig = Self::project(sections);
        let model = rig.import_character();
        rig.model = model.clone();
        rig.ok(
            "scene.new",
            json!({"path": "scenes/caped.scene.ron", "name": "Caped", "actor": ACTOR}),
        );
        let (body, parts) = rig.instance(&model);
        rig.body = body;
        let (skin, meshes) = rig.skin_and_meshes(&parts);
        let body_mesh = rig.merged(&meshes);
        let body_id = Self::id(&rig.body);
        rig.to_world = world_transform(rig.engine.world(WorldSel::edit).unwrap(), body_id).unwrap();
        rig.ok(
            "cloth.proxies",
            json!({"skin": skin, "meshes": meshes, "path": PROXIES, "actor": ACTOR}),
        );
        rig.cape_mesh = rig.clear_of_the_body(&body_mesh);
        rig.body_mesh = body_mesh;
        rig.engine
            .state_mut::<AssetDb>()
            .unwrap()
            .insert_derived_mesh(CAPE.parse().unwrap(), rig.cape_mesh.clone())
            .unwrap();
        rig.garment();
        let material = rig.material();
        let body = rig.body.clone();
        rig.cape = rig.spawn(json!({
            "Transform": identity(),
            "Parent": body,
            "Skinned": {"skin": skin},
            "MeshRenderer": {"mesh": CAPE, "material": material},
            "WornGarment": {"garment": GARMENT, "proxies": PROXIES}
        }));
        rig
    }

    fn project(sections: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        write_manifest(dir.path(), sections);
        let models = dir.path().join("assets/models");
        std::fs::create_dir_all(&models).unwrap();
        for name in ["character.fbx", "character.fbx.import.ron"] {
            std::fs::copy(character(name), models.join(name)).unwrap();
        }
        let (engine, session) = engine(dir.path());
        Self {
            dir,
            engine,
            session,
            model: String::new(),
            body: Value::Null,
            cape: Value::Null,
            body_mesh: MeshData::default(),
            cape_mesh: MeshData::default(),
            sim: MeshData::default(),
            anchors: Vec::new(),
            to_world: Mat4::IDENTITY,
        }
    }

    /// Saves the scene, rewrites the project's sections and opens it in a new engine (the same
    /// files and ids; the cape's derived mesh made again).
    pub fn reopen(mut self, sections: &str) -> Self {
        self.ok("scene.save", json!({"actor": ACTOR}));
        write_manifest(self.dir.path(), sections);
        (self.engine, self.session) = engine(self.dir.path());
        self.engine
            .state_mut::<AssetDb>()
            .unwrap()
            .insert_derived_mesh(CAPE.parse().unwrap(), self.cape_mesh.clone())
            .unwrap();
        self.ok("scene.open", json!({"path": "scenes/caped.scene.ron"}));
        self
    }

    /// Calls `method`, panicking on an error.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// Spawns an entity of `components`; returns its id.
    pub fn spawn(&mut self, components: Value) -> Value {
        self.ok(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        )["id"]
            .clone()
    }

    fn import_character(&mut self) -> String {
        let out = self.ok(
            "asset.import",
            json!({"path": "assets/models/character.fbx", "actor": ACTOR}),
        );
        out["id"].as_str().unwrap().to_owned()
    }

    /// Instantiates the model: its topmost skinned entity and every skinned part.
    fn instance(&mut self, model: &str) -> (Value, Vec<Value>) {
        let made = self.ok(
            "prefab.instantiate",
            json!({"asset": format!("asset:{model}"), "actor": ACTOR}),
        );
        let mut parts = Vec::new();
        for e in made["entities"].as_array().unwrap().clone() {
            let got = self.ok("entity.get", json!({"id": e}))["components"].clone();
            if got.get("Skinned").is_some() {
                parts.push((e, got.get("Parent").cloned().unwrap_or(Value::Null)));
            }
        }
        let body = parts
            .iter()
            .find(|(_, parent)| !parts.iter().any(|(e, _)| e == parent))
            .map(|(e, _)| e.clone())
            .expect("a skinned body");
        (body, parts.into_iter().map(|(e, _)| e).collect())
    }

    /// The body's skin and its parts' meshes.
    fn skin_and_meshes(&mut self, parts: &[Value]) -> (String, Vec<String>) {
        let mut skin = String::new();
        let mut meshes = Vec::new();
        for part in parts {
            let got = self.ok("entity.get", json!({"id": part}))["components"].clone();
            if part == &self.body {
                skin = got["Skinned"]["skin"].as_str().unwrap().to_owned();
            }
            if let Some(mesh) = got["MeshRenderer"]["mesh"].as_str() {
                meshes.push(mesh.to_owned());
            }
        }
        (skin, meshes)
    }

    /// The body's meshes as one (positions and skin; the bind mesh's space).
    fn merged(&mut self, meshes: &[String]) -> MeshData {
        let db = self.engine.state_mut::<AssetDb>().unwrap();
        let mut body = MeshData::default();
        for m in meshes {
            let reference: AssetRef = m.parse().unwrap();
            let mesh = db.load_mesh(&reference).unwrap();
            body.positions.extend(&mesh.positions);
            body.joints.extend(&mesh.joints);
            body.weights.extend(&mesh.weights);
        }
        body
    }

    /// The body proxies at the rest pose, in the world.
    pub fn proxies_at_rest(&self) -> Vec<concordia_cloth::Primitive> {
        let text = std::fs::read_to_string(self.root().join(PROXIES)).unwrap();
        let proxies: concordia_cloth::BodyProxies = concordia_scene::read_document(&text).unwrap();
        let joints = proxies.proxies.iter().map(|p| p.joint).max().unwrap() as usize + 1;
        proxies.pose(&vec![self.to_world; joints]).unwrap()
    }

    /// The cape on `body`'s back, moved back a centimetre at a time until no free vertex (below
    /// the anchored band, which is skinned) is within 2 cm of a body proxy.
    fn clear_of_the_body(&self, body: &MeshData) -> MeshData {
        let proxies = self.proxies_at_rest();
        let clear = |mesh: &MeshData| {
            let world: Vec<Vec3> = mesh
                .positions
                .iter()
                .map(|p| self.to_world.transform_point3(Vec3::from_array(*p)))
                .collect();
            let top = world.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
            world
                .iter()
                .filter(|p| p.y < top - ANCHORED)
                .all(|p| proxies.iter().all(|c| c.distance(*p) > 0.02))
        };
        (0..40)
            .map(|k| cape_on(body, self.to_world, BEHIND + 0.01 * k as f32))
            .find(clear)
            .expect("a place behind the back clear of the body")
    }

    /// `cloth.create`, then every simulation vertex but the top row freed.
    fn garment(&mut self) {
        self.ok(
            "cloth.create",
            json!({"mesh": CAPE, "path": GARMENT, "triangles": SPEC.triangles,
                   "max_error": SPEC.max_error, "actor": ACTOR}),
        );
        self.sim = concordia_cloth::sim_mesh(&self.cape_mesh, &SPEC).unwrap();
        let height = |p: &[f32; 3]| self.to_world.transform_point3(Vec3::from_array(*p)).y;
        let top = self
            .cape_mesh
            .positions
            .iter()
            .map(height)
            .fold(f32::NEG_INFINITY, f32::max);
        self.anchors = (0..self.sim.positions.len())
            .filter(|&v| height(&self.sim.positions[v]) > top - ANCHORED)
            .collect();
        let free: Vec<f32> = (0..self.sim.positions.len())
            .map(|v| if self.anchors.contains(&v) { 0.0 } else { FREE })
            .collect();
        self.ok(
            "cloth.set_map",
            json!({"path": GARMENT, "map": "max_distance", "value": {"PerVertex": free}, "actor": ACTOR}),
        );
        // The solver's damping is tuned in the garment's text, as an agent edits it.
        let file = self.root().join(GARMENT);
        let mut garment: concordia_cloth::Garment =
            concordia_scene::read_document(&std::fs::read_to_string(&file).unwrap()).unwrap();
        garment.solver.damping = DAMPING;
        std::fs::write(file, concordia_scene::write_document(&garment).unwrap()).unwrap();
    }

    /// A deep red cloth material, imported.
    fn material(&mut self) -> String {
        let path = "materials/cape.material.ron";
        let file = self.dir.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            file,
            "(base_color: (0.45, 0.04, 0.05, 1.0), metallic: 0.0, roughness: 0.85, double_sided: true)\n",
        )
        .unwrap();
        let out = self.ok("asset.import", json!({"path": path, "actor": ACTOR}));
        format!("asset:{}", out["id"].as_str().unwrap())
    }

    /// The play world.
    pub fn play(&self) -> &World {
        self.engine.world(WorldSel::play).unwrap()
    }

    /// An entity id from its JSON form.
    pub fn id(value: &Value) -> EntityId {
        serde_json::from_value(value.clone()).unwrap()
    }

    /// The cape's `ClothRenderer` in play, if it has one.
    pub fn drawn(&self) -> Option<ClothRenderer> {
        self.play()
            .get::<ClothRenderer>(Self::id(&self.cape))
            .cloned()
    }

    /// The wearer's world matrix in play now (its bind mesh's space to the world).
    pub fn wearer(&self) -> Mat4 {
        world_transform(self.play(), Self::id(&self.body)).unwrap()
    }

    /// The cape's simulation vertices in play, in the world.
    pub fn drawn_world(&self) -> Option<Vec<Vec3>> {
        let at = self.wearer();
        let drawn = self.drawn()?;
        Some(
            drawn
                .positions
                .iter()
                .map(|p| at.transform_point3(*p))
                .collect(),
        )
    }

    /// The cape's `ClothStatus` in play, if it has one.
    pub fn status(&self) -> Option<ClothStatus> {
        self.play()
            .get::<ClothStatus>(Self::id(&self.cape))
            .cloned()
    }

    /// The project folder.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }
}

/// Writes `concordia.toml`: `[assets]`, `[anim]`, `[physics]` and `sections`.
fn write_manifest(root: &Path, sections: &str) {
    let manifest = format!("[assets]\n\n[anim]\n\n[physics]\n\n{sections}");
    std::fs::write(root.join("concordia.toml"), manifest).unwrap();
}

/// An engine on the project at `root` (deterministic ids) and a session.
fn engine(root: &Path) -> (Engine, SessionId) {
    let project = concordia_app::Project::load(root).unwrap();
    let mut config = EngineConfig::new(root);
    config.modules = project.modules().unwrap();
    config.deterministic_ids = Some(8);
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    (engine, session)
}

fn identity() -> Value {
    json!({"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

/// A 0.5 × 0.95 m cape on `body`'s upper back, blown back 40° from hanging, `QUADS` × `QUADS`
/// quads, its top row `behind` the back, facing away from the body; `to_world` takes the bind mesh's space (where `body` and the
/// cape are) to the world, where the mannequin stands on +y facing +z. Each vertex takes the skin
/// of the nearest body vertex.
pub fn cape_on(body: &MeshData, to_world: Mat4, behind: f32) -> MeshData {
    let world: Vec<Vec3> = body
        .positions
        .iter()
        .map(|p| to_world.transform_point3(Vec3::from_array(*p)))
        .collect();
    let (lo, hi) = world.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    );
    let height = hi.y - lo.y;
    assert!(
        (1.7..2.0).contains(&height) && hi.x - lo.x < height && hi.z - lo.z < height,
        "a standing mannequin about 1.85 m tall, y up: {lo} {hi}"
    );
    // The torso's boxes (their corners), away from the arms.
    let torso =
        |p: &Vec3| p.x.abs() < 0.2 && (lo.y + 0.4 * height..lo.y + 0.85 * height).contains(&p.y);
    let back = world
        .iter()
        .filter(|p| torso(p))
        .map(|p| p.z)
        .fold(f32::INFINITY, f32::min);
    assert!(back.is_finite(), "the body has a torso: {lo} {hi}");
    let top = Vec3::new(0.0, lo.y + 0.77 * height, back - behind);
    let (width, length, tilt) = (0.5, 0.95, 40f32.to_radians());
    let down = Vec3::new(0.0, -tilt.cos(), -tilt.sin());
    let n = QUADS;
    let mut cape = Vec::new();
    let mut mesh = MeshData::default();
    let to_bind = to_world.inverse();
    let across = to_bind.transform_vector3(Vec3::X).normalize();
    for row in 0..=n {
        for col in 0..=n {
            let (u, v) = (col as f32 / n as f32, row as f32 / n as f32);
            cape.push(top + Vec3::X * ((u - 0.5) * width) + down * (v * length));
            mesh.uv0.push([u, v]);
            mesh.tangents.push([across.x, across.y, across.z, 1.0]);
        }
    }
    let id = |col: u32, row: u32| row * (n + 1) + col;
    for row in 0..n {
        for col in 0..n {
            let (a, b, c, d) = (
                id(col, row),
                id(col + 1, row),
                id(col + 1, row + 1),
                id(col, row + 1),
            );
            mesh.indices.extend([a, b, c, a, c, d]);
        }
    }
    // Wound to face away from the body (-z in the world).
    let in_world: Vec<[f32; 3]> = cape.iter().map(|p| p.to_array()).collect();
    if vertex_normals(&in_world, &mesh.indices)[0][2] > 0.0 {
        for tri in mesh.indices.chunks_mut(3) {
            tri.swap(1, 2);
        }
    }
    mesh.positions = cape
        .iter()
        .map(|p| to_bind.transform_point3(*p).to_array())
        .collect();
    mesh.normals = vertex_normals(&mesh.positions, &mesh.indices);
    for p in &cape {
        let nearest = (0..world.len())
            .min_by(|&i, &j| {
                world[i]
                    .distance_squared(*p)
                    .total_cmp(&world[j].distance_squared(*p))
            })
            .unwrap();
        mesh.joints.push(body.joints[nearest]);
        mesh.weights.push(body.weights[nearest]);
    }
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}
