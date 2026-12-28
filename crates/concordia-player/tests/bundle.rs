//! Lamplight's platform bundle (M19 19.8), made for the machine the tests run on: it runs from
//! any folder with nothing of the repository in reach, and carries its notices and licences.
//!
//! Lamplight needs its fixtures: `just wasm` and `just native-fixtures`.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_package::{
    ASSET_LICENCES_FILE, Bundle, BundleOptions, NOTICES_FILE, NativeCode, bundle_project,
};

use common::{lamplight, linked_code, package_options, scratch};

/// The project in `src` bundled for this machine into `out`, its native code from `native`.
fn bundle(src: &Path, out: &Path, native: NativeCode) -> Bundle {
    let project = concordia_app::Project::load(src).unwrap();
    let mut db = project.asset_db().unwrap().expect("[assets] is on");
    let options = BundleOptions {
        package: package_options(native),
        icon: None,
        identifier: None,
    };
    bundle_project(src, &mut db, out, &options).unwrap()
}

/// Every file under `dir`, by relative path.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => stack.push(path),
                false => {
                    let rel = path.strip_prefix(dir).unwrap().to_owned();
                    found.insert(rel, std::fs::read(&path).unwrap());
                }
            }
        }
    }
    found
}

/// Two bundles of one project, the archive included, are byte-identical, and making them leaves
/// the build's player binary as it was.
#[test]
fn two_bundles_of_one_project_are_byte_identical() {
    let player = Path::new(env!("CARGO_BIN_EXE_concordia-player"));
    let before = std::fs::read(player).unwrap();
    let dir = scratch();
    let src = lamplight(&dir.path().join("src"));
    let [first, second] = ["first", "second"].map(|name| {
        let out = dir.path().join(name);
        bundle(&src, &out, linked_code());
        contents(&out)
    });
    assert!(first.keys().eq(second.keys()));
    for (path, bytes) in &first {
        assert!(*bytes == second[path], "{} differs", path.display());
    }
    assert!(std::fs::read(player).unwrap() == before);
}

/// The bundle holds a licence for every asset it ships (each file under Lamplight's `assets/` as
/// `assets/LICENSE.md` states it), that file's text and the third-party notices.
#[test]
fn the_asset_licence_report_ships_with_the_game() {
    let dir = scratch();
    let src = lamplight(&dir.path().join("src"));
    let made = bundle(&src, &dir.path().join("out"), linked_code());
    let shipped = &made.packaged.reach.assets.assets;
    assert!(shipped.len() > 50, "{}", shipped.len());
    for asset in shipped.values() {
        let licence = &made.licences.assets[&asset.path];
        if asset.path.starts_with("assets/") {
            assert_eq!(licence.licence.as_deref(), Some("CC0-1.0"), "{asset:?}");
            assert!(licence.source.is_some(), "{asset:?}");
        }
    }
    let data = &made.packaged.dir;
    let report = std::fs::read_to_string(data.join(ASSET_LICENCES_FILE)).unwrap();
    for asset in shipped.values() {
        assert!(report.contains(&format!("| `{}` |", asset.path)));
    }
    assert!(report.contains("CC0 1.0 packs by Kenney"), "the document");
    let notices = std::fs::read_to_string(data.join(NOTICES_FILE)).unwrap();
    assert!(notices.contains("Jolt Physics"));
}

/// The bundle is the program, its data and its papers: no source asset, and none of the files a
/// project keeps for agents, the Studio or the engine's caches.
#[test]
fn the_bundle_holds_no_sources_or_agent_files() {
    const LEFT_BEHIND: [&str; 5] = [
        ".claude/agents/gameplay-programmer.md",
        ".claude/settings.json",
        "studio/agents/gameplay-programmer.md",
        ".mcp.json",
        "CLAUDE.md",
    ];
    const SOURCES: [&str; 6] = [".glb", ".gltf", ".png", ".rs", ".ts", ".import.ron"];
    let dir = scratch();
    let src = lamplight(&dir.path().join("src"));
    for file in LEFT_BEHIND {
        let file = src.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    }
    let made = bundle(&src, &dir.path().join("out"), linked_code());
    let (_, packs) = concordia_package::open_package(&made.packaged.dir).unwrap();
    let files = contents(&made.root);
    let names = files.keys().map(|p| p.to_string_lossy().replace('\\', "/"));
    let mut names: Vec<String> = names.chain(packs.names()).collect();
    names.sort();
    assert!(names.len() > 50, "{names:?}");
    for name in &names {
        let agents = LEFT_BEHIND.iter().any(|f| name.ends_with(f));
        assert!(!agents && !name.contains(".concordia"), "{name} ships");
        let source = SOURCES.iter().any(|s| name.ends_with(s));
        assert!(!source, "{name} is a source file");
    }
}

