//! Transient asset ids (M21 21.8, ADR-0440): `transient:<kind>/<serial>`, the handles of assets a
//! play world makes at run time. They are a separate id space from content-addressed asset ids,
//! so nothing saved (scenes, prefabs, the edit journal) may hold one; [`find_transient`] finds them.

use std::fmt;
use std::num::NonZeroU64;
use std::str::FromStr;

use serde_json::Value;

/// The text every transient reference starts with.
pub const TRANSIENT_PREFIX: &str = "transient:";

/// What a transient asset is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TransientKind {
    /// A triangle mesh.
    Mesh,
    /// A material instance (a parent material with parameter overrides).
    Material,
    /// A 2D texture.
    Texture,
}

impl TransientKind {
    /// Every kind, in id-text order.
    pub const ALL: [Self; 3] = [Self::Mesh, Self::Material, Self::Texture];

    /// The kind's name in reference text (`mesh`, `material`, `texture`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::Material => "material",
            Self::Texture => "texture",
        }
    }
}

impl fmt::Display for TransientKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A transient asset's handle: its kind and a serial unique within its play session, given in
/// command order (so a replay gives the same handles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TransientId {
    kind: TransientKind,
    serial: NonZeroU64,
}

impl TransientId {
    /// The id of the `serial`th transient asset, of `kind`.
    pub fn new(kind: TransientKind, serial: NonZeroU64) -> Self {
        Self { kind, serial }
    }

    /// Its kind.
    pub fn kind(self) -> TransientKind {
        self.kind
    }

    /// Its serial.
    pub fn serial(self) -> NonZeroU64 {
        self.serial
    }
}

impl fmt::Display for TransientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{TRANSIENT_PREFIX}{}/{}", self.kind, self.serial)
    }
}

impl serde::Serialize for TransientId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for TransientId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// Why text is not a transient reference.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "invalid transient reference {input:?}: expected transient:<mesh|material|texture>/<serial ≥ 1>"
)]
pub struct TransientIdError {
    /// The rejected text.
    pub input: String,
}

impl FromStr for TransientId {
    type Err = TransientIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || TransientIdError {
            input: s.to_owned(),
        };
        let (kind, serial) = s
            .strip_prefix(TRANSIENT_PREFIX)
            .and_then(|rest| rest.split_once('/'))
            .ok_or_else(bad)?;
        let kind = TransientKind::ALL
            .into_iter()
            .find(|k| k.name() == kind)
            .ok_or_else(bad)?;
        let canonical = !serial.starts_with('0') && serial.bytes().all(|b| b.is_ascii_digit());
        let serial = serial
            .parse::<NonZeroU64>()
            .ok()
            .filter(|_| canonical)
            .ok_or_else(bad)?;
        Ok(Self::new(kind, serial))
    }
}

/// The first transient reference inside `value` (depth first, keys in order), with its JSON
/// Pointer; `None` when it holds none.
pub fn find_transient(value: &Value) -> Option<(String, TransientId)> {
    match value {
        Value::String(text) => text.parse().ok().map(|id| (String::new(), id)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(i, item)| find_transient(item).map(|(at, id)| (format!("/{i}{at}"), id))),
        Value::Object(fields) => fields.iter().find_map(|(key, field)| {
            find_transient(field).map(|(at, id)| (format!("/{}{at}", escape(key)), id))
        }),
        _ => None,
    }
}

/// A JSON Pointer reference token (RFC 6901).
fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids_round_trip_and_refuse_bad_text() {
        let id: TransientId = "transient:mesh/12".parse().unwrap();
        assert_eq!(id.kind(), TransientKind::Mesh);
        assert_eq!(id.serial().get(), 12);
        assert_eq!(id.to_string(), "transient:mesh/12");
        for bad in [
            "transient:mesh/0",
            "transient:mesh/01",
            "transient:mesh/+1",
            "transient:light/1",
            "transient:mesh",
            "asset:mesh/1",
        ] {
            assert!(bad.parse::<TransientId>().is_err(), "{bad}");
        }
    }

    #[test]
    fn find_transient_names_the_pointer() {
        let value = json!({"a": 1, "m/x": ["builtin:mesh/cube", "transient:texture/3"]});
        let (at, id) = find_transient(&value).unwrap();
        assert_eq!(at, "/m~1x/1");
        assert_eq!(id.to_string(), "transient:texture/3");
        assert_eq!(find_transient(&json!({"a": "transient:"})), None);
    }
}
