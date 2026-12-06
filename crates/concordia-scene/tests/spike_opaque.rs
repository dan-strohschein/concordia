//! Spike S2 (M6 6.0b, throwaway): opaque round trip over every tracked scene and prefab.
//!
//! Prints one row per file (methods 1 and 2) and the first differing line of each failure;
//! writes the rows to `target/m6-6.0b/opaque.tsv`. Reported, never asserted.
#![allow(missing_docs)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use concordia_scene::{SpikeMethod, format, spike_roundtrip};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn tracked_files(root: &Path) -> Vec<String> {
    let out = Command::new("git")
        .args(["ls-files", "*.scene.ron", "*.prefab.ron"])
        .current_dir(root)
        .output()
        .expect("git ls-files");
    String::from_utf8(out.stdout)
        .expect("utf-8 paths")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// `yes`, or the first differing line as `L<n>: -<expected> | +<got>`.
fn compare(expected: &str, got: &Result<String, concordia_scene::SceneError>) -> String {
    let got = match got {
        Ok(text) => text,
        Err(e) => return format!("error: {e}"),
    };
    if got == expected {
        return "yes".into();
    }
    let mut a = expected.lines();
    let mut b = got.lines();
    for n in 1.. {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => {}
            (x, y) => {
                return format!(
                    "L{n}: -{} | +{}",
                    x.unwrap_or("<eof>").trim(),
                    y.unwrap_or("<eof>").trim()
                );
            }
        }
    }
    unreachable!()
}

#[test]
fn spike_opaque_round_trip_report() {
    let root = repo_root();
    let registry = common::registry();
    let mut rows = vec!["file\tbytes\tcanonical_fixture_registry\tm1\tm2".to_owned()];
    for file in tracked_files(&root) {
        let text = std::fs::read_to_string(root.join(&file)).expect("read");
        // Only the scene crate's own fixtures can be checked with the test registry; the
        // others are checked with `concordia fmt --check` against their projects.
        let canonical = if file.starts_with("crates/concordia-scene/") {
            compare(&text, &format(&text, &registry))
        } else {
            "cli".into()
        };
        let m1 = compare(&text, &spike_roundtrip(&text, SpikeMethod::Reemit));
        let m2 = compare(&text, &spike_roundtrip(&text, SpikeMethod::Slice));
        rows.push(format!("{file}\t{}\t{canonical}\t{m1}\t{m2}", text.len()));
    }
    let report = rows.join("\n");
    println!("{report}");
    let dir = root.join("target/m6-6.0b");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("opaque.tsv"), format!("{report}\n")).expect("write");
}
