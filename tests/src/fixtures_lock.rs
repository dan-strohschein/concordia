//! `tests/fixtures/fixtures.lock.ron` (M5 5.3, ADR-0126): per generated fixture set, the SHA-256
//! of the files it is made from and of the files it made, the editor that made it and the date.
//! A test fails with the set's regenerate command when either side drifts, so hand edits and
//! changed generators can't pass without regenerated fixtures.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The lock file, relative to the repository root.
pub const LOCK: &str = "tests/fixtures/fixtures.lock.ron";

/// Folder names never hashed: caches (Godot's `.godot/` import cache, Python's bytecode and
/// pytest's cache), all git-ignored.
const SKIPPED_DIRS: [&str; 3] = [".godot", "__pycache__", ".pytest_cache"];

/// What a fixture set is made from and makes, as the code that generates it declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetSpec {
    /// The set's name (a key of [`FixturesLock::sets`]).
    pub name: &'static str,
    /// The command that regenerates it.
    pub regenerate: &'static str,
    /// Repository-relative files and folders it is generated from.
    pub inputs: &'static [&'static str],
    /// Repository-relative files and folders it writes.
    pub outputs: &'static [&'static str],
}

/// One recorded set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct FixtureSet {
    /// The command that regenerates it.
    pub regenerate: String,
    /// Files and folders it is generated from.
    pub inputs: Vec<String>,
    /// [`tree_sha256`] of `inputs`.
    pub inputs_sha256: String,
    /// Files and folders it writes.
    pub outputs: Vec<String>,
    /// [`tree_sha256`] of `outputs`.
    pub outputs_sha256: String,
    /// The editor that made it (e.g. `Godot 4.7.2.stable.official.ed1daf0bf`).
    pub editor: String,
    /// When it was last regenerated with a change (YYYY-MM-DD).
    pub date: String,
}

/// The whole lock: every set by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct FixturesLock {
    /// The sets, by name.
    pub sets: BTreeMap<String, FixtureSet>,
}

impl FixturesLock {
    /// Reads the lock under `root` (an empty lock if there is none yet).
    pub fn read(root: &Path) -> Result<Self, String> {
        let path = root.join(LOCK);
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{LOCK}: {e}"))?;
        concordia_scene::read_document(&text).map_err(|e| format!("{LOCK}: {e}"))
    }

    /// Writes the lock under `root` as canonical RON.
    pub fn write(&self, root: &Path) -> Result<(), String> {
        let text = concordia_scene::write_document(self).map_err(|e| format!("{LOCK}: {e}"))?;
        let path = root.join(LOCK);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{LOCK}: {e}"))
    }

    /// Records `spec` as it is now under `root`; the date changes only when a hash did.
    pub fn refresh(
        &mut self,
        root: &Path,
        spec: &SetSpec,
        editor: &str,
        date: &str,
    ) -> Result<(), String> {
        check_date(date)?;
        let set = FixtureSet {
            regenerate: spec.regenerate.to_owned(),
            inputs: owned(spec.inputs),
            inputs_sha256: tree_sha256(root, spec.inputs)?,
            outputs: owned(spec.outputs),
            outputs_sha256: tree_sha256(root, spec.outputs)?,
            editor: editor.to_owned(),
            date: date.to_owned(),
        };
        let date = match self.sets.get(spec.name) {
            Some(old) if same_content(old, &set) => old.date.clone(),
            _ => set.date.clone(),
        };
        self.sets
            .insert(spec.name.to_owned(), FixtureSet { date, ..set });
        Ok(())
    }

    /// Every way `spec` differs from the lock under `root`; each names the regenerate command.
    pub fn drift(&self, root: &Path, spec: &SetSpec) -> Vec<String> {
        let rerun = format!("run `{}`", spec.regenerate);
        let Some(set) = self.sets.get(spec.name) else {
            return vec![format!("{LOCK} has no set {}: {rerun}", spec.name)];
        };
        let mut out = Vec::new();
        if set.inputs != owned(spec.inputs) || set.outputs != owned(spec.outputs) {
            out.push(format!("{}: its file lists changed: {rerun}", spec.name));
        }
        for (side, paths, recorded) in [
            ("inputs", spec.inputs, &set.inputs_sha256),
            ("outputs", spec.outputs, &set.outputs_sha256),
        ] {
            match tree_sha256(root, paths) {
                Ok(hash) if &hash == recorded => {}
                Ok(_) => out.push(format!("{}: its {side} changed: {rerun}", spec.name)),
                Err(e) => out.push(format!("{}: {e}: {rerun}", spec.name)),
            }
        }
        out
    }
}

/// SHA-256 over `paths` (files, or folders walked recursively) under `root`: one line per file,
/// sorted by path, `<sha256 of its bytes>  <path>` as `shasum -a 256` prints it.
pub fn tree_sha256(root: &Path, paths: &[&str]) -> Result<String, String> {
    if paths.is_empty() {
        return Err("no paths to hash".to_owned());
    }
    let mut files = Vec::new();
    for path in paths {
        let full = root.join(path);
        if !full.exists() {
            return Err(format!("{path} does not exist"));
        }
        collect(&full, &mut files)?;
    }
    let mut lines: Vec<String> = files
        .iter()
        .map(|file| file_line(root, file))
        .collect::<Result<_, _>>()?;
    lines.sort_by(|a, b| a[64..].cmp(&b[64..]));
    lines.dedup();
    Ok(hex(&Sha256::digest(lines.concat().as_bytes())))
}

/// `<sha256>  <relative path>\n` for one file.
fn file_line(root: &Path, file: &Path) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let relative = file
        .strip_prefix(root)
        .map_err(|_| format!("{} is outside {}", file.display(), root.display()))?;
    let unix: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Ok(format!(
        "{}  {}\n",
        hex(&Sha256::digest(&bytes)),
        unix.join("/")
    ))
}

/// Every file at or under `path`, skipping editor caches.
fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_file() {
        out.push(path.to_owned());
        return Ok(());
    }
    let entries = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", path.display()))?;
        let child = entry.path();
        if child.is_dir() && SKIPPED_DIRS.iter().any(|s| entry.file_name() == *s) {
            continue;
        }
        collect(&child, out)?;
    }
    Ok(())
}

fn same_content(a: &FixtureSet, b: &FixtureSet) -> bool {
    FixtureSet {
        date: String::new(),
        ..a.clone()
    } == FixtureSet {
        date: String::new(),
        ..b.clone()
    }
}

fn check_date(date: &str) -> Result<(), String> {
    let ok = date.len() == 10
        && date.char_indices().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    if ok {
        Ok(())
    } else {
        Err(format!("date {date:?} must be YYYY-MM-DD"))
    }
}

fn owned(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| (*p).to_owned()).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
