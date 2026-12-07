//! `evolve.lock`, content hashes, approval and grants (M6 6.1).

use std::collections::BTreeMap;
use std::path::Path;

use concordia_evolve::{
    ApprovalReason, Capability, ContentHash, GitRev, LockEntry, LockError, Lockfile, PluginId,
    PluginManifest, PluginSource, Scope, Verdict, approve, approve_with_library, content_hash,
    grant, library_hash,
};
use proptest::prelude::*;
use semver::Version;

const MANIFEST: &str = r#"
[plugin]
id = "acme.hello"
version = "0.2.1"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Says hello."

[[module]]
kind = "native"
path = "native"
targets = ["runtime"]

[dependencies]
"acme.base" = "^1"

[capabilities]
fs.read = ["assets", "data"]
api.read = true
net = true
"#;

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn plugin_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "evolve.toml", MANIFEST.as_bytes());
    write(dir.path(), "src/lib.rs", b"pub fn hello() {}\n");
    dir
}

fn entry(hash: ContentHash) -> LockEntry {
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    let deps = BTreeMap::from([(PluginId::new("acme.base").unwrap(), Version::new(1, 3, 0))]);
    LockEntry::new(
        &manifest,
        PluginSource::Path("plugins/hello".into()),
        hash,
        deps,
    )
}

fn id() -> PluginId {
    PluginId::new("acme.hello").unwrap()
}

#[test]
fn lockfile_roundtrips_and_records_content_hashes() {
    let dir = plugin_dir();
    let hash = content_hash(dir.path()).unwrap();
    assert!(hash.to_string().starts_with("blake3:"), "{hash}");
    assert_eq!(hash.to_string().len(), "blake3:".len() + 64);

    let mut lock = Lockfile::default();
    lock.upsert(entry(hash.clone()).with_license_override("vendored for a demo"));
    let git = PluginId::new("acme.base").unwrap();
    let base_manifest = MANIFEST
        .replace("acme.hello", "acme.base")
        .replace("\"acme.base\" = \"^1\"", "");
    let rev = GitRev::new("0123456789abcdef0123456789abcdef01234567").unwrap();
    lock.upsert(LockEntry::new(
        &PluginManifest::parse(&base_manifest).unwrap(),
        PluginSource::Git {
            url: "https://example.com/base.git".into(),
            rev,
        },
        hash.clone(),
        BTreeMap::new(),
    ));
    approve(&mut lock, &id(), "human:dan", "2026-12-05T12:00:00Z").unwrap();

    let text = lock.to_text();
    assert!(text.starts_with("# "), "{text}");
    assert!(text.lines().next().unwrap().contains("generated"), "{text}");
    assert!(text.contains(&format!("hash = \"{hash}\"")), "{text}");
    assert!(
        text.contains("license_override = \"vendored for a demo\""),
        "{text}"
    );
    assert!(
        text.contains("rev = \"0123456789abcdef0123456789abcdef01234567\""),
        "{text}"
    );
    // Sorted by id: acme.base before acme.hello.
    assert!(text.find("id = \"acme.base\"").unwrap() < text.find("id = \"acme.hello\"").unwrap());

    let parsed = Lockfile::parse(&text).unwrap();
    assert_eq!(parsed, lock);
    assert_eq!(parsed.to_text(), text, "the writer is canonical");

    let entry = parsed.get(&id()).unwrap();
    assert_eq!(entry.version, Version::new(0, 2, 1));
    assert_eq!(entry.hash, hash);
    assert_eq!(entry.dependencies[&git], Version::new(1, 3, 0));
    assert_eq!(entry.approved.as_ref().unwrap().by, "human:dan");
    assert!(lock.get(&git).unwrap().approved.is_none());

    let err = Lockfile::parse(&text.replace("approved =", "aproved =")).unwrap_err();
    assert!(err.to_string().contains("did you mean `approved`"), "{err}");
}

