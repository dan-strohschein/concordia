//! Imports that read other assets (M11 11.11): an importer names the assets it depends on, the
//! import key covers them, the importer sees their artifacts, and a change to one re-imports the
//! assets using it. Companion files count as the asset's own source for `on_files_changed`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::Project;
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, encode,
};

/// `*.part.ron`: its text, plus a companion `<stem>.extra` that is part of its source.
struct Parts;

impl Importer for Parts {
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
    fn companions(&self, path: &Path) -> Vec<String> {
        let name = path.file_name().unwrap().to_str().unwrap();
        vec![name.replace(".part.ron", ".extra")]
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let extra = (input.read_relative)(&self.companions(input.path)[0]).unwrap_or_default();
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
