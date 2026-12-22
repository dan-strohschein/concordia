//! Animation lowering (1.4, M5 5.5): sampled clips → `.clip.ron`, graphs → `.animgraph.ron` with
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
            properties: Vec::new(),
            keyed: BTreeMap::new(),
        }),
    }
}

/// A model asset and its clip `wave`.
fn model_clip(d: &mut IxDocument) -> IxAnimation {
    d.assets.push(IxAsset {
        id: id("model:hero"),
        path: "hero.glb".into(),
        kind: IxAssetKind::Model,
        generate_lods: None,
        generate_uv1: None,
        sample_rate: None,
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
            start_position: 0.0,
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

/// A look-at rig on bone `arm` of `hero`'s skin, its weights `weights` (one per bone is valid).
fn look_rig(weights: Vec<f32>) -> IxRig {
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
                weights,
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
    IxRig {
        id: id("rig:look"),
        name: "look".into(),
        skin: IxMeshRef {
            asset: id("model:hero"),
            sub_path: "skin/0".into(),
        },
        rig,
    }
}

#[test]
fn rigs_lower_onto_their_models_skin() {
    let mut d = doc();
    model_clip(&mut d);
    d.rigs.push(look_rig(vec![1.0]));
    let plan = lowered(&d);
    let written = concordia_rig::read_rig(text(&plan, "imported/anim/anim/look.rig.ron")).unwrap();
    let AssetRef::Asset { sub, .. } = &written.skeleton else {
        panic!("{}", written.skeleton)
    };
    assert_eq!(sub.as_deref(), Some("skin/0"));
}

/// An invalid rig is reported, not written.
#[test]
fn invalid_rigs_are_blocked_not_written() {
    let mut d = doc();
    model_clip(&mut d);
    d.rigs.push(look_rig(vec![1.0, 1.0]));
    let plan = lowered(&d);
    assert!(!plan.files.iter().any(|f| f.path.ends_with(".rig.ron")));
    let e = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "rig:look")
        .expect("reported");
    assert_eq!(e.severity, Severity::Blocked, "{}", e.message);
}

/// Rotations and scales are written as sampled, then converted like translations.
#[test]
fn sampled_rotation_and_scale_lower_and_normalize() {
    let turned = |mut a: IxAnimation| {
        let bone = a.sampled.as_mut().unwrap().bones.get_mut("arm").unwrap();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        bone.rotation = vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, q, q]];
        bone.scale = vec![[1.0, 2.0, 3.0], [1.0, 2.0, 3.0]];
        a
    };
    let mut d = doc();
    d.animations.push(turned(sampled("nod")));
    let plan = lowered(&d);
    let clip = concordia_anim::read_clip(text(&plan, "imported/anim/anim/nod.clip.ron")).unwrap();
    assert_eq!(clip.bones["arm"].scale[1], [1.0, 2.0, 3.0]);
    assert_eq!(clip.bones["arm"].rotation.len(), 2);

    let mut d = doc();
    d.coordinate_system = IxCoordSys::UNREAL;
    d.animations.push(turned(sampled("nod")));
    let n = normalize(d).unwrap();
    let bone = &n.animations[0].sampled.as_ref().unwrap().bones["arm"];
    let b = Basis::between(&IxCoordSys::UNREAL, &IxCoordSys::ENGINE).unwrap();
    let q = std::f64::consts::FRAC_1_SQRT_2;
    assert_eq!(bone.rotation[1], b.rotation([0.0, 0.0, q, q]));
    assert_ne!(
        bone.rotation[1],
        [0.0, 0.0, q, q],
        "Z up turns become Y up turns"
    );
    assert_eq!(bone.scale[1], b.sizes([1.0, 2.0, 3.0]));
    assert_ne!(bone.scale[1], [1.0, 2.0, 3.0], "axes permute");
}

/// Normalizing from other axes reports that rigs keep the source's.
#[test]
fn normalize_reports_rigs_stay_in_source_axes() {
    let mut d = doc();
    d.coordinate_system = IxCoordSys::UNREAL;
    model_clip(&mut d);
    d.rigs.push(look_rig(vec![1.0]));
    let n = normalize(d).unwrap();
    let e: Vec<_> = n
        .report
        .entries
        .iter()
        .filter(|e| e.source_ref.object == "rig:look" && e.feature == "coordinate_system")
        .collect();
    assert_eq!(e.len(), 1, "{:?}", n.report.entries);
}