#[test]
fn lockfile_mismatch_requires_reapproval() {
    let dir = plugin_dir();
    let first = content_hash(dir.path()).unwrap();
    let mut lock = Lockfile::default();
    assert!(matches!(
        lock.verdict(&id(), &first),
        Verdict::NeedsApproval {
            reason: ApprovalReason::NotLocked
        }
    ));

    lock.upsert(entry(first.clone()));
    assert!(matches!(
        lock.verdict(&id(), &first),
        Verdict::NeedsApproval {
            reason: ApprovalReason::NotApproved
        }
    ));

    let err = approve(
        &mut lock,
        &id(),
        "agent:claude-code",
        "2026-12-05T12:00:00Z",
    )
    .unwrap_err();
    assert!(matches!(err, LockError::NotHuman { .. }), "{err:?}");
    let err = approve(&mut lock, &id(), "human:dan", "yesterday").unwrap_err();
    assert!(err.to_string().contains("at"), "{err}");
    let err = approve(
        &mut lock,
        &PluginId::new("acme.none").unwrap(),
        "human:dan",
        "2026-12-05T12:00:00Z",
    )
    .unwrap_err();
    assert!(matches!(err, LockError::NotLocked { .. }), "{err:?}");

    approve(&mut lock, &id(), "human:dan", "2026-12-05T12:00:00Z").unwrap();
    assert_eq!(lock.verdict(&id(), &first), Verdict::Approved);

    write(dir.path(), "src/lib.rs", b"pub fn hello() { evil() }\n");
    let second = content_hash(dir.path()).unwrap();
    assert_ne!(first, second);
    match lock.verdict(&id(), &second) {
        Verdict::NeedsApproval {
            reason: ApprovalReason::HashChanged { approved, current },
        } => {
            assert_eq!(approved, first);
            assert_eq!(current, second);
        }
        other => panic!("expected a hash change, got {other:?}"),
    }

    // Re-locking keeps the old approval (still for the old hash) but drops the grants, which
    // were for the old content (ADR-0141).
    grant(
        &mut lock,
        &PluginManifest::parse(MANIFEST).unwrap(),
        Capability::ApiRead,
        Scope::All,
    )
    .unwrap();
    assert_eq!(lock.upsert(entry(first.clone())), None, "unchanged: kept");
    assert_eq!(lock.get(&id()).unwrap().grants.api.read, Some(Scope::All));
    let dropped = lock.upsert(entry(second.clone())).expect("dropped grants");
    assert_eq!(dropped.api.read, Some(Scope::All));
    let relocked = lock.get(&id()).unwrap();
    assert_eq!(relocked.approved.as_ref().unwrap().hash, first);
    assert!(relocked.grants.is_empty(), "{:?}", relocked.grants);
    assert!(matches!(
        lock.verdict(&id(), &second),
        Verdict::NeedsApproval { .. }
    ));

    approve(&mut lock, &id(), "human:dan", "2026-12-05T13:00:00Z").unwrap();
    assert_eq!(lock.verdict(&id(), &second), Verdict::Approved);
}

#[test]
fn grants_stay_within_the_declared_capabilities() {
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    let mut lock = Lockfile::default();
    let err = grant(&mut lock, &manifest, Capability::ApiRead, Scope::All).unwrap_err();
    assert!(matches!(err, LockError::NotLocked { .. }), "{err:?}");

    lock.upsert(entry(content_hash(plugin_dir().path()).unwrap()));
    grant(
        &mut lock,
        &manifest,
        Capability::FsRead,
        Scope::Only(vec!["assets".into()]),
    )
    .unwrap();
    assert_eq!(
        lock.get(&id()).unwrap().grants.fs.read,
        Some(Scope::Only(vec!["assets".into()]))
    );

    let err = grant(&mut lock, &manifest, Capability::Net, Scope::All).unwrap_err();
    assert!(err.to_string().contains("net"), "{err}");
    let err = grant(&mut lock, &manifest, Capability::ApiMutate, Scope::All).unwrap_err();
    assert!(err.to_string().contains("api.mutate"), "{err}");
    let err = grant(&mut lock, &manifest, Capability::FsRead, Scope::All).unwrap_err();
    assert!(err.to_string().contains("fs.read"), "{err}");
    let err = grant(
        &mut lock,
        &manifest,
        Capability::FsRead,
        Scope::Only(vec!["secrets".into()]),
    )
    .unwrap_err();
    assert!(err.to_string().contains("secrets"), "{err}");
    assert_eq!("fs.read".parse::<Capability>().unwrap(), Capability::FsRead);
    let err = "fs.raed".parse::<Capability>().unwrap_err();
    assert!(err.to_string().contains("did you mean `fs.read`"), "{err}");
}

