//! `[capabilities]` (declared in `evolve.toml`) and `grants` (in `evolve.lock`): decision D2.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use concordia_core::suggest::did_you_mean;
use serde::{Deserialize, Deserializer, Serialize};

/// One named capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// `fs.read`: read project-relative directories.
    FsRead,
    /// `fs.write`: write project-relative directories.
    FsWrite,
    /// `api.read`: call read-only Engine API methods.
    ApiRead,
    /// `api.mutate`: call mutating Engine API methods (as `plugin:<id>`).
    ApiMutate,
    /// `assets.import`: register asset importers.
    AssetsImport,
    /// `net`: network access (declared only; never grantable in M6).
    Net,
}

impl Capability {
    /// Every capability, in display order.
    pub const ALL: [Capability; 6] = [
        Capability::FsRead,
        Capability::FsWrite,
        Capability::ApiRead,
        Capability::ApiMutate,
        Capability::AssetsImport,
        Capability::Net,
    ];

    /// The dotted name, e.g. `fs.read`.
    pub fn as_str(self) -> &'static str {
        match self {
            Capability::FsRead => "fs.read",
            Capability::FsWrite => "fs.write",
            Capability::ApiRead => "api.read",
            Capability::ApiMutate => "api.mutate",
            Capability::AssetsImport => "assets.import",
            Capability::Net => "net",
        }
    }

    /// Whether a user may grant it in this milestone (`net` may not).
    pub fn grantable(self) -> bool {
        self != Capability::Net
    }

    /// One scope item as stored: a directory loses its trailing `/`.
    fn normalize(self, item: &str) -> String {
        match self {
            Capability::FsRead | Capability::FsWrite if item.len() > 1 => {
                item.strip_suffix('/').unwrap_or(item).to_owned()
            }
            _ => item.to_owned(),
        }
    }

    /// Checks one scope item for this capability.
    fn check_item(self, item: &str) -> Result<(), &'static str> {
        match self {
            Capability::FsRead | Capability::FsWrite => check_relative_dir(item),
            Capability::ApiRead | Capability::ApiMutate => check_glob(item),
            Capability::AssetsImport | Capability::Net => check_name(item),
        }
    }

    /// Whether `declared` reaches every item of `granted`: a method glob covers what it matches
    /// (`entity.*` covers `entity.spawn`), a directory covers itself and everything below, and a
    /// name covers only itself.
    pub fn covers(self, declared: &Scope, granted: &Scope) -> bool {
        let (Scope::Only(mine), Scope::Only(theirs)) = (declared, granted) else {
            return declared.covers(granted);
        };
        let item_covers = |d: &String, g: &String| match self {
            Capability::ApiRead | Capability::ApiMutate => crate::policy::glob_matches(d, g),
            Capability::FsRead | Capability::FsWrite => dir_covers(d, g),
            Capability::AssetsImport | Capability::Net => d == g,
        };
        theirs
            .iter()
            .all(|g| mine.iter().any(|d| item_covers(d, g)))
    }

    /// Refuses an `fs.*` scope that reaches the whole project or a [`TRUST_PATHS`] entry (other
    /// capabilities pass): checked at grant and again when a plugin loads.
    pub fn check_trust(self, scope: &Scope) -> Result<(), CapabilityError> {
        if !matches!(self, Capability::FsRead | Capability::FsWrite) {
            return Ok(());
        }
        let refuse = |item: &str, trust| CapabilityError::TrustPath {
            capability: self,
            item: item.to_owned(),
            trust,
        };
        match scope {
            Scope::All => Err(refuse("true", PROJECT_ROOT)),
            Scope::Only(items) => items.iter().try_for_each(|item| {
                trust_path_of(crate::policy::dir_of(item)).map_or(Ok(()), |t| Err(refuse(item, t)))
            }),
        }
    }

    /// Checks a whole scope for this capability.
    pub fn check_scope(self, scope: &Scope) -> Result<(), CapabilityError> {
        let Scope::Only(items) = scope else {
            return Ok(());
        };
        if items.is_empty() {
            return Err(CapabilityError::Invalid {
                capability: self,
                item: String::new(),
                reason: "an empty list grants nothing; use false or leave it out",
            });
        }
        items.iter().try_for_each(|item| {
            self.check_item(item)
                .map_err(|reason| CapabilityError::Invalid {
                    capability: self,
                    item: item.clone(),
                    reason,
                })
        })
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = CapabilityError;

    fn from_str(s: &str) -> Result<Self, CapabilityError> {
        Self::ALL
            .into_iter()
            .find(|c| c.as_str() == s)
            .ok_or_else(|| CapabilityError::Unknown {
                name: s.to_owned(),
                suggestion: did_you_mean(s, Self::ALL.iter().map(|c| c.as_str()))
                    .first()
                    .map(|s| (*s).to_owned()),
            })
    }
}

