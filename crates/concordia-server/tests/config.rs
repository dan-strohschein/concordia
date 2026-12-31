//! `server.toml` over a game's `[net]`.

use concordia_net_engine::{NetRole, NetSection};
use concordia_server::{CONFIG_FILE, ServerConfig};

fn read(text: &str) -> Result<ServerConfig, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(CONFIG_FILE);
    std::fs::write(&path, text).unwrap();
    ServerConfig::read(&path).map_err(|e| e.to_string())
}

#[test]
fn settings_change_only_what_they_name() {
    let game = NetSection {
        role: NetRole::Client,
        max_players: 8,
        relevance_radius: 40.0,
        ..NetSection::default()
    };
    let config = read("bind = \"127.0.0.1:9000\"\nrelevance_radius = 25.0\n").unwrap();
    let net = config.over(&game);
    let expected = NetSection {
        role: NetRole::Server,
        bind: "127.0.0.1:9000".into(),
        relevance_radius: 25.0,
        ..game.clone()
    };
    assert_eq!(net, expected);
    let plain = ServerConfig::default().over(&game);
    assert_eq!((plain.role, plain.max_players), (NetRole::Server, 8));
}

#[test]
fn a_misspelt_setting_is_refused_naming_the_file() {
    let error = read("max_playres = 3").unwrap_err();
    assert!(error.contains(CONFIG_FILE), "{error}");
    assert!(error.contains("max_playres"), "{error}");
}

/// The file a packaged server ships names every setting, and changes nothing until it is edited.
#[test]
fn the_shipped_settings_name_every_setting_and_change_none() {
    let shipped = include_str!("../../concordia-package/src/ship/server.toml");
    assert_eq!(read(shipped).unwrap(), ServerConfig::default());
    let edited = shipped.replace("# bind", "bind").replace("# max", "max");
    let edited = edited.replace("# budget", "budget").replace("# rel", "rel");
    let set = read(&edited.replace("# reconnect", "reconnect")).unwrap();
    assert!(set.bind.is_some() && set.max_players.is_some());
    assert!(set.budget_bytes_per_tick.is_some() && set.relevance_radius.is_some());
    assert!(set.reconnect_grace_secs.is_some());
}