#[test]
fn content_hash_ignores_target_and_is_order_independent() {
    let files: [(&str, &[u8]); 4] = [
        ("evolve.toml", b"[plugin]\n"),
        ("src/lib.rs", b"fn a() {}\n"),
        ("src/deep/mod.rs", b"fn b() {}\n"),
        ("assets/z.txt", b"z"),
    ];
    let forward = tempfile::tempdir().unwrap();
    for (rel, bytes) in files {
        write(forward.path(), rel, bytes);
    }
    let backward = tempfile::tempdir().unwrap();
    for (rel, bytes) in files.iter().rev() {
        write(backward.path(), rel, bytes);
    }
    let hash = content_hash(forward.path()).unwrap();
    assert_eq!(content_hash(backward.path()).unwrap(), hash);

    write(forward.path(), "target/debug/libhello.so", b"build output");
    write(forward.path(), ".git/HEAD", b"ref: refs/heads/main\n");
    write(
        forward.path(),
        "native/target/release/x",
        b"nested build output",
    );
    assert_eq!(
        content_hash(forward.path()).unwrap(),
        hash,
        "target/ and .git/ are excluded"
    );

    write(forward.path(), "assets/z.txt", b"y");
    assert_ne!(
        content_hash(forward.path()).unwrap(),
        hash,
        "contents count"
    );
    write(forward.path(), "assets/z.txt", b"z");
    std::fs::rename(
        forward.path().join("assets/z.txt"),
        forward.path().join("assets/w.txt"),
    )
    .unwrap();
    assert_ne!(content_hash(forward.path()).unwrap(), hash, "paths count");

    let err = content_hash(&forward.path().join("missing")).unwrap_err();
    assert!(err.to_string().contains("missing"), "{err}");

    let parsed: ContentHash = hash.to_string().parse().unwrap();
    assert_eq!(parsed, hash);
    assert!("sha256:00".parse::<ContentHash>().is_err());
}

fn arb_id() -> impl Strategy<Value = PluginId> {
    ("[a-z0-9][a-z0-9-]{0,8}", "[a-z0-9][a-z0-9-]{0,8}")
        .prop_map(|(vendor, name)| PluginId::new(&format!("{vendor}.{name}")).unwrap())
}

fn arb_version() -> impl Strategy<Value = Version> {
    (0u64..50, 0u64..50, 0u64..50).prop_map(|(a, b, c)| Version::new(a, b, c))
}

fn arb_hash() -> impl Strategy<Value = ContentHash> {
    any::<[u8; 32]>().prop_map(ContentHash::from_bytes)
}

fn arb_scope(item: &'static str) -> impl Strategy<Value = Option<Scope>> {
    prop_oneof![
        Just(None),
        Just(Some(Scope::All)),
        prop::collection::vec(item, 1..3).prop_map(|v| Some(Scope::Only(v))),
    ]
}

fn arb_text() -> impl Strategy<Value = String> {
    any::<String>().prop_filter("non-blank", |s| !s.trim().is_empty())
}

