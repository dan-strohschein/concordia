//! The Godot sample's Rust half (M5 5.3), run by `just godot-sample`:
//! - `godot_sample_build assets <sample dir>` writes the sample's `concordia-gen` assets and prints
//!   their manifest entries as JSON (`tools/fixtures/godot/make_sample.py` folds them into
//!   `GENERATED.ron`);
//! - `godot_sample_build lock --editor <version> --date <YYYY-MM-DD>` records the sample's sets in
//!   `tests/fixtures/fixtures.lock.ron`.
//!
//! Our own work (MIT, as the sample).

use std::path::PathBuf;

use concordia_tests::fixtures_lock::FixturesLock;
use concordia_tests::godot_sample::{LOCK_SETS, write_assets};
use concordia_tests::repo_root;
use concordia_tests::scene_build::Result;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, dir] if cmd == "assets" => assets(PathBuf::from(dir)),
        [cmd, rest @ ..] if cmd == "lock" => lock(rest),
        _ => Err(
            "usage: godot_sample_build assets <dir> | lock --editor <v> --date <YYYY-MM-DD>".into(),
        ),
    }
}

fn assets(dir: PathBuf) -> Result<()> {
    let files = write_assets(&dir)?;
    let entries: Vec<_> = files
        .iter()
        .map(|f| serde_json::json!({"path": f.path, "source": f.source}))
        .collect();
    println!("{}", serde_json::to_string(&entries)?);
    Ok(())
}

fn lock(args: &[String]) -> Result<()> {
    let value = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .ok_or_else(|| format!("lock needs {key}"))
    };
    let (editor, date) = (value("--editor")?, value("--date")?);
    let root = repo_root();
    let mut lock = FixturesLock::read(&root)?;
    for spec in &LOCK_SETS {
        lock.refresh(&root, spec, editor, date)?;
    }
    Ok(lock.write(&root)?)
}
