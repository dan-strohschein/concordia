//! The approval gate (D3, ADR-0141): a native plugin loads only when `evolve.lock` holds a
//! human approval of its exact current content hash.

use std::path::Path;

use crate::{ApprovalReason, Lockfile, PluginId, Verdict, content_hash, library_hash};

use super::{HostError, PluginDir};

/// Hashes `plugin`'s directory and requires `lock`'s approval of that hash.
pub(crate) fn require_approval(plugin: &PluginDir, lock: &Lockfile) -> Result<(), HostError> {
    let id = plugin.id();
    let hash = content_hash(&plugin.dir).map_err(|source| HostError::Hash {
        id: id.clone(),
        source,
    })?;
    match lock.verdict(id, &hash) {
        Verdict::Approved => Ok(()),
        Verdict::NeedsApproval { reason } => Err(HostError::NotApproved {
            id: id.clone(),
            reason,
        }),
    }
}

/// Requires `lock`'s approval of the library copy at `copy` (its [`library_hash`]).
pub(super) fn require_library(
    id: &PluginId,
    copy: &Path,
    lock: &Lockfile,
) -> Result<(), HostError> {
    let hash = library_hash(copy).map_err(|source| HostError::Hash {
        id: id.clone(),
        source,
    })?;
    match lock.library_verdict(id, &hash) {
        Verdict::Approved => Ok(()),
        Verdict::NeedsApproval { reason } => Err(HostError::NotApproved {
            id: id.clone(),
            reason,
        }),
    }
}

/// Why approval is needed, for the error message.
pub(super) fn describe(reason: &ApprovalReason) -> String {
    match reason {
        ApprovalReason::NotLocked => "it is not in evolve.lock".to_owned(),
        ApprovalReason::NotApproved => "it is locked but was never approved".to_owned(),
        ApprovalReason::HashChanged { approved, current } => {
            format!("its content changed since it was approved ({approved} -> {current})")
        }
        ApprovalReason::NotFirstParty => {
            "its engine approval is not for a first-party plugin of this engine".to_owned()
        }
        ApprovalReason::LibraryNotApproved => {
            "its approval covers no built library (build it, then approve again)".to_owned()
        }
        ApprovalReason::LibraryChanged { approved, current } => format!(
            "its native library is not the one approved ({approved} -> {current}); \
             review the build, then approve again"
        ),
    }
}
