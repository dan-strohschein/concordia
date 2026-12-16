//! The default roster's prompts and scopes (M3 phase 3.6).

mod common;

use std::path::Path;

use concordia_studio::{RoleFile, Roster, default_roster, init};

/// The default roster, initialized into a temp project and resolved.
fn roster() -> (tempfile::TempDir, Roster) {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path(), Path::new("studio")).unwrap();
    let roster = Roster::load(&dir.path().join("studio"), &common::catalog()).unwrap();
    (dir, roster)
}

/// Every default role file, enabled or not.
fn role_files() -> Vec<RoleFile> {
    default_roster()
        .roles
        .iter()
        .map(|(id, text)| RoleFile::parse(text).unwrap_or_else(|e| panic!("{id}: {e}")))
        .collect()
}

const SECTIONS: [&str; 7] = [
    "## Mission",
    "## You own",
    "## You never",
    "## Workflow",
    "## How you verify",
    "## When to escalate",
    "## Output contract",
];

#[test]
fn default_roster_has_exactly_the_twelve_design_roles() {
    let mut ids: Vec<&str> = default_roster().roles.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        [
            "animator",
            "composer",
            "director",
            "gameplay-programmer",
            "level-designer",
            "modeler",
            "qa-playtester",
            "sound-designer",
            "tech-artist",
            "ui-ux",
            "vfx-artist",
            "writer"
        ]
    );
}

#[test]
fn every_role_prompt_has_required_sections_in_order() {
    for role in role_files() {
        let positions: Vec<Option<usize>> = SECTIONS.iter().map(|s| role.body.find(s)).collect();
        for (section, at) in SECTIONS.iter().zip(&positions) {
            assert!(at.is_some(), "{}: missing {section}", role.spec.role);
        }
        let found: Vec<usize> = positions.into_iter().flatten().collect();
        assert!(
            found.windows(2).all(|w| w[0] < w[1]),
            "{}: sections out of order",
            role.spec.role
        );
    }
}

#[test]
fn every_output_contract_has_a_worked_example() {
    for role in role_files() {
        let contract = &role.body[role.body.find("## Output contract").unwrap()..];
        assert!(
            contract.contains("Example") && contract.contains("```"),
            "{}: the output contract needs a fenced worked example",
            role.spec.role
        );
    }
}

#[test]
fn every_role_description_is_specific_enough() {
    for role in role_files() {
        let d = &role.spec.description;
        assert!(
            (40..=400).contains(&d.chars().count()),
            "{}: description is {} chars",
            role.spec.role,
            d.chars().count()
        );
        for placeholder in ["TODO", "TBD", "placeholder", "arrive in M3 phase 3.6"] {
            assert!(!d.contains(placeholder), "{}: {d}", role.spec.role);
            assert!(
                !role.body.contains(placeholder),
                "{}: the body still has {placeholder:?}",
                role.spec.role
            );
        }
    }
}

/// The literal part of a path pattern, before its first wildcard.
fn literal_prefix(pattern: &str) -> &str {
    let end = pattern.find(['*', '?', '[', '{']).unwrap_or(pattern.len());
    &pattern[..end]
}

fn overlaps(a: &str, b: &str) -> bool {
    let (a, b) = (literal_prefix(a), literal_prefix(b));
    a.starts_with(b) || b.starts_with(a)
}

#[test]
fn no_two_roles_share_write_paths_except_declared_overlaps() {
    let (_dir, roster) = roster();
    let shared = &roster.team.paths.shared;
    let roles = role_files();
    for (i, a) in roles.iter().enumerate() {
        for b in &roles[i + 1..] {
            for pa in &a.spec.paths.write {
                for pb in &b.spec.paths.write {
                    if !overlaps(pa, pb) {
                        continue;
                    }
                    let declared = shared.iter().any(|s| s == pa || s == pb);
                    assert!(
                        declared,
                        "{} writes {pa} and {} writes {pb}: declare the overlap in team.toml [paths] shared",
                        a.spec.role, b.spec.role
                    );
                }
            }
        }
    }
}

#[test]
fn qa_role_has_no_write_access_to_code_or_content_paths() {
    let qa = role_files()
        .into_iter()
        .find(|r| r.spec.role.as_str() == "qa-playtester")
        .unwrap();
    for pattern in &qa.spec.paths.write {
        assert!(
            pattern.starts_with("tests/replays/") || pattern.starts_with("tests/playtests/"),
            "QA may write only evidence: {pattern}"
        );
    }
    assert!(
        qa.spec
            .harness_tools
            .iter()
            .all(|t| !matches!(t, concordia_studio::HarnessTool::Bash)),
        "QA has no shell"
    );
}

#[test]
fn every_skill_referenced_by_a_role_exists() {
    let skills: Vec<&str> = default_roster().skills.iter().map(|(n, _)| *n).collect();
    for role in role_files() {
        for skill in &role.spec.skills {
            assert!(
                skills.contains(&skill.as_str()),
                "{} preloads unknown skill {skill}",
                role.spec.role
            );
        }
    }
}

#[test]
fn a_role_naming_a_missing_skill_is_rejected_at_load() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path(), Path::new("studio")).unwrap();
    let file = dir.path().join("studio/agents/writer.md");
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace("skills: [", "skills: [\"concordia-no-such-skill\", ");
    assert!(
        text.contains("concordia-no-such-skill"),
        "writer preloads skills"
    );
    std::fs::write(&file, text).unwrap();
    let err = Roster::load(&dir.path().join("studio"), &common::catalog()).unwrap_err();
    assert!(err.to_string().contains("concordia-no-such-skill"), "{err}");
}

#[test]
fn prompts_never_mention_api_keys_except_to_say_none_needed() {
    let texts = default_roster()
        .roles
        .iter()
        .chain(default_roster().skills.iter())
        .map(|(name, text)| (*name, *text));
    for (name, text) in texts {
        for line in text.lines() {
            let lower = line.to_lowercase();
            if lower.contains("api key") || line.contains("ANTHROPIC_API_KEY") {
                assert!(
                    lower.contains("no api key") || lower.contains("never need"),
                    "{name}: {line}"
                );
            }
        }
    }
}

