//! First-party plugins linked into the engine (M6 6.7a): their lock entries are approved by
//! `engine:first-party`, which counts only for the engine's own ids at their pinned hashes.

use std::path::Path;

use concordia_evolve::{
    ApprovalReason, FIRST_PARTY_APPROVER, FirstParty, LockError, Lockfile, PluginId, PluginProject,
    ProblemKind, Severity, Verdict, approve, approve_first_party, check_project_with, content_hash,
    manifest_folder_hash,
};

const MANIFEST: &str = r#"[plugin]
id = "concordia.thing"
version = "0.1.0"
concordia = ">=0.0.0"
evolve_api = "^0.1"
license = "MIT"
description = "A first-party thing."

[[module]]
kind = "native"
path = "linked/thing"
targets = ["runtime"]
"#;

const AT: &str = "2026-12-06T12:00:00Z";

fn id(text: &str) -> PluginId {
    PluginId::new(text).unwrap()
}

/// A project listing `name`'s manifest (with id `plugin`) at `plugins/<plugin>`.
fn project(plugin: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("concordia.toml"),
        "[project]\nname = \"g\"\n",
    )
    .unwrap();
    let folder = dir.path().join("plugins").join(plugin);
    std::fs::create_dir_all(&folder).unwrap();
    let text = MANIFEST.replace("concordia.thing", plugin);
    std::fs::write(folder.join("evolve.toml"), text).unwrap();
    dir
}

fn first_party() -> FirstParty {
    FirstParty::default().with(MANIFEST).unwrap()
}

fn add(root: &Path, plugin: &str, first: FirstParty) -> PluginProject {
    let mut project = PluginProject::open(root).unwrap().with_first_party(first);
    let source = project
        .path_source(&root.join("plugins").join(plugin))
        .unwrap();
    project.add(source, None).unwrap();
    project
}

#[test]
fn pinned_hash_is_the_manifest_alone_folder_hash() {
    let dir = project("concordia.thing");
    let on_disk = content_hash(&dir.path().join("plugins/concordia.thing")).unwrap();
    assert_eq!(first_party().pinned(&id("concordia.thing")), Some(&on_disk));
    assert_eq!(first_party().pinned(&id("concordia.other")), None);
}

#[test]
fn first_party_approval_is_recorded_as_the_engine() {
    let dir = project("concordia.thing");
    let mut project = add(dir.path(), "concordia.thing", first_party());
    project
        .approve_first_party(&id("concordia.thing"), AT)
        .unwrap();
    project.save().unwrap();
    let text = std::fs::read_to_string(dir.path().join("evolve.lock")).unwrap();
    let lock = Lockfile::parse(&text).unwrap();
    let approval = lock
        .get(&id("concordia.thing"))
        .unwrap()
        .approved
        .clone()
        .unwrap();
    assert_eq!(approval.by, FIRST_PARTY_APPROVER);
    assert_eq!(approval.library_hash, None);
    let hash = content_hash(&dir.path().join("plugins/concordia.thing")).unwrap();
    assert_eq!(
        lock.verdict_with(&id("concordia.thing"), &hash, &first_party()),
        Verdict::Approved
    );
    let problems = check_project_with(dir.path(), None, &[], &first_party()).unwrap();
    assert!(
        problems.iter().all(|p| p.severity != Severity::Error),
        "{problems:?}"
    );
}

