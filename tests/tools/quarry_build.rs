//! Builds the M8 quarry (`examples/m8-quarry`, phase 8.11b) through the Engine API as
//! `tool:quarry-builder`: stages the fixture mannequin, imports the materials, generates every
//! mesh with `gen.run` (the ground, the wall, the projectile, and the cape and skirt as cloth
//! panels skinned to the mannequin by joint name; recipes and hashes land in the sidecars),
//! fractures the wall into bricks, writes the launcher's graph, fits the body proxies, makes the
//! two garments, places everything with a sun and a camera, and saves the scene. Our own work
//! (CC0-1.0).
//!
//! `just quarry-build` (from the repository root). The scene is written anew each time with
//! deterministic entity ids; the meshes keep their asset ids.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_api::Engine;
use concordia_assets::{AssetDb, AssetRef, MeshData};
use concordia_core::id::SessionId;
use concordia_core::math::{Mat3, Mat4, Quat, Vec3};
use concordia_gen::mesh::{ClothPanel, MeshRequest};
use concordia_tests::quarry::{self, *};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const ACTOR: &str = "tool:quarry-builder";
const MATERIALS: [&str; 6] = ["stone", "core", "ground", "iron", "cape", "skirt"];
/// The ground slab (m) and its mesh.
const GROUND: ([f32; 3], &str) = ([40.0, 1.0, 40.0], "assets/meshes/ground.glb");
/// The wall's mesh.
const WALL_MESH: &str = "assets/meshes/wall.glb";
/// The projectile's mesh.
const BALL_MESH: &str = "assets/meshes/ball.glb";

/// The engine on the quarry project, with one session.
struct Builder {
    engine: Engine,
    session: SessionId,
}

impl Builder {
    fn open(project: &Path) -> Result<Self> {
        let (engine, session) = quarry::engine(project);
        let mut b = Self { engine, session };
        b.call(
            "session.open",
            json!({"client": "quarry-build", "actor": ACTOR}),
        )?;
        Ok(b)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.engine
            .call(self.session, method, params)
            .map_err(|e| format!("{method}: {} ({:?})", e.message, e.kind).into())
    }

    fn spawn(&mut self, components: Value) -> Result<Value> {
        Ok(self.call(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        )?["id"]
            .clone())
    }

    fn db(&mut self) -> Result<&mut AssetDb> {
        Ok(self.engine.state_mut::<AssetDb>().ok_or("[assets]")?)
    }
}

fn main() -> Result<()> {
    let project = quarry::project();
    stage_character(&project)?;
    let mut b = Builder::open(&project)?;
    let materials = import_materials(&mut b)?;
    b.call("asset.import", json!({"path": MODEL, "actor": ACTOR}))?;
    describe_wearer(&mut b)?;
    let ground = generate(&mut b, &MeshRequest::Box { size: GROUND.0 }, GROUND.1)?;
    let wall = generate(&mut b, &MeshRequest::Box { size: WALL }, WALL_MESH)?;
    let ball = generate(
        &mut b,
        &MeshRequest::Sphere {
            radius: BALL.0,
            segments: 24,
            rings: 12,
        },
        BALL_MESH,
    )?;
    let cape = generate(&mut b, &MeshRequest::ClothPanel(cape_panel()), CAPE.0)?;
    let skirt = generate(&mut b, &MeshRequest::ClothPanel(skirt_panel()), SKIRT.0)?;
    let scene = project.join(SCENE);
    if scene.exists() {
        std::fs::remove_file(&scene)?;
    }
    b.call(
        "scene.new",
        json!({"path": SCENE, "name": "Quarry", "actor": ACTOR}),
    )?;
    spawn_ground(&mut b, &ground, &materials)?;
    let anchors = fracture_wall(&mut b, &wall, &materials)?;
    println!("the wall: {BRICKS} bricks, {} anchored", anchors.len());
    launcher(&mut b, &ball, &materials)?;
    let body = mannequin(&mut b)?;
    for ((mesh_path, garment), panel, (r, material)) in [
        (CAPE, cape_panel(), (&cape, "cape")),
        (SKIRT, skirt_panel(), (&skirt, "skirt")),
    ] {
        make_garment(&mut b, r, garment, &panel)?;
        wear(&mut b, &body, r, garment, &materials[material])?;
        println!("{mesh_path}: worn as {garment}");
    }
    spawn_sun(&mut b)?;
    spawn_camera(&mut b)?;
    b.call("scene.save", json!({"actor": ACTOR}))?;
    Ok(())
}

