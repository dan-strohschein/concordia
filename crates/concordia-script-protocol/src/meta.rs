//! Node metadata (M21 21.50, ADR-0485): named values an entity carries outside any typed
//! component, as Unreal attaches `UAssetUserData` to an object (and a Blueprint's
//! instance-editable variables hold per-instance values) and Godot keeps `metadata/<name>` on a
//! node (`set_meta`, `get_meta`, `has_meta`). Values are JSON; a resource is
//! `{"asset": "<AssetRef>", "path": "<source path>"}` (`asset` left out for a scene or data file
//! named by path), so arrays of materials or textures stay references.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::reference::AssetRef;

/// The key of a resource value's asset reference.
pub const META_ASSET: &str = "asset";
/// The key of a resource value's source path.
pub const META_PATH: &str = "path";
/// The longest metadata name.
pub const META_NAME_MAX: usize = 128;

/// Named values on an entity (Godot node metadata, Unreal asset user data).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(transparent)]
pub struct NodeMeta(pub BTreeMap<String, Value>);

impl NodeMeta {
    /// Value `name` (`get_meta`).
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    /// Whether value `name` is set (`has_meta`).
    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// Sets value `name` (`set_meta`); refuses an empty or over-long name.
    pub fn set(&mut self, name: &str, value: Value) -> Result<(), String> {
        check_name(name)?;
        self.0.insert(name.to_owned(), value);
        Ok(())
    }

    /// Removes value `name` (`remove_meta`), returning it.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        self.0.remove(name)
    }

    /// The names, sorted (`get_meta_list`).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The asset value `name` references, if it is a resource value with an asset.
    pub fn asset(&self, name: &str) -> Option<AssetRef> {
        asset_of(self.get(name)?)
    }

    /// The assets value `name` references, in order, if it is an array of resource values
    /// (an `Array[Material]`); `None` when it is not or an item has no asset.
    pub fn assets(&self, name: &str) -> Option<Vec<AssetRef>> {
        self.get(name)?.as_array()?.iter().map(asset_of).collect()
    }

    /// The source path value `name` names, if it is a resource value.
    pub fn path(&self, name: &str) -> Option<&str> {
        let object = self.get(name)?.as_object()?;
        object.get(META_PATH)?.as_str()
    }
}

/// A resource value: `asset` (when the resource became one) and its source `path`.
pub fn resource_value(asset: Option<&AssetRef>, path: &str) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(asset) = asset {
        out.insert(META_ASSET.to_owned(), Value::String(asset.to_string()));
    }
    out.insert(META_PATH.to_owned(), Value::String(path.to_owned()));
    Value::Object(out)
}

/// The asset a resource value references.
pub fn asset_of(value: &Value) -> Option<AssetRef> {
    let object = value.as_object()?;
    object.get(META_ASSET)?.as_str()?.parse().ok()
}

/// Checks a metadata name: non-empty and at most [`META_NAME_MAX`] bytes.
pub fn check_name(name: &str) -> Result<(), String> {
    match name.len() {
        0 => Err("a metadata value needs a name".to_owned()),
        n if n > META_NAME_MAX => Err(format!(
            "metadata name {:?}… is {n} bytes; at most {META_NAME_MAX}",
            &name[..name.floor_char_boundary(16)]
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_values_read_back_as_assets_and_paths() {
        let mat: AssetRef = "builtin:material/default".parse().unwrap();
        let mut meta = NodeMeta::default();
        meta.set("skin", resource_value(Some(&mat), "res://a.tres"))
            .unwrap();
        meta.set(
            "layers",
            Value::Array(vec![
                resource_value(Some(&mat), "res://a.tres"),
                resource_value(Some(&mat), "res://b.tres"),
            ]),
        )
        .unwrap();
        meta.set("scene", resource_value(None, "res://s.tscn"))
            .unwrap();
        assert_eq!(meta.asset("skin"), Some(mat.clone()));
        assert_eq!(meta.assets("layers"), Some(vec![mat.clone(), mat]));
        assert_eq!(meta.asset("scene"), None);
        assert_eq!(meta.path("scene"), Some("res://s.tscn"));
        assert!(meta.has("skin") && !meta.has("nope"));
        assert!(meta.set("", Value::Null).is_err());
        assert!(meta.set(&"x".repeat(200), Value::Null).is_err());
        assert_eq!(meta.remove("skin").is_some(), !meta.has("skin"));
    }
}
