//! M19 19.3: the cook and the pack-backed asset source.

mod common;

use std::path::Path;

use common::{app_db, copy_project, examples, scratch, tiny, tiny_db};
use concordia_assets::{
    ASSET_INDEX_ENTRY, AssetError, AssetKind, AssetRef, AssetSource, PackSource, artifact_entry,
    file_entry,
};
use concordia_package::{
    Layout, PackageManifest, ShaderContributor, cook, open_package, pack_bytes, write_package,
};
use concordia_shaders::{PrecompiledCompiler, RequestKey, ShaderCompiler, Target};

fn names(cooked: &concordia_package::Cooked) -> Vec<&str> {
    cooked.entries.keys().map(String::as_str).collect()
}

fn reference(id: concordia_core::id::AssetId) -> AssetRef {
    AssetRef::Asset { id, sub: None }
}

#[test]
fn cook_includes_everything_the_scenes_reach() {
    let dir = scratch();
    let ids = tiny(dir.path());
    let cooked = cook(dir.path(), &mut tiny_db(dir.path()), &[]).unwrap();
    let files = &cooked.reach.files;
    for rel in [
        "concordia.toml",
        "scenes/main.scene.ron",
        // Spawned by name from a script's string literal.
        "templates/spark.template.ron",
        // Listed for loading by name: a registry, its entry, a data document's source.
        "imported/asset-registry.ron",
        "data/byname.data.ron",
        "data/intro.data.ron",
    ] {
        assert!(files.contains(rel), "{rel} ships; files: {files:?}");
        assert!(cooked.entries.contains_key(&file_entry(rel)), "{rel}");
    }
    // The scene's material, the texture the material reads, the image the template names.
    for id in [ids.material, ids.texture, ids.spark] {
        let asset = cooked.reach.assets.assets.get(&id).expect("reached");
        assert!(
            cooked.entries.contains_key(&artifact_entry(id, "")),
            "{asset:?}"
        );
    }
    assert_eq!(
        cooked.reach.assets.assets[&ids.material].artifacts[""],
        AssetKind::Material
    );
    assert_eq!(
        cooked.reach.assets.assets[&ids.texture].path,
        "textures/wall.png"
    );
    assert!(cooked.entries.contains_key(ASSET_INDEX_ENTRY));
    assert_eq!(cooked.entry_scene, "scenes/main.scene.ron");
    assert_eq!(cooked.game, "tiny");
    assert!(
        cooked
            .reach
            .warnings
            .iter()
            .any(|w| w.contains("build/rules.wasm")),
        "an unbuilt module is warned about: {:?}",
        cooked.reach.warnings
    );
}

#[test]
fn cook_includes_everything_lamplights_scenes_reach() {
    let dir = scratch();
    copy_project(&examples().join("m2-lamplight"), dir.path());
    let mut db = app_db(dir.path());
    let cooked = cook(dir.path(), &mut db, &[]).unwrap();
    let scene = std::fs::read_to_string(dir.path().join("scenes/town.scene.ron")).unwrap();
    let mut named = 0;
    for part in scene.split("\"asset:").skip(1) {
        let id: concordia_core::id::AssetId = part[..36].parse().unwrap();
        assert!(
            cooked.reach.assets.assets.contains_key(&id),
            "asset:{id} the town names"
        );
        named += 1;
    }
    assert!(named > 0);
    for rel in [
        "scenes/town.scene.ron",
        "input/lamplight.input.ron",
        "audio/lamplight.buses.ron",
        "templates/wisp.template.ron",
        "templates/burn_number.template.ron",
    ] {
        assert!(
            cooked.reach.files.contains(rel),
            "{rel}: {:?}",
            cooked.reach.files
        );
    }
    for (rel, asset) in [
        ("assets/characters/lamplighter.glb", AssetKind::Prefab),
        ("ui/lamplight.theme.ron", AssetKind::Theme),
    ] {
        let found = cooked.reach.assets.assets.values().find(|a| a.path == rel);
        assert_eq!(found.map(|a| a.artifacts[""]), Some(asset), "{rel}");
    }
    assert_no_sources(&cooked);
    eprintln!(
        "lamplight: {} entries, {} bytes raw, {} bytes packed; {} files, {} assets; warnings {:?}",
        cooked.entries.len(),
        cooked.bytes(),
        pack_bytes(&cooked.entries).unwrap().len(),
        cooked.reach.files.len(),
        cooked.reach.assets.assets.len(),
        cooked.reach.warnings,
    );
}

/// No imported source, sidecar or editor file ships as a file.
fn assert_no_sources(cooked: &concordia_package::Cooked) {
    for name in names(cooked) {
        let Some(rel) = name.strip_prefix("file/") else {
            continue;
        };
        for bad in [
            ".glb",
            ".png",
            ".ogg",
            ".wav",
            ".material.ron",
            ".import.ron",
            ".rs",
        ] {
            assert!(!rel.ends_with(bad), "{rel} is a source and must not ship");
        }
    }
}

