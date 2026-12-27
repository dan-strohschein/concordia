//! M19 19.4: the chunked pack and `package.ron`.

use concordia_package::{
    Entries, Layout, PACKAGE_FILE, PackSet, PackageError, PackageManifest, open_package,
    pack_bytes, write_pack_as, write_package,
};

fn entries(items: &[(&str, &[u8])]) -> Entries {
    items
        .iter()
        .map(|(n, b)| ((*n).to_owned(), b.to_vec()))
        .collect()
}

fn manifest() -> PackageManifest {
    PackageManifest {
        format: 1,
        game: "tiny".into(),
        version: "1.0.0".into(),
        engine_version: concordia_package::ENGINE_VERSION.into(),
        backend: "vulkan".into(),
        entry_scene: "scenes/main.scene.ron".into(),
        packs: Vec::new(),
    }
}

fn sample() -> Entries {
    let big = "lantern ".repeat(4096);
    entries(&[
        ("file/scenes/main.scene.ron", big.as_bytes()),
        (
            "asset/01a209fd-1a17-73f6-a09e-86d9b3c5812b",
            &[0, 1, 2, 3, 250],
        ),
        ("asset/01a209fd-1a17-73f6-a09e-86d9b3c5812b#mesh/0", b"same"),
        ("file/twin", b"same"),
        ("empty", b""),
    ])
}

#[test]
fn pack_round_trips() {
    for layout in [Layout::Packed, Layout::Loose] {
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let written = write_package(dir.path(), manifest(), &sample(), layout).unwrap();
        let (read, set) = open_package(dir.path()).unwrap();
        assert_eq!(read, written, "{layout:?}: package.ron reads back");
        assert_eq!(read.packs, [layout.pack_name("base")]);
        let names: Vec<String> = sample().keys().cloned().collect();
        assert_eq!(set.names(), names, "{layout:?}");
        for (name, bytes) in sample() {
            assert_eq!(set.get(&name).unwrap(), Some(bytes), "{layout:?}: {name}");
        }
        assert_eq!(set.get("file/nope").unwrap(), None);
        let text = std::fs::read_to_string(dir.path().join(PACKAGE_FILE)).unwrap();
        assert!(
            text.contains("entry_scene: \"scenes/main.scene.ron\""),
            "{text}"
        );
    }
}

#[test]
fn a_corrupt_entry_is_detected() {
    let one = entries(&[("file/only", "a lantern burns ".repeat(64).as_bytes())]);
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    write_package(dir.path(), manifest(), &one, Layout::Packed).unwrap();
    let pack = dir.path().join("base.cpak");
    let mut bytes = std::fs::read(&pack).unwrap();
    bytes[9] ^= 0x5a; // inside the only blob, which starts after the 8-byte header
    std::fs::write(&pack, &bytes).unwrap();
    let (_, set) = open_package(dir.path()).unwrap();
    let err = set.get("file/only").unwrap_err();
    assert!(
        matches!(&err, PackageError::Corrupt { name, .. } if name == "file/only"),
        "{err}"
    );
    assert!(err.to_string().contains("file/only"), "{err}");
    drop(set); // Windows can't rewrite a mapped file.

    // A damaged index or a truncated pack is refused when opened.
    let len = bytes.len();
    bytes[len - 30] ^= 0xff;
    std::fs::write(&pack, &bytes).unwrap();
    assert!(matches!(
        open_package(dir.path()),
        Err(PackageError::Format { .. })
    ));
    std::fs::write(&pack, &bytes[..len - 4]).unwrap();
    assert!(matches!(
        open_package(dir.path()),
        Err(PackageError::Format { .. })
    ));

    // Loose packs check every object too.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    write_package(dir.path(), manifest(), &one, Layout::Loose).unwrap();
    let objects = dir.path().join("base/objects");
    let object = std::fs::read_dir(&objects)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    std::fs::write(object.path(), b"tampered").unwrap();
    let (_, set) = open_package(dir.path()).unwrap();
    assert!(matches!(
        set.get("file/only"),
        Err(PackageError::Corrupt { .. })
    ));
}

#[test]
fn pack_bytes_are_deterministic() {
    let first = pack_bytes(&sample()).unwrap();
    let rebuilt: Entries = sample().into_iter().rev().collect();
    assert_eq!(first, pack_bytes(&rebuilt).unwrap());
    // Two names with the same bytes share one blob.
    let shared = pack_bytes(&entries(&[("a", &[7; 4096]), ("b", &[7; 4096])])).unwrap();
    let single = pack_bytes(&entries(&[("a", &[7; 4096])])).unwrap();
    assert!(
        shared.len() < single.len() + 64,
        "{} vs {}",
        shared.len(),
        single.len()
    );
    // Compression pays on repetitive data.
    assert!(first.len() < sample().values().map(Vec::len).sum::<usize>() / 4);
    // Bad names are refused.
    for bad in ["", "/abs", "a/../b", "a//b", "a\\b", "a/./b"] {
        assert!(
            matches!(
                pack_bytes(&entries(&[(bad, b"x")])),
                Err(PackageError::BadName(_))
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn a_second_pack_overlays_the_base() {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let base = entries(&[("file/a", b"base a"), ("file/b", b"base b")]);
    let patch = entries(&[("file/b", b"patch b"), ("file/c", b"patch c")]);
    write_pack_as(dir.path(), "base.cpak", &base, Layout::Packed).unwrap();
    write_pack_as(dir.path(), "patch", &patch, Layout::Loose).unwrap();
    let mut m = manifest();
    m.packs = vec!["base.cpak".into(), "patch".into()];
    std::fs::write(dir.path().join(PACKAGE_FILE), m.write().unwrap()).unwrap();
    let (_, set): (_, PackSet) = open_package(dir.path()).unwrap();
    assert_eq!(set.get("file/a").unwrap().as_deref(), Some(&b"base a"[..]));
    assert_eq!(set.get("file/b").unwrap().as_deref(), Some(&b"patch b"[..]));
    assert_eq!(set.get("file/c").unwrap().as_deref(), Some(&b"patch c"[..]));
    assert_eq!(set.names(), ["file/a", "file/b", "file/c"]);

    // package.ron is checked: no packs, a pack twice, a path for a pack.
    for packs in [vec![], vec!["base.cpak", "base.cpak"], vec!["../base.cpak"]] {
        let mut m = manifest();
        m.packs = packs.iter().map(|p| (*p).to_owned()).collect();
        assert!(
            matches!(m.write(), Err(PackageError::Manifest(_))),
            "{packs:?}"
        );
    }
}