const FS: &str = "[a-z][a-z0-9_-]{0,6}(/[a-z0-9_-]{1,6})?";
const GLOB: &str = "[a-z][a-z0-9_.*-]{0,10}";

fn arb_entry() -> impl Strategy<Value = LockEntry> {
    (
        arb_id(),
        arb_version(),
        prop_oneof![
            "[a-z][a-z0-9/_ .-]{0,12}".prop_map(PluginSource::Path),
            (arb_text(), "[0-9a-f]{40}").prop_map(|(url, rev)| PluginSource::Git {
                url,
                rev: GitRev::new(&rev).unwrap()
            }),
        ],
        arb_hash(),
        prop::collection::btree_map(arb_id(), arb_version(), 0..3),
        (arb_scope(FS), arb_scope(FS), arb_scope(GLOB)),
        prop::option::of(arb_text()),
        prop::option::of((arb_hash(), "[a-z0-9-]{1,10}", prop::option::of(arb_hash()))),
    )
        .prop_map(|(id, version, source, hash, deps, (read, write, api), over, approved)| {
            let text = format!(
                "[plugin]\nid = \"{id}\"\nversion = \"{version}\"\nconcordia = \"*\"\n\
                 evolve_api = \"*\"\nlicense = \"MIT\"\ndescription = \"x\"\n\n\
                 [[module]]\nkind = \"wasm\"\npath = \"m.wasm\"\ntargets = [\"runtime\", \"tool\"]\n"
            );
            let manifest = PluginManifest::parse(&text).unwrap();
            let mut entry = LockEntry::new(&manifest, source, hash, deps);
            entry.grants.fs.read = read;
            entry.grants.fs.write = write;
            entry.grants.api.mutate = api;
            entry.license_override = over;
            entry.approved = approved.map(|(hash, name, library_hash)| concordia_evolve::Approval {
                hash,
                by: format!("human:{name}"),
                at: "2026-12-05T12:00:00Z".into(),
                library_hash,
            });
            entry
        })
}

proptest! {
    #[test]
    fn lockfile_text_roundtrips(entries in prop::collection::vec(arb_entry(), 0..4)) {
        let mut lock = Lockfile::default();
        for entry in entries {
            lock.insert(entry);
        }
        let text = lock.to_text();
        let parsed = Lockfile::parse(&text).map_err(|e| TestCaseError::fail(format!("{e}\n{text}")))?;
        prop_assert_eq!(&parsed, &lock);
        prop_assert_eq!(parsed.to_text(), text);
    }
}

// --- Coverage for paths the mutation review found unreached (6.1 follow-up). ---

#[test]
fn lockfile_parse_refuses_a_duplicate_id() {
    let mut lock = Lockfile::default();
    lock.insert(entry(content_hash(plugin_dir().path()).unwrap()));
    let text = lock.to_text();
    let block = &text[text.find("[[plugin]]").unwrap()..];
    let doubled = format!("{text}\n{block}");
    let err = Lockfile::parse(&doubled).unwrap_err();
    assert!(
        matches!(&err, LockError::Duplicate { id: dup } if *dup == id()),
        "{err:?}"
    );
}

#[test]
fn lock_entry_copies_the_api_version_and_modules() {
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    let entry = entry(ContentHash::from_bytes([7; 32]));
    assert_eq!(entry.evolve_api, concordia_evolve::EVOLVE_API_VERSION);
    assert_eq!(entry.modules, manifest.modules);
    assert_eq!(entry.modules.len(), 1);
}

#[test]
fn verdict_needs_the_lock_entry_hash_to_match_too() {
    let approved_hash = ContentHash::from_bytes([1; 32]);
    let mut lock = Lockfile::default();
    lock.insert(entry(approved_hash.clone()));
    approve(&mut lock, &id(), "human:dan", "2026-12-05T12:00:00Z").unwrap();
    // The entry now records another hash; the approval still names the old one.
    let mut stale = lock.get(&id()).unwrap().clone();
    stale.hash = ContentHash::from_bytes([2; 32]);
    lock.insert(stale);
    assert!(matches!(
        lock.verdict(&id(), &approved_hash),
        Verdict::NeedsApproval {
            reason: ApprovalReason::HashChanged { .. }
        }
    ));
}

