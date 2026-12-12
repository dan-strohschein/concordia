//! What a script sees of its project: global `class_name`s, autoloads and every script's own
//! members, so calls into the project's own scripts resolve (`ApiStatus::Project`).

use std::collections::{BTreeMap, BTreeSet};

use super::Structure;
use crate::maps::ApiMap;

/// A script's own names, as other scripts see them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScriptMembers {
    /// Its `class_name`, if any.
    pub class_name: Option<String>,
    /// What it extends: a Godot class, a `class_name` or a `res://` path.
    pub extends: Option<String>,
    /// Its functions with their declared return types.
    pub functions: BTreeMap<String, Option<String>>,
    /// Its other members: variables, constants, signals, enums and inner classes.
    pub names: BTreeSet<String>,
}

impl ScriptMembers {
    /// The members of the script `s` (its own class; inner classes by name only).
    pub fn of(s: &Structure) -> Self {
        let Some(own) = s.classes.first() else {
            return Self::default();
        };
        let names = own
            .variables
            .iter()
            .map(|v| v.name.clone())
            .chain(own.constants.iter().map(|c| c.name.clone()))
            .chain(own.signals.iter().map(|x| x.name.clone()))
            .chain(own.enums.iter().map(|e| e.name.clone()))
            .chain(s.classes.iter().skip(1).map(|c| c.name.clone()))
            .filter(|n| !n.is_empty())
            .collect();
        Self {
            class_name: s.class_name.clone(),
            extends: own.extends.clone(),
            functions: own
                .functions
                .iter()
                .map(|f| (f.name.clone(), f.return_type.clone()))
                .collect(),
            names,
        }
    }
}

/// A project as its scripts see it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectScope {
    /// Global `class_name`s → their `res://` scripts.
    pub classes: BTreeMap<String, String>,
    /// Autoload names → their `res://` scripts or scenes.
    pub autoloads: BTreeMap<String, String>,
    /// Each script's members, by `res://` path.
    pub scripts: BTreeMap<String, ScriptMembers>,
}

impl ProjectScope {
    /// The script a global name stands for: a `class_name` or an autoload.
    pub fn script_named(&self, name: &str) -> Option<&str> {
        self.classes
            .get(name)
            .or_else(|| self.autoloads.get(name))
            .map(String::as_str)
    }

    /// The project script an `extends` names, seen from `here`.
    pub fn base_script(&self, extends: &str, here: &str) -> Option<String> {
        if let Some(path) = self.classes.get(extends) {
            return Some(path.clone());
        }
        let path = resolve_res(here, extends);
        self.scripts.contains_key(&path).then_some(path)
    }

    /// `path` and the project scripts it extends, nearest first (stops at a cycle).
    pub fn chain(&self, path: &str) -> Vec<String> {
        let mut out = vec![path.to_owned()];
        while let Some(next) = out
            .last()
            .and_then(|p| self.scripts.get(p))
            .and_then(|m| m.extends.as_deref())
            .and_then(|e| self.base_script(e, out.last().map_or("", String::as_str)))
        {
            if out.contains(&next) {
                break;
            }
            out.push(next);
        }
        out
    }

    /// The Godot class at the root of `path`'s chain, when the map knows it.
    pub fn engine_base(&self, path: &str, api: &ApiMap) -> Option<String> {
        let last = self.chain(path).pop()?;
        let extends = self.scripts.get(&last)?.extends.clone()?;
        api.is_class(&extends).then_some(extends)
    }

    /// Whether `path` or a project script it extends declares `member`.
    pub fn has_member(&self, path: &str, member: &str) -> bool {
        self.chain(path)
            .iter()
            .filter_map(|p| self.scripts.get(p))
            .any(|m| m.functions.contains_key(member) || m.names.contains(member))
    }

    /// The declared return type of `function` on `path` or a project script it extends.
    pub fn return_type(&self, path: &str, function: &str) -> Option<String> {
        self.chain(path)
            .iter()
            .filter_map(|p| self.scripts.get(p))
            .find_map(|m| m.functions.get(function))
            .cloned()
            .flatten()
    }

    /// How other scripts name `path`: its `class_name`, else `fallback`.
    pub fn display_name(&self, path: &str, fallback: &str) -> String {
        self.scripts
            .get(path)
            .and_then(|m| m.class_name.clone())
            .unwrap_or_else(|| fallback.to_owned())
    }
}

/// A script reference as a `res://` path: absolute paths as they are, relative ones against the
/// folder of `here` (a `res://` path).
pub fn resolve_res(here: &str, target: &str) -> String {
    if target.contains("://") {
        return target.to_owned();
    }
    let folder = here
        .strip_prefix("res://")
        .and_then(|h| h.rsplit_once('/'))
        .map_or("", |(dir, _)| dir);
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("res://{}", parts.join("/"))
}