#[test]
fn gameplay_and_tech_artist_prompts_carry_the_clean_room_rule() {
    for role in role_files() {
        if ["gameplay-programmer", "tech-artist"].contains(&role.spec.role.as_str()) {
            assert!(
                role.body.contains(CLEAN_ROOM),
                "{}: the clean-room rule, verbatim",
                role.spec.role
            );
        }
    }
}

/// The clean-room rule as `CLAUDE.md` states it.
const CLEAN_ROOM: &str = "Never copy, port or translate code from Unreal Engine or any other source-available-but-not-open-source engine.";

#[test]
fn enabled_role_prompts_name_only_tools_in_their_scope() {
    let (_dir, roster) = roster();
    for role in roster.roles() {
        for name in mentioned_tools(&role.body) {
            assert!(
                role.mcp_tools.contains(&name),
                "{} mentions mcp__concordia__{name}, which it cannot call",
                role.role
            );
        }
    }
}

/// `mcp__concordia__<tool>` names in a text.
fn mentioned_tools(text: &str) -> Vec<String> {
    text.match_indices("mcp__concordia__")
        .map(|(i, prefix)| {
            text[i + prefix.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect()
        })
        .collect()
}

#[test]
fn every_enabled_role_can_ask_answer_and_read_questions() {
    let (_dir, roster) = roster();
    for role in roster.roles() {
        for tool in ["studio_ask", "studio_answer", "studio_questions"] {
            assert!(
                role.mcp_tools.iter().any(|t| t == tool),
                "{} lacks {tool}",
                role.role
            );
        }
        assert!(
            role.skills.iter().any(|s| s == "concordia-team-comms"),
            "{} preloads concordia-team-comms",
            role.role
        );
        let escalates = role.mcp_tools.iter().any(|t| t == "studio_escalate");
        assert_eq!(escalates, role.role.as_str() == "director", "{}", role.role);
    }
}

#[test]
fn director_prompt_routes_questions_and_escalates_only_when_no_role_can_answer() {
    let director = role_files()
        .into_iter()
        .find(|r| r.spec.role.as_str() == "director")
        .unwrap();
    for needle in [
        "mcp__concordia__studio_escalate",
        "mcp__concordia__studio_answer",
        "never guess a design decision",
        "## Routing questions",
    ] {
        assert!(
            director.body.contains(needle),
            "director prompt lacks {needle:?}"
        );
    }
}

#[test]
fn every_default_role_has_a_color_and_enabled_roles_differ() {
    for role in role_files() {
        assert!(role.spec.color.is_some(), "{} has no color", role.spec.role);
    }
    // Claude Code has 8 agent colors and M2 2.7a.2 enables a ninth role, so the generated files
    // may repeat a name once all 8 are used; the exact colors (the editor's) always differ.
    let (_dir, roster) = roster();
    let mut exact: Vec<String> = roster
        .roles()
        .iter()
        .map(|r| r.color.as_ref().map_or(String::new(), |c| c.display_hex()))
        .collect();
    exact.sort_unstable();
    let count = exact.len();
    exact.dedup();
    assert_eq!(exact.len(), count, "enabled roles share a color: {exact:?}");
    let mut named: Vec<&str> = roster
        .roles()
        .iter()
        .map(|r| r.color.as_ref().map_or("", |c| c.agent_color()))
        .collect();
    named.sort_unstable();
    named.dedup();
    assert_eq!(
        named.len(),
        count.min(8),
        "every agent color is used before any repeats: {named:?}"
    );
}

#[test]
fn level_designer_places_crowds_with_terra_tools_templates_and_the_template_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "level-designer")
        .expect("the level designer is enabled");
    for tool in [
        "terra_spawn_batch",
        "terra_despawn_batch",
        "terra_stats",
        "terra_inspect",
    ] {
        assert!(role.mcp_tools.iter().any(|t| t == tool), "{tool}");
    }
    assert!(role.skills.iter().any(|s| s == "concordia-terra-templates"));
    assert!(
        role.write.iter().any(|p| p == "templates/**"),
        "{:?}",
        role.write
    );
    for needle in [
        "Spawner",
        "mcp__concordia__terra_spawn_batch",
        ".template.ron",
    ] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
}

#[test]
fn level_designer_checks_reachability_with_nav_tools_and_the_navigation_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "level-designer")
        .expect("the level designer is enabled");
    for tool in ["nav_build", "nav_path"] {
        assert!(
            role.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            role.mcp_tools
        );
    }
    assert!(
        role.skills.iter().any(|s| s == "concordia-navigation"),
        "{:?}",
        role.skills
    );
    for needle in ["NavMeshVolume", "mcp__concordia__nav_build", "islands"] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
}

#[test]
fn qa_clicks_like_a_player_with_input_inject_and_pointer_rays() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "qa-playtester")
        .expect("QA is enabled");
    for tool in ["input_inject", "viewport_pointer_ray", "ui_hit_test"] {
        assert!(
            role.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            role.mcp_tools
        );
    }
    for needle in [
        "mcp__concordia__viewport_pointer_ray",
        "PointerRay",
        "mcp__concordia__input_inject",
        "mcp__concordia__ui_hit_test",
    ] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
}

#[test]
fn gameplay_programmer_checks_paths_with_nav_path_and_the_nav_agents_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "gameplay-programmer")
        .expect("the gameplay programmer is enabled");
    assert!(
        role.mcp_tools.iter().any(|t| t == "nav_path"),
        "{:?}",
        role.mcp_tools
    );
    assert!(
        !role.mcp_tools.iter().any(|t| t == "nav_build"),
        "building navmeshes stays the level designer's: {:?}",
        role.mcp_tools
    );
    assert!(
        role.skills.iter().any(|s| s == "concordia-nav-agents"),
        "{:?}",
        role.skills
    );
    for needle in ["NavAgent", "NavArrived", "mcp__concordia__nav_path"] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
}

#[test]
fn gameplay_programmer_writes_and_reloads_scripts_with_the_scripting_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "gameplay-programmer")
        .expect("the gameplay programmer is enabled");
    assert!(
        role.mcp_tools.iter().any(|t| t == "script_reload"),
        "{:?}",
        role.mcp_tools
    );
    assert!(
        role.skills.iter().any(|s| s == "concordia-scripting"),
        "{:?}",
        role.skills
    );
    assert!(
        role.write.iter().any(|p| p == "scripts/**"),
        "{:?}",
        role.write
    );
    for needle in [
        "mcp__concordia__script_reload",
        "export_module!",
        "cargo build --target wasm32-wasip2",
        "never builds",
    ] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
    assert!(
        !role.body.contains("Disabled in the default team"),
        "{}",
        role.body
    );
}