/// An additive one-shot's reference resolves like its clips.
#[test]
fn one_shot_references_resolve_to_clip_assets() {
    let mut d = doc();
    // RESET differs from nod (it doesn't loop): equal clips share one file since M21 21.5b.
    let reset = IxAnimation {
        looping: false,
        ..sampled("RESET")
    };
    d.animations.extend([sampled("nod"), reset]);
    let graph = read_animgraph(
        r#"(
            version: 2,
            parameters: {"fire": Trigger},
            nodes: {
                "base": Clip(clip: "builtin:animation/0"),
                "wave": Clip(clip: "builtin:animation/0", looping: false),
                "shot": OneShot(base: "base", shot: "wave", request: "fire", mix: Add,
                    reference: Some("builtin:animation/1")),
            },
            root: "shot",
        )"#,
    )
    .unwrap();
    d.anim_graphs.push(IxAnimGraph {
        id: id("graph:shot"),
        name: "shot".into(),
        graph,
        animations: vec![id("clip:nod"), id("clip:RESET")],
    });
    let plan = lowered(&d);
    let g = read_animgraph(text(&plan, "imported/anim/anim/shot.animgraph.ron")).unwrap();
    let AnimNode::OneShot {
        reference: Some(AssetRef::Asset { sub, .. }),
        ..
    } = &g.nodes["shot"]
    else {
        panic!("{:?}", g.nodes["shot"])
    };
    assert_eq!(sub.as_deref(), Some("clip/RESET"));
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

/// One linear track on `Body` keying `property` (`element`) from `a` to `b`.
fn param_track(
    property: IxAnimProperty,
    element: Option<u8>,
    a: Vec<f64>,
    b: Vec<f64>,
) -> IxPropertyTrack {
    let key = |time, v| IxPropertyKey {
        time,
        value: IxPropertyValue::Numbers(v),
        tangents: Vec::new(),
    };
    IxPropertyTrack {
        node: "Body".into(),
        property,
        element,
        interpolation: IxTrackInterpolation::Linear,
        angle: false,
        keys: vec![key(0.0, a), key(1.0, b)],
    }
}

fn parameter(name: &str, width: u8) -> IxAnimProperty {
    IxAnimProperty::MaterialParameter {
        name: name.into(),
        width,
    }
}

/// 1.20: a material-parameter track writes `MaterialParams`' value of that name (its variant by
/// width, one element by index); a bad name, width or element is reported and left out.
#[test]
fn material_parameter_tracks_lower_onto_material_params() {
    let mut d = doc();
    let mut clip = sampled("flash");
    let tracks = [
        param_track(
            parameter("albedo_color", 4),
            None,
            vec![0.0, 1.0, 0.0, 1.0],
            vec![1.0, 1.0, 0.0, 1.0],
        ),
        param_track(parameter("albedo_color", 4), Some(3), vec![1.0], vec![0.5]),
        param_track(parameter("pulse", 1), None, vec![0.0], vec![2.0]),
        param_track(parameter("bad name", 1), None, vec![0.0], vec![1.0]),
        param_track(parameter("wide", 5), None, vec![0.0; 5], vec![1.0; 5]),
        param_track(parameter("pulse", 1), Some(0), vec![0.0], vec![1.0]),
        param_track(parameter("tint", 3), Some(3), vec![0.0], vec![1.0]),
    ];
    clip.sampled.as_mut().unwrap().properties.extend(tracks);
    d.animations.push(clip);
    let plan = lowered(&d);
    let file = text(&plan, "imported/anim/anim/flash.clip.ron");
    for field in [
        "\"/values/albedo_color/Color\"",
        "\"/values/albedo_color/Color/3\"",
        "\"/values/pulse/Float\"",
    ] {
        assert!(file.contains(field), "{field}: {file}");
    }
    assert_eq!(file.matches("MaterialParams").count(), 3, "{file}");
    let dropped: Vec<&str> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.severity == Severity::Dropped && e.feature == "property_track")
        .map(|e| e.message.as_str())
        .collect();
    assert_eq!(dropped.len(), 4, "{dropped:?}");
    for needle in [
        "not a valid name",
        "5 numbers wide",
        "no element Some(0)",
        "no element Some(3)",
    ] {
        assert!(
            dropped.iter().any(|m| m.contains(needle)),
            "{needle}: {dropped:?}"
        );
    }
}