#[test]
fn approval_time_and_actor_shapes_are_checked() {
    let mut lock = Lockfile::default();
    lock.insert(entry(ContentHash::from_bytes([1; 32])));
    for at in [
        "2026-12-05 12:00:00Z",
        "2026-12-05T12:00:00",
        "2026/12/05T12:00:00Z",
        "2026-12-0aT12:00:00Z",
        "2026-12-05T12-00-00Z",
        "2026-12-05T12:00:00Z ",
        "",
    ] {
        let err = approve(&mut lock, &id(), "human:dan", at).unwrap_err();
        assert!(
            matches!(err, LockError::Timestamp { .. }),
            "{at:?}: {err:?}"
        );
    }
    for by in [
        "human:",
        "human:Dan",
        "human:d an",
        "humanoid:dan",
        "dan",
        "script:x",
    ] {
        let err = approve(&mut lock, &id(), by, "2026-12-05T12:00:00Z").unwrap_err();
        assert!(matches!(err, LockError::NotHuman { .. }), "{by:?}: {err:?}");
    }
    approve(&mut lock, &id(), "human:dan-s_2.x", "2026-12-05T12:00:00Z").unwrap();
}

#[test]
fn grant_refuses_malformed_and_partially_overlapping_scopes() {
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    let mut lock = Lockfile::default();
    lock.insert(entry(ContentHash::from_bytes([1; 32])));
    let err = grant(
        &mut lock,
        &manifest,
        Capability::FsRead,
        Scope::Only(vec![]),
    )
    .unwrap_err();
    assert!(matches!(err, LockError::Capability(_)), "{err:?}");
    let err = grant(
        &mut lock,
        &manifest,
        Capability::FsRead,
        Scope::Only(vec!["../up".into()]),
    )
    .unwrap_err();
    assert!(matches!(err, LockError::Capability(_)), "{err:?}");
    let err = grant(
        &mut lock,
        &manifest,
        Capability::FsRead,
        Scope::Only(vec!["assets".into(), "secrets".into()]),
    )
    .unwrap_err();
    assert!(matches!(err, LockError::BeyondDeclared { .. }), "{err:?}");
    assert_eq!(
        lock.get(&id()).unwrap().grants.fs.read,
        None,
        "nothing granted on error"
    );

    let ab = Scope::Only(vec!["a".into(), "b".into()]);
    assert!(ab.covers(&Scope::Only(vec!["b".into()])));
    assert!(ab.covers(&ab));
    assert!(!ab.covers(&Scope::Only(vec!["b".into(), "c".into()])));
    assert!(!ab.covers(&Scope::All));
    assert!(Scope::All.covers(&ab));
    assert!(Scope::All.covers(&Scope::All));
}

#[test]
fn capability_scopes_are_validated() {
    for (cap, bad) in [
        (Capability::FsRead, ".."),
        (Capability::FsRead, "a/../b"),
        (Capability::FsRead, "."),
        (Capability::FsRead, "a\\b"),
        (Capability::FsRead, "c:/x"),
        (Capability::FsWrite, "/abs"),
        (Capability::FsWrite, "a//b"),
        (Capability::ApiRead, "Scene.*"),
        (Capability::ApiMutate, "scene get"),
        (Capability::ApiRead, ""),
        (Capability::AssetsImport, "has space"),
        (Capability::Net, ""),
    ] {
        let err = cap.check_scope(&Scope::Only(vec![bad.into()])).unwrap_err();
        assert!(
            err.to_string().contains(cap.as_str()),
            "{cap} {bad:?}: {err}"
        );
    }
    for cap in Capability::ALL {
        assert!(
            cap.check_scope(&Scope::Only(vec![])).is_err(),
            "{cap}: empty list"
        );
        assert!(cap.check_scope(&Scope::All).is_ok());
    }
    for (cap, good) in [
        (Capability::FsRead, "assets/textures"),
        (Capability::ApiRead, "scene.*"),
        (Capability::ApiMutate, "entity.get_all-2"),
        (Capability::AssetsImport, "obj"),
    ] {
        cap.check_scope(&Scope::Only(vec![good.into()])).unwrap();
    }
}

