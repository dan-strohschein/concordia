//! Reading and writing documents: JSON on the wire, canonical RON in projects. The major
//! version is checked first; a newer minor's unknown fields load as `Info` report entries.

use concordia_reflect::{Reflect, ReflectError, validate_json, validate_json_all};
use serde_json::Value;

use crate::error::IxError;
use crate::model::IxDocument;
use crate::report::{ReportCategory, ReportEntry, Severity, SourceRef};
use crate::version::{CURRENT_VERSION, SchemaVersion};

/// A document as loaded, with entries about what was skipped.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The document (its report holds `entries` too).
    pub document: IxDocument,
    /// Its version.
    pub version: SchemaVersion,
    /// `Info` entries for unknown fields of a newer minor version.
    pub entries: Vec<ReportEntry>,
}

/// Reads a JSON document.
pub fn from_json(text: &str) -> Result<Loaded, IxError> {
    let value: Value = serde_json::from_str(text).map_err(|e| IxError::Parse(e.to_string()))?;
    from_value(value)
}

/// Reads a RON document.
pub fn from_ron(text: &str) -> Result<Loaded, IxError> {
    let value = concordia_scene::document_json::<IxDocument>(text)
        .map_err(|e| IxError::Parse(e.to_string()))?;
    from_value(value)
}

/// Writes a document as pretty JSON.
pub fn to_json(doc: &IxDocument) -> Result<String, IxError> {
    serde_json::to_string_pretty(doc).map_err(|e| IxError::Write(e.to_string()))
}

/// Writes a document as canonical RON.
pub fn to_ron(doc: &IxDocument) -> Result<String, IxError> {
    concordia_scene::write_document(doc).map_err(|e| IxError::Write(e.to_string()))
}

/// Checks the version, sets aside a newer minor's unknown fields, then reads the document.
fn from_value(mut value: Value) -> Result<Loaded, IxError> {
    let version = version_of(&value)?;
    let entries = match version.is_newer_minor() {
        true => strip_unknown_fields(&mut value, version),
        false => Vec::new(),
    };
    validate_json(&value, IxDocument::type_info()).map_err(|e| IxError::Invalid {
        at: e.path(),
        problem: e.problem(),
    })?;
    let mut document: IxDocument =
        serde_json::from_value(value).map_err(|e| IxError::Parse(e.to_string()))?;
    check_ids(&document)?;
    document.report.entries.extend(entries.iter().cloned());
    Ok(Loaded {
        document,
        version,
        entries,
    })
}

fn version_of(value: &Value) -> Result<SchemaVersion, IxError> {
    let text = value
        .get("schema_version")
        .and_then(Value::as_str)
        .ok_or_else(|| IxError::Invalid {
            at: "/schema_version".into(),
            problem: "missing; it is a string like \"1.0\"".into(),
        })?;
    SchemaVersion::parse(text)?.check_supported()
}

/// Removes every field the schema doesn't know, one `Info` entry each, sorted by pointer.
fn strip_unknown_fields(value: &mut Value, version: SchemaVersion) -> Vec<ReportEntry> {
    let unknown: Vec<(String, String)> = validate_json_all(value, IxDocument::type_info())
        .into_iter()
        .filter_map(|e| match e {
            ReflectError::UnknownField { pointer, field, .. } => Some((pointer, field)),
            _ => None,
        })
        .collect();
    let mut entries: Vec<ReportEntry> = unknown
        .into_iter()
        .filter_map(|(pointer, field)| {
            let removed = value
                .pointer_mut(&pointer)
                .and_then(Value::as_object_mut)
                .and_then(|object| object.remove(&field))?;
            Some(unknown_field_entry(&pointer, &field, &removed, version))
        })
        .collect();
    entries.sort_by(|a, b| a.source_ref.property_path.cmp(&b.source_ref.property_path));
    entries
}

fn unknown_field_entry(
    pointer: &str,
    field: &str,
    removed: &Value,
    version: SchemaVersion,
) -> ReportEntry {
    let escaped = field.replace('~', "~0").replace('/', "~1");
    let at = format!("{pointer}/{escaped}");
    ReportEntry::new(
        Severity::Info,
        ReportCategory::Document,
        SourceRef {
            file: String::new(),
            object: String::new(),
            property_path: at,
        },
        "unknown_field",
        format!(
            "field `{field}` is from interchange {}.{}, newer than this engine's {CURRENT_VERSION}; \
             it was ignored (value: {removed})",
            version.major, version.minor
        ),
    )
}

/// Every source id must be usable.
fn check_ids(doc: &IxDocument) -> Result<(), IxError> {
    let nodes = doc.scenes.iter().flat_map(|s| &s.nodes).chain(
        doc.prefabs
            .iter()
            .flat_map(|p| p.nodes.iter().chain(&p.added_nodes)),
    );
    let ids = doc
        .assets
        .iter()
        .map(|a| &a.id)
        .chain(doc.textures.iter().map(|t| &t.id))
        .chain(doc.materials.iter().map(|m| &m.id))
        .chain(doc.scenes.iter().map(|s| &s.id))
        .chain(doc.prefabs.iter().map(|p| &p.id))
        .chain(nodes.map(|n| &n.id));
    for id in ids {
        if let Some(problem) = id.problem() {
            return Err(IxError::Invalid {
                at: format!("id {id:?}"),
                problem: format!("a source id {problem}"),
            });
        }
    }
    Ok(())
}
