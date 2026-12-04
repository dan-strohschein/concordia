//! Unreal licence evidence (M5 5.13): `/Engine` references, Epic sample and template paths,
//! asset metadata tags, and the local Fab cache only when the user opts in, read-only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_interchange::IxFormat;
use concordia_interchange::license::{
    Confidence, EvidenceKind, LicenseDeclarations, LicenseFinding, LicenseOrigin, LicenseScan,
    LicenseSubject, build_report,
};
use sha2::{Digest, Sha256};

use crate::common::{edit_json, edited, format, sample, sample_root};

fn evidence(root: &Path, scan: &LicenseScan) -> Vec<LicenseFinding> {
    format().license_evidence(root, scan).unwrap()
}

fn of_kind(found: &[LicenseFinding], kind: EvidenceKind) -> Vec<&LicenseFinding> {
    found.iter().filter(|f| f.evidence.kind == kind).collect()
}

/// A synthetic Fab cache from our own bytes: one pack whose `Content/` mirrors the sample's crate.
fn fab_cache() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for rel in [
        "SyntheticPack/data/Content/Meshes/SM_Crate.uasset",
        "SyntheticPack/data/Content/Meshes/SM_NotInTheBundle.uasset",
        "SyntheticPack/manifest.txt",
    ] {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("synthetic fixture bytes for {rel}\n")).unwrap();
    }
    dir
}

fn opted_in(cache: &Path) -> LicenseScan {
    LicenseScan {
        fab_cache: Some(cache.to_path_buf()),
    }
}

#[test]
fn engine_content_reference_always_listed_as_unreal_engine_content() {
    let found = evidence(&sample_root(), &LicenseScan::default());
    let engine = of_kind(&found, EvidenceKind::EngineReference);
    let subjects: Vec<&str> = engine.iter().map(|f| f.subject.as_str()).collect();
    assert_eq!(
        subjects,
        [
            "unreal:/Engine/BasicShapes/BasicShapeMaterial.BasicShapeMaterial",
            "unreal:/Engine/BasicShapes/Cube.Cube",
            "unreal:/Engine/EngineMaterials/DefaultNormal.DefaultNormal",
            "unreal:/Engine/EngineResources/DefaultTexture.DefaultTexture",
        ]
    );
    for f in &engine {
        assert_eq!(f.evidence.confidence, Confidence::High);
        assert_eq!(f.evidence.suggests, LicenseOrigin::UnrealEngineContent);
    }
    // Even when the user declares a licence over it, it is shown as engine content.
    let declared =
        LicenseDeclarations::parse("[[declare]]\npath = \"/Engine/\"\nlicense = \"mine\"\n")
            .unwrap();
    let doc = sample();
    let subject = LicenseSubject {
        importer: "unreal",
        source: "Unreal 5.4",
        assets: &doc.assets,
    };
    let report = build_report(subject, found, &declared).unwrap();
    let cube = report
        .entries
        .iter()
        .find(|e| e.asset == "unreal:/Engine/BasicShapes/Cube.Cube")
        .unwrap();
    assert_eq!(cube.origin, LicenseOrigin::UnrealEngineContent);
    assert!(
        cube.evidence
            .iter()
            .any(|e| e.kind == EvidenceKind::UserDeclaration),
        "the declaration is kept: {cube:#?}"
    );
}

#[test]
fn epic_sample_path_pattern_flagged() {
    let bundle = edited(|root| {
        edit_json(root, "bundle.json", |m| {
            let files = m["files"].as_array_mut().unwrap();
            let crate_glb = files
                .iter_mut()
                .find(|f| f["path"] == "meshes/Meshes/SM_Crate.glb")
                .unwrap();
            crate_glb["source"] = "/Game/StarterContent/Props/SM_Chair.SM_Chair".into();
            let pillar = files
                .iter_mut()
                .find(|f| f["path"] == "meshes/Meshes/SM_Pillar.glb")
                .unwrap();
            pillar["source"] = "/Game/MyStarterContentCopy/SM_Pillar.SM_Pillar".into();
        });
    });
    let found = evidence(bundle.path(), &LicenseScan::default());
    let flagged = of_kind(&found, EvidenceKind::PathPattern);
    assert_eq!(flagged.len(), 1, "{found:#?}");
    let f = flagged[0];
    assert_eq!(
        f.subject,
        "unreal:/Game/StarterContent/Props/SM_Chair.SM_Chair"
    );
    assert_eq!(f.evidence.confidence, Confidence::Medium);
    assert_eq!(f.evidence.suggests, LicenseOrigin::EpicSampleOrStarter);
    assert!(
        f.evidence.detail.contains("/Game/StarterContent/"),
        "{f:#?}"
    );
}

