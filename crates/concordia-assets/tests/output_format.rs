//! Import keys follow the output format, and a cached artifact that no longer decodes is imported
//! again (M21 21.110, ADR-0545).

mod common;

use std::sync::Arc;

use common::Project;
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ClipData, ImportInput, ImportOutput, Importer,
    TypeInfo, encode,
};
use concordia_reflect::{Reflect, layout_fingerprint};

mod before {
    /// An output type as one build lays it out.
    #[derive(
        Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
    )]
    pub struct Output {
        /// A value.
        pub a: f32,
    }
}

mod after {
    /// The same type with a field added (as #623's clips and 21.100's materials changed).
    #[derive(
        Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
    )]
    pub struct Output {
        /// A value.
        pub a: f32,
        /// A new value.
        pub b: u32,
    }
}

/// The same type, its docs and field order kept, a doc comment changed.
mod redocumented {
    /// An output type, described differently.
    #[derive(
        Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
    )]
    pub struct Output {
        /// The value, renamed in prose only.
        pub a: f32,
    }
}

/// A clip-writing importer whose name and version never change; `types` is what it declares and
/// `garbage` writes bytes no `ClipData` decodes (an artifact from an older layout).
struct Writer {
    types: fn() -> Vec<&'static TypeInfo>,
    garbage: bool,
}

impl Importer for Writer {
    fn output_types(&self) -> Vec<&'static TypeInfo> {
        (self.types)()
    }
    fn name(&self) -> &'static str {
        "writer"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["wr"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn import(&self, _input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let clip = ClipData {
            name: "clip".into(),
            duration: 1.0,
            frame_rate: None,
            channels: Vec::new(),
            events: Vec::new(),
            properties: Vec::new(),
        };
        let bytes = match self.garbage {
            true => vec![0xff; 3],
            false => encode(&clip)?,
        };
        let mut out = ImportOutput::default();
        out.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::Clip,
                bytes,
            },
        );
        Ok(out)
    }
}

fn before_types() -> Vec<&'static TypeInfo> {
    vec![before::Output::type_info()]
}

fn after_types() -> Vec<&'static TypeInfo> {
    vec![after::Output::type_info()]
}

fn import_with(project: &mut Project, writer: Writer) -> concordia_assets::ImportReport {
    project.db.unregister("writer");
    project.db.register(Arc::new(writer));
    project.db.import("a.wr".as_ref()).unwrap()
}

#[test]
fn changing_an_output_types_layout_changes_the_import_key() {
    assert_ne!(
        layout_fingerprint(&before_types()),
        layout_fingerprint(&after_types()),
        "a field added"
    );
    assert_eq!(
        layout_fingerprint(&before_types()),
        layout_fingerprint(&[redocumented::Output::type_info()]),
        "docs aren't layout"
    );
    let mut project = Project::new();
    std::fs::write(project.path("a.wr"), b"source").unwrap();
    let writer = |types| Writer {
        types,
        garbage: false,
    };
    let first = import_with(&mut project, writer(before_types));
    let again = import_with(&mut project, writer(before_types));
    assert!(again.cached, "the same format is a cache hit");
    let changed = import_with(&mut project, writer(after_types));
    assert_ne!(first.key, changed.key, "the format is part of the key");
    assert!(
        !changed.cached,
        "a changed format re-imports with no version bump"
    );
}

#[test]
fn a_cached_artifact_that_no_longer_decodes_is_imported_again() {
    let mut project = Project::new();
    std::fs::write(project.path("a.wr"), b"source").unwrap();
    let stale = import_with(
        &mut project,
        Writer {
            types: before_types,
            garbage: true,
        },
    );
    // A build whose format the key didn't cover: same key, so the stale artifact is a hit.
    let fresh = Writer {
        types: before_types,
        garbage: false,
    };
    project.db.unregister("writer");
    project.db.register(Arc::new(fresh));
    let reference = AssetRef::Asset {
        id: stale.id,
        sub: None,
    };
    let clip: ClipData = project
        .db
        .load(&reference, AssetKind::Clip)
        .expect("re-imported once and decoded");
    assert_eq!(clip.name, "clip");
    let report = project.db.import("a.wr".as_ref()).unwrap();
    assert_eq!(report.key, stale.key, "the key didn't change");
    assert!(report.cached, "the fresh artifact replaced the stale one");
}
