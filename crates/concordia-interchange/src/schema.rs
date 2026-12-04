//! The JSON Schema of interchange v1, generated from reflection (never hand-written).

use concordia_reflect::{Reflect, schema_for};

use crate::model::IxDocument;

/// The schema external exporters validate against (`schema/interchange-v1.schema.json`).
pub fn interchange_schema() -> serde_json::Value {
    let mut schema = schema_for(IxDocument::type_info());
    schema["x-concordia-schema-version"] = crate::version::CURRENT_VERSION.into();
    schema
}
