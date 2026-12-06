//! `studio sync` output for the default roster, one snapshot per generated file (M3 phase 3.4).

mod common;

use common::sync::{agent_files, project, read, write};

#[test]
fn sync_default_roster_generates_expected_agent_files() {
    let dir = project();
    write(dir.path());
    let names: Vec<String> = agent_files(dir.path())
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "animator.md",
            "composer.md",
            "director.md",
            "gameplay-programmer.md",
            "level-designer.md",
            "modeler.md",
            "qa-playtester.md",
            "sound-designer.md",
            "tech-artist.md",
            "ui-ux.md",
            "vfx-artist.md",
            "writer.md"
        ],
        "one file per enabled role"
    );
    for file in agent_files(dir.path()) {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        insta::assert_snapshot!(
            format!("agent_{name}"),
            std::fs::read_to_string(&file).unwrap()
        );
    }
}

#[test]
fn sync_generates_expected_settings_json_hooks_and_env() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(read(dir.path(), ".claude/settings.json"));
}

#[test]
fn sync_generates_expected_mcp_json() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(read(dir.path(), ".mcp.json"));
}

#[test]
fn sync_generates_expected_claude_md_block() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(read(dir.path(), "CLAUDE.md"));
}

#[test]
fn sync_generates_expected_skill_files() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(read(dir.path(), ".claude/skills/concordia-demo/SKILL.md"));
}

#[test]
fn studio_sync_emits_graph_skills_and_permissions() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(
        "skill_author_graph",
        read(dir.path(), ".claude/skills/concordia-author-graph/SKILL.md")
    );
    insta::assert_snapshot!(
        "skill_author_behavior",
        read(
            dir.path(),
            ".claude/skills/concordia-author-behavior/SKILL.md"
        )
    );
    let policy: serde_json::Value =
        serde_json::from_str(&read(dir.path(), ".claude/concordia/policy.json")).unwrap();
    for role in ["gameplay-programmer", "level-designer"] {
        let r = &policy["roles"][role];
        let writes: Vec<&str> = r["write"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w.as_str().unwrap())
            .collect();
        assert!(
            writes.contains(&"graphs/**"),
            "{role} writes graphs: {writes:?}"
        );
        let tools: Vec<&str> = r["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        for tool in [
            "graph_list_nodes",
            "graph_read",
            "graph_check",
            "graph_compile",
            "graph_apply",
            "graph_trace",
        ] {
            assert!(
                tools.iter().any(|t| t.ends_with(tool)),
                "{role} has {tool}: {tools:?}"
            );
        }
    }
    // Other roles don't edit graphs.
    let writes = policy["roles"]["technical-artist"]["write"].to_string();
    assert!(!writes.contains("graphs"), "{writes}");
}

/// M13 13.6a: the animator's graph skill (version 2 graphs) is generated as written.
#[test]
fn studio_sync_emits_the_animation_graphs_skill() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(
        "skill_animation_graphs",
        read(
            dir.path(),
            ".claude/skills/concordia-animation-graphs/SKILL.md"
        )
    );
}

/// M11 11.12: the VFX artist's skill is generated, and the policy gives the VFX artist its Sparx
/// tools and effect paths.
#[test]
fn studio_sync_emits_the_vfx_skill_and_policy() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(
        "skill_author_vfx",
        read(dir.path(), ".claude/skills/concordia-author-vfx/SKILL.md")
    );
    let policy: serde_json::Value =
        serde_json::from_str(&read(dir.path(), ".claude/concordia/policy.json")).unwrap();
    let vfx = &policy["roles"]["vfx-artist"];
    let tools = vfx["tools"].to_string();
    for tool in ["vfx_validate", "vfx_stats"] {
        assert!(tools.contains(tool), "{tool}: {tools}");
    }
    let writes = vfx["write"].to_string();
    assert!(writes.contains("assets/vfx/**"), "{writes}");
    assert!(!writes.contains("tests/golden"), "{writes}");
}