/// What no `fs.*` grant may reach (ADR-0141): the files and folders that decide which code runs.
pub const TRUST_PATHS: [&str; 7] = [
    "evolve.lock",
    "concordia.toml",
    "plugins",
    ".git",
    ".claude",
    ".concordia",
    ".cargo",
];

/// How errors name the whole project, which holds every trust path.
const PROJECT_ROOT: &str = "the project root";

/// The trust path project-relative directory `dir` is or lies inside ([`TRUST_PATHS`], matched
/// case-insensitively), or "the project root" for `""`; `None` when it reaches none.
pub fn trust_path_of(dir: &str) -> Option<&'static str> {
    if dir.is_empty() {
        return Some(PROJECT_ROOT);
    }
    let top = dir.split('/').next().unwrap_or(dir);
    TRUST_PATHS
        .into_iter()
        .find(|trust| trust.eq_ignore_ascii_case(top))
}

/// A bad capability name or scope.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CapabilityError {
    /// No such capability.
    #[error(
        "unknown capability {name:?}{}; expected one of fs.read, fs.write, api.read, api.mutate, assets.import, net",
        crate::suggest::hint(suggestion)
    )]
    Unknown {
        /// The name given.
        name: String,
        /// The nearest valid name.
        suggestion: Option<String>,
    },
    /// An `fs.*` scope that reaches a trust path or the whole project.
    #[error(
        "{capability} = {item} reaches {trust}; no plugin may read or write the project root or \
         its trust paths (evolve.lock, concordia.toml, plugins/, .git/, .claude/, .concordia/, \
         .cargo/). Grant a narrower folder instead, e.g. {capability}=assets"
    )]
    TrustPath {
        /// The capability.
        capability: Capability,
        /// The refused item (`true` for the whole project).
        item: String,
        /// The trust path it reaches.
        trust: &'static str,
    },
    /// A scope item the capability cannot take.
    #[error("{capability} scope {item:?}: {reason}")]
    Invalid {
        /// The capability.
        capability: Capability,
        /// The rejected item.
        item: String,
        /// Why.
        reason: &'static str,
    },
}

/// How far a capability reaches: everything (`true`) or only the listed items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Everything (`true`).
    All,
    /// Only these directories, method globs or names.
    Only(Vec<String>),
}

impl Scope {
    /// Whether `self` reaches at least as far as `other`.
    pub fn covers(&self, other: &Scope) -> bool {
        match (self, other) {
            (Scope::All, _) => true,
            (Scope::Only(_), Scope::All) => false,
            (Scope::Only(mine), Scope::Only(theirs)) => theirs.iter().all(|t| mine.contains(t)),
        }
    }
}

impl Scope {
    /// Everything either scope reaches (lists are sorted and deduplicated).
    pub fn union(&self, other: &Scope) -> Scope {
        match (self, other) {
            (Scope::Only(mine), Scope::Only(theirs)) => sorted(mine.iter().chain(theirs)),
            _ => Scope::All,
        }
    }

    /// `self` without `other`'s items; `None` when nothing is left. Items cannot be taken out
    /// of `true`, which stays `true` (revoke the whole capability instead).
    pub fn without(&self, other: &Scope) -> Option<Scope> {
        match (self, other) {
            (_, Scope::All) => None,
            (Scope::All, Scope::Only(_)) => Some(Scope::All),
            (Scope::Only(mine), Scope::Only(theirs)) => {
                let left: Vec<String> = mine
                    .iter()
                    .filter(|i| !theirs.contains(i))
                    .cloned()
                    .collect();
                (!left.is_empty()).then_some(Scope::Only(left))
            }
        }
    }

