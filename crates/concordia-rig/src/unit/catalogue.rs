//! The unit catalogue (12.7, R6): every unit's descriptor and docs, built-in and custom, as JSON
//! for agents (`concordia://rig/units`), generated from the descriptors.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value as Json, json};

use crate::unit::{UnitDescriptor, UnitRegistry, builtins};

/// One catalogue row: a descriptor plus where it comes from.
#[derive(Serialize)]
struct Entry<'a> {
    #[serde(flatten)]
    descriptor: &'a UnitDescriptor,
    /// `builtin` or `custom`.
    source: &'static str,
    /// A custom unit's declared version.
    version: Option<u32>,
    /// A custom unit's replay fingerprint.
    fingerprint: Option<String>,
}

/// `{ "units": [...] }`: every built-in and every unit in `units`, sorted by name.
pub fn catalogue(units: &UnitRegistry) -> Json {
    let builtin = builtins().map(|d| Entry {
        descriptor: d,
        source: "builtin",
        version: None,
        fingerprint: None,
    });
    let custom = units.custom_units().map(|u| Entry {
        descriptor: u.descriptor(),
        source: "custom",
        version: Some(u.version().get()),
        fingerprint: Some(u.fingerprint()),
    });
    let rows: BTreeMap<&str, Entry<'_>> = builtin
        .chain(custom)
        .map(|e| (e.descriptor.name.as_str(), e))
        .collect();
    // Plain data with string keys: serializing it can't fail.
    let list: Vec<Json> = rows
        .values()
        .map(|e| serde_json::to_value(e).unwrap_or_default())
        .collect();
    json!({ "units": list })
}
