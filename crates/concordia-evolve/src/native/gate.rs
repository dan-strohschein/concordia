//! The approval gate (D3, ADR-0141): a native plugin loads only when `evolve.lock` holds a
//! human approval of its exact current content hash.

use concordia_script_native::StagedLibrary;

use crate::hash::library_bytes_hash;
use crate::{ApprovalReason, HashError, Lockfile, PluginId, Verdict, content_hash};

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

/// Requires `lock`'s approval of the staged copy's bytes (their [`crate::library_hash`]), read
/// from the handle that wrote them.
pub(super) fn require_library(
    id: &PluginId,
    staged: &StagedLibrary,
    lock: &Lockfile,
) -> Result<(), HostError> {
    let bytes = staged.bytes().map_err(|source| HostError::Hash {
        id: id.clone(),
        source: HashError::Io {
            path: staged.path().to_owned(),
            source,
        },
    })?;
    let hash = library_bytes_hash(&bytes);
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