/// Imports the hand-written materials; their refs by name.
fn import_materials(b: &mut Builder) -> Result<BTreeMap<&'static str, String>> {
    MATERIALS
        .iter()
        .map(|name| {
            let path = format!("materials/{name}.material.ron");
            let out = b.call("asset.import", json!({"path": path, "actor": ACTOR}))?;
            let id = out["id"].as_str().ok_or("an asset id")?;
            Ok((*name, format!("asset:{id}")))
        })
        .collect()
}

/// `gen.run` of `request` into `path`; the mesh's ref.
fn generate(b: &mut Builder, request: &MeshRequest, path: &str) -> Result<String> {
    let out = b.call(
        "gen.run",
        json!({"provider": "mesh", "request": serde_json::to_value(request)?,
               "seed": 0, "path": path, "actor": ACTOR}),
    )?;
    let id = out["id"].as_str().ok_or("an asset id")?;
    let mesh = out["sub_assets"]
        .as_array()
        .and_then(|s| {
            s.iter()
                .filter_map(Value::as_str)
                .find(|s| s.starts_with("mesh/"))
        })
        .ok_or_else(|| format!("{path}: a mesh sub-asset in {out}"))?;
    println!("{path}: {} triangles", out["info"]["triangles"]);
    Ok(format!("asset:{id}#{mesh}"))
}

fn at(t: [f32; 3]) -> Value {
    json!({"translation": t, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

/// The static slab, its top at y = 0.
fn spawn_ground(b: &mut Builder, mesh: &str, m: &BTreeMap<&str, String>) -> Result<()> {
    let [x, y, z] = GROUND.0;
    b.spawn(json!({
        "Name": "Ground",
        "Transform": at([0.0, -y / 2.0, 0.0]),
        "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": [x / 2.0, y / 2.0, z / 2.0]}}},
        "MeshRenderer": {"mesh": mesh, "material": m["ground"]},
    }))?;
    Ok(())
}

/// Fractures the wall into bricks in three cluster levels and stands it on the ground with its
/// bottom course anchored; the anchored cells.
fn fracture_wall(b: &mut Builder, mesh: &str, m: &BTreeMap<&str, String>) -> Result<Vec<u32>> {
    let levels: Vec<Value> = LEVELS
        .iter()
        .map(|(clusters, threshold)| {
            json!({"grouping": {"KMeans": {"clusters": clusters}}, "damage_threshold": threshold})
        })
        .collect();
    let started = std::time::Instant::now();
    let out = b.call(
        "fracture.generate",
        json!({"mesh": mesh, "pattern": {"Bricks": {"size": BRICK}}, "seed": WALL_SEED,
               "path": RECIPE, "metres_per_tile": 0.5, "interior_material": m["core"],
               "structure": {"density": DENSITY, "strength": STRENGTH, "levels": levels, "edges": []},
               "actor": ACTOR}),
    )?;
    println!("fracture.generate: {:?}", started.elapsed());
    let cells: Vec<u32> = out["pieces"]
        .as_array()
        .ok_or("pieces")?
        .iter()
        .filter_map(|p| p["cell"].as_u64().map(|c| c as u32))
        .collect();
    if cells.len() != BRICKS {
        return Err(format!("{} bricks, not {BRICKS}", cells.len()).into());
    }
    let anchors: Vec<u32> = cells.into_iter().filter(|c| *c < COURSE).collect();
    b.spawn(json!({
        "Name": "Gate wall",
        "Transform": at(WALL_AT),
        "RigidBody": {"kind": "Dynamic"},
        "MeshRenderer": {"mesh": mesh, "material": m["stone"]},
        "Breakable": {"recipe": RECIPE, "anchors": anchors, "impact_radius": IMPACT_RADIUS},
    }))?;
    Ok(anchors)
}

