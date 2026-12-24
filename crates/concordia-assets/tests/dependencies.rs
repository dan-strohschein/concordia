//! Imports that read other assets (M11 11.11): an importer names the assets it depends on, the
//! import key covers them, the importer sees their artifacts, and a change to one re-imports the
//! assets using it. Companion files count as the asset's own source for `on_files_changed`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::Project;
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, companion_path,
    encode,
};

/// `*.part.ron`: its text, plus a companion `<stem>.extra` that is part of its source.
struct Parts;

impl Importer for Parts {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "test-part"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["part.ron"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn companions(&self, path: &Path, _bytes: &[u8]) -> Vec<String> {
        let name = path.file_name().unwrap().to_str().unwrap();
        vec![name.replace(".part.ron", ".extra")]
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let extra =
            (input.read_relative)(&self.companions(input.path, input.bytes)[0]).unwrap_or_default();
        let text = format!(
            "{}+{}",
            String::from_utf8_lossy(input.bytes).trim(),
            String::from_utf8_lossy(&extra).trim()
        );
        if text.contains("broken") {
            return Err(AssetError::Import {
                path: input.path.to_path_buf(),
                reason: "broken part".into(),
            });
        }
        output(&text)
    }
}

/// `*.whole.ron`: one `asset:<id>` reference per line, joined with the parts' texts.
struct Wholes;

impl Importer for Wholes {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "test-whole"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["whole.ron"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn dependencies(&self, _path: &Path, bytes: &[u8]) -> Vec<AssetRef> {
        String::from_utf8_lossy(bytes)
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let mut texts = Vec::new();
        for reference in self.dependencies(input.path, input.bytes) {
            let part = input
                .dependencies
                .get(&reference)
                .ok_or_else(|| AssetError::Import {
                    path: input.path.to_path_buf(),
                    reason: format!("{reference} is not imported"),
                })?;
            texts.push(concordia_assets::decode::<String>(&part.bytes)?);
        }
        output(&texts.join(","))
    }
}

/// `*.named.ron`: its text with its own stem and asset id, so its output depends on its identity.
struct Named;

impl Importer for Named {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "test-named"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["named.ron"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn keys_on_identity(&self) -> bool {
        true
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let stem = input.path.file_name().unwrap().to_string_lossy();
        output(&format!(
            "{}@{stem}#{}",
            String::from_utf8_lossy(input.bytes).trim(),
            input.sub_ids.parent()
        ))
    }
}

fn output(text: &str) -> Result<ImportOutput, AssetError> {
    let mut out = ImportOutput::default();
    out.artifacts.insert(
        String::new(),
        Artifact {
            kind: AssetKind::Prefab,
            bytes: encode(&text.to_owned())?,
        },
    );
    Ok(out)
}

fn project() -> Project {
    let mut p = Project::new();
    p.db.register(Arc::new(Parts));
    p.db.register(Arc::new(Wholes));
    p.db.register(Arc::new(Named));
    p
}

fn write(p: &Project, rel: &str, text: &str) -> PathBuf {
    let path = p.path(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn text(p: &mut Project, id: concordia_core::id::AssetId) -> String {
    let r = AssetRef::Asset { id, sub: None };
    p.db.load(&r, AssetKind::Prefab).unwrap()
}

/// A part `a`, and a whole using it.
fn part_and_whole(p: &mut Project) -> (concordia_core::id::AssetId, concordia_core::id::AssetId) {
    write(p, "parts/a.part.ron", "alpha");
    write(p, "parts/a.extra", "one");
    let part = p.db.import(Path::new("parts/a.part.ron")).unwrap().id;
    write(p, "w.whole.ron", &format!("asset:{part}\n"));
    let whole = p.db.import(Path::new("w.whole.ron")).unwrap().id;
    (part, whole)
}

#[test]
fn importers_see_their_dependencies_artifacts() {
    let mut p = project();
    let (_, whole) = part_and_whole(&mut p);
    assert_eq!(text(&mut p, whole), "alpha+one");
}

#[test]
fn a_dependency_is_part_of_the_import_key() {
    let mut p = project();
    let (_, _) = part_and_whole(&mut p);
    let before = p.db.import(Path::new("w.whole.ron")).unwrap();
    assert!(before.cached);
    write(&p, "parts/a.extra", "two");
    // The whole's own text is unchanged, but what it reads isn't: a new key, imported afresh.
    let after = p.db.import(Path::new("w.whole.ron")).unwrap();
    assert_ne!(before.key, after.key);
    assert!(!after.cached);
    assert_eq!(text(&mut p, after.id), "alpha+two");
}

#[test]
fn editing_a_companion_reimports_its_asset_and_the_assets_using_it() {
    let mut p = project();
    let (part, whole) = part_and_whole(&mut p);
    let generations = (p.db.generation(part), p.db.generation(whole));
    let extra = write(&p, "parts/a.extra", "three");
    let reloaded = p.db.on_files_changed(&[extra]);
    assert_eq!(
        reloaded,
        vec![part, whole],
        "the part, then the whole using it"
    );
    assert_eq!(p.db.generation(part), generations.0 + 1);
    assert_eq!(p.db.generation(whole), generations.1 + 1);
    assert_eq!(text(&mut p, whole), "alpha+three");
}

#[test]
fn editing_a_dependency_source_reimports_the_assets_using_it() {
    let mut p = project();
    let (part, whole) = part_and_whole(&mut p);
    let source = write(&p, "parts/a.part.ron", "beta");
    assert_eq!(p.db.on_files_changed(&[source]), vec![part, whole]);
    assert_eq!(text(&mut p, whole), "beta+one");
}

#[test]
fn a_failed_dependency_keeps_the_last_good_artifacts_and_counts_as_a_revision() {
    let mut p = project();
    let (part, whole) = part_and_whole(&mut p);
    let revision = p.db.revision();
    let source = write(&p, "parts/a.part.ron", "broken");
    let reloaded = p.db.on_files_changed(&[source]);
    assert!(reloaded.is_empty(), "{reloaded:?}");
    assert!(
        p.db.revision() > revision,
        "an attempted re-import is a revision"
    );
    assert_eq!(text(&mut p, whole), "alpha+one", "the last good whole");
    let key = p.db.source_key(whole).unwrap();
    write(&p, "parts/a.part.ron", "alpha");
    assert_ne!(
        p.db.source_key(whole).unwrap(),
        key,
        "the source key follows the files"
    );
    assert_eq!(
        p.db.on_files_changed(&[p.path("parts/a.part.ron")]),
        vec![part, whole]
    );
}

/// M21 21.1: companion names resolve beside their source, `..` within the project.
#[test]
fn companion_paths_resolve_beside_the_source() {
    let at = |source: &str, name: &str| companion_path(Path::new(source), name);
    assert_eq!(at("m/x.gltf", "x.bin").unwrap(), PathBuf::from("m/x.bin"));
    assert_eq!(
        at("m/x.gltf", "./sub/../t.png").unwrap(),
        PathBuf::from("m/t.png")
    );
    assert_eq!(
        at("a/m/x.gltf", "../../t.png").unwrap(),
        PathBuf::from("t.png")
    );
    assert_eq!(at("x.gltf", "x.bin").unwrap(), PathBuf::from("x.bin"));
    assert_eq!(
        p_db_companions(),
        vec!["a.extra".to_owned()],
        "the database asks the file's importer"
    );
}

/// The database's `companions` for a part (and none for a file no importer claims).
fn p_db_companions() -> Vec<String> {
    let p = project();
    assert!(p.db.companions(Path::new("x.unknown"), b"").is_empty());
    p.db.companions(Path::new("parts/a.part.ron"), b"alpha")
}

/// Absolute names, names climbing out of the project and names that are no file are refused.
#[test]
fn companion_paths_outside_the_project_are_refused() {
    for (source, name) in [
        ("m/x.gltf", "../../t.png"),
        ("x.gltf", "../t.png"),
        ("m/x.gltf", "/etc/passwd"),
        ("m/x.gltf", ""),
        ("m/x.gltf", "."),
        ("m/x.gltf", "sub/.."),
    ] {
        let err = companion_path(Path::new(source), name).unwrap_err();
        assert!(
            matches!(&err, AssetError::Escapes { name: n, .. } if n == name),
            "{source} {name:?}: {err}"
        );
        assert!(err.to_string().contains(source), "{err}");
    }
    assert!(
        matches!(
            companion_path(Path::new("../x.gltf"), "t.png"),
            Err(AssetError::Path(_))
        ),
        "the source itself must be project-relative"
    );
}

/// A companion climbing out of the project fails the import with that error, not an io error.
#[test]
fn an_escaping_companion_fails_the_import_by_name() {
    let mut p = Project::new();
    p.db.register(Arc::new(Climber));
    write(&p, "c.climb.ron", "x");
    let err = p.db.import(Path::new("c.climb.ron")).unwrap_err();
    assert!(matches!(err, AssetError::Escapes { .. }), "{err}");
}

/// `*.climb.ron`: names a companion above the project root.
struct Climber;

impl Importer for Climber {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "test-climb"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["climb.ron"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn companions(&self, _path: &Path, _bytes: &[u8]) -> Vec<String> {
        vec!["../secret".into()]
    }
    fn import(&self, _input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        output("climbed")
    }
}

/// Identical files share an import (the key is their bytes) unless the importer's output depends
/// on the file's identity: then each keys on its path and id and gets its own output (M21 21.5b:
/// the second of two identical clips played the first's).
#[test]
fn identical_files_share_an_import_unless_it_depends_on_their_identity() {
    let mut p = project();
    write(&p, "x/a.part.ron", "same");
    write(&p, "y/a.part.ron", "same");
    let (px, py) = (
        p.db.import(Path::new("x/a.part.ron")).unwrap().id,
        p.db.import(Path::new("y/a.part.ron")).unwrap().id,
    );
    assert_eq!(
        p.db.source_key(px).unwrap(),
        p.db.source_key(py).unwrap(),
        "identity-free output is shared"
    );

    write(&p, "x/walk.named.ron", "same");
    write(&p, "y/run.named.ron", "same");
    let (nx, ny) = (
        p.db.import(Path::new("x/walk.named.ron")).unwrap().id,
        p.db.import(Path::new("y/run.named.ron")).unwrap().id,
    );
    assert_ne!(p.db.source_key(nx).unwrap(), p.db.source_key(ny).unwrap());
    assert_eq!(text(&mut p, nx), format!("same@walk.named.ron#{nx}"));
    assert_eq!(text(&mut p, ny), format!("same@run.named.ron#{ny}"));
}
