//! `concordia studio hook pre-tool-use`: stamping and scope checks (M3 phase 3.5, ADR-0080).

mod common;

use common::hook::{decision, pre, project, resync, run};
use concordia_studio::HookEvent::PreToolUse;
use serde_json::json;

#[test]
fn mcp_call_from_a_role_subagent_is_stamped_with_its_identity() {
    let dir = project();
    let input = pre(
        Some("level-designer"),
        "mcp__concordia__entity_spawn",
        json!({"components": {"Name": "Wall"}, "actor": "agent:director"}),
    );
    let (verdict, _, updated) = decision(&run(dir.path(), PreToolUse, &input));
    assert_eq!(verdict, "allow");
    assert_eq!(
        updated["components"],
        json!({"Name": "Wall"}),
        "the rest of the input is kept"
    );
    assert_eq!(updated["_studio"]["role"], "level-designer");
    assert_eq!(updated["_studio"]["agent"], "s-1/a-level-designer");
    assert_eq!(updated["_studio"]["tool_use_id"], "toolu_1");
}

#[test]
fn mcp_call_outside_the_role_scope_is_denied_with_the_allowed_tools() {
    let dir = project();
    let input = pre(
        Some("qa-playtester"),
        "mcp__concordia__component_set",
        json!({}),
    );
    let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &input));
    assert_eq!(verdict, "deny");
    assert!(
        reason.contains("qa-playtester") && reason.contains("query_run"),
        "{reason}"
    );
}

#[test]
fn main_session_without_agent_type_acts_as_the_director() {
    let dir = project();
    let input = pre(
        None,
        "mcp__concordia__task_create",
        json!({"title": "x", "role": "writer"}),
    );
    let (verdict, _, updated) = decision(&run(dir.path(), PreToolUse, &input));
    assert_eq!(verdict, "allow");
    assert_eq!(updated["_studio"]["role"], "director");
    assert_eq!(updated["_studio"]["agent"], "s-1/main");
}

#[test]
fn unknown_agent_types_get_read_only_engine_tools() {
    let dir = project();
    let read = pre(
        Some("Explore"),
        "mcp__concordia__query_run",
        json!({"with": ["Name"]}),
    );
    let (verdict, _, updated) = decision(&run(dir.path(), PreToolUse, &read));
    assert_eq!(verdict, "allow");
    assert_eq!(
        updated["_studio"]["role"],
        json!(null),
        "no role: read-only on the server too"
    );
    let write = pre(Some("Explore"), "mcp__concordia__entity_spawn", json!({}));
    assert_eq!(decision(&run(dir.path(), PreToolUse, &write)).0, "deny");
}

#[test]
fn edit_inside_role_write_paths_is_allowed() {
    let dir = project();
    let path = dir.path().join("content/intro.txt");
    let input = pre(
        Some("writer"),
        "Write",
        json!({"file_path": path, "content": "Hi"}),
    );
    assert_eq!(decision(&run(dir.path(), PreToolUse, &input)).0, "allow");
}

#[test]
fn edit_outside_role_write_paths_is_denied() {
    let dir = project();
    let path = dir.path().join("scenes/main.scene.ron");
    let input = pre(
        Some("writer"),
        "Edit",
        json!({"file_path": path, "old_string": "a", "new_string": "b"}),
    );
    let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &input));
    assert_eq!(verdict, "deny");
    assert!(
        reason.contains("content/**"),
        "the reason names the role's paths: {reason}"
    );
}

#[test]
fn edit_via_dotdot_or_symlink_escape_is_denied() {
    let dir = project();
    let outside = tempfile::tempdir().unwrap();
    let dotdot = dir.path().join("content/../../escape.txt");
    let input = pre(
        Some("writer"),
        "Write",
        json!({"file_path": dotdot, "content": "x"}),
    );
    assert_eq!(decision(&run(dir.path(), PreToolUse, &input)).0, "deny");

    std::fs::create_dir_all(dir.path().join("content")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), dir.path().join("content/link")).unwrap();
    // A junction: a symlink needs a privilege on Windows.
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dir.path().join("content").join("link"))
            .arg(outside.path())
            .status()
            .unwrap()
            .success()
    );
    let linked = dir.path().join("content/link/escape.txt");
    let input = pre(
        Some("writer"),
        "Write",
        json!({"file_path": linked, "content": "x"}),
    );
    assert_eq!(decision(&run(dir.path(), PreToolUse, &input)).0, "deny");
}

