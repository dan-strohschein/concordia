//! Perf scenes: validated text, and a camera path the measured frames move along (M4 4.1a).

use concordia_perf::{CameraKey, PerfScene};

const TEXT: &str = r#"PerfScene(
    project: "../../../examples/m1-physics-stack",
    scene: "scenes/stack.scene.ron",
    width: 1280,
    height: 720,
    warmup_frames: 120,
    frames: 300,
    fov_y: 0.9,
    path: [
        (eye: (0.0, 2.0, 10.0), target: (0.0, 1.0, 0.0)),
        (eye: (10.0, 2.0, 0.0), target: (0.0, 1.0, 0.0)),
        (eye: (0.0, 6.0, -10.0), target: (0.0, 1.0, 0.0)),
    ],
)"#;

#[test]
fn perf_scene_reads_and_rejects_bad_values() {
    let scene = PerfScene::read(TEXT).expect("reads");
    assert_eq!(
        (scene.width, scene.frames, scene.path.len()),
        (1280, 300, 3)
    );
    for (from, to, why) in [
        ("frames: 300", "frames: 0", "frames"),
        ("width: 1280", "width: 0", "size"),
        ("fov_y: 0.9", "fov_y: 3.5", "fov_y"),
        ("warmup_frames: 120", "warmup: 120", "unknown field"),
    ] {
        let bad = TEXT.replace(from, to);
        let err = PerfScene::read(&bad).expect_err(why);
        assert!(
            err.to_string().contains(why) || why == "unknown field",
            "{why}: {err}"
        );
    }
    let no_path = TEXT.split("path:").next().unwrap().to_owned() + "path: [],\n)";
    let err = PerfScene::read(&no_path).expect_err("an empty path");
    assert!(err.to_string().contains("path"), "{err}");
}

#[test]
fn measured_frames_move_evenly_through_the_keys() {
    let scene = PerfScene::read(TEXT).unwrap();
    let pose = |i| scene.pose(i, 5);
    let key = |eye: [f32; 3]| CameraKey {
        eye,
        target: [0.0, 1.0, 0.0],
    };
    assert_eq!(pose(0), key([0.0, 2.0, 10.0]), "starts on the first key");
    assert_eq!(pose(1), key([5.0, 2.0, 5.0]), "halfway to the second");
    assert_eq!(pose(2), key([10.0, 2.0, 0.0]));
    assert_eq!(pose(4), key([0.0, 6.0, -10.0]), "ends on the last key");
    assert_eq!(
        scene.pose(0, 1),
        key([0.0, 2.0, 10.0]),
        "one frame: the first key"
    );
}

/// A perf scene may set the sun's shadow technique (M4 4.7); absent, the project's setting stands.
#[test]
fn perf_scene_reads_an_optional_shadow_technique() {
    use concordia_render::vsm::ShadowTechnique;
    assert_eq!(PerfScene::read(TEXT).unwrap().shadows, None);
    let with = TEXT.replace("fov_y: 0.9,", "fov_y: 0.9,\n    shadows: Some(vsm),");
    let scene = PerfScene::read(&with).expect("reads");
    assert_eq!(scene.shadows, Some(ShadowTechnique::vsm));
}

/// A perf scene may set the temporal resolve (4.6 plan Q13); absent, the project's setting stands.
#[test]
fn perf_scene_reads_an_optional_temporal_setting() {
    use concordia_render::temporal::TemporalBackend;
    assert_eq!(PerfScene::read(TEXT).unwrap().temporal, None);
    let with = |t: &str| TEXT.replace("fov_y: 0.9,", &format!("fov_y: 0.9,\n    temporal: {t},"));
    let scene = PerfScene::read(&with("Some((backend: own, upscale: 1.5))")).expect("reads");
    let t = scene.temporal.expect("a temporal setting");
    assert_eq!((t.backend, t.upscale), (TemporalBackend::own, 1.5));
    let err = PerfScene::read(&with("Some((backend: own, upscale: 3.0))")).expect_err("3×");
    assert!(err.to_string().contains("upscale"), "{err}");
}

/// A perf scene may set GI's technique and tier (M9 9.10: each tier is measured); absent, the
/// project's setting stands.
#[test]
fn perf_scene_reads_an_optional_gi_setting() {
    use concordia_render::gi::{GiTechnique, GiTier};
    assert_eq!(PerfScene::read(TEXT).unwrap().gi, None);
    let with = |g: &str| TEXT.replace("fov_y: 0.9,", &format!("fov_y: 0.9,\n    gi: {g},"));
    let scene =
        PerfScene::read(&with("Some((technique: photon, tier: Some(high)))")).expect("reads");
    let gi = scene.gi.expect("a GI setting");
    assert_eq!(
        (gi.technique, gi.tier),
        (GiTechnique::photon, Some(GiTier::high))
    );
    let scene = PerfScene::read(&with("Some((technique: probes))")).expect("no tier");
    assert_eq!(scene.gi.map(|g| g.tier), Some(None));
    assert!(PerfScene::read(&with("Some((technique: photon, tier: Some(ultra)))")).is_err());
}

/// A perf scene may measure the play world (M11 11.13: effects simulate only there); absent, the
/// edit world is drawn as before.
#[test]
fn perf_scene_reads_an_optional_play_setting() {
    use concordia_perf::PerfPlay;
    let plain = PerfScene::read(TEXT).unwrap();
    assert_eq!(plain.play, None);
    let text = concordia_scene::write_document(&plain).unwrap();
    assert!(!text.contains("play"), "absent, it isn't written: {text}");
    let with = TEXT.replace(
        "fov_y: 0.9,",
        "fov_y: 0.9,\n    play: Some((warmup_ticks: 90)),",
    );
    let scene = PerfScene::read(&with).expect("reads");
    let ninety = PerfPlay {
        warmup_ticks: 90,
        press: Vec::new(),
    };
    assert_eq!(scene.play.as_ref(), Some(&ninety));
    let text = concordia_scene::write_document(&scene).unwrap();
    assert!(!text.contains("press"), "no keys, nothing written: {text}");
    let keyed = with.replace("ticks: 90", "ticks: 90, press: [\"Digit0\"]");
    let keyed = PerfScene::read(&keyed).expect("reads").play.unwrap();
    assert_eq!(keyed.press, ["Digit0"]);
    let back = PerfScene::read(&concordia_scene::write_document(&scene).unwrap()).unwrap();
    assert_eq!(back, scene);
    let unknown = TEXT.replace("fov_y: 0.9,", "fov_y: 0.9,\n    play: Some((ticks: 90)),");
    assert!(PerfScene::read(&unknown).is_err());
}

/// A perf scene may set sized lights' soft shadows (M10 10.4), only beside a shadow technique
/// (`render.set_shadows` sets both); absent, the project's setting stands.
#[test]
fn perf_scene_reads_optional_soft_shadows() {
    use concordia_render::vsm::SoftShadows;
    assert_eq!(PerfScene::read(TEXT).unwrap().soft_shadows, None);
    let with = TEXT.replace(
        "fov_y: 0.9,",
        "fov_y: 0.9,\n    shadows: Some(vsm),\n    soft_shadows: Some(smrt),",
    );
    let scene = PerfScene::read(&with).expect("reads");
    assert_eq!(scene.soft_shadows, Some(SoftShadows::smrt));
    let alone = TEXT.replace("fov_y: 0.9,", "fov_y: 0.9,\n    soft_shadows: Some(smrt),");
    let err = PerfScene::read(&alone).expect_err("soft shadows without a technique");
    assert!(err.to_string().contains("soft_shadows"), "{err}");
}
