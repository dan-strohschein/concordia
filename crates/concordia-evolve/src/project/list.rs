//! `concordia plugin list`: one row per `[plugins]` entry, sorted by id.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{PluginProject, read_manifest};
use crate::{
    Approval, ApprovalReason, Capability, ContentHash, ModuleDecl, ModuleKind, PluginId,
    PluginSource, Scope, Verdict, content_hash,
};

/// Whether a plugin may load, as far as approval goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalState {
    /// It has native or process modules and a human approved its current content.
    Approved,
    /// It has native or process modules that need a (new) human approval.
    NeedsApproval,
    /// It has no native or process modules (WASM ones run on grants instead).
    NotRequired,
    /// Its folder or manifest cannot be read.
    Unknown,
}

/// One row of `concordia plugin list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginRow {
    /// The plugin id.
    pub id: PluginId,
    /// The locked version, else the manifest's.
    pub version: Option<String>,
    /// Where it comes from.
    pub source: PluginSource,
    /// Whether the project loads it.
    pub enabled: bool,
    /// The locked content hash.
    pub hash: Option<ContentHash>,
    /// The approval state.
    pub approval: ApprovalState,
    /// Why approval is needed (`not_locked`, `not_approved`, `hash_changed`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    /// The recorded approval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved: Option<Approval>,
    /// Granted capabilities by dotted name.
    pub grants: BTreeMap<&'static str, Scope>,
}

impl PluginProject {
    /// Every `[plugins]` entry with its lock state, sorted by id.
    pub fn list(&self) -> Vec<PluginRow> {
        self.plugins
            .iter()
            .map(|(id, entry)| {
                let locked = self.lock.get(id);
                let dir = self.plugin_dir(&entry.source);
                let manifest = read_manifest(&dir).ok();
                let modules = locked
                    .map(|l| l.modules.clone())
                    .or_else(|| manifest.as_ref().map(|m| m.modules.clone()));
                let (approval, reason) = match modules {
                    None => (ApprovalState::Unknown, None),
                    Some(m) if !needs_approval(&m) => (ApprovalState::NotRequired, None),
                    Some(_) => match content_hash(&dir) {
                        Ok(hash) => {
                            approval_state(&self.lock.verdict_with(id, &hash, &self.first_party))
                        }
                        Err(_) => (ApprovalState::Unknown, None),
                    },
                };
                PluginRow {
                    id: id.clone(),
                    version: locked
                        .map(|l| l.version.to_string())
                        .or_else(|| manifest.map(|m| m.plugin.version.to_string())),
                    source: entry.source.clone(),
                    enabled: entry.enabled,
                    hash: locked.map(|l| l.hash.clone()),
                    approval,
                    reason,
                    approved: locked.and_then(|l| l.approved.clone()),
                    grants: locked.map(|l| grants(&l.grants)).unwrap_or_default(),
                }
            })
            .collect()
    }
}

/// Whether any module runs outside the sandbox (native or process), so needs approval (D3).
pub(super) fn needs_approval(modules: &[ModuleDecl]) -> bool {
    modules
        .iter()
        .any(|m| matches!(m.kind, ModuleKind::Native | ModuleKind::Process))
}

fn approval_state(verdict: &Verdict) -> (ApprovalState, Option<&'static str>) {
    match verdict {
        Verdict::Approved => (ApprovalState::Approved, None),
        Verdict::NeedsApproval { reason } => (
            ApprovalState::NeedsApproval,
            Some(match reason {
                ApprovalReason::NotLocked => "not_locked",
                ApprovalReason::NotApproved => "not_approved",
                ApprovalReason::HashChanged { .. } => "hash_changed",
                ApprovalReason::LibraryNotApproved => "library_not_approved",
                ApprovalReason::NotFirstParty => "not_first_party",
                ApprovalReason::LibraryChanged { .. } => "library_changed",
            }),
        ),
    }
}

fn grants(caps: &crate::Capabilities) -> BTreeMap<&'static str, Scope> {
    Capability::ALL
        .into_iter()
        .filter_map(|c| Some((c.as_str(), caps.get(c)?.clone())))
        .collect()
}