#[test]
fn qa_playtester_records_and_runs_replays_with_the_replay_skill() {
    let (_dir, roster) = roster();
    let qa = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "qa-playtester")
        .expect("QA is enabled");
    // Scopes are loaded with their globs expanded against the project's tools.
    let replays = |tools: &[String]| {
        ["replay_record", "replay_run"]
            .iter()
            .all(|t| tools.iter().any(|x| x == t))
    };
    assert!(replays(&qa.mcp_tools), "{:?}", qa.mcp_tools);
    assert!(
        qa.skills.iter().any(|s| s == "concordia-record-replay"),
        "{:?}",
        qa.skills
    );
    for needle in ["mcp__concordia__replay_run", "tests/replays/"] {
        assert!(qa.body.contains(needle), "the prompt explains {needle}");
    }
    // The level designer's work never records replays, so it no longer gets them (ADR-0073).
    for (role, has) in [("gameplay-programmer", true), ("level-designer", false)] {
        let found = roster
            .roles()
            .iter()
            .find(|r| r.role.as_str() == role)
            .unwrap_or_else(|| panic!("{role} is enabled"));
        assert_eq!(
            replays(&found.mcp_tools),
            has,
            "{role}: {:?}",
            found.mcp_tools
        );
    }
    let programmer = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "gameplay-programmer")
        .unwrap();
    assert!(
        programmer
            .skills
            .iter()
            .any(|s| s == "concordia-fix-bug-with-replay"),
        "{:?}",
        programmer.skills
    );
}

/// The M3 live gate's follow-up: the gameplay programmer had to ask QA to record its proof,
/// because it could not inject input. It now drives its own bug replay, and the skill says how.
#[test]
fn gameplay_programmer_drives_its_own_bug_replay_with_input_inject() {
    let (_dir, roster) = roster();
    let programmer = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "gameplay-programmer")
        .expect("the gameplay programmer is enabled");
    assert!(
        programmer.mcp_tools.iter().any(|t| t == "input_inject"),
        "{:?}",
        programmer.mcp_tools
    );
    let skill = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-fix-bug-with-replay")
        .map(|(_, t)| *t)
        .unwrap();
    let reproduce = skill
        .lines()
        .find(|l| l.starts_with("1. **Reproduce.**"))
        .expect("the skill's first step reproduces the bug");
    assert!(
        reproduce.contains("mcp__concordia__input_inject")
            && reproduce.contains("mcp__concordia__sim_step"),
        "the first step drives the recording itself: {reproduce}"
    );
}

/// Found by the M3 live gate's re-run: once the gameplay programmer handed in its own replay,
/// QA verified it but recorded none. QA's evidence is its own recording, for the whole window.
#[test]
fn qa_records_its_own_evidence_for_the_whole_window() {
    let qa = role_files()
        .into_iter()
        .find(|r| r.spec.role.as_str() == "qa-playtester")
        .unwrap();
    let rule = qa
        .body
        .lines()
        .find(|l| l.starts_with("- Reproducibility:"))
        .expect("QA's reproducibility rule");
    for needle in [
        "always record your own",
        "whole window",
        "not your evidence",
    ] {
        assert!(rule.contains(needle), "{needle}: {rule}");
    }
}

/// A role's `>` note says what is not there yet; one naming a tool the catalog serves is stale.
#[test]
fn role_notes_never_promise_a_tool_that_already_exists() {
    let offered: Vec<String> = common::catalog().names().map(str::to_owned).collect();
    for role in role_files() {
        for note in role.body.lines().filter(|l| l.starts_with("> ")) {
            for tool in &offered {
                assert!(
                    !note.contains(&format!("`{tool}`")),
                    "{}: the note names {tool}, which exists: {note}",
                    role.spec.role
                );
            }
        }
    }
}

#[test]
fn tech_artist_edits_materials_with_the_material_tools_and_skill() {
    let (_dir, roster) = roster();
    let artist = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "tech-artist")
        .expect("the tech artist is enabled");
    for tool in ["material_get", "material_set"] {
        assert!(
            artist.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            artist.mcp_tools
        );
    }
    for needle in [
        "mcp__concordia__material_get",
        "mcp__concordia__material_set",
        "\"name\": \"Material\"",
    ] {
        assert!(artist.body.contains(needle), "the prompt explains {needle}");
    }
    let skill = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-add-material")
        .map(|(_, t)| *t)
        .unwrap();
    for needle in [
        "mcp__concordia__material_set",
        "Vertical(",
        "Horizontal(",
        "Coverage(",
        "haze",
        "fuzz",
        "subsurface",
        "thin_film",
        "closure_budget",
    ] {
        assert!(skill.contains(needle), "the skill explains {needle}");
    }
    for text in [artist.body.as_str(), skill] {
        assert!(!text.contains("MaterialData"), "M1's type is retired");
    }
}

/// The director's section of a shared skill: only the director acts on it.
const DIRECTOR_SECTION: &str = "## For the director";

/// What `skill` tells `role` to do: a skill's director section counts only for the director.
fn skill_text_for<'a>(role: &str, skill: &'a str) -> std::borrow::Cow<'a, str> {
    let Some(start) = skill.find(DIRECTOR_SECTION).filter(|_| role != "director") else {
        return skill.into();
    };
    let rest = &skill[start + DIRECTOR_SECTION.len()..];
    let end = rest
        .find("\n## ")
        .map_or(skill.len(), |i| start + DIRECTOR_SECTION.len() + i);
    format!("{}{}", &skill[..start], &skill[end..]).into()
}

/// The `mcp__concordia__` tools a role's skills tell it to use, that the project offers.
fn skill_tools(role: &RoleFile) -> Vec<String> {
    let offered: Vec<String> = common::catalog().names().map(str::to_owned).collect();
    let skills = default_roster().skills;
    role.spec
        .skills
        .iter()
        .flat_map(|name| {
            let text = skills.iter().find(|(n, _)| n == name).map(|(_, t)| *t);
            let text = text.unwrap_or_else(|| panic!("{}: no skill {name}", role.spec.role));
            mentioned_tools(&skill_text_for(role.spec.role.as_str(), text))
        })
        .filter(|t| offered.contains(t))
        .collect()
}

