//! The packaging report (M19 19.9): what a build made, how big each kind of data is, and what
//! needs attention. Written beside the bundle, never inside it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use concordia_assets::{AssetKind, artifact_entry};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::code::{CODE_INDEX, PLUGIN_PREFIX, PackedCode, SCRIPT_PREFIX};
use crate::cook::Reach;
use crate::error::{MissingVariant, PackageError, io};
use crate::pack::PackSet;
use crate::package::open_package;
use crate::shaders::SHADER_PREFIX;
use crate::ship::Bundle;

/// The report's file name in the output folder.
pub const PACKAGE_REPORT_FILE: &str = "package-report.ron";

/// How much one kind of data takes in the pack.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub struct KindSize {
    /// `textures`, `meshes`, `shaders`, `code`, `files`, ...
    pub kind: String,
    /// Pack entries.
    pub entries: u64,
    /// Bytes once read.
    pub bytes: u64,
    /// Bytes on disk; data several entries share counts once.
    pub packed_bytes: u64,
}

/// What a packaging run made, or why it failed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub struct PackageReport {
    /// The bundle was made.
    pub ok: bool,
    /// Why it wasn't.
    pub error: Option<String>,
    /// The game's name.
    pub game: String,
    /// Its version.
    pub version: String,
    /// A dev build: it serves the Engine API on localhost. Never hand one to players.
    pub dev: bool,
    /// The dedicated server, not the game.
    pub server: bool,
    /// The GPU backend its shaders are for (`none` for a server, which has none).
    pub backend: String,
    /// The bundle, relative to the output folder.
    pub bundle: Option<String>,
    /// The program to run, relative to the output folder.
    pub executable: Option<String>,
    /// The archive to hand out, relative to the output folder.
    pub archive: Option<String>,
    /// The archive's bytes.
    pub archive_bytes: u64,
    /// The player binary's bytes.
    pub player_bytes: u64,
    /// The pack's contents by kind, largest on disk first.
    pub sizes: Vec<KindSize>,
    /// Shader variants the game needs that don't compile. Any of them stops the build.
    pub missing_variants: Vec<MissingVariant>,
    /// Problems that didn't stop the build.
    pub warnings: Vec<String>,
    /// Shipped assets whose licence the project doesn't state.
    pub unstated_licences: Vec<String>,
    /// Native modules and plugins linked into the game's own player: packaging it needs Rust,
    /// playing it doesn't.
    pub native_code: Vec<String>,
}

impl PackageReport {
    /// Records what `bundle`, made in `out`, holds.
    pub(crate) fn succeed(&mut self, bundle: &Bundle, out: &Path) -> Result<(), PackageError> {
        let (manifest, packs) = open_package(&bundle.packaged.dir)?;
        let index = PackedCode::read(&packs)?.index;
        self.ok = true;
        self.backend = manifest.backend;
        self.bundle = Some(relative(&bundle.root, out));
        self.executable = Some(relative(&bundle.executable, out));
        self.archive = Some(relative(&bundle.archive, out));
        self.archive_bytes = file_len(&bundle.archive)?;
        self.player_bytes = file_len(&bundle.executable)?;
        self.sizes = sizes(&packs, &bundle.packaged.reach)?;
        self.warnings.extend(bundle.warnings.iter().cloned());
        self.unstated_licences = bundle.licences.unstated().map(str::to_owned).collect();
        self.native_code = index.native.into_keys().chain(index.plugins).collect();
        Ok(())
    }

    /// Records why there is no bundle.
    pub(crate) fn fail(&mut self, error: &PackageError) {
        self.ok = false;
        self.error = Some(error.to_string());
        if let PackageError::MissingVariants(missing) = error {
            self.missing_variants.clone_from(missing);
        }
    }

    /// Writes the report in the output folder `out`, and returns its path.
    pub fn write(&self, out: &Path) -> Result<PathBuf, PackageError> {
        std::fs::create_dir_all(out).map_err(|e| io(out, e))?;
        let path = out.join(PACKAGE_REPORT_FILE);
        let text = concordia_scene::write_document(self).map_err(|e| io(&path, e))?;
        std::fs::write(&path, text).map_err(|e| io(&path, e))?;
        Ok(path)
    }

    /// The report of the last build into `out`, if there is one.
    pub fn read(out: &Path) -> Result<Option<Self>, PackageError> {
        let path = out.join(PACKAGE_REPORT_FILE);
        if !path.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
        concordia_scene::read_document(&text)
            .map(Some)
            .map_err(|e| io(&path, e))
    }
}