/// Lamplight's archive unpacked in a folder with spaces in its name, far from the build.
#[cfg(any(target_os = "linux", windows))]
fn unpacked(dir: &Path) -> PathBuf {
    let src = lamplight(&dir.join("src"));
    let made = bundle(&src, &dir.join("out"), common::player_build());
    let notices = made.packaged.dir.join(NOTICES_FILE);
    let beside = concordia_package::player_notices_path(&made.packaged.player);
    assert_eq!(
        std::fs::read(notices).unwrap(),
        std::fs::read(beside).unwrap(),
        "the bundle carries the notices of the player built for the game"
    );
    let to = dir.join("any folder at all");
    std::fs::create_dir_all(&to).unwrap();
    // Windows' own tar reads zips.
    let done = std::process::Command::new("tar")
        .arg("-xf")
        .arg(&made.archive)
        .current_dir(&to)
        .status()
        .unwrap();
    assert!(done.success());
    let executable = made.executable.strip_prefix(dir.join("out")).unwrap();
    let executable = to.join(executable);
    for gone in ["src", "out"] {
        std::fs::remove_dir_all(dir.join(gone)).unwrap();
    }
    executable
}

/// Runs `player` for a few seconds from the folder `cwd` and checks it played the main scene and
/// logged to the per-user folder under `data`.
#[cfg(any(target_os = "linux", windows))]
fn assert_plays(player: &mut std::process::Command, cwd: &Path, data: &Path) {
    let out = player
        .args(["--exit-after-ms", "4000"])
        .current_dir(cwd)
        .output()
        .unwrap();
    // Both streams: some releases of `xvfb-run` send the player's stderr to stdout.
    let said = [&out.stdout[..], &out.stderr[..]].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(out.status.success(), "{}: {said}", out.status);
    assert!(said.contains("playing the main scene"), "{said}");
    let log = data.join("m2-lamplight").join(concordia_player::LOG_FILE);
    let log = std::fs::read_to_string(log).unwrap();
    assert!(!log.contains("ERROR"), "{log}");
}

/// The Linux tarball, unpacked anywhere, plays with an empty environment: no compiler, no Rust,
/// no repository. It runs in a virtual display on software Vulkan, so no window appears.
#[cfg(target_os = "linux")]
#[test]
fn linux_bundle_runs_from_any_folder() {
    let dir = scratch();
    let data = dir.path().join("home");
    let Some(mut player) = common::on_a_virtual_display(&data) else {
        return;
    };
    player.arg(unpacked(dir.path()));
    assert_plays(&mut player, Path::new("/"), &data);
}

/// The Windows zip, unpacked anywhere, plays with no compiler in reach.
#[cfg(windows)]
#[test]
fn windows_bundle_runs_from_any_folder() {
    let dir = scratch();
    let executable = unpacked(dir.path());
    let data = dir.path().join("appdata");
    std::fs::create_dir_all(&data).unwrap();
    let mut player = std::process::Command::new(executable);
    player
        .env("APPDATA", &data)
        .env("SLANG_DIR", dir.path().join("no-slang-here"));
    assert_plays(&mut player, dir.path(), &data);
}

/// The `.app` has the layout macOS expects, a valid property list and a valid signature.
#[cfg(target_os = "macos")]
#[test]
fn macos_bundle_has_a_valid_layout_and_signature() {
    let dir = scratch();
    let src = lamplight(&dir.path().join("src"));
    let made = bundle(&src, &dir.path().join("out"), linked_code());
    let contents = made.root.join("Contents");
    assert_eq!(made.root.extension().unwrap(), "app");
    assert_eq!(made.executable, contents.join("MacOS/m2-lamplight"));
    assert_eq!(
        concordia_player::install_dir(&made.executable).unwrap(),
        made.packaged.dir
    );
    for file in ["package.ron", "base.cpak", "icon.icns", NOTICES_FILE] {
        assert!(contents.join("Resources").join(file).is_file(), "{file}");
    }
    let check = |program: &str, args: &[&str], path: &Path| {
        let out = std::process::Command::new(program)
            .args(args)
            .arg(path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{program}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };
    check("plutil", &["-lint"], &contents.join("Info.plist"));
    check("codesign", &["--verify", "--deep", "--strict"], &made.root);
}