    /// The CLI spelling after `=`: `true`, or the items joined by commas.
    pub fn cli_text(&self) -> String {
        match self {
            Scope::All => "true".to_owned(),
            Scope::Only(items) => items.join(","),
        }
    }
}

fn sorted<'a>(items: impl Iterator<Item = &'a String>) -> Scope {
    Scope::Only(
        items
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect(),
    )
}

/// Parses a CLI grant argument, `<capability>[=<item>,<item>…]` (`=true` for everything); a
/// directory's trailing `/` is dropped, and items come back sorted.
pub fn parse_grant(text: &str) -> Result<(Capability, Option<Scope>), CapabilityError> {
    let (name, items) = match text.split_once('=') {
        Some((name, items)) => (name, Some(items)),
        None => (text, None),
    };
    let capability: Capability = name.parse()?;
    let Some(items) = items else {
        return Ok((capability, None));
    };
    let scope = if items == "true" {
        Scope::All
    } else {
        let items: Vec<String> = items.split(',').map(|i| capability.normalize(i)).collect();
        sorted(items.iter())
    };
    capability.check_scope(&scope)?;
    Ok((capability, Some(scope)))
}

/// The `concordia plugin grant` line that grants `capability` with `scope` to `id`.
pub fn grant_line(id: &crate::PluginId, capability: Capability, scope: &Scope) -> String {
    match scope {
        Scope::All => format!("concordia plugin grant {id} {capability}"),
        Scope::Only(_) => format!(
            "concordia plugin grant {id} {capability}={}",
            scope.cli_text()
        ),
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scope::All => f.write_str("true"),
            Scope::Only(items) => write!(f, "{items:?}"),
        }
    }
}

impl Serialize for Scope {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Scope::All => s.serialize_bool(true),
            Scope::Only(items) => items.serialize(s),
        }
    }
}

/// A scope as written: `true`, `false` or a list.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawScope {
    Flag(bool),
    List(Vec<String>),
}

fn scope<'de, D: Deserializer<'de>>(
    d: D,
    capability: Capability,
) -> Result<Option<Scope>, D::Error> {
    let raw = RawScope::deserialize(d).map_err(|_| {
        serde::de::Error::custom(format!(
            "{capability} must be true, false or a list of strings"
        ))
    })?;
    let scope = match raw {
        RawScope::Flag(false) => return Ok(None),
        RawScope::Flag(true) => Scope::All,
        RawScope::List(items) => Scope::Only(items),
    };
    capability
        .check_scope(&scope)
        .map_err(serde::de::Error::custom)?;
    Ok(Some(scope))
}

macro_rules! scope_fn {
    ($name:ident, $cap:expr) => {
        fn $name<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Scope>, D::Error> {
            scope(d, $cap)
        }
    };
}

scope_fn!(fs_read, Capability::FsRead);
scope_fn!(fs_write, Capability::FsWrite);
scope_fn!(api_read, Capability::ApiRead);
scope_fn!(api_mutate, Capability::ApiMutate);
scope_fn!(assets_import, Capability::AssetsImport);
scope_fn!(net, Capability::Net);

/// `fs.read` / `fs.write`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FsCaps {
    /// `fs.read`: project-relative directories.
    #[serde(deserialize_with = "fs_read", skip_serializing_if = "Option::is_none")]
    pub read: Option<Scope>,
    /// `fs.write`: project-relative directories.
    #[serde(deserialize_with = "fs_write", skip_serializing_if = "Option::is_none")]
    pub write: Option<Scope>,
}

/// `api.read` / `api.mutate`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApiCaps {
    /// `api.read`: method globs.
    #[serde(deserialize_with = "api_read", skip_serializing_if = "Option::is_none")]
    pub read: Option<Scope>,
    /// `api.mutate`: method globs.
    #[serde(
        deserialize_with = "api_mutate",
        skip_serializing_if = "Option::is_none"
    )]
    pub mutate: Option<Scope>,
}

