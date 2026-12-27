//! Runs the `concordia` binary.
#![allow(dead_code, missing_docs)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub fn concordia() -> Command {
    Command::new(env!("CARGO_BIN_EXE_concordia"))
}

/// The engine checkout these tests run in (generated plugins' path dependencies).
pub fn engine_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    concordia_core::paths::canonicalize(&root).unwrap()
}

pub fn run(args: &[&str], cwd: &Path) -> Output {
    concordia()
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("concordia runs")
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
