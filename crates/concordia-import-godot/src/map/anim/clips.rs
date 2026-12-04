//! A player's clips by the names trees use (`name` in the default library, `library/name` in
//! others): glTF and FBX clips stay in their model (referenced by sub-path), resource clips are
//! sampled (`track`).

use std::collections::BTreeMap;

use concordia_interchange::{
    IxAnimation, IxAsset, IxAssetKind, IxMeshRef, ReportCategory, Severity,
};

use super::track::sampled;
use crate::map::model_scene::MODEL_CLIP;
use crate::map::resource::ResourceView;
use crate::map::value::file_id;
use crate::map::view::{MappedNode, NodeView};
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
    let Some(value) = player.get("libraries") else {
        return found;
    };
    let entries = match value {
        GodotVariant::Dictionary(e) | GodotVariant::TypedDictionary { entries: e, .. } => e,
        _ => {
            out.reject(
                ReportCategory::Animation,
                "libraries",
                "libraries should be a dictionary of AnimationLibrary resources",
            );
            return found;
        }
    };
    for (key, lib) in entries {
        let prefix = key.as_str().unwrap_or_default();
        let library = match lib {
            GodotVariant::Resource(_) => player_library(player, lib),
            _ => None,
        };
        match library {
            Some(library) => library_clips(&library, prefix, out, &mut found),
            None => out.note(
                Severity::Dropped,
                ReportCategory::Animation,
                "libraries",
                "library",
                format!("library {prefix:?} is not a resource the import can read"),
            ),
        }
    }
    found
}

/// The library `value` names, resolved in the file that wrote the player's `libraries`.
fn player_library<'a>(player: &NodeView<'a>, value: &GodotVariant) -> Option<ResourceView<'a>> {
    let p = player.property("libraries")?;
    let file = player.ctx.sources.get(p.source.0)?;
    let doc = player.ctx.library.scenes.get(file)?;
    let GodotVariant::Resource(r) = value else {
        return None;
    };
    ResourceView::of(
        crate::map::view::resolve(doc, file, r, player.ctx)?,
        player.ctx,
    )
}

fn library_clips(
    library: &ResourceView<'_>,
    prefix: &str,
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
        let Some(anim) = library.follow(value) else {
            out.note(
                Severity::Dropped,
                ReportCategory::Animation,
                "libraries",
                "animation",
                format!("animation {full} is not a resource the import can read"),
            );
            continue;
        };
        if let Some(clip) = clip(&anim, &full, out, found) {
            found.clips.insert(full, clip);
        }
    }
}

/// One `Animation`: a model's clip by sub-path, or a resource's tracks sampled.
fn clip(
    anim: &ResourceView<'_>,
    name: &str,
    out: &mut MappedNode,
    found: &mut PlayerClips,
) -> Option<IxAnimation> {
    if let Some(sub) = anim.get(MODEL_CLIP).and_then(GodotVariant::as_str) {
        let asset = file_id(anim.file);
        found.assets.push(IxAsset {
            id: asset.clone(),
            path: anim.file.relative().to_owned(),
            kind: IxAssetKind::Model,
        });
        return Some(IxAnimation {
            id: anim.id(),
            name: name.to_owned(),
            source: Some(IxMeshRef {
                asset,
                sub_path: sub.to_owned(),
            }),
            duration_s: 0.0,
            looping: looping_by_name(sub.trim_start_matches("clip/")),
            sampled: None,
        });
    }
    sampled(anim, name, out)
}
