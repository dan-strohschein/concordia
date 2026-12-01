//! Building example scenes through the Engine API (the `*_build` tools): an engine on a project
//! with one session as a named tool actor, materials by name, blocks, generated meshes, cameras and
//! fresh scene files. Shared by `lighting_build` (M4) and `photon_build` (M9).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_api::Engine;
use concordia_core::id::SessionId;
use concordia_core::math::Vec3;
use serde_json::{Value, json};

/// The tools' result type.
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A camera's settings beyond where it looks from and to.
#[derive(Debug, Clone, Copy)]
pub struct Lens {
    /// Exposure (EV100).
    pub exposure_ev100: f32,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    /// Far plane in metres.
    pub far: f32,
}

/// The engine on one project, with one session acting as `actor`.
pub struct SceneBuilder {
    engine: Engine,
    session: SessionId,
    actor: String,
    project: PathBuf,
    materials: BTreeMap<String, String>,
}

impl SceneBuilder {
    /// Opens `project` as `actor` (a `tool:` actor), introducing the session as `client`.
    pub fn open(project: &Path, actor: &str, client: &str) -> Result<Self> {
        Self::open_on(concordia_app::Project::load(project)?, actor, client)
    }

    /// [`SceneBuilder::open`] on devices with `mask`'s features hidden, whatever
    /// `CONCORDIA_CAPS_MASK` says (M9 9.10a2: each fallback path in one run).
    pub fn open_masked(
        project: &Path,
        actor: &str,
        client: &str,
        mask: concordia_rhi::CapsMask,
    ) -> Result<Self> {
        let loaded = concordia_app::Project::load(project)?.with_caps_mask(mask);
        Self::open_on(loaded, actor, client)
    }

    fn open_on(loaded: concordia_app::Project, actor: &str, client: &str) -> Result<Self> {
        let project = loaded.root.clone();
        let mut engine = Engine::new(loaded.engine_config()?).map_err(|e| format!("{e:?}"))?;
        let session = engine.open_session();
        let mut b = Self {
            engine,
            session,
            actor: actor.to_owned(),
            project,
            materials: BTreeMap::new(),
        };
        b.call("session.open", json!({"client": client, "actor": actor}))?;
        Ok(b)
    }

    /// The engine.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The acting tool.
    pub fn actor(&self) -> &str {
        &self.actor
    }

    /// Calls `method` with `params`.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.engine
            .call(self.session, method, params)
            .map_err(|e| format!("{method}: {} ({:?})", e.message, e.kind).into())
    }

    /// Imports each material file (project-relative) so [`SceneBuilder::material`] names it.
    pub fn import_materials(&mut self, paths: &[&str]) -> Result<()> {
        for path in paths {
            let actor = self.actor.clone();
            let out = self.call("asset.import", json!({"path": path, "actor": actor}))?;
            let id = out["id"].as_str().ok_or("an asset id")?;
            self.materials
                .insert((*path).to_owned(), format!("asset:{id}"));
        }
        Ok(())
    }

    /// The asset ref of material `name` (`materials/<name>.material.ron`, imported).
    pub fn material(&self, name: &str) -> String {
        self.materials[&format!("materials/{name}.material.ron")].clone()
    }

    /// A shadow-casting `mesh` wearing `material`, placed at `at` with `scale`.
    pub fn place(
        &mut self,
        name: &str,
        mesh: &str,
        material: &str,
        at: [f32; 3],
        scale: [f32; 3],
    ) -> Result<()> {
        let (material, actor) = (self.material(material), self.actor.clone());
        self.call(
            "entity.spawn",
            json!({"components": {
                "Name": name,
                "Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": scale},
                "MeshRenderer": {"mesh": mesh, "material": material, "cast_shadows": true},
            }, "actor": actor}),
        )?;
        Ok(())
    }

    /// A box (the built-in unit cube) of `size` centred at `at`.
    pub fn block(
        &mut self,
        name: &str,
        material: &str,
        at: [f32; 3],
        size: [f32; 3],
    ) -> Result<()> {
        self.place(name, "builtin:mesh/cube", material, at, size)
    }

    /// Generates a mesh with `gen.run` (recipe in its sidecar); its mesh ref.
    pub fn generate(&mut self, path: &str, request: Value, seed: u64) -> Result<String> {
        let actor = self.actor.clone();
        let out = self.call(
            "gen.run",
            json!({"provider": "mesh", "request": request, "seed": seed, "path": path, "actor": actor}),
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

    /// Starts the scene `path` (project-relative) anew, removing an old file.
    pub fn fresh(&mut self, path: &str, name: &str) -> Result<()> {
        let file = self.project.join(path);
        if file.exists() {
            std::fs::remove_file(&file)?;
        }
        let actor = self.actor.clone();
        self.call(
            "scene.new",
            json!({"path": path, "name": name, "actor": actor}),
        )?;
        Ok(())
    }

    /// Saves the open scene.
    pub fn save(&mut self) -> Result<()> {
        let actor = self.actor.clone();
        self.call("scene.save", json!({"actor": actor}))?;
        Ok(())
    }

    /// A camera named "Camera" at `eye` looking at `target` (4× MSAA, AgX, black clear).
    pub fn camera(&mut self, eye: Vec3, target: Vec3, lens: Lens) -> Result<()> {
        let view = concordia_render::View {
            eye,
            target,
            projection: concordia_render::Projection::default(),
        };
        let (_, rotation, _) = view.world_matrix()?.to_scale_rotation_translation();
        let actor = self.actor.clone();
        self.call(
            "entity.spawn",
            json!({"components": {
                "Name": "Camera",
                "Transform": {"translation": eye.to_array(), "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
                "Camera": {"clear": [0.0, 0.0, 0.0, 1.0], "exposure_ev100": lens.exposure_ev100, "msaa": "X4", "priority": 0,
                    "projection": {"Perspective": {"far": lens.far, "fov_y": lens.fov_y, "near": 0.1}}, "tonemap": "AgX"},
            }, "actor": actor}),
        )?;
        Ok(())
    }
}