#[test]
fn edit_of_a_human_gate_path_is_denied_for_every_agent() {
    let dir = project();
    for (agent, file) in [
        (Some("writer"), "studio/team.toml"),
        (None, ".claude/settings.json"),
        (Some("tech-artist"), "concordia.toml"),
    ] {
        let input = pre(agent, "Edit", json!({"file_path": dir.path().join(file)}));
        let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &input));
        assert_eq!(verdict, "deny", "{file}");
        assert!(reason.contains("human"), "{reason}");
    }
}

#[test]
fn edit_of_a_denied_path_is_denied() {
    let dir = project();
    let team = dir.path().join("studio/team.toml");
    let text = std::fs::read_to_string(&team).unwrap().replace(
        "deny = [\".env\", \"**/*.key\"]",
        "deny = [\".env\", \"**/*.key\", \"content/secret/**\"]",
    );
    std::fs::write(&team, text).unwrap();
    resync(dir.path());
    let input = pre(
        Some("writer"),
        "Write",
        json!({"file_path": dir.path().join("content/secret/a.txt")}),
    );
    assert_eq!(decision(&run(dir.path(), PreToolUse, &input)).0, "deny");
}

#[test]
fn bash_command_not_in_the_allowlist_is_denied_for_a_scoped_role() {
    let dir = project();
    let allowed = pre(
        Some("gameplay-programmer"),
        "Bash",
        json!({"command": "cargo test -p game"}),
    );
    assert_eq!(decision(&run(dir.path(), PreToolUse, &allowed)).0, "allow");
    let denied = pre(
        Some("gameplay-programmer"),
        "Bash",
        json!({"command": "rm -rf studio"}),
    );
    let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &denied));
    assert_eq!(verdict, "deny");
    assert!(reason.contains("cargo test *"), "{reason}");
    let no_bash = pre(Some("writer"), "Bash", json!({"command": "ls"}));
    assert_eq!(
        decision(&run(dir.path(), PreToolUse, &no_bash)).0,
        "deny",
        "writer has no Bash"
    );
}

#[test]
fn agents_cannot_run_plugin_approve_grant_or_revoke() {
    let dir = project();
    let policy = concordia_studio::Policy::load(dir.path()).unwrap();
    let commands = [
        "concordia plugin approve acme.hello",
        "concordia plugin grant acme.hello fs.read=assets/",
        "concordia plugin revoke acme.hello api.mutate",
        "cd game && ./target/debug/concordia plugin approve acme.hello",
        "cargo run -p concordia-cli -- plugin grant acme.hello api.read",
        "echo $(concordia  plugin\trevoke acme.hello net)",
    ];
    for role in policy.roles.keys().map(String::as_str).chain([""]) {
        for command in commands {
            let agent = (!role.is_empty()).then_some(role);
            let input = pre(agent, "Bash", json!({"command": command}));
            let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &input));
            assert_eq!(verdict, "deny", "{role:?} ran {command:?}");
            if policy.roles.get(role).is_some_and(|r| r.bash.is_some()) {
                assert!(reason.contains("humans only"), "{role}: {reason}");
            }
        }
    }
    let mut lenient = policy.clone();
    for role in lenient.roles.values_mut() {
        role.bash = Some(vec!["*".to_owned()]);
    }
    for (role, command) in lenient.roles.keys().zip(commands.iter().cycle()) {
        assert!(
            matches!(
                lenient.bash(Some(role), command),
                concordia_studio::Decision::Deny(_)
            ),
            "even an allow-all shell can't run {command:?}"
        );
        assert_eq!(
            lenient.bash(Some(role), "concordia plugin list"),
            concordia_studio::Decision::Allow,
            "reading plugin state stays allowed"
        );
    }
}

