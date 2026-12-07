//! The runtime capability policy a host checks a plugin's calls against (decision D2, ADR-0141):
//! scoped grants from `evolve.lock`, nothing by default, and never `net` in M6.

use concordia_evolve_api::{PluginError, PluginId};

use crate::{Capabilities, Capability, CapabilityError, ContentHash, LockEntry, Lockfile, Scope};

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
        let scope = match &self.scope {
            Some(item) => Scope::Only(vec![item.clone()]),
            None => Scope::All,
        };
        crate::grant_line(&self.plugin, self.capability, &scope)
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

/// What an Engine API call does, for the gate: a pure query (`api.read`) or anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiAccess {
    /// A pure query (the method's `PURE`): no world, file, session, scene or simulation change.
    Read,
    /// Any other call: a mutation or a side effect (needs `api.mutate`).
    Effect,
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

    /// The grants `lock` records for `id` when its locked hash is `current` (the plugin's content
    /// now); nothing when it isn't locked or changed since (ADR-0141: grants are tied to content).
    pub fn for_content(lock: &Lockfile, id: &PluginId, current: &ContentHash) -> Self {
        match lock.get(id) {
            Some(entry) if entry.hash == *current => Self::from_lock(entry),
            _ => Self::none(id.clone()),
        }
    }

    /// The plugin.
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    /// Whether the plugin may call Engine API `method`: `asset.import` needs `assets.import`,
    /// pure queries `api.read`, and every other method a matching `api.mutate` glob.
    pub fn check_api(&self, method: &str, access: ApiAccess) -> Result<(), Denial> {
        if method == ASSET_IMPORT_METHOD {
            return match self.grants.get(Capability::AssetsImport) {
                Some(_) => Ok(()),
                None => Err(self.deny(Capability::AssetsImport, None)),
            };
        }
        let capability = match access {
            ApiAccess::Read => Capability::ApiRead,
            ApiAccess::Effect => Capability::ApiMutate,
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

    /// The project-relative directories `capability` (`fs.read` or `fs.write`) grants. A
    /// trailing `/**` means the directory and everything below. Every item is validated again
    /// here (a hand-edited lock is not trusted): `..`, absolute paths, a `*` anywhere but a
    /// trailing `/**`, the whole project (`true`) and trust paths are refused.
    pub fn dirs(&self, capability: Capability) -> Result<Vec<String>, CapabilityError> {
        debug_assert!(matches!(
            capability,
            Capability::FsRead | Capability::FsWrite
        ));
        let Some(scope) = self.grants.get(capability) else {
            return Ok(Vec::new());
        };
        capability.check_scope(scope)?;
        capability.check_trust(scope)?;
        let Scope::Only(items) = scope else {
            return Ok(Vec::new());
        };
        Ok(items.iter().map(|i| dir_of(i).to_owned()).collect())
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
pub(crate) fn dir_of(item: &str) -> &str {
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

    fn policy(toml_items: &[(Capability, &str)]) -> Policy {
        let mut grants = Capabilities::default();
        for (capability, item) in toml_items {
            grants.set(*capability, Some(Scope::Only(vec![(*item).to_owned()])));
        }
        Policy::new(PluginId::new("acme.p").unwrap(), grants)
    }

    #[test]
    fn dirs_revalidate_a_hand_edited_lock() {
        for bad in ["../x", "/etc", "assets/../../x", "a/*/b", "*", "a\\b"] {
            for capability in [Capability::FsRead, Capability::FsWrite] {
                let err = policy(&[(capability, bad)]).dirs(capability).unwrap_err();
                assert!(
                    err.to_string().contains(capability.as_str()),
                    "{bad}: {err}"
                );
            }
        }
        let ok = policy(&[(Capability::FsRead, "assets/hello/**")]);
        assert_eq!(ok.dirs(Capability::FsRead).unwrap(), ["assets/hello"]);
        let mut all = Capabilities::default();
        all.set(Capability::FsWrite, Some(Scope::All));
        let all = Policy::new(PluginId::new("acme.p").unwrap(), all);
        let err = all.dirs(Capability::FsWrite).unwrap_err();
        assert!(err.to_string().contains("the project root"), "{err}");
        assert!(all.dirs(Capability::FsRead).unwrap().is_empty());
    }

    #[test]
    fn dirs_refuse_a_hand_edited_trust_path() {
        for (item, trust) in [
            ("plugins", "plugins"),
            ("plugins/acme/**", "plugins"),
            (".git/hooks", ".git"),
            (".CLAUDE", ".claude"),
            (".concordia", ".concordia"),
            ("evolve.lock", "evolve.lock"),
            ("concordia.toml", "concordia.toml"),
        ] {
            for capability in [Capability::FsRead, Capability::FsWrite] {
                let err = policy(&[(capability, item)]).dirs(capability).unwrap_err();
                assert!(err.to_string().contains(trust), "{item}: {err}");
            }
        }
        let ok = policy(&[(Capability::FsWrite, "assets/plugins")]);
        assert_eq!(ok.dirs(Capability::FsWrite).unwrap(), ["assets/plugins"]);
    }

    #[test]
    fn grants_apply_only_to_the_locked_content() {
        let manifest = crate::PluginManifest::parse(
            "[plugin]\nid = \"acme.p\"\nversion = \"1.0.0\"\nconcordia = \"*\"\n\
             evolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"P.\"\n",
        )
        .unwrap();
        let locked = crate::ContentHash::from_bytes([1; 32]);
        let mut entry = LockEntry::new(
            &manifest,
            crate::PluginSource::Path("plugins/p".into()),
            locked.clone(),
            std::collections::BTreeMap::new(),
        );
        entry.grants.set(Capability::ApiRead, Some(Scope::All));
        let mut lock = crate::Lockfile::default();
        lock.insert(entry);
        let id = PluginId::new("acme.p").unwrap();
        let granted = Policy::for_content(&lock, &id, &locked);
        assert!(granted.check_api("scene.info", ApiAccess::Read).is_ok());
        let changed = crate::ContentHash::from_bytes([2; 32]);
        let none = Policy::for_content(&lock, &id, &changed);
        assert!(none.check_api("scene.info", ApiAccess::Read).is_err());
        let other = PluginId::new("acme.q").unwrap();
        assert!(
            Policy::for_content(&lock, &other, &locked)
                .check_api("scene.info", ApiAccess::Read)
                .is_err()
        );
    }

    #[test]
    fn importers_match_by_exact_name() {
        let p = policy(&[(Capability::AssetsImport, "obj")]);
        assert!(p.check_importer("obj").is_ok());
        for other in ["gltf", "obj2", "ob", "*"] {
            let d = p.check_importer(other).unwrap_err();
            assert_eq!(d.scope.as_deref(), Some(other));
            assert_eq!(
                d.grant_line(),
                format!("concordia plugin grant acme.p assets.import={other}")
            );
        }
        assert!(
            Policy::none(PluginId::new("acme.p").unwrap())
                .check_importer("obj")
                .is_err()
        );
    }

    #[test]
    fn multi_glob_method_grants_allow_each_glob() {
        let mut grants = Capabilities::default();
        grants.set(
            Capability::ApiRead,
            Some(Scope::Only(vec!["scene.*".into(), "entity.get".into()])),
        );
        let p = Policy::new(PluginId::new("acme.p").unwrap(), grants);
        for ok in ["scene.info", "scene.text", "entity.get"] {
            assert!(p.check_api(ok, ApiAccess::Read).is_ok(), "{ok}");
        }
        for (no, access, cap) in [
            ("entity.list", ApiAccess::Read, Capability::ApiRead),
            ("entity.get", ApiAccess::Effect, Capability::ApiMutate),
        ] {
            let d = p.check_api(no, access).unwrap_err();
            assert_eq!((d.capability, d.scope.as_deref()), (cap, Some(no)));
        }
    }

    #[test]
    fn a_denial_suggests_the_exact_grant_line_the_error_carries() {
        let p = policy(&[(Capability::ApiRead, "scene.*")]);
        let scoped = p.check_api("entity.spawn", ApiAccess::Effect).unwrap_err();
        assert_eq!(
            scoped.grant_line(),
            "concordia plugin grant acme.p api.mutate=entity.spawn"
        );
        let whole = p.check_net().unwrap_err();
        assert_eq!(whole.grant_line(), "concordia plugin grant acme.p net");
        for denial in [scoped, whole] {
            let line = denial.grant_line();
            let error = PluginError::from(denial).to_string();
            assert!(error.ends_with(&format!("run: {line}")), "{error}");
        }
    }

    #[test]
    fn dirs_strip_the_trailing_double_star() {
        assert_eq!(dir_of("assets/hello/**"), "assets/hello");
        assert_eq!(dir_of("assets/hello"), "assets/hello");
    }
}
