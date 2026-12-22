//! Skinned meshes and their players (since 1.12, M21 21.5): a `SkinnedMesh` with a skin lowers to
//! a `MeshRenderer` and `Skinned`; the `Animator` driving its skeleton puts its player on that
//! entity (`AnimGraphPlayer` for a controller, else `AnimPlayer` for a clip), the way a glTF
//! model's skinned entity plays. One animator drives a skeleton: a controller over a clip, then
//! the first in node order. Every animator on the skeleton adds its clips to the entity's library
//! (the driver's first); one that starts nothing is mapped, the others are reported on their own
//! nodes (M21 21.87, ADR-0514).

use std::collections::{BTreeMap, BTreeSet};

use concordia_anim::{AnimGraphPlayer, AnimPlayer, ClipLibrary};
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
    /// Skeleton id → every animator naming it, with its node, in node order.
    on_skeleton: BTreeMap<&'n str, Vec<(&'n str, &'n IxAnimatorRef)>>,
    /// Skeletons some skinned mesh with a skin follows.
    followed: BTreeSet<&'n str>,
    /// Skeleton id → the first node whose skinned mesh follows it (where its pose lives).
    posed: BTreeMap<&'n str, &'n str>,
}

impl<'n> Drivers<'n> {
    /// The drivers of `nodes`.
    pub fn of(nodes: &'n [FlatNode]) -> Self {
        let mut by_skeleton: BTreeMap<&str, (&str, &IxAnimatorRef)> = BTreeMap::new();
        let mut on_skeleton: BTreeMap<&str, Vec<(&str, &IxAnimatorRef)>> = BTreeMap::new();
        let mut followed = BTreeSet::new();
        let mut posed = BTreeMap::new();
        for n in nodes {
            for c in &n.node.components {
                match c {
                    IxComponent::Animator(a) => {
                        let Some(s) = a.skeleton.as_ref().map(|s| s.as_str()) else {
                            continue;
                        };
                        on_skeleton.entry(s).or_default().push((n.id.as_str(), a));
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
                        posed.entry(s.as_str()).or_insert(n.id.as_str());
                    }
                    _ => {}
                }
            }
        }
        Self {
            by_skeleton,
            on_skeleton,
            followed,
            posed,
        }
    }

