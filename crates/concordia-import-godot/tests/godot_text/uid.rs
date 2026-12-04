//! uid resolution through `.uid` files, `.import` files and resource headers.

use concordia_import_godot::document::ResourceDocument;
use concordia_import_godot::instance::{SceneLibrary, flatten};
use concordia_import_godot::uid::{ResolvedBy, UidIndex, UidSource, parse_uid_file};
use concordia_import_godot::{ResPath, Uid};

use crate::support::fixtures;

fn res(path: &str) -> ResPath {
    ResPath::new(path).expect("res path")
}

fn uid(text: &str) -> Uid {
    Uid::parse(text).expect("uid").expect("not invalid")
}

#[test]
fn uid_references_resolve_through_uid_and_import_files() {
    let root = fixtures().join("project");
    let report = UidIndex::scan(&root).expect("scan");
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    let index = &report.index;
    let expected = [
        (
            "uid://bscript0door0f",
            "res://scripts/door.gd",
            UidSource::UidFile,
        ),
        (
            "uid://bcrate0glb0imprt",
            "res://models/crate.glb",
            UidSource::ImportFile,
        ),
        (
            "uid://bdoor0moved0sc",
            "res://scenes/door.tscn",
            UidSource::ResourceHeader,
        ),
        (
            "uid://bitem0res0fixt",
            "res://items/item.tres",
            UidSource::ResourceHeader,
        ),
        (
            "uid://bmain0scene0fx",
            "res://scenes/main.tscn",
            UidSource::ResourceHeader,
        ),
    ];
    assert_eq!(index.len(), expected.len());
    for (u, path, source) in expected {
        assert_eq!(index.get(&uid(u)), Some(&res(path)), "{u}");
        assert_eq!(index.source(&uid(u)), Some(source), "{u}");
    }

    let main_src = std::fs::read_to_string(root.join("scenes/main.tscn")).expect("main");
    let main = ResourceDocument::parse(&main_src).expect("main parses");
    let resolved: Vec<_> = main
        .ext_resources
        .iter()
        .map(|e| {
            let r = index.resolve(e.uid.as_ref(), &e.path);
            (e.id.as_str(), r.path.as_str().to_owned(), r.by)
        })
        .collect();
    assert_eq!(
        resolved,
        [
            ("1_scr", "res://scripts/door.gd".to_owned(), ResolvedBy::Uid),
            (
                "2_crt",
                "res://models/crate.glb".to_owned(),
                ResolvedBy::Uid
            ),
            (
                "3_dor",
                "res://scenes/door.tscn".to_owned(),
                ResolvedBy::Uid
            ),
            (
                "4_itm",
                "res://items/item.tres".to_owned(),
                ResolvedBy::Path
            ),
            (
                "5_unk",
                "res://items/item.tres".to_owned(),
                ResolvedBy::UnknownUid
            ),
        ]
    );

    // A stale `path` with a valid uid also finds the scene when flattening.
    let door_src = std::fs::read_to_string(root.join("scenes/door.tscn")).expect("door");
    let mut lib = SceneLibrary {
        uids: index.clone(),
        ..SceneLibrary::default()
    };
    lib.scenes.insert(
        res("res://scenes/door.tscn"),
        ResourceDocument::parse(&door_src).expect("door"),
    );
    let main_only = ResourceDocument::parse(&main_src.replace(
        "[node name=\"Crate\" parent=\".\" unique_id=21 instance=ExtResource(\"2_crt\")]\n\n",
        "",
    ))
    .expect("main without crate");
    let flat = flatten(&res("res://scenes/main.tscn"), &main_only, &lib).expect("flatten");
    assert_eq!(flat.sources[1], res("res://scenes/door.tscn"));
}

#[test]
fn uid_text_is_validated() {
    assert_eq!(
        parse_uid_file("uid://abc123\n").map(|u| u.to_text()),
        Ok("uid://abc123".to_owned())
    );
    assert!(parse_uid_file("res://abc").is_err());
    assert!(parse_uid_file("uid://").is_err());
    assert!(parse_uid_file("uid://abc\nuid://def").is_err());
    assert_eq!(Uid::parse("uid://<invalid>"), Ok(None));
    assert!(Uid::parse("uid://Bad Uid").is_err());
    assert!(Uid::parse("uid://ABC123").is_err());
}

#[test]
fn duplicate_uids_are_reported_and_the_first_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("a.gd.uid"), "uid://dup1").expect("write");
    std::fs::write(dir.path().join("b.gd.uid"), "uid://dup1").expect("write");
    std::fs::write(dir.path().join("broken.tscn"), "[gd_scene format=3").expect("write");
    let report = UidIndex::scan(dir.path()).expect("scan");
    assert_eq!(
        report.index.get(&uid("uid://dup1")),
        Some(&res("res://a.gd"))
    );
    assert_eq!(report.issues.len(), 2, "{:?}", report.issues);
}

#[test]
fn uid_scan_skips_hidden_folders() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join(".godot")).expect("mkdir");
    std::fs::write(dir.path().join(".godot/cache.gd.uid"), "uid://hidden1").expect("write");
    std::fs::write(dir.path().join("a.gd.uid"), "uid://shown1").expect("write");
    let report = UidIndex::scan(dir.path()).expect("scan");
    assert_eq!(report.index.len(), 1);
    assert_eq!(report.index.get(&uid("uid://hidden1")), None);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
}
