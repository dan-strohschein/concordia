//! A player's clips by the names trees use (`name` in the default library, `library/name` in
//! others): glTF and FBX clips stay in their model (referenced by sub-path), resource clips are
//! sampled (`track`).

use std::collections::{BTreeMap, BTreeSet};

use concordia_interchange::{
    IxAnimation, IxAsset, IxAssetKind, IxId, IxMeshRef, ReportCategory, Severity,
};

use super::property::TrackRoot;
use super::track::{bone_track_nodes, sampled, written_loop};
use crate::instance::FlatProperty;
use crate::map::model_scene::MODEL_CLIP;
use crate::map::value::{file_id, number};
use crate::map::view::{MappedNode, NodeView};
use crate::map::world::res::Res;
use crate::text::GodotVariant;

/// The animation Godot treats as every track's reset value (and the additive reference).
pub const RESET: &str = "RESET";

/// The clips of one player, by name, with the assets they live in.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PlayerClips {
    /// Clips by name.
    pub clips: BTreeMap<String, IxAnimation>,
    /// The model files model clips come from.
    pub assets: Vec<IxAsset>,
    /// The nodes resource clips' bone tracks name, as written (M21 21.5).
    pub track_nodes: BTreeSet<String>,
    /// Animations the libraries hold that the import couldn't read or map (reported there).
    pub dropped: BTreeSet<String>,
}

impl PlayerClips {
    /// The clips by name, as the animator's script-facing clip ids (M21 21.39).
    pub fn ids(&self) -> BTreeMap<String, IxId> {
        self.clips
            .iter()
            .map(|(name, clip)| (name.clone(), clip.id.clone()))
            .collect()
    }
}

/// Whether `clip` keys node properties (so it plays without a skeleton).
pub(crate) fn keys_properties(clip: &IxAnimation) -> bool {
    clip.sampled
        .as_ref()
        .is_some_and(|s| !s.properties.is_empty())
}

/// Whether Godot's scene importer makes a model clip of this name loop: names that begin or end
/// with the token `loop` or `cycle` ("Importing 3D scenes", node type customization).
pub fn looping_by_name(name: &str) -> bool {
    ["loop", "cycle"]
        .iter()
        .any(|t| name.starts_with(t) || name.ends_with(t))
}

/// The clips of the `AnimationPlayer` (or mixer) `player`; problems are notes on `out`.
pub(crate) fn player_clips(player: &NodeView<'_>, out: &mut MappedNode) -> PlayerClips {
    let mut found = PlayerClips::default();
    let root = TrackRoot::of(player);
    for (prefix, lib, written) in libraries(player, out) {
        match player_library(player, written, lib) {
            Some(library) => library_clips(&library, prefix, &root, out, &mut found),
            None => out.note(
                Severity::Dropped,
                ReportCategory::Animation,
                &written.key,
                "library",
                format!("library {prefix:?} is not a resource the import can read"),
            ),
        }
    }
    found
}

/// The player property holding its libraries as one dictionary.
const LIBRARIES: &str = "libraries";
/// The per-library properties' prefix (`libraries/<name>`; `libraries/` is the default library).
const LIBRARY_PREFIX: &str = "libraries/";

/// The player's libraries as (name, value, the property that wrote it): the `libraries`
/// dictionary, and the one `libraries/<name>` property per library newer Godot writes instead.
fn libraries<'a>(
    player: &NodeView<'a>,
    out: &mut MappedNode,
) -> Vec<(&'a str, &'a GodotVariant, &'a FlatProperty)> {
    let mut found = Vec::new();
    for p in player.properties {
        if let Some(name) = p.key.strip_prefix(LIBRARY_PREFIX) {
            found.push((name, &p.value, p));
            continue;
        }
        if p.key != LIBRARIES {
            continue;
        }
        match &p.value {
            GodotVariant::Dictionary(e) | GodotVariant::TypedDictionary { entries: e, .. } => {
                found.extend(
                    e.iter()
                        .map(|(k, lib)| (k.as_str().unwrap_or_default(), lib, p)),
                );
            }
            _ => out.reject(
                ReportCategory::Animation,
                LIBRARIES,
                "libraries should be a dictionary of AnimationLibrary resources",
            ),
        }
    }
    found
}

/// The library `value` names, resolved in the file that wrote it (`written`).
fn player_library<'a>(
    player: &NodeView<'a>,
    written: &FlatProperty,
    value: &GodotVariant,
) -> Option<Res<'a>> {
    let GodotVariant::Resource(r) = value else {
        return None;
    };
    let file = player.ctx.sources.get(written.source.0)?;
    Res::from_resolved(&player.ctx.resolve(file, r)?, player.ctx)
}

fn library_clips(
    library: &Res<'_>,
    prefix: &str,
    root: &TrackRoot<'_, '_>,
    out: &mut MappedNode,
    found: &mut PlayerClips,
) {
    let Some(GodotVariant::Dictionary(data)) = library.get("_data") else {
        return;
    };
    for (key, value) in data {
        let Some(name) = key.as_str() else { continue };
        let full = match prefix {
            "" => name.to_owned(),
            p => format!("{p}/{name}"),
        };
        let Some(anim) = library.follow_value(value) else {
            out.note(
                Severity::Dropped,
                ReportCategory::Animation,
                "libraries",
                "animation",
                format!("animation {full} is not a resource the import can read"),
            );
            found.dropped.insert(full);
            continue;
        };
        match clip(&anim, &full, root, out, found) {
            Some(clip) => {
                found.clips.insert(full, clip);
            }
            None => {
                found.dropped.insert(full);
            }
        }
    }
}

/// One `Animation`: a model's clip by sub-path, or a resource's tracks sampled.
fn clip(
    anim: &Res<'_>,
    name: &str,
    root: &TrackRoot<'_, '_>,
    out: &mut MappedNode,
    found: &mut PlayerClips,
) -> Option<IxAnimation> {
    if let Some(sub) = anim.get(MODEL_CLIP).and_then(GodotVariant::as_str) {
        let asset = file_id(anim.file);
        found.assets.push(IxAsset {
            id: asset.clone(),
            path: anim.file.relative().to_owned(),
            kind: IxAssetKind::Model,
            generate_lods: None,
            generate_uv1: None,
            sample_rate: None,
        });
        let clip = sub.trim_start_matches("clip/");
        let looping =
            written_loop(anim, name, "libraries", out).unwrap_or_else(|| looping_by_name(clip));
        return Some(IxAnimation {
            id: anim.id(),
            name: name.to_owned(),
            source: Some(IxMeshRef {
                asset,
                sub_path: sub.to_owned(),
            }),
            // The model file's own length (Godot's importer: the last key), 0 when unknown.
            duration_s: anim.get("length").and_then(number).unwrap_or(0.0).max(0.0),
            looping,
            sampled: None,
        });
    }
    found.track_nodes.extend(bone_track_nodes(anim));
    sampled(anim, name, root, out)
}