#[test]
fn default_role_scopes_list_tools_by_name_not_by_glob() {
    for role in role_files() {
        let globs: Vec<&String> = role
            .spec
            .mcp_tools
            .iter()
            .filter(|t| t.contains(['*', '?', '[', '{']))
            .collect();
        assert!(
            globs.is_empty(),
            "{}: name each tool the admin grants, not {globs:?} (ADR-0073)",
            role.spec.role
        );
    }
}

#[test]
fn every_scoped_tool_is_used_by_the_role_prompt_or_its_skills() {
    for role in role_files() {
        let mut used = mentioned_tools(&role.body);
        used.extend(skill_tools(&role));
        let scope = common::catalog()
            .expand(&role.spec.mcp_tools)
            .unwrap_or_else(|e| panic!("{}: {e}", role.spec.role));
        let unused: Vec<&String> = scope.iter().filter(|t| !used.contains(t)).collect();
        assert!(
            unused.is_empty(),
            "{}: neither its prompt nor its skills use {unused:?}",
            role.spec.role
        );
    }
}

#[test]
fn every_tool_a_role_skill_tells_it_to_use_is_in_scope() {
    for role in role_files() {
        let scope = common::catalog()
            .expand(&role.spec.mcp_tools)
            .unwrap_or_else(|e| panic!("{}: {e}", role.spec.role));
        for tool in skill_tools(&role) {
            assert!(
                scope.contains(&tool),
                "{}: a preloaded skill uses mcp__concordia__{tool}, which it cannot call",
                role.spec.role
            );
        }
    }
}

/// The world-inspection tools the director gave up (ADR-0073): specialists attach evidence.
const WORLD_TOOLS: [&str; 8] = [
    "scene_info",
    "entity_get",
    "component_get",
    "query_run",
    "schema_get",
    "capture_screenshot",
    "render_stats",
    "log_tail",
];

#[test]
fn director_coordinates_with_task_team_and_history_tools_only() {
    let (_dir, roster) = roster();
    let director = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "director")
        .expect("the director is enabled");
    for tool in &director.mcp_tools {
        let coordination =
            tool.starts_with("task_") || tool.starts_with("studio_") || tool == "txn_history";
        assert!(
            coordination,
            "the director coordinates; it never calls {tool}"
        );
    }
    for tool in WORLD_TOOLS {
        assert!(
            !director.body.contains(&format!("mcp__concordia__{tool}")),
            "{tool}"
        );
    }
    for needle in [
        "mcp__concordia__task_create",
        "mcp__concordia__txn_history",
        "evidence",
    ] {
        assert!(
            director.body.contains(needle),
            "the prompt explains {needle}"
        );
    }
}

/// The animator's scope (M2 2.4.5, ADR-0073; M12 12.14 adds rigs, keys, previews and undo):
/// previews, steering, inspection, rigging, keyframing and the team tools.
const ANIMATOR_TOOLS: [&str; 39] = [
    "anim_clip_apply",
    "anim_clip_copy",
    "anim_clip_get",
    "anim_inspect",
    "anim_key_delete",
    "anim_key_get",
    "anim_key_set",
    "anim_preview",
    "anim_render",
    "asset_import",
    "asset_list",
    "capture_screenshot",
    "component_patch",
    "component_set",
    "gen_list",
    "gen_run",
    "log_tail",
    "prefab_instantiate",
    "query_run",
    "rig_apply",
    "rig_bake",
    "rig_evaluate",
    "rig_pose_apply",
    "rig_pose_save",
    "rig_validate",
    "scene_new",
    "scene_open",
    "scene_save",
    "schema_get",
    "sim_step",
    "sim_stop",
    "studio_answer",
    "studio_ask",
    "studio_questions",
    "task_claim",
    "task_comment",
    "task_get",
    "task_update",
    "txn_undo",
];

#[test]
fn animator_previews_and_steers_graphs_with_its_tools_and_skill() {
    let (_dir, roster) = roster();
    let animator = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "animator")
        .expect("the animator is enabled");
    assert_eq!(animator.mcp_tools, ANIMATOR_TOOLS);
    assert_eq!(
        animator.write,
        [
            "assets/anim/**",
            "assets/blender/**",
            "assets/models/**/*.import.ron"
        ]
    );
    assert_eq!(
        animator.skills,
        [
            "concordia-task-workflow",
            "concordia-animation-graphs",
            "concordia-rig-and-keyframe",
            "concordia-generate-mesh-blender",
            "concordia-team-comms"
        ]
    );
    for needle in [
        "mcp__concordia__anim_inspect",
        "mcp__concordia__component_patch",
        "\"world\": \"play\"",
        "\"skeleton\": true",
        "assets/anim/previews/",
        ".animgraph.ron",
        "clip_events",
        "mcp__concordia__gen_run",
    ] {
        assert!(
            animator.body.contains(needle),
            "the prompt explains {needle}"
        );
    }
    assert!(
        !animator.body.contains("Disabled in the default team"),
        "{}",
        animator.body
    );
    assert!(
        roster
            .team
            .paths
            .shared
            .iter()
            .any(|p| p == "assets/models/**/*.import.ron"),
        "the modeler and the animator share model sidecars: {:?}",
        roster.team.paths.shared
    );
}

/// The animator's role file (M12 12.14).
fn animator() -> RoleFile {
    role_files()
        .into_iter()
        .find(|r| r.spec.role.as_str() == "animator")
        .expect("the default roster has an animator")
}

/// The tools the animator's prompt and preloaded skills tell it to use.
fn animator_used_tools(file: &RoleFile) -> Vec<String> {
    let mut used = mentioned_tools(&file.body);
    used.extend(skill_tools(file));
    used
}

