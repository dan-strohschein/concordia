//! Repository conventions, checked on every `just test`.

use concordia_tests::{read_repo_file, repo_root, toml_at, tracked_files};
use regex::Regex;

fn toolchain_channel() -> String {
    let doc = toml_at("rust-toolchain.toml");
    doc["toolchain"]["channel"]
        .as_str()
        .expect("channel is a string")
        .to_owned()
}

fn workspace_package() -> toml::Table {
    let doc = toml_at("Cargo.toml");
    doc["workspace"]["package"]
        .as_table()
        .expect("[workspace.package]")
        .clone()
}

fn member_manifests() -> Vec<std::path::PathBuf> {
    let crates = std::fs::read_dir(repo_root().join("crates")).expect("crates/ exists");
    let mut manifests: Vec<_> = crates
        .filter_map(Result::ok)
        .map(|e| e.path().join("Cargo.toml"))
        .filter(|p| p.is_file())
        .collect();
    manifests.push(repo_root().join("tests/Cargo.toml"));
    manifests
}

fn gitignore_lines() -> Vec<String> {
    read_repo_file(".gitignore")
        .lines()
        .map(str::trim)
        .map(str::to_owned)
        .collect()
}

#[test]
fn rust_toolchain_pins_exact_stable_version() {
    let channel = toolchain_channel();
    assert!(
        Regex::new(r"^1\.\d+\.\d+$").unwrap().is_match(&channel),
        "channel {channel}"
    );
    let doc = toml_at("rust-toolchain.toml");
    let list = |key: &str| doc["toolchain"][key].as_array().expect(key).clone();
    assert!(
        list("components")
            .iter()
            .any(|c| c.as_str() == Some("rustfmt"))
    );
    assert!(
        list("components")
            .iter()
            .any(|c| c.as_str() == Some("clippy"))
    );
    assert!(
        list("targets")
            .iter()
            .any(|t| t.as_str() == Some("wasm32-wasip2"))
    );
}

#[test]
fn workspace_rust_version_matches_toolchain_pin() {
    let rust_version = workspace_package()["rust-version"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        toolchain_channel().starts_with(&rust_version),
        "{rust_version} vs pin"
    );
}

#[test]
fn workspace_uses_edition_2024_and_resolver_3() {
    let doc = toml_at("Cargo.toml");
    assert_eq!(doc["workspace"]["resolver"].as_str(), Some("3"));
    assert_eq!(workspace_package()["edition"].as_str(), Some("2024"));
}

#[test]
fn every_crate_inherits_workspace_package_fields() {
    for path in member_manifests() {
        let doc: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let package = doc["package"].as_table().unwrap();
        for field in ["edition", "license", "rust-version"] {
            assert_eq!(
                package[field]["workspace"].as_bool(),
                Some(true),
                "{field} in {}",
                path.display()
            );
        }
        assert_eq!(
            doc["lints"]["workspace"].as_bool(),
            Some(true),
            "{}",
            path.display()
        );
    }
}

#[test]
fn every_crate_name_uses_concordia_prefix() {
    let crates = std::fs::read_dir(repo_root().join("crates")).unwrap();
    for entry in crates.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(
            name.starts_with("concordia-") || name.ends_with("-sys"),
            "bad crate name {name}"
        );
    }
}

#[test]
fn gitignore_excludes_build_outputs() {
    let lines = gitignore_lines();
    for required in [
        "/target",
        ".concordia/",
        "node_modules/",
        ".claude/settings.local.json",
        // The temporary copies Claude Code writes while saving it (one reached a commit in M8 8.14).
        ".claude/settings.local.json.tmp.*",
        ".DS_Store",
    ] {
        assert!(lines.iter().any(|l| l == required), "missing {required}");
    }
}

#[test]
fn cargo_lock_is_committed_not_ignored() {
    assert!(repo_root().join("Cargo.lock").is_file());
    assert!(!gitignore_lines().iter().any(|l| l.contains("Cargo.lock")));
}

#[test]
fn private_dir_is_gitignored() {
    assert!(gitignore_lines().iter().any(|l| l == "/private/"));
}

#[test]
fn no_home_paths_in_tracked_files() {
    let home_path = Regex::new(r"/Users/[A-Za-z0-9_]|/home/[a-z]").unwrap();
    for file in tracked_files() {
        let Ok(text) = std::fs::read_to_string(repo_root().join(&file)) else {
            continue;
        };
        assert!(!home_path.is_match(&text), "home path in {file}");
    }
}

