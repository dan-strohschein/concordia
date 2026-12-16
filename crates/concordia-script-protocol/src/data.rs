//! Typed data documents (`.data.ron`, M5 5.6; shared with scripts in M21 21.34): imported
//! script-class resources (balance tables, level data, item lists). Unreal's data assets
//! (`UPrimaryDataAsset`, `UDataTable` rows) and Godot's custom `Resource`s; a script reads one
//! through `WorldQuery::data`, answered by the assets module.

use std::collections::BTreeMap;

use base64::Engine as _;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The only data document version this engine reads and writes.
pub const DATA_DOC_VERSION: u32 = 1;

/// The reserved JSON key holding a nested object's class in [`DataDoc::to_json`] (M21 21.36),
/// as Unreal keeps an instanced sub-object's class: `{"$class": "Projectile", "speed": 4.0}`.
pub const CLASS_KEY: &str = "$class";

/// A typed data document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct DataDoc {
    /// Format version (1).
    pub version: u32,
    /// The document's type (e.g. the source's script class).
    pub r#type: String,
    /// What it was imported from (an interchange source id such as `godot:res://items/sword.tres`),
    /// so scripts can load it by its source path; none for documents written by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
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
        if let Some(source) = &self.source {
            check_type("source", source)?;
        }
        check_fields("fields", &self.fields)
    }

    /// Its fields as JSON (objects as their fields plus their class under [`CLASS_KEY`], bytes
    /// as their base64 text, files as their paths), for [`DataDoc::decode`]. An object field named
    /// [`CLASS_KEY`] is refused by [`DataDoc::validate`], so the key is never ambiguous.
    pub fn to_json(&self) -> serde_json::Value {
        json_fields(&self.fields)
    }

    /// Its fields as a typed value (Unreal's `UPrimaryDataAsset` subclass, Godot's custom
    /// `Resource` class): a `Deserialize` struct with the fields it needs.
    pub fn decode<T: serde::de::DeserializeOwned>(&self) -> Result<T, DataDocError> {
        serde_json::from_value(self.to_json()).map_err(|e| {
            DataDocError::Read(format!(
                "{} as {}: {e}",
                self.r#type,
                std::any::type_name::<T>()
            ))
        })
    }
}

impl DataValue {
    /// The value as JSON (see [`DataDoc::to_json`]).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value as J;
        match self {
            Self::Nil => J::Null,
            Self::Bool(b) => J::Bool(*b),
            Self::Int(i) => J::from(*i),
            Self::Float(f) => serde_json::Number::from_f64(*f).map_or(J::Null, J::Number),
            Self::Text(s) | Self::Bytes(s) | Self::File(s) => J::String(s.clone()),
            Self::List(items) => J::Array(items.iter().map(Self::to_json).collect()),
            Self::Map(map) => json_fields(map),
            Self::Object(o) => {
                let mut object = json_fields(&o.fields);
                if let J::Object(map) = &mut object {
                    map.insert(CLASS_KEY.to_owned(), J::String(o.r#type.clone()));
                }
                object
            }
        }
    }
}

fn json_fields(fields: &BTreeMap<String, DataValue>) -> serde_json::Value {
    serde_json::Value::Object(
        fields
            .iter()
            .map(|(k, v)| (k.clone(), v.to_json()))
            .collect(),
    )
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
        DataValue::Object(o) if o.fields.contains_key(CLASS_KEY) => Err(field(
            &format!("{at}/fields/{CLASS_KEY}"),
            format!("{CLASS_KEY} is reserved for the object's class"),
        )),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(inner: BTreeMap<String, DataValue>) -> DataDoc {
        DataDoc {
            version: DATA_DOC_VERSION,
            r#type: "Skill".into(),
            source: None,
            fields: [(
                "delivery".to_owned(),
                DataValue::Object(DataObject {
                    r#type: "Projectile".into(),
                    fields: inner,
                }),
            )]
            .into(),
        }
    }

    #[test]
    fn nested_objects_keep_their_class_in_json() {
        let d = doc([("speed".to_owned(), DataValue::Float(4.0))].into());
        assert_eq!(
            d.to_json(),
            serde_json::json!({"delivery": {"$class": "Projectile", "speed": 4.0}})
        );
        assert!(
            d.to_json().get(CLASS_KEY).is_none(),
            "the document's own type is `type`"
        );
    }

    #[test]
    fn an_object_field_may_not_take_the_class_key() {
        let d = doc([(CLASS_KEY.to_owned(), DataValue::Text("x".into()))].into());
        let e = d.validate().unwrap_err().to_string();
        assert!(e.contains("reserved"), "{e}");
    }
}
