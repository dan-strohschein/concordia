//! A graph case as engine content: its skeleton and clips as a skinned `.glb`
//! (`concordia_gen::glb::write_glb_model`, R19), imported by the glTF importer into a skeleton and
//! bound clips, and its graph through the `.animgraph.ron` text format.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use concordia_anim::{AnimError, BoundClip, BoundGraph, Skeleton};
use concordia_assets::{
    AnimGraph, AssetDb, AssetKind, AssetRef, ChannelPath, ClipData, Interpolation, SkinData,
    read_animgraph, write_animgraph,
};
use concordia_core::id::DeterministicIdGen;
use concordia_gen::glb::{GlbChannel, GlbClip, GlbJoint, GlbModel, GlbSkin, write_glb_model};
use concordia_import_gltf::GltfImporter;

use super::spec::{GraphSpec, TrackPath, TrackSpec};
use crate::rig_fixtures::{Bone, Character, Shape};

/// The `.glb`'s file name in its temporary project.
const FILE: &str = "oracle.glb";
/// Each bone's box (metres); the mesh only has to exist and be skinned.
const BOX: [f32; 3] = [0.05; 3];

/// A graph case imported and bound, ready to play.
pub struct Built {
    /// The skeleton, from the imported skin.
    pub skeleton: Skeleton,
    /// The graph, read back from its `.animgraph.ron` text.
    pub graph: AnimGraph,
    /// The graph bound to the skeleton and the imported clips.
    pub bound: BoundGraph,
    /// The `.glb`'s asset reference (the player's graph reference stands in for it).
    pub file: AssetRef,
}

/// Builds, imports and binds `spec` (already validated).
pub fn build(spec: &GraphSpec) -> Result<Built, String> {
    build_model(&glb(spec)?, |id| graph_through_text(spec, id))
}

/// Imports the skinned `.glb` `bytes` with the glTF importer and binds the graph `graph` makes
/// from its asset id to its skeleton (`skin/0`) and clips. Clip references bind by sub-path, so
/// a graph whose references name another id for the same model (an imported graph, M5 5.5)
/// binds too.
pub fn build_model(
    bytes: &[u8],
    graph: impl FnOnce(&str) -> Result<AnimGraph, String>,
) -> Result<Built, String> {
    let dir = tempfile::tempdir().map_err(|e| format!("temp dir: {e}"))?;
    std::fs::write(dir.path().join(FILE), bytes).map_err(|e| format!("write {FILE}: {e}"))?;
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(13)))
        .map_err(|e| format!("asset db: {e}"))?;
    db.register(Arc::new(GltfImporter));
    let report = db
        .import(Path::new(FILE))
        .map_err(|e| format!("import: {e}"))?;
    let id = report.id.to_string();
    let reference = |sub: &str| -> Result<AssetRef, String> {
        format!("asset:{id}#{sub}")
            .parse()
            .map_err(|e| format!("{sub}: {e}"))
    };
    let skin: SkinData = db
        .load(&reference("skin/0")?, AssetKind::Skin)
        .map_err(|e| format!("skin: {e}"))?;
    let prefab = concordia_import_model::load_prefab_doc(&mut db, &report)
        .map_err(|e| format!("prefab: {e}"))?;
    let skeleton = Skeleton::from_skin(&skin, &prefab).map_err(|e| format!("skeleton: {e}"))?;
    let graph = graph(&id)?;
    let mut clips = BTreeMap::new();
    for clip in graph.clips() {
        let AssetRef::Asset { sub: Some(sub), .. } = clip else {
            return Err(format!("clip {clip} names no sub-asset of the model"));
        };
        let data: ClipData = db
            .load(&reference(sub)?, AssetKind::Clip)
            .map_err(|e| format!("clip {clip}: {e}"))?;
        clips.insert(clip.clone(), data);
    }
    let bound = BoundGraph::bind(&graph, &skeleton, &mut |r| {
        let data = clips.get(r).ok_or_else(|| AnimError::ClipHeader {
            clip: r.to_string(),
            reason: "not in the oracle's .glb".to_owned(),
        })?;
        BoundClip::bind(data, &skeleton)
    })
    .map_err(|e| format!("bind: {e}"))?;
    let file = format!("asset:{id}").parse().map_err(|e| format!("{e}"))?;
    Ok(Built {
        skeleton,
        graph,
        bound,
        file,
    })
}

/// The graph written as `.animgraph.ron` and read back, as the importer reads it.
fn graph_through_text(spec: &GraphSpec, file: &str) -> Result<AnimGraph, String> {
    let graph = spec.anim_graph(file)?;
    let text = write_animgraph(&graph).map_err(|e| format!("write graph: {e}"))?;
    read_animgraph(&text).map_err(|e| format!("read graph back: {e}\n{text}"))
}

/// The case's skeleton and clips as `.glb` bytes.
pub fn glb(spec: &GraphSpec) -> Result<Vec<u8>, String> {
    let skin = skin(spec)?;
    let character = boxes(spec, &skin);
    let mesh = character.mesh().map_err(|e| format!("mesh: {e}"))?;
    let texture = character.texture();
    let clips = spec
        .clips
        .iter()
        .map(|c| GlbClip {
            name: c.name.clone(),
            channels: c.tracks.iter().map(|t| channel(spec, t)).collect(),
        })
        .collect::<Vec<_>>();
    write_glb_model(&GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: &clips,
        base_color: Some(&texture),
    })
    .map_err(|e| format!("glb: {e}"))
}

/// The skin: every bone's rest transform, inverse binds at rest.
fn skin(spec: &GraphSpec) -> Result<GlbSkin, String> {
    let joints = spec
        .skeleton
        .iter()
        .map(|b| GlbJoint {
            rotation: b.rotation,
            scale: b.scale,
            ..GlbJoint::new(
                &b.name,
                b.parent.as_deref().and_then(|p| spec.bone(p)),
                b.translation,
            )
        })
        .collect();
    GlbSkin::with_rest_inverse_binds(joints).map_err(|e| format!("skin: {e}"))
}

/// A small box at each bone's rest head, so the mesh is skinned to every bone.
fn boxes(spec: &GraphSpec, skin: &GlbSkin) -> Character {
    let mut character = Character::new("oracle", 0.6);
    for (bone, model) in spec.skeleton.iter().zip(skin.rest_models()) {
        let head = model.w_axis.truncate().as_vec3().to_array();
        character.bones.push(Bone {
            name: bone.name.clone(),
            parent: bone.parent.as_deref().and_then(|p| spec.bone(p)),
            head,
            shape: Shape::Box {
                center: head,
                size: BOX,
            },
        });
    }
    character
}

/// A track as a linear glTF channel.
fn channel(spec: &GraphSpec, track: &TrackSpec) -> GlbChannel {
    GlbChannel {
        joint: spec.bone(&track.bone).unwrap_or_default(),
        path: match track.path {
            TrackPath::Translation => ChannelPath::Translation,
            TrackPath::Rotation => ChannelPath::Rotation,
            TrackPath::Scale => ChannelPath::Scale,
        },
        interpolation: Interpolation::Linear,
        times: track.times.clone(),
        values: track.values.concat(),
    }
}
