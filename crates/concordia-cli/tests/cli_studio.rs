//! `concordia studio init|roster|status` and `concordia task ...` (M3 phase 3.3).

mod common;

use common::{run, stderr, stdout};
use serde_json::Value;

fn new_project(dir: &std::path::Path, extra: &[&str]) -> std::path::PathBuf {
    let mut args = vec!["new", "g"];
    args.extend_from_slice(extra);
    let output = run(&args, dir);
    assert!(output.status.success(), "{}", stderr(&output));
    dir.join("g")
}

fn json(output: &std::process::Output) -> Value {
    assert!(output.status.success(), "{}", stderr(output));
    serde_json::from_str(&stdout(output)).unwrap_or_else(|e| panic!("{e}: {}", stdout(output)))
}

#[test]
fn studio_roster_of_a_new_project_validates() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    let roster = json(&run(&["studio", "roster"], &root));
    assert_eq!(roster["director"], "director");
    let enabled: Vec<&str> = roster["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["role"].as_str().unwrap())
        .collect();
    for role in ["director", "level-designer", "qa-playtester"] {
        assert!(enabled.contains(&role), "{role} not enabled: {enabled:?}");
    }
    let disabled = roster["disabled"].as_array().unwrap();
    assert_eq!(enabled.len() + disabled.len(), 12);
    assert!(
        disabled
            .iter()
            .all(|d| !d["reason"].as_str().unwrap().is_empty()),
        "{disabled:?}"
    );
}

#[test]
fn task_cli_creates_lists_claims_and_defaults_to_the_local_human() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    let created = json(&run(
        &[
            "task",
            "create",
            "--title",
            "Build the arena",
            "--role",
            "level-designer",
        ],
        &root,
    ));
    assert_eq!(created["task"]["id"], "T-0001");
    let listed = json(&run(&["task", "list"], &root));
    assert_eq!(listed["tasks"][0]["title"], "Build the arena");
    let claimed = json(&run(
        &[
            "task",
            "claim",
            "T-0001",
            "--actor",
            "agent:level-designer#1",
        ],
        &root,
    ));
    assert_eq!(claimed["task"]["status"], "in_progress");
    let shown = json(&run(&["task", "show", "T-0001"], &root));
    assert_eq!(shown["history"][0]["actor"], "human:local");
}

#[test]
fn studio_init_adds_studio_to_an_existing_project_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &["--no-studio"]);
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(root.join("studio/team.toml").is_file());
    let manifest = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    assert_eq!(manifest.matches("[studio]").count(), 1, "{manifest}");
    let again = run(&["studio", "init"], &root);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("already"), "{}", stderr(&again));
}

#[test]
fn studio_commands_outside_a_studio_project_explain_how_to_start() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &["--no-studio"]);
    let output = run(&["task", "list"], &root);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("concordia studio init"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn new_project_is_synced_for_claude_code() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    assert!(root.join(".claude/agents/director.md").is_file());
    assert!(root.join(".claude/settings.json").is_file());
    let claude = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap();
    assert!(
        claude.contains("<!-- concordia-studio:begin -->"),
        "{claude}"
    );
    let check = run(&["studio", "sync", "--check"], &root);
    assert!(
        check.status.success(),
        "a fresh project is in sync: {}",
        stdout(&check)
    );
}

#[test]
fn concordia_studio_sync_dry_run_lists_changes_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &["--no-studio"]);
    assert!(
        run(&["studio", "init", "--no-sync"], &root)
            .status
            .success()
    );
    let output = run(&["studio", "sync", "--dry-run"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains(".claude/agents/director.md"),
        "{}",
        stdout(&output)
    );
    assert!(!root.join(".claude").exists());
}

