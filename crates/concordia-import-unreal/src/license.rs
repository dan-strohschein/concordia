//! Unreal licence evidence (M5 5.13, ADR-0125), from the bundle's manifest: `/Engine`
//! references, paths under folders Epic's templates and starter content create, metadata tags
//! that name a store, and, only when the user opted in, package paths found in the local Fab
//! cache. The cache is only listed (names and file types), never opened, written or reported by
//! location.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use concordia_interchange::license::{
    Confidence, Evidence, EvidenceKind, LicenseFinding, LicenseOrigin, LicenseScan,
};

use crate::sidecar::Manifest;

/// Folders Unreal Engine's project templates and starter content create under `/Game`.
pub const EPIC_SAMPLE_FOLDERS: [&str; 13] = [
    "/Game/StarterContent/",
    "/Game/ThirdPerson/",
    "/Game/ThirdPersonBP/",
    "/Game/FirstPerson/",
    "/Game/FirstPersonBP/",
    "/Game/FPWeapon/",
    "/Game/TopDown/",
    "/Game/TopDownBP/",
    "/Game/VehicleTemplate/",
    "/Game/LevelPrototyping/",
    "/Game/Characters/Mannequins/",
    "/Game/Characters/Mannequin_UE4/",
    "/Game/Mannequin/",
];
/// Words in a tag's name or value that name a store.
const STORE_WORDS: [&str; 4] = ["fab", "marketplace", "megascans", "quixel"];
/// How deep the cache walk goes.
const CACHE_DEPTH: usize = 32;

/// Every piece of evidence the manifest (and an opted-in cache) gives.
pub(crate) fn evidence(manifest: &Manifest, scan: &LicenseScan) -> Vec<LicenseFinding> {
    let mut out = Vec::new();
    engine_refs(manifest, &mut out);
    let objects = object_paths(manifest);
    sample_paths(&objects, &mut out);
    tags(manifest, &mut out);
    if let Some(cache) = &scan.fab_cache {
        cache_matches(cache, &objects, &mut out);
    }
    out
}

fn finding(object_path: &str, evidence: Evidence) -> LicenseFinding {
    LicenseFinding {
        subject: format!("unreal:{object_path}"),
        evidence,
    }
}

fn engine_refs(manifest: &Manifest, out: &mut Vec<LicenseFinding>) {
    for r in &manifest.engine_refs {
        out.push(finding(
            r,
            Evidence {
                kind: EvidenceKind::EngineReference,
                detail: format!(
                    "the content references {r}, Unreal Engine's own content; the exporter never copies it and the import uses Concordia's defaults"
                ),
                confidence: Confidence::High,
                suggests: LicenseOrigin::UnrealEngineContent,
            },
        ));
    }
}

/// The objects the bundle holds, refers to as skipped, or tags.
fn object_paths(manifest: &Manifest) -> BTreeSet<String> {
    manifest
        .files
        .iter()
        .map(|f| f.source.clone())
        .chain(manifest.skipped.iter().map(|s| s.object_path.clone()))
        .chain(manifest.asset_tags.iter().map(|t| t.object_path.clone()))
        .collect()
}

fn sample_paths(objects: &BTreeSet<String>, out: &mut Vec<LicenseFinding>) {
    for object in objects {
        let Some(folder) = EPIC_SAMPLE_FOLDERS.iter().find(|f| object.starts_with(**f)) else {
            continue;
        };
        out.push(finding(
            object,
            Evidence {
                kind: EvidenceKind::PathPattern,
                detail: format!(
                    "the path is under {folder}, a folder Unreal Engine's templates or starter content create"
                ),
                confidence: Confidence::Medium,
                suggests: LicenseOrigin::EpicSampleOrStarter,
            },
        ));
    }
}

fn tags(manifest: &Manifest, out: &mut Vec<LicenseFinding>) {
    for record in &manifest.asset_tags {
        for (name, value) in &record.tags {
            if !names_a_store(name) && !names_a_store(value) {
                continue;
            }
            out.push(finding(
                &record.object_path,
                Evidence {
                    kind: EvidenceKind::AssetTag,
                    detail: format!("metadata tag {name} = {value:?}"),
                    confidence: Confidence::Medium,
                    suggests: LicenseOrigin::FabOrMarketplace {
                        hint: format!("metadata tag {name}"),
                    },
                },
            ));
        }
    }
}

