//! The runtime capability policy a host checks a plugin's calls against (decision D2, ADR-0141):
//! scoped grants from `evolve.lock`, nothing by default, and never `net` in M6.

use concordia_evolve_api::{PluginError, PluginId};

use crate::{Capabilities, Capability, LockEntry, Scope};

/// The Engine API method `assets.import` also covers (besides the plugin's own importers).
pub const ASSET_IMPORT_METHOD: &str = "asset.import";

/// A refused call: the capability and the scope item the plugin would need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denial {
    /// The plugin.
    pub plugin: PluginId,
    /// The capability it lacks.
    pub capability: Capability,
    /// What it asked for within that capability (a method or importer), if scoped.
    pub scope: Option<String>,
}

impl Denial {
    /// The `concordia plugin grant` line that would allow the call.
    pub fn grant_line(&self) -> String {
        match &self.scope {
            Some(scope) => format!(
                "concordia plugin grant {} {}={scope}",
                self.plugin, self.capability
            ),
            None => format!("concordia plugin grant {} {}", self.plugin, self.capability),
        }
    }
}

impl From<Denial> for PluginError {
    fn from(d: Denial) -> Self {
        PluginError::CapabilityDenied {
            plugin: d.plugin.to_string(),
            capability: d.capability.as_str().to_owned(),
            scope: d.scope,
        }
    }
}

/// One plugin's grants, ready to check calls against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    plugin: PluginId,
    grants: Capabilities,
}

impl Policy {
    /// `grants` for `plugin`; a `net` grant is dropped (it is never grantable in M6).
    pub fn new(plugin: PluginId, mut grants: Capabilities) -> Self {
        grants.set(Capability::Net, None);
        Self { plugin, grants }
    }

    /// Nothing granted (the default for a plugin without a lock entry).
    pub fn none(plugin: PluginId) -> Self {
        Self::new(plugin, Capabilities::default())
    }

    /// The grants a lock entry records.
    pub fn from_lock(entry: &LockEntry) -> Self {
        Self::new(entry.id.clone(), entry.grants.clone())
    }

    /// The plugin.
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    /// Whether the plugin may call Engine API `method`: `asset.import` needs `assets.import`,
    /// other mutating methods a matching `api.mutate` glob, read-only ones `api.read`.
    pub fn check_api(&self, method: &str, mutates: bool) -> Result<(), Denial> {
        if method == ASSET_IMPORT_METHOD {
            return match self.grants.get(Capability::AssetsImport) {
                Some(_) => Ok(()),
                None => Err(self.deny(Capability::AssetsImport, None)),
            };
        }
        let capability = if mutates {
            Capability::ApiMutate
        } else {
            Capability::ApiRead
        };
        self.check_item(capability, method, glob_matches)
    }

    /// Whether the plugin may serve as importer `importer` (`assets.import`).
    pub fn check_importer(&self, importer: &str) -> Result<(), Denial> {
        self.check_item(Capability::AssetsImport, importer, |item, name| {
            item == name
        })
    }

    /// Network access: always denied in M6.
    pub fn check_net(&self) -> Result<(), Denial> {
        Err(self.deny(Capability::Net, None))
    }

    /// The project-relative directories `capability` (`fs.read` or `fs.write`) grants; `""` is
    /// the whole project (`true`). A trailing `/**` means the directory and everything below.
    pub fn dirs(&self, capability: Capability) -> Vec<String> {
        debug_assert!(matches!(
            capability,
            Capability::FsRead | Capability::FsWrite
        ));
        match self.grants.get(capability) {
            None => Vec::new(),
            Some(Scope::All) => vec![String::new()],
            Some(Scope::Only(items)) => items.iter().map(|i| dir_of(i).to_owned()).collect(),
        }
    }

    fn check_item(
        &self,
        capability: Capability,
        item: &str,
        matches: impl Fn(&str, &str) -> bool,
    ) -> Result<(), Denial> {
        let allowed = match self.grants.get(capability) {
            None => false,
            Some(Scope::All) => true,
            Some(Scope::Only(patterns)) => patterns.iter().any(|p| matches(p, item)),
        };
        if allowed {
            Ok(())
        } else {
            Err(self.deny(capability, Some(item.to_owned())))
        }
    }

    fn deny(&self, capability: Capability, scope: Option<String>) -> Denial {
        Denial {
            plugin: self.plugin.clone(),
            capability,
            scope,
        }
    }
}

/// The directory a `fs.*` scope item names (`a/b/**` is `a/b`).
fn dir_of(item: &str) -> &str {
    item.strip_suffix("/**").unwrap_or(item)
}

/// Whether method glob `pattern` matches `name`; `*` matches any run of characters.
pub fn glob_matches(pattern: &str, name: &str) -> bool {
    let (p, s) = (pattern.as_bytes(), name.as_bytes());
    let (mut pi, mut si) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while si < s.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = Some((pi, si));
            pi += 1;
        } else if pi < p.len() && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if let Some((sp, ss)) = star {
            pi = sp + 1;
            si = ss + 1;
            star = Some((sp, ss + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_runs_of_characters() {
        assert!(glob_matches("entity.*", "entity.spawn"));
        assert!(glob_matches("*", "scene.info"));
        assert!(glob_matches("entity.get", "entity.get"));
        assert!(glob_matches("*.get", "component.get"));
        assert!(glob_matches("a*b*c", "axxbyyc"));
        assert!(!glob_matches("entity.*", "entityx"));
        assert!(!glob_matches("entity.get", "entity.get_all"));
        assert!(!glob_matches("scene.*", "entity.spawn"));
        assert!(!glob_matches("a*b*c", "axxbyy"));
    }

    #[test]
    fn dirs_strip_the_trailing_double_star() {
        assert_eq!(dir_of("assets/hello/**"), "assets/hello");
        assert_eq!(dir_of("assets/hello"), "assets/hello");
    }
}
