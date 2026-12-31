//! The runner measures a real scene through the Engine API (M4 phase 4.1a) on the selected backend
//! (M8 8.12a). Needs a GPU (required with CONCORDIA_REQUIRE_GPU=1 or CONCORDIA_REQUIRE_VULKAN=1).

mod common;

use std::path::Path;

use common::Here;
use concordia_perf::report::Status;
use concordia_perf::{HostInfo, HostProbe, RunOptions, Verdict, run};
use concordia_rhi::RhiCaps;

/// A perf folder in `dir` for the M1 gate scene, whose reference machine is this host, with a
/// generous budget on `forward`.
fn perf_folder(dir: &Path, host: &HostInfo) -> std::path::PathBuf {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let project = examples.join("m1-physics-stack").canonicalize().unwrap();
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::create_dir_all(dir.join("budgets")).unwrap();
    let os_major = concordia_perf::machine::os_major(&host.os_version).unwrap();
    std::fs::write(
        dir.join("reference.ron"),
        format!(
            "ReferenceMachine(name: \"this host\", device_name: {:?}, gpu_cores: {}, memory_gb: {}, os: {:?}, os_major: {os_major}, families: {:?})",
            host.device_name,
            host.gpu_cores.unwrap(),
            host.memory_gb.unwrap(),
            host.os,
            host.families,
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("budgets/smoke.budget.ron"),
        "BudgetFile(scene: \"smoke\", frame: (median_ms: Some(1000.0), p95_ms: None), passes: {\"forward\": (median_ms: Some(1000.0), p95_ms: None)})",
    )
    .unwrap();
    let scene = dir.join("scenes/smoke.perf.ron");
    std::fs::write(
        &scene,
        format!(
            "PerfScene(project: {:?}, scene: \"scenes/stack.scene.ron\", width: 320, height: 180, warmup_frames: 2, frames: 300, fov_y: 0.9, path: [(eye: (7.0, 5.5, 10.0), target: (0.0, 1.0, 0.0)), (eye: (-7.0, 5.5, 10.0), target: (0.0, 1.0, 0.0))])",
            project.display().to_string()
        ),
    )
    .unwrap();
    scene
}

/// Another machine: same GPU name, more cores.
struct Elsewhere;

impl HostProbe for Elsewhere {
    fn host(&self, caps: &RhiCaps) -> HostInfo {
        let mut host = Here.host(caps);
        host.gpu_cores = Some(host.gpu_cores.unwrap_or(1) + 1);
        host
    }
}

#[test]
fn runner_measures_each_pass_and_judges_on_the_reference() {
    let Some(caps) = common::selected_caps() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let scene = perf_folder(dir.path(), &Here.host(&caps));
    let options = RunOptions {
        warmup_frames: None,
        frames: Some(6),
        ..RunOptions::default()
    };
    let here = run(&scene, &options, &Here).expect("a run");
    assert_eq!(here.report.scene, "smoke");
    assert_eq!(here.report.frames, 6);
    let names: Vec<&str> = here.report.passes.keys().map(String::as_str).collect();
    for pass in ["lights.cluster", "forward", "tonemap"] {
        assert!(names.contains(&pass), "{pass} in {names:?}");
    }
    // M8 8.13: frames are pipelined offscreen, never read back; readback is measured apart.
    assert!(
        !names.contains(&"readback"),
        "no readback inside the frame: {names:?}"
    );
    let readback = here
        .report
        .transfer
        .get("readback")
        .expect("readback measured apart");
    assert!(readback.median_ms > 0.0, "{readback:?}");
    assert!(here.report.frame.median_ms > 0.0);
    // M7 7.0b: the CPU's share and the frame rate, not only the GPU.
    assert!(here.report.cpu["render"].median_ms > 0.0);
    assert!(here.report.cpu["extract"].median_ms > 0.0);
    assert!(here.report.interval.is_some_and(|i| i.median_ms > 0.0));
    assert!(here.report.limited_by.is_some());
    assert_eq!(here.verdict, Verdict::Pass, "{:?}", here.report);
    assert_eq!(here.report.status, Status::pass);

    let written = here.write(&dir.path().join("out")).expect("writes");
    assert_eq!(written, dir.path().join("out/smoke.perf.ron"));
    let text = std::fs::read_to_string(&written).unwrap();
    let back: concordia_perf::PerfReport = concordia_scene::read_document(&text).unwrap();
    assert_eq!(back, here.report);

    let there = run(&scene, &options, &Elsewhere).expect("a run elsewhere");
    assert!(
        matches!(there.verdict, Verdict::NotReference { .. }),
        "{:?}",
        there.verdict
    );
    assert_eq!(there.report.status, Status::not_reference);
    assert!(
        there.report.notes[0].contains("GPU cores"),
        "{:?}",
        there.report.notes
    );
}

/// A perf scene's temporal setting reaches the renderer: the own resolve is a timed pass (4.6
/// plan Q13).
#[test]
fn runner_measures_with_the_scenes_temporal_setting() {
    let Some(caps) = common::selected_caps() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let scene = perf_folder(dir.path(), &Here.host(&caps));
    let text = std::fs::read_to_string(&scene).unwrap();
    let text = text.replace(
        "fov_y: 0.9,",
        "fov_y: 0.9, temporal: Some((backend: own, upscale: 2.0)),",
    );
    std::fs::write(&scene, text).unwrap();
    let options = RunOptions {
        warmup_frames: None,
        frames: Some(4),
        ..RunOptions::default()
    };
    let run = run(&scene, &options, &Here).expect("a run");
    let names: Vec<&str> = run.report.passes.keys().map(String::as_str).collect();
    for pass in ["temporal.resolve", "temporal.keep_depth", "tonemap"] {
        assert!(names.contains(&pass), "{pass} in {names:?}");
    }
}

/// A perf scene's shadow technique reaches the renderer: with `vsm` and a shadowed sun, the page
/// passes are timed (M4 4.7).
#[test]
fn runner_measures_with_the_scenes_shadow_technique() {
    let Some(caps) = common::selected_caps() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let scene = perf_folder(dir.path(), &Here.host(&caps));
    let text = std::fs::read_to_string(&scene).unwrap();
    std::fs::write(
        &scene,
        text.replace("fov_y: 0.9,", "fov_y: 0.9, shadows: Some(vsm),"),
    )
    .unwrap();
    let options = RunOptions {
        warmup_frames: None,
        frames: Some(4),
        ..RunOptions::default()
    };
    let run = run(&scene, &options, &Here).expect("a run");
    let names: Vec<&str> = run.report.passes.keys().map(String::as_str).collect();
    let vsm = concordia_render::vsm::supported(&caps).is_ok();
    for pass in ["forward.prepass", "vsm.mark", "vsm.allocate", "vsm.render"] {
        assert_eq!(names.contains(&pass), vsm, "{pass} in {names:?}");
    }
}

/// A perf scene's GI reaches the renderer: probe GI's passes are timed, and Photon's, whose first
/// frame builds its scene before the measured frames are queued (M9 9.10).
#[test]
fn runner_measures_with_the_scenes_gi() {
    let Some(caps) = common::selected_caps() else {
        return;
    };
    let photon = concordia_render::gi::photon_supported(&caps).is_ok();
    for (gi, passes) in [
        (
            "(technique: probes)",
            &["gi.trace", "gi.blend", "gi.finish"][..],
        ),
        (
            "(technique: photon, tier: Some(medium))",
            &["gi.sdf", "gi.card_light", "gi.gather"][..],
        ),
    ] {
        if gi.contains("photon") && !photon {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let scene = perf_folder(dir.path(), &Here.host(&caps));
        let text = std::fs::read_to_string(&scene).unwrap();
        let with = format!("fov_y: 0.9, gi: Some({gi}),");
        std::fs::write(&scene, text.replace("fov_y: 0.9,", &with)).unwrap();
        let options = RunOptions {
            warmup_frames: None,
            frames: Some(4),
            ..RunOptions::default()
        };
        let run = run(&scene, &options, &Here).unwrap_or_else(|e| panic!("{gi}: {e}"));
        let names: Vec<&str> = run.report.passes.keys().map(String::as_str).collect();
        for pass in passes {
            assert!(names.contains(pass), "{gi}: {pass} in {names:?}");
        }
    }
}

/// Copies `from` into `to`, leaving out the derived data (`.concordia/`).
fn copy_project(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_name() == ".concordia" {
            continue;
        }
        if src.is_dir() {
            std::fs::create_dir_all(&dst).unwrap();
            copy_project(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A generated file left out of the project (only its sidecar's recipe is there) is made again
/// before the scene opens (M4 4.4c), so a perf scene can use generated content kept out of git.
#[test]
fn runner_restores_generated_assets_before_opening() {
    let Some(caps) = common::selected_caps() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    copy_project(&examples.join("m1-physics-stack"), &project);
    let manifest = project.join("concordia.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}\n[gen]\n")).unwrap();
    let rock = "assets/rock.glb";
    let loaded = concordia_app::Project::load(&project).unwrap();
    let mut engine = concordia_api::Engine::new(loaded.engine_config().unwrap()).unwrap();
    let session = engine.open_session();
    engine
        .call(
            session,
            "gen.run",
            serde_json::json!({"provider": "mesh", "request": {"Box": {"size": [1.0, 1.0, 1.0]}},
                "path": rock, "actor": "tool:test"}),
        )
        .unwrap();
    drop(engine);
    let bytes = std::fs::read(project.join(rock)).unwrap();
    std::fs::remove_file(project.join(rock)).unwrap();
    let perf = dir.path().join("perf");
    let scene = perf_folder(&perf, &Here.host(&caps));
    let text = std::fs::read_to_string(&scene).unwrap();
    let original = examples.join("m1-physics-stack").canonicalize().unwrap();
    let text = text.replace(
        &original.display().to_string(),
        &project.display().to_string(),
    );
    std::fs::write(&scene, text).unwrap();
    let options = RunOptions {
        warmup_frames: Some(0),
        frames: Some(1),
        ..RunOptions::default()
    };
    run(&scene, &options, &Here).expect("a run");
    let restored = std::fs::read(project.join(rock)).ok();
    assert!(
        restored == Some(bytes),
        "{rock} was not restored before the run"
    );
}

/// An effect in the M1 stack project: sorted sprites from a burst and a steady rate, with the
/// scene's crate material, on an entity above the stack (written into the copy's scene).
fn project_with_an_effect(dir: &Path) -> std::path::PathBuf {
    let project = dir.join("project");
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    copy_project(&examples.join("m1-physics-stack"), &project);
    std::fs::create_dir_all(project.join("vfx")).unwrap();
    std::fs::write(
        project.join("vfx/sparks.vfx.ron"),
        r#"Effect(version: 1, emitters: { "sparks": (capacity: 4096,
            bounds: (min: (-2.0, -2.0, -2.0), max: (2.0, 4.0, 2.0)),
            spawn: [Burst(at: 0.0, count: 512), Rate(per_second: Lit(F32(600.0)))],
            spawn_stack: [
                (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.5)) }),
                (module: "builtin:vfx-module/init_lifetime", args: { "shortest": Lit(F32(1.0)), "longest": Lit(F32(2.0)) }),
            ],
            update_stack: [
                (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 1.0, 0.0))) }),
                (module: "builtin:vfx-module/kill_by_age", args: {}),
            ],
            renderers: [Sprite(material: "asset:01a1f460-1d20-762c-9877-79f144f9f0f0", blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth)]) })"#,
    )
    .unwrap();
    std::fs::write(
        project.join("vfx/sparks.vfx.ron.import.ron"),
        "Sidecar(id: \"01a1f460-0000-7000-8000-00000000f1f1\", importer: \"vfx\", importer_version: 1, settings: {}, sub_assets: {})",
    )
    .unwrap();
    let loaded = concordia_app::Project::load(&project).unwrap();
    let mut engine = concordia_api::Engine::new(loaded.engine_config().unwrap()).unwrap();
    let session = engine.open_session();
    let mut call = |method: &str, params: serde_json::Value| {
        engine
            .call(session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    };
    call(
        "session.open",
        serde_json::json!({"client": "test", "actor": "tool:test"}),
    );
    call(
        "scene.open",
        serde_json::json!({"path": "scenes/stack.scene.ron"}),
    );
    call(
        "entity.spawn",
        serde_json::json!({"components": {
            "Transform": {"translation": [0.0, 3.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "VfxEffect": {"effect": "asset:01a1f460-0000-7000-8000-00000000f1f1"},
        }, "actor": "tool:test"}),
    );
    call("scene.save", serde_json::json!({"actor": "tool:test"}));
    project
}

/// Effects simulate only in the play world (M11 11.13): with `play`, the runner steps the
/// simulation one tick per frame and times the play world, so the Sparx passes are in the report;
/// without it, the edit world is drawn and the report has none (as before). Times are reported,
/// never asserted (M11 V10).
#[test]
fn runner_times_particles_in_the_play_world() {
    let Some(caps) = common::selected_caps() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_an_effect(dir.path());
    let perf = dir.path().join("perf");
    let scene = perf_folder(&perf, &Here.host(&caps));
    let original = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/m1-physics-stack")
        .canonicalize()
        .unwrap();
    let edit = std::fs::read_to_string(&scene).unwrap().replace(
        &original.display().to_string(),
        &project.display().to_string(),
    );
    std::fs::write(&scene, &edit).unwrap();
    let options = RunOptions {
        warmup_frames: Some(2),
        frames: Some(6),
        ..RunOptions::default()
    };
    let names =
        |run: &concordia_perf::Run| -> Vec<String> { run.report.passes.keys().cloned().collect() };
    let edit_run = run(&scene, &options, &Here).expect("an edit-world run");
    let edit_names = names(&edit_run);
    assert!(
        !edit_names.iter().any(|n| n.starts_with("sparx.")),
        "the edit world never simulates: {edit_names:?}"
    );
    assert!(edit_names.iter().any(|n| n == "forward"), "{edit_names:?}");

    let play = edit.replace("fov_y: 0.9,", "fov_y: 0.9, play: Some((warmup_ticks: 30)),");
    std::fs::write(&scene, play).unwrap();
    let play_run = run(&scene, &options, &Here).expect("a play-world run");
    assert_eq!(play_run.report.frames, 6);
    let play_names = names(&play_run);
    for pass in ["sparx.simulate", "sparx.sort", "forward"] {
        assert!(
            play_names.iter().any(|n| n == pass),
            "{pass} in {play_names:?}"
        );
    }
    eprintln!(
        "sparx.simulate median {:.3} ms, sparx.sort {:.3} ms (reported, not asserted)",
        play_run.report.passes["sparx.simulate"].median_ms,
        play_run.report.passes["sparx.sort"].median_ms
    );
}
