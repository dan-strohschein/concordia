//! The project's `[import.godot]` settings (M21 21.42): folders whose importable files are
//! always imported, whether or not anything names them (Unreal's "Additional Asset Directories
//! to Cook" and Asset Manager directory rules), for paths a game builds at run time.

use concordia_interchange::IxError;
use serde::Deserialize;

use crate::res_path::ResPath;

/// `[import.godot]` in `concordia.toml`, checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GodotSettings {
    /// Folders imported whole, recursively (`res://ui/icons`).
    pub always_import: Vec<ResPath>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Raw {
    always_import: Vec<String>,
}

impl GodotSettings {
    /// The settings in `value` (none: the defaults); unknown keys and bad folders are errors.
    pub fn parse(value: Option<&serde_json::Value>) -> Result<Self, IxError> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let raw: Raw = serde_json::from_value(value.clone()).map_err(|e| bad(e.to_string()))?;
        let always_import = raw
            .always_import
            .iter()
            .map(|f| folder(f))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { always_import })
    }
}

/// A folder as a `res://` path (no slash at the end); the project root is refused, as importing
/// everything is what a whole-project import already does for scenes.
fn folder(text: &str) -> Result<ResPath, IxError> {
    let text = text.trim();
    let rel = text.strip_prefix("res://").unwrap_or(text);
    ResPath::from_relative(rel.trim_end_matches('/')).map_err(|_| {
        bad(format!(
            "always_import folder {text:?} must be a project folder such as \"res://ui/icons\" \
             (not the root, no \"..\")"
        ))
    })
}

fn bad(problem: String) -> IxError {
    IxError::Option {
        option: "[import.godot]",
        problem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_parse_with_or_without_the_scheme_and_bad_ones_are_refused() {
        let v = serde_json::json!({ "always_import": ["res://ui/icons/", "fonts"] });
        let s = GodotSettings::parse(Some(&v)).unwrap();
        let got: Vec<&str> = s.always_import.iter().map(ResPath::as_str).collect();
        assert_eq!(got, ["res://ui/icons", "res://fonts"]);
        for bad in ["res://", "res://../x", ""] {
            let v = serde_json::json!({ "always_import": [bad] });
            assert!(GodotSettings::parse(Some(&v)).is_err(), "{bad:?}");
        }
        let v = serde_json::json!({ "always_imports": [] });
        assert!(GodotSettings::parse(Some(&v)).is_err(), "unknown keys");
        assert_eq!(
            GodotSettings::parse(None).unwrap(),
            GodotSettings::default()
        );
    }
}
