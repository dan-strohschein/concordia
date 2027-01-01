//! Which side of a networked session runs each engine system (M22 22.3-pre-a, ADR-0460).

use std::collections::BTreeMap;

use concordia_api::{Engine, EngineModule, WorldSel};
use concordia_app::Project;
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_scene::builtin::headless_schedule;
use concordia_terra::NetSide::{self, Both, Client, Predicted, Server};
use concordia_terra::{Level, NetRunRole, Schedule, SimLoop, World};
use serde_json::json;

/// Every section that adds play systems, and one script module (for the script host's own).
const MANIFEST: &str = r#"
[project]
name = "sides"
[net]
[input]
map = "game.input.ron"
[physics]
[nav]
[assets]
[anim]
[rig]
[ai]
[audio]
[vfx]
[ui]
[render]
[cloth]
backend = "cpu"
[fracture]
[destruction]
[saves]
[replay]
[scripts]
[[scripts.module]]
kind = "wasm"
path = "scripts/engine_guest.wasm"
"#;

/// The script module's own processor, which isn't the engine's.
const GUEST: &str = "engine.drive";

/// Every engine system and its side. `Server`: it decides a simulation outcome. `Client`: it
/// follows the server's state. `Both`: it derives what each machine needs for itself, or does
/// both jobs.
const ENGINE_SYSTEMS: &[(&str, NetSide)] = &[
    ("ai.calls", Server),
    ("ai.dangers", Server),
    ("ai.face", Server),
    ("ai.groups", Server),
    ("ai.places", Server),
    ("ai.prepare", Server),
    ("ai.profiles", Server),
    ("ai.query", Server),
    ("ai.sense", Server),
    ("ai.think", Server),
    ("ai.turns", Server),
    ("anim.attach", Both),
    ("anim.bones", Both),
    ("anim.clip_lengths", Both),
    ("anim.montage", Both),
    ("anim.pose", Both),
    ("anim.properties", Both),
    ("anim.sample", Both),
    ("anim.tween", Both),
    ("audio.collect", Both),
    ("audio.playback", Both),
    ("cloth.step", Both),
    ("crowd.avoid", Server),
    ("crowd.collide", Server),
    ("crowd.corridor", Server),
    ("crowd.grid", Server),
    ("crowd.groups", Server),
    ("crowd.integrate", Server),
    ("crowd.join", Server),
    ("crowd.move", Server),
    ("crowd.neighbours", Server),
    ("crowd.steer", Server),
    ("destruction.break", Server),
    ("input.actions", Both),
    ("input.map_edits", Both),
    ("input.sample", Both),
    ("integrate_velocity", Server),
    ("nav.click", Server),
    ("nav.follow", Server),
    ("nav.plan", Server),
    ("nav.rebuild", Server),
    ("net.receive", Both),
    ("net.send", Both),
    ("physics.cursor_over", Both),
    ("physics.follow", Client),
    ("physics.mover", Predicted),
    ("physics.poses", Server),
    ("physics.step", Server),
    ("rig.clip", Both),
    ("rig.pose", Both),
    ("rig.present", Both),
    ("rig.present.prepare", Both),
    ("rig.solve", Both),
    ("saves.seed", Both),
    ("scene.activity", Both),
    ("scene.follow", Both),
    ("scene.owned", Both),
    ("scripts.emit_logs", Both),
    ("scripts.wall_clock", Both),
    ("terra.lod", Both),
    ("terra.timers", Both),
    ("traffic.drive", Server),
    ("traffic.junctions", Server),
    ("traffic.place", Server),
    ("traffic.snapshot", Server),
    ("ui.interact", Both),
    ("ui.visibility", Both),
    ("vfx.finish", Both),
    ("vfx.triggers", Both),
];

/// Every module's play systems planned for `role`, as a new play world gets them.
fn play_loop(role: NetRunRole) -> SimLoop {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let guest =
        concordia_tests::wasm_fixture_path("engine_guest").unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::copy(guest, root.join("scripts/engine_guest.wasm")).unwrap();
    std::fs::write(root.join("game.input.ron"), "(actions: {})").unwrap();
    std::fs::write(root.join("concordia.toml"), MANIFEST).unwrap();
    let config = Project::load(root).unwrap().engine_config().unwrap();
    let modules = config.modules.clone();
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    engine
        .call(
            session,
            "scene.new",
            json!({"path": "scenes/s.scene.ron", "name": "S", "actor": "agent:test"}),
        )
        .unwrap();
    let mut world = engine.world(WorldSel::edit).unwrap().clone();
    world.insert_resource(SimRng::new(1));
    world.insert_resource(Level::default());
    let mut schedule = module_schedule(&mut engine, &modules, &mut world);
    schedule.set_net_role(role);
    SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap()
}

/// The core systems, then every module's.
fn module_schedule(
    engine: &mut Engine,
    modules: &[std::sync::Arc<dyn EngineModule>],
    world: &mut World,
) -> Schedule {
    let mut schedule = headless_schedule();
    for module in modules {
        let setup = module
            .start_play_in(engine, world)
            .unwrap_or_else(|e| panic!("{}: {e:?}", module.name()));
        schedule.append(setup.schedule);
    }
    schedule
}

/// The planned systems whose names start with `prefix`.
fn planned(sim: &SimLoop, prefix: &str) -> Vec<String> {
    let mut names: Vec<String> = sim
        .schedule()
        .waves()
        .into_iter()
        .flat_map(|(_, waves)| waves.into_iter().flatten())
        .filter(|n| n.starts_with(prefix))
        .map(str::to_owned)
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn ai_and_navigation_never_run_on_clients() {
    let server = play_loop(NetRunRole::Server);
    let client = play_loop(NetRunRole::Client);
    for prefix in ["ai.", "nav.", "crowd.", "traffic."] {
        assert!(!planned(&server, prefix).is_empty(), "no {prefix}* system");
        assert_eq!(planned(&client, prefix), Vec::<String>::new(), "{prefix}*");
    }
    assert_eq!(
        planned(&client, "anim."),
        planned(&server, "anim."),
        "a client poses its characters from replicated animation state"
    );
}

#[test]
fn every_engine_system_states_its_side() {
    let sim = play_loop(NetRunRole::Standalone);
    let actual: BTreeMap<&str, NetSide> = sim
        .schedule()
        .side_access()
        .into_iter()
        .filter(|s| s.name != GUEST)
        .map(|s| (s.name, s.side))
        .collect();
    let stated: BTreeMap<&str, NetSide> = ENGINE_SYSTEMS.iter().copied().collect();
    let mut problems: Vec<String> = actual
        .iter()
        .filter(|(name, side)| stated.get(*name) != Some(*side))
        .map(|(name, side)| format!("{name} runs as {side:?}, listed: {:?}", stated.get(name)))
        .collect();
    let gone = stated.keys().filter(|name| !actual.contains_key(*name));
    problems.extend(gone.map(|name| format!("{name} is listed but not scheduled")));
    assert!(
        problems.is_empty(),
        "{}\nDecide which side of a networked session runs each system: tag one that decides a \
         simulation outcome `.server_only()`; leave one that derives presentation or local state \
         on both sides. Then update ENGINE_SYSTEMS in {} and the crate's AGENTS.md.",
        problems.join("\n"),
        file!()
    );
}