/// M12 12.14, 3.3's rule: every tool the animator is given exists (by name, no glob).
#[test]
fn animator_scope_names_only_existing_tools() {
    let file = animator();
    let catalog = common::catalog();
    let offered: Vec<&str> = catalog.names().collect();
    for tool in &file.spec.mcp_tools {
        assert!(
            offered.contains(&tool.as_str()),
            "animator: {tool} is not a tool a project offers"
        );
    }
    for tool in [
        "rig_validate",
        "rig_apply",
        "rig_evaluate",
        "rig_bake",
        "rig_pose_save",
        "rig_pose_apply",
        "anim_key_set",
        "anim_key_get",
        "anim_key_delete",
        "anim_preview",
        "txn_undo",
    ] {
        assert!(
            file.spec.mcp_tools.iter().any(|t| t == tool),
            "the animator rigs and keys with {tool}: {:?}",
            file.spec.mcp_tools
        );
    }
}

/// M12 12.14, ADR-0073 rule 3: each tool the animator has is one its prompt or skills use.
#[test]
fn animator_prompt_and_skills_use_every_scoped_tool() {
    let file = animator();
    let used = animator_used_tools(&file);
    let unused: Vec<&String> = file
        .spec
        .mcp_tools
        .iter()
        .filter(|t| !used.contains(t))
        .collect();
    assert!(unused.is_empty(), "animator never uses {unused:?}");
}

/// M12 12.14, ADR-0073 rule 3 the other way: each tool its prompt or skills use is in scope.
#[test]
fn animator_uses_only_scoped_tools() {
    let file = animator();
    let outside: Vec<String> = animator_used_tools(&file)
        .into_iter()
        .filter(|t| !file.spec.mcp_tools.contains(t))
        .collect();
    assert!(
        outside.is_empty(),
        "animator is told to use {outside:?}, which it cannot call"
    );
    let skill = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-rig-and-keyframe")
        .map(|(_, t)| *t)
        .expect("the concordia-rig-and-keyframe skill");
    let outside: Vec<String> = mentioned_tools(skill)
        .into_iter()
        .filter(|t| !file.spec.mcp_tools.contains(t))
        .collect();
    assert!(
        outside.is_empty(),
        "the rig skill names {outside:?}, which the animator cannot call"
    );
}

/// M12 12.14: the animator owns rigs, keyed clips and pose libraries, keeps the Blender bridge
/// for clips authored outside the engine, and brings those onto controls with `rig_bake`.
#[test]
fn animator_rigs_keys_and_bakes_with_its_tools_and_skill() {
    let file = animator();
    for needle in [
        ".rig.ron",
        ".clip.ron",
        ".poselib.ron",
        "mcp__concordia__rig_apply",
        "mcp__concordia__anim_key_set",
        "mcp__concordia__anim_preview",
        "mcp__concordia__rig_evaluate",
        "mcp__concordia__rig_bake",
        "\"to\": \"Controls\"",
        "mcp__concordia__gen_run",
        "mcp__concordia__txn_undo",
        "concordia-rig-and-keyframe",
    ] {
        assert!(file.body.contains(needle), "the prompt explains {needle}");
    }
    let never = file
        .body
        .split("## You never")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .expect("a You never section");
    assert!(
        !never.contains("rigs"),
        "rigs are the animator's now (M12): {never}"
    );
    for path in [
        "assets/anim/rigs/x.rig.ron",
        "assets/anim/clips/x.clip.ron",
        "assets/anim/poses/x.poselib.ron",
    ] {
        assert!(
            file.spec.paths.write.iter().any(|p| {
                globset::Glob::new(p)
                    .unwrap()
                    .compile_matcher()
                    .is_match(path)
            }),
            "{path}: {:?}",
            file.spec.paths.write
        );
    }
}

#[test]
fn scenes_are_shared_by_the_level_designer_and_the_tech_artist() {
    let (_dir, roster) = roster();
    assert!(
        roster.team.paths.shared.iter().any(|p| p == "scenes/**"),
        "{:?}",
        roster.team.paths.shared
    );
    // The level designer may write anything under scenes/; the tech artist only scene files.
    for (role, pattern) in [
        ("level-designer", "scenes/**"),
        ("tech-artist", "scenes/**/*.scene.ron"),
    ] {
        let found = roster
            .roles()
            .iter()
            .find(|r| r.role.as_str() == role)
            .unwrap_or_else(|| panic!("{role} is enabled"));
        assert!(
            found.write.iter().any(|p| p == pattern),
            "{role}: {:?}",
            found.write
        );
    }
}

/// The sound designer's scope (M2 2.7a.2, A1): import, wire emitters into scenes, listen, and
/// the team tools.
const SOUND_DESIGNER_TOOLS: [&str; 26] = [
    "asset_import",
    "asset_list",
    "audio_buses",
    "audio_inspect",
    "audio_play",
    "audio_render",
    "audio_stop",
    "component_get",
    "component_patch",
    "component_set",
    "entity_get",
    "gen_list",
    "gen_run",
    "log_tail",
    "query_run",
    "scene_save",
    "schema_get",
    "sim_step",
    "sim_stop",
    "studio_answer",
    "studio_ask",
    "studio_questions",
    "task_claim",
    "task_comment",
    "task_get",
    "task_update",
];

/// The composer's scope (M2 2.7a.2, A1): import music, place a music emitter, listen.
const COMPOSER_TOOLS: [&str; 22] = [
    "asset_import",
    "asset_list",
    "audio_buses",
    "audio_play",
    "audio_render",
    "audio_stop",
    "component_get",
    "component_patch",
    "component_set",
    "gen_list",
    "gen_run",
    "query_run",
    "scene_save",
    "sim_step",
    "sim_stop",
    "studio_answer",
    "studio_ask",
    "studio_questions",
    "task_claim",
    "task_comment",
    "task_get",
    "task_update",
];

#[test]
fn sound_designer_wires_and_listens_with_its_tools_and_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "sound-designer")
        .expect("the sound designer is enabled (A1)");
    assert_eq!(role.mcp_tools, SOUND_DESIGNER_TOOLS);
    assert_eq!(
        role.write,
        ["assets/sfx/**", "assets/audio/**", "scenes/**/*.scene.ron"]
    );
    assert_eq!(
        role.skills,
        [
            "concordia-task-workflow",
            "concordia-sound-design",
            "concordia-synthesize-sfx",
            "concordia-team-comms"
        ]
    );
    for needle in [
        "mcp__concordia__audio_render",
        "mcp__concordia__audio_play",
        "AudioEmitter",
        "PlayCue",
        "AnimEventCues",
        ".cue.ron",
        ".buses.ron",
        "mcp__concordia__gen_run",
    ] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
    assert!(
        !role.body.contains("Disabled in the default team"),
        "{}",
        role.body
    );
}