#[test]
fn engine_approval_is_refused_for_non_first_party_ids() {
    // A hand-edited lock names another id as approved by the engine.
    let dir = project("acme.thing");
    let mut project = add(dir.path(), "acme.thing", first_party());
    assert!(matches!(
        project.approve_first_party(&id("acme.thing"), AT),
        Err(concordia_evolve::ProjectError::Lock(
            LockError::NotFirstParty { .. }
        ))
    ));
    project.save().unwrap();
    let hash = content_hash(&dir.path().join("plugins/acme.thing")).unwrap();
    let lock_path = dir.path().join("evolve.lock");
    let text = std::fs::read_to_string(&lock_path).unwrap();
    let forged = format!(
        "{text}approved = {{ hash = \"{hash}\", by = \"{FIRST_PARTY_APPROVER}\", at = \"{AT}\" }}\n"
    );
    std::fs::write(&lock_path, &forged).unwrap();
    let lock = Lockfile::parse(&forged).expect("the engine approver parses");
    let refused = Verdict::NeedsApproval {
        reason: ApprovalReason::NotFirstParty,
    };
    assert_eq!(
        lock.verdict_with(&id("acme.thing"), &hash, &first_party()),
        refused
    );
    assert_eq!(
        lock.verdict(&id("acme.thing"), &hash),
        refused,
        "no set: never"
    );
    let problems = check_project_with(dir.path(), None, &[], &first_party()).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.severity == Severity::Error && p.kind == ProblemKind::Lock),
        "treated as unapproved: {problems:?}"
    );
}

#[test]
fn engine_approval_needs_the_pinned_hash() {
    // The first-party id, but its folder no longer holds the engine's manifest.
    let dir = project("concordia.thing");
    let folder = dir.path().join("plugins/concordia.thing");
    let mut project = add(dir.path(), "concordia.thing", first_party());
    project
        .approve_first_party(&id("concordia.thing"), AT)
        .unwrap();
    project.save().unwrap();
    std::fs::write(folder.join("extra.txt"), "edited").unwrap();
    let lock =
        Lockfile::parse(&std::fs::read_to_string(dir.path().join("evolve.lock")).unwrap()).unwrap();
    let now = content_hash(&folder).unwrap();
    assert!(matches!(
        lock.verdict_with(&id("concordia.thing"), &now, &first_party()),
        Verdict::NeedsApproval { .. }
    ));
    // Re-locking the edited folder can't be engine-approved: it isn't the pinned hash.
    let mut project = add(dir.path(), "concordia.thing", first_party());
    assert!(
        project
            .approve_first_party(&id("concordia.thing"), AT)
            .is_err()
    );
}

#[test]
fn humans_cannot_write_the_engine_approver() {
    let mut lock = Lockfile::default();
    let err = approve(&mut lock, &id("concordia.thing"), FIRST_PARTY_APPROVER, AT).unwrap_err();
    assert!(matches!(
        err,
        LockError::NotHuman { .. } | LockError::NotLocked { .. }
    ));
    let dir = project("concordia.thing");
    let mut project = add(dir.path(), "concordia.thing", first_party());
    let err = project
        .approve(&id("concordia.thing"), FIRST_PARTY_APPROVER, AT)
        .unwrap_err();
    assert!(
        matches!(
            err,
            concordia_evolve::ProjectError::Lock(LockError::NotHuman { .. })
        ),
        "{err:?}"
    );
}

#[test]
fn other_engine_actors_do_not_parse_as_approvers() {
    let text = "version = 1\n"; // an empty lock parses
    assert!(Lockfile::parse(text).is_ok());
    let dir = project("concordia.thing");
    let project = add(dir.path(), "concordia.thing", first_party());
    project.save().unwrap();
    let hash = content_hash(&dir.path().join("plugins/concordia.thing")).unwrap();
    let base = std::fs::read_to_string(dir.path().join("evolve.lock")).unwrap();
    for by in ["engine:other", "engine:", "agent:first-party"] {
        let forged =
            format!("{base}approved = {{ hash = \"{hash}\", by = \"{by}\", at = \"{AT}\" }}\n");
        assert!(Lockfile::parse(&forged).is_err(), "{by} must not parse");
    }
}

