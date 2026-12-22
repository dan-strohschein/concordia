//! Skinned meshes and animators (1.12, M21 21.5): a `SkinnedMesh` with a skin lowers to a
//! `MeshRenderer` and `Skinned`; the animator driving its skeleton puts its player on it; a mesh
//! held as data is written as a skinned GLB with its skeleton and skin.

mod common;

use std::collections::BTreeMap;

use common::*;
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::*;

const DEST: &str = "imported/skins";
const SCENE: &str = "scene:level";
const SKELETON: &str = "skeleton:body";

/// A model asset with a clip `wave`.
fn model(d: &mut IxDocument) {
    d.assets.push(IxAsset {
        id: id("model:hero"),
        path: "hero.glb".into(),
        kind: IxAssetKind::Model,
        generate_lods: None,
        generate_uv1: None,
        sample_rate: None,
    });
    d.animations.push(IxAnimation {
        id: id("clip:wave"),
        name: "wave".into(),
        source: Some(IxMeshRef {
            asset: id("model:hero"),
            sub_path: "clip/wave".into(),
        }),
        duration_s: 1.0,
        looping: true,
        sampled: None,
    });
}

/// A skinned mesh of the model on skeleton [`SKELETON`].
fn model_mesh() -> IxComponent {
    IxComponent::SkinnedMesh {
        mesh: IxMeshRef {
            asset: id("model:hero"),
            sub_path: "mesh/body/0".into(),
        },
        materials: Vec::new(),
        skeleton: Some(id(SKELETON)),
        skin: Some(IxMeshRef {
            asset: id("model:hero"),
            sub_path: "skin/0".into(),
        }),
        binds: Vec::new(),
    }
}

/// An animator playing `clip` (or the graph `controller`) on [`SKELETON`].
fn animator(controller: Option<&str>, clip: Option<&str>) -> IxComponent {
    IxComponent::Animator(IxAnimatorRef {
        clip: clip.map(id),
        speed: 1.5,
        ..IxAnimatorRef::new(controller.map(id), Some(id(SKELETON)))
    })
}

fn lowered(d: &IxDocument) -> ImportPlan {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hero.glb"), b"glb").unwrap();
    lower(d, &opts(DEST, dir.path())).unwrap()
}

/// The lowered scene's entity named `name`, as JSON by component.
fn entity(plan: &ImportPlan, name: &str) -> serde_json::Value {
    let mut reg = registry();
    concordia_anim::register_types(&mut reg).unwrap();
    let text = text(plan, &format!("{DEST}/scenes/level.scene.ron"));
    let scene = concordia_scene::read_scene(text, &reg).unwrap();
    scene
        .entities
        .iter()
        .map(|e| {
            let all = e
                .components
                .iter()
                .map(|(k, v)| (k.clone(), v.to_json().unwrap()));
            serde_json::Value::Object(all.collect())
        })
        .find(|c| c["Name"] == serde_json::json!(name))
        .unwrap_or_else(|| panic!("no {name} in {text}"))
}

/// Entries on `object` of `severity`.
fn on<'p>(plan: &'p ImportPlan, object: &str, severity: Severity) -> Vec<&'p ReportEntry> {
    plan.report
        .entries
        .iter()
        .filter(|e| e.source_ref.object == object && e.severity == severity)
        .collect()
}

fn level(nodes: Vec<IxNode>) -> IxScene {
    let mut s = scene(SCENE, nodes);
    s.name = "level".into();
    s
}

#[test]
fn model_skinned_mesh_gets_skinned_and_the_clip_player() {
    let mut d = doc();
    model(&mut d);
    d.scenes.push(level(vec![
        node("root", None),
        with(node("root/body", Some("root")), model_mesh()),
        with(
            node("root/player", Some("root")),
            animator(None, Some("clip:wave")),
        ),
    ]));
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let body = entity(&plan, "body");
    assert!(body["MeshRenderer"].is_object(), "{body}");
    let skin = body["Skinned"]["skin"].as_str().unwrap();
    assert!(skin.ends_with("#skin/0"), "{skin}");
    let player = &body["AnimPlayer"];
    assert!(player["clip"].as_str().unwrap().ends_with("#clip/wave"));
    assert_eq!(player["speed"], 1.5);
    assert_eq!(player["looping"], true, "the clip's own loop mode");
    assert!(entity(&plan, "player").get("AnimPlayer").is_none());
    for object in ["root/body", "root/player"] {
        assert!(
            on(&plan, object, Severity::NeedsAgent).is_empty(),
            "{object}: {:?}",
            plan.report.entries
        );
    }
}