const UI_UX_TOOLS: [&str; 23] = [
    "asset_import",
    "asset_list",
    "capture_screenshot",
    "component_get",
    "component_patch",
    "component_set",
    "entity_get",
    "entity_spawn",
    "query_run",
    "scene_open",
    "scene_save",
    "schema_get",
    "sim_step",
    "sim_stop",
    "studio_answer",
    "studio_ask",
    "studio_questions",
    "task_claim",
    "task_comment",
    "task_get",
    "task_update",
    "txn_begin",
    "txn_commit",
];

#[test]
fn ui_ux_builds_screens_with_its_tools_and_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "ui-ux")
        .expect("the UI/UX designer is enabled (2.7b.1, D8)");
    let mut tools: Vec<&str> = role.mcp_tools.iter().map(String::as_str).collect();
    tools.sort_unstable();
    let mut want: Vec<&str> = UI_UX_TOOLS.to_vec();
    want.extend(["ui_inspect", "ui_hit_test", "input_inject"]);
    want.sort_unstable();
    assert_eq!(tools, want);
    assert_eq!(
        role.write,
        [
            "ui/**",
            "assets/ui/**",
            "assets/fonts/**",
            "scenes/**/*.scene.ron"
        ]
    );
    assert_eq!(
        role.skills,
        [
            "concordia-task-workflow",
            "concordia-ui",
            "concordia-team-comms"
        ]
    );
    for needle in [
        "mcp__concordia__ui_inspect",
        "mcp__concordia__ui_hit_test",
        "mcp__concordia__input_inject",
        "mcp__concordia__capture_screenshot",
        "UiButton",
        "UiSlider",
        "UiState",
        "UiRoot",
        "UiNode",
        "UiText",
        ".theme.ron",
        "Anchored",
        "image generator",
    ] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
    assert!(
        !role.body.contains("Disabled in the default team"),
        "{}",
        role.body
    );
}

#[test]
fn composer_brings_finished_music_with_its_tools_and_skill() {
    let (_dir, roster) = roster();
    let role = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "composer")
        .expect("the composer is enabled (A1)");
    assert_eq!(role.mcp_tools, COMPOSER_TOOLS);
    assert_eq!(role.write, ["assets/music/**", "scenes/**/*.scene.ron"]);
    assert_eq!(
        role.skills,
        [
            "concordia-task-workflow",
            "concordia-music",
            "concordia-team-comms"
        ]
    );
    for needle in [
        "mcp__concordia__audio_render",
        "Music",
        "loop_start",
        "\"stream\"",
        "mcp__concordia__gen_run",
    ] {
        assert!(role.body.contains(needle), "the prompt explains {needle}");
    }
    assert!(
        !role.body.contains("Disabled in the default team"),
        "{}",
        role.body
    );
}

/// The generators reach the roles that make content (M3 3.7c): the modeler (enabled now), the
/// animator (Blender actions), the tech artist (textures), the sound designer (effects) and the
/// composer (scores), each with the skill that uses them. VFX waits for particles (M11).
#[test]
fn content_roles_generate_with_the_gen_tools_and_their_skills() {
    let (_dir, roster) = roster();
    for (role, skill) in [
        ("modeler", "concordia-generate-mesh-blender"),
        ("animator", "concordia-generate-mesh-blender"),
        ("tech-artist", "concordia-add-material"),
        ("sound-designer", "concordia-synthesize-sfx"),
        ("composer", "concordia-music"),
    ] {
        let r = roster
            .role(role)
            .unwrap_or_else(|| panic!("{role} is enabled"));
        for tool in ["gen_list", "gen_run"] {
            assert!(
                r.mcp_tools.iter().any(|t| t == tool),
                "{role}: {:?}",
                r.mcp_tools
            );
        }
        assert!(
            r.skills.iter().any(|s| s == skill),
            "{role}: {:?}",
            r.skills
        );
        assert!(!r.body.contains("Disabled in the default team"), "{role}");
    }
    assert!(
        roster.disabled().is_empty(),
        "every default role is enabled since M11 11.12: {:?}",
        roster.disabled()
    );
}

/// The VFX artist's role file (M11 11.12).
fn vfx_artist() -> RoleFile {
    role_files()
        .into_iter()
        .find(|r| r.spec.role.as_str() == "vfx-artist")
        .expect("the default roster has a VFX artist")
}

/// M11 11.12: the VFX artist is enabled with its Sparx tools, its skill and its paths.
#[test]
fn vfx_artist_is_enabled_with_its_tools_skill_and_paths() {
    let (_dir, roster) = roster();
    let vfx = roster
        .role("vfx-artist")
        .expect("the VFX artist is enabled");
    for tool in [
        "vfx_validate",
        "vfx_stats",
        "scene_open",
        "scene_save",
        "schema_get",
        "query_run",
        "txn_begin",
        "txn_commit",
        "txn_abort",
        "component_patch",
        "sim_step",
        "sim_stop",
        "capture_screenshot",
        "asset_import",
        "studio_ask",
    ] {
        assert!(
            vfx.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            vfx.mcp_tools
        );
    }
    assert!(
        vfx.skills.iter().any(|s| s == "concordia-author-vfx"),
        "{:?}",
        vfx.skills
    );
    let file = vfx_artist();
    assert!(
        file.spec.paths.write.iter().any(|p| p == "assets/vfx/**"),
        "{:?}",
        file.spec.paths.write
    );
    assert!(
        !file
            .spec
            .paths
            .write
            .iter()
            .any(|p| p.starts_with("tests/")),
        "goldens stay with the tech artist and QA (M11 open question 3): {:?}",
        file.spec.paths.write
    );
    assert!(!file.body.contains("Disabled in the default team"));
    assert!(
        file.body.contains("mcp__concordia__studio_ask") && file.body.contains("tech artist"),
        "asks the tech artist for new materials"
    );
}

/// M11 11.12, 3.3's rule: every tool the VFX artist is given exists (by name, no glob).
#[test]
fn vfx_artist_scope_names_only_existing_tools() {
    let file = vfx_artist();
    let catalog = common::catalog();
    let offered: Vec<&str> = catalog.names().collect();
    for tool in &file.spec.mcp_tools {
        assert!(
            offered.contains(&tool.as_str()),
            "vfx-artist: {tool} is not a tool a project offers"
        );
    }
}

