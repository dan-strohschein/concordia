//! Skinned meshes and their players (since 1.12, M21 21.5): a `SkinnedMesh` with a skin lowers to
//! a `MeshRenderer` and `Skinned`; the `Animator` driving its skeleton puts its player on that
//! entity (`AnimGraphPlayer` for a controller, else `AnimPlayer` for a clip), the way a glTF
//! model's skinned entity plays. One animator drives a skeleton: a controller over a clip, then
//! the first in node order; the others are reported on their own nodes.

use std::collections::{BTreeMap, BTreeSet};

use concordia_anim::{AnimGraphPlayer, AnimPlayer};
use concordia_assets::{AssetRef, Skinned};

use super::anim::AnimRefs;
use super::assets::Assets;
use super::ctx::{Ctx, entry};
use super::entity::{Lowered, Named, named, not_mapped};
use super::flatten::FlatNode;
use crate::model::{IxAnimatorRef, IxComponent, IxMeshRef};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The animator that drives each skeleton of one scene or prefab.
pub(crate) struct Drivers<'n> {
    /// Skeleton id → the driving animator and its node.
    by_skeleton: BTreeMap<&'n str, (&'n str, &'n IxAnimatorRef)>,
    /// Skeletons some skinned mesh with a skin follows.
    followed: BTreeSet<&'n str>,
}

impl<'n> Drivers<'n> {
    /// The drivers of `nodes`.
    pub fn of(nodes: &'n [FlatNode]) -> Self {
        let mut by_skeleton: BTreeMap<&str, (&str, &IxAnimatorRef)> = BTreeMap::new();
        let mut followed = BTreeSet::new();
        for n in nodes {
            for c in &n.node.components {
                match c {
                    IxComponent::Animator(a) => {
                        let Some(s) = a.skeleton.as_ref().map(|s| s.as_str()) else {
                            continue;
                        };
                        let wins = by_skeleton
                            .get(s)
                            .is_none_or(|(_, held)| rank(a) > rank(held));
                        if wins {
                            by_skeleton.insert(s, (n.id.as_str(), a));
                        }
                    }
                    IxComponent::SkinnedMesh {
                        skeleton: Some(s),
                        skin: Some(_),
                        ..
                    } => {
                        followed.insert(s.as_str());
                    }
                    _ => {}
                }
            }
        }
        Self {
            by_skeleton,
            followed,
        }
    }

    /// The player the animator driving `skeleton` puts on a skinned entity, if any.
    fn player(&self, skeleton: Option<&str>, anim: &AnimRefs) -> Option<Named> {
        let (_, a) = self.by_skeleton.get(skeleton?)?;
        if let Some(graph) = a.controller.as_ref() {
            return anim
                .graphs
                .get(graph.as_str())
                .map(|g| named(AnimGraphPlayer::new(g.clone())));
        }
        let clip = anim.clips.get(a.clip.as_ref()?.as_str())?;
        Some(named(AnimPlayer {
            speed: a.speed as f32,
            looping: clip.looping,
            ..AnimPlayer::new(clip.asset.clone())
        }))
    }

    /// The animator on node `node`: placed on the skinned entities, or reported.
    pub fn animator(
        &self,
        node: &str,
        a: &IxAnimatorRef,
        anim: &AnimRefs,
        at: &SourceRef,
    ) -> Lowered {
        match self.problem(node, a, anim) {
            None => Lowered::Mapped(Vec::new()),
            Some((severity, message)) => not_mapped(entry(
                severity,
                ReportCategory::Animation,
                at.clone(),
                "Animator",
                message,
            )),
        }
    }

    /// Why the animator on `node` plays nothing, if it doesn't.
    fn problem(
        &self,
        node: &str,
        a: &IxAnimatorRef,
        anim: &AnimRefs,
    ) -> Option<(Severity, String)> {
        let Some(skeleton) = a.skeleton.as_ref().map(|s| s.as_str()) else {
            return Some((
                Severity::NeedsAgent,
                "the animator names no skeleton, so no skinned entity gets its player; kept in \
                 provenance"
                    .to_owned(),
            ));
        };
        if let Some((winner, held)) = self.by_skeleton.get(skeleton)
            && *winner != node
        {
            let severity = match rank(held) > rank(a) {
                true => Severity::Approximated,
                false => Severity::NeedsAgent,
            };
            return Some((
                severity,
                format!(
                    "skeleton {skeleton} is driven by {winner} (a graph over a clip, else the \
                     first); an entity plays one, so this animator's playback is kept in \
                     provenance"
                ),
            ));
        }
        if !self.followed.contains(skeleton) {
            return Some((
                Severity::NeedsAgent,
                format!("no skinned mesh follows skeleton {skeleton}; nothing plays"),
            ));
        }
        match (&a.controller, &a.clip) {
            (Some(g), _) if !anim.graphs.contains_key(g.as_str()) => Some((
                Severity::NeedsAgent,
                format!("graph {g} was not written (see its entry); nothing plays"),
            )),
            (None, Some(c)) if !anim.clips.contains_key(c.as_str()) => Some((
                Severity::NeedsAgent,
                format!("clip {c} was not imported (see its entry); nothing plays"),
            )),
            (None, None) => Some((
                Severity::Info,
                "the animator plays nothing from the start; its clips are imported".to_owned(),
            )),
            _ => None,
        }
    }
}

/// A controller drives before a clip.
fn rank(a: &IxAnimatorRef) -> u8 {
    match (&a.controller, &a.clip) {
        (Some(_), _) => 2,
        (None, Some(_)) => 1,
        (None, None) => 0,
    }
}

/// What a skinned mesh lowers with besides its mesh renderer.
pub(crate) struct SkinOf<'a> {
    /// The skin sub-asset.
    pub skin: Option<&'a IxMeshRef>,
    /// The skeleton it follows.
    pub skeleton: Option<&'a str>,
}

/// `Skinned` on the skin, and the driving animator's player; `None` if the skin doesn't resolve.
pub(crate) fn skin_components(
    of: &SkinOf<'_>,
    drivers: &Drivers<'_>,
    anim: &AnimRefs,
    assets: &Assets<'_>,
    ctx: &Ctx<'_>,
) -> Result<Vec<Named>, String> {
    let skin = of.skin.ok_or_else(|| {
        "the skinned mesh names no skin (a model's skin, or one held as data)".to_owned()
    })?;
    let id = assets
        .plain(ctx, skin.asset.as_str())
        .ok_or_else(|| format!("skin asset {} is not in the document", skin.asset))?;
    let skinned = Skinned {
        skin: AssetRef::Asset {
            id,
            sub: Some(skin.sub_path.clone()),
        },
    };
    let mut out = vec![named(skinned)];
    out.extend(drivers.player(of.skeleton, anim));
    Ok(out)
}
