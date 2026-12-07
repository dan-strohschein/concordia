//! `evolve.lock`: the project's resolved plugins, their content hashes, grants and approvals
//! (decision D3, ADR-0141). Canonical TOML, written only by [`Lockfile::to_text`].

mod write;

use std::collections::BTreeMap;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::suggest::{Problem, at_line, classify, hint, in_context};
use crate::{
    Capabilities, Capability, CapabilityError, ContentHash, EVOLVE_API_VERSION, ModuleDecl,
    PluginId, PluginManifest, PluginSource, Scope,
};

/// The lock format version this crate reads and writes.
pub const LOCK_FORMAT: u32 = 1;

/// A human's approval of one exact content hash (or, for a first-party plugin linked into the
/// engine, [`crate::FIRST_PARTY_APPROVER`]'s).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawApproval", into = "RawApproval")]
pub struct Approval {
    /// The approved hash.
    pub hash: ContentHash,
    /// Who approved it (`human:<name>`, or `engine:first-party`).
    pub by: String,
    /// When, in RFC 3339 UTC (`2026-12-05T12:00:00Z`).
    pub at: String,
    /// The approved native library's [`crate::library_hash`], when one was built: a native
    /// plugin loads only a copy with exactly this hash.
    pub library_hash: Option<ContentHash>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApproval {
    hash: ContentHash,
    by: String,
    at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    library_hash: Option<ContentHash>,
}

impl TryFrom<RawApproval> for Approval {
    type Error = LockError;

    fn try_from(raw: RawApproval) -> Result<Self, LockError> {
        if raw.by != crate::FIRST_PARTY_APPROVER {
            check_human(&raw.by)?;
        } else if raw.library_hash.is_some() {
            return Err(LockError::NotHuman { by: raw.by });
        }
        check_timestamp(&raw.at)?;
        Ok(Self {
            hash: raw.hash,
            by: raw.by,
            at: raw.at,
            library_hash: raw.library_hash,
        })
    }
}

impl From<Approval> for RawApproval {
    fn from(a: Approval) -> Self {
        Self {
            hash: a.hash,
            by: a.by,
            at: a.at,
            library_hash: a.library_hash,
        }
    }
}

/// One locked plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockEntry {
    /// The plugin id.
    pub id: PluginId,
    /// Its version.
    pub version: Version,
    /// Where it came from (a path, or git at a full revision).
    pub source: PluginSource,
    /// Its directory's content hash.
    pub hash: ContentHash,
    /// The Evolve API version it was resolved against.
    pub evolve_api: Version,
    /// Its dependencies at their resolved versions.
    #[serde(default)]
    pub dependencies: BTreeMap<PluginId, Version>,
    /// Its modules.
    #[serde(default)]
    pub modules: Vec<ModuleDecl>,
    /// The capabilities a user granted (WASM plugins get nothing else).
    #[serde(default)]
    pub grants: Capabilities,
    /// The project's reason for accepting a non-permissive licence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_override: Option<String>,
    /// The human approval of an exact hash (native plugins load only with a current one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<Approval>,
}

impl LockEntry {
    /// A fresh, unapproved entry with no grants.
    pub fn new(
        manifest: &PluginManifest,
        source: PluginSource,
        hash: ContentHash,
        dependencies: BTreeMap<PluginId, Version>,
    ) -> Self {
        Self {
            id: manifest.plugin.id.clone(),
            version: manifest.plugin.version.clone(),
            source,
            hash,
            evolve_api: EVOLVE_API_VERSION,
            dependencies,
            modules: manifest.modules.clone(),
            grants: Capabilities::default(),
            license_override: None,
            approved: None,
        }
    }

    /// Records the project's licence override reason.
    pub fn with_license_override(mut self, reason: impl Into<String>) -> Self {
        self.license_override = Some(reason.into());
        self
    }
}

/// Whether a plugin's current content is approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// A human approved exactly this hash.
    Approved,
    /// It must be (re-)approved before a native module loads.
    NeedsApproval {
        /// Why.
        reason: ApprovalReason,
    },
}

