//! `EffectImporter`: `.vfx.ron` → a validated effect artifact in the DDC (M11 11.1b).

use std::path::Path;
use std::sync::Arc;

use concordia_assets::{AssetDb, AssetError, AssetKind, AssetRef};
use concordia_core::id::DeterministicIdGen;
use concordia_sparx::effect_import::EffectImporter;
use concordia_sparx::module::{ModuleDescriptor, read_module};
use concordia_sparx::validate::read_effect_with;
use concordia_sparx::{Effect, read_effect};

const SPARKS: &str = include_str!("fixtures/sparks.vfx.ron");

/// The two asset modules `sparks.vfx.ron` uses.
fn assets(reference: &str) -> Result<Option<ModuleDescriptor>, String> {
    let text = match reference {
        "asset:0193c1d2-0000-7000-8000-0000000000a1" => {
            r#"ModuleDescriptor(doc: "Shimmers a particle by its heat.", stages: [Update],
                reads: { "heat": F32 }, writes: { "heat": F32 },
                params: {
                    "octaves": (ty: U32, default: U32(2), range: Some((min: 1.0, max: 8.0)), doc: "Noise octaves."),
                    "tint": (ty: Float4, default: Float4((1.0, 1.0, 1.0, 1.0)), doc: "A tint."),
                })"#
        }
        "asset:0193c1d2-0000-7000-8000-0000000000a2" => {
            r#"ModuleDescriptor(doc: "Gives each new particle heat.", stages: [Spawn], writes: { "heat": F32 })"#
        }
        _ => return Ok(None),
    };
    read_module(text).map(Some).map_err(|e| format!("{e:?}"))
}

fn project() -> (tempfile::TempDir, AssetDb) {
    let dir = tempfile::tempdir().unwrap();
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(7))).unwrap();
    db.register(Arc::new(EffectImporter::new(Arc::new(assets))));
    (dir, db)
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn effect_import_is_deterministic_and_cached() {
    let (dir, mut db) = project();
    write(dir.path(), "fx/sparks.vfx.ron", SPARKS);
    let first = db.import(Path::new("fx/sparks.vfx.ron")).unwrap();
    let again = db.import(Path::new("fx/sparks.vfx.ron")).unwrap();
    assert!(!first.cached && again.cached, "{first:?} {again:?}");
    assert_eq!(first.key, again.key);

    let r: AssetRef = format!("asset:{}", first.id).parse().unwrap();
    let loaded: Effect = db.load(&r, AssetKind::VfxEffect).unwrap();
    assert_eq!(loaded, read_effect_with(SPARKS, &assets).unwrap());

    // Another project importing the same text gets the same key and the same effect.
    let (other_dir, mut other) = project();
    write(other_dir.path(), "elsewhere/sparks.vfx.ron", SPARKS);
    let elsewhere = other.import(Path::new("elsewhere/sparks.vfx.ron")).unwrap();
    assert_eq!(elsewhere.key, first.key);
    let r: AssetRef = format!("asset:{}", elsewhere.id).parse().unwrap();
    assert_eq!(
        other.load::<Effect>(&r, AssetKind::VfxEffect).unwrap(),
        loaded
    );
}

#[test]
fn effect_import_fails_with_every_diagnostic() {
    let (dir, mut db) = project();
    // Structurally valid, but not against its modules: the default importer resolves no assets.
    let embers = include_str!("fixtures/embers.vfx.ron");
    assert!(read_effect(embers).is_ok());
    write(dir.path(), "fx/embers.vfx.ron", embers);
    let err = db.import(Path::new("fx/embers.vfx.ron")).unwrap_err();
    let AssetError::Import { path, reason } = err else {
        panic!("{err:?}");
    };
    assert_eq!(path, Path::new("fx/embers.vfx.ron"));
    assert!(
        !reason.contains("/emitters/embers/update_stack/1/module"),
        "curl_noise_force is built in: {reason}"
    );
    for at in [
        "/emitters/embers/spawn_stack/1/args/min",
        "/emitters/embers/update_stack/3/module",
    ] {
        assert!(reason.contains(at), "{at} missing from {reason}");
    }

    let dir = tempfile::tempdir().unwrap();
    let mut plain = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(9))).unwrap();
    plain.register(Arc::new(EffectImporter::default()));
    write(dir.path(), "fx/sparks.vfx.ron", SPARKS);
    // Without an asset resolver, its asset modules don't resolve.
    let err = plain.import(Path::new("fx/sparks.vfx.ron")).unwrap_err();
    assert!(err.to_string().contains("no module asset"), "{err}");
}

