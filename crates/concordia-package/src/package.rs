//! A package on disk: `package.ron` plus its packs, base first (ADR-0400 D7). M19 writes one.

use std::path::Path;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::{PackageError, io};
use crate::pack::{Entries, PACK_EXTENSION, PackSet, check_name, write_loose, write_pack};

/// The package description's file name.
pub const PACKAGE_FILE: &str = "package.ron";

/// The only `package.ron` format this engine reads and writes.
pub const PACKAGE_FORMAT: u32 = 1;

/// The engine version packages record.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The base pack's name (without extension).
pub const BASE_PACK: &str = "base";

/// `package.ron`: what the package is and its packs, base first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    /// Format version (1).
    pub format: u32,
    /// The game (its `[project] name`).
    pub game: String,
    /// The game's version.
    pub version: String,
    /// The engine version that cooked it.
    pub engine_version: String,
    /// The GPU backend its shaders are for (`metal` or `vulkan`).
    pub backend: String,
    /// The scene the game opens (project-relative).
    pub entry_scene: String,
    /// Pack file or folder names beside `package.ron`, base first; later ones overlay earlier.
    pub packs: Vec<String>,
}

/// The backend `package.ron` records for a package without shaders.
pub const NO_BACKEND: &str = "none";

/// What a player binary says about its build (`--describe-build`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerInfo {
    /// The engine's version.
    pub engine_version: String,
    /// It serves the Engine API on localhost.
    pub engine_api: bool,
    /// It links the renderer (a server mustn't).
    #[serde(default)]
    pub renderer: bool,
    /// It was built with optimizations.
    pub optimized: bool,
}

impl PackageManifest {
    /// Checks the format, the required names and the pack list (plain, distinct names).
    pub fn validate(&self) -> Result<(), PackageError> {
        let bad = |m: String| Err(PackageError::Manifest(m));
        if self.format != PACKAGE_FORMAT {
            return bad(format!("format {} is not {PACKAGE_FORMAT}", self.format));
        }
        for (field, value) in [
            ("game", &self.game),
            ("version", &self.version),
            ("engine_version", &self.engine_version),
            ("backend", &self.backend),
            ("entry_scene", &self.entry_scene),
        ] {
            if value.trim().is_empty() {
                return bad(format!("{field} is empty"));
            }
        }
        if self.packs.is_empty() {
            return bad("packs is empty: a package needs its base pack".into());
        }
        for (i, pack) in self.packs.iter().enumerate() {
            if check_name(pack).is_err() || pack.contains('/') {
                return bad(format!("packs[{i}] {pack:?} is not a plain file name"));
            }
            if self.packs[..i].contains(pack) {
                return bad(format!("packs[{i}] {pack:?} is listed twice"));
            }
        }
        Ok(())
    }

    /// Reads and checks `package.ron` text.
    pub fn read(text: &str) -> Result<Self, PackageError> {
        let manifest: Self = concordia_scene::read_document(text)
            .map_err(|e| PackageError::Manifest(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Its canonical text.
    pub fn write(&self) -> Result<String, PackageError> {
        self.validate()?;
        concordia_scene::write_document(self).map_err(|e| PackageError::Manifest(e.to_string()))
    }
}

/// How a pack is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// One memory-mapped `.cpak` file (the default).
    #[default]
    Packed,
    /// A folder of uncompressed blobs and a text index (`--loose`, for debugging).
    Loose,
}

impl Layout {
    /// The pack's file or folder name for `stem`.
    pub fn pack_name(self, stem: &str) -> String {
        match self {
            Self::Packed => format!("{stem}.{PACK_EXTENSION}"),
            Self::Loose => stem.to_owned(),
        }
    }
}

/// Writes `entries` as pack `name` (a file or folder) in `dir`.
pub fn write_pack_as(
    dir: &Path,
    name: &str,
    entries: &Entries,
    layout: Layout,
) -> Result<(), PackageError> {
    match layout {
        Layout::Packed => write_pack(&dir.join(name), entries),
        Layout::Loose => write_loose(&dir.join(name), entries),
    }
}

/// Writes a one-pack package into `dir` (made if missing): the base pack, then `package.ron`
/// naming it. `manifest.packs` is replaced by the base pack.
pub fn write_package(
    dir: &Path,
    mut manifest: PackageManifest,
    entries: &Entries,
    layout: Layout,
) -> Result<PackageManifest, PackageError> {
    std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    let base = layout.pack_name(BASE_PACK);
    manifest.packs = vec![base.clone()];
    let text = manifest.write()?;
    write_pack_as(dir, &base, entries, layout)?;
    let path = dir.join(PACKAGE_FILE);
    std::fs::write(&path, text).map_err(|e| io(&path, e))?;
    Ok(manifest)
}

/// Opens the package in `dir`: its description and its packs, overlaid in order.
pub fn open_package(dir: &Path) -> Result<(PackageManifest, PackSet), PackageError> {
    let path = dir.join(PACKAGE_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
    let manifest = PackageManifest::read(&text)?;
    let mut set = PackSet::new();
    for pack in &manifest.packs {
        set = set.with(PackSet::open_pack(&dir.join(pack))?);
    }
    Ok((manifest, set))
}

/// The prefix of a packed project file's entry.
const FILE_PREFIX: &str = "file/";

/// Writes the package's project files (`file/…` entries: scenes, templates, the manifest, game
/// code) under `dir`, a per-user cache the game's engine reads them from, and removes files
/// there the package no longer holds (`.concordia`, the engine's own data, stays). Unchanged
/// files aren't rewritten. Returns how many files the package holds.
pub fn unpack_files(set: &PackSet, dir: &Path) -> Result<usize, PackageError> {
    let mut kept = std::collections::BTreeSet::new();
    for name in set.names() {
        let Some(rel) = name.strip_prefix(FILE_PREFIX) else {
            continue;
        };
        check_name(rel)?;
        let bytes = set
            .get(&name)?
            .ok_or_else(|| PackageError::Manifest(format!("{name} vanished while unpacking")))?;
        let path = dir.join(rel);
        if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
            }
            std::fs::write(&path, &bytes).map_err(|e| io(&path, e))?;
        }
        kept.insert(path);
    }
    remove_stale(dir, &kept)?;
    Ok(kept.len())
}

/// Removes every file under `dir` outside `kept`, skipping `.concordia`.
fn remove_stale(
    dir: &Path,
    kept: &std::collections::BTreeSet<std::path::PathBuf>,
) -> Result<(), PackageError> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path == dir.join(".concordia") {
                continue;
            }
            match entry.file_type().map_err(|e| io(&path, e))?.is_dir() {
                true => stack.push(path),
                false if !kept.contains(&path) => {
                    std::fs::remove_file(&path).map_err(|e| io(&path, e))?;
                }
                false => {}
            }
        }
    }
    Ok(())
}
