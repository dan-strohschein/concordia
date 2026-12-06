//! The approval gate (D3, ADR-0141): a native plugin loads only when `evolve.lock` holds a
//! human approval of its exact current content hash.

use crate::{ApprovalReason, Lockfile, Verdict, content_hash};

use super::{HostError, PluginDir};

/// Hashes `plugin`'s directory and requires `lock`'s approval of that hash.
pub(super) fn require_approval(plugin: &PluginDir, lock: &Lockfile) -> Result<(), HostError> {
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

/// Why approval is needed, for the error message.
pub(super) fn describe(reason: &ApprovalReason) -> String {
    match reason {
        ApprovalReason::NotLocked => "it is not in evolve.lock".to_owned(),
        ApprovalReason::NotApproved => "it is locked but was never approved".to_owned(),
        ApprovalReason::HashChanged { approved, current } => {
            format!("its content changed since it was approved ({approved} -> {current})")
        }
    }
}
