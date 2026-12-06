//! `evolve.lock`, content hashes, approval and grants (M6 6.1).

use std::collections::BTreeMap;
use std::path::Path;

use concordia_evolve::{
    ApprovalReason, Capability, ContentHash, GitRev, LockEntry, LockError, Lockfile, PluginId,
    PluginManifest, PluginSource, Scope, Verdict, approve, content_hash, grant,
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

    // Re-locking keeps the old approval (still for the old hash) and the grants.
    grant(
        &mut lock,
        &PluginManifest::parse(MANIFEST).unwrap(),
        Capability::ApiRead,
        Scope::All,
    )
    .unwrap();
    lock.upsert(entry(second.clone()));
    let relocked = lock.get(&id()).unwrap();
    assert_eq!(relocked.approved.as_ref().unwrap().hash, first);
    assert_eq!(relocked.grants.api.read, Some(Scope::All));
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
        prop::option::of((arb_hash(), "[a-z0-9-]{1,10}")),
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
            entry.approved = approved.map(|(hash, name)| concordia_evolve::Approval {
                hash,
                by: format!("human:{name}"),
                at: "2026-12-05T12:00:00Z".into(),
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