/// The tools the VFX artist's prompt and preloaded skills tell it to use.
fn vfx_artist_used_tools(file: &RoleFile) -> Vec<String> {
    let mut used = mentioned_tools(&file.body);
    used.extend(skill_tools(file));
    used
}

/// M11 11.12, ADR-0073 rule 3: each tool the VFX artist has is one its prompt or skills use.
#[test]
fn vfx_artist_prompt_and_skills_use_every_scoped_tool() {
    let file = vfx_artist();
    let used = vfx_artist_used_tools(&file);
    let unused: Vec<&String> = file
        .spec
        .mcp_tools
        .iter()
        .filter(|t| !used.contains(t))
        .collect();
    assert!(unused.is_empty(), "vfx-artist never uses {unused:?}");
}

/// M11 11.12, ADR-0073 rule 3 the other way: each tool its prompt or skills use is in scope.
#[test]
fn vfx_artist_uses_only_scoped_tools() {
    let file = vfx_artist();
    let skill = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-author-vfx")
        .map(|(_, t)| *t)
        .expect("the concordia-author-vfx skill");
    let mut used = mentioned_tools(&file.body);
    used.extend(mentioned_tools(skill));
    let outside: Vec<&String> = used
        .iter()
        .filter(|t| !file.spec.mcp_tools.contains(t))
        .collect();
    assert!(
        outside.is_empty(),
        "vfx-artist is told to use {outside:?}, which it cannot call"
    );
}

/// Meshlet statistics (M4 4.2 Q7) go to the roles that make and tune geometry, and no others.
#[test]
fn only_the_modeler_and_tech_artist_read_meshlet_stats() {
    let (_dir, roster) = roster();
    let mut with: Vec<&str> = roster
        .roles()
        .iter()
        .filter(|r| r.mcp_tools.iter().any(|t| t == "asset_meshlet_stats"))
        .map(|r| r.role.as_str())
        .collect();
    with.sort_unstable();
    assert_eq!(with, ["modeler", "tech-artist"]);
}

/// UV statistics (M15 15.4b) go to the same roles as meshlet statistics, and no others.
#[test]
fn only_the_modeler_and_tech_artist_read_uv_stats() {
    let (_dir, roster) = roster();
    let mut with: Vec<&str> = roster
        .roles()
        .iter()
        .filter(|r| r.mcp_tools.iter().any(|t| t == "asset_uv_stats"))
        .map(|r| r.role.as_str())
        .collect();
    with.sort_unstable();
    assert_eq!(with, ["modeler", "tech-artist"]);
}

/// Both roles that read UV statistics are told what the tool reports and its warning codes.
#[test]
fn uv_stats_roles_know_the_warning_codes() {
    let (_dir, roster) = roster();
    for role in ["modeler", "tech-artist"] {
        let file = roster
            .roles()
            .iter()
            .find(|r| r.role.as_str() == role)
            .unwrap();
        for needle in [
            "mcp__concordia__asset_uv_stats",
            "uv1_missing_but_read",
            "uvs_overlap",
            "uvs_all_zero",
        ] {
            assert!(
                file.body.contains(needle),
                "{role}'s prompt explains {needle}"
            );
        }
    }
}

/// UV layouts (M15 15.4d) go to the modeler, who paints textures over them (the tech artist's
/// tool budget is full, ADR-0073), and the modeler knows the mask's channels.
#[test]
fn the_modeler_reads_uv_layouts() {
    let (_dir, roster) = roster();
    let with: Vec<&str> = roster
        .roles()
        .iter()
        .filter(|r| r.mcp_tools.iter().any(|t| t == "asset_uv_layout"))
        .map(|r| r.role.as_str())
        .collect();
    assert_eq!(with, ["modeler"]);
    let modeler = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "modeler")
        .unwrap();
    for needle in ["mcp__concordia__asset_uv_layout", "legend", "Uv1"] {
        assert!(
            modeler.body.contains(needle),
            "the modeler's prompt explains {needle}"
        );
    }
}

/// `asset_unwrap` (M15 15.4c) goes to the modeler only (the tech artist is at its tool budget),
/// and the modeler's prompt says what it does and that it needs an open scene.
#[test]
fn only_the_modeler_unwraps_and_knows_how() {
    let (_dir, roster) = roster();
    let with: Vec<&str> = roster
        .roles()
        .iter()
        .filter(|r| r.mcp_tools.iter().any(|t| t == "asset_unwrap"))
        .map(|r| r.role.as_str())
        .collect();
    assert_eq!(with, ["modeler"]);
    let modeler = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "modeler")
        .unwrap();
    for needle in [
        "mcp__concordia__asset_unwrap",
        "uv1",
        "generate_if_missing",
        "uv_resolution",
        "undoable",
        "open scene",
    ] {
        assert!(
            modeler.body.contains(needle),
            "the modeler's prompt explains {needle}"
        );
    }
}

/// A role that can mutate with `asset_unwrap` can undo its own edit and read the history
/// (M15 15.4c, the lead's decision).
#[test]
fn the_modeler_can_undo_its_unwrap() {
    let (_dir, roster) = roster();
    let modeler = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "modeler")
        .unwrap();
    for tool in ["asset_unwrap", "txn_undo", "txn_history"] {
        assert!(
            modeler.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            modeler.mcp_tools
        );
    }
    assert!(
        modeler.body.contains("mcp__concordia__txn_undo"),
        "the modeler's prompt says how to undo"
    );
}

/// The tech artist knows the shadow cache's hint (M4 4.7b): when to use each `mobility` value,
/// and the stat that says a `Static` hint is wrong.
#[test]
fn tech_artist_knows_the_mobility_hint() {
    let (_dir, roster) = roster();
    let artist = roster
        .roles()
        .iter()
        .find(|r| r.role.as_str() == "tech-artist")
        .expect("the tech artist is enabled");
    for needle in [
        "mobility",
        "Auto",
        "Movable",
        "Static",
        "static_hint_moved",
        "pages_cached",
    ] {
        assert!(artist.body.contains(needle), "the prompt explains {needle}");
    }
}