/// M5 5.7 (M2 2.2's `port_init_writes_mcp_json_and_skill`): the GDScript porting skill is
/// generated as written, and the gameplay programmer gets it and the translate tools.
#[test]
fn studio_sync_emits_the_port_gdscript_skill() {
    let dir = project();
    write(dir.path());
    insta::assert_snapshot!(
        "skill_port_gdscript",
        read(
            dir.path(),
            ".claude/skills/concordia-port-gdscript/SKILL.md"
        )
    );
    let policy: serde_json::Value =
        serde_json::from_str(&read(dir.path(), ".claude/concordia/policy.json")).unwrap();
    let tools = policy["roles"]["gameplay-programmer"]["tools"].to_string();
    for verb in [
        "list", "inspect", "map", "scaffold", "verify", "mark", "oracle",
    ] {
        assert!(
            tools.contains(&format!("translate_{verb}")),
            "{verb}: {tools}"
        );
    }
    let agent = read(dir.path(), ".claude/agents/gameplay-programmer.md");
    assert!(agent.contains("concordia-port-gdscript"), "{agent}");
}

/// M6 6.6b: the "write a plugin" skill is generated as written, the gameplay programmer preloads
/// it and may run the steps it drives, and nothing lets an agent approve, grant or revoke.
#[test]
fn write_a_plugin_skill_syncs_and_never_approves() {
    let dir = project();
    write(dir.path());
    let skill = read(dir.path(), ".claude/skills/concordia-write-plugin/SKILL.md");
    insta::assert_snapshot!("skill_write_plugin", skill);
    let agent = read(dir.path(), ".claude/agents/gameplay-programmer.md");
    assert!(agent.contains("concordia-write-plugin"), "{agent}");

    // The trust steps appear only in the hand-off to a human, which says never to run them.
    let (steps, handoff) = skill
        .split_once("## Hand off to a human")
        .expect("a hand-off section");
    for verb in ["approve", "grant", "revoke"] {
        assert!(
            !steps.contains(&format!("plugin {verb}")),
            "the agent's steps never run `plugin {verb}`"
        );
    }
    assert!(handoff.contains("concordia plugin approve"), "{handoff}");
    assert!(handoff.contains("concordia plugin grant"), "{handoff}");
    assert!(handoff.contains("Never run"), "{handoff}");
    for step in ["plugin new", "plugin check", "plugin build", "plugin add"] {
        assert!(steps.contains(step), "drives `{step}`");
    }

    let policy = concordia_studio::Policy::load(dir.path()).unwrap();
    let role = Some("gameplay-programmer");
    for command in [
        "concordia plugin new acme.spinner --kind native",
        "concordia plugin check acme.spinner",
        "concordia plugin build acme.spinner",
        "concordia plugin add plugins/acme.spinner",
        "concordia plugin package plugins/acme.spinner",
    ] {
        assert_eq!(
            policy.bash(role, command),
            concordia_studio::Decision::Allow,
            "{command}"
        );
    }
    for command in [
        "concordia plugin approve acme.spinner",
        "concordia plugin grant acme.ticker api.mutate",
        "concordia plugin revoke acme.ticker api.mutate",
    ] {
        // 6.5b's human-only rule answers first, whatever the role's allow list says.
        match policy.bash(role, command) {
            concordia_studio::Decision::Deny(reason) => {
                assert!(reason.contains("is for humans only"), "{command}: {reason}");
            }
            other => panic!("{command}: {other:?}"),
        }
    }
    // The role's own allow list is the second guard: exactly these patterns, none of which
    // can match `plugin approve|grant|revoke`.
    let written: serde_json::Value =
        serde_json::from_str(&read(dir.path(), ".claude/concordia/policy.json")).unwrap();
    assert_eq!(
        written["roles"]["gameplay-programmer"]["bash"],
        serde_json::json!([
            "cargo test *",
            "cargo nextest *",
            "cargo build *",
            "concordia plugin new *",
            "concordia plugin check *",
            "concordia plugin build *",
            "concordia plugin add *",
            "concordia plugin package *"
        ])
    );
}