#[test]
fn hidden_and_inactive_skinned_meshes_keep_their_state_and_their_player() {
    let mut d = doc();
    model(&mut d);
    let mut body = with(node("root/body", Some("root")), model_mesh());
    body.visible = false;
    let mut rig = node("root/rig", None);
    rig.active = false;
    d.scenes.push(level(vec![
        node("root", None),
        body,
        rig,
        with(node("root/rig/arm", Some("root/rig")), model_mesh()),
        with(
            node("root/player", Some("root")),
            animator(None, Some("clip:wave")),
        ),
    ]));
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let body = entity(&plan, "body");
    assert!(
        body.get("Hidden").is_some() && body.get("Inactive").is_none(),
        "{body}"
    );
    assert!(
        body["Skinned"].is_object() && body["AnimPlayer"].is_object(),
        "{body}"
    );
    assert!(entity(&plan, "rig").get("Inactive").is_some());
    // The arm inherits the rig's state through `Parent` and is still skinned and driven.
    let arm = entity(&plan, "arm");
    assert!(
        arm.get("Inactive").is_none() && arm.get("Hidden").is_none(),
        "{arm}"
    );
    assert!(
        arm["Skinned"].is_object() && arm["AnimPlayer"].is_object(),
        "{arm}"
    );
}

#[test]
fn a_controller_drives_before_a_clip_and_the_first_before_the_rest() {
    let mut d = doc();
    model(&mut d);
    d.anim_graphs.push(IxAnimGraph {
        id: id("graph:moves"),
        name: "moves".into(),
        graph: one_clip_graph(),
        animations: vec![id("clip:wave")],
    });
    d.scenes.push(level(vec![
        node("root", None),
        with(node("root/body", Some("root")), model_mesh()),
        with(
            node("root/a", Some("root")),
            animator(None, Some("clip:wave")),
        ),
        with(
            node("root/b", Some("root")),
            animator(Some("graph:moves"), None),
        ),
        with(
            node("root/c", Some("root")),
            animator(Some("graph:moves"), None),
        ),
    ]));
    let plan = lowered(&d);
    let body = entity(&plan, "body");
    assert!(body["AnimGraphPlayer"]["graph"].is_string(), "{body}");
    assert!(body.get("AnimPlayer").is_none(), "one player per entity");
    let clip = on(&plan, "root/a", Severity::Approximated);
    assert_eq!(clip.len(), 1, "{:?}", plan.report.entries);
    assert!(
        clip[0].message.contains("driven by root/b"),
        "{}",
        clip[0].message
    );
    let second = on(&plan, "root/c", Severity::NeedsAgent);
    assert_eq!(second.len(), 1, "{:?}", plan.report.entries);
    assert!(on(&plan, "root/b", Severity::NeedsAgent).is_empty());
}

fn one_clip_graph() -> concordia_assets::AnimGraph {
    let mut g = concordia_assets::AnimGraph::default();
    g.nodes.insert(
        "play".into(),
        concordia_assets::AnimNode::Clip {
            clip: concordia_assets::AssetRef::Builtin {
                kind: ANIMATION_REF_KIND.into(),
                name: "0".into(),
            },
            looping: true,
            start_position: 0.0,
        },
    );
    g.root = "play".into();
    g
}