#[test]
fn studio_sync_check_exits_nonzero_and_prints_diff_when_stale() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    let role = root.join("studio/agents/writer.md");
    let text = std::fs::read_to_string(&role).unwrap();
    std::fs::write(
        &role,
        text.replace("Give the game its words", "Write all text"),
    )
    .unwrap();
    let output = run(&["studio", "sync", "--check"], &root);
    assert_eq!(output.status.code(), Some(1));
    let out = stdout(&output);
    assert!(
        out.contains("+Write all text") && out.contains("concordia studio sync"),
        "{out}"
    );
}

/// Runs `concordia studio hook <event>` in `project` with `input` on stdin.
fn hook(project: &std::path::Path, event: &str, input: &serde_json::Value) -> std::process::Output {
    use std::io::Write;
    let mut child = common::concordia()
        .args(["studio", "hook", event])
        .current_dir(project)
        .env("CLAUDE_PROJECT_DIR", project)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

// Replaces 3.4's `studio_hook_passes_through_until_enforcement_lands` (deliberately: enforcement landed in 3.5).
#[test]
fn studio_hook_answers_claude_code_with_a_decision() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    let input = serde_json::json!({
        "session_id": "s", "hook_event_name": "PreToolUse", "agent_type": "writer", "agent_id": "a",
        "tool_name": "Edit", "tool_input": {"file_path": root.join("scenes/main.scene.ron")}, "tool_use_id": "t1"
    });
    let output = hook(&root, "pre-tool-use", &input);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let answer: Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
    let malformed = hook(&root, "pre-tool-use", &serde_json::json!("not an object"));
    assert_eq!(malformed.status.code(), Some(2), "fails closed");
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing budget applies to release builds")]
fn hook_completes_under_50ms_p95() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    let input = serde_json::json!({
        "session_id": "s", "hook_event_name": "PreToolUse", "agent_type": "level-designer", "agent_id": "a",
        "tool_name": "mcp__concordia__entity_spawn", "tool_input": {"components": {}}, "tool_use_id": "t1"
    });
    let mut times: Vec<std::time::Duration> = (0..40)
        .map(|_| {
            let start = std::time::Instant::now();
            assert!(hook(&root, "pre-tool-use", &input).status.success());
            start.elapsed()
        })
        .collect();
    times.sort();
    let p95 = times[times.len() * 95 / 100];
    assert!(p95 < std::time::Duration::from_millis(50), "p95 {p95:?}");
}

#[test]
fn studio_questions_and_answer_cli() {
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &[]);
    let journal = concordia_studio::StudioJournal::of_project(&root);
    journal
        .append(
            &"agent:level-designer#1".parse().unwrap(),
            concordia_studio::JournalEvent::QuestionAsked {
                question: "Q-0001".into(),
                to: "director".into(),
                text: "arena size?".into(),
                task: None,
                refs: Vec::new(),
            },
        )
        .unwrap();
    journal
        .append(
            &"agent:director#1".parse().unwrap(),
            concordia_studio::JournalEvent::QuestionEscalated {
                question: "Q-0001".into(),
                reason: "design call".into(),
            },
        )
        .unwrap();

    let escalated = json(&run(
        &["studio", "questions", "--status", "escalated"],
        &root,
    ));
    assert_eq!(escalated["questions"][0]["id"], "Q-0001");
    assert_eq!(escalated["questions"][0]["to"], "human");

    let answered = json(&run(&["studio", "answer", "Q-0001", "40 m square"], &root));
    assert_eq!(answered["question"]["status"], "answered");
    assert_eq!(answered["question"]["answer"]["by"], "human:local");
    assert_eq!(answered["question"]["answer"]["text"], "40 m square");
    let open = json(&run(&["studio", "questions", "--status", "open"], &root));
    assert_eq!(open["questions"], serde_json::json!([]));
}

