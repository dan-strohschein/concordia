//! Bone attachments and material overlays (since 1.33, M21 21.39): a `BoneAttachment` lowers to
//! the engine's `BoneAttachment` following the bone of the entity that holds its skeleton's pose
//! (Unreal's socket attachment), and a `MaterialOverlay` to the engine's `MaterialOverlay`
//! (Unreal 5.1's Overlay Material).

use std::collections::BTreeMap;

use concordia_anim::BoneAttachment;
use concordia_assets::{AssetRef, MaterialOverlay};
use concordia_core::id::EntityId;

use super::ctx::entry;
use super::entity::{Lowered, named, not_mapped};
use super::flatten::FlatNode;
use super::skins::Drivers;
use crate::IxId;
use crate::model::IxBoneAttachment;
use crate::report::{ReportCategory, Severity, SourceRef};

/// The engine overlay for overlay material `material`, or a report when it didn't lower.
pub(crate) fn overlay(
    material: &IxId,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
) -> Lowered {
    match materials.get(material.as_str()) {
        Some(m) => Lowered::Mapped(vec![named(MaterialOverlay::new(m.clone()))]),
        None => not_mapped(entry(
            Severity::NeedsAgent,
            ReportCategory::Material,
            at.clone(),
            "MaterialOverlay",
            format!("overlay material {material} was not written (see its entry); no overlay"),
        )),
    }
}

/// The engine attachment of node `n` to bone `b.bone`: it follows the pose of the skinned entity
/// following its skeleton, named as its target unless that is its parent.
pub(crate) fn bone(
    b: &IxBoneAttachment,
    n: &FlatNode,
    drivers: &Drivers<'_>,
    ids: &BTreeMap<&str, EntityId>,
    at: &SourceRef,
) -> Lowered {
    let posed = b.skeleton.as_ref().and_then(|s| drivers.posed(s.as_str()));
    let target = match posed {
        Some(node) if Some(node) != n.parent.as_deref() => ids.get(node).copied(),
        _ => None,
    };
    let attachment = BoneAttachment {
        target,
        ..BoneAttachment::new(b.bone.clone())
    };
    match attachment.check() {
        Ok(()) => Lowered::Mapped(vec![named(attachment)]),
        Err(why) => not_mapped(entry(
            Severity::Blocked,
            ReportCategory::Animation,
            at.clone(),
            "BoneAttachment",
            why,
        )),
    }
}