/// `path` inside `out`, `/`-separated.
fn relative(path: &Path, out: &Path) -> String {
    let path = path.strip_prefix(out).unwrap_or(path);
    path.to_string_lossy().replace('\\', "/")
}

fn file_len(path: &Path) -> Result<u64, PackageError> {
    std::fs::metadata(path)
        .map(|m| m.len())
        .map_err(|e| io(path, e))
}

/// The entries of `packs` by kind, largest on disk first.
fn sizes(packs: &PackSet, reach: &Reach) -> Result<Vec<KindSize>, PackageError> {
    let assets = asset_kinds(reach);
    let mut kinds: BTreeMap<&str, KindSize> = BTreeMap::new();
    let mut counted = BTreeSet::new();
    for name in packs.names() {
        let kind = entry_kind(&name, &assets);
        let size = kinds.entry(kind).or_insert_with(|| KindSize {
            kind: kind.to_owned(),
            ..KindSize::default()
        });
        size.entries += 1;
        size.bytes += packs.get(&name)?.map_or(0, |b| b.len() as u64);
        if let Some(blob) = packs.stored(&name).filter(|b| counted.insert(b.hash)) {
            size.packed_bytes += blob.bytes;
        }
    }
    let mut sizes: Vec<KindSize> = kinds.into_values().collect();
    sizes.sort_by(|a, b| (b.packed_bytes, &a.kind).cmp(&(a.packed_bytes, &b.kind)));
    Ok(sizes)
}

/// Each asset entry's kind, by entry name.
fn asset_kinds(reach: &Reach) -> BTreeMap<String, AssetKind> {
    let assets = reach.assets.assets.iter();
    assets
        .flat_map(|(id, asset)| {
            let artifacts = asset.artifacts.iter();
            artifacts.map(|(sub, kind)| (artifact_entry(*id, sub), *kind))
        })
        .collect()
}

/// What the report calls the entry `name`.
fn entry_kind(name: &str, assets: &BTreeMap<String, AssetKind>) -> &'static str {
    if let Some(kind) = assets.get(name) {
        return asset_kind(*kind);
    }
    let code =
        name == CODE_INDEX || name.starts_with(SCRIPT_PREFIX) || name.starts_with(PLUGIN_PREFIX);
    match code {
        true => "code",
        false if name.starts_with(SHADER_PREFIX) => "shaders",
        false => "files",
    }
}

fn asset_kind(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Texture | AssetKind::Lut => "textures",
        AssetKind::Mesh | AssetKind::Skin => "meshes",
        AssetKind::Material => "materials",
        AssetKind::Prefab | AssetKind::Light | AssetKind::Camera => "prefabs",
        AssetKind::Clip | AssetKind::AnimGraph | AssetKind::Rig | AssetKind::Skeleton => {
            "animation"
        }
        AssetKind::Sound | AssetKind::Cue => "audio",
        AssetKind::Font | AssetKind::Theme => "ui",
        AssetKind::VfxEffect | AssetKind::VfxModule => "effects",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::{Entries, write_pack};

    /// Entries group by kind; two entries with the same bytes take their disk space once.
    #[test]
    fn sizes_group_entries_by_kind_and_count_shared_data_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.cpak");
        let same = vec![7u8; 4096];
        let entries = Entries::from([
            ("shader/a".to_owned(), same.clone()),
            ("shader/b".to_owned(), same),
            ("script/rules.wasm".to_owned(), vec![1, 2, 3]),
            ("file/concordia.toml".to_owned(), vec![4]),
        ]);
        write_pack(&path, &entries).unwrap();
        let packs = PackSet::new().with(PackSet::open_pack(&path).unwrap());
        let sizes = sizes(&packs, &Reach::default()).unwrap();
        let of = |kind: &str| sizes.iter().find(|s| s.kind == kind).unwrap();
        assert_eq!((of("shaders").entries, of("shaders").bytes), (2, 8192));
        let blob = packs.stored("shader/a").unwrap().bytes;
        assert!(blob < 4096);
        assert_eq!(of("shaders").packed_bytes, blob);
        assert_eq!((of("code").bytes, of("files").bytes), (3, 1));
        assert_eq!(sizes[0].kind, "shaders", "the largest first");
    }
}
