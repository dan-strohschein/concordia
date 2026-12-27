//! Engine skills (M3 phase 3.6): the default set, their frontmatter, and skill validation.

mod common;

use std::path::Path;

use concordia_studio::{CLAUDE_SKILL_FIELDS, Roster, SkillFile, default_roster, init};

/// The eight built-in skills the plan names (3.6), plus team comms (3.6b), animation (M2 2.4.5)
/// navigation (M2 2.5a), sound design and music (M2 2.7a.2), the sample tour (M3 3.9a), and
/// destruction and garments (M8 8.10b), tuning GI (M9 9.9b), authoring effects (M11 11.12), and
/// rigging and keyframing (M12 12.14), porting GDScript (M5 5.7), tuning post (M16 16.7b), writing
/// a plugin (M6 6.6b), and shipping a build (M19 19.9).
const PLANNED: [&str; 31] = [
    "concordia-add-material",
    "concordia-animation-graphs",
    "concordia-author-behavior",
    "concordia-author-graph",
    "concordia-author-vfx",
    "concordia-destruction",
    "concordia-director-planning",
    "concordia-fix-bug-with-replay",
    "concordia-garments",
    "concordia-generate-mesh-blender",
    "concordia-music",
    "concordia-nav-agents",
    "concordia-navigation",
    "concordia-networking",
    "concordia-port-gdscript",
    "concordia-record-replay",
    "concordia-rig-and-keyframe",
    "concordia-sample-lamplight",
    "concordia-scripting",
    "concordia-ship-build",
    "concordia-sound-design",
    "concordia-synthesize-sfx",
    "concordia-task-workflow",
    "concordia-team-comms",
    "concordia-terra-templates",
    "concordia-traffic",
    "concordia-tune-gi",
    "concordia-tune-post",
    "concordia-ui",
    "concordia-write-playtest",
    "concordia-write-plugin",
];

fn skills() -> Vec<SkillFile> {
    default_roster()
        .skills
        .iter()
        .map(|(name, text)| SkillFile::parse(name, text).unwrap_or_else(|e| panic!("{name}: {e}")))
        .collect()
}

#[test]
fn the_default_roster_ships_the_planned_skills() {
    let names: Vec<&str> = default_roster().skills.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, PLANNED);
}

#[test]
fn skill_frontmatter_uses_documented_fields_only() {
    for (name, text) in default_roster().skills {
        let yaml = text
            .strip_prefix("---\n")
            .and_then(|t| t.split_once("\n---\n"))
            .map(|(y, _)| y)
            .unwrap_or_else(|| panic!("{name}: no frontmatter"));
        for line in yaml.lines().filter(|l| !l.starts_with([' ', '#', '-'])) {
            let key = line.split(':').next().unwrap();
            assert!(CLAUDE_SKILL_FIELDS.contains(&key), "{name}: {key}");
        }
    }
}

#[test]
fn skill_descriptions_under_listing_limit() {
    for skill in skills() {
        let listed = skill.description.chars().count()
            + skill
                .when_to_use
                .as_deref()
                .map_or(0, |w| w.chars().count());
        assert!(listed <= 1536, "{}: {listed} chars", skill.name);
        assert!(
            skill.description.chars().count() >= 40,
            "{}: too vague",
            skill.name
        );
    }
}

#[test]
fn only_director_planning_is_user_invocable() {
    for (name, text) in default_roster().skills {
        let invocable = text.contains("\nuser-invocable: true\n");
        assert_eq!(invocable, *name == "concordia-director-planning", "{name}");
    }
}

#[test]
fn skills_for_tools_not_built_yet_say_so_and_name_their_phase() {
    let offered: Vec<String> = common::catalog().names().map(str::to_owned).collect();
    for skill in skills() {
        let missing: Vec<String> = mentioned_tools(&skill.body)
            .into_iter()
            .filter(|t| !offered.contains(t))
            .collect();
        if missing.is_empty() {
            assert!(
                !skill.body.contains("> **Not available yet:**"),
                "{}: every tool exists; drop the note",
                skill.name
            );
            continue;
        }
        let note = skill
            .body
            .lines()
            .find(|l| l.starts_with("> **Not available yet:**"))
            .unwrap_or_else(|| panic!("{}: names {missing:?} with no note", skill.name));
        assert!(
            note.contains("phase 3."),
            "{}: name the phase: {note}",
            skill.name
        );
        for tool in &missing {
            assert!(
                note.contains(tool.as_str()),
                "{}: the note must list {tool}",
                skill.name
            );
        }
        let needs = note.split("Until then").next().unwrap_or(note);
        for tool in &offered {
            assert!(
                !needs.contains(&format!("`{tool}`")) && !needs.contains(&format!("__{tool}`")),
                "{}: the note names {tool}, which exists; drop it from the note",
                skill.name
            );
        }
    }
}

#[test]
fn a_skill_with_an_unknown_field_or_wrong_name_is_rejected() {
    let unknown = "---\nname: concordia-x\ndescription: A skill with an unknown frontmatter field in it.\ncolour: red\n---\nBody.\n";
    let err = SkillFile::parse("concordia-x", unknown).unwrap_err();
    assert!(err.to_string().contains("colour"), "{err}");
    let renamed = "---\nname: concordia-y\ndescription: A skill whose name does not match its folder name.\n---\nBody.\n";
    let err = SkillFile::parse("concordia-x", renamed).unwrap_err();
    assert!(err.to_string().contains("concordia-x"), "{err}");
}

#[test]
fn init_writes_the_skills_and_roster_load_checks_them() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path(), Path::new("studio")).unwrap();
    for name in PLANNED {
        assert!(
            dir.path()
                .join(format!("studio/skills/{name}/SKILL.md"))
                .is_file(),
            "{name}"
        );
    }
    let skill = dir
        .path()
        .join("studio/skills/concordia-task-workflow/SKILL.md");
    let text = std::fs::read_to_string(&skill).unwrap();
    std::fs::write(&skill, text.replacen("---\n", "---\nbogus: 1\n", 1)).unwrap();
    let err = Roster::load(&dir.path().join("studio"), &common::catalog()).unwrap_err();
    assert!(err.to_string().contains("bogus"), "{err}");
}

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
fn team_comms_skill_teaches_the_caps_glossary_ids_and_when_to_ask() {
    let comms = skills()
        .into_iter()
        .find(|s| s.name == "concordia-team-comms")
        .expect("3.6b adds concordia-team-comms");
    for needle in [
        "280",
        "500",
        "## Glossary",
        "## When to ask",
        "Q-",
        "T-",
        "mcp__concordia__studio_ask",
    ] {
        assert!(comms.body.contains(needle), "missing {needle}");
    }
    assert!(
        comms.body.contains("Don't wait"),
        "asking never blocks: return to the director instead"
    );
}

/// Every `mcp__concordia__<tool> {json}` example in `text` for tools starting with `prefix`.
fn examples(text: &str, prefix: &str) -> Vec<(String, serde_json::Value)> {
    let marker = format!("mcp__concordia__{prefix}");
    text.match_indices(&marker)
        .filter_map(|(i, _)| {
            let rest = &text[i + "mcp__concordia__".len()..];
            let tool: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let after = rest[tool.len()..].trim_start_matches(' ');
            let json = after.strip_prefix('{').map(|_| balanced(after))?;
            Some((
                tool,
                serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}")),
            ))
        })
        .collect()
}

/// The `{...}` object at the start of `text`.
fn balanced(text: &str) -> &str {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        depth += match c {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        if depth == 0 {
            return &text[..=i];
        }
    }
    text
}

#[test]
fn replay_skills_use_the_real_replay_tools_and_arguments() {
    let skills = default_roster().skills;
    let mut checked = 0;
    for name in ["concordia-record-replay", "concordia-fix-bug-with-replay"] {
        let text = skills
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| *t)
            .unwrap_or_else(|| panic!("{name}"));
        for (tool, args) in examples(text, "replay_") {
            let parsed = match tool.as_str() {
                "replay_record" => {
                    serde_json::from_value::<concordia_replay::ReplayRecordParams>(args.clone())
                        .map(|_| ())
                }
                "replay_run" => {
                    serde_json::from_value::<concordia_replay::ReplayRunParams>(args.clone())
                        .map(|_| ())
                }
                other => panic!("{name}: no tool {other}"),
            };
            parsed.unwrap_or_else(|e| panic!("{name}: {tool} {args}: {e}"));
            checked += 1;
        }
    }
    assert!(
        checked >= 4,
        "the skills show how to record, stop and run ({checked} examples)"
    );
}

