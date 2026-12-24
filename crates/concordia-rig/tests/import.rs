//! `RigImporter`: `.rig.ron` → a validated rig artifact in the DDC (12.1).

mod support;

use std::path::Path;
use std::sync::Arc;

use concordia_assets::{
    Artifact, AssetDb, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer,
    SkinData, encode,
};
use concordia_core::id::DeterministicIdGen;
use concordia_rig::{Rig, RigImporter, read_rig};
use support::EXAMPLE;

/// Writes a skin artifact (`skin/0`) from a `*.bones.txt` file of bone names, one per line;
/// `*.clip.txt` writes the same bytes as a clip, which is no skeleton.
#[derive(Debug)]
struct BoneListImporter(AssetKind, &'static str, &'static [&'static str]);

impl Importer for BoneListImporter {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        self.1
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        self.2
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let names: Vec<String> = std::str::from_utf8(input.bytes)
            .expect("utf-8")
            .lines()
            .map(str::to_owned)
            .collect();
        let skin = SkinData {
            joints: Vec::new(),
            inverse_bind: Vec::new(),
            joint_names: names,
        };
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            "skin/0".into(),
            Artifact {
                kind: self.0,
                bytes: encode(&skin)?,
            },
        );
        Ok(output)
    }
}

fn project() -> (tempfile::TempDir, AssetDb) {
    let dir = tempfile::tempdir().unwrap();
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(7))).unwrap();
    db.register(Arc::new(RigImporter::default()));
    db.register(Arc::new(BoneListImporter(
        AssetKind::Skin,
        "bones",
        &["bones.txt"],
    )));
    db.register(Arc::new(BoneListImporter(
        AssetKind::Clip,
        "clipbones",
        &["clip.txt"],
    )));
    (dir, db)
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn rig_import_is_deterministic_and_cached() {
    let (dir, mut db) = project();
    write(dir.path(), "anim/rigs/biped.rig.ron", EXAMPLE);
    let first = db.import(Path::new("anim/rigs/biped.rig.ron")).unwrap();
    let again = db.import(Path::new("anim/rigs/biped.rig.ron")).unwrap();
    assert!(!first.cached && again.cached, "{first:?} {again:?}");
    assert_eq!(first.key, again.key);

    let r: AssetRef = format!("asset:{}", first.id).parse().unwrap();
    let loaded: Rig = db.load(&r, AssetKind::Rig).unwrap();
    assert_eq!(loaded, read_rig(EXAMPLE).unwrap());

    // Another project importing the same text gets the same key and the same rig.
    let (other_dir, mut other) = project();
    write(other_dir.path(), "elsewhere/biped.rig.ron", EXAMPLE);
    let elsewhere = other.import(Path::new("elsewhere/biped.rig.ron")).unwrap();
    assert_eq!(elsewhere.key, first.key);
    let r: AssetRef = format!("asset:{}", elsewhere.id).parse().unwrap();
    assert_eq!(other.load::<Rig>(&r, AssetKind::Rig).unwrap(), loaded);
}

#[test]
fn rig_import_fails_with_every_diagnostic() {
    let (dir, mut db) = project();
    let broken = EXAMPLE
        .replace("Param(\"ik_weight\")", "Param(\"ik_wieght\")")
        .replace(
            "forward: [\"leg_l\", \"head_look\"]",
            "forward: [\"leg_l\", \"leg_l\", \"head_look\"]",
        );
    write(dir.path(), "anim/rigs/broken.rig.ron", &broken);
    let AssetError::Import { reason, .. } = db
        .import(Path::new("anim/rigs/broken.rig.ron"))
        .unwrap_err()
    else {
        panic!("an import error");
    };
    assert!(reason.starts_with("2 problem(s)"), "{reason}");
    assert!(reason.contains("/units/leg_l/TwoBoneIk/weight"), "{reason}");
    assert!(reason.contains("/forward/1"), "{reason}");
}

#[test]
fn rig_import_checks_bones_against_an_imported_skeleton() {
    let (dir, mut db) = project();
    write(
        dir.path(),
        "anim/body.bones.txt",
        "root\nthigh_l\nshin_l\nfoot_l\nspine_2\nneck\nhead",
    );
    let skin = db.import(Path::new("anim/body.bones.txt")).unwrap();
    let skeleton = format!("asset:{}#skin/0", skin.id);
    let rig = EXAMPLE.replace(
        "asset:0193d1a0-0000-7000-8000-000000000001#skin/0",
        &skeleton,
    );
    write(dir.path(), "anim/rigs/biped.rig.ron", &rig);
    db.import(Path::new("anim/rigs/biped.rig.ron"))
        .expect("every bone exists");

    write(
        dir.path(),
        "anim/rigs/bad.rig.ron",
        &rig.replace("tip: \"foot_l\"", "tip: \"fot_l\""),
    );
    let AssetError::Import { reason, .. } =
        db.import(Path::new("anim/rigs/bad.rig.ron")).unwrap_err()
    else {
        panic!("an import error");
    };
    assert!(reason.contains("/units/leg_l/TwoBoneIk/tip"), "{reason}");
    assert!(reason.contains("did you mean `foot_l`?"), "{reason}");
}

#[test]
fn rig_import_refuses_a_skeleton_that_is_not_a_skin() {
    let (dir, mut db) = project();
    write(
        dir.path(),
        "anim/body.clip.txt",
        "root\nthigh_l\nshin_l\nfoot_l\nspine_2\nneck\nhead",
    );
    let clip = db.import(Path::new("anim/body.clip.txt")).unwrap();
    let rig = EXAMPLE.replace(
        "asset:0193d1a0-0000-7000-8000-000000000001#skin/0",
        &format!("asset:{}#skin/0", clip.id),
    );
    write(dir.path(), "anim/rigs/biped.rig.ron", &rig);
    let AssetError::Import { reason, .. } =
        db.import(Path::new("anim/rigs/biped.rig.ron")).unwrap_err()
    else {
        panic!("an import error");
    };
    assert!(reason.contains("is a Clip, not a skin"), "{reason}");
}

#[test]
fn rig_importer_claims_rig_ron_files_only() {
    let importer = RigImporter::default();
    assert_eq!(importer.name(), "rig");
    assert_eq!(importer.extensions(), &["rig.ron"]);
    assert_eq!(
        importer.version(),
        2,
        "2 since 12.11: the bound skeleton sub-artifact"
    );
}
