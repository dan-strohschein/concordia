//! Fixtures for the cook tests: a tiny project, and Lamplight opened with the app's importers.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_assets::{AssetDb, Provenance, Sidecar};
use concordia_core::id::{AssetId, SystemIdGen};

/// A small PNG (the FBX fixtures' checker).
pub const PNG: &[u8] = include_bytes!("../../../../tests/fixtures/fbx/checker.png");

/// A scratch folder under the target directory (not `/tmp`, which is RAM).
pub fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// The tiny project's asset ids.
#[derive(Debug, Clone, Copy)]
pub struct Tiny {
    /// The material the main scene names.
    pub material: AssetId,
    /// The texture that material reads.
    pub texture: AssetId,
    /// The image only the template (spawned by name from a script) names.
    pub spark: AssetId,
    /// An image nothing names.
    pub unused_texture: AssetId,
    /// A material nothing names.
    pub unused_material: AssetId,
}

fn write(root: &Path, rel: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn material(texture: Option<AssetId>) -> String {
    let texture = texture.map_or("None".to_owned(), |t| format!("Some(\"asset:{t}\")"));
    format!(
        r#"Material(
    alpha_mode: Opaque,
    nodes: {{
        "surface": Slab((
            base_color: (0.5, 0.5, 0.5, 1.0),
            base_color_texture: {texture},
            emissive: (0.0, 0.0, 0.0),
            emissive_strength: 1.0,
            emissive_texture: None,
            fuzz: None,
            haze: None,
            metallic: 0.0,
            metallic_roughness_texture: None,
            normal_scale: 1.0,
            normal_texture: None,
            occlusion_strength: 1.0,
            occlusion_texture: None,
            roughness: 0.5,
            specular: 0.5,
            subsurface: None,
            thin_film: None,
            transmittance: (0.0, 0.0, 0.0),
        )),
    }},
    root: "surface",
    unlit: false,
)
"#
    )
}

/// Writes the tiny project into `root` and imports it: a main scene naming a material that
/// reads a texture, a script spawning template `spark` (which names another image), a registry
/// listing a data document by source, and unreferenced assets, scenes, Studio and agent files.
pub fn tiny(root: &Path) -> Tiny {
    write(
        root,
        "concordia.toml",
        "[project]\nname = \"tiny\"\n\n[scene]\nmain = \"scenes/main.scene.ron\"\n\n[assets]\n\n\
         [studio]\n\n[[scripts.module]]\nkind = \"wasm\"\npath = \"build/rules.wasm\"\n\
         source = \"scripts/rules\"\n",
    );
    write(root, "textures/wall.png", PNG);
    write(root, "textures/spark.png", PNG);
    write(root, "textures/unused.png", PNG);
    write(root, "materials/unused.material.ron", material(None));
    let mut db = AssetDb::new(root, Box::new(SystemIdGen)).unwrap();
    let texture = db.import(Path::new("textures/wall.png")).unwrap().id;
    let spark = db.import(Path::new("textures/spark.png")).unwrap().id;
    let unused_texture = db.import(Path::new("textures/unused.png")).unwrap().id;
    let unused_material = db
        .import(Path::new("materials/unused.material.ron"))
        .unwrap()
        .id;
    write(root, "materials/wall.material.ron", material(Some(texture)));
    let material = db
        .import(Path::new("materials/wall.material.ron"))
        .unwrap()
        .id;
    // A generated image: its sidecar keeps provenance, which must not ship.
    let sidecar_path = Sidecar::path_for(&root.join("textures/wall.png"));
    let mut sidecar = Sidecar::read(&sidecar_path).unwrap();
    sidecar.provenance = Some(Provenance {
        provider: "texture".into(),
        provider_version: 1,
        request: serde_json::json!({"prompt": "a secret editor-only prompt"}),
        seed: 7,
        inputs_hash: "0".repeat(64),
        output: None,
    });
    sidecar.write(&sidecar_path).unwrap();
    write(
        root,
        "scenes/main.scene.ron",
        format!(
            r#"// Concordia scene, format 1.
Scene(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-000000000001",
    name: "Main",
    entities: [
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000a1",
            components: {{
                "MeshRenderer": (cast_shadows: true, material: "asset:{material}", mesh: "builtin:mesh/cube"),
                "Name": "Wall",
                "Note": "studio/team.toml",
            }},
        ),
    ],
)
"#
        ),
    );
    write(
        root,
        "scenes/unused.scene.ron",
        "Scene(format: 1, id: \"0193a1c2-7e40-7000-8000-000000000002\", name: \"Unused\", entities: [])\n",
    );
    write(
        root,
        "templates/spark.template.ron",
        format!(
            "Template(\n    format: 1,\n    description: \"A spark.\",\n    traits: {{}},\n    components: {{\n        \"Image\": (image: \"asset:{spark}\"),\n    }},\n)\n"
        ),
    );
    write(
        root,
        "templates/unused.template.ron",
        "Template(\n    format: 1,\n    description: \"Never spawned.\",\n    traits: {},\n    components: {},\n)\n",
    );
    write(
        root,
        "scripts/rules/src/lib.rs",
        "pub fn tick(ctx: &mut Ctx) { ctx.spawn_template(\"spark\"); ctx.text(\"res://lore/intro.txt\"); }\n",
    );
    write(
        root,
        "data/intro.data.ron",
        "DataDoc(version: 1, type: \"Lore\", source: \"godot:res://lore/intro.txt\", fields: {})\n",
    );
    write(
        root,
        "data/byname.data.ron",
        "DataDoc(version: 1, type: \"Item\", fields: {})\n",
    );
    write(
        root,
        "imported/asset-registry.ron",
        "AssetRegistryDoc(version: 1, entries: [(source: \"godot:res://items/sword.tres\", path: \"data/byname.data.ron\", class: \"Item\")])\n",
    );
    write(root, ".claude/settings.json", "{\"secret\": true}\n");
    write(root, "studio/team.toml", "[team]\n");
    Tiny {
        material,
        texture,
        spark,
        unused_texture,
        unused_material,
    }
}

/// Copies the project at `from` into `to`, leaving out `.concordia` and `build`.
pub fn copy_project(from: &Path, to: &Path) {
    for entry in walk(from) {
        let rel = entry.strip_prefix(from).unwrap();
        let first = rel.components().next().unwrap().as_os_str();
        if first == ".concordia" || first == "build" {
            continue;
        }
        let dest = to.join(rel);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&entry, &dest).unwrap();
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => out.extend(walk(&path)),
            false => out.push(path),
        }
    }
    out
}

/// The tiny project's database (the built-in importers are enough).
pub fn tiny_db(root: &Path) -> AssetDb {
    AssetDb::new(root, Box::new(SystemIdGen)).unwrap()
}

/// A project's database with every importer the app registers, as `concordia_app::Project`
/// opens it.
pub fn app_db(root: &Path) -> AssetDb {
    let project = concordia_app::Project::load(root).unwrap();
    let modules: Vec<Arc<dyn concordia_api::EngineModule>> = project.modules().unwrap();
    let assets = modules
        .iter()
        .find(|m| m.name() == "assets")
        .expect("[assets] is on");
    *assets
        .engine_state()
        .expect("the asset database opens")
        .downcast::<AssetDb>()
        .unwrap()
}

/// The repository's `examples/` folder.
pub fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}