/// The launcher: a weightless ball whose graph, on the fire action, gives it its launch velocity
/// and its weight (a changed body is made again, from its `Velocity`).
fn launcher(b: &mut Builder, mesh: &str, m: &BTreeMap<&str, String>) -> Result<()> {
    let id = |n: u32| format!("0193b0f2-8b11-7000-8000-{n:012x}");
    let values = [
        json!({"SetValue": {"node": id(4), "pin": "value", "value": {"Vec3": LAUNCH}}}),
        json!({"SetValue": {"node": id(5), "pin": "value", "value": {"Float": 1.0}}}),
    ];
    // A graph already written keeps its id: only its values are set again.
    let mut edits = match quarry::project().join(GRAPH).exists() {
        true => Vec::new(),
        false => vec![
            json!({"AddNode": {"id": id(1), "op": "event.on_tick", "at": [0.0, 0.0]}}),
            json!({"AddNode": {"id": id(2), "op": "get.InputButton.just_pressed", "at": [0.0, 140.0]}}),
            json!({"AddNode": {"id": id(3), "op": "branch", "at": [240.0, 0.0]}}),
            json!({"AddNode": {"id": id(4), "op": "set.Velocity.linear", "at": [480.0, 0.0]}}),
            json!({"AddNode": {"id": id(5), "op": "set.RigidBody.gravity_scale", "at": [720.0, 0.0]}}),
            json!({"Connect": {"from": id(2), "from_pin": "value", "to": id(3), "to_pin": "cond"}}),
            json!({"ConnectExec": {"from": id(1), "from_pin": "out", "to": id(3), "to_pin": "in"}}),
            json!({"ConnectExec": {"from": id(3), "from_pin": "true", "to": id(4), "to_pin": "in"}}),
            json!({"ConnectExec": {"from": id(4), "from_pin": "out", "to": id(5), "to_pin": "in"}}),
        ],
    };
    edits.extend(values);
    let applied = b.call(
        "graph.apply",
        json!({"path": GRAPH, "kind": "Event", "edits": edits, "actor": ACTOR}),
    )?;
    if applied["ok"] != true {
        return Err(format!("the launcher's graph: {applied}").into());
    }
    let (radius, mass) = BALL;
    b.spawn(json!({
        "Name": "Projectile",
        "Transform": at(BALL_AT),
        "RigidBody": {"kind": "Dynamic", "mass": mass, "friction": 0.5, "restitution": 0.1,
                      "linear_damping": 0.0, "angular_damping": 0.05, "gravity_scale": 0.0, "ccd": true},
        "Collider": {"shape": {"Sphere": {"radius": radius}}},
        "Velocity": {"linear": [0.0, 0.0, 0.0], "angular": [0.0, 0.0, 0.0]},
        "MeshRenderer": {"mesh": mesh, "material": m["iron"]},
        "InputButton": {"action": FIRE},
        "graph.launcher.Vars": {},
    }))?;
    Ok(())
}

/// The mannequin, walking: its topmost skinned entity.
fn mannequin(b: &mut Builder) -> Result<Value> {
    let made = b.call(
        "prefab.instantiate",
        json!({"asset": format!("asset:{MODEL_ID}"), "translation": MANNEQUIN_AT, "actor": ACTOR}),
    )?;
    let mut parts = Vec::new();
    for e in made["entities"].as_array().ok_or("entities")?.clone() {
        let got = b.call("entity.get", json!({"id": e}))?["components"].clone();
        if got.get("Skinned").is_some() {
            let parent = got.get("Parent").cloned().unwrap_or(Value::Null);
            let mesh = got["MeshRenderer"]["mesh"].as_str().map(str::to_owned);
            parts.push((e, parent, mesh));
        }
    }
    let body = parts
        .iter()
        .find(|(_, parent, _)| !parts.iter().any(|(e, _, _)| e == parent))
        .map(|(e, _, _)| e.clone())
        .ok_or("a skinned body")?;
    b.call(
        "component.set",
        json!({"entity": body, "component": "AnimPlayer", "value": {"clip": WALK}, "actor": ACTOR}),
    )?;
    let meshes: Vec<String> = parts.into_iter().filter_map(|(_, _, m)| m).collect();
    b.call(
        "cloth.proxies",
        json!({"skin": SKIN, "meshes": meshes, "path": PROXIES, "actor": ACTOR}),
    )?;
    Ok(body)
}