#[test]
fn material_skill_uses_the_real_material_tools_and_arguments() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-add-material")
        .map(|(_, t)| *t)
        .unwrap();
    let mut checked = 0;
    for (tool, args) in examples(text, "material_") {
        let parsed = match tool.as_str() {
            "material_get" => {
                serde_json::from_value::<concordia_assets::MaterialGetParams>(args.clone())
                    .map(|_| ())
            }
            "material_set" => {
                serde_json::from_value::<concordia_assets::MaterialSetParams>(args.clone())
                    .map(|_| ())
            }
            other => panic!("no tool {other}"),
        };
        parsed.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        if let Some(material) = args.get("material") {
            serde_json::from_value::<concordia_assets::Material>(material.clone())
                .unwrap()
                .validate()
                .unwrap_or_else(|e| panic!("{tool}: the example is a valid material: {e}"));
        }
        checked += 1;
    }
    assert!(
        checked >= 2,
        "the skill shows how to read and write a material ({checked} examples)"
    );
}

#[test]
fn tech_artist_knows_materials_arrive_inside_gltf_and_fbx_models() {
    let roster = default_roster();
    let skill = roster
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-add-material")
        .map(|(_, t)| *t)
        .unwrap();
    let prompt = roster
        .roles
        .iter()
        .find(|(n, _)| *n == "tech-artist")
        .map(|(_, t)| *t)
        .unwrap();
    for text in [skill, prompt] {
        for format in ["`.gltf`", "`.glb`", "`.fbx`"] {
            assert!(text.contains(format), "{format} missing");
        }
        assert!(
            text.contains("#material/<name>"),
            "imported materials are sub-assets"
        );
    }
}

/// The animation skill's text.
fn animation_skill() -> &'static str {
    default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-animation-graphs")
        .map(|(_, t)| *t)
        .expect("2.4.5 adds concordia-animation-graphs")
}

#[test]
fn animator_skill_is_available() {
    let text = animation_skill();
    assert!(
        !text.contains("Not available yet"),
        "every tool it names exists"
    );
    for needle in [
        "StateMachine(",
        "Blend2(",
        "BlendN(",
        "OneShot(",
        "TimeScale(",
        "Transition(",
        "AtEnd",
        "Auto",
        "\"travel\"",
        "\"triggers\"",
        "\"world\": \"play\"",
        "clip_events",
        "AnimEvent",
        "BoneAttachment",
        "Tweens",
        "mcp__concordia__anim_inspect",
        "\"skeleton\": true",
        "assets/anim/previews/",
        ".import.ron",
        "phase 3.7",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
    let animator = default_roster()
        .roles
        .iter()
        .find(|(n, _)| *n == "animator")
        .map(|(_, t)| concordia_studio::RoleFile::parse(t).unwrap())
        .unwrap();
    assert!(
        animator
            .spec
            .skills
            .iter()
            .any(|s| s == "concordia-animation-graphs"),
        "the animator preloads it: {:?}",
        animator.spec.skills
    );
}

/// The fenced ```ron blocks of `text`.
fn ron_blocks(text: &str) -> Vec<&str> {
    text.split("```ron\n")
        .skip(1)
        .filter_map(|rest| rest.split_once("\n```").map(|(block, _)| block))
        .collect()
}

#[test]
fn animation_skill_examples_are_real_params_and_a_valid_graph() {
    let text = animation_skill();
    let mut checked = 0;
    for (tool, args) in examples(text, "") {
        let parsed: Result<(), String> = match tool.as_str() {
            "anim_inspect" => serde_json::from_value::<concordia_anim::InspectParams>(args.clone())
                .map(|_| ())
                .map_err(|e| e.to_string()),
            "capture_screenshot" => {
                serde_json::from_value::<concordia_render::CaptureScreenshotParams>(args.clone())
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            "prefab_instantiate" => serde_json::from_value::<
                <concordia_assets::PrefabInstantiate as concordia_api::Method>::Params,
            >(args.clone())
            .map(|_| ())
            .map_err(|e| e.to_string()),
            "component_set" => component_value(&args["component"], args["value"].clone()),
            "component_patch" => {
                let mut value = serde_json::to_value(concordia_anim::AnimGraphPlayer::new(
                    "asset:0190a2b4-0000-7000-8000-000000000001"
                        .parse()
                        .unwrap(),
                ))
                .unwrap();
                merge(&mut value, &args["patch"]);
                component_value(&args["component"], value)
            }
            _ => continue,
        };
        parsed.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        checked += 1;
    }
    assert!(
        checked >= 6,
        "the skill shows inspecting, capturing, previewing and steering ({checked} examples)"
    );
    let blocks = ron_blocks(text);
    let graph = blocks
        .iter()
        .find(|b| b.contains("StateMachine("))
        .expect("a whole graph example");
    concordia_assets::read_animgraph(graph).unwrap_or_else(|e| panic!("the graph example: {e}"));
    let settings = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("settings: "))
        .and_then(|s| s.strip_suffix(','))
        .expect("a sidecar settings line");
    let settings: serde_json::Value = serde_json::from_str(settings).unwrap();
    let events = concordia_import_model::ModelSettings::from_json(&settings).unwrap();
    assert!(!events.clip_events.is_empty(), "{settings}");
}

/// Deserializes `value` as the named animation component.
fn component_value(component: &serde_json::Value, value: serde_json::Value) -> Result<(), String> {
    let result = match component.as_str() {
        Some("AnimGraphPlayer") => {
            serde_json::from_value::<concordia_anim::AnimGraphPlayer>(value).map(|_| ())
        }
        Some("BoneAttachment") => {
            serde_json::from_value::<concordia_anim::BoneAttachment>(value).map(|_| ())
        }
        Some("Tweens") => serde_json::from_value::<concordia_anim::Tweens>(value).map(|_| ()),
        other => return Err(format!("no example check for {other:?}")),
    };
    result.map_err(|e| e.to_string())
}

/// JSON merge patch (RFC 7386), as `component.patch` applies it.
fn merge(target: &mut serde_json::Value, patch: &serde_json::Value) {
    let (Some(target), Some(patch)) = (target.as_object_mut(), patch.as_object()) else {
        *target = patch.clone();
        return;
    };
    for (key, value) in patch {
        match value {
            serde_json::Value::Null => {
                target.remove(key);
            }
            _ => merge(target.entry(key).or_insert(serde_json::Value::Null), value),
        }
    }
}

#[test]
fn terra_templates_skill_crowd_example_is_a_valid_template() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-terra-templates")
        .map(|(_, t)| *t)
        .unwrap();
    let block = ron_blocks(text)
        .into_iter()
        .find(|b| b.contains("\"Crowd\""))
        .expect("a Crowd trait example");
    let doc = format!(
        "Template(\n    format: 1,\n    description: \"Skill example.\",\n    {block}\n    components: {{}},\n)\n"
    );
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_terra_sim::register(&mut registry).unwrap();
    concordia_nav::register_types(&mut registry).unwrap();
    concordia_terra_crowd::register_types(&mut registry).unwrap();
    let doc = concordia_scene::read_template(&doc, &registry)
        .unwrap_or_else(|e| panic!("the Crowd example: {e}"));
    let compiled = concordia_terra_sim::Template::from_doc("example", &doc)
        .unwrap()
        .compile(&registry)
        .unwrap_or_else(|e| panic!("the Crowd example: {e}"));
    assert_eq!(
        compiled.component_names(),
        ["CrowdAgent", "NavAgent", "Transform"]
    );
    for needle in ["NavAgent.target", "CharacterController", "`crowd`"] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

#[test]
fn terra_templates_skill_lod_examples_are_real_params_and_a_valid_template() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-terra-templates")
        .map(|(_, t)| *t)
        .unwrap();
    let mut checked = 0;
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "component_set" if args["component"] == "LodViewer" => {
                serde_json::from_value::<concordia_terra::LodViewer>(args["value"].clone())
                    .unwrap_or_else(|e| panic!("{args}: {e}"));
            }
            "terra_stats" => {
                serde_json::from_value::<concordia_api::WorldSel>(args["world"].clone())
                    .unwrap_or_else(|e| panic!("{args}: {e}"));
            }
            "capture_screenshot" => {
                serde_json::from_value::<concordia_render::CaptureScreenshotParams>(args.clone())
                    .unwrap_or_else(|e| panic!("{args}: {e}"));
            }
            _ => continue,
        }
        checked += 1;
    }
    assert!(
        checked >= 3,
        "marking a viewer and reading the buckets ({checked})"
    );
    let block = ron_blocks(text)
        .into_iter()
        .find(|b| b.contains("\"Lod\""))
        .expect("a Lod trait example");
    let doc = format!(
        "Template(\n    format: 1,\n    description: \"Skill example.\",\n    {block}\n    components: {{}},\n)\n"
    );
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_terra_sim::register(&mut registry).unwrap();
    let doc = concordia_scene::read_template(&doc, &registry)
        .unwrap_or_else(|e| panic!("the Lod example: {e}"));
    let compiled = concordia_terra_sim::Template::from_doc("example", &doc)
        .unwrap()
        .compile(&registry)
        .unwrap_or_else(|e| panic!("the Lod example: {e}"));
    assert_eq!(compiled.component_names(), ["LodProfile"]);
    let block = ron_blocks(text)
        .into_iter()
        .find(|b| b.contains("\"Representation\""))
        .expect("a Representation example");
    concordia_assets::register_types(&mut registry).unwrap();
    concordia_render::register_types(&mut registry).unwrap();
    let doc = format!(
        "Template(\n    format: 1,\n    description: \"Skill example.\",\n    traits: {{}},\n    {block}\n)\n"
    );
    let doc = concordia_scene::read_template(&doc, &registry)
        .unwrap_or_else(|e| panic!("the Representation example: {e}"));
    let compiled = concordia_terra_sim::Template::from_doc("example", &doc)
        .unwrap()
        .compile(&registry)
        .unwrap_or_else(|e| panic!("the Representation example: {e}"));
    assert_eq!(compiled.component_names(), ["Representation"]);
    for needle in ["LodViewer", "hysteresis", "`lod`", "`levels`", "`due`"] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