#[test]
fn asset_tags_that_name_a_store_are_listed() {
    let found = evidence(&sample_root(), &LicenseScan::default());
    let tags = of_kind(&found, EvidenceKind::AssetTag);
    assert_eq!(tags.len(), 1, "only the tag naming a store: {found:#?}");
    let f = tags[0];
    assert_eq!(f.subject, "unreal:/Game/Meshes/SM_Pillar.SM_Pillar");
    assert_eq!(f.evidence.confidence, Confidence::Medium);
    assert!(
        matches!(&f.evidence.suggests, LicenseOrigin::FabOrMarketplace { hint } if hint.contains("SourceListing")),
        "{f:#?}"
    );
    // "prefab" and "fabric" are not "Fab".
    let bundle = edited(|root| {
        edit_json(root, "bundle.json", |m| {
            m["asset_tags"][0]["tags"] = serde_json::json!({"Kind": "prefab fabric"});
        });
    });
    assert!(
        of_kind(
            &evidence(bundle.path(), &LicenseScan::default()),
            EvidenceKind::AssetTag
        )
        .is_empty()
    );
}

#[test]
fn fab_cache_match_requires_opt_in() {
    let cache = fab_cache();
    let without = evidence(&sample_root(), &LicenseScan::default());
    assert!(
        of_kind(&without, EvidenceKind::CacheMatch).is_empty(),
        "no cache scan without the opt-in"
    );
    let with = evidence(&sample_root(), &opted_in(cache.path()));
    let matches = of_kind(&with, EvidenceKind::CacheMatch);
    assert_eq!(matches.len(), 1, "{with:#?}");
    let f = matches[0];
    assert_eq!(f.subject, "unreal:/Game/Meshes/SM_Crate.SM_Crate");
    assert_eq!(f.evidence.confidence, Confidence::Medium);
    assert!(
        matches!(&f.evidence.suggests, LicenseOrigin::FabOrMarketplace { hint } if hint.contains("SyntheticPack")),
        "{f:#?}"
    );
    let cache_path = cache.path().to_string_lossy().into_owned();
    assert!(
        !f.evidence.detail.contains(&cache_path),
        "the cache's location stays out of the report: {}",
        f.evidence.detail
    );
    // A cache folder that doesn't exist is no evidence, never an error.
    let gone = evidence(&sample_root(), &opted_in(&cache.path().join("nowhere")));
    assert!(of_kind(&gone, EvidenceKind::CacheMatch).is_empty());
}

/// Every entry under `root` with its kind, size, modification time and content hash.
fn fingerprint(root: &Path) -> BTreeMap<PathBuf, (bool, u64, std::time::SystemTime, String)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let path = e.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let hash = if meta.is_file() {
                Sha256::digest(std::fs::read(&path).unwrap())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            } else {
                stack.push(path.clone());
                String::new()
            };
            out.insert(
                path,
                (meta.is_dir(), meta.len(), meta.modified().unwrap(), hash),
            );
        }
    }
    out
}

#[test]
fn cache_scan_is_read_only() {
    let cache = fab_cache();
    let root_mtime = std::fs::metadata(cache.path()).unwrap().modified().unwrap();
    let before = fingerprint(cache.path());
    assert_eq!(before.len(), 7, "{before:#?}");
    for _ in 0..2 {
        evidence(&sample_root(), &opted_in(cache.path()));
    }
    assert_eq!(
        fingerprint(cache.path()),
        before,
        "nothing added, changed or removed"
    );
    assert_eq!(
        std::fs::metadata(cache.path()).unwrap().modified().unwrap(),
        root_mtime
    );
}

/// The sample bundle's report, with the synthetic cache opted in.
#[test]
fn license_report_matches_snapshot() {
    let cache = fab_cache();
    let doc = sample();
    let subject = LicenseSubject {
        importer: "unreal",
        source: "Unreal 5.4",
        assets: &doc.assets,
    };
    let found = evidence(&sample_root(), &opted_in(cache.path()));
    let report = build_report(subject, found, &LicenseDeclarations::default()).unwrap();
    insta::assert_snapshot!(report.to_ron().unwrap());
}

/// Skipped and tagged objects are checked against the sample folders too.
#[test]
fn skipped_and_tagged_objects_are_matched() {
    let bundle = edited(|root| {
        edit_json(root, "bundle.json", |m| {
            m["skipped"] = serde_json::json!([{
                "object_path": "/Game/StarterContent/Audio/Fire.Fire",
                "reason": "not exported in this test"
            }]);
            m["asset_tags"] = serde_json::json!([{
                "object_path": "/Game/LevelPrototyping/Meshes/SM_Ramp.SM_Ramp",
                "tags": {"Author": "someone"}
            }]);
        });
    });
    let found = evidence(bundle.path(), &LicenseScan::default());
    let subjects: Vec<&str> = of_kind(&found, EvidenceKind::PathPattern)
        .iter()
        .map(|f| f.subject.as_str())
        .collect();
    assert_eq!(
        subjects,
        [
            "unreal:/Game/LevelPrototyping/Meshes/SM_Ramp.SM_Ramp",
            "unreal:/Game/StarterContent/Audio/Fire.Fire",
        ]
    );
}
