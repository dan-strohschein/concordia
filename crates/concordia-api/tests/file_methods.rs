//! `file.read` and `file.write` (ADR-0384; M18 18.18): the editor's code tabs read and save text.

mod common;

use common::Harness;
use concordia_api::ApiErrorKind;
use serde_json::json;

const SCRIPT: &str = "scripts/hero/src/lib.rs";

fn put(h: &Harness, path: &str, text: &str) {
    let file = h.dir.path().join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn disk(h: &Harness, path: &str) -> String {
    std::fs::read_to_string(h.dir.path().join(path)).unwrap()
}

#[test]
fn a_saved_file_reads_back_and_undoes_with_the_scene_open() {
    let mut h = Harness::new().ready();
    put(&h, SCRIPT, "fn main() {}\n");
    let read = h.ok("file.read", json!({"path": SCRIPT}));
    assert_eq!(read["text"], "fn main() {}\n");

    let saved = h.ok(
        "file.write",
        json!({"path": SCRIPT, "text": "fn main() { go(); }\n", "version": read["version"]}),
    );
    assert_eq!(saved["saved"], true);
    assert_ne!(saved["version"], read["version"]);
    assert_eq!(disk(&h, SCRIPT), "fn main() { go(); }\n");
    assert_eq!(
        h.ok("file.read", json!({"path": SCRIPT}))["version"],
        saved["version"]
    );

    h.ok("txn.undo", json!({}));
    assert_eq!(
        disk(&h, SCRIPT),
        "fn main() {}\n",
        "a save is one undoable edit"
    );
}

#[test]
fn a_file_changed_on_disk_is_not_overwritten_unless_forced() {
    let mut h = Harness::new().ready();
    put(&h, SCRIPT, "a\n");
    let read = h.ok("file.read", json!({"path": SCRIPT}));
    put(&h, SCRIPT, "changed by an agent\n");

    let refused = h.ok(
        "file.write",
        json!({"path": SCRIPT, "text": "mine\n", "version": read["version"]}),
    );
    assert_eq!(refused["saved"], false);
    assert_eq!(disk(&h, SCRIPT), "changed by an agent\n");
    let now = h.ok("file.read", json!({"path": SCRIPT}));
    assert_eq!(refused["version"], now["version"]);

    let forced = h.ok(
        "file.write",
        json!({"path": SCRIPT, "text": "mine\n", "version": read["version"], "force": true}),
    );
    assert_eq!(forced["saved"], true);
    assert_eq!(disk(&h, SCRIPT), "mine\n");
}

#[test]
fn files_save_without_an_open_scene() {
    let mut h = Harness::new();
    h.ok(
        "session.open",
        json!({"client": "test", "actor": "human:local"}),
    );
    put(&h, "concordia.toml", "[project]\n");
    let read = h.ok("file.read", json!({"path": "concordia.toml"}));
    let saved = h.ok(
        "file.write",
        json!({"path": "concordia.toml", "text": "[project]\nname = \"x\"\n", "version": read["version"]}),
    );
    assert_eq!(saved["saved"], true);
    assert_eq!(disk(&h, "concordia.toml"), "[project]\nname = \"x\"\n");
    assert!(!h.dir.path().join("concordia.toml.saving").exists());
}

#[test]
fn a_new_file_is_written_when_no_version_is_given() {
    let mut h = Harness::new().ready();
    let saved = h.ok(
        "file.write",
        json!({"path": "notes/todo.md", "text": "# todo\n"}),
    );
    assert_eq!(saved["saved"], true);
    assert_eq!(disk(&h, "notes/todo.md"), "# todo\n");
}

#[test]
fn paths_outside_the_project_hidden_or_not_text_are_refused() {
    let mut h = Harness::new().ready();
    put(&h, ".concordia/state.ron", "()");
    put(&h, "target/debug/x.rs", "");
    put(&h, "assets/rock.glb", "binary");
    for path in [
        "../outside.rs",
        "/etc/passwd.rs",
        ".concordia/state.ron",
        "scripts/.git/config.toml",
        "target/debug/x.rs",
        "assets/rock.glb",
        "noextension",
    ] {
        let read = h.err("file.read", json!({"path": path}));
        assert_eq!(read.kind, ApiErrorKind::InvalidParams, "read {path}");
        let write = h.err("file.write", json!({"path": path, "text": ""}));
        assert_eq!(write.kind, ApiErrorKind::InvalidParams, "write {path}");
    }
}

#[test]
fn missing_huge_and_non_utf8_files_are_refused_on_read() {
    let mut h = Harness::new().ready();
    assert_eq!(
        h.err("file.read", json!({"path": "nope.rs"})).kind,
        ApiErrorKind::SceneIo
    );
    put(&h, "big.txt", &"x".repeat(2 * 1024 * 1024 + 1));
    assert_eq!(
        h.err("file.read", json!({"path": "big.txt"})).kind,
        ApiErrorKind::InvalidParams
    );
    std::fs::write(h.dir.path().join("bad.txt"), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(
        h.err("file.read", json!({"path": "bad.txt"})).kind,
        ApiErrorKind::SceneIo
    );
}

#[test]
fn the_file_methods_are_for_the_editor_not_agent_tools() {
    let h = Harness::new();
    for name in ["file.read", "file.write"] {
        let info = h
            .engine
            .methods()
            .get(name)
            .unwrap_or_else(|| panic!("{name} missing"));
        assert!(!info.is_agent_tool(), "{name} must stay out of MCP");
    }
}