/// Why approval is needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalReason {
    /// The plugin is not in the lock.
    NotLocked,
    /// It is locked but was never approved.
    NotApproved,
    /// Its content changed since the approval.
    HashChanged {
        /// The approved hash.
        approved: ContentHash,
        /// The hash now.
        current: ContentHash,
    },
    /// The approval records no native library (it was approved before one was built).
    LibraryNotApproved,
    /// An `engine:first-party` approval of a plugin that isn't one of the engine's first-party
    /// plugins at its pinned hash.
    NotFirstParty,
    /// The native library isn't the one approved.
    LibraryChanged {
        /// The approved library hash.
        approved: ContentHash,
        /// The library hash now.
        current: ContentHash,
    },
}

/// A lockfile problem.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LockError {
    /// An unknown key or value.
    #[error(
        "evolve.lock{}: unknown key or value `{field}`{}",
        at_line(line),
        hint(suggestion)
    )]
    UnknownField {
        /// The unknown name.
        field: String,
        /// 1-based line.
        line: Option<usize>,
        /// The nearest valid name.
        suggestion: Option<String>,
    },
    /// Bad TOML or an invalid value.
    #[error("evolve.lock{}{}: {message}", at_line(line), in_context(context))]
    Invalid {
        /// 1-based line.
        line: Option<usize>,
        /// The offending line.
        context: Option<String>,
        /// What is wrong.
        message: String,
    },
    /// A format this crate does not read.
    #[error(
        "evolve.lock version {found} is not supported (this engine reads version {LOCK_FORMAT})"
    )]
    Format {
        /// The version in the file.
        found: u32,
    },
    /// The same id twice.
    #[error("evolve.lock lists {id} twice")]
    Duplicate {
        /// The id.
        id: PluginId,
    },
    /// The plugin is not locked.
    #[error("{id} is not in evolve.lock; add it with `concordia plugin add` first")]
    NotLocked {
        /// The id.
        id: PluginId,
    },
    /// Approval by someone other than a human.
    #[error(
        "approval by {by:?} refused: only a human (`human:<name>`) can approve a plugin, from the CLI"
    )]
    NotHuman {
        /// The actor text.
        by: String,
    },
    /// An engine approval of a plugin the engine doesn't link at that hash.
    #[error(
        "{id} is not a first-party plugin of this engine at its pinned hash; review it, then run \
         `concordia plugin approve {id}`"
    )]
    NotFirstParty {
        /// The plugin.
        id: PluginId,
    },
    /// A malformed approval time.
    #[error("approval time `at` = {at:?} must be RFC 3339 UTC, e.g. 2026-12-05T12:00:00Z")]
    Timestamp {
        /// The text.
        at: String,
    },
    /// `net`, which no one may grant in M6.
    #[error("{capability} cannot be granted in this version of Evolve (declared only)")]
    NotGrantable {
        /// The capability.
        capability: Capability,
    },
    /// A capability the manifest does not declare.
    #[error(
        "{id} does not declare {capability} in its evolve.toml [capabilities]; it cannot be granted"
    )]
    NotDeclared {
        /// The plugin.
        id: PluginId,
        /// The capability.
        capability: Capability,
    },
    /// A grant wider than the declaration.
    #[error(
        "{id}: granting {capability} = {granted} goes beyond the declared {capability} = {declared}"
    )]
    BeyondDeclared {
        /// The plugin.
        id: PluginId,
        /// The capability.
        capability: Capability,
        /// The requested grant.
        granted: Scope,
        /// The declared scope.
        declared: Scope,
    },
    /// A malformed scope.
    #[error(transparent)]
    Capability(#[from] CapabilityError),
}

impl From<Problem> for LockError {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Unknown {
                field,
                line,
                suggestion,
                ..
            } => LockError::UnknownField {
                field,
                line,
                suggestion,
            },
            Problem::Other {
                line,
                context,
                message,
            } => LockError::Invalid {
                line,
                context,
                message,
            },
        }
    }
}

/// The whole lockfile: entries by id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lockfile {
    entries: BTreeMap<PluginId, LockEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLock {
    version: u32,
    #[serde(default)]
    plugin: Vec<LockEntry>,
}