#[test]
fn navigation_skill_examples_are_real_params_and_components() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-navigation")
        .map(|(_, t)| *t)
        .expect("the navigation skill");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        let checked = match tool.as_str() {
            "nav_build" => {
                serde_json::from_value::<concordia_nav::NavBuildParams>(args.clone()).map(|_| ())
            }
            "nav_path" => {
                serde_json::from_value::<concordia_nav::NavPathParams>(args.clone()).map(|_| ())
            }
            "capture_screenshot" => {
                serde_json::from_value::<concordia_render::CaptureScreenshotParams>(args.clone())
                    .map(|_| ())
            }
            "component_set" => match args["component"].as_str() {
                Some("NavMeshVolume") => {
                    serde_json::from_value::<concordia_nav::NavMeshVolume>(args["value"].clone())
                        .map(|_| ())
                }
                Some("NavArea") => {
                    serde_json::from_value::<concordia_nav::NavArea>(args["value"].clone())
                        .map(|_| ())
                }
                Some("NavAreaGrid") => {
                    serde_json::from_value::<concordia_nav::NavAreaGrid>(args["value"].clone())
                        .map(|_| ())
                }
                other => panic!("no example check for {other:?}"),
            },
            _ => continue,
        };
        checked.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        seen.insert(match tool.as_str() {
            "component_set" => args["component"].as_str().unwrap().to_owned(),
            t => t.to_owned(),
        });
    }
    for needed in [
        "nav_build",
        "nav_path",
        "capture_screenshot",
        "NavMeshVolume",
        "NavArea",
        "NavAreaGrid",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
}

#[test]
fn nav_agents_skill_examples_are_real_params_and_its_mirror_matches_nav_agent() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-nav-agents")
        .map(|(_, t)| *t)
        .expect("the nav agents skill");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        let checked = match tool.as_str() {
            "nav_path" => {
                serde_json::from_value::<concordia_nav::NavPathParams>(args.clone()).map(|_| ())
            }
            "query_run" => {
                const FIELDS: [&str; 7] = [
                    "with", "without", "where", "select", "world", "limit", "cursor",
                ];
                let keys = args.as_object().expect("an object");
                assert!(
                    keys.keys().all(|k| FIELDS.contains(&k.as_str())),
                    "query_run {args}: only query.run's fields"
                );
                assert!(
                    args["with"].is_array(),
                    "query_run {args}: `with` is required"
                );
                serde_json::from_value::<concordia_api::WorldSel>(args["world"].clone()).map(|_| ())
            }
            _ => continue,
        };
        checked.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        seen.insert(tool);
    }
    for needed in ["nav_path", "query_run"] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    // The script mirrors name every field, in order (wire layouts follow fields).
    assert_eq!(
        mirror_fields(text, "NavAgent"),
        struct_fields::<concordia_nav::NavAgent>(),
        "the NavAgent mirror in the skill matches NavAgent"
    );
    assert_eq!(
        mirror_fields(text, "CrowdAgent"),
        struct_fields::<concordia_nav::CrowdAgent>(),
        "the CrowdAgent mirror in the skill matches CrowdAgent"
    );
    assert_eq!(
        mirror_fields(text, "CrowdAvoidance"),
        struct_fields::<concordia_nav::CrowdAvoidance>(),
        "the CrowdAvoidance mirror in the skill matches CrowdAvoidance"
    );
    for needle in ["CrowdState", "`crowd`", "CharacterController", "surface"] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// The field names of the script mirror `pub struct <name>` in any rust block of `text`.
fn mirror_fields<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let header = format!("pub struct {name} {{");
    let block = text
        .split("```rust")
        .skip(1)
        .filter_map(|r| r.split("```").next())
        .find(|b| b.contains(&header))
        .unwrap_or_else(|| panic!("a rust block with the {name} mirror"));
    let start = block.find(&header).unwrap();
    let body = &block[start..block[start..].find('}').map_or(block.len(), |e| start + e)];
    body.lines()
        .filter_map(|l| l.trim().strip_prefix("pub "))
        .filter_map(|l| l.split_once(':').map(|(name, _)| name.trim()))
        .collect()
}

/// The field names of reflected struct `T`, in order.
fn struct_fields<T: concordia_reflect::Reflect>() -> Vec<&'static str> {
    let info = T::type_info();
    let concordia_reflect::Shape::Struct { fields, .. } = &info.shape else {
        panic!("{} is a struct", info.name)
    };
    fields.iter().map(|f| f.name).collect()
}

#[test]
fn traffic_skill_examples_are_real_params_components_and_a_valid_template() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-traffic")
        .map(|(_, t)| *t)
        .expect("the traffic skill");
    let mut seen = std::collections::BTreeSet::new();
    let component = |name: &str, value: &serde_json::Value| -> Result<(), serde_json::Error> {
        match name {
            "Lane" => {
                serde_json::from_value::<concordia_terra_crowd::Lane>(value.clone()).map(|_| ())
            }
            "Junction" => {
                serde_json::from_value::<concordia_terra_crowd::Junction>(value.clone()).map(|_| ())
            }
            "Vehicle" => {
                serde_json::from_value::<concordia_terra_crowd::Vehicle>(value.clone()).map(|_| ())
            }
            "Name" | "Transform" => Ok(()),
            other => panic!("no example check for {other}"),
        }
    };
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "entity_spawn" => {
                for (name, value) in args["components"].as_object().expect("components") {
                    component(name, value).unwrap_or_else(|e| panic!("{name} {value}: {e}"));
                    seen.insert(name.clone());
                }
            }
            "component_set" => {
                let name = args["component"].as_str().expect("a component");
                component(name, &args["value"]).unwrap_or_else(|e| panic!("{args}: {e}"));
                seen.insert(name.to_owned());
            }
            "capture_screenshot" => {
                let p = serde_json::from_value::<concordia_render::CaptureScreenshotParams>(
                    args.clone(),
                )
                .unwrap_or_else(|e| panic!("{args}: {e}"));
                assert!(format!("{p:?}").contains("lanes"), "draws the lanes layer");
            }
            "query_run" => {
                assert!(
                    args["with"].is_array(),
                    "query_run {args}: `with` is required"
                );
                serde_json::from_value::<concordia_api::WorldSel>(args["world"].clone()).unwrap();
            }
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "Lane",
        "Junction",
        "entity_spawn",
        "component_set",
        "capture_screenshot",
        "query_run",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let block = ron_blocks(text)
        .into_iter()
        .find(|b| b.contains("\"Traffic\""))
        .expect("a Traffic trait example");
    let doc = format!(
        "Template(\n    format: 1,\n    description: \"Skill example.\",\n    {block}\n    components: {{}},\n)\n"
    );
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_terra_sim::register(&mut registry).unwrap();
    concordia_nav::register_types(&mut registry).unwrap();
    concordia_terra_crowd::register_types(&mut registry).unwrap();
    let doc = concordia_scene::read_template(&doc, &registry)
        .unwrap_or_else(|e| panic!("the Traffic example: {e}"));
    let compiled = concordia_terra_sim::Template::from_doc("example", &doc)
        .unwrap()
        .compile(&registry)
        .unwrap_or_else(|e| panic!("the Traffic example: {e}"));
    assert_eq!(compiled.component_names(), ["Transform", "Vehicle"]);
    for needle in [
        "priority",
        "next",
        "TrafficProblems",
        "`lanes`",
        "Kinematic",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

#[test]
fn nav_agents_skill_mirrors_vehicle() {
    let text = default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == "concordia-nav-agents")
        .map(|(_, t)| *t)
        .expect("the nav agents skill");
    assert_eq!(
        mirror_fields(text, "Vehicle"),
        struct_fields::<concordia_terra_crowd::Vehicle>(),
        "the Vehicle mirror in the skill matches Vehicle"
    );
    for needle in [
        "VehicleArrived",
        "VehicleRouteFailed",
        "VehicleState",
        "destination",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

fn skill(name: &str) -> &'static str {
    default_roster()
        .skills
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, t)| *t)
        .unwrap_or_else(|| panic!("the {name} skill"))
}