#[test]
fn no_private_markers_in_tracked_files() {
    let Ok(markers) = std::fs::read_to_string(repo_root().join("private/markers.txt")) else {
        eprintln!("note: private/markers.txt absent; marker check skipped");
        return;
    };
    let markers: Vec<&str> = markers
        .lines()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .collect();
    for file in tracked_files() {
        let Ok(text) = std::fs::read_to_string(repo_root().join(&file)) else {
            continue;
        };
        let hit = markers.iter().find(|m| text.contains(**m));
        assert!(hit.is_none(), "private marker in {file}");
    }
}

/// Golden tolerances live in `tests/golden/<suite>/tolerances.ron` (M4 4.1a, D2); only the
/// testkit's default is in code.
#[test]
fn golden_tolerances_live_in_text() {
    // A word boundary, so error variants such as `InvalidTolerance { .. }` don't match.
    let literal = Regex::new(r"\bTolerance\s*\{|\bTolerance::mean\(").unwrap();
    assert!(literal.is_match("Tolerance { mean: 0.1, p99: 0.2 }"));
    assert!(literal.is_match("let t = Tolerance::mean(0.1);"));
    assert!(!literal.is_match("IkError::InvalidTolerance { tolerance }"));
    for file in tracked_files() {
        if !file.ends_with(".rs")
            || file.starts_with("crates/concordia-testkit/")
            || file == "tests/integration/repo_hygiene.rs"
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(repo_root().join(&file)) else {
            continue;
        };
        assert!(
            !literal.is_match(&text),
            "{file} sets a golden tolerance in code; put it in tests/golden/<suite>/tolerances.ron"
        );
    }
}

/// Crates that must never pull in the GPU renderer (M4 4.1b, ADR-0101): the shared render types
/// stay GPU-free, and the path tracer stays independent of the renderer it checks.
#[test]
fn gpu_free_crates_keep_their_dependencies() {
    let rules: [(&str, &[&str]); 2] = [
        ("concordia-pathtrace", &["concordia-render"]),
        (
            "concordia-render-types",
            &[
                "concordia-render",
                "concordia-rhi",
                "concordia-rhi-metal",
                "concordia-shaders",
            ],
        ),
    ];
    for (krate, forbidden) in rules {
        let manifest = toml_at(&format!("crates/{krate}/Cargo.toml"));
        let deps: Vec<&String> = ["dependencies", "dev-dependencies", "build-dependencies"]
            .iter()
            .filter_map(|k| manifest.get(*k).and_then(|t| t.as_table()))
            .flat_map(|t| t.keys())
            .collect();
        for dep in deps {
            assert!(
                !forbidden.contains(&dep.as_str()),
                "{krate} must not depend on {dep}"
            );
        }
    }
}

/// The workspace's guest packages: script fixtures and example scripts, built for wasm32 by
/// `just wasm` and as dylibs by `just native-fixtures`.
fn guest_manifest_dirs() -> Vec<String> {
    let mut dirs = Vec::new();
    for parent in ["tests/fixtures/script"] {
        for e in std::fs::read_dir(repo_root().join(parent))
            .unwrap()
            .flatten()
        {
            dirs.push(e.path().to_string_lossy().into_owned());
        }
    }
    for example in std::fs::read_dir(repo_root().join("examples"))
        .unwrap()
        .flatten()
    {
        if let Ok(scripts) = std::fs::read_dir(example.path().join("scripts")) {
            dirs.extend(
                scripts
                    .flatten()
                    .map(|e| e.path().to_string_lossy().into_owned()),
            );
        }
    }
    dirs
}

/// The workspace's `cargo metadata` (every platform's resolve, offline).
fn cargo_metadata() -> serde_json::Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = std::process::Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline"])
        .current_dir(repo_root())
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Every package `root` (a package id) reaches through normal dependencies, itself included,
/// as (name, manifest path).
fn normal_closure(meta: &serde_json::Value, root: &str) -> Vec<(String, String)> {
    let packages = meta["packages"].as_array().unwrap();
    let name_of = |id: &str| {
        packages.iter().find(|p| p["id"] == id).map(|p| {
            (
                p["name"].as_str().unwrap().to_owned(),
                p["manifest_path"].as_str().unwrap().to_owned(),
            )
        })
    };
    let nodes = meta["resolve"]["nodes"].as_array().unwrap();
    let normal_deps = |id: &str| -> Vec<String> {
        let node = nodes.iter().find(|n| n["id"] == id).unwrap();
        node["deps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| {
                d["dep_kinds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|k| k["kind"].is_null())
            })
            .map(|d| d["pkg"].as_str().unwrap().to_owned())
            .collect()
    };
    let (mut stack, mut seen) = (vec![root.to_owned()], std::collections::HashSet::new());
    let mut reached = Vec::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        reached.push(name_of(&id).unwrap());
        stack.extend(normal_deps(&id));
    }
    reached
}

