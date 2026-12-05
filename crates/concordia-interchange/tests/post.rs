//! Post-processing lowering (M16 16.7c): the scene's highest-priority environment `post` goes
//! under each camera's own, weights below 1 are reported where they come from, and the physical
//! camera and depth of field lower onto the engine's `Camera`.

mod common;

use std::path::Path;

use common::*;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{Camera, ev100_from_camera};

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

/// A post that sets only bloom intensity `i` (a marker for which post won).
fn bloom(i: f64) -> IxPost {
    let mut p = IxPost::default();
    p.bloom.intensity = Some(i);
    p
}

fn environment(post: IxPost, priority: f64) -> IxComponent {
    IxComponent::Environment(IxEnvironment {
        fog: None,
        sky: None,
        post: Some(post),
        post_priority: priority,
    })
}

fn camera(post: Option<IxPost>) -> IxComponent {
    IxComponent::Camera(IxCamera {
        projection: IxProjection::Perspective {
            fov_y: 1.0,
            near: 0.1,
            far: 100.0,
        },
        priority: 0,
        post,
    })
}

/// A level of `nodes` (each `(id, component)`) under one root.
fn level(nodes: Vec<(&str, IxComponent)>) -> IxDocument {
    let mut d = doc();
    let mut all = vec![node("root", None)];
    all.extend(
        nodes
            .into_iter()
            .map(|(n, c)| with(node(n, Some("root")), c)),
    );
    d.scenes.push(scene("godot:level", all));
    d
}

/// The lowered plan and the level's one camera.
fn lowered(d: &IxDocument) -> (ImportPlan, Camera) {
    let plan = lower(d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(d, &plan);
    let mut cams =
        concordia_scene::read_components::<Camera>(text(&plan, SCENE), "Camera").unwrap();
    assert_eq!(cams.len(), 1, "one camera");
    let cam = cams.remove(0).1;
    (plan, cam)
}

/// The report entries of `feature`, as `object` names.
fn reported(plan: &ImportPlan, feature: &str) -> Vec<String> {
    plan.report
        .entries
        .iter()
        .filter(|e| e.feature == feature)
        .map(|e| e.source_ref.object.clone())
        .collect()
}

#[test]
fn highest_priority_environment_wins_and_others_are_shadowed() {
    let d = level(vec![
        ("high", environment(bloom(0.25), 2.0)),
        ("low", environment(bloom(0.75), 1.0)),
        ("eye", camera(None)),
    ]);
    let (plan, cam) = lowered(&d);
    assert!((cam.bloom.intensity - 0.25).abs() < 1e-6, "{:?}", cam.bloom);
    let shadowed = reported(&plan, "post_shadowed");
    assert_eq!(shadowed.len(), 1, "{shadowed:?}");
    assert!(shadowed[0].ends_with("low"), "{shadowed:?}");

    // The same with the order of the nodes swapped: priority, not order, decides.
    let d = level(vec![
        ("low", environment(bloom(0.75), 1.0)),
        ("high", environment(bloom(0.25), 2.0)),
        ("eye", camera(None)),
    ]);
    let (_, cam) = lowered(&d);
    assert!((cam.bloom.intensity - 0.25).abs() < 1e-6, "{:?}", cam.bloom);
}

#[test]
fn equal_priorities_keep_the_first_environment() {
    let d = level(vec![
        ("first", environment(bloom(0.25), 1.0)),
        ("second", environment(bloom(0.75), 1.0)),
        ("eye", camera(None)),
    ]);
    let (plan, cam) = lowered(&d);
    assert!(
        (cam.bloom.intensity - 0.25).abs() < 1e-6,
        "the first wins a tie: {:?}",
        cam.bloom
    );
    let shadowed = reported(&plan, "post_shadowed");
    assert!(
        shadowed.len() == 1 && shadowed[0].ends_with("second"),
        "{shadowed:?}"
    );
}

#[test]
fn weight_is_reported_where_it_comes_from() {
    // The environment's weight: reported once, at the environment, not again at the camera.
    let mut half = bloom(0.25);
    half.weight = 0.5;
    let d = level(vec![
        ("world", environment(half, 0.0)),
        ("eye", camera(None)),
    ]);
    let (plan, _) = lowered(&d);
    let at = reported(&plan, "post_weight");
    assert!(at.len() == 1 && at[0].ends_with("world"), "{at:?}");

    // The camera's own weight: reported at the camera.
    let own = IxPost {
        weight: 0.5,
        ..IxPost::default()
    };
    let d = level(vec![
        ("world", environment(bloom(0.25), 0.0)),
        ("eye", camera(Some(own))),
    ]);
    let (plan, cam) = lowered(&d);
    let at = reported(&plan, "post_weight");
    assert!(at.len() == 1 && at[0].ends_with("eye"), "{at:?}");
    assert!(
        (cam.bloom.intensity - 0.25).abs() < 1e-6,
        "the world's bloom stays under it"
    );
}

#[test]
fn physical_camera_lowers_through_ev100_from_camera() {
    let mut p = IxPost::default();
    p.exposure.camera = Some(IxPhysicalCamera {
        aperture: 8.0,
        shutter_s: 1.0 / 250.0,
        iso: 200.0,
    });
    let d = level(vec![("world", environment(p, 0.0)), ("eye", camera(None))]);
    let (_, cam) = lowered(&d);
    let want = ev100_from_camera(8.0, 1.0 / 250.0, 200.0).unwrap();
    assert!(
        (cam.exposure_ev100 - want).abs() < 1e-4,
        "{} vs {want}",
        cam.exposure_ev100
    );

    // EV100 is symmetric in shutter and ISO, so the order is pinned by which one is refused.
    let mut p = IxPost::default();
    p.exposure.camera = Some(IxPhysicalCamera {
        aperture: 8.0,
        shutter_s: 0.0,
        iso: 200.0,
    });
    let d = level(vec![("world", environment(p, 0.0)), ("eye", camera(None))]);
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let e = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "physical_exposure")
        .expect("an unusable physical camera is reported");
    assert_eq!(e.severity, Severity::Dropped);
    assert!(e.message.contains("shutter_s"), "{}", e.message);
}

#[test]
fn depth_of_field_enable_is_lowered_both_ways() {
    for on in [false, true] {
        let mut p = IxPost::default();
        p.depth_of_field.enabled = Some(on);
        p.depth_of_field.focus_distance = Some(5.0);
        let d = level(vec![("world", environment(p, 0.0)), ("eye", camera(None))]);
        let (_, cam) = lowered(&d);
        assert_eq!(cam.depth_of_field.enabled, on);
        assert!((cam.depth_of_field.focus_distance - 5.0).abs() < 1e-6);
    }
}
