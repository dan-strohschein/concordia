//! M19's private gate (D14): the reference port packaged for this machine and played from the
//! package, with no shader compiler and nothing of the repository in its environment. It reads the
//! port through `CONCORDIA_PORT_SRC`/`CONCORDIA_PORT_PROJECT`; the port brings its own playthrough,
//! `port/tools/playthrough.py`, which drives `$CONCORDIA headless` over stdio and exits non-zero
//! when a step fails. Run it with `just gate-port M19`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use concordia_package::PackageReport;
use concordia_tests::bins::{concordia_bin, concordia_player_dev_bin};
use concordia_tests::port_gate::PortEnv;

/// The playthrough, relative to the port project.
const PLAYTHROUGH: &str = "port/tools/playthrough.py";

/// A script standing in for the `concordia` CLI, which plays the packaged `game` instead with
/// only a home folder in its environment.
fn stand_in(dir: &Path, game: &Path) -> std::path::PathBuf {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = dir.join("concordia");
    let text = format!(
        "#!/bin/sh\nexec env -i PATH=/usr/bin:/bin HOME='{home}' XDG_DATA_HOME='{home}' \
         SLANG_DIR=/nowhere '{game}' --headless\n",
        home = home.display(),
        game = game.display()
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[test]
#[ignore = "needs the private reference port: `just gate-port M19` with CONCORDIA_PORT_SRC and CONCORDIA_PORT_PROJECT (fails, never skips)"]
fn port_m19_plays_from_its_package() {
    let port = PortEnv::folders_from_env().unwrap_or_else(|e| panic!("{e}"));
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let out = dir.path().join("out");
    let packaged = Command::new(concordia_bin())
        .args(["package", "--dev", "--project"])
        .arg(port.project())
        .arg("--out")
        .arg(&out)
        .arg("--player")
        .arg(concordia_player_dev_bin())
        .status()
        .unwrap();
    assert!(packaged.success(), "the port packages");
    let report = PackageReport::read(&out).unwrap().unwrap();
    assert!(
        report.missing_variants.is_empty(),
        "{:?}",
        report.missing_variants
    );
    let game = out.join(report.executable.unwrap());
    let played = Command::new("python3")
        .arg(PLAYTHROUGH)
        .current_dir(port.project())
        .env("CONCORDIA", stand_in(dir.path(), &game))
        .status()
        .unwrap();
    assert!(played.success(), "the playthrough passes from the package");
}