/// No guest reaches a vendored C/C++ `-sys` crate through its normal dependencies, so the wasm
/// and native-fixture builds never need a C compiler (M4 4.2, Q1).
#[test]
fn wasm_guests_never_depend_on_sys_crates() {
    let meta = cargo_metadata();
    let guests: Vec<String> = guest_manifest_dirs();
    assert!(!guests.is_empty());
    let mut checked = 0;
    for package in meta["packages"].as_array().unwrap() {
        let manifest = package["manifest_path"].as_str().unwrap();
        if !guests.iter().any(|g| manifest.starts_with(g.as_str())) {
            continue;
        }
        checked += 1;
        for (name, path) in normal_closure(&meta, package["id"].as_str().unwrap()) {
            assert!(
                !(name.ends_with("-sys") && path.contains("/crates/")),
                "guest {} depends on {name}; guests must build without a C compiler",
                package["name"]
            );
        }
    }
    assert!(checked >= 5, "found only {checked} guest packages");
}

/// Crates no play-time build may link (ADR-0400 D1): the importers (`concordia-import-*`),
/// translation, Agent Studio, generators, the path tracer, the OS clipboard, the MCP server, the
/// tool composition root and the file watcher (`notify`, M19 19.1b).
const TOOL_CRATES: [&str; 16] = [
    "concordia-app",
    "concordia-cli",
    "concordia-mcp",
    "concordia-perf",
    "concordia-interchange",
    "concordia-translate",
    "concordia-studio",
    "concordia-gen",
    "concordia-pathtrace",
    "concordia-plugin-obj",
    "concordia-plugin-sfx",
    "concordia-watch",
    "concordia-playtest",
    "arboard",
    "notify",
    "notify-debouncer-full",
];

/// The editor and agent crates the workspace package `name` reaches through its normal
/// dependencies.
fn tools_linked_by(name: &str) -> Vec<String> {
    let meta = cargo_metadata();
    let package = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name && p["source"].is_null())
        .unwrap_or_else(|| panic!("{name} is a workspace member"));
    normal_closure(&meta, package["id"].as_str().unwrap())
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| {
            name.starts_with("concordia-import-") || TOOL_CRATES.contains(&name.as_str())
        })
        .collect()
}

/// The play-time composition links no editor or agent crate (M19 19.1a, ADR-0400 D1), nor the
/// file watcher (19.1b), anywhere in its dependency tree.
#[test]
fn runtime_links_no_editor_or_agent_crates() {
    let tools = tools_linked_by("concordia-runtime");
    assert!(
        tools.is_empty(),
        "concordia-runtime links editor or agent crates: {tools:?}"
    );
}

/// The player binary links no editor or agent crate either (M19 19.1b, ADR-0400 D1).
#[test]
fn player_links_no_editor_or_agent_crates() {
    let tools = tools_linked_by("concordia-player");
    assert!(
        tools.is_empty(),
        "concordia-player links editor or agent crates: {tools:?}"
    );
}

/// The dedicated server draws nothing, opens no window and plays no sound, so it links nothing that
/// could, and no editor or agent crate (M22 22.4a). Asked of its own build: in the workspace's, the
/// player's features are on for every crate.
#[test]
fn server_links_no_renderer_or_editor_crates() {
    const PRESENTATION: [&str; 8] = [
        "concordia-render",
        "concordia-shaders",
        "ash",
        "cpal",
        "gilrs",
        "objc2-metal",
        "slang-sys",
        "winit",
    ];
    let args = "tree --locked -p concordia-server -e normal --target all --prefix none -f {p}";
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let out = std::process::Command::new(cargo)
        .args(args.split(' '))
        .current_dir(repo_root())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8(out.stdout).unwrap();
    let linked: std::collections::BTreeSet<&str> = tree
        .lines()
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert!(linked.contains("concordia-runtime"), "{linked:?}");
    let unwanted: Vec<_> = linked
        .iter()
        .filter(|name| {
            PRESENTATION.contains(name)
                || name.starts_with("concordia-rhi")
                || name.starts_with("concordia-import-")
                || TOOL_CRATES.contains(name)
        })
        .collect();
    assert!(unwanted.is_empty(), "concordia-server links {unwanted:?}");
}