/// `assets.import`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AssetsCaps {
    /// `assets.import`: importer names.
    #[serde(
        deserialize_with = "assets_import",
        skip_serializing_if = "Option::is_none"
    )]
    pub import: Option<Scope>,
}

/// A set of capabilities with their scopes (`[capabilities]` or a lock entry's `grants`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capabilities {
    /// `fs.*`.
    #[serde(skip_serializing_if = "FsCaps::is_empty")]
    pub fs: FsCaps,
    /// `api.*`.
    #[serde(skip_serializing_if = "ApiCaps::is_empty")]
    pub api: ApiCaps,
    /// `assets.*`.
    #[serde(skip_serializing_if = "AssetsCaps::is_empty")]
    pub assets: AssetsCaps,
    /// `net`: hosts, or `true` (declared only in M6).
    #[serde(deserialize_with = "net", skip_serializing_if = "Option::is_none")]
    pub net: Option<Scope>,
}

impl FsCaps {
    fn is_empty(&self) -> bool {
        self.read.is_none() && self.write.is_none()
    }
}

impl ApiCaps {
    fn is_empty(&self) -> bool {
        self.read.is_none() && self.mutate.is_none()
    }
}

impl AssetsCaps {
    fn is_empty(&self) -> bool {
        self.import.is_none()
    }
}

impl Capabilities {
    /// The scope of `capability`, if any.
    pub fn get(&self, capability: Capability) -> Option<&Scope> {
        match capability {
            Capability::FsRead => self.fs.read.as_ref(),
            Capability::FsWrite => self.fs.write.as_ref(),
            Capability::ApiRead => self.api.read.as_ref(),
            Capability::ApiMutate => self.api.mutate.as_ref(),
            Capability::AssetsImport => self.assets.import.as_ref(),
            Capability::Net => self.net.as_ref(),
        }
    }

    /// Sets (or clears) the scope of `capability`.
    pub fn set(&mut self, capability: Capability, scope: Option<Scope>) {
        let slot = match capability {
            Capability::FsRead => &mut self.fs.read,
            Capability::FsWrite => &mut self.fs.write,
            Capability::ApiRead => &mut self.api.read,
            Capability::ApiMutate => &mut self.api.mutate,
            Capability::AssetsImport => &mut self.assets.import,
            Capability::Net => &mut self.net,
        };
        *slot = scope;
    }

    /// Whether nothing is declared or granted.
    pub fn is_empty(&self) -> bool {
        Capability::ALL.iter().all(|c| self.get(*c).is_none())
    }
}

/// A project-relative directory: `/`-separated, no `.`/`..`, not absolute; `*` only as a
/// trailing `/**` (the directory and everything below, which is what a WASI preopen grants).
fn check_relative_dir(item: &str) -> Result<(), &'static str> {
    if item.contains('\\') || item.contains(':') {
        return Err("use '/' separators and a project-relative path");
    }
    let dir = item.strip_suffix("/**").unwrap_or(item);
    if dir
        .split('/')
        .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err("must be a project-relative directory without empty, '.' or '..' parts");
    }
    if dir.contains('*') {
        return Err("a directory takes '*' only as a trailing \"/**\"");
    }
    Ok(())
}

/// Whether directory scope `declared` contains `granted` (itself or a subdirectory).
fn dir_covers(declared: &str, granted: &str) -> bool {
    let declared = declared.strip_suffix("/**").unwrap_or(declared);
    let granted = granted.strip_suffix("/**").unwrap_or(granted);
    granted == declared
        || granted
            .strip_prefix(declared)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// A method glob: lowercase letters, digits, `.`, `_`, `-` and `*`.
fn check_glob(item: &str) -> Result<(), &'static str> {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-*".contains(c);
    if item.is_empty() || !item.chars().all(ok) {
        return Err("must be a method glob such as \"scene.*\" or \"entity.get\"");
    }
    Ok(())
}

/// A non-blank name without whitespace.
fn check_name(item: &str) -> Result<(), &'static str> {
    if item.is_empty() || item.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("must be a non-empty name without spaces");
    }
    Ok(())
}
