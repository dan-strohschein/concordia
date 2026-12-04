//! Typed data documents (since 1.3): resources whose type is a script class, with every field.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// A typed data document (a balance table, level data, an item list).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxDataDoc {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (also the file name).
    pub name: String,
    /// The type's name (e.g. a script class).
    pub type_name: String,
    /// Fields by name.
    #[serde(default)]
    pub fields: BTreeMap<String, IxDataValue>,
}

/// A field value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxDataValue {
    /// No value.
    Nil,
    /// A bool.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A number.
    Float(f64),
    /// Text.
    Text(String),
    /// Bytes as standard base64 (grids stay compact and exact).
    Bytes(String),
    /// A list.
    List(Vec<IxDataValue>),
    /// A map with text keys.
    Map(BTreeMap<String, IxDataValue>),
    /// A nested typed object.
    Object {
        /// Its type.
        type_name: String,
        /// Its fields.
        fields: BTreeMap<String, IxDataValue>,
    },
    /// Another file of the source, by its source path.
    File(String),
}