fn assert_contains_all(relative: &str, needles: &[&str]) {
    let text = read_repo_file(relative).to_lowercase();
    for needle in needles {
        assert!(
            text.contains(&needle.to_lowercase()),
            "{relative} lacks {needle:?}"
        );
    }
}

fn crate_dirs() -> Vec<std::path::PathBuf> {
    let crates = std::fs::read_dir(repo_root().join("crates")).unwrap();
    crates
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

const CRATE_AGENTS_SECTIONS: [&str; 8] = [
    "## Purpose",
    "## Public entry points",
    "## Invariants",
    "## How to test",
    "## Common tasks",
    "## Don'ts",
    "## References",
    "## Status",
];

const ENGINEERING_RULES: [&str; 6] = [
    "## Engineering rules",
    "tests first",
    "SOLID",
    "search for existing functionality",
    "single responsibility",
    "validate",
];

#[test]
fn root_has_dual_license_files() {
    assert_contains_all(
        "LICENSE-MIT",
        &[
            "Permission is hereby granted, free of charge",
            "The Concordia contributors",
        ],
    );
    assert_contains_all(
        "LICENSE-APACHE",
        &["Apache License", "Version 2.0, January 2004"],
    );
}

#[test]
fn contributing_documents_dco_and_clean_room() {
    assert_contains_all(
        "CONTRIBUTING.md",
        &[
            "Developer Certificate of Origin",
            "Signed-off-by",
            "docs/clean-room.md",
            "tests first",
        ],
    );
}

#[test]
fn root_agents_md_has_required_sections() {
    assert_contains_all(
        "AGENTS.md",
        &[
            "## Rules",
            "## Commands",
            "## Layout",
            "## Where to start",
            "just test",
            "just lint",
            "just gate",
        ],
    );
}

/// M3 refinement G13: the default Studio roster has one home, `crates/concordia-studio/roster/`.
#[test]
fn the_default_roster_has_no_second_home_at_the_repo_root() {
    let stray: Vec<String> = tracked_files()
        .into_iter()
        .filter(|f| f.starts_with("studio/"))
        .collect();
    assert!(stray.is_empty(), "{stray:?}");
}

#[test]
fn directory_skeleton_exists() {
    let tracked = tracked_files();
    let dirs = [
        "crates/",
        "wit/",
        "editor/",
        "tests/gates/",
        "tests/golden/",
        "tests/replays/",
        "tests/fixtures/",
        "tools/",
        "third_party/",
        "examples/",
        "docs/adr/",
    ];
    for dir in dirs {
        assert!(
            tracked.iter().any(|f| f.starts_with(dir)),
            "{dir} has no tracked file"
        );
    }
}

#[test]
fn every_crate_has_agents_md_and_readme() {
    for dir in crate_dirs() {
        for entry in ["AGENTS.md", "README.md", "src", "tests"] {
            assert!(dir.join(entry).exists(), "{} lacks {entry}", dir.display());
        }
    }
}

#[test]
fn every_crate_agents_md_has_required_sections() {
    for dir in crate_dirs() {
        let relative = dir.strip_prefix(repo_root()).unwrap().join("AGENTS.md");
        assert_contains_all(relative.to_str().unwrap(), &CRATE_AGENTS_SECTIONS);
    }
}

#[test]
fn crate_template_matches_required_sections() {
    assert_contains_all("tools/templates/crate/AGENTS.md", &CRATE_AGENTS_SECTIONS);
}

#[test]
fn claude_md_and_agents_md_contain_engineering_rules() {
    for file in ["CLAUDE.md", "AGENTS.md", "tools/templates/crate/AGENTS.md"] {
        assert_contains_all(file, &ENGINEERING_RULES);
    }
}

#[test]
fn adr_files_follow_numbering() {
    let pattern = Regex::new(r"^(\d{4})-[a-z0-9-]+\.md$").unwrap();
    let mut numbers = std::collections::HashSet::new();
    for entry in std::fs::read_dir(repo_root().join("docs/adr"))
        .unwrap()
        .filter_map(Result::ok)
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        let caps = pattern
            .captures(&name)
            .unwrap_or_else(|| panic!("bad ADR name {name}"));
        assert!(
            numbers.insert(caps[1].to_owned()),
            "duplicate ADR number in {name}"
        );
    }
}

