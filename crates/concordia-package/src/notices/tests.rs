use std::path::{Path, PathBuf};

use super::collect::Component;
use super::*;

/// The three platforms a player is packaged on (D4).
const TARGETS: [&str; 3] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

fn repo() -> PathBuf {
    let krate = Path::new(env!("CARGO_MANIFEST_DIR"));
    krate.ancestors().nth(2).unwrap().to_owned()
}

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(repo().join("target")).unwrap()
}

fn find<'a>(components: &'a [Component], name: &str) -> &'a Component {
    components
        .iter()
        .find(|c| c.name.starts_with(name))
        .unwrap_or_else(|| panic!("no notice for {name}"))
}

/// On each platform, every crate the player links has a notice with a text, and so do the
/// vendored C and C++ libraries, the fonts, and what crates bundle themselves.
#[test]
fn notices_cover_every_linked_crate_and_vendored_library() {
    let manifest = repo().join("Cargo.toml");
    for target in TARGETS {
        let tree = metadata::closure(&manifest, "concordia-player", target).unwrap();
        let components = collect::components(&tree).unwrap();
        assert!(components.iter().all(|c| !c.texts.is_empty()));
        let external: Vec<_> = tree.iter().filter(|p| p.source.is_some()).collect();
        assert!(external.len() > 250, "{target}: {}", external.len());
        for p in external {
            assert!(
                components
                    .iter()
                    .any(|c| c.name == p.name && c.version == p.version),
                "{target}: no notice for {} {}",
                p.name,
                p.version
            );
        }
        for (name, says) in [
            ("Jolt Physics", "Jorrit Rouwe"),
            ("Recast and Detour", "Mikko Mononen"),
            ("Manifold", "Apache License"),
            ("meshoptimizer", "Arseny Kapoulkine"),
            ("FastNoise Lite", "Jordan Peck"),
            ("Fonts in concordia-ui", "SIL OPEN FONT LICENSE"),
            ("Concordia engine", "Permission is hereby granted"),
            ("ring", "BoringSSL"),
            ("wasmtime-internal-core", "LLVM Exceptions"),
        ] {
            let texts = &find(&components, name).texts;
            assert!(
                texts.iter().any(|t| t.body.contains(says)),
                "{target}: {name}'s notice lacks {says:?}"
            );
        }
    }
}

/// The table's versions are the vendored ones.
#[test]
fn vendored_versions_match_their_vendor_files() {
    for library in table::Table::read().unwrap().vendored {
        let path = repo().join(&library.dir).join("VENDOR.md");
        let vendor = std::fs::read_to_string(&path).unwrap();
        assert!(
            vendor.contains(&library.version),
            "{} is not {}",
            path.display(),
            library.version
        );
    }
}

/// The generated file names the standard library, holds each text once, no path of this machine,
/// and comes out the same twice.
#[test]
fn notices_are_deterministic_and_path_free() {
    let manifest = repo().join("Cargo.toml");
    let notices = generate_notices(&manifest, "concordia-player").unwrap();
    assert_eq!(
        notices,
        generate_notices(&manifest, "concordia-player").unwrap()
    );
    assert!(render::is_notices(&notices));
    assert!(notices.contains("\nRust standard library 1."));
    assert!(!notices.contains(repo().to_str().unwrap()));
    assert_eq!(notices.matches("Jorrit Rouwe").count(), 1);
}

/// A crate, `-sys` library or font folder with no licence text fails, and the error names each.
#[test]
fn a_missing_licence_text_fails_and_names_the_crate() {
    let dir = scratch();
    let root = dir.path();
    let write = |rel: &str, text: &str| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for file in ["engine/LICENSE-MIT", "engine/LICENSE-APACHE"] {
        write(file, "text");
    }
    let package = |name: &str, dir: &str, source: Option<&str>| {
        write(&format!("{dir}/Cargo.toml"), "");
        serde_json::from_value::<metadata::Package>(serde_json::json!({
            "id": name, "name": name, "version": "1.0.0", "license": "MIT",
            "license_file": null, "repository": null, "source": source,
            "manifest_path": root.join(dir).join("Cargo.toml"),
        }))
        .unwrap()
    };
    let runtime = package("concordia-runtime", "engine/crates/concordia-runtime", None);
    assert!(collect::components(std::slice::from_ref(&runtime)).is_ok());
    let packages = [
        runtime,
        package("mystery-sys", "engine/crates/mystery-sys", None),
        package("bare", "registry/bare", Some("registry")),
        package("nested-only", "registry/nested-only", Some("registry")),
        package("fonty", "engine/crates/fonty", None),
        package("game-library", "game/library", None),
        package("fine", "registry/fine", Some("registry")),
    ];
    write("registry/nested-only/bundled/LICENSE", "someone else's");
    write("registry/fine/LICENSE", "text");
    write("engine/crates/fonty/fonts/a.ttf", "font");
    let error = collect::components(&packages).unwrap_err().to_string();
    for name in [
        "mystery-sys",
        "bare",
        "nested-only",
        "fonty",
        "game-library",
    ] {
        assert!(error.contains(name), "{name}: {error}");
    }
    assert!(!error.contains("fine 1.0.0"), "{error}");
}

/// A player outside an engine checkout uses the notices beside it, and is refused without them.
#[test]
fn a_prebuilt_player_carries_its_notices() {
    let dir = tempfile::tempdir().unwrap();
    let player = dir.path().join("player");
    std::fs::write(&player, "binary").unwrap();
    let error = player_notices(&player, Program::Player)
        .unwrap_err()
        .to_string();
    assert!(error.contains("player.notices.txt"), "{error}");
    assert!(write_player_notices(&player, "anything").is_err());
    let notices = render::render(Vec::new());
    write_player_notices(&player, &notices).unwrap();
    assert_eq!(player_notices(&player, Program::Player).unwrap(), notices);
}

#[test]
fn html_becomes_plain_text() {
    let html = "<h1>A &amp; B</h1>\n\n\n<p>&#60;x&#x3e; &unknown; &</p>";
    assert_eq!(metadata::html_text(html), "A & B\n\n<x> &unknown; &\n");
}
