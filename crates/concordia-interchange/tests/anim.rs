//! Animation lowering (1.2, M5 5.5): sampled clips → `.clip.ron`, graphs → `.animgraph.ron` with
//! their clip placeholders resolved, rigs → `.rig.ron` on their model's skin.

mod common;

use std::collections::BTreeMap;

use common::*;
use concordia_assets::{AnimGraph, AnimNode, AssetRef, read_animgraph};
use concordia_interchange::*;

const DEST: &str = "imported/anim";

/// A two-frame sampled clip of bone `arm`.
fn sampled(name: &str) -> IxAnimation {
    IxAnimation {
        id: id(&format!("clip:{name}")),
        name: name.to_owned(),
        source: None,
        duration_s: 1.0,
        looping: true,
        sampled: Some(IxSampledClip {
            rate: 1,
            frames: 1,
            bones: BTreeMap::from([(
                "arm".to_owned(),
                IxBoneSamples {
                    translation: vec![[0.0, 1.0, 0.0], [0.0, 2.0, 0.0]],
                    rotation: Vec::new(),
                    scale: Vec::new(),
                },
            )]),
        }),
    }
}

/// A model asset and its clip `wave`.
fn model_clip(d: &mut IxDocument) -> IxAnimation {
    d.assets.push(IxAsset {
        id: id("model:hero"),
        path: "hero.glb".into(),
        kind: IxAssetKind::Model,
    });
    IxAnimation {
        id: id("clip:wave"),
        name: "wave".into(),
        source: Some(IxMeshRef {
            asset: id("model:hero"),
            sub_path: "clip/wave".into(),
        }),
        duration_s: 1.0,
        looping: false,
        sampled: None,
    }
}

/// One clip node playing animation `index` of the graph's list.
fn clip_graph(index: usize) -> AnimGraph {
    let mut g = AnimGraph::default();
    g.nodes.insert(
        "play".into(),
        AnimNode::Clip {
            clip: AssetRef::Builtin {
                kind: ANIMATION_REF_KIND.into(),
                name: index.to_string(),
            },
            looping: true,
        },
    );
    g.root = "play".into();
    g
}

fn lowered(d: &IxDocument) -> ImportPlan {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hero.glb"), b"glb").unwrap();
    lower(d, &opts(DEST, dir.path())).unwrap()
}

#[test]
fn sampled_clips_lower_to_clip_files() {
    let mut d = doc();
    d.animations.push(sampled("nod"));
    let plan = lowered(&d);
    let clip = concordia_anim::read_clip(text(&plan, "imported/anim/anim/nod.clip.ron")).unwrap();
    assert_eq!((clip.rate, clip.frames, clip.looping), (1, 1, true));
    assert_eq!(clip.bones["arm"].translation[1], [0.0, 2.0, 0.0]);
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("nod.clip.ron"))
        .unwrap();
    assert!(
        file.asset.is_some(),
        "the clip file is an asset with a deterministic id"
    );
    assert_eq!(lowered(&d).files, plan.files, "deterministic");
}

#[test]
fn graph_clip_placeholders_resolve_to_clip_assets() {
    let mut d = doc();
    let wave = model_clip(&mut d);
    d.animations.extend([sampled("nod"), wave]);
    for (name, index) in [("model", 1), ("sampled", 0)] {
        d.anim_graphs.push(IxAnimGraph {
            id: id(&format!("graph:{name}")),
            name: name.into(),
            graph: clip_graph(index),
            animations: vec![id("clip:nod"), id("clip:wave")],
        });
    }
    let plan = lowered(&d);
    let clip_of = |file: &str| {
        let g = read_animgraph(text(
            &plan,
            &format!("imported/anim/anim/{file}.animgraph.ron"),
        ))
        .unwrap();
        match &g.nodes["play"] {
            AnimNode::Clip { clip, .. } => clip.clone(),
            other => panic!("{other:?}"),
        }
    };
    let AssetRef::Asset { sub, .. } = clip_of("model") else {
        panic!()
    };
    assert_eq!(
        sub.as_deref(),
        Some("clip/wave"),
        "a model's clip by sub-path"
    );
    let AssetRef::Asset { sub, .. } = clip_of("sampled") else {
        panic!()
    };
    assert_eq!(
        sub.as_deref(),
        Some("clip/nod"),
        "a written clip's sub-asset"
    );
}

#[test]
fn graphs_naming_missing_clips_are_blocked_not_written() {
    let mut d = doc();
    d.anim_graphs.push(IxAnimGraph {
        id: id("graph:broken"),
        name: "broken".into(),
        graph: clip_graph(3),
        animations: vec![id("clip:nod")],
    });
    let plan = lowered(&d);
    assert!(
        !plan
            .files
            .iter()
            .any(|f| f.path.ends_with(".animgraph.ron"))
    );
    let e = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "graph:broken")
        .expect("reported");
    assert_eq!(e.severity, Severity::Blocked);
}

#[test]
fn rigs_lower_onto_their_models_skin() {
    let mut d = doc();
    model_clip(&mut d);
    use concordia_rig::format::{Axis, Input, Rig, Unit, Value};
    let rig = Rig {
        version: concordia_rig::format::FORMAT_VERSION,
        skeleton: "builtin:skin/unresolved".parse().unwrap(),
        params: BTreeMap::new(),
        controls: BTreeMap::new(),
        units: BTreeMap::from([(
            "solve".to_owned(),
            Unit::LookAt {
                chain: vec!["arm".into()],
                weights: vec![1.0],
                target: Input::Lit(Value::Vec3(concordia_core::math::Vec3::Z)),
                aim_axis: Axis::PosZ,
                up_axis: Axis::PosY,
                limit_deg: Input::Lit(Value::F32(180.0)),
            },
        )]),
        setup: Vec::new(),
        forward: vec!["solve".into()],
        backward: Vec::new(),
        symmetry: None,
    };
    d.rigs.push(IxRig {
        id: id("rig:look"),
        name: "look".into(),
        skin: IxMeshRef {
            asset: id("model:hero"),
            sub_path: "skin/0".into(),
        },
        rig,
    });
    let plan = lowered(&d);
    let written = concordia_rig::read_rig(text(&plan, "imported/anim/anim/look.rig.ron")).unwrap();
    let AssetRef::Asset { sub, .. } = &written.skeleton else {
        panic!("{}", written.skeleton)
    };
    assert_eq!(sub.as_deref(), Some("skin/0"));
}

#[test]
fn sampled_clips_normalize_with_the_document() {
    let mut d = doc();
    d.coordinate_system = IxCoordSys::UNREAL;
    d.animations.push(sampled("nod"));
    let n = normalize(d).unwrap();
    let t = &n.animations[0].sampled.as_ref().unwrap().bones["arm"].translation;
    let b = Basis::between(&IxCoordSys::UNREAL, &IxCoordSys::ENGINE).unwrap();
    assert_eq!(t[1], b.point([0.0, 2.0, 0.0]));
    assert_ne!(t[1], [0.0, 2.0, 0.0], "centimetres and Z up convert");
}