#[test]
fn an_engine_approval_never_covers_a_library() {
    let dir = project("concordia.thing");
    let mut project = add(dir.path(), "concordia.thing", first_party());
    project
        .approve_first_party(&id("concordia.thing"), AT)
        .unwrap();
    project.save().unwrap();
    let text = std::fs::read_to_string(dir.path().join("evolve.lock")).unwrap();
    let lock = Lockfile::parse(&text).unwrap();
    let library = content_hash(&dir.path().join("plugins")).unwrap();
    assert_eq!(
        lock.library_verdict(&id("concordia.thing"), &library),
        Verdict::NeedsApproval {
            reason: ApprovalReason::LibraryNotApproved
        }
    );
    let forged = text.replace(
        &format!("by = \"{FIRST_PARTY_APPROVER}\""),
        &format!("by = \"{FIRST_PARTY_APPROVER}\", library_hash = \"{library}\""),
    );
    assert_ne!(forged, text);
    assert!(
        Lockfile::parse(&forged).is_err(),
        "no library hash on an engine approval"
    );
}

#[test]
fn non_human_approvers_are_rejected() {
    let dir = project("concordia.thing");
    add(dir.path(), "concordia.thing", first_party())
        .save()
        .unwrap();
    let hash = content_hash(&dir.path().join("plugins/concordia.thing")).unwrap();
    let base = std::fs::read_to_string(dir.path().join("evolve.lock")).unwrap();
    for by in ["bob", "human:"] {
        let forged =
            format!("{base}approved = {{ hash = \"{hash}\", by = \"{by}\", at = \"{AT}\" }}\n");
        let err = Lockfile::parse(&forged).expect_err(by).to_string();
        assert!(err.contains("only a human"), "{by}: {err}");
    }
}

#[test]
fn approve_first_party_checks_the_time_and_the_lock() {
    let dir = project("concordia.thing");
    let mut project = add(dir.path(), "concordia.thing", first_party());
    assert!(matches!(
        project.approve_first_party(&id("concordia.thing"), "yesterday"),
        Err(concordia_evolve::ProjectError::Lock(
            LockError::Timestamp { .. }
        ))
    ));
    let mut empty = Lockfile::default();
    assert!(matches!(
        approve_first_party(&mut empty, &id("concordia.thing"), AT, &first_party()),
        Err(LockError::NotLocked { .. })
    ));
    // Listed in [plugins] is checked first: an unlisted id names the project, not the lock.
    assert!(matches!(
        project.approve_first_party(&id("concordia.other"), AT),
        Err(concordia_evolve::ProjectError::NotInProject { .. })
    ));
}

#[test]
fn manifest_folder_hash_value_is_pinned() {
    let hash = manifest_folder_hash("[plugin]\n");
    assert_eq!(
        hash.to_string(),
        "blake3:cae8866ef59c2c4eb2c6ccca4cc7ae56450b36bde0ff5863281256ee5708e803"
    );
    // The content-hash layout of a folder holding only evolve.toml, built by hand.
    let mut input = b"concordia-evolve content v1\0".to_vec();
    let (path, bytes) = ("evolve.toml", &b"[plugin]\n"[..]);
    input.extend((path.len() as u64).to_le_bytes());
    input.extend(path.as_bytes());
    input.extend((bytes.len() as u64).to_le_bytes());
    input.extend(bytes);
    assert_eq!(hash.as_bytes(), blake3::hash(&input).as_bytes());
}

#[test]
fn re_adding_an_engine_approved_first_party_plugin_reports_it_approved() {
    let dir = project("concordia.thing");
    let mut project = add(dir.path(), "concordia.thing", first_party());
    project
        .approve_first_party(&id("concordia.thing"), AT)
        .unwrap();
    let source = project
        .path_source(&dir.path().join("plugins/concordia.thing"))
        .unwrap();
    let report = project.add(source, None).unwrap();
    assert!(report.replaced);
    assert_eq!(
        report.verdict,
        Verdict::Approved,
        "the first-party set vouches for it"
    );
    let hash = content_hash(&dir.path().join("plugins/concordia.thing")).unwrap();
    assert!(
        matches!(
            project.lock().verdict(&id("concordia.thing"), &hash),
            Verdict::NeedsApproval {
                reason: ApprovalReason::NotFirstParty
            }
        ),
        "a plain lock check never accepts the engine"
    );
}