#[test]
fn cook_leaves_out_unreferenced_assets_and_sources() {
    let dir = scratch();
    let ids = tiny(dir.path());
    let cooked = cook(dir.path(), &mut tiny_db(dir.path()), &[]).unwrap();
    for id in [ids.unused_texture, ids.unused_material] {
        assert!(!cooked.reach.assets.assets.contains_key(&id), "asset:{id}");
        assert!(!cooked.entries.keys().any(|n| n.contains(&id.to_string())));
    }
    for rel in ["scenes/unused.scene.ron", "templates/unused.template.ron"] {
        assert!(!cooked.reach.files.contains(rel), "{rel}");
    }
    assert_no_sources(&cooked);
    // Only the asset index, files and artifacts.
    for name in names(&cooked) {
        assert!(
            name == ASSET_INDEX_ENTRY || name.starts_with("file/") || name.starts_with("asset/"),
            "{name}"
        );
    }
}

#[test]
fn cook_strips_editor_only_data() {
    let dir = scratch();
    tiny(dir.path());
    let cooked = cook(dir.path(), &mut tiny_db(dir.path()), &[]).unwrap();
    for name in names(&cooked) {
        assert!(
            !name.contains(".claude") && !name.contains("studio/"),
            "{name}"
        );
    }
    assert!(
        cooked.reach.stripped.contains("studio/team.toml"),
        "the scene names a Studio file, which is left out: {:?}",
        cooked.reach.stripped
    );
    let manifest =
        String::from_utf8(cooked.entries[&file_entry("concordia.toml")].clone()).unwrap();
    assert!(!manifest.contains("[studio]"), "{manifest}");
    assert!(
        !manifest.contains("source"),
        "module sources are editor-only: {manifest}"
    );
    assert!(manifest.contains("rules.wasm"), "{manifest}");
    // Import provenance and settings stay in the sidecars.
    for (name, bytes) in &cooked.entries {
        let text = String::from_utf8_lossy(bytes);
        for secret in [
            "a secret editor-only prompt",
            "inputs_hash",
            "importer_version",
        ] {
            assert!(!text.contains(secret), "{name} holds {secret:?}");
        }
    }
}

#[test]
fn two_cooks_are_byte_identical() {
    let first = scratch();
    tiny(first.path());
    let second = scratch();
    copy_project(first.path(), second.path());
    let a = cook(first.path(), &mut tiny_db(first.path()), &[]).unwrap();
    let b = cook(second.path(), &mut tiny_db(second.path()), &[]).unwrap();
    assert_eq!(
        a.entries, b.entries,
        "a fresh import cooks the same entries"
    );
    let again = cook(first.path(), &mut tiny_db(first.path()), &[]).unwrap();
    assert_eq!(a.entries, again.entries, "a cook from the DDC matches");
    assert_eq!(
        pack_bytes(&a.entries).unwrap(),
        pack_bytes(&b.entries).unwrap()
    );
    let (out_a, out_b) = (scratch(), scratch());
    for (out, cooked) in [(&out_a, &a), (&out_b, &b)] {
        write_package(
            out.path(),
            manifest(cooked),
            &cooked.entries,
            Layout::Packed,
        )
        .unwrap();
    }
    for file in ["package.ron", "base.cpak"] {
        assert_eq!(
            std::fs::read(out_a.path().join(file)).unwrap(),
            std::fs::read(out_b.path().join(file)).unwrap(),
            "{file}"
        );
    }
}

fn manifest(cooked: &concordia_package::Cooked) -> PackageManifest {
    PackageManifest {
        format: 1,
        game: cooked.game.clone(),
        version: "1.0.0".into(),
        engine_version: concordia_package::ENGINE_VERSION.into(),
        backend: "vulkan".into(),
        entry_scene: cooked.entry_scene.clone(),
        packs: Vec::new(),
    }
}