#[test]
fn a_stale_policy_denies_with_a_sync_hint() {
    let dir = project();
    let role = dir.path().join("studio/agents/writer.md");
    std::fs::write(&role, std::fs::read_to_string(&role).unwrap() + "\nMore.\n").unwrap();
    let input = pre(Some("writer"), "mcp__concordia__task_list", json!({}));
    let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &input));
    assert_eq!(verdict, "deny");
    assert!(reason.contains("concordia studio sync"), "{reason}");
}

#[test]
fn tools_outside_studio_are_left_to_claude_code() {
    let dir = project();
    let input = pre(Some("writer"), "WebSearch", json!({"query": "x"}));
    assert_eq!(decision(&run(dir.path(), PreToolUse, &input)).0, "");
}

#[test]
fn hook_fails_closed_on_malformed_input() {
    let dir = project();
    let outcome = concordia_studio::hook::run(PreToolUse, "{not json", dir.path());
    assert_eq!(outcome.exit, 2);
    assert!(outcome.stderr.contains("hook input"), "{}", outcome.stderr);
}

#[test]
fn animator_writes_only_anim_files_and_model_sidecars() {
    let dir = project();
    let verdict = |path: &str| {
        let input = pre(
            Some("animator"),
            "Write",
            json!({"file_path": dir.path().join(path), "content": "x"}),
        );
        decision(&run(dir.path(), PreToolUse, &input)).0
    };
    for allowed in [
        "assets/anim/hero.animgraph.ron",
        "assets/anim/previews/hero.scene.ron",
        "assets/models/hero.fbx.import.ron",
        "assets/models/people/guard.glb.import.ron",
        // Clips are authored as Blender scripts (M3 3.7c), shared with the modeler.
        "assets/blender/hero.py",
    ] {
        assert_eq!(verdict(allowed), "allow", "{allowed}");
    }
    for denied in [
        "assets/models/hero.fbx",
        "assets/models/hero.fbx.import.ron.bak",
        "scenes/main.scene.ron",
        "scripts/hero/src/lib.rs",
        "assets/materials/skin.material.ron",
    ] {
        assert_eq!(verdict(denied), "deny", "{denied}");
    }
}

#[test]
fn audio_roles_write_only_their_audio_paths_and_scenes() {
    let dir = project();
    let verdict = |role: &str, path: &str| {
        let input = pre(
            Some(role),
            "Write",
            json!({"file_path": dir.path().join(path), "content": "x"}),
        );
        decision(&run(dir.path(), PreToolUse, &input)).0
    };
    for allowed in [
        "assets/sfx/hit.wav",
        "assets/sfx/hit.cue.ron",
        "assets/audio/main.buses.ron",
        "scenes/arena.scene.ron",
    ] {
        assert_eq!(verdict("sound-designer", allowed), "allow", "{allowed}");
    }
    for denied in [
        "assets/music/theme.ogg",
        "concordia.toml",
        "scripts/game/src/lib.rs",
        "assets/anim/hero.animgraph.ron",
    ] {
        assert_eq!(verdict("sound-designer", denied), "deny", "{denied}");
    }
    for allowed in [
        "assets/music/theme.ogg",
        "assets/music/theme.cue.ron",
        "scenes/arena.scene.ron",
    ] {
        assert_eq!(verdict("composer", allowed), "allow", "{allowed}");
    }
    for denied in [
        "assets/sfx/hit.wav",
        "assets/audio/main.buses.ron",
        "concordia.toml",
    ] {
        assert_eq!(verdict("composer", denied), "deny", "{denied}");
    }
}

/// Review fix S2: the reviewer's spellings, which the shell turns into approve or grant.
const BYPASSES: [&str; 9] = [
    "concordia plugin app\"\"rove acme.x",
    "concordia plugin ap\\prove acme.x",
    "concordia plugin $(echo approve) acme.x",
    "V=approve; concordia plugin $V acme.x",
    "concordia plugin \"$(printf appro)ve\" acme.x",
    "concordia plugin new acme.x; concordia plugin gr''ant acme.x fs.write=true",
    "printf 'concordia plugin appro%s acme.x' ve | sh",
    "concordia plugin add plugins/x; touch evolve.lock",
    "concordia plugin add plugins/x\nconcordia plugin approve acme.x",
];

