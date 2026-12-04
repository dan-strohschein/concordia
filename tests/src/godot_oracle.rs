//! Checks of the Godot sample (M5 5.3): its files against `GENERATED.ron`, the node paths its
//! scenes declare, and its oracle captures (`tests/fixtures/godot/oracle`), which
//! `tools/godot-oracle/run.sh sample` makes with the prebuilt Godot 4.7.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::godot_sample::{MANIFEST, Manifest};

/// Godot's own sidecars beside imported files and scripts, the only files the script doesn't write.
pub const GODOT_SIDECARS: [&str; 2] = [".import", ".uid"];

/// The capture kinds `tools/godot-oracle/run.sh sample` writes, one `<kind>.json` each.
pub const CAPTURES: [&str; 3] = ["scene_bounds", "probe", "trace"];

/// Every file under `sample` (relative, `/`-separated, sorted), skipping Godot's `.godot` cache.
pub fn sample_files(sample: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    walk(sample, sample, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != ".godot" {
                walk(root, &path, out)?;
            }
            continue;
        }
        let relative = path.strip_prefix(root).map_err(|e| e.to_string())?;
        let parts: Vec<_> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        out.push(parts.join("/"));
    }
    Ok(())
}

/// Problems with the sample's files: any not in the manifest (Godot's sidecars of listed files
/// aside), listed but missing, binary but not from `concordia-gen`, or a missing MIT licence.
pub fn audit(sample: &Path) -> Result<Vec<String>, String> {
    let manifest = Manifest::read(sample)?;
    let listed: BTreeMap<&str, &str> = manifest
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.source.as_str()))
        .collect();
    let present: BTreeSet<String> = sample_files(sample)?.into_iter().collect();
    let mut problems = Vec::new();
    for file in &present {
        problems.extend(audit_file(sample, file, &listed));
    }
    for path in listed.keys() {
        if !present.contains(*path) {
            problems.push(format!("{path} is listed in {MANIFEST} but missing"));
        }
    }
    let license = std::fs::read_to_string(sample.join("LICENSE")).unwrap_or_default();
    if !license.starts_with("MIT License") || !listed.contains_key("LICENSE") {
        problems.push("LICENSE must be the generated MIT licence".to_owned());
    }
    Ok(problems)
}

/// One file's problem, if any.
fn audit_file(sample: &Path, file: &str, listed: &BTreeMap<&str, &str>) -> Option<String> {
    if file == MANIFEST {
        return None;
    }
    if let Some(owner) = GODOT_SIDECARS.iter().find_map(|s| file.strip_suffix(s)) {
        return (!listed.contains_key(owner))
            .then(|| format!("{file} is a Godot sidecar of {owner}, which is not generated"));
    }
    let Some(source) = listed.get(file) else {
        return Some(format!("{file} is not in {MANIFEST} (not generated)"));
    };
    let binary = std::fs::read(sample.join(file))
        .map(|b| std::str::from_utf8(&b).is_err())
        .unwrap_or(true);
    (binary && !source.starts_with("concordia-gen "))
        .then(|| format!("{file} is binary but not made by concordia-gen ({source})"))
}

/// Node paths (relative to the scene root, `.` for the root) declared in a `.tscn`'s text.
pub fn tscn_node_paths(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let Some(header) = line.strip_prefix("[node ") else {
            continue;
        };
        let name = attribute(header, "name")
            .ok_or_else(|| format!("line {}: a [node] without a name", n + 1))?;
        out.push(match attribute(header, "parent").as_deref() {
            None => ".".to_owned(),
            Some(".") => name,
            Some(parent) => format!("{parent}/{name}"),
        });
    }
    Ok(out)
}

/// A quoted `key="value"` in a section header.
fn attribute(header: &str, key: &str) -> Option<String> {
    let start = header.find(&format!("{key}=\""))? + key.len() + 2;
    let end = header[start..].find('"')? + start;
    Some(header[start..end].to_owned())
}

/// `GODOT_BIN`, else the toolchain's prebuilt Godot 4.7; `None` when it isn't there.
pub fn godot_bin() -> Option<PathBuf> {
    let path = std::env::var_os("GODOT_BIN").map_or_else(
        || crate::repo_root().join("target/toolchain/godot/4.7/godot"),
        PathBuf::from,
    );
    path.is_file().then_some(path)
}

/// `Ok` when `kind` is one of [`CAPTURES`], else an error naming them (checked before Godot runs).
pub fn check_capture_kind(kind: &str) -> Result<(), String> {
    if !CAPTURES.contains(&kind) {
        return Err(format!("unknown capture {kind}; known: {CAPTURES:?}"));
    }
    Ok(())
}

/// Runs `tools/godot-oracle/run.sh sample <kind>` on the sample at `sample`, writing to `out`.
pub fn capture(godot: &Path, sample: &Path, out: &Path, kind: &str) -> Result<(), String> {
    check_capture_kind(kind)?;
    let script = crate::repo_root().join("tools/godot-oracle/run.sh");
    let output = Command::new(script)
        .args(["sample", kind])
        .env("GODOT_BIN", godot)
        .env("GODOT_SAMPLE", sample)
        .env("GODOT_ORACLE_OUT", out)
        .output()
        .map_err(|e| format!("run.sh: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "run.sh sample {kind} failed ({}):\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

/// A node in `scene_bounds.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedNode {
    /// Its Godot class.
    pub class: String,
    /// Its global transform (basis columns x, y, z, then origin), for `Node3D`s.
    pub transform: Option<[f64; 12]>,
    /// Its world AABB (position, size), for `VisualInstance3D`s.
    pub aabb: Option<[f64; 6]>,
}

/// `scene_bounds.json`: every scene's nodes by path, instanced scenes' nodes included.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneBounds {
    /// The capture's kind (`scene_bounds`).
    pub kind: String,
    /// Godot's version string.
    pub godot: String,
    /// Scene `res://` path → node path → node.
    pub scenes: BTreeMap<String, BTreeMap<String, CapturedNode>>,
}

/// One sampled physics frame of `trace.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceSample {
    /// The physics frame (1 = the first).
    pub frame: u32,
    /// Events that happened on this frame (e.g. `pickup_collected`).
    pub events: Vec<String>,
    /// The player's global position.
    pub player: [f64; 3],
    /// The pickup's bob height above its rest.
    pub pickup_bob: f64,
    /// The pickup's yaw (radians).
    pub pickup_yaw: f64,
    /// Whether the pickup is still active.
    pub pickup_active: bool,
    /// The door's yaw (radians).
    pub door_yaw: f64,
    /// `GameState.score`.
    pub score: i64,
    /// The character's locomotion state (`idle` or `walk`).
    pub anim_state: String,
}

/// `trace.json`: the level run at a fixed 60 Hz with the scripted input.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    /// The capture's kind (`trace`).
    pub kind: String,
    /// Godot's version string.
    pub godot: String,
    /// Physics ticks per second.
    pub hz: u32,
    /// Frames run.
    pub frames: u32,
    /// Every frame sampled: every `every`th one, plus event frames.
    pub every: u32,
    /// The samples, by frame.
    pub samples: Vec<TraceSample>,
}
