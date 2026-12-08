//! `concordia plugin new`'s templates really build (M6 6.6b): each kind is generated, tested
//! natively with cargo, built with `concordia plugin build`, and passes `concordia plugin check`.
//! Slow (it compiles the plugin SDK natively and for `wasm32-wasip2`): run it on its own.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::{concordia, stderr, stdout};

fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// One cargo output folder for every run, so the SDK isn't rebuilt per test run.
fn shared_target() -> PathBuf {
    engine_root().join("target/plugin-templates")
}

fn ok(output: &Output, what: &str) -> String {
    assert!(
        output.status.success(),
        "{what} failed\nstdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
    stdout(output)
}

/// Runs `concordia plugin <args>`, with the test's human confirming `approve` (review fix S2).
fn plugin(root: &Path, gitconfig: &Path, args: &[&str]) -> Output {
    let mut command = concordia();
    command
        .arg("plugin")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_GLOBAL", gitconfig)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("CARGO_NET_OFFLINE", "true");
    concordia_evolve::confirm_for_tests(&mut command, root).unwrap();
    command.output().expect("concordia runs")
}

fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

#[test]
fn plugin_new_native_and_wasm_templates_build_and_pass_their_tests() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("game");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("concordia.toml"),
        "[project]\nname = \"templates\"\n",
    )
    .unwrap();
    let gitconfig = tmp.path().join("gitconfig");
    std::fs::write(&gitconfig, "[user]\n\tname = Test Person\n").unwrap();
    let engine = engine_root();
    let target = shared_target();
    let target_arg = target.to_str().unwrap();

    for (id, kind, built) in [
        (
            "acme.spinner",
            "native",
            format!("build/acme_spinner.{}", std::env::consts::DLL_EXTENSION),
        ),
        ("acme.ticker", "wasm", "build/acme_ticker.wasm".to_owned()),
    ] {
        let new = plugin(
            &root,
            &gitconfig,
            &[
                "new",
                id,
                "--kind",
                kind,
                "--engine",
                engine.to_str().unwrap(),
            ],
        );
        ok(&new, "plugin new");
        let dir = root.join("plugins").join(id);
        // The engine's own dependency versions, so nothing is fetched or re-resolved.
        std::fs::copy(engine.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();

        let test = cargo()
            .args(["test", "--offline", "--target-dir", target_arg])
            .current_dir(&dir)
            .output()
            .expect("cargo runs");
        let printed = format!("{}{}", stdout(&test), stderr(&test));
        assert!(test.status.success(), "{id}: cargo test\n{printed}");
        assert!(
            printed.contains("test result: ok. 3 passed"),
            "{id}: the template's three tests ran\n{printed}"
        );

        ok(
            &plugin(&root, &gitconfig, &["add", &format!("plugins/{id}")]),
            "plugin add",
        );
        ok(
            &plugin(
                &root,
                &gitconfig,
                &["build", id, "--target-dir", target_arg],
            ),
            "plugin build",
        );
        let library = std::fs::read(dir.join(&built)).unwrap();
        if kind == "wasm" {
            assert_eq!(&library[..4], b"\0asm", "{id}: a WebAssembly binary");
        }
        // Building changed the plugin's content: approve (native) or re-lock (WASM).
        let relock = if kind == "native" {
            vec!["approve", id]
        } else {
            vec!["add", "plugins/acme.ticker"]
        };
        ok(&plugin(&root, &gitconfig, &relock), "re-lock");
        let check = plugin(&root, &gitconfig, &["check", id]);
        let report = ok(&check, "plugin check");
        assert!(report.contains("no problems"), "{id}: {report}");
    }
}