#[test]
fn animators_that_drive_nothing_are_reported_precisely() {
    let mut d = doc();
    model(&mut d);
    let lost = IxComponent::Animator(IxAnimatorRef {
        clip: Some(id("clip:wave")),
        ..IxAnimatorRef::new(None, None)
    });
    d.scenes.push(level(vec![
        node("root", None),
        with(node("root/lost", Some("root")), lost),
        with(
            node("root/alone", Some("root")),
            animator(None, Some("clip:wave")),
        ),
        with(node("root/missing", Some("root")), {
            let mut a = animator(None, Some("clip:nope"));
            if let IxComponent::Animator(r) = &mut a {
                r.skeleton = Some(id("skeleton:other"));
            }
            a
        }),
        with(node("root/follower", Some("root")), {
            let mut m = model_mesh();
            if let IxComponent::SkinnedMesh { skeleton, .. } = &mut m {
                *skeleton = Some(id("skeleton:other"));
            }
            m
        }),
        with(
            node("root/other", Some("root")),
            IxComponent::SkinnedMesh {
                mesh: IxMeshRef {
                    asset: id("model:hero"),
                    sub_path: "mesh/body/0".into(),
                },
                materials: Vec::new(),
                skeleton: Some(id("skeleton:other")),
                skin: None,
                binds: Vec::new(),
            },
        ),
    ]));
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let message = |object: &str| {
        let found = on(&plan, object, Severity::NeedsAgent);
        assert_eq!(found.len(), 1, "{object}: {:?}", plan.report.entries);
        found[0].message.clone()
    };
    assert!(message("root/lost").contains("names no skeleton"));
    assert!(message("root/alone").contains("no skinned mesh follows"));
    assert!(message("root/missing").contains("clip:nope"));
    let other = on(&plan, "root/other", Severity::Approximated);
    assert!(
        other.iter().any(|e| e.message.contains("names no skin")),
        "{other:?}"
    );
    assert!(
        entity(&plan, "other")["MeshRenderer"].is_object(),
        "drawn in its bind pose"
    );
}

/// Two bones up +Y (`root` at the origin, `tip` 1 above it) and their rests.
fn bar_skeleton() -> IxSkeleton {
    let rest = |parent: Option<u32>, y: f64| IxBoneRest {
        parent,
        transform: IxTrs {
            translation: [0.0, y, 0.0],
            ..IxTrs::IDENTITY
        },
    };
    IxSkeleton {
        id: id(SKELETON),
        name: "body".into(),
        source: None,
        bones: vec!["root".into(), "tip".into()],
        rests: vec![rest(None, 0.0), rest(Some(0), 1.0)],
        pose: Vec::new(),
    }
}

/// A two-quad bar (y 0..2), its bottom row on bind 0 and the rest on bind 1.
fn bar_mesh() -> IxMesh {
    let positions = vec![
        [-0.1, 0.0, 0.0],
        [0.1, 0.0, 0.0],
        [0.1, 1.0, 0.0],
        [-0.1, 1.0, 0.0],
        [0.1, 2.0, 0.0],
        [-0.1, 2.0, 0.0],
    ];
    let joints = vec![
        [0, 0, 0, 0],
        [0, 0, 0, 0],
        [1, 0, 0, 0],
        [1, 0, 0, 0],
        [1, 0, 0, 0],
        [1, 0, 0, 0],
    ];
    IxMesh {
        id: id("mesh:bar"),
        name: "bar".into(),
        geometry: IxMeshGeometry::Surfaces(vec![IxMeshSurface {
            positions,
            indices: vec![0, 1, 2, 0, 2, 3, 3, 2, 4, 3, 4, 5],
            joints,
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 6],
            ..IxMeshSurface::default()
        }]),
    }
}

fn bar_node(binds: Vec<IxSkinBind>) -> IxNode {
    with(
        node("root/bar", Some("root")),
        IxComponent::SkinnedMesh {
            mesh: IxMeshRef {
                asset: id("mesh:bar"),
                sub_path: String::new(),
            },
            materials: Vec::new(),
            skeleton: Some(id(SKELETON)),
            skin: None,
            binds,
        },
    )
}

/// A document with the bar on its skeleton, skinned by `binds`.
fn bar_doc(binds: Vec<IxSkinBind>) -> IxDocument {
    let mut d = doc();
    d.meshes.push(bar_mesh());
    d.skeletons.push(bar_skeleton());
    d.scenes
        .push(level(vec![node("root", None), bar_node(binds)]));
    d
}