impl Lockfile {
    /// Parses an `evolve.lock`.
    pub fn parse(text: &str) -> Result<Self, LockError> {
        let raw: RawLock = toml::from_str(text).map_err(|e| LockError::from(classify(&e, text)))?;
        if raw.version != LOCK_FORMAT {
            return Err(LockError::Format { found: raw.version });
        }
        let mut lock = Self::default();
        for entry in raw.plugin {
            let id = entry.id.clone();
            if lock.entries.insert(id.clone(), entry).is_some() {
                return Err(LockError::Duplicate { id });
            }
        }
        Ok(lock)
    }

    /// The canonical text: a generated-file header, then entries sorted by id.
    pub fn to_text(&self) -> String {
        write::lock_text(self.entries.values())
    }

    /// `id`'s entry.
    pub fn get(&self, id: &PluginId) -> Option<&LockEntry> {
        self.entries.get(id)
    }

    /// Every entry, sorted by id.
    pub fn entries(&self) -> impl Iterator<Item = &LockEntry> {
        self.entries.values()
    }

    /// Inserts `entry`, replacing any entry for its id wholesale.
    pub fn insert(&mut self, entry: LockEntry) {
        self.entries.insert(entry.id.clone(), entry);
    }

    /// Re-locks `entry`, keeping a previous entry's approval (tied to the hash it approved, so a
    /// changed hash needs re-approval) and, only when its source and hash are unchanged, its
    /// grants; returns the grants it dropped (ADR-0141: grants are tied to content).
    pub fn upsert(&mut self, mut entry: LockEntry) -> Option<Capabilities> {
        let old = self.entries.remove(&entry.id);
        let mut dropped = None;
        if let Some(old) = old {
            entry.approved = old.approved;
            if old.source == entry.source && old.hash == entry.hash {
                entry.grants = old.grants;
            } else if !old.grants.is_empty() {
                dropped = Some(old.grants);
            }
        }
        self.insert(entry);
        dropped
    }

    /// Removes `id`'s entry.
    pub fn remove(&mut self, id: &PluginId) -> Option<LockEntry> {
        self.entries.remove(id)
    }

    /// Whether `id`'s `current` content hash is approved by a human (an engine approval never
    /// counts here: see [`Lockfile::verdict_with`]).
    pub fn verdict(&self, id: &PluginId, current: &ContentHash) -> Verdict {
        self.verdict_with(id, current, &crate::FirstParty::default())
    }

    /// [`Lockfile::verdict`], where an `engine:first-party` approval counts only for a plugin in
    /// `first_party` at its pinned hash.
    pub fn verdict_with(
        &self,
        id: &PluginId,
        current: &ContentHash,
        first_party: &crate::FirstParty,
    ) -> Verdict {
        let needs = |reason| Verdict::NeedsApproval { reason };
        let Some(entry) = self.entries.get(id) else {
            return needs(ApprovalReason::NotLocked);
        };
        match &entry.approved {
            None => needs(ApprovalReason::NotApproved),
            Some(a)
                if a.by == crate::FIRST_PARTY_APPROVER && !first_party.vouches_for(id, &a.hash) =>
            {
                needs(ApprovalReason::NotFirstParty)
            }
            Some(a) if a.hash == *current && entry.hash == *current => Verdict::Approved,
            Some(a) => needs(ApprovalReason::HashChanged {
                approved: a.hash.clone(),
                current: current.clone(),
            }),
        }
    }

    /// Whether `current`, the hash of the native library about to load, is the one a human
    /// approved (an engine approval covers linked code only, never a library).
    pub fn library_verdict(&self, id: &PluginId, current: &ContentHash) -> Verdict {
        let needs = |reason| Verdict::NeedsApproval { reason };
        let Some(entry) = self.entries.get(id) else {
            return needs(ApprovalReason::NotLocked);
        };
        match entry.approved.as_ref().map(|a| &a.library_hash) {
            None => needs(ApprovalReason::NotApproved),
            Some(_) if is_engine(entry.approved.as_ref()) => {
                needs(ApprovalReason::LibraryNotApproved)
            }
            Some(None) => needs(ApprovalReason::LibraryNotApproved),
            Some(Some(approved)) if approved == current => Verdict::Approved,
            Some(Some(approved)) => needs(ApprovalReason::LibraryChanged {
                approved: approved.clone(),
                current: current.clone(),
            }),
        }
    }

