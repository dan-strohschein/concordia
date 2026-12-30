//! `[net]` in `concordia.toml` (M22 22.2c): parsing, checks, the module list, and standalone
//! play staying bit-identical.

use std::path::Path;

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_app::{AppError, NetRole, Project};
use serde_json::json;

fn project_with(manifest: &str) -> (tempfile::TempDir, Result<Project, AppError>) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("concordia.toml"), manifest).unwrap();
    let project = Project::load(dir.path());
    (dir, project)
}

fn manifest_error(manifest: &str) -> String {
    let (_dir, project) = project_with(manifest);
    match project {
        Err(e @ AppError::Manifest { .. }) => e.to_string(),
        Err(other) => panic!("not a manifest error: {other}"),
        Ok(_) => panic!("accepted: {manifest}"),
    }
}

fn module_names(project: &Project) -> Vec<&'static str> {
    project
        .modules()
        .unwrap()
        .iter()
        .map(|m| m.name())
        .collect()
}

#[test]
fn a_net_section_parses_with_defaults_for_what_it_omits() {
    let (_dir, project) =
        project_with("[net]\nrole = \"server\"\nbind = \"0.0.0.0:9000\"\nmax_players = 8\n");
    let net = project.unwrap().manifest.net.unwrap();
    assert_eq!(net.role, NetRole::Server);
    assert_eq!(net.bind, "0.0.0.0:9000");
    assert_eq!(net.max_players, 8);
    assert_eq!(net.budget_bytes_per_tick, 1200);
    assert_eq!(net.pin_file, ".concordia/net/server.cert.der");
}

#[test]
fn without_a_net_section_there_is_no_net_module() {
    let (_dir, project) = project_with("[project]\nname = \"p\"\n");
    let project = project.unwrap();
    assert!(project.manifest.net.is_none());
    assert!(!module_names(&project).contains(&"net"));
}

#[test]
fn the_net_module_comes_first_so_receive_opens_each_tick() {
    let (_dir, project) = project_with("[net]\n[physics]\n");
    let names = module_names(&project.unwrap());
    assert_eq!(names.first(), Some(&"net"));
    assert!(names.contains(&"physics"));
}

#[test]
fn out_of_range_net_values_are_manifest_errors_naming_the_field() {
    for (manifest, field) in [
        ("[net]\nmax_players = 0\n", "max_players"),
        ("[net]\nmax_players = 300\n", "max_players"),
        (
            "[net]\nbudget_bytes_per_tick = 10\n",
            "budget_bytes_per_tick",
        ),
        ("[net]\nrelevance_radius = -1.0\n", "relevance_radius"),
        ("[net]\nreconnect_grace_secs = 0\n", "reconnect_grace_secs"),
        ("[net]\npin_file = \"  \"\n", "pin_file"),
        ("[net]\nrole = \"server\"\nbind = \"nowhere\"\n", "bind"),
        (
            "[net]\nrole = \"client\"\nconnect = \"localhost\"\n",
            "connect",
        ),
    ] {
        let err = manifest_error(manifest);
        assert!(err.contains(field), "{manifest:?}: {err}");
    }
}

#[test]
fn simulated_lag_is_off_unless_the_manifest_says_so() {
    let (_dir, project) = project_with("[net]\n");
    assert!(project.unwrap().manifest.net.unwrap().simulate.is_off());
    let (_dir, project) = project_with("[net.simulate]\nlatency_ms = 75\nloss = 0.02\n");
    let simulate = project.unwrap().manifest.net.unwrap().simulate;
    assert_eq!((simulate.latency_ms, simulate.jitter_ms), (75, 0));
    assert_eq!(simulate.loss, 0.02);
    for (key, value) in [
        ("latency_ms", "9999"),
        ("jitter_ms", "9999"),
        ("loss", "1.5"),
    ] {
        let err = manifest_error(&format!("[net.simulate]\n{key} = {value}\n"));
        assert!(err.contains(&format!("simulate.{key}")), "{err}");
    }
}

#[test]
fn unknown_net_keys_and_roles_are_refused() {
    manifest_error("[net]\nport = 7777\n");
    manifest_error("[net]\nrole = \"host\"\n");
}

#[test]
fn an_address_is_only_checked_for_the_role_that_uses_it() {
    let (_dir, project) = project_with("[net]\nrole = \"server\"\nconnect = \"not an address\"\n");
    project.unwrap();
    let (_dir, project) = project_with("[net]\nrole = \"client\"\nbind = \"not an address\"\n");
    project.unwrap();
}

#[test]
fn an_absent_net_section_is_not_written_back() {
    let (_dir, project) = project_with("[project]\nname = \"p\"\n");
    let text = toml::to_string(&project.unwrap().manifest).unwrap();
    assert!(!text.contains("[net]"), "{text}");
}

/// The play world's hash after `ticks` of the m0 sandbox scene with `extra` appended to its
/// manifest (plus `[physics]`, so a server-only system is in the schedule).
fn sandbox_hash(extra: &str, ticks: u32) -> String {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m0-sandbox");
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::copy(
        examples.join("scenes/main.scene.ron"),
        dir.path().join("scenes/main.scene.ron"),
    )
    .unwrap();
    let manifest = std::fs::read_to_string(examples.join("concordia.toml")).unwrap();
    std::fs::write(
        dir.path().join("concordia.toml"),
        format!("{manifest}\n[physics]\n{extra}"),
    )
    .unwrap();
    let project = Project::load(dir.path()).unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.modules = project.modules().unwrap();
    config.threads = std::num::NonZeroUsize::MIN;
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    engine
        .call(
            session,
            "scene.open",
            json!({ "path": "scenes/main.scene.ron" }),
        )
        .unwrap();
    engine
        .call(session, "sim.step", json!({ "ticks": ticks }))
        .unwrap();
    let play = engine.world(WorldSel::play).unwrap();
    play.state_hash().unwrap().to_string()
}

#[test]
fn standalone_hashes_are_unchanged() {
    let plain = sandbox_hash("", 30);
    assert_eq!(plain, sandbox_hash("[net]\n", 30));
    assert_eq!(plain, sandbox_hash("[net]\nrole = \"standalone\"\n", 30));
}