/// The default policy with every role given a shell: an allow-all pattern, or no list at all.
fn with_shell(policy: &concordia_studio::Policy, patterns: &[&str]) -> concordia_studio::Policy {
    let mut policy = policy.clone();
    for role in policy.roles.values_mut() {
        role.bash = Some(patterns.iter().map(|p| (*p).to_owned()).collect());
    }
    policy
}

#[test]
fn shell_spellings_of_human_only_plugin_verbs_are_denied() {
    let dir = project();
    let policy = concordia_studio::Policy::load(dir.path()).unwrap();
    for command in BYPASSES {
        for role in policy.roles.keys().map(String::as_str).chain([""]) {
            let agent = (!role.is_empty()).then_some(role);
            let input = pre(agent, "Bash", json!({"command": command}));
            let (verdict, _, _) = decision(&run(dir.path(), PreToolUse, &input));
            assert_eq!(verdict, "deny", "{role:?} ran {command:?}");
        }
        for open in [with_shell(&policy, &["*"]), with_shell(&policy, &[])] {
            for role in open.roles.keys() {
                assert!(
                    matches!(
                        open.bash(Some(role), command),
                        concordia_studio::Decision::Deny(_)
                    ),
                    "{role} with an open shell ran {command:?}"
                );
            }
        }
    }
}

#[test]
fn role_allowlists_refuse_shell_metacharacters() {
    let dir = project();
    let role = Some("gameplay-programmer");
    let plain = pre(
        role,
        "Bash",
        json!({"command": "concordia plugin add plugins/x"}),
    );
    assert_eq!(decision(&run(dir.path(), PreToolUse, &plain)).0, "allow");
    for tail in [
        "; rm -rf studio",
        " && rm -rf studio",
        " || rm -rf studio",
        " | sh",
        " & rm -rf studio",
        " `rm -rf studio`",
        " $(rm -rf studio)",
        " > evolve.lock",
        " < /dev/null",
        "\nrm -rf studio",
    ] {
        for head in ["concordia plugin add plugins/x", "cargo test -p game"] {
            let command = format!("{head}{tail}");
            let input = pre(role, "Bash", json!({"command": command}));
            let (verdict, _, _) = decision(&run(dir.path(), PreToolUse, &input));
            assert_eq!(verdict, "deny", "{command:?}");
        }
    }
}

#[test]
fn legitimate_commands_that_mention_plugin_stay_allowed() {
    let dir = project();
    let policy = concordia_studio::Policy::load(dir.path()).unwrap();
    let open = with_shell(&policy, &["*"]);
    let free = with_shell(&policy, &[]);
    for command in [
        "cargo nextest run -p concordia-plugin-sfx -E 'test(x)'",
        "git log --grep 'plugin'",
        "concordia plugin list",
        "concordia plugin check acme.x",
    ] {
        for role in open.roles.keys() {
            assert_eq!(
                open.bash(Some(role), command),
                concordia_studio::Decision::Allow,
                "{role}: {command:?}"
            );
            assert_eq!(
                free.bash(Some(role), command),
                concordia_studio::Decision::Pass,
                "{role}: {command:?}"
            );
        }
    }
}

#[test]
fn agent_writes_to_trust_files_are_denied() {
    let dir = project();
    let policy = concordia_studio::Policy::load(dir.path()).unwrap();
    for file in [
        "evolve.lock",
        "concordia.toml",
        ".concordia/human-confirm.secret",
    ] {
        for role in policy.roles.keys().map(String::as_str).chain([""]) {
            let agent = (!role.is_empty()).then_some(role);
            assert!(
                matches!(
                    policy.write(agent, file),
                    concordia_studio::Decision::Deny(_)
                ),
                "{role:?} may write {file}"
            );
            for tool in ["Edit", "Write"] {
                let input = pre(agent, tool, json!({"file_path": dir.path().join(file)}));
                let (verdict, reason, _) = decision(&run(dir.path(), PreToolUse, &input));
                assert_eq!(verdict, "deny", "{role:?} {tool} {file}");
                assert!(reason.contains("human"), "{reason}");
            }
        }
    }
}