    /// The node whose skinned mesh holds `skeleton`'s pose, if any (M21 21.39).
    pub fn posed(&self, skeleton: &str) -> Option<&'n str> {
        self.posed.get(skeleton).copied()
    }

    /// The player of the animator driving `skeleton` and the clip library of every animator on
    /// it, which a skinned entity gets.
    fn players(&self, skeleton: Option<&str>, anim: &AnimRefs) -> Vec<Named> {
        let Some((s, (_, a))) = skeleton.and_then(|s| self.by_skeleton.get_key_value(s)) else {
            return Vec::new();
        };
        player_of(a, anim)
            .into_iter()
            .chain(library_of(self.libraries(s), anim))
            .collect()
    }

    /// The animators whose clips make `skeleton`'s library: the driver first, then the rest in
    /// node order.
    fn libraries(&self, skeleton: &str) -> impl Iterator<Item = &'n IxAnimatorRef> + '_ {
        let driver = self.by_skeleton.get(skeleton).copied();
        let rest = self
            .on_skeleton
            .get(skeleton)
            .into_iter()
            .flatten()
            .copied();
        driver
            .into_iter()
            .chain(rest.filter(move |(node, _)| driver.is_none_or(|d| d.0 != *node)))
            .map(|(_, a)| a)
    }

    /// The animator on node `node`: placed on the skinned entities, or reported. One that drives
    /// no skeleton plays on its own entity (since 1.17), where only its clips' property tracks
    /// animate, resolved from there or its nearest ancestor that has their paths.
    pub fn animator(
        &self,
        node: &str,
        a: &IxAnimatorRef,
        anim: &AnimRefs,
        at: &SourceRef,
    ) -> Lowered {
        match self.problem(node, a, anim) {
            None if a.skeleton.is_none() => Lowered::Mapped(
                player_of(a, anim)
                    .into_iter()
                    .chain(library_of([a], anim))
                    .collect(),
            ),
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
        match a.skeleton.as_ref().map(|s| s.as_str()) {
            Some(skeleton) => self.skeleton_problem(node, a, skeleton),
            // A player keying only node properties plays on its own node (M21 21.20).
            None if keys_properties(a, anim) => None,
            None => Some((
                Severity::NeedsAgent,
                "the animator names no skeleton, so no skinned entity gets its player; kept in \
                 provenance"
                    .to_owned(),
            )),
        }
        .or_else(|| playback_problem(a, anim))
    }

    /// Why the animator `a` on `node` doesn't drive `skeleton`, if it doesn't: another drives it,
    /// or no skinned mesh follows it.
    fn skeleton_problem(
        &self,
        node: &str,
        a: &IxAnimatorRef,
        skeleton: &str,
    ) -> Option<(Severity, String)> {
        if let Some((winner, held)) = self.by_skeleton.get(skeleton)
            && *winner != node
        {
            // One that starts nothing applies nothing, as in Godot; its clips join the library.
            if rank(a) == 0 {
                return self.shadowed(a, skeleton);
            }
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
        None
    }

    /// Why the clips of `a`, which starts nothing, aren't all in `skeleton`'s library by their
    /// names, if they aren't: an earlier animator holds a different clip under a name.
    fn shadowed(&self, a: &IxAnimatorRef, skeleton: &str) -> Option<(Severity, String)> {
        let mut held: BTreeMap<&str, &str> = BTreeMap::new();
        for other in self.libraries(skeleton) {
            if std::ptr::eq(other, a) {
                break;
            }
            for (name, id) in &other.clips {
                held.entry(name.as_str()).or_insert(id.as_str());
            }
        }
        let lost: Vec<&str> = a
            .clips
            .iter()
            .filter(|(name, id)| held.get(name.as_str()).is_some_and(|h| *h != id.as_str()))
            .map(|(name, _)| name.as_str())
            .collect();
        (!lost.is_empty()).then(|| {
            (
                Severity::Approximated,
                format!(
                    "the animator starts nothing; its clips join skeleton {skeleton}'s library, \
                     where an earlier animator's clips already hold the names {lost:?}"
                ),
            )
        })
    }
}

/// Why the animator `a` plays nothing, if it doesn't: its graph or clip didn't lower, or it
/// names neither.
fn playback_problem(a: &IxAnimatorRef, anim: &AnimRefs) -> Option<(Severity, String)> {
    {
        match (&a.controller, &a.clip) {
            (Some(g), _) if !anim.graphs.contains_key(g.as_str()) => Some((
                Severity::NeedsAgent,
                format!("graph {g} was not written (see its entry); nothing plays"),
            )),
            (None, Some(c)) if !anim.clips.contains_key(c.as_str()) => Some((
                Severity::NeedsAgent,
                format!("clip {c} was not imported (see its entry); nothing plays"),
            )),
            (None, None) if a.clips.is_empty() => Some((
                Severity::Info,
                "the animator plays nothing from the start; its clips are imported".to_owned(),
            )),
            _ => None,
        }
    }
}

/// The engine player of `a`: a graph player for its controller, else a clip player for its clip.
fn player_of(a: &IxAnimatorRef, anim: &AnimRefs) -> Option<Named> {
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

/// The clips `animators` name for scripts, as one `ClipLibrary` (M21 21.39; the first clip for a
/// name wins, M21 21.87); `None` when they name none that were imported.
fn library_of<'a>(
    animators: impl IntoIterator<Item = &'a IxAnimatorRef>,
    anim: &AnimRefs,
) -> Option<Named> {
    let mut clips: BTreeMap<String, AssetRef> = BTreeMap::new();
    for a in animators {
        for (name, id) in &a.clips {
            if let Some(clip) = anim.clips.get(id.as_str()) {
                clips
                    .entry(name.clone())
                    .or_insert_with(|| clip.asset.clone());
            }
        }
    }
    (!clips.is_empty()).then(|| {
        named(ClipLibrary {
            clips,
            ..ClipLibrary::default()
        })
    })
}

/// Whether what `a` plays keys node properties; for one that starts nothing, whether a clip of
/// its library does (M21 21.87).
fn keys_properties(a: &IxAnimatorRef, anim: &AnimRefs) -> bool {
    match a.controller.as_ref().or(a.clip.as_ref()) {
        Some(id) => anim.keys_properties.contains(id.as_str()),
        None => a
            .clips
            .values()
            .any(|id| anim.keys_properties.contains(id.as_str())),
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

/// `Skinned` on the skin, the skeleton's saved pose (M21 21.98) and the driving animator's
/// player; an error if the skin doesn't resolve.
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
    if let Some(pose) = of.skeleton.and_then(|s| anim.initial_poses.get(s)) {
        out.push(named(pose.clone()));
    }
    out.extend(drivers.players(of.skeleton, anim));
    Ok(out)
}