#[test]
fn pack_source_never_imports() {
    let out = scratch();
    let ids = {
        let dir = scratch();
        let ids = tiny(dir.path());
        let cooked = cook(dir.path(), &mut tiny_db(dir.path()), &[]).unwrap();
        write_package(
            out.path(),
            manifest(&cooked),
            &cooked.entries,
            Layout::Packed,
        )
        .unwrap();
        ids
        // The project, its sources and its DDC are deleted here.
    };
    let (_, set) = open_package(out.path()).unwrap();
    let mut source = PackSource::open(Box::new(set)).unwrap();
    let material = source.material(&reference(ids.material)).unwrap();
    assert!(!material.nodes.is_empty());
    let texture = source.texture(&reference(ids.texture)).unwrap();
    assert!(texture.width > 0);
    assert!(source.mesh(&"builtin:mesh/cube".parse().unwrap()).is_ok());
    assert_eq!(
        source.id_at(Path::new("textures/wall.png")),
        Some(ids.texture)
    );
    assert!(source.file("scenes/main.scene.ron").is_ok());
    // An asset the cook left out is an error that names it; nothing imports.
    let missing = source
        .load_artifact(&reference(ids.unused_texture))
        .unwrap_err();
    assert!(matches!(missing, AssetError::NotPacked(_)), "{missing}");
    assert!(
        missing
            .to_string()
            .contains(&ids.unused_texture.to_string()),
        "{missing}"
    );
    let err = source.texture(&reference(ids.unused_texture)).unwrap_err();
    assert!(err.contains(&ids.unused_texture.to_string()), "{err}");
    assert!(matches!(
        source.file("scenes/unused.scene.ron"),
        Err(AssetError::NotPacked(_))
    ));
    // The package folder is untouched: no DDC, no sidecars, nothing new.
    let mut listed: Vec<String> = std::fs::read_dir(out.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    listed.sort();
    assert_eq!(listed, ["base.cpak", "package.ron"]);
}

/// A shader-graph material: its forward shader is generated.
const DRIVEN: &str = r#"Material(
    nodes: { "base": Slab(()), "dust": Slab(()), "h": Horizontal(a: "base", b: "dust", mix: 0.5) },
    root: "h",
    shader: (
        nodes: { "n": (op: "noise.value", inputs: {"scale": Value(Float(2.0))}) },
        drives: { "dust.roughness": Link("n", "out"), "h.mix": Link("n", "out") },
    ),
)
"#;

/// The cook compiles every shader the game can ask for: the engine's fixed list, a shader-graph
/// material's generated shaders, that material on particles, and an effect's generated kernels.
/// A player's compiler over the pack then serves each one, with the project gone.
#[test]
fn cook_compiles_every_variant_the_game_uses() {
    const EFFECT: &str = include_str!("../../concordia-sparx/tests/fixtures/puff.vfx.ron");
    let target = Target::SpirV;
    let out = scratch();
    let dir = scratch();
    let root = dir.path();
    tiny(root);
    let mut toml = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    toml.push_str("\n[vfx]\n\n[render]\n");
    std::fs::write(root.join("concordia.toml"), toml).unwrap();
    std::fs::write(root.join("materials/driven.material.ron"), DRIVEN).unwrap();
    let mut db = app_db(root);
    let driven = db
        .import(Path::new("materials/driven.material.ron"))
        .unwrap()
        .id;
    std::fs::create_dir_all(root.join("vfx")).unwrap();
    let effect = EFFECT.replace("0193c1d4-0000-7000-8000-000000000001", &driven.to_string());
    std::fs::write(root.join("vfx/puff.vfx.ron"), effect).unwrap();
    let puff = db.import(Path::new("vfx/puff.vfx.ron")).unwrap().id;
    let doc = format!(
        "DataDoc(version: 1, type: \"Item\", fields: {{\"puff\": Str(\"asset:{puff}\")}})\n"
    );
    std::fs::write(root.join("data/byname.data.ron"), doc).unwrap();

    let shaders = ShaderContributor::new(
        target,
        root.join(".concordia/ddc"),
        concordia_runtime::effective_closure_budget(None),
        std::sync::Arc::new(concordia_testkit::shaders::shader_compiler()),
    );
    let cooked = cook(root, &mut db, &[&shaders]).unwrap();
    assert!(cooked.reach.assets.assets.contains_key(&puff), "the effect");
    let requests = shaders.requests(&cooked.reach, &mut db).unwrap();
    let roots = shaders.roots().unwrap();
    let keys: Vec<RequestKey> = requests.iter().map(|r| roots.key(r).unwrap()).collect();
    let generated = |root: &str| {
        keys.iter()
            .filter(|k| k.file.starts_with(root) || k.modules.iter().any(|m| m.starts_with(root)))
            .count()
    };
    assert!(generated("material-shaders:") >= 2, "the shader graph's");
    assert_eq!(generated("sparx-kernels:"), 2, "the emitter's two kernels");
    assert!(keys.iter().any(|k| k.entry == "sparx_sprite_fs"));

    write_package(
        out.path(),
        manifest(&cooked),
        &cooked.entries,
        Layout::Packed,
    )
    .unwrap();
    let (_, set) = open_package(out.path()).unwrap();
    let player = PrecompiledCompiler::new(roots, std::sync::Arc::new(set), "test");
    for (request, key) in requests.iter().zip(&keys) {
        player
            .compile(request)
            .unwrap_or_else(|e| panic!("{key}: {e}"));
    }
}