/// A project module scaling velocity by `strength`, at `assets/vfx/modules/wobble.*`.
const WOBBLE_DESCRIPTOR: &str = r#"ModuleDescriptor(doc: "Scales velocity.", stages: [Update],
    reads: { "velocity": Float3 }, writes: { "velocity": Float3 },
    params: { "strength": (ty: F32, default: F32(1.0), doc: "A factor.") })"#;

const WOBBLE_SOURCE: &str = "void wobble(in WobbleReads r, inout WobbleWrites w, WobbleParams p, SparxCtx ctx)\n{\n    w.velocity = r.velocity * p.strength;\n}\n";

/// An effect whose one emitter runs `module` in its Update stack.
fn effect_using(module: &str) -> String {
    format!(
        r#"Effect(version: 1, emitters: {{ "e": Emitter(capacity: 16,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)), spawn: [Rate(per_second: Lit(F32(10.0)))],
            update_stack: [(module: "{module}", args: {{ "strength": Lit(F32(0.5)) }})], renderers: []) }})"#
    )
}

#[test]
fn editing_a_module_asset_reimports_the_effects_using_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(11))).unwrap();
    for importer in concordia_sparx::engine::importers() {
        db.register(importer);
    }
    write(
        dir.path(),
        "assets/vfx/modules/wobble.vfxmod.ron",
        WOBBLE_DESCRIPTOR,
    );
    write(dir.path(), "assets/vfx/modules/wobble.slang", WOBBLE_SOURCE);
    let module = db
        .import(Path::new("assets/vfx/modules/wobble.vfxmod.ron"))
        .unwrap()
        .id;
    write(
        dir.path(),
        "assets/vfx/w.vfx.ron",
        &effect_using(&format!("asset:{module}")),
    );
    // The default importers resolve the project module from its imported artifact.
    let effect = db.import(Path::new("assets/vfx/w.vfx.ron")).unwrap();
    let generation = db.generation(effect.id);

    // Only the module's `.slang` changes: the module and the effect using it re-import.
    let slang = dir.path().join("assets/vfx/modules/wobble.slang");
    std::fs::write(
        &slang,
        WOBBLE_SOURCE.replace("* p.strength", "* p.strength * 2.0"),
    )
    .unwrap();
    assert_eq!(db.on_files_changed(&[slang]), vec![module, effect.id]);
    assert_eq!(db.generation(effect.id), generation + 1);

    // A descriptor change the effect no longer fits: the effect's re-import fails naming the
    // argument, and the last good effect stays loadable.
    let descriptor = dir.path().join("assets/vfx/modules/wobble.vfxmod.ron");
    std::fs::write(&descriptor, WOBBLE_DESCRIPTOR.replace("strength", "gain")).unwrap();
    std::fs::write(
        dir.path().join("assets/vfx/modules/wobble.slang"),
        WOBBLE_SOURCE.replace("strength", "gain"),
    )
    .unwrap();
    assert_eq!(db.on_files_changed(&[descriptor]), vec![module]);
    let err = db.import(Path::new("assets/vfx/w.vfx.ron")).unwrap_err();
    assert!(err.to_string().contains("args/strength"), "{err}");
    let r: AssetRef = format!("asset:{}", effect.id).parse().unwrap();
    assert!(db.load::<Effect>(&r, AssetKind::VfxEffect).is_ok());
}

/// The importer's version is part of the DDC key. It became 2 when sprites' `cast_shadows` joined
/// the postcard artifact (M10 10.3b), 3 when emitters' `delay` did (M21 21.22) and 4 when the
/// rate's `jitter` did (M21 21.94), so an artifact of the old layout is imported again rather
/// than decoded short.
#[test]
fn effect_importer_version_follows_the_artifact_layout() {
    use concordia_assets::Importer;
    assert_eq!(EffectImporter::default().version(), 4);
}
