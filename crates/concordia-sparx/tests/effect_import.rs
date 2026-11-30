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
