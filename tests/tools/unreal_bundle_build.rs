//! The synthetic Unreal bundle's Rust half (M5 5.10), run by `just unreal-bundle`:
//! - `unreal_bundle_build assets <dir>` writes the bundle's `concordia-gen` assets into `<dir>`,
//!   named by their Unreal asset name, and prints their provenance as JSON
//!   (`tools/fixtures/unreal/make_bundle.py` places them in the bundle);
//! - `unreal_bundle_build lock --date <YYYY-MM-DD>` records the bundle in
//!   `tests/fixtures/fixtures.lock.ron`.
//!
//! Our own work (MIT OR Apache-2.0).

use std::path::PathBuf;

use concordia_tests::fixtures_lock::FixturesLock;
use concordia_tests::repo_root;
use concordia_tests::scene_build::Result;
use concordia_tests::unreal_bundle::{EDITOR, LOCK_SETS, write_assets};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, dir] if cmd == "assets" => assets(PathBuf::from(dir)),
        [cmd, flag, date] if cmd == "lock" && flag == "--date" => lock(date),
        _ => Err("usage: unreal_bundle_build assets <dir> | lock --date <YYYY-MM-DD>".into()),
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

fn lock(date: &str) -> Result<()> {
    let root = repo_root();
    let mut lock = FixturesLock::read(&root)?;
    for spec in &LOCK_SETS {
        lock.refresh(&root, spec, EDITOR, date)?;
    }
    Ok(lock.write(&root)?)
}