/// Checks an audio skill's example: the call's params, or the component it sets or spawns.
fn audio_example(tool: &str, args: &serde_json::Value) -> Vec<String> {
    let component = |name: &str, value: &serde_json::Value| {
        let ok = match name {
            "AudioEmitter" => {
                serde_json::from_value::<concordia_audio::AudioEmitter>(value.clone()).map(|_| ())
            }
            "AudioListener" => {
                serde_json::from_value::<concordia_audio::AudioListener>(value.clone()).map(|_| ())
            }
            "AnimEventCues" => {
                serde_json::from_value::<concordia_audio::AnimEventCues>(value.clone()).map(|_| ())
            }
            "Name" | "Transform" => Ok(()),
            other => panic!("no example check for {other}"),
        };
        ok.unwrap_or_else(|e| panic!("{name} {value}: {e}"));
    };
    let params =
        |r: Result<(), serde_json::Error>| r.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
    let mut seen = vec![tool.to_owned()];
    match tool {
        "audio_play" => params(
            serde_json::from_value::<concordia_audio::AudioPlayParams>(args.clone()).map(|_| ()),
        ),
        "audio_stop" => params(
            serde_json::from_value::<concordia_audio::AudioStopParams>(args.clone()).map(|_| ()),
        ),
        "audio_buses" => params(
            serde_json::from_value::<concordia_audio::AudioBusesParams>(args.clone()).map(|_| ()),
        ),
        "audio_render" => params(
            serde_json::from_value::<concordia_audio::AudioRenderParams>(args.clone()).map(|_| ()),
        ),
        "audio_inspect" => params(
            serde_json::from_value::<concordia_audio::AudioInspectParams>(args.clone()).map(|_| ()),
        ),
        "component_set" => {
            let name = args["component"].as_str().expect("a component");
            component(name, &args["value"]);
            seen.push(name.to_owned());
        }
        "entity_spawn" => {
            for (name, value) in args["components"].as_object().expect("components") {
                component(name, value);
                seen.push(name.clone());
            }
        }
        _ => {}
    }
    seen
}

