//! Plugin ids: `vendor.name`, which also fit the actor-name grammar (`plugin:<id>`).

use std::fmt;
use std::str::FromStr;

/// The longest id (the actor-name limit, ADR-0011).
pub const MAX_ID_LEN: usize = 64;

/// A malformed plugin id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("plugin id {id:?} is not vendor.name: {reason}")]
pub struct IdError {
    /// The rejected text.
    pub id: String,
    /// What is wrong with it.
    pub reason: &'static str,
}

/// A plugin id: at least two `.`-separated lowercase `[a-z0-9-]` segments, at most 64 characters.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId(String);

impl PluginId {
    /// Validates `text` as a plugin id.
    pub fn new(text: &str) -> Result<Self, IdError> {
        check(text).map_err(|reason| IdError {
            id: text.to_owned(),
            reason,
        })?;
        Ok(Self(text.to_owned()))
    }

    /// The id text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last segment (the prefix of the plugin's Engine API methods).
    pub fn last_segment(&self) -> &str {
        self.0.rsplit('.').next().unwrap_or(&self.0)
    }
}

fn check(text: &str) -> Result<(), &'static str> {
    if text.is_empty() {
        return Err("it is empty");
    }
    if text.len() > MAX_ID_LEN {
        return Err("it is longer than 64 characters");
    }
    let segments: Vec<&str> = text.split('.').collect();
    if segments.len() < 2 {
        return Err("it needs a vendor and a name, e.g. acme.hello");
    }
    if segments.iter().any(|s| s.is_empty()) {
        return Err("a segment is empty");
    }
    if !text.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return Err("it must start with a lowercase letter or digit");
    }
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    if !text.chars().all(allowed) {
        return Err("segments may hold only lowercase letters, digits and '-'");
    }
    Ok(())
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for PluginId {
    type Err = IdError;

    fn from_str(s: &str) -> Result<Self, IdError> {
        Self::new(s)
    }
}

impl TryFrom<String> for PluginId {
    type Error = IdError;

    fn try_from(text: String) -> Result<Self, IdError> {
        Self::new(&text)
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> String {
        id.0
    }
}