fn justfile_recipes() -> std::collections::HashSet<String> {
    let recipe = Regex::new(r"(?m)^@?([a-z][a-z0-9-]*)\b[^:\n=]*:([^=]|$)").unwrap();
    let text = read_repo_file("justfile");
    recipe
        .captures_iter(&text)
        .map(|c| c[1].to_owned())
        .collect()
}

#[test]
fn justfile_defines_required_recipes() {
    let recipes = justfile_recipes();
    let required = [
        "doctor",
        "fmt",
        "fmt-check",
        "lint",
        "test",
        "wasm",
        "deny",
        "gate",
        "gate-tests",
        "gate-live",
        "perf-smoke",
        "bench",
        "bless",
        "ci",
        "new-crate",
        // M5 5.10: the Python tool tests (the Unreal exporter against a stub `unreal`).
        "test-tools",
    ];
    for name in required {
        assert!(recipes.contains(name), "justfile lacks recipe {name}");
    }
}

#[test]
fn gate_recipe_uses_same_mapping_as_gate_prefix() {
    let text = read_repo_file("justfile");
    assert!(
        text.contains("tr '[:upper:]' '[:lower:]'"),
        "gate recipe must lowercase"
    );
    assert!(
        text.contains("sed 's/-/_minus/'"),
        "gate recipe must map - to _minus"
    );
}