fn glbs(plan: &ImportPlan) -> BTreeMap<&str, &[u8]> {
    plan.files
        .iter()
        .filter_map(|f| match &f.content {
            PlannedContent::Bytes(b) if f.path.ends_with(".glb") => {
                Some((f.path.as_str(), b.as_slice()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn data_meshes_on_a_skeleton_are_written_as_skinned_glbs() {
    let binds = vec![
        IxSkinBind {
            bone: "tip".into(),
            inverse_bind: None,
        },
        IxSkinBind {
            bone: "root".into(),
            inverse_bind: None,
        },
    ];
    let d = bar_doc(binds);
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let skinned: Vec<_> = glbs(&plan)
        .into_iter()
        .filter(|(p, _)| p.contains("_skinned"))
        .collect();
    assert_eq!(skinned.len(), 1, "{:?}", glbs(&plan).keys());
    let (_, bytes) = skinned[0];
    let doc = gltf::Gltf::from_slice(bytes).unwrap();
    let blob = doc.blob.clone().expect("a GLB's binary chunk");
    let skin = doc.skins().next().expect("a skin");
    let names: Vec<_> = skin
        .joints()
        .map(|j| j.name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["root", "tip"], "every bone, parents first");
    let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
    let reader = prim.reader(|_| Some(blob.as_slice()));
    let joints: Vec<[u16; 4]> = reader.read_joints(0).unwrap().into_u16().collect();
    // Bind 0 is `tip` (joint 1), bind 1 `root` (joint 0): the bottom row moved to `tip`.
    assert_eq!(joints[0][0], 1, "{joints:?}");
    let bar = entity(&plan, "bar");
    assert!(
        bar["Skinned"]["skin"]
            .as_str()
            .unwrap()
            .ends_with("#skin/0"),
        "{bar}"
    );
    assert!(
        bar["MeshRenderer"]["mesh"]
            .as_str()
            .unwrap()
            .ends_with("#mesh/mesh/0"),
        "{bar}"
    );
    assert!(on(&plan, "root/bar", Severity::NeedsAgent).is_empty());
    assert_eq!(lowered(&d).files, plan.files, "deterministic");
}

#[test]
fn skins_that_cant_be_written_draw_static_and_are_reported() {
    let cases = [
        (
            vec![IxSkinBind {
                bone: "elbow".into(),
                inverse_bind: None,
            }],
            "elbow",
        ),
        (
            vec![
                IxSkinBind {
                    bone: "tip".into(),
                    inverse_bind: Some(ident()),
                },
                IxSkinBind {
                    bone: "tip".into(),
                    inverse_bind: None,
                },
            ],
            "bound twice",
        ),
        (
            vec![IxSkinBind {
                bone: "root".into(),
                inverse_bind: None,
            }],
            "names joint 1",
        ),
    ];
    for (binds, why) in cases {
        let d = bar_doc(binds);
        let plan = lowered(&d);
        let skin: Vec<_> = plan
            .report
            .entries
            .iter()
            .filter(|e| e.feature == "mesh_skin")
            .collect();
        assert_eq!(skin.len(), 1, "{why}: {:?}", plan.report.entries);
        assert!(skin[0].message.contains(why), "{}", skin[0].message);
        assert!(glbs(&plan).keys().all(|p| !p.contains("_skinned")));
    }
    let mut d = bar_doc(Vec::new());
    d.skeletons[0].rests.clear();
    let plan = lowered(&d);
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "mesh_skin" && e.message.contains("0 rests")),
        "{:?}",
        plan.report.entries
    );
}

fn ident() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

#[test]
fn rests_and_inverse_binds_normalize_with_the_document() {
    let mut d = bar_doc(vec![IxSkinBind {
        bone: "tip".into(),
        inverse_bind: Some({
            let mut m = ident();
            m[13] = -1.0;
            m
        }),
    }]);
    d.coordinate_system = IxCoordSys {
        up: Axis::PosZ,
        forward: Axis::PosY,
        handedness: Handedness::Right,
        meters_per_unit: 0.01,
    };
    let n = normalize::normalize(d).unwrap();
    // The source's +Y is its forward axis: off the engine's up, a centimetre long.
    let length = |t: [f64; 3]| t.iter().map(|v| v * v).sum::<f64>().sqrt();
    let rest = n.skeletons[0].rests[1].transform.translation;
    assert!(
        rest[1].abs() < 1e-12 && (length(rest) - 0.01).abs() < 1e-12,
        "{rest:?}"
    );
    let IxComponent::SkinnedMesh { binds, .. } = &n.scenes[0].nodes[1].components[0] else {
        panic!()
    };
    let m = binds[0].inverse_bind.unwrap();
    let t = [m[12], m[13], m[14]];
    assert!(
        t[1].abs() < 1e-12 && (length(t) - 0.01).abs() < 1e-12,
        "{t:?}"
    );
}

#[test]
fn skeletons_nothing_names_are_reported_as_info() {
    let mut d = doc();
    d.skeletons.push(bar_skeleton());
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let found: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "skeleton")
        .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].severity, Severity::Info);
}

/// The model's body mesh named by its three surfaces (1.19).
fn three_surface_mesh() -> IxMesh {
    IxMesh {
        id: id("mesh:hero_body"),
        name: "hero_body".into(),
        geometry: IxMeshGeometry::Model {
            asset: id("model:hero"),
            surfaces: (0..3).map(|k| format!("mesh/body/{k}")).collect(),
        },
    }
}

fn body_ref() -> IxMeshRef {
    IxMeshRef {
        asset: id("mesh:hero_body"),
        sub_path: String::new(),
    }
}

/// An instanced model's mesh with several surfaces draws each (M21 cleanup; 21.5b drew the
/// first): the node draws surface 0 and a child per further surface draws its own; a skinned
/// one's children are skinned with the model's skin on the same skeleton.
#[test]
fn model_meshes_with_several_surfaces_draw_every_surface() {
    let mut d = doc();
    model(&mut d);
    d.meshes.push(three_surface_mesh());
    let skinned = match model_mesh() {
        IxComponent::SkinnedMesh { skeleton, skin, .. } => IxComponent::SkinnedMesh {
            mesh: body_ref(),
            materials: Vec::new(),
            skeleton,
            skin,
            binds: Vec::new(),
        },
        other => other,
    };
    d.scenes.push(level(vec![
        node("root", None),
        with(
            node("root/statue", Some("root")),
            IxComponent::MeshRenderer {
                mesh: body_ref(),
                materials: Vec::new(),
                cast_shadows: true,
            },
        ),
        with(node("root/body", Some("root")), skinned),
        with(
            node("root/player", Some("root")),
            animator(None, Some("clip:wave")),
        ),
    ]));
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let mesh_of = |name: &str| {
        entity(&plan, name)["MeshRenderer"]["mesh"]
            .as_str()
            .unwrap_or_else(|| panic!("{name} draws nothing"))
            .to_owned()
    };
    for owner in ["statue", "body"] {
        assert!(mesh_of(owner).ends_with("#mesh/body/0"), "{owner}");
        for k in 1..3 {
            let child = format!("{owner}_surface_{k}");
            assert!(
                mesh_of(&child).ends_with(&format!("#mesh/body/{k}")),
                "{child}"
            );
        }
    }
    for k in 1..3 {
        let child = entity(&plan, &format!("body_surface_{k}"));
        let skin = child["Skinned"]["skin"].as_str().unwrap_or_default();
        assert!(skin.ends_with("#skin/0"), "body_surface_{k}: {child}");
    }
    let approximated = on(&plan, "root/statue", Severity::Approximated)
        .into_iter()
        .chain(on(&plan, "root/body", Severity::Approximated));
    assert!(
        approximated
            .into_iter()
            .all(|e| e.feature != "mesh_surfaces"),
        "{:?}",
        plan.report.entries
    );
}

/// M21 21.87 (ADR-0514): an animator that starts nothing on a skeleton a graph drives applies
/// nothing, as in Godot (a tree's own player); it is mapped, and its clips join the skinned
/// entity's library after the driver's. A name the driver already holds for another clip is
/// reported.
#[test]
fn an_animator_that_starts_nothing_lends_its_clips_to_the_driven_entity() {
    let mut d = doc();
    model(&mut d);
    let mut nod = d.animations[0].clone();
    nod.id = id("clip:nod");
    nod.name = "nod".into();
    nod.source = Some(IxMeshRef {
        asset: id("model:hero"),
        sub_path: "clip/nod".into(),
    });
    d.animations.push(nod);
    d.anim_graphs.push(IxAnimGraph {
        id: id("graph:moves"),
        name: "moves".into(),
        graph: one_clip_graph(),
        animations: vec![id("clip:wave")],
    });
    let library = |clips: &[(&str, &str)]| {
        IxComponent::Animator(IxAnimatorRef {
            clips: clips
                .iter()
                .map(|(name, clip)| ((*name).to_owned(), id(clip)))
                .collect(),
            ..IxAnimatorRef::new(None, Some(id(SKELETON)))
        })
    };
    let IxComponent::Animator(mut tree) = animator(Some("graph:moves"), None) else {
        unreachable!()
    };
    tree.clips = BTreeMap::from([("wave".to_owned(), id("clip:wave"))]);
    d.scenes.push(level(vec![
        node("root", None),
        with(node("root/body", Some("root")), model_mesh()),
        with(
            node("root/player", Some("root")),
            library(&[("wave", "clip:wave"), ("nod", "clip:nod")]),
        ),
        with(node("root/tree", Some("root")), IxComponent::Animator(tree)),
        with(
            node("root/other", Some("root")),
            library(&[("wave", "clip:nod")]),
        ),
    ]));
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let body = entity(&plan, "body");
    assert!(body["AnimGraphPlayer"]["graph"].is_string(), "{body}");
    let clips = &body["ClipLibrary"]["clips"];
    assert!(
        clips["wave"].as_str().unwrap().ends_with("#clip/wave"),
        "{body}"
    );
    assert!(
        clips["nod"].as_str().unwrap().ends_with("#clip/nod"),
        "{body}"
    );
    for severity in [Severity::Approximated, Severity::NeedsAgent] {
        let player = on(&plan, "root/player", severity);
        assert!(player.is_empty(), "{player:?}");
    }
    let other = on(&plan, "root/other", Severity::Approximated);
    assert_eq!(other.len(), 1, "{:?}", plan.report.entries);
    assert!(
        other[0].message.contains("\"wave\""),
        "{}",
        other[0].message
    );
}

/// M21 21.98 (ADR-0533; Godot shows a `Skeleton3D`'s saved `bones/N/*` pose until something
/// animates it, Unreal a skeletal mesh's initial pose): a skeleton saved with `tip` bent away
/// from its rest gives the skinned mesh an `InitialPose` naming `tip` only (`root` is at rest).
#[test]
fn a_saved_pose_becomes_the_skinned_meshs_initial_pose() {
    let mut d = doc();
    model(&mut d);
    let mut skeleton = bar_skeleton();
    let mut tip = skeleton.rests[1].transform;
    let h = std::f64::consts::FRAC_1_SQRT_2;
    tip.rotation = [0.0, 0.0, h, h];
    skeleton.pose = vec![skeleton.rests[0].transform, tip];
    d.skeletons.push(skeleton);
    d.scenes.push(level(vec![
        node("root", None),
        with(node("root/body", Some("root")), model_mesh()),
    ]));
    let plan = lowered(&d);
    testing::assert_no_silent_drop(&d, &plan);
    let body = entity(&plan, "body");
    let bones = body["InitialPose"]["bones"]
        .as_array()
        .expect("an initial pose");
    assert_eq!(bones.len(), 1, "{body}");
    assert_eq!(bones[0]["bone"], "tip");
    let r = &bones[0]["transform"]["rotation"];
    assert!((r[2].as_f64().unwrap() - h).abs() < 1e-6, "{r}");
}