#[test]
fn sound_design_skill_examples_are_real_params_components_and_a_valid_cue() {
    let text = skill("concordia-sound-design");
    assert!(
        !text.contains("Not available yet"),
        "every tool it names exists"
    );
    let seen: std::collections::BTreeSet<String> = examples(text, "")
        .iter()
        .flat_map(|(tool, args)| audio_example(tool, args))
        .collect();
    for needed in [
        "AudioEmitter",
        "AnimEventCues",
        "AudioListener",
        "audio_play",
        "audio_render",
        "audio_buses",
        "audio_inspect",
        "component_set",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let blocks = ron_blocks(text);
    let cue = blocks
        .iter()
        .find(|b| b.contains("sounds:"))
        .expect("a .cue.ron example");
    concordia_audio::read_cue(cue).unwrap_or_else(|e| panic!("{cue}: {e}"));
    let buses = blocks
        .iter()
        .find(|b| b.contains("buses:"))
        .expect("a .buses.ron example");
    concordia_audio::read_buses(buses).unwrap_or_else(|e| panic!("{buses}: {e}"));
    for needle in [
        "PlayCue",
        "StopCue",
        "\"gain_db\"",
        "loop_start",
        "max_instances",
        "spatial",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

#[test]
fn music_skill_examples_are_real_params_components_and_a_valid_cue() {
    let text = skill("concordia-music");
    assert!(
        !text.contains("Not available yet"),
        "every tool it names exists"
    );
    let seen: std::collections::BTreeSet<String> = examples(text, "")
        .iter()
        .flat_map(|(tool, args)| audio_example(tool, args))
        .collect();
    for needed in [
        "AudioEmitter",
        "audio_render",
        "audio_buses",
        "component_set",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let cue = ron_blocks(text)
        .into_iter()
        .find(|b| b.contains("sounds:"))
        .expect("a music cue");
    let cue = concordia_audio::read_cue(cue).unwrap_or_else(|e| panic!("{cue}: {e}"));
    assert!(cue.looping && cue.bus == "Music", "{cue:?}");
    for needle in ["\"stream\"", "loop_start", "loop_end", "Music", "gen_run"] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// The generator skills (M3 3.7c) show working calls; `gen_run` imports its output itself, so
/// no skill tells a role to import a generated file again.
#[test]
fn generator_skills_show_gen_run_and_never_reimport_its_output() {
    for (name, needles) in [
        (
            "concordia-synthesize-sfx",
            &["\"provider\": \"sfx\"", "gen_list"][..],
        ),
        (
            "concordia-generate-mesh-blender",
            &[
                "\"provider\": \"mesh\"",
                "\"provider\": \"blender\"",
                "SEED",
                "actions",
            ][..],
        ),
        (
            "concordia-music",
            &["\"provider\": \"music\"", "loop_from_bar"][..],
        ),
        ("concordia-add-material", &["\"provider\": \"texture\""][..]),
    ] {
        let text = skill(name);
        for needle in needles {
            assert!(text.contains(needle), "{name} explains {needle}");
        }
        for line in text.lines().filter(|l| l.contains("asset_import")) {
            assert!(
                !line.to_lowercase().contains("import it") && !line.contains("then import"),
                "{name}: gen_run already imports: {line}"
            );
        }
    }
}

#[test]
fn scripting_skill_mirrors_play_cue_and_stop_cue() {
    let text = skill("concordia-scripting");
    assert_eq!(
        mirror_fields(text, "PlayCue"),
        struct_fields::<concordia_audio::PlayCue>(),
        "the PlayCue mirror in the skill matches PlayCue"
    );
    assert_eq!(
        mirror_fields(text, "StopCue"),
        struct_fields::<concordia_audio::StopCue>(),
        "the StopCue mirror in the skill matches StopCue"
    );
    for needle in [
        "ctx.signal",
        "tick t + 1",
        "AnimEventCues",
        "sound designer",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// Checks a UI skill example: a UI component's value, or the `ui_inspect` params.
fn ui_example(tool: &str, args: &serde_json::Value) -> Vec<String> {
    let component = |name: &str, value: &serde_json::Value| {
        let v = value.clone();
        let ok = match name {
            "UiRoot" => serde_json::from_value::<concordia_ui::UiRoot>(v).map(|_| ()),
            "UiNode" => serde_json::from_value::<concordia_ui::UiNode>(v).map(|_| ()),
            "UiStyle" => serde_json::from_value::<concordia_ui::UiStyle>(v).map(|_| ()),
            "UiThemed" => serde_json::from_value::<concordia_ui::UiThemed>(v).map(|_| ()),
            "UiText" => serde_json::from_value::<concordia_ui::UiText>(v).map(|_| ()),
            "UiImage" => serde_json::from_value::<concordia_ui::UiImage>(v).map(|_| ()),
            "UiNinePatch" => serde_json::from_value::<concordia_ui::UiNinePatch>(v).map(|_| ()),
            "UiProgress" => serde_json::from_value::<concordia_ui::UiProgress>(v).map(|_| ()),
            "UiSeparator" => serde_json::from_value::<concordia_ui::UiSeparator>(v).map(|_| ()),
            "UiButton" => serde_json::from_value::<concordia_ui::UiButton>(v).map(|_| ()),
            "UiToggle" => serde_json::from_value::<concordia_ui::UiToggle>(v).map(|_| ()),
            "UiSlider" => serde_json::from_value::<concordia_ui::UiSlider>(v).map(|_| ()),
            "UiDropdown" => serde_json::from_value::<concordia_ui::UiDropdown>(v).map(|_| ()),
            "UiTabs" => serde_json::from_value::<concordia_ui::UiTabs>(v).map(|_| ()),
            "UiScroll" => serde_json::from_value::<concordia_ui::UiScroll>(v).map(|_| ()),
            "UiTooltip" => serde_json::from_value::<concordia_ui::UiTooltip>(v).map(|_| ()),
            "UiFocus" => serde_json::from_value::<concordia_ui::UiFocus>(v).map(|_| ()),
            "UiSounds" => serde_json::from_value::<concordia_ui::UiSounds>(v).map(|_| ()),
            "UiState" => serde_json::from_value::<concordia_ui::UiState>(v).map(|_| ()),
            "UiTextBox" => serde_json::from_value::<concordia_ui::UiTextBox>(v).map(|_| ()),
            "UiSpinBox" => serde_json::from_value::<concordia_ui::UiSpinBox>(v).map(|_| ()),
            "UiList" => serde_json::from_value::<concordia_ui::UiList>(v).map(|_| ()),
            "Transform" => {
                serde_json::from_value::<concordia_scene::builtin::Transform>(v).map(|_| ())
            }
            "Parent" | "Name" => Ok(()),
            other => panic!("no example check for {other}"),
        };
        ok.unwrap_or_else(|e| panic!("{name} {value}: {e}"));
    };
    let mut seen = vec![tool.to_owned()];
    match tool {
        "ui_inspect" => {
            serde_json::from_value::<concordia_ui::UiInspectParams>(args.clone())
                .unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        }
        "ui_hit_test" => {
            serde_json::from_value::<concordia_ui::UiHitTestParams>(args.clone())
                .unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        }
        "input_inject" => {
            serde_json::from_value::<concordia_input::InputInjectParams>(args.clone())
                .unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        }
        "component_set" | "component_patch" if args.get("value").is_some() => {
            let name = args["component"].as_str().expect("a component");
            component(name, &args["value"]);
            seen.push(name.to_owned());
        }
        "entity_spawn" => {
            for (name, value) in args["components"].as_object().expect("components") {
                component(name, value);
                seen.push(name.clone());
            }
        }
        _ => {}
    }
    seen
}

#[test]
fn ui_skill_examples_are_real_components_params_and_a_valid_theme() {
    let text = skill("concordia-ui");
    assert!(
        !text.contains("Not available yet"),
        "every tool it names exists"
    );
    let seen: std::collections::BTreeSet<String> = examples(text, "")
        .iter()
        .flat_map(|(tool, args)| ui_example(tool, args))
        .collect();
    for needed in [
        "UiRoot",
        "UiNode",
        "UiText",
        "UiStyle",
        "UiThemed",
        "UiImage",
        "UiNinePatch",
        "UiProgress",
        "UiSeparator",
        "UiButton",
        "UiToggle",
        "UiSlider",
        "UiDropdown",
        "UiTabs",
        "UiScroll",
        "UiTooltip",
        "UiFocus",
        "UiSounds",
        "UiTextBox",
        "UiSpinBox",
        "UiList",
        "ui_inspect",
        "ui_hit_test",
        "input_inject",
        "capture_screenshot",
        "entity_spawn",
        "component_set",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let blocks = ron_blocks(text);
    let theme = blocks
        .iter()
        .find(|b| b.contains("classes:"))
        .expect("a .theme.ron example");
    concordia_ui::read_theme(theme).unwrap_or_else(|e| panic!("{theme}: {e}"));
    for needle in [
        "Anchored",
        "Flex",
        "Grid",
        "Stack",
        "Preset",
        "canvas",
        "Keep",
        "ui_bounds",
        "Tweens",
        "image generator",
        "UiState",
        "UiPressed",
        "UiToggled",
        "UiValueChanged",
        "UiSelected",
        "ui_pointer",
        "pointer",
        "UiTextChanged",
        "UiTextSubmitted",
        "password",
        "World",
        "pixel_size",
        "clipboard",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// 2.7b.2: the gameplay programmer wires HUD values and reacts to UI signals; QA clicks through
/// menus with `ui_hit_test` and `input_inject` and checks `UiState` and the signals.
#[test]
fn gameplay_and_qa_skills_cover_the_ui() {
    let scripting = skill("concordia-scripting");
    for needle in ["UiProgress", "UiText", "UiPressed", "UiValueChanged"] {
        assert!(
            scripting.contains(needle),
            "concordia-scripting explains {needle}"
        );
    }
    let replay = skill("concordia-record-replay");
    for needle in [
        "mcp__concordia__ui_hit_test",
        "mcp__concordia__input_inject",
        "UiState",
        "UiPressed",
        "Insert",
        "Edit",
    ] {
        assert!(
            replay.contains(needle),
            "concordia-record-replay explains {needle}"
        );
    }
    for (tool, args) in examples(replay, "") {
        ui_example(&tool, &args);
    }
}

/// 2.10a (gap S1): scripts read input through `InputActions`; the skill mirrors it and
/// `ActionState` field for field, orders the reader after `input.actions`, and says what
/// consumed input looks like and that sensors see characters.
#[test]
fn scripting_skill_reads_input_through_input_actions() {
    let text = skill("concordia-scripting");
    assert_eq!(
        mirror_fields(text, "InputActions"),
        struct_fields::<concordia_input::InputActions>(),
        "the InputActions mirror in the skill matches InputActions"
    );
    assert_eq!(
        mirror_fields(text, "ActionState"),
        struct_fields::<concordia_input::ActionState>(),
        "the ActionState mirror in the skill matches ActionState"
    );
    for needle in [
        "after(\"input.actions\")",
        "Phase::PrePhysics",
        "released",
        "ContactBegan",
        "CharacterMotion",
    ] {
        assert!(
            text.contains(needle),
            "concordia-scripting explains {needle}"
        );
    }
}

/// The playtest skills (M3 3.2b) show the real `assert_eval` params, every assertion in them
/// parses, and the suite example is a valid `.playtest.ron` whose assertions parse; QA and the
/// level designer preload the playtest skill and have the tool, and the gameplay programmer has
/// it for its fix skill.
#[test]
fn playtest_skills_use_the_real_assert_tool_assertions_and_suite_format() {
    let mut checked = 0;
    for name in ["concordia-write-playtest", "concordia-fix-bug-with-replay"] {
        for (tool, args) in examples(skill(name), "assert_") {
            assert_eq!(tool, "assert_eval", "{name}");
            let params: concordia_replay::AssertEvalParams = serde_json::from_value(args.clone())
                .unwrap_or_else(|e| panic!("{name}: {args}: {e}"));
            for text in &params.assertions {
                concordia_assert::parse(text).unwrap_or_else(|e| panic!("{name}: {text}: {e}"));
            }
            checked += 1;
        }
    }
    assert!(
        checked >= 3,
        "live, scenario and replay examples ({checked})"
    );
    let suites = ron_blocks(skill("concordia-write-playtest"));
    assert_eq!(suites.len(), 1, "one suite example");
    let suite: concordia_replay::Playtest = concordia_scene::read_document(suites[0]).unwrap();
    for text in &suite.assertions {
        concordia_assert::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    }
    let roster = default_roster();
    for (role, preloads) in [
        ("qa-playtester", true),
        ("level-designer", true),
        ("gameplay-programmer", false),
    ] {
        let file = roster
            .roles
            .iter()
            .find(|(n, _)| *n == role)
            .map(|(_, t)| *t)
            .unwrap();
        assert!(file.contains("\"assert_eval\""), "{role} has assert_eval");
        assert_eq!(
            file.contains("\"concordia-write-playtest\""),
            preloads,
            "{role}"
        );
    }
}

/// The Lamplight tour (M3 3.9a) names real files: every `examples/m2-lamplight/…` path it gives
/// exists in the repository, and it covers both modules, the scene builder and the gate.
#[test]
fn sample_lamplight_tour_names_real_files() {
    let text = skill("concordia-sample-lamplight");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let paths: Vec<&str> = text
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|p| p.starts_with("examples/m2-lamplight/") || p.starts_with("tests/"))
        .collect();
    assert!(paths.len() >= 8, "{paths:?}");
    for path in &paths {
        assert!(
            root.join(path).exists(),
            "the tour names {path}, which doesn't exist"
        );
    }
    for needle in [
        "lamplight-rules",
        "lamplight-fog",
        "build_town.py",
        "tests/gates/m2_lamplight.rs",
        "just play-sample",
    ] {
        assert!(text.contains(needle), "the tour covers {needle}");
    }
}

/// After a fix, `assert_eval` refuses a replay recorded on the old build (its module differs), so
/// the fix-bug skill re-blesses the replay on the new build before asserting over it (found by
/// the M3 gate's QA-style test).
#[test]
fn fix_bug_skill_reblesses_the_replay_before_asserting_the_fix() {
    let text = skill("concordia-fix-bug-with-replay");
    let prove = text
        .lines()
        .find(|l| l.contains("**Prove it.**"))
        .expect("a Prove it step");
    for needle in [
        "\"mode\": \"resimulate\"",
        "\"update\": true",
        "\"force\": true",
        "assert_eval",
    ] {
        assert!(prove.contains(needle), "Prove it shows {needle}: {prove}");
    }
}

/// Found by the M3 live gate's re-run: QA proved a fix with a 90-tick replay of a
/// `within 600 ticks` assertion, which ends `undecided` on the old build and proves nothing.
/// Every skill that records evidence says to cover the assertion's whole window.
#[test]
fn evidence_replays_cover_the_assertions_whole_window() {
    for name in [
        "concordia-record-replay",
        "concordia-write-playtest",
        "concordia-fix-bug-with-replay",
    ] {
        let rule = skill(name)
            .lines()
            .find(|l| l.contains("whole window"))
            .unwrap_or_else(|| panic!("{name}: say to record the assertion's whole window"));
        assert!(
            rule.contains("`undecided`") && rule.contains("600"),
            "{name}: say why, with the 600-tick example: {rule}"
        );
    }
}

/// Checks a `query_run` example: only `query.run`'s fields, `with` given, a real world.
fn query_example(args: &serde_json::Value) {
    const FIELDS: [&str; 7] = [
        "with", "without", "where", "select", "world", "limit", "cursor",
    ];
    let keys = args.as_object().expect("an object");
    assert!(
        keys.keys().all(|k| FIELDS.contains(&k.as_str())),
        "query_run {args}: only query.run's fields"
    );
    assert!(
        args["with"].is_array(),
        "query_run {args}: `with` is required"
    );
    serde_json::from_value::<concordia_api::WorldSel>(args["world"].clone())
        .unwrap_or_else(|e| panic!("query_run {args}: {e}"));
}

/// Parses `value` as `T`, naming the example on failure.
fn parses<T: serde::de::DeserializeOwned>(what: &str, value: &serde_json::Value) {
    serde_json::from_value::<T>(value.clone()).unwrap_or_else(|e| panic!("{what} {value}: {e}"));
}

#[test]
fn destruction_skill_examples_are_real_params_and_components() {
    use concordia_destruction as d;
    let text = skill("concordia-destruction");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "fracture_generate" => {
                parses::<concordia_fracture::FractureGenerateParams>(&tool, &args);
                let path = args["path"].as_str().unwrap();
                assert!(
                    path.starts_with("breakables/") && path.ends_with(".breakable.ron"),
                    "{path}"
                );
                seen.insert(format!("{:?}", args["pattern"].as_object().unwrap().keys()));
            }
            "fracture_inspect" => parses::<concordia_fracture::FractureInspectParams>(&tool, &args),
            "destruction_crumble" => parses::<d::CrumbleParams>(&tool, &args),
            "destruction_apply_strain" => parses::<d::ApplyStrainParams>(&tool, &args),
            "destruction_record" => parses::<d::CacheRecordParams>(&tool, &args),
            "destruction_play" => parses::<d::CachePlayParams>(&tool, &args),
            "destruction_rebuild" => parses::<d::CacheRebuildParams>(&tool, &args),
            "destruction_export" => {
                parses::<d::CacheExportParams>(&tool, &args);
                let path = args["path"].as_str().unwrap();
                assert!(
                    path.starts_with("caches/") && path.ends_with(".dcache"),
                    "{path}"
                );
            }
            "component_set" => {
                let name = args["component"].as_str().expect("a component");
                match name {
                    "Breakable" => parses::<d::Breakable>(name, &args["value"]),
                    "Field" => parses::<d::Field>(name, &args["value"]),
                    other => panic!("no example check for {other}"),
                }
                seen.insert(name.to_owned());
            }
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args)
            }
            "query_run" => query_example(&args),
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "fracture_generate",
        "fracture_inspect",
        "destruction_crumble",
        "destruction_apply_strain",
        "destruction_record",
        "destruction_play",
        "destruction_rebuild",
        "destruction_export",
        "Breakable",
        "Field",
        "capture_screenshot",
        "query_run",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    // Every pattern is shown (in a call or alone, as `{"Name": {...}}`) and parses as a real one,
    // so an agent never guesses a variant's fields.
    for pattern in ["Uniform", "Clustered", "Radial", "Slices", "Bricks"] {
        for (i, _) in text.match_indices(&format!("`{{\"{pattern}\": ")) {
            let json = balanced(&text[i + 1..]);
            parses::<concordia_fracture::Pattern>(pattern, &serde_json::from_str(json).unwrap());
            seen.insert(format!("\"{pattern}\""));
        }
        assert!(
            seen.iter().any(|s| s.contains(&format!("\"{pattern}\""))),
            "the skill shows the {pattern} pattern: {seen:?}"
        );
    }
    for needle in [
        "anchors",
        "Fragment",
        "stale",
        "live_at",
        "replay_record",
        "Crumble",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

#[test]
fn garments_skill_examples_are_real_params_and_components() {
    use concordia_cloth as c;
    let text = skill("concordia-garments");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "cloth_create" => {
                parses::<c::ClothCreateParams>(&tool, &args);
                let path = args["path"].as_str().unwrap();
                assert!(
                    path.starts_with("garments/") && path.ends_with(".garment.ron"),
                    "{path}"
                );
            }
            "cloth_inspect" => parses::<c::ClothInspectParams>(&tool, &args),
            "cloth_vertices" => parses::<c::ClothVerticesParams>(&tool, &args),
            "cloth_paint" => {
                parses::<c::ClothPaintParams>(&tool, &args);
                seen.insert(args["map"].as_str().unwrap().to_owned());
            }
            "cloth_set_map" => {
                parses::<c::ClothSetMapParams>(&tool, &args);
                seen.insert(args["map"].as_str().unwrap().to_owned());
            }
            "cloth_proxies" => {
                parses::<c::ClothProxiesParams>(&tool, &args);
                let path = args["path"].as_str().unwrap();
                assert!(
                    path.starts_with("garments/") && path.ends_with(".proxies.ron"),
                    "{path}"
                );
            }
            "component_set" => {
                let name = args["component"].as_str().expect("a component");
                match name {
                    "WornGarment" => parses::<c::WornGarment>(name, &args["value"]),
                    "ClothWind" => parses::<c::ClothWind>(name, &args["value"]),
                    other => panic!("no example check for {other}"),
                }
                seen.insert(name.to_owned());
            }
            "query_run" => {
                query_example(&args);
                if args["select"].to_string().contains("ClothStatus") {
                    seen.insert("ClothStatus".to_owned());
                }
            }
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args)
            }
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "cloth_create",
        "cloth_inspect",
        "cloth_set_map",
        "cloth_proxies",
        "cloth_vertices",
        "cloth_paint",
        "max_distance",
        "WornGarment",
        "ClothWind",
        "ClothStatus",
        "query_run",
        "capture_screenshot",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    for needle in [
        "skinned",
        "max_from_skin",
        "PerVertex",
        "Uniform",
        "anchors",
        "solver",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// M9 9.9b (9.9c: `radiance_cache`): the GI skill's calls are real params, it shows every tier and GI view mode, and it
/// says how to read GI's report and its passes' costs.
#[test]
fn tune_gi_skill_examples_are_real_params_and_show_every_tier_and_view() {
    let text = skill("concordia-tune-gi");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "render_set_gi" => {
                parses::<concordia_render::gi::RenderSetGiParams>(&tool, &args);
                if let Some(tier) = args["tier"].as_str() {
                    seen.insert(format!("tier {tier}"));
                }
            }
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args);
                if let Some(mode) = args["view_mode"].as_str() {
                    seen.insert(format!("view {mode}"));
                }
            }
            "render_stats" => parses::<concordia_render::RenderStatsParams>(&tool, &args),
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "render_set_gi",
        "capture_screenshot",
        "render_stats",
        "tier medium",
        "tier high",
        "view surface_cache",
        "view cards",
        "view distance_fields",
        "view screen_gather",
        "view gi_only",
        "view radiance_cache",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    for needle in [
        "low",
        "epic",
        "gi_tier",
        "requested_tier",
        "tier_reason",
        "missing",
        "stale",
        "update_lag",
        "perf_mode",
        "gi.gather",
        "gi.reflect",
        "magenta",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// M10 10.8: the lighting skill's shadows section: its calls are real params, it shows the shadow
/// views, every `shadows.<counter>` it names is a real `render.stats.shadows` field, and it says
/// when to mark meshes `Movable` and when to try SMRT.
#[test]
fn tune_gi_skill_teaches_shadows_with_real_params_and_counters() {
    use concordia_reflect::Reflect;
    let text = skill("concordia-tune-gi");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "render_set_shadows" => {
                parses::<concordia_render::vsm::RenderSetShadowsParams>(&tool, &args);
                seen.insert(format!("technique {}", args["technique"].as_str().unwrap()));
            }
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args);
                if let Some(mode) = args["view_mode"].as_str() {
                    seen.insert(format!("view {mode}"));
                }
            }
            "component_patch" => {
                assert_eq!(args["component"], "MeshRenderer", "{args}");
                seen.insert(format!("mobility {}", args["patch"]["mobility"]));
            }
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "render_set_shadows",
        "technique csm",
        "technique vsm",
        "view shadow_mask",
        "view shadow_transmittance",
        "view vsm_cache",
        "mobility \"Movable\"",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let schema = concordia_reflect::schema_for(concordia_render::vsm::ShadowStats::type_info());
    let fields = schema["properties"].as_object().expect("a struct");
    let named: Vec<&str> = text
        .match_indices("shadows.")
        .map(|(i, _)| {
            let rest = &text[i + "shadows.".len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_lowercase() || c == '_'))
                .unwrap_or(rest.len());
            &rest[..end]
        })
        .filter(|name| !name.is_empty())
        .collect();
    for name in &named {
        assert!(
            fields.contains_key(*name),
            "shadows.{name} is not a counter"
        );
    }
    for needed in [
        "technique",
        "reason",
        "pages_invalidated",
        "pages_dynamic",
        "static_hint_moved",
        "local_lights_dropped",
        "local_lights_unshadowed_by_fallback",
        "transmittance_layers",
        "view_tables",
        "cascades",
    ] {
        assert!(named.contains(&needed), "the skill reads shadows.{needed}");
    }
    for needle in [
        "Movable",
        "SMRT",
        "if available",
        "vsm.render",
        "shadow layer",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// `patch` merged into a default `Camera`: it must stay a valid camera whose post settings
/// pass their own validation. Returns the camera.
fn patched_camera(patch: &serde_json::Value) -> concordia_render::Camera {
    let mut value = serde_json::to_value(concordia_render::Camera::default()).unwrap();
    concordia_api::merge_patch(&mut value, patch);
    let camera: concordia_render::Camera =
        serde_json::from_value(value).unwrap_or_else(|e| panic!("Camera patch {patch}: {e}"));
    let checks = [
        camera.bloom.validate().map_err(|e| e.to_string()),
        camera.exposure.validate().map_err(|e| e.to_string()),
        camera.depth_of_field.validate().map_err(|e| e.to_string()),
        camera.motion_blur.validate().map_err(|e| e.to_string()),
        camera.grading.validate().map_err(|e| e.to_string()),
        camera.lens.validate().map_err(|e| e.to_string()),
    ];
    for check in checks {
        check.unwrap_or_else(|e| panic!("Camera patch {patch}: {e}"));
    }
    camera
}

/// Checks a core tool's example `args` against the method's reflected params (`tool` is the MCP
/// name, e.g. `component_patch` for `component.patch`).
fn core_params(tool: &str, args: &serde_json::Value) {
    let method = concordia_api::methods()
        .iter()
        .find(|m| m.tool_name() == tool)
        .unwrap_or_else(|| panic!("{tool} is not a core method"));
    let mut args = args.clone();
    if args["entity"].as_str().is_some_and(|e| e.starts_with('<')) {
        // The skill's placeholder for the camera's id.
        args["entity"] = "01a225f1-8405-71d2-b01e-d6fedcd184df".into();
    }
    concordia_reflect::validate_json(&args, method.params)
        .unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
}

/// M16 16.7b: the post skill reads and changes the camera's post settings with real params, in a
/// transaction it can undo; every `Camera` patch it shows is valid; it names post's view modes and
/// `render_stats`' post block, and gives Unreal-matching values.
#[test]
fn tune_post_skill_examples_are_real_params_and_valid_camera_patches() {
    let text = skill("concordia-tune-post");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "component_get" => {
                core_params(&tool, &args);
                assert_eq!(args["component"], "Camera", "{args}");
            }
            "component_patch" => {
                core_params(&tool, &args);
                assert_eq!(args["component"], "Camera", "{args}");
                let camera = patched_camera(&args["patch"]);
                for key in args["patch"].as_object().expect("an object patch").keys() {
                    seen.insert(format!("patch {key}"));
                }
                if matches!(
                    camera.exposure.mode,
                    concordia_render::ExposureMode::Auto(_)
                ) {
                    seen.insert("auto exposure".to_owned());
                }
            }
            "schema_get" | "txn_begin" | "txn_commit" | "txn_undo" => core_params(&tool, &args),
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args)
            }
            "render_stats" => parses::<concordia_render::RenderStatsParams>(&tool, &args),
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "component_get",
        "component_patch",
        "schema_get",
        "txn_begin",
        "txn_undo",
        "capture_screenshot",
        "render_stats",
        "patch bloom",
        "patch exposure",
        "auto exposure",
        "patch grading",
        "patch depth_of_field",
        "patch motion_blur",
        "patch lens",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    for needle in [
        "mcp__concordia__txn_commit",
        "\"view_mode\": \"bloom\"",
        "\"view_mode\": \"coc\"",
        "\"view_mode\": \"exposure_histogram\"",
        "frame.post",
        "line_ms",
        "gpu_ms",
        "0.8 ms",
        "post.bloom",
        "perf_mode",
        "low_percent",
        "high_percent",
        "stops",
        "−1",
        "aperture",
        "never changes the exposure",
        "lut_intensity",
        "Unreal",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// M11 11.12: the effects skill's calls are real params, its effect and module examples are
/// valid, it names every built-in module and data interface, and it teaches the loop and budgets.
#[test]
fn author_vfx_skill_examples_are_real_params_a_valid_effect_and_module() {
    use concordia_sparx::engine::{VfxEffect, VfxStatsParams, VfxValidateParams};
    let text = skill("concordia-author-vfx");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "vfx_validate" => parses::<VfxValidateParams>(&tool, &args),
            "vfx_stats" => parses::<VfxStatsParams>(&tool, &args),
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args);
                if let Some(mode) = args["view_mode"].as_str() {
                    seen.insert(format!("view {mode}"));
                }
            }
            "asset_import" => parses::<concordia_assets::AssetImportParams>(&tool, &args),
            "entity_spawn" => parses::<VfxEffect>(&tool, &args["components"]["VfxEffect"]),
            "component_set" => {
                assert_eq!(args["component"], "VfxEffect", "{args}");
                parses::<VfxEffect>(&tool, &args["value"]);
            }
            "component_patch" => assert_eq!(args["component"], "VfxEffect", "{args}"),
            "sim_step" => assert!(args["ticks"].is_u64(), "sim_step {args}"),
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
        "vfx_validate",
        "vfx_stats",
        "capture_screenshot",
        "asset_import",
        "entity_spawn",
        "component_set",
        "component_patch",
        "sim_step",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let mut effects = 0;
    let mut modules = 0;
    for block in ron_blocks(text) {
        if block.starts_with("Effect(") {
            concordia_sparx::read_effect_with(block, &concordia_sparx::NoAssetModules)
                .unwrap_or_else(|e| panic!("{block}\n{e:#?}"));
            effects += 1;
        } else if block.starts_with("ModuleDescriptor(") {
            concordia_sparx::module::read_module(block)
                .unwrap_or_else(|e| panic!("{block}\n{e:#?}"));
            modules += 1;
        }
    }
    assert!(effects >= 1 && modules >= 1, "an effect and a module");
    let slang: Vec<&str> = text
        .split("```slang\n")
        .skip(1)
        .filter_map(|rest| rest.split_once("\n```").map(|(block, _)| block))
        .collect();
    assert!(!slang.is_empty(), "a module's Slang");
    for source in slang {
        let lints = concordia_sparx::contract::lint_module_source("skill.slang", source);
        assert!(lints.is_empty(), "{source}\n{lints:#?}");
    }
    for module in concordia_sparx::module::BUILTIN_MODULES {
        assert!(
            text.contains(&format!("`{}`", module.name)),
            "the skill lists the built-in {}",
            module.name
        );
    }
    for name in concordia_sparx::interface::InterfaceRegistry::builtins().names() {
        assert!(
            text.contains(&format!("`{name}`")),
            "the skill lists the interface {name}"
        );
    }
    for needle in [
        "lighting",
        "max_gap",
        "sparx_random",
        "emitter-relative",
        "Random(",
        "Curve(",
        "Bind(",
        "VfxBurst",
        "SdfClipmap",
        "vfx_overdraw",
        "dropped",
        "gpu_us",
        "sparx.simulate",
        "sparx.sort",
        "perf_mode",
        "max_catch_up_ticks",
        "counts_frame",
        "mcp__concordia__studio_ask",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// M12 12.14: the rig skill's calls are real params, its rig, clip and pose library are valid,
/// and it teaches the format, the unit catalogue, the loop, baking and poses.
#[test]
fn rig_and_keyframe_skill_examples_are_real_params_and_a_valid_rig() {
    use concordia_rig::engine as rig;
    let text = skill("concordia-rig-and-keyframe");
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(text, "") {
        match tool.as_str() {
            "rig_validate" => parses::<rig::RigValidateParams>(&tool, &args),
            "rig_apply" => parses::<rig::RigApplyParams>(&tool, &args),
            "rig_evaluate" => parses::<rig::RigEvaluateParams>(&tool, &args),
            "rig_bake" => parses::<rig::RigBakeParams>(&tool, &args),
            "rig_pose_save" => parses::<rig::RigPoseSaveParams>(&tool, &args),
            "rig_pose_apply" => parses::<rig::RigPoseApplyParams>(&tool, &args),
            "anim_key_set" => parses::<concordia_anim::KeySetParams>(&tool, &args),
            "anim_key_get" => parses::<concordia_anim::KeyGetParams>(&tool, &args),
            "anim_key_delete" => parses::<concordia_anim::KeyDeleteParams>(&tool, &args),
            "anim_preview" => parses::<concordia_anim::PreviewParams>(&tool, &args),
            "capture_screenshot" => {
                parses::<concordia_render::CaptureScreenshotParams>(&tool, &args);
                assert!(args["rig"].is_object(), "a capture shows the rig: {args}");
            }
            "asset_import" => parses::<concordia_assets::AssetImportParams>(&tool, &args),
            "component_set" => match args["component"].as_str() {
                Some("RigInstance") => parses::<rig::RigInstance>(&tool, &args["value"]),
                Some("RigClipPlayer") => parses::<rig::RigClipPlayer>(&tool, &args["value"]),
                other => panic!("no example check for {other:?}"),
            },
            "component_patch" => {
                assert_eq!(args["component"], "RigInstance", "{args}");
                let rig = "asset:0190a2b4-0000-7000-8000-000000000001"
                    .parse()
                    .unwrap();
                let mut value = serde_json::to_value(rig::RigInstance::new(rig)).unwrap();
                merge(&mut value, &args["patch"]);
                parses::<rig::RigInstance>(&tool, &value);
            }
            "txn_undo" => {}
            _ => continue,
        }
        seen.insert(tool);
    }
    for needed in [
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
        "capture_screenshot",
        "asset_import",
        "component_set",
        "txn_undo",
    ] {
        assert!(seen.contains(needed), "the skill shows {needed}: {seen:?}");
    }
    let blocks = ron_blocks(text);
    let rigs: Vec<&&str> = blocks.iter().filter(|b| b.starts_with("Rig(")).collect();
    assert!(!rigs.is_empty(), "a whole rig example");
    for block in rigs {
        concordia_rig::read_rig(block).unwrap_or_else(|e| panic!("{block}\n{e:#?}"));
    }
    let clip = blocks
        .iter()
        .find(|b| b.starts_with("Clip("))
        .expect("a whole clip example");
    concordia_anim::read_clip(clip).unwrap_or_else(|e| panic!("{clip}\n{e:#?}"));
    let library = blocks
        .iter()
        .find(|b| b.starts_with("PoseLibrary("))
        .expect("a whole pose library example");
    concordia_rig::pose_library::read_pose_library(library)
        .unwrap_or_else(|e| panic!("{library}\n{e:#?}"));
    assert!(
        text.contains(concordia_rig::engine::UNIT_CATALOGUE_URI),
        "the skill points at the unit catalogue"
    );
    for needle in [
        ".rig.ron",
        ".clip.ron",
        ".poselib.ron",
        "forward",
        "backward",
        "setup",
        "TwoBoneIk",
        "FabrikIk",
        "LookAt",
        "SetBone",
        "SetControlFromBone",
        "\"to\": \"Bones\"",
        "\"to\": \"Controls\"",
        "\"mirror\": true",
        "RigClipPlayer",
        "Presentation",
        "Simulation",
        "reach_error",
        "## When to bake",
        "## When to use a pose",
    ] {
        assert!(text.contains(needle), "the skill explains {needle}");
    }
}

/// M12 R20: rig content stays in its own skill; the graph skill only points to it.
#[test]
fn animation_graphs_skill_keeps_rig_content_out() {
    let text = animation_skill();
    for rig_only in [
        "mcp__concordia__rig_",
        "mcp__concordia__anim_key_",
        "mcp__concordia__anim_preview",
        ".rig.ron",
        "TwoBoneIk",
    ] {
        assert!(
            !text.contains(rig_only),
            "{rig_only} belongs in concordia-rig-and-keyframe (R20)"
        );
    }
}

/// M5 5.7: every translate example in the GDScript porting skill is a real call.
#[test]
fn port_gdscript_skill_examples_are_real_params() {
    use concordia_translate::methods as m;
    let mut seen = std::collections::BTreeSet::new();
    for (tool, args) in examples(skill("concordia-port-gdscript"), "translate_") {
        let checked = match tool.as_str() {
            "translate_list" => {
                serde_json::from_value::<m::TranslateListParams>(args.clone()).map(|_| ())
            }
            "translate_inspect" => {
                serde_json::from_value::<m::TranslateInspectParams>(args.clone()).map(|_| ())
            }
            "translate_map" => {
                serde_json::from_value::<m::TranslateMapParams>(args.clone()).map(|_| ())
            }
            "translate_scaffold" => {
                serde_json::from_value::<m::TranslateScaffoldParams>(args.clone()).map(|_| ())
            }
            "translate_verify" => {
                serde_json::from_value::<m::TranslateVerifyParams>(args.clone()).map(|_| ())
            }
            "translate_mark" => {
                serde_json::from_value::<m::TranslateMarkParams>(args.clone()).map(|_| ())
            }
            other => panic!("no example check for {other}"),
        };
        checked.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        seen.insert(tool);
    }
    for verb in ["list", "inspect", "map", "scaffold", "verify", "mark"] {
        assert!(
            seen.contains(&format!("translate_{verb}")),
            "the skill shows translate_{verb}: {seen:?}"
        );
    }
}