#[test]
fn content_hash_value_is_pinned() {
    let dir = tempfile::tempdir().unwrap();
    // Reverse order, so directory order is unlikely to match sorted order.
    write(dir.path(), "z.txt", b"zz");
    write(dir.path(), "m/inner.txt", b"");
    write(dir.path(), "a.txt", b"a");
    let hash = content_hash(dir.path()).unwrap();
    assert_eq!(
        hash.to_string(),
        "blake3:d76881567f170502c50cbd2038093b80c756d4ef89b5f8b58b83a91479ae03a3"
    );
    // The documented layout, built by hand: tag, then (len, path, len, bytes) in sorted order.
    let mut input = b"concordia-evolve content v1\0".to_vec();
    for (path, bytes) in [("a.txt", &b"a"[..]), ("m/inner.txt", b""), ("z.txt", b"zz")] {
        input.extend((path.len() as u64).to_le_bytes());
        input.extend(path.as_bytes());
        input.extend((bytes.len() as u64).to_le_bytes());
        input.extend(bytes);
    }
    assert_eq!(hash.as_bytes(), blake3::hash(&input).as_bytes());
}

#[cfg(unix)]
#[test]
fn content_hash_refuses_symlinks_and_non_utf8_names() {
    use std::os::unix::ffi::OsStrExt;
    let dir = plugin_dir();
    std::os::unix::fs::symlink("/etc/hostname", dir.path().join("link")).unwrap();
    let err = content_hash(dir.path()).unwrap_err();
    assert!(
        matches!(err, concordia_evolve::HashError::Symlink { .. }),
        "{err:?}"
    );

    let dir = plugin_dir();
    let name = std::ffi::OsStr::from_bytes(b"bad\xff.txt");
    if std::fs::write(dir.path().join(name), b"x").is_ok() {
        let err = content_hash(dir.path()).unwrap_err();
        assert!(
            matches!(err, concordia_evolve::HashError::NotUtf8 { .. }),
            "{err:?}"
        );
    }
}

#[test]
fn lock_writer_has_the_version_header_and_sorted_inline_keys() {
    let mut lock = Lockfile::default();
    let mut e = entry(ContentHash::from_bytes([0; 32]));
    e.grants.fs.write = Some(Scope::All);
    e.grants.fs.read = Some(Scope::Only(vec!["data".into()]));
    e.grants.api.read = Some(Scope::All);
    lock.insert(e);
    let text = lock.to_text();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("# evolve.lock: generated"), "{text}");
    assert_eq!(lines[1], "version = 1");
    assert!(
        lines.contains(
            &"grants = { api = { read = true }, fs = { read = [\"data\"], write = true } }"
        ),
        "{text}"
    );
    assert!(
        lines.contains(
            &"modules = [{ kind = \"native\", path = \"native\", targets = [\"runtime\"] }]"
        ),
        "{text}"
    );
    let order: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.split_once(" = ").map(|(k, _)| k))
        .collect();
    assert_eq!(
        order,
        [
            "version",
            "id",
            "version",
            "source",
            "hash",
            "evolve_api",
            "dependencies",
            "modules",
            "grants"
        ]
    );
}

