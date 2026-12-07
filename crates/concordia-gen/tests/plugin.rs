//! Opt-in content plugins (M3 phase 3.7c): out-of-process providers, loaded only when
//! `[gen]` lists them, speaking JSON over stdin and stdout.

use concordia_gen::{GenConfig, GenContext, GenKind, GenModule, PluginConfig};
use serde_json::json;

const PLUGIN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/plugin/echo_plugin.py"
);

fn echo() -> PluginConfig {
    PluginConfig {
        id: "echo".into(),
        kind: concordia_gen::GenKind::texture,
        extensions: vec!["txt".into()],
        command: vec!["python3".into(), "-I".into(), PLUGIN.into()],
        timeout_s: None,
    }
}

/// No plugin runs unless the project lists it; a listed one is not procedural.
#[test]
fn model_provider_plugin_is_never_loaded_unless_configured() {
    let plain = GenModule::new(&GenConfig::default());
    let ids: Vec<&str> = plain.registry().iter().map(|p| p.id()).collect();
    assert_eq!(
        ids,
        ["mesh", "sfx", "music", "texture", "blender"],
        "the built-in providers only"
    );
    let with = GenModule::new(&GenConfig {
        plugin: vec![echo()],
        ..GenConfig::default()
    });
    let p = with.registry().get("echo").expect("listed");
    assert!(!p.procedural());
    assert_eq!(p.extensions(), ["txt"]);
}

/// The plugin gets the request, the seed and where to write; its file is the output and its
/// stdout's `info` is reported. A failing plugin's exit code and stderr are reported.
#[test]
fn plugin_provider_runs_out_of_process() {
    let dir = tempfile::tempdir().unwrap();
    let module = GenModule::new(&GenConfig {
        plugin: vec![echo()],
        ..GenConfig::default()
    });
    let p = module.registry().get("echo").unwrap();
    let ctx = GenContext::new(dir.path());
    let out = p.generate(&json!({"text": "hello"}), 9, &ctx).unwrap();
    assert_eq!(out.bytes, b"hello");
    assert_eq!(out.info, json!({"bytes": 5, "seed": 9}));
    let err = p
        .generate(&json!({"fail": true}), 0, &ctx)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("exited with 3") && err.contains("asked to fail"),
        "{err}"
    );
}

/// A log writer that keeps what it was given.
#[derive(Clone, Default)]
struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `[[gen.plugin]]` (M3) is the legacy spelling of an Evolve process module (M6 6.7b): it still
/// runs, through the same runner, and the module logs one line pointing at `evolve.toml`.
#[test]
fn legacy_gen_plugin_entries_still_work_and_hint_at_evolve() {
    let config = GenConfig {
        plugin: vec![echo()],
        ..GenConfig::default()
    };
    let hint = config.legacy_hint().expect("a hint");
    assert!(!hint.contains('\n'), "one line: {hint}");
    for part in [
        "[[gen.plugin]]",
        "echo",
        "kind = \"process\"",
        "evolve.toml",
    ] {
        assert!(hint.contains(part), "{part:?} in {hint}");
    }
    assert_eq!(GenConfig::default().legacy_hint(), None);

    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let module = tracing::subscriber::with_default(subscriber, || GenModule::new(&config));
    let logged = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert_eq!(logged.matches(hint.as_str()).count(), 1, "{logged}");
    assert_eq!(
        logged.matches("WARN").count(),
        1,
        "exactly one warning: {logged}"
    );
    let two = GenConfig {
        plugin: vec![
            echo(),
            PluginConfig {
                id: "img".into(),
                ..echo()
            },
        ],
        ..GenConfig::default()
    };
    let both = two.legacy_hint().unwrap();
    assert!(
        both.contains("\"echo\"") && both.contains("\"img\""),
        "{both}"
    );
    assert!(!both.contains('\n'), "one line: {both}");

    let dir = tempfile::tempdir().unwrap();
    let out = module
        .registry()
        .get("echo")
        .unwrap()
        .generate(&json!({"text": "hi"}), 2, &GenContext::new(dir.path()))
        .unwrap();
    assert_eq!(out.bytes, b"hi");
}

/// A plugin without `timeout_s` gets five minutes; with it, exactly that.
#[test]
fn plugin_timeout_defaults_to_five_minutes() {
    let mut config = PluginConfig {
        id: "slow".into(),
        kind: GenKind::texture,
        extensions: vec!["png".into()],
        command: vec!["true".into()],
        timeout_s: None,
    };
    assert_eq!(PluginConfig::DEFAULT_TIMEOUT_S, 300);
    assert_eq!(config.timeout(), std::time::Duration::from_secs(300));
    config.timeout_s = Some(7);
    assert_eq!(config.timeout(), std::time::Duration::from_secs(7));
}