#[test]
fn studio_init_adds_scripts_when_missing_for_the_gameplay_programmer() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [scripts] existed: modules, no Studio, no scripts.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    std::fs::write(&manifest_path, manifest.replace("[scripts]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[scripts]").count(), 1, "{manifest}");
    assert!(root.join(".claude/agents/gameplay-programmer.md").is_file());

    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let full = new_project(&other, &["--no-studio"]);
    assert!(run(&["studio", "init"], &full).status.success());
    let manifest = std::fs::read_to_string(full.join("concordia.toml")).unwrap();
    assert_eq!(
        manifest.matches("[scripts]").count(),
        1,
        "not added twice: {manifest}"
    );
}

#[test]
fn studio_init_adds_replay_when_missing_for_the_qa_playtester() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [replay] existed.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[replay]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[replay]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[replay]").count(), 1, "{manifest}");
    assert!(root.join(".claude/agents/qa-playtester.md").is_file());
}

#[test]
fn studio_init_adds_gen_when_missing_for_the_content_roles() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [gen] existed (M3 3.7c).
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[gen]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[gen]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[gen]").count(), 1, "{manifest}");
    assert!(root.join(".claude/agents/modeler.md").is_file());
}

#[test]
fn studio_init_adds_render_and_physics_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    // A project without [render] or [physics] (M3 3.9b's fixture): several roles take
    // screenshots, and the level designer casts rays.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let mut manifest = std::fs::read_to_string(&manifest_path).unwrap();
    for block in ["\n[render]\n", "\n[physics]\ngravity = [0.0, -9.81, 0.0]\n"] {
        assert!(manifest.contains(block), "{manifest}");
        manifest = manifest.replace(block, "\n");
    }
    std::fs::write(&manifest_path, manifest).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    for section in ["[render]", "[physics]"] {
        assert_eq!(manifest.matches(section).count(), 1, "{manifest}");
    }
}

#[test]
fn studio_init_adds_anim_when_missing_for_the_animator() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [anim] existed (so before [rig], which needs it).
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[anim]\n"), "{manifest}");
    std::fs::write(
        &manifest_path,
        manifest.replace("[anim]\n", "").replace("[rig]\n", ""),
    )
    .unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[anim]").count(), 1, "{manifest}");
    assert_eq!(
        manifest.matches("[assets]").count(),
        1,
        "not added twice: {manifest}"
    );
    assert!(root.join(".claude/agents/animator.md").is_file());
}

#[test]
fn studio_init_adds_rig_and_its_folders_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before M12's [rig].
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[rig]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[rig]\n", "")).unwrap();
    for folder in ["rigs", "clips", "poses"] {
        std::fs::remove_dir(root.join("assets/anim").join(folder)).unwrap();
    }
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[rig]").count(), 1, "{manifest}");
    assert_eq!(manifest.matches("[anim]").count(), 1, "{manifest}");
    for folder in ["rigs", "clips", "poses"] {
        assert!(root.join("assets/anim").join(folder).is_dir(), "{folder}");
    }
    concordia_app::Project::load(&root).expect("the manifest loads with [rig]");
}

#[test]
fn studio_init_adds_ui_when_missing_for_the_ui_designer() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [ui] existed.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[ui]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[ui]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[ui]").count(), 1, "{manifest}");
    assert!(root.join(".claude/agents/ui-ux.md").is_file());
}

#[test]
fn studio_init_adds_a_standalone_net_section_for_the_net_tools() {
    let dir = tempfile::tempdir().unwrap();
    // A project without [net] (M22): the roster names the net tools, which need the module.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    std::fs::write(&manifest_path, manifest.replace("[net]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[net]").count(), 1, "{manifest}");
    let agent =
        std::fs::read_to_string(root.join(".claude/agents/gameplay-programmer.md")).unwrap();
    assert!(agent.contains("mcp__concordia__net_stats"), "{agent}");
}