/// `cloth.create` for the panel `mesh`, its top band skinned and the rest freed, its damping
/// raised in the garment's text.
fn make_garment(b: &mut Builder, mesh: &str, garment: &str, panel: &ClothPanel) -> Result<()> {
    b.call(
        "cloth.create",
        json!({"mesh": mesh, "path": garment, "triangles": SIM.0, "max_error": SIM.1, "actor": ACTOR}),
    )?;
    let render: MeshData = b.db()?.load_mesh(&mesh.parse::<AssetRef>()?)?;
    let spec = concordia_cloth::SimSpec {
        triangles: SIM.0,
        max_error: SIM.1,
    };
    let sim = concordia_cloth::sim_mesh(&render, &spec)?;
    let to_model = bind_mesh_matrix(b)?;
    let height = |p: &[f32; 3]| to_model.transform_point3(Vec3::from_array(*p)).y;
    let top = render
        .positions
        .iter()
        .map(height)
        .fold(f32::NEG_INFINITY, f32::max);
    let free: Vec<f32> = sim
        .positions
        .iter()
        .map(|p| {
            if height(p) > top - ANCHORED {
                0.0
            } else {
                FREE
            }
        })
        .collect();
    let anchored = free.iter().filter(|f| **f == 0.0).count();
    println!(
        "{garment} ({:?}): {} simulation vertices, {anchored} anchored",
        panel.joints,
        free.len()
    );
    b.call(
        "cloth.set_map",
        json!({"path": garment, "map": "max_distance", "value": {"PerVertex": free}, "actor": ACTOR}),
    )?;
    let file = quarry::project().join(garment);
    let mut g: concordia_cloth::Garment =
        concordia_scene::read_document(&std::fs::read_to_string(&file)?)?;
    g.solver.damping = DAMPING;
    std::fs::write(file, concordia_scene::write_document(&g)?)?;
    Ok(())
}

/// Prints where the panels' joints sit at bind time (model space), for choosing their offsets.
fn describe_wearer(b: &mut Builder) -> Result<()> {
    let project = quarry::project();
    let (registry, db) = b.engine.registry_and_state_mut::<AssetDb>();
    let skin = concordia_gen::skin::wearer_skin(&project, db.ok_or("[assets]")?, registry, SKIN)?;
    for name in [
        "pelvis",
        "spine",
        "chest",
        "neck",
        "thigh.L",
        "thigh.R",
        "upper_arm.L",
    ] {
        let at = skin.index_of(name).and_then(|i| skin.bind_position(i));
        println!("joint {name}: {at:?}");
    }
    Ok(())
}

/// The mannequin's bind mesh matrix (its space to the model's).
fn bind_mesh_matrix(b: &mut Builder) -> Result<Mat4> {
    let project = quarry::project();
    let (registry, db) = b.engine.registry_and_state_mut::<AssetDb>();
    let skin = concordia_gen::skin::wearer_skin(&project, db.ok_or("[assets]")?, registry, SKIN)?;
    Ok(Mat4::from_cols_array(&skin.mesh))
}

/// A garment's entity on `body`: skinned by the body's skin, drawn with `mesh`, wearing it.
fn wear(b: &mut Builder, body: &Value, mesh: &str, garment: &str, material: &str) -> Result<()> {
    b.spawn(json!({
        "Name": garment.trim_start_matches("garments/").trim_end_matches(".garment.ron"),
        "Transform": at([0.0, 0.0, 0.0]),
        "Parent": body,
        "Skinned": {"skin": SKIN},
        "MeshRenderer": {"mesh": mesh, "material": material},
        "WornGarment": {"garment": garment, "proxies": PROXIES},
    }))?;
    Ok(())
}

/// A sun from behind the launcher's right shoulder, with shadows.
fn spawn_sun(b: &mut Builder) -> Result<()> {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(-0.35, -0.8, -0.5).normalize());
    b.spawn(json!({
        "Name": "Sun",
        "Transform": {"translation": [0.0, 10.0, 0.0], "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
        "DirectionalLight": {"color": [1.0, 0.95, 0.88], "illuminance_lux": 100000.0, "shadows": null},
    }))?;
    Ok(())
}

/// The camera: beside the launcher, seeing the wall, the ball's path and the mannequin.
fn spawn_camera(b: &mut Builder) -> Result<()> {
    let eye = Vec3::new(9.0, 4.5, 16.0);
    let back = (eye - Vec3::new(-1.0, 2.0, 2.0)).normalize();
    let right = Vec3::Y.cross(back).normalize();
    let rotation = Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back));
    b.spawn(json!({
        "Name": "Camera",
        "Transform": {"translation": eye.to_array(), "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
        "Camera": {"clear": [0.45, 0.6, 0.8, 1.0], "exposure_ev100": 15.0, "msaa": "X4", "priority": 0,
            "projection": {"Perspective": {"far": 200.0, "fov_y": 0.8, "near": 0.1}}, "tonemap": "AgX"},
    }))?;
    Ok(())
}
