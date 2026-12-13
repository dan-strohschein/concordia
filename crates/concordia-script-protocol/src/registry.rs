//! The asset registry's script view (M21 21.36): what a project's imported content is, by the
//! path it was imported from. Unreal's Asset Registry (`FAssetData`, `IAssetRegistry::
//! GetAssetsByPath`/`GetAssetsByClass`) and soft object paths; Godot's `DirAccess` and
//! `ResourceLoader` over `res://`. A script lists entries through `WorldQuery::assets` and reads
//! a text asset through `WorldQuery::text`.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The class of an imported text file (a game's own text format, read with `FileAccess`).
pub const TEXT_CLASS: &str = "Text";

/// One registered asset.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetEntry {
    /// What it was imported from (an interchange source id, e.g. `godot:res://items/sword.tres`).
    pub source: String,
    /// The project file it became.
    pub path: String,
    /// Its class: a data document's type, `Text`, `Scene`, `Material` or an asset kind.
    pub class: String,
}

impl AssetEntry {
    /// The source without its schemes (`items/sword.tres`): what lookups and listings match.
    pub fn key(&self) -> &str {
        source_key(&self.source)
    }

    /// The source as a Godot path (`res://items/sword.tres`).
    pub fn res_path(&self) -> String {
        format!("res://{}", self.key())
    }

    /// Its file name (`sword.tres`), as `DirAccess.get_files` lists it.
    pub fn file_name(&self) -> &str {
        let key = self.key();
        key.rsplit_once('/').map_or(key, |(_, name)| name)
    }
}

/// Which registered assets to list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetQuery {
    /// The folder, as a source path (`res://skills/status`; empty or `res://` for the root).
    pub path: String,
    /// Whether to list subfolders' assets too.
    pub recursive: bool,
    /// Only this class (exact; none for every class).
    pub class: Option<String>,
}

impl AssetQuery {
    /// Assets directly in `path`.
    pub fn in_folder(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    /// Lists subfolders' assets too.
    pub fn recursive(mut self) -> Self {
        self.recursive = true;
        self
    }

    /// Only assets of `class`.
    pub fn of_class(mut self, class: impl Into<String>) -> Self {
        self.class = Some(class.into());
        self
    }

    /// Checks the folder and class.
    pub fn validate(&self) -> Result<(), String> {
        let folder = self.folder();
        if folder.split('/').any(|part| part == "..") {
            return Err(format!(
                "asset folder {:?} must stay inside the project",
                self.path
            ));
        }
        match &self.class {
            Some(class) if class.trim().is_empty() => {
                Err("an asset class filter needs a name".into())
            }
            _ => Ok(()),
        }
    }

    /// Whether `entry` is listed.
    pub fn matches(&self, entry: &AssetEntry) -> bool {
        if self.class.as_ref().is_some_and(|c| *c != entry.class) {
            return false;
        }
        let folder = self.folder();
        let rest = match folder.is_empty() {
            true => Some(entry.key()),
            false => entry
                .key()
                .strip_prefix(folder)
                .and_then(|r| r.strip_prefix('/')),
        };
        rest.is_some_and(|r| !r.is_empty() && (self.recursive || !r.contains('/')))
    }

    /// The folder as a source key, without slashes at either end.
    fn folder(&self) -> &str {
        source_key(&self.path).trim_end_matches('/')
    }
}

/// A source path without its schemes: `godot:res://items/sword.tres`, `res://items/sword.tres`
/// and `items/sword.tres` share the key `items/sword.tres`.
pub fn source_key(source: &str) -> &str {
    let mut s = source.trim();
    while let Some((scheme, rest)) = s.split_once(':') {
        let is_scheme = !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !is_scheme {
            break;
        }
        s = rest.trim_start_matches('/');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: &str, class: &str) -> AssetEntry {
        AssetEntry {
            source: source.into(),
            path: "p".into(),
            class: class.into(),
        }
    }

    #[test]
    fn a_folder_lists_its_own_assets_and_recursion_adds_subfolders() {
        let top = entry("godot:res://skills/fire.tres", "Skill");
        let deep = entry("godot:res://skills/status/burn.tres", "Status");
        let other = entry("godot:res://skillset/x.tres", "Skill");
        let q = AssetQuery::in_folder("res://skills/");
        assert!(q.matches(&top) && !q.matches(&deep) && !q.matches(&other));
        let q = q.recursive();
        assert!(q.matches(&top) && q.matches(&deep) && !q.matches(&other));
        let q = q.of_class("Status");
        assert!(!q.matches(&top) && q.matches(&deep));
        assert!(AssetQuery::in_folder("res://").recursive().matches(&other));
        assert!(!AssetQuery::in_folder("").matches(&deep));
    }

    #[test]
    fn entries_name_their_godot_path_and_file() {
        let e = entry("godot:res://skills/status/burn.tres", "Status");
        assert_eq!(e.res_path(), "res://skills/status/burn.tres");
        assert_eq!(e.file_name(), "burn.tres");
    }

    #[test]
    fn queries_refuse_escapes_and_empty_classes() {
        assert!(AssetQuery::in_folder("res://../x").validate().is_err());
        assert!(AssetQuery::in_folder("a").of_class(" ").validate().is_err());
        assert!(AssetQuery::in_folder("res://a").validate().is_ok());
    }
}