fn string_list(table: &toml::Table, section: &str, key: &str) -> Vec<String> {
    table[section][key]
        .as_array()
        .unwrap_or_else(|| panic!("{section}.{key} is a list"))
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn deny_toml_allows_only_permissive_licenses() {
    let allow = string_list(&toml_at("deny.toml"), "licenses", "allow");
    for required in [
        "MIT",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Zlib",
        "Unicode-3.0",
    ] {
        assert!(
            allow.iter().any(|l| l == required),
            "allow list lacks {required}"
        );
    }
    let copyleft = Regex::new(r"GPL|SSPL|BUSL|MPL").unwrap();
    assert!(
        !allow.iter().any(|l| copyleft.is_match(l)),
        "copyleft license allowed: {allow:?}"
    );
}

#[test]
fn deny_toml_denies_unknown_sources() {
    let doc = toml_at("deny.toml");
    assert_eq!(doc["sources"]["unknown-registry"].as_str(), Some("deny"));
    assert_eq!(doc["sources"]["unknown-git"].as_str(), Some("deny"));
}

#[test]
fn ci_workflow_runs_the_fast_checks_on_every_pr() {
    assert_contains_all(
        ".github/workflows/ci.yml",
        &[
            "pull_request",
            "ubuntu-24.04",
            "just lint",
            "just deny",
            "editor/src-tauri/deny.toml",
            "just wasm",
            "save-if",
            // M5 5.10: the Python tool tests, with a pinned pytest.
            "just test-tools",
            "pytest==",
            // M21 21.83 (ADR-0510): the guest mirror drift checks, the one test crate CI runs.
            "just mirrors",
        ],
    );
    let ci = std::fs::read_to_string(repo_root().join(".github/workflows/ci.yml")).unwrap();
    for slow in ["macos-", "nextest run", "gate-tests"] {
        assert!(
            !ci.contains(slow),
            "ci.yml must stay fast (ADR-0071); found {slow:?}"
        );
    }
}

#[test]
fn shaders_workflow_compiles_every_variant_for_metal_on_shader_prs() {
    // M21 21.132: the Metal + Vulkan compile tests, on PRs that touch shaders, outside `ci.yml`.
    assert_contains_all(
        ".github/workflows/shaders.yml",
        &[
            "pull_request",
            "paths:",
            "**/*.slang",
            "just slang-fetch",
            "_compile_for_metal_and_vulkan",
        ],
    );
}

#[test]
fn vulkan_workflow_runs_the_backend_on_lavapipe_on_demand() {
    assert_contains_all(
        ".github/workflows/vulkan.yml",
        &[
            "workflow_dispatch",
            "ubuntu-24.04",
            "mesa-vulkan-drivers",
            "vulkan-validationlayers",
            "CONCORDIA_REQUIRE_VULKAN: \"1\"",
            "nextest run -p concordia-rhi-vulkan",
            // 4.1v(b): the renderer and the M1 gate golden on Vulkan, failing on any
            // validation error, with every golden comparison kept for review.
            "CONCORDIA_BACKEND: vulkan",
            "CONCORDIA_VULKAN_VALIDATION: strict",
            "CONCORDIA_GOLDEN_KEEP: \"1\"",
            "nextest run -p concordia-render",
            "m1_physics_golden",
            "gpu-probe --backend vulkan --require-m1",
            "golden-vulkan",
            // A real X11 window on Vulkan: `concordia run` on Xvfb.
            "xvfb-run",
            "libasound2-dev",
            "M1 gate golden on Vulkan",
            "concordia-cli -- run",
            // 2026-11-25: the lavapipe setup is one action; the render suite runs in shards.
            "uses: ./.github/actions/lavapipe",
            "--partition hash:${{ matrix.shard }}/3",
            // M4's gate, fallback (c): the canyon's gate view on Vulkan against the Metal golden.
            "m4_fallbacks::vulkan_matches_the_metal_golden",
        ],
    );
    assert_contains_all(
        ".github/actions/lavapipe/action.yml",
        &[
            "mesa-vulkan-drivers",
            "vulkan-validationlayers",
            "just slang-fetch",
            "just gltf-assets",
            "cargo-nextest",
        ],
    );
    let workflow =
        std::fs::read_to_string(repo_root().join(".github/workflows/vulkan.yml")).unwrap();
    for automatic in ["pull_request", "push:", "schedule"] {
        assert!(
            !workflow.contains(automatic),
            "the Vulkan workflow runs only on demand (author decision 2026-11-25); found {automatic:?}"
        );
    }
}

/// Replays give the same hashes on every platform, so what plays uses one maths everywhere: `glam`
/// without SIMD, over libm, and `concordia_core::math::portable` for the C library's functions.
#[test]
fn the_simulation_uses_only_portable_maths() {
    assert_contains_all(
        "Cargo.toml",
        &[r#"glam = { version = "0.34", features = ["serde", "scalar-math", "libm"] }"#],
    );
    const PLAYS: [&str; 16] = [
        "ai",
        "anim",
        "core",
        "destruction",
        "input",
        "nav",
        "net-engine",
        "physics",
        "replication",
        "rig",
        "runtime",
        "scene",
        "script",
        "scripting",
        "terra-crowd",
        "terra-sim",
    ];
    let platform = Regex::new(
        r"\.(sin|cos|sin_cos|tan|asin|acos|atan|atan2|sinh|cosh|tanh|exp|exp2|exp_m1|ln|ln_1p|log2|log10|powf|cbrt|hypot)\(",
    )
    .unwrap();
    let mut found = Vec::new();
    for name in PLAYS {
        let mut stack = vec![repo_root().join(format!("crates/concordia-{name}/src"))];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let code = text.split("#[cfg(test)]").next().unwrap();
                    found.extend(
                        code.lines()
                            .filter(|l| !l.trim_start().starts_with("//") && platform.is_match(l))
                            .map(|l| format!("{}: {}", path.display(), l.trim())),
                    );
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "use `math::portable`:\n{}",
        found.join("\n")
    );
}

/// M19 19.8 (D12): Lamplight packaged on each platform's own runner, the bundle's tests run there
/// and the archives uploaded, on demand only; the Windows downloads are pinned by SHA-256.
/// Windows itself is left out until 19.7 (D19).
#[test]
fn package_workflow_bundles_lamplight_on_every_platform_on_demand() {
    let file = ".github/workflows/package.yml";
    assert_contains_all(
        file,
        &[
            "workflow_dispatch",
            "os: macos-26",
            "os: ubuntu-24.04",
            "MESA_URL: https://github.com/pal1000/mesa-dist-win/releases/download/",
            "$MESA_SHA256  $vk/mesa.7z",
            "VULKAN_RT_URL: https://sdk.lunarg.com/sdk/download/",
            "$VULKAN_RT_SHA256  $vk/rt.zip",
            "sha256sum -c -",
            "xvfb",
            "mesa-vulkan-drivers",
            "just slang-fetch",
            "just lamplight-build",
            "cargo build --release --locked -p concordia-player",
            "-p concordia-cli -- package",
            "--project examples/m2-lamplight",
            "-p concordia-player --test bundle",
            "actions/upload-artifact@",
            "if-no-files-found: error",
        ],
    );
    let workflow = read_repo_file(file);
    for automatic in ["pull_request", "push:", "schedule"] {
        assert!(
            !workflow.contains(automatic),
            "the package workflow runs only on demand; found {automatic:?}"
        );
    }
    let pinned = Regex::new(r"uses: \S+@[0-9a-f]{40} # v").unwrap();
    for line in workflow.lines().filter(|l| l.contains("uses: ")) {
        assert!(pinned.is_match(line), "not pinned by commit: {line}");
    }
}

/// The real-GPU Vulkan run (M8 8.12) uses a self-hosted runner on a public repository, so it must
/// only ever start by hand (`workflow_dispatch` needs write access) and never on pull requests,
/// whose code would then run on the author's machine.
#[test]
fn vulkan_gpu_workflow_runs_on_the_self_hosted_gpu_only_on_demand() {
    assert_contains_all(
        ".github/workflows/vulkan-gpu.yml",
        &[
            "workflow_dispatch",
            "runs-on: [self-hosted, linux, x64, vulkan-gpu]",
            "CONCORDIA_REQUIRE_VULKAN: \"1\"",
            "CONCORDIA_BACKEND: vulkan",
            "CONCORDIA_VULKAN_VALIDATION: strict",
            "CONCORDIA_GOLDEN_KEEP: \"1\"",
            "xvfb-run",
            "gpu-probe --backend vulkan --require-m1",
            "nextest run -p concordia-rhi-vulkan",
            "nextest run --workspace",
            "golden-vulkan-gpu",
            // M8 8.12d: `cargo metadata --offline` (the dependency tests) needs every platform's
            // crates downloaded, which a fresh runner hasn't done.
            "just fetch",
        ],
    );
    let workflow =
        std::fs::read_to_string(repo_root().join(".github/workflows/vulkan-gpu.yml")).unwrap();
    for automatic in [
        "pull_request",
        "push:",
        "schedule",
        "workflow_run",
        "issue_comment",
    ] {
        assert!(
            !workflow.contains(automatic),
            "the self-hosted GPU workflow runs only on demand; found {automatic:?}"
        );
    }
}

/// Tests build these with `--offline`, so `just fetch` downloads what each one's lock file names.
#[test]
fn fetch_recipe_covers_every_lock_file_the_tests_build_offline() {
    assert_contains_all(
        "justfile",
        &[
            "\nfetch:\n    cargo fetch --locked\n",
            "cargo fetch --locked --manifest-path tests/fixtures/m3-studio-game/scripts/player_controller/Cargo.toml",
        ],
    );
}

#[test]
fn regression_workflow_covers_the_full_suite_on_demand() {
    assert_contains_all(
        ".github/workflows/regression.yml",
        &[
            "workflow_dispatch",
            "macos-",
            "ubuntu-24.04",
            "nextest run",
            // Failed tests can be re-run without the whole suite; a filter skips the rest.
            "-E \"$FILTER\"",
            "if: inputs.filter == 'all()'",
            "--doc",
            // The tests that run Cargo offline need every crate downloaded first.
            "just fetch",
            "just wasm",
            // Lamplight's tests load its modules from the example's build folder.
            "just lamplight-build",
            "just gate-tests M-1",
            "just gate-tests M0",
            "just gate-tests M1",
            "just gate-tests M3S",
            "just gate-tests M3",
            "just gate-tests M4",
            "pnpm e2e",
            "editor/src-tauri/Cargo.toml",
        ],
    );
}

#[test]
fn dco_workflow_checks_sign_off() {
    assert_contains_all(
        ".github/workflows/dco.yml",
        &["pull_request", "Signed-off-by"],
    );
}

#[test]
fn no_config_requires_llm_api_key() {
    let key =
        Regex::new(r"ANTHROPIC_API_KEY|OPENAI_API_KEY|secrets\.[A-Z_]*(API|LLM|KEY)").unwrap();
    let is_config = |f: &str| {
        f.starts_with(".github/")
            || f.starts_with(".claude/")
            || f == "justfile"
            || f == "deny.toml"
            || f.ends_with("Cargo.toml")
            || (f.starts_with("tools/") && f.ends_with(".sh"))
    };
    for file in tracked_files()
        .into_iter()
        .filter(|f| is_config(f) && f != "tools/doctor.sh")
    {
        assert!(
            !key.is_match(&read_repo_file(&file)),
            "{file} references an LLM API key"
        );
    }
}

fn claude_settings() -> serde_json::Value {
    serde_json::from_str(&read_repo_file(".claude/settings.json"))
        .expect(".claude/settings.json is JSON")
}

fn permission_rules(kind: &str) -> Vec<String> {
    claude_settings()["permissions"][kind]
        .as_array()
        .map(|rules| {
            rules
                .iter()
                .filter_map(|r| r.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn claude_settings_is_valid_json() {
    assert!(claude_settings().is_object());
}

#[test]
fn claude_settings_allows_common_read_only_and_test_commands() {
    let allow = permission_rules("allow");
    for rule in [
        "Bash(cargo nextest run:*)",
        "Bash(cargo test:*)",
        "Bash(cargo clippy:*)",
        "Bash(cargo fmt --all --check)",
        "Bash(just test)",
        "Bash(just lint)",
        "Bash(just gate:*)",
        "Bash(just doctor)",
        "Bash(git status:*)",
        "Bash(git diff:*)",
        "Bash(git log:*)",
    ] {
        assert!(allow.iter().any(|r| r == rule), "allow lacks {rule}");
    }
}

#[test]
fn claude_settings_never_auto_allows_pushes_or_installs() {
    let risky = Regex::new(r"git push|brew install|cargo install|rustup self|curl|rm -rf").unwrap();
    assert!(!permission_rules("allow").iter().any(|r| risky.is_match(r)));
    assert!(
        permission_rules("ask")
            .iter()
            .any(|r| r == "Bash(git push:*)")
    );
}

#[test]
fn claude_settings_sets_no_api_key_env() {
    if let Some(env) = claude_settings()["env"].as_object() {
        assert!(
            !env.keys().any(|k| k.contains("API_KEY")),
            "settings env sets an API key"
        );
    }
}

/// Files that may still mention the pre-Terra crate name (history: ADRs and plans that record it).
const OLD_ECS_NAME_ALLOWED: [&str; 3] = [
    "plans/M0-headless-core.md",
    "plans/M7-terra.md",
    "plans/README.md",
];

#[test]
fn ecs_is_called_terra_everywhere() {
    let old = Regex::new(r"concordia[-_]ecs").unwrap();
    let offenders: Vec<String> = tracked_files()
        .into_iter()
        .filter(|f| !f.starts_with("docs/adr/") && !OLD_ECS_NAME_ALLOWED.contains(&f.as_str()))
        .filter(|f| {
            std::fs::read_to_string(repo_root().join(f)).is_ok_and(|text| old.is_match(&text))
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "rename concordia-terra to concordia-terra in: {offenders:?}"
    );
}

/// Goldens stay in plain git (decision D5, ADR-0042): small files, bounded total.
#[test]
fn golden_images_stay_small() {
    const MAX_FILE: u64 = 1 << 20;
    const MAX_TOTAL: u64 = 50 << 20;
    let mut total = 0;
    let mut stack = vec![repo_root().join("tests/golden")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "png") {
                let size = entry.metadata().unwrap().len();
                assert!(
                    size <= MAX_FILE,
                    "{} is {size} bytes (limit {MAX_FILE})",
                    path.display()
                );
                total += size;
            }
        }
    }
    assert!(
        total <= MAX_TOTAL,
        "goldens total {total} bytes (limit {MAX_TOTAL}); time for Git LFS?"
    );
}

/// Folded test binaries (2026-11-27) compile only the files their root declares: a test file
/// that no root names, and that is not its own `[[test]]` target, would silently never run.
#[test]
fn every_test_file_is_compiled_into_a_test_binary() {
    let folded = [
        (
            "tests/integration",
            "tests/integration/main.rs",
            "tests/Cargo.toml",
        ),
        (
            "tests/gates",
            "tests/integration/main.rs",
            "tests/Cargo.toml",
        ),
        (
            "crates/concordia-app/tests",
            "crates/concordia-app/tests/main.rs",
            "crates/concordia-app/Cargo.toml",
        ),
        (
            "crates/concordia-mcp/tests",
            "crates/concordia-mcp/tests/main.rs",
            "crates/concordia-mcp/Cargo.toml",
        ),
    ];
    for (dir, root, manifest) in folded {
        let declared = read_repo_file(root);
        let targets = read_repo_file(manifest);
        for entry in std::fs::read_dir(repo_root().join(dir)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let Some(stem) = name.strip_suffix(".rs") else {
                continue;
            };
            let in_root = stem == "main" || declared.contains(&format!("mod {stem};"));
            let own_target = targets.contains(&format!("/{name}\""));
            assert!(
                in_root || own_target,
                "{dir}/{name} is in no test binary: declare `mod {stem};` in {root}"
            );
        }
    }
}
