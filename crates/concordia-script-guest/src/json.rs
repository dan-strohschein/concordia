//! JSON text for gameplay code (M21 21.26): Godot's `JSON.stringify` and `JSON.parse_string`,
//! the payload codec the save helpers use.

pub use serde_json::Value;

/// `value` as JSON text; `indent` empty is compact, otherwise one level per nesting (Godot's
/// `JSON.stringify(data, indent)`). Object keys come out sorted, as Godot's `sort_keys` default.
pub fn stringify(value: &Value, indent: &str) -> String {
    let value = &sorted(value);
    if indent.is_empty() {
        return value.to_string();
    }
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut writer = serde_json::Serializer::with_formatter(&mut out, formatter);
    match serde::Serialize::serialize(value, &mut writer) {
        Ok(()) => String::from_utf8(out).unwrap_or_default(),
        Err(_) => value.to_string(),
    }
}

/// `value` with every object's keys in order, whatever map the build's serde_json uses.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            Value::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), sorted(&map[k])))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

/// Parses JSON text (Godot's `JSON.parse_string`, which returns null on an error; this says why).
pub fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("JSON: {e}"))
}