/// The tech artist tunes GI (M9 9.9b): `render_set_gi` in its scope, the `concordia-tune-gi`
/// skill preloaded, and its prompt naming the tool and the GI views.
#[test]
fn tech_artist_tunes_gi_with_its_tool_and_skill() {
    let (_dir, roster) = roster();
    let artist = roster
        .role("tech-artist")
        .expect("the tech artist is enabled");
    for tool in ["render_set_gi", "render_stats", "capture_screenshot"] {
        assert!(
            artist.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            artist.mcp_tools
        );
    }
    assert!(
        artist.skills.iter().any(|s| s == "concordia-tune-gi"),
        "{:?}",
        artist.skills
    );
    for needle in [
        "mcp__concordia__render_set_gi",
        "concordia-tune-gi",
        "surface_cache",
    ] {
        assert!(artist.body.contains(needle), "the prompt explains {needle}");
    }
}

/// The tech artist reads shadows (M10 10.8): `render_set_shadows` in its scope, and its prompt
/// naming the transmittance view and the skill's shadows section.
#[test]
fn tech_artist_reads_shadows_with_its_tool_and_skill() {
    let (_dir, roster) = roster();
    let artist = roster
        .role("tech-artist")
        .expect("the tech artist is enabled");
    for tool in ["render_set_shadows", "component_patch", "render_stats"] {
        assert!(
            artist.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            artist.mcp_tools
        );
    }
    for needle in [
        "mcp__concordia__render_set_shadows",
        "shadow_transmittance",
        "transmittance_layers",
        "`concordia-tune-gi`'s shadows section",
    ] {
        assert!(artist.body.contains(needle), "the prompt explains {needle}");
    }
}

/// The tech artist tunes post-processing (M16 16.7b): reading, patching and undoing the camera's
/// post settings in its scope (no new tool), the `concordia-tune-post` skill preloaded, and its
/// prompt and description naming post.
#[test]
fn tech_artist_tunes_post_with_its_tools_and_skill() {
    let (_dir, roster) = roster();
    let artist = roster
        .role("tech-artist")
        .expect("the tech artist is enabled");
    for tool in [
        "component_get",
        "component_patch",
        "txn_begin",
        "txn_commit",
        "txn_undo",
        "schema_get",
        "render_stats",
        "capture_screenshot",
    ] {
        assert!(
            artist.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            artist.mcp_tools
        );
    }
    assert!(
        artist.skills.iter().any(|s| s == "concordia-tune-post"),
        "{:?}",
        artist.skills
    );
    let file = role_files()
        .into_iter()
        .find(|r| r.spec.role.as_str() == "tech-artist")
        .expect("the default roster has a tech artist");
    assert!(
        file.spec.description.contains("post-processing"),
        "{}",
        file.spec.description
    );
    for needle in [
        "concordia-tune-post",
        "post-processing",
        "mcp__concordia__component_get",
        "mcp__concordia__txn_undo",
        "Camera",
    ] {
        assert!(artist.body.contains(needle), "the prompt explains {needle}");
    }
}

/// The tech artist's M8 tools (8.10b): fracture recipes, destruction caches, garments, body
/// proxies, and `component_set` to put a `Breakable` or `WornGarment` on an entity; 8.10c: where
/// a garment's vertices are and painting its maps around them.
const TECH_ARTIST_M8_TOOLS: [&str; 15] = [
    "cloth_create",
    "cloth_inspect",
    "cloth_paint",
    "cloth_proxies",
    "cloth_set_map",
    "cloth_vertices",
    "component_set",
    "destruction_apply_strain",
    "destruction_crumble",
    "destruction_export",
    "destruction_play",
    "destruction_rebuild",
    "destruction_record",
    "fracture_generate",
    "fracture_inspect",
];

#[test]
fn tech_artist_fractures_caches_and_dresses_with_the_m8_tools_and_skills() {
    let (_dir, roster) = roster();
    let artist = roster
        .role("tech-artist")
        .expect("the tech artist is enabled");
    for tool in TECH_ARTIST_M8_TOOLS {
        assert!(
            artist.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            artist.mcp_tools
        );
    }
    for skill in ["concordia-destruction", "concordia-garments"] {
        assert!(
            artist.skills.iter().any(|s| s == skill),
            "{skill}: {:?}",
            artist.skills
        );
    }
    // The recipes, garments (with their body proxies) and exported caches the methods write.
    for path in ["breakables/**", "garments/**", "caches/**"] {
        assert!(
            artist.write.iter().any(|p| p == path),
            "{path}: {:?}",
            artist.write
        );
    }
    for needle in [
        "mcp__concordia__fracture_generate",
        "mcp__concordia__cloth_create",
        ".breakable.ron",
        ".garment.ron",
        ".proxies.ron",
        ".dcache",
    ] {
        assert!(artist.body.contains(needle), "the prompt explains {needle}");
    }
}

/// The level designer breaks set pieces in its scenes (8.10b): it reads recipes and drives
/// breakables in play, but cutting recipes, exporting caches and garments are the tech artist's.
#[test]
fn level_designer_breaks_set_pieces_with_the_destruction_tools() {
    let (_dir, roster) = roster();
    let designer = roster
        .role("level-designer")
        .expect("the level designer is enabled");
    for tool in [
        "fracture_inspect",
        "destruction_crumble",
        "destruction_apply_strain",
        "destruction_record",
        "destruction_play",
    ] {
        assert!(
            designer.mcp_tools.iter().any(|t| t == tool),
            "{tool}: {:?}",
            designer.mcp_tools
        );
        assert!(
            designer.body.contains(&format!("mcp__concordia__{tool}")),
            "the prompt shows {tool}"
        );
    }
    for tool in designer.mcp_tools.iter() {
        assert!(
            !tool.starts_with("cloth_")
                && ![
                    "fracture_generate",
                    "destruction_rebuild",
                    "destruction_export"
                ]
                .contains(&tool.as_str()),
            "{tool} is the tech artist's"
        );
    }
    for needle in ["Breakable", "Field", "anchors"] {
        assert!(
            designer.body.contains(needle),
            "the prompt explains {needle}"
        );
    }
    assert!(
        !designer.write.iter().any(|p| p.starts_with("breakables")),
        "recipes are the tech artist's: {:?}",
        designer.write
    );
}