    fn entry_mut(&mut self, id: &PluginId) -> Result<&mut LockEntry, LockError> {
        self.entries
            .get_mut(id)
            .ok_or_else(|| LockError::NotLocked { id: id.clone() })
    }
}

/// Records that human `by` approved `id`'s locked hash at `at` (RFC 3339 UTC), with no native
/// library (one built later needs a new approval).
pub fn approve(lock: &mut Lockfile, id: &PluginId, by: &str, at: &str) -> Result<(), LockError> {
    record_approval(lock, id, by, at, None)
}

/// Records that human `by` approved `id`'s locked hash and its built native library, whose
/// [`crate::library_hash`] is `library`, at `at` (RFC 3339 UTC).
pub fn approve_with_library(
    lock: &mut Lockfile,
    id: &PluginId,
    by: &str,
    at: &str,
    library: ContentHash,
) -> Result<(), LockError> {
    record_approval(lock, id, by, at, Some(library))
}

/// Records the engine's approval ([`crate::FIRST_PARTY_APPROVER`]) of first-party plugin `id`
/// at `at`, refused unless `first_party` pins `id` at exactly its locked hash.
pub fn approve_first_party(
    lock: &mut Lockfile,
    id: &PluginId,
    at: &str,
    first_party: &crate::FirstParty,
) -> Result<(), LockError> {
    check_timestamp(at)?;
    let entry = lock.entry_mut(id)?;
    if !first_party.vouches_for(id, &entry.hash) {
        return Err(LockError::NotFirstParty { id: id.clone() });
    }
    entry.approved = Some(Approval {
        hash: entry.hash.clone(),
        by: crate::FIRST_PARTY_APPROVER.to_owned(),
        at: at.to_owned(),
        library_hash: None,
    });
    Ok(())
}

fn record_approval(
    lock: &mut Lockfile,
    id: &PluginId,
    by: &str,
    at: &str,
    library_hash: Option<ContentHash>,
) -> Result<(), LockError> {
    check_human(by)?;
    check_timestamp(at)?;
    let entry = lock.entry_mut(id)?;
    entry.approved = Some(Approval {
        hash: entry.hash.clone(),
        by: by.to_owned(),
        at: at.to_owned(),
        library_hash,
    });
    Ok(())
}

/// Grants `manifest`'s plugin `capability` with `scope`, within what it declares.
pub fn grant(
    lock: &mut Lockfile,
    manifest: &PluginManifest,
    capability: Capability,
    scope: Scope,
) -> Result<(), LockError> {
    let id = &manifest.plugin.id;
    let entry = lock.entry_mut(id)?;
    if !capability.grantable() {
        return Err(LockError::NotGrantable { capability });
    }
    capability.check_scope(&scope)?;
    let declared = manifest
        .capabilities
        .get(capability)
        .ok_or_else(|| LockError::NotDeclared {
            id: id.clone(),
            capability,
        })?;
    if !capability.covers(declared, &scope) {
        return Err(LockError::BeyondDeclared {
            id: id.clone(),
            capability,
            granted: scope,
            declared: declared.clone(),
        });
    }
    capability.check_trust(&scope)?;
    entry.grants.set(capability, Some(scope));
    Ok(())
}

/// Whether `approval` is the engine's (a first-party plugin's).
fn is_engine(approval: Option<&Approval>) -> bool {
    approval.is_some_and(|a| a.by == crate::FIRST_PARTY_APPROVER)
}

/// `human:<name>`, with a non-empty lowercase actor name.
fn check_human(by: &str) -> Result<(), LockError> {
    let name = by.strip_prefix("human:").unwrap_or_default();
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
    if name.is_empty() || !name.chars().all(ok) {
        return Err(LockError::NotHuman { by: by.to_owned() });
    }
    Ok(())
}

/// `YYYY-MM-DDTHH:MM:SSZ`.
fn check_timestamp(at: &str) -> Result<(), LockError> {
    const SHAPE: &[u8] = b"dddd-dd-ddTdd:dd:ddZ";
    let fits = at.len() == SHAPE.len()
        && at.bytes().zip(SHAPE).all(|(b, s)| match s {
            b'd' => b.is_ascii_digit(),
            other => b == *other,
        });
    if !fits {
        return Err(LockError::Timestamp { at: at.to_owned() });
    }
    Ok(())
}