#[test]
fn studio_init_adds_vfx_when_missing_for_the_vfx_artist() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before M11's [vfx] (11.12 enables the VFX artist, whose tools need it).
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[vfx]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[vfx]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[vfx]").count(), 1, "{manifest}");
    let agent = std::fs::read_to_string(root.join(".claude/agents/vfx-artist.md")).unwrap();
    assert!(agent.contains("mcp__concordia__vfx_validate"), "{agent}");
    assert!(
        root.join(".claude/skills/concordia-author-vfx/SKILL.md")
            .is_file()
    );
}

#[test]
fn studio_init_adds_audio_when_missing_for_the_sound_designer() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [audio] existed.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[audio]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[audio]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[audio]").count(), 1, "{manifest}");
    assert!(root.join(".claude/agents/sound-designer.md").is_file());
    assert!(root.join(".claude/agents/composer.md").is_file());
}

#[test]
fn studio_init_adds_fracture_destruction_and_cloth_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before M8's modules (8.10b): the tech artist cuts recipes and makes
    // garments, and the level designer breaks set pieces.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let mut manifest = std::fs::read_to_string(&manifest_path).unwrap();
    for section in ["[fracture]\n", "[destruction]\n", "[cloth]\n"] {
        manifest = manifest.replace(section, "");
    }
    std::fs::write(&manifest_path, manifest).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    for section in ["[fracture]", "[destruction]", "[cloth]"] {
        assert_eq!(manifest.matches(section).count(), 1, "{manifest}");
    }
    let artist = std::fs::read_to_string(root.join(".claude/agents/tech-artist.md")).unwrap();
    assert!(
        artist.contains("mcp__concordia__fracture_generate"),
        "{artist}"
    );
}

#[test]
fn studio_init_adds_nav_when_missing_for_the_level_designer() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before [nav] existed.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains("[nav]\n"), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace("[nav]\n", "")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[nav]").count(), 1, "{manifest}");
    assert!(root.join(".claude/agents/level-designer.md").is_file());
}

#[test]
fn studio_init_adds_an_input_map_when_missing_for_qa() {
    let dir = tempfile::tempdir().unwrap();
    // A project made before input maps were written by default.
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest_path = root.join("concordia.toml");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    let section = "[input]\nmap = \"input/default.input.ron\"\n";
    assert!(manifest.contains(section), "{manifest}");
    std::fs::write(&manifest_path, manifest.replace(section, "")).unwrap();
    std::fs::remove_file(root.join("input/default.input.ron")).unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    assert_eq!(manifest.matches("[input]").count(), 1, "{manifest}");
    assert!(
        manifest.contains("map = \"input/default.input.ron\""),
        "{manifest}"
    );
    assert!(root.join("input/default.input.ron").is_file());
    assert!(root.join(".claude/agents/qa-playtester.md").is_file());

    // An [input] table without a map gains one inside it.
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    std::fs::write(
        root.join("concordia.toml"),
        manifest.replace("map = \"input/default.input.ron\"\n", ""),
    )
    .unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let after = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    assert_eq!(after.matches("[input]").count(), 1, "{after}");
    assert!(
        after.contains("[input]\nmap = \"input/default.input.ron\"\n"),
        "{after}"
    );

    // A project with its own map keeps it.
    let dir = tempfile::tempdir().unwrap();
    let root = new_project(dir.path(), &["--no-studio"]);
    let manifest = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    let own = manifest.replace("input/default.input.ron", "input/mine.input.ron");
    std::fs::write(root.join("concordia.toml"), &own).unwrap();
    std::fs::rename(
        root.join("input/default.input.ron"),
        root.join("input/mine.input.ron"),
    )
    .unwrap();
    let output = run(&["studio", "init"], &root);
    assert!(output.status.success(), "{}", stderr(&output));
    let after = std::fs::read_to_string(root.join("concordia.toml")).unwrap();
    assert_eq!(after.matches("[input]").count(), 1, "{after}");
    assert!(
        after.contains("input/mine.input.ron") && !root.join("input/default.input.ron").exists(),
        "{after}"
    );
}
