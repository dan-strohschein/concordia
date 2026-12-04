//! `.data.ron`: typed data documents (imported script-class resources: balance tables, level
//! data, item lists), read and written canonically.

use std::collections::BTreeMap;

use base64::Engine as _;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The only data document version this engine reads and writes.
pub const DATA_DOC_VERSION: u32 = 1;

/// A typed data document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct DataDoc {
    /// Format version (1).
    pub version: u32,
    /// The document's type (e.g. the source's script class).
    pub r#type: String,
    /// Fields by name.
    #[serde(default)]
    pub fields: BTreeMap<String, DataValue>,
}

/// A field value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum DataValue {
    /// No value.
    Nil,
    /// A bool.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A finite number.
    Float(f64),
    /// Text.
    Text(String),
    /// Bytes as standard base64 (grids stay compact and exact).
    Bytes(String),
    /// A list.
    List(Vec<DataValue>),
    /// A map with text keys.
    Map(BTreeMap<String, DataValue>),
    /// A nested typed object.
    Object(DataObject),
    /// A project file, by its project-relative path.
    File(String),
}

/// A nested typed object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct DataObject {
    /// Its type.
    pub r#type: String,
    /// Its fields.
    #[serde(default)]
    pub fields: BTreeMap<String, DataValue>,
}

/// Why a data document is invalid.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DataDocError {
    /// The text is not a data document.
    #[error("data document: {0}")]
    Read(String),
    /// A field breaks a rule.
    #[error("data document: {at}: {reason}")]
    Field {
        /// The field path (`fields/<name>/...`).
        at: String,
        /// What is wrong.
        reason: String,
    },
}

impl DataDoc {
    /// Checks the version, type names, numbers and base64.
    pub fn validate(&self) -> Result<(), DataDocError> {
        if self.version != DATA_DOC_VERSION {
            return Err(field(
                "version",
                format!("{} is not {DATA_DOC_VERSION}", self.version),
            ));
        }
        check_type("type", &self.r#type)?;
        check_fields("fields", &self.fields)
    }
}

fn field(at: &str, reason: String) -> DataDocError {
    DataDocError::Field {
        at: at.to_owned(),
        reason,
    }
}

fn check_type(at: &str, name: &str) -> Result<(), DataDocError> {
    match name.trim().is_empty() {
        true => Err(field(at, "a type needs a name".into())),
        false => Ok(()),
    }
}

fn check_fields(at: &str, fields: &BTreeMap<String, DataValue>) -> Result<(), DataDocError> {
    fields
        .iter()
        .try_for_each(|(k, v)| check_value(&format!("{at}/{k}"), v))
}

fn check_value(at: &str, value: &DataValue) -> Result<(), DataDocError> {
    match value {
        DataValue::Float(f) if !f.is_finite() => Err(field(at, format!("{f} is not finite"))),
        DataValue::Bytes(b) => base64::engine::general_purpose::STANDARD
            .decode(b)
            .map(|_| ())
            .map_err(|e| field(at, format!("not standard base64: {e}"))),
        DataValue::List(items) => items
            .iter()
            .enumerate()
            .try_for_each(|(i, v)| check_value(&format!("{at}/{i}"), v)),
        DataValue::Map(map) => check_fields(at, map),
        DataValue::Object(o) => {
            check_type(&format!("{at}/type"), &o.r#type)?;
            check_fields(&format!("{at}/fields"), &o.fields)
        }
        DataValue::File(path) if path.trim().is_empty() => {
            Err(field(at, "a file reference needs a path".into()))
        }
        _ => Ok(()),
    }
}

/// Reads and validates `.data.ron` text.
pub fn read_data_doc(text: &str) -> Result<DataDoc, DataDocError> {
    let doc = concordia_scene::read_document::<DataDoc>(text)
        .map_err(|e| DataDocError::Read(e.to_string()))?;
    doc.validate()?;
    Ok(doc)
}

/// Writes a data document as canonical `.data.ron` text.
pub fn write_data_doc(doc: &DataDoc) -> Result<String, DataDocError> {
    doc.validate()?;
    concordia_scene::write_document(doc).map_err(|e| DataDocError::Read(e.to_string()))
}
