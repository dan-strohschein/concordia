//! Building example scenes through the Engine API (the `*_build` tools): an engine on a project
//! with one session as a named tool actor, materials by name, blocks, generated meshes, cameras and
//! fresh scene files, written materials, queries and screenshots. Shared by `lighting_build` (M4),
//! `photon_build` (M9), `sparx_build` (M11), `shadows_build` and M10's gate (`shadow_gate`).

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

    /// Opens the loaded project `loaded` (its manifest possibly changed, e.g. `[render.vsm]
    /// cache` off for M10's oracle) as `actor`, introducing the session as `client`.
    pub fn open_project(loaded: concordia_app::Project, actor: &str, client: &str) -> Result<Self> {
        Self::open_on(loaded, actor, client)
    }

    /// [`SceneBuilder::open_project`] with the engine's config changed by `configure` first (its
    /// threads, linked script modules…; M21's gate).
    pub fn open_configured(
        loaded: concordia_app::Project,
        actor: &str,
        client: &str,
        configure: impl FnOnce(&mut concordia_api::EngineConfig),
    ) -> Result<Self> {
        let project = loaded.root.clone();
        let mut config = loaded.engine_config()?;
        configure(&mut config);
        Self::start(project, config, actor, client)
    }

    fn open_on(loaded: concordia_app::Project, actor: &str, client: &str) -> Result<Self> {
        let project = loaded.root.clone();
        Self::start(project, loaded.engine_config()?, actor, client)
    }

    fn start(
        project: PathBuf,
        config: concordia_api::EngineConfig,
        actor: &str,
        client: &str,
    ) -> Result<Self> {
        let mut engine = Engine::new(config).map_err(|e| format!("{e:?}"))?;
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

    /// The engine, mutably (to read a module's state, e.g. load a mesh from the `AssetDb`).
    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    /// The project's root directory.
    pub fn root(&self) -> &Path {
        &self.project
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

    /// Imports `path` (project-relative); its `asset:` ref.
    pub fn import(&mut self, path: &str) -> Result<String> {
        let actor = self.actor.clone();
        let out = self.call("asset.import", json!({"path": path, "actor": actor}))?;
        let id = out["id"].as_str().ok_or("an asset id")?;
        Ok(format!("asset:{id}"))
    }

    /// Writes and imports `materials/<name>.material.ron`, one slab with `alpha` (`Opaque`,
    /// `Blend`, `Mask(cutoff: …)`), so [`SceneBuilder::material`] names it; its ref.
    pub fn write_material(
        &mut self,
        name: &str,
        alpha: &str,
        unlit: bool,
        slab: &Slab,
    ) -> Result<String> {
        let path = format!("materials/{name}.material.ron");
        std::fs::write(self.project.join(&path), slab.material_text(alpha, unlit))?;
        let reference = self.import(&path)?;
        self.materials.insert(path, reference.clone());
        Ok(reference)
    }

    /// Every row of `query.run` with components `with` (all pages).
    pub fn rows(&mut self, with: &[&str]) -> Result<Vec<Value>> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({"with": with, "limit": 1000});
            if let Some(c) = &cursor {
                params["cursor"] = json!(c);
            }
            let page = self.call("query.run", params)?;
            rows.extend(page["rows"].as_array().cloned().unwrap_or_default());
            match page["next_cursor"].as_str() {
                Some(c) => cursor = Some(c.to_owned()),
                None => return Ok(rows),
            }
        }
    }

    /// `capture.screenshot` with `params` (width, height, view, view_mode…; no UI), decoded.
    pub fn screenshot(
        &mut self,
        mut params: Value,
    ) -> Result<concordia_testkit::golden::RgbaImage> {
        use base64::Engine as _;
        params["ui"] = json!(false);
        let shot = self.call("capture.screenshot", params)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(shot["image"]["data_base64"].as_str().unwrap_or_default())?;
        Ok(concordia_testkit::golden::RgbaImage::from_png(&bytes)?)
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

    /// A closed room of `size` (inside) on the floor at y = 0, walls `wall` thick; the
    /// ceiling is left out when `roof` is false (the caller builds its own).
    pub fn room(&mut self, size: [f32; 3], wall: f32, roof: bool) -> Result<()> {
        let [w, h, d] = size;
        let (hw, hd) = (w / 2.0, d / 2.0);
        self.block(
            "Floor",
            "floor",
            [0.0, -wall / 2.0, 0.0],
            [w + 2.0 * wall, wall, d + 2.0 * wall],
        )?;
        if roof {
            self.block(
                "Ceiling",
                "plaster",
                [0.0, h + wall / 2.0, 0.0],
                [w + 2.0 * wall, wall, d + 2.0 * wall],
            )?;
        }
        self.block(
            "North wall",
            "plaster",
            [0.0, h / 2.0, -hd - wall / 2.0],
            [w + 2.0 * wall, h, wall],
        )?;
        self.block(
            "South wall",
            "plaster",
            [0.0, h / 2.0, hd + wall / 2.0],
            [w + 2.0 * wall, h, wall],
        )?;
        self.block(
            "West wall",
            "plaster",
            [-hw - wall / 2.0, h / 2.0, 0.0],
            [wall, h, d],
        )?;
        self.block(
            "East wall",
            "plaster",
            [hw + wall / 2.0, h / 2.0, 0.0],
            [wall, h, d],
        )?;
        Ok(())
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

/// One slab's inputs for [`SceneBuilder::write_material`].
#[derive(Debug, Clone)]
pub struct Slab {
    /// Base colour and alpha.
    pub color: [f32; 4],
    /// Roughness.
    pub roughness: f32,
    /// Base colour texture (an `asset:` ref).
    pub color_texture: Option<String>,
    /// Emitted colour.
    pub emissive: [f32; 3],
    /// Emission strength.
    pub emissive_strength: f32,
    /// Emission texture (an `asset:` ref).
    pub emissive_texture: Option<String>,
}

impl Default for Slab {
    fn default() -> Self {
        Self {
            color: [1.0; 4],
            roughness: 0.8,
            color_texture: None,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            emissive_texture: None,
        }
    }
}

impl Slab {
    /// The material file's text: this slab with `alpha`, lit unless `unlit`.
    fn material_text(&self, alpha: &str, unlit: bool) -> String {
        let texture = |t: &Option<String>| match t {
            Some(t) => format!("Some(\"{t}\")"),
            None => "None".to_owned(),
        };
        let [r, g, bl, a] = self.color;
        let [er, eg, eb] = self.emissive;
        format!(
            "Material(
    alpha_mode: {alpha},
    double_sided: true,
    nodes: {{
        \"surface\": Slab((
            base_color: ({r:?}, {g:?}, {bl:?}, {a:?}),
            base_color_texture: {},
            emissive: ({er:?}, {eg:?}, {eb:?}),
            emissive_strength: {:?},
            emissive_texture: {},
            fuzz: None,
            haze: None,
            metallic: 0.0,
            metallic_roughness_texture: None,
            normal_scale: 1.0,
            normal_texture: None,
            occlusion_strength: 1.0,
            occlusion_texture: None,
            roughness: {:?},
            specular: 0.5,
            subsurface: None,
            thin_film: None,
            transmittance: (0.0, 0.0, 0.0),
        )),
    }},
    root: \"surface\",
    unlit: {unlit},
)
",
            texture(&self.color_texture),
            self.emissive_strength,
            texture(&self.emissive_texture),
            self.roughness,
        )
    }
}