/// Whether a word of `text` (split at non-letters and case changes) is a store's name.
fn names_a_store(text: &str) -> bool {
    let mut words = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if !c.is_alphanumeric()
            || (c.is_uppercase() && word.chars().last().is_some_and(char::is_lowercase))
        {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.push(c.to_ascii_lowercase());
        }
    }
    words.push(word);
    words.iter().any(|w| STORE_WORDS.contains(&w.as_str()))
}

/// Packages in the cache (`<pack>/.../Content/<path>.uasset` → `/Game/<path>`), by package.
fn cache_packages(cache: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(cache.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth < CACHE_DEPTH {
                stack.push((path, depth + 1));
            } else if kind.is_file()
                && let Some((package, pack)) = package_of(cache, &path)
            {
                out.entry(package).or_insert(pack);
            }
        }
    }
    out
}

/// `/Game/<path>` and the pack folder of a cached `.uasset` or `.umap`.
fn package_of(cache: &Path, file: &Path) -> Option<(String, String)> {
    let ext = file.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "uasset" && ext != "umap" {
        return None;
    }
    let stem = file.strip_prefix(cache).ok()?.with_extension("");
    let rel: Vec<&str> = stem
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<_>>()?;
    let content = rel.iter().position(|c| *c == "Content")?;
    let pack = if content == 0 { "(cache root)" } else { rel[0] };
    let rest = rel.get(content + 1..).filter(|r| !r.is_empty())?;
    Some((format!("/Game/{}", rest.join("/")), pack.to_owned()))
}

fn cache_matches(cache: &Path, objects: &BTreeSet<String>, out: &mut Vec<LicenseFinding>) {
    let packages = cache_packages(cache);
    for object in objects {
        let package = object.split(['.', ':']).next().unwrap_or(object);
        let Some(pack) = packages.get(package) else {
            continue;
        };
        out.push(finding(
            object,
            Evidence {
                kind: EvidenceKind::CacheMatch,
                detail: format!(
                    "the package {package} is in the local Fab cache, pack {pack:?} (matched by path, not by content)"
                ),
                confidence: Confidence::Medium,
                suggests: LicenseOrigin::FabOrMarketplace {
                    hint: format!("local Fab cache pack {pack}"),
                },
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_words_are_whole_words() {
        assert!(names_a_store("Fab synthetic-listing"));
        assert!(names_a_store("FabListing"));
        assert!(names_a_store("from_Megascans"));
        assert!(!names_a_store("prefab fabric"));
        assert!(!names_a_store("Prefabricated"));
    }

    #[test]
    fn every_sample_folder_is_flagged_and_only_at_the_start() {
        let objects: BTreeSet<String> = EPIC_SAMPLE_FOLDERS
            .iter()
            .map(|f| format!("{f}A.A"))
            .chain(["/Game/Archive/Game/StarterContent/B.B".to_owned()])
            .collect();
        let mut out = Vec::new();
        sample_paths(&objects, &mut out);
        let flagged: BTreeSet<&str> = out.iter().map(|f| f.subject.as_str()).collect();
        assert_eq!(flagged.len(), EPIC_SAMPLE_FOLDERS.len(), "{flagged:#?}");
        for f in EPIC_SAMPLE_FOLDERS {
            assert!(flagged.contains(format!("unreal:{f}A.A").as_str()), "{f}");
        }
    }

    #[test]
    fn cached_packages_map_to_game_paths() {
        let root = Path::new("/c");
        assert_eq!(
            package_of(root, Path::new("/c/Pack/data/Content/Props/SM_A.uasset")),
            Some(("/Game/Props/SM_A".into(), "Pack".into()))
        );
        assert_eq!(
            package_of(root, Path::new("/c/Content/Map.umap")),
            Some(("/Game/Map".into(), "(cache root)".into()))
        );
        assert_eq!(
            package_of(root, Path::new("/c/Pack/data/Content/a.txt")),
            None
        );
        assert_eq!(package_of(root, Path::new("/c/Pack/SM_A.uasset")), None);
    }
}
