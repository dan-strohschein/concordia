//! M19's gate, beside `concordia-player`'s tests of packaged Lamplight: a project fresh from
//! `concordia new`, with everything it enables, packages with one command.

use std::path::Path;
use std::process::Command;

use concordia_package::PackageReport;
use concordia_tests::bins::{concordia_bin, concordia_player_bin};

/// Runs the CLI in `dir`; panics with its output if it fails.
fn concordia(args: &[&str], dir: &Path) {
    let out = Command::new(concordia_bin())
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "concordia {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_new_project_packages_with_one_command() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    concordia(&["new", "game", "--name", "My Game"], dir.path());
    let game = dir.path().join("game");
    let player = concordia_player_bin();
    concordia(&["package", "--player", player.to_str().unwrap()], &game);
    let report = PackageReport::read(&game.join("dist")).unwrap().unwrap();
    assert!(report.ok, "{report:?}");
    assert!(report.missing_variants.is_empty(), "{report:?}");
    assert!(game.join("dist").join(report.executable.unwrap()).is_file());
}