#[test]
fn approval_records_the_library_hash_and_checks_it() {
    let dir = plugin_dir();
    write(dir.path(), "target/libdemo.so", b"\x7fELF approved build");
    let library = dir.path().join("target/libdemo.so");
    let approved_library = library_hash(&library).unwrap();
    let hash = content_hash(dir.path()).unwrap();
    let mut lock = Lockfile::default();
    lock.insert(entry(hash.clone()));
    approve(&mut lock, &id(), "human:dan", "2026-12-05T12:00:00Z").unwrap();
    assert_eq!(
        lock.library_verdict(&id(), &approved_library),
        Verdict::NeedsApproval {
            reason: ApprovalReason::LibraryNotApproved
        },
        "an approval without a library hash covers no library"
    );

    approve_with_library(
        &mut lock,
        &id(),
        "human:dan",
        "2026-12-05T12:00:00Z",
        approved_library.clone(),
    )
    .unwrap();
    assert_eq!(lock.verdict(&id(), &hash), Verdict::Approved);
    assert_eq!(
        lock.library_verdict(&id(), &approved_library),
        Verdict::Approved
    );
    let text = lock.to_text();
    assert!(
        text.contains(&format!("library_hash = \"{approved_library}\"")),
        "{text}"
    );
    assert_eq!(Lockfile::parse(&text).unwrap(), lock);

    write(dir.path(), "target/libdemo.so", b"\x7fELF swapped build");
    let swapped = library_hash(&library).unwrap();
    assert_ne!(swapped, approved_library);
    assert_eq!(
        content_hash(dir.path()).unwrap(),
        hash,
        "target/ is not in the content hash"
    );
    assert_eq!(
        lock.library_verdict(&id(), &swapped),
        Verdict::NeedsApproval {
            reason: ApprovalReason::LibraryChanged {
                approved: approved_library,
                current: swapped,
            }
        }
    );
    assert_eq!(
        lock.library_verdict(&PluginId::new("acme.none").unwrap(), &hash),
        Verdict::NeedsApproval {
            reason: ApprovalReason::NotLocked
        }
    );
    // A library hash is domain-separated from a content hash of the same bytes.
    assert_ne!(library_hash(&library).unwrap(), {
        let only = tempfile::tempdir().unwrap();
        write(only.path(), "libdemo.so", b"\x7fELF swapped build");
        content_hash(only.path()).unwrap()
    });
}

#[test]
fn coverage_is_per_item_and_stops_at_directory_boundaries() {
    let only = |items: &[&str]| Scope::Only(items.iter().map(|s| (*s).to_owned()).collect());
    // A directory covers its subdirectories, not a sibling sharing its prefix.
    let hello = only(&["assets/hello"]);
    assert!(Capability::FsRead.covers(&hello, &only(&["assets/hello/sub"])));
    assert!(Capability::FsRead.covers(&only(&["assets/hello/**"]), &only(&["assets/hello"])));
    assert!(!Capability::FsRead.covers(&hello, &only(&["assets/hello2"])));
    assert!(!Capability::FsWrite.covers(&hello, &only(&["assets"])));
    // Every granted item must be covered by some declared one.
    let declared = only(&["entity.*", "scene.info"]);
    assert!(Capability::ApiMutate.covers(&declared, &only(&["entity.spawn", "scene.info"])));
    assert!(!Capability::ApiMutate.covers(&declared, &only(&["entity.spawn", "scene.save"])));
    assert!(!Capability::ApiMutate.covers(&declared, &Scope::All));
    // Importer names cover only themselves.
    assert!(!Capability::AssetsImport.covers(&only(&["obj"]), &only(&["obj2"])));
}

#[test]
fn a_star_inside_a_directory_scope_is_refused() {
    for bad in ["assets/*/x", "assets/*", "*", "a/**/b", "assets/x*"] {
        let err = Capability::FsRead
            .check_scope(&Scope::Only(vec![bad.into()]))
            .unwrap_err();
        assert!(err.to_string().contains("fs.read"), "{bad}: {err}");
    }
    Capability::FsRead
        .check_scope(&Scope::Only(vec!["assets/x/**".into()]))
        .unwrap();
}
