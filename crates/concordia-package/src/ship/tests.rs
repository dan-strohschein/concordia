use std::path::{Path, PathBuf};

use concordia_core::id::IdSource as _;
use concordia_save::Os;

use super::icon::Icon;
use super::pe::{Executable, read_u16, read_u32};
use super::plan::Plan;
use super::*;

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target")).unwrap()
}

/// A bundle of `game` for `os` in `out`, as `bundle_project` leaves it before the archive.
fn laid_out(os: Os, game: &str, out: &Path) -> Plan {
    let plan = Plan::new(Program::Player, os, game, "1.2.0", "x").unwrap();
    let data = out.join(&plan.data);
    write(&data.join("package.ron"), b"package").unwrap();
    write(&data.join("base.cpak"), &[7; 5000]).unwrap();
    let built = out.join("concordia-player");
    write(&built, b"built binary").unwrap();
    std::fs::hard_link(&built, data.join("concordia-player")).unwrap();
    take_player(&built, &data, &out.join(&plan.executable)).unwrap();
    plan
}

#[test]
fn each_platform_has_its_layout() {
    let plan = |os| Plan::new(Program::Player, os, "Lamp & Light", "1.0.0", "arch").unwrap();
    let mac = plan(Os::MacOs);
    assert_eq!(mac.root, Path::new("Lamp-Light.app"));
    assert_eq!(
        mac.executable,
        Path::new("Lamp-Light.app/Contents/MacOS/Lamp-Light")
    );
    assert_eq!(mac.data, Path::new("Lamp-Light.app/Contents/Resources"));
    assert_eq!(mac.archive, Path::new("Lamp-Light-1.0.0-macos-arch.zip"));
    let linux = plan(Os::Linux);
    assert_eq!(linux.data, Path::new("Lamp-Light-1.0.0-linux-arch"));
    assert_eq!(linux.executable, linux.data.join("Lamp-Light"));
    assert_eq!(
        linux.archive,
        Path::new("Lamp-Light-1.0.0-linux-arch.tar.gz")
    );
    let windows = plan(Os::Windows);
    assert_eq!(windows.executable, windows.data.join("Lamp-Light.exe"));
    assert_eq!(
        windows.archive,
        Path::new("Lamp-Light-1.0.0-windows-arch.zip")
    );
    for bad in ["", "..", " / ", "NUL", "con.x"] {
        assert!(
            Plan::new(Program::Player, Os::Linux, bad, "1", "x").is_err(),
            "{bad:?}"
        );
    }
    assert!(!plan(Os::Linux).root.to_string_lossy().contains('/'));
}

/// The bundle's player is its own file: editing it leaves the build's binary alone.
#[test]
fn the_bundled_player_is_a_copy() {
    let dir = scratch();
    let plan = laid_out(Os::MacOs, "lamp", dir.path());
    assert!(
        !dir.path()
            .join(&plan.data)
            .join("concordia-player")
            .exists()
    );
    std::fs::write(dir.path().join(&plan.executable), "edited").unwrap();
    let built = std::fs::read(dir.path().join("concordia-player")).unwrap();
    assert_eq!(built, b"built binary");
}

/// Archives of equal bundles are byte-identical whatever the files' times and modes, and only the
/// player is executable.
#[test]
fn archives_are_deterministic_and_keep_the_player_executable() {
    for os in [Os::Linux, Os::MacOs, Os::Windows] {
        let archives = [0, 1].map(|i| {
            let dir = scratch();
            let plan = laid_out(os, "lamp", dir.path());
            if i == 1 {
                let file = std::fs::File::options()
                    .write(true)
                    .open(dir.path().join(&plan.data).join("base.cpak"))
                    .unwrap();
                file.set_modified(std::time::UNIX_EPOCH).unwrap();
            }
            let archive = dir.path().join(&plan.archive);
            archive::write(os, dir.path(), &plan, &archive).unwrap();
            (std::fs::read(archive).unwrap(), plan)
        });
        assert_eq!(archives[0].0, archives[1].0, "{os:?}");
        let (bytes, plan) = &archives[0];
        let modes = match os {
            Os::Linux => tar_modes(bytes),
            _ => zip_modes(bytes),
        };
        assert_eq!(modes.len(), 3, "{modes:?}");
        for (name, mode) in modes {
            let player = Path::new(&name) == plan.executable;
            assert!(Path::new(&name).starts_with(&plan.root), "{name}");
            assert_eq!(mode & 0o777, if player { 0o755 } else { 0o644 }, "{name}");
        }
    }
}

fn tar_modes(bytes: &[u8]) -> Vec<(String, u32)> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    archive
        .entries()
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            assert_eq!(
                (e.header().uid().unwrap(), e.header().gid().unwrap()),
                (0, 0)
            );
            let name = e.path().unwrap().to_str().unwrap().to_owned();
            (name, e.header().mode().unwrap())
        })
        .collect()
}

/// Reads the central directory and inflates each entry it points at.
fn zip_modes(bytes: &[u8]) -> Vec<(String, u32)> {
    use std::io::Read as _;
    let u16_at = |at: usize| usize::from(read_u16(bytes, at).unwrap());
    let u32_at = |at: usize| read_u32(bytes, at).unwrap();
    let end = bytes.len() - 22;
    assert_eq!(u32_at(end), 0x0605_4b50);
    let mut at = u32_at(end + 16) as usize;
    (0..u16_at(end + 10))
        .map(|_| {
            assert_eq!(u32_at(at), 0x0201_4b50);
            let (crc, size) = (u32_at(at + 16), u32_at(at + 24));
            let compressed = u32_at(at + 20) as usize;
            let mode = u32_at(at + 38) >> 16;
            let local = u32_at(at + 42) as usize;
            let length = u16_at(at + 28);
            let name = String::from_utf8(bytes[at + 46..at + 46 + length].to_vec()).unwrap();
            assert_eq!(u32_at(local), 0x0403_4b50);
            assert_eq!(u32_at(local + 14), crc);
            let start = local + 30 + u16_at(local + 26) + u16_at(local + 28);
            let mut content = Vec::new();
            flate2::read::DeflateDecoder::new(&bytes[start..start + compressed])
                .read_to_end(&mut content)
                .unwrap();
            let mut sum = flate2::Crc::new();
            sum.update(&content);
            assert_eq!((sum.sum(), content.len() as u32), (crc, size), "{name}");
            at += 46 + length + u16_at(at + 30);
            (name, mode)
        })
        .collect()
}

#[test]
fn an_earlier_bundle_is_replaced_but_other_folders_are_not() {
    let dir = scratch();
    let plan = laid_out(Os::Linux, "lamp", dir.path());
    let root = dir.path().join(&plan.root);
    clear_old(&root, &plan).unwrap();
    assert!(!root.exists());
    write(&root.join("holiday.jpg"), b"photo").unwrap();
    let error = clear_old(&root, &plan).unwrap_err().to_string();
    assert!(error.contains("isn't a bundle"), "{error}");
    assert!(root.join("holiday.jpg").is_file());
}

#[test]
fn info_plist_describes_the_app() {
    let plan = Plan::new(
        Program::Player,
        Os::MacOs,
        "Lamp & Light",
        "1.2.3-beta4",
        "x",
    )
    .unwrap();
    let app = plist::AppInfo::new(&plan, "Lamp & Light", "1.2.3-beta4", None).unwrap();
    let text = app.to_plist();
    for (key, value) in [
        ("CFBundleName", "Lamp &amp; Light"),
        ("CFBundleExecutable", "Lamp-Light"),
        ("CFBundleIdentifier", "dev.concordia.Lamp-Light"),
        ("CFBundleShortVersionString", "1.2.3"),
        ("CFBundleIconFile", "icon.icns"),
        ("CFBundlePackageType", "APPL"),
        ("LSMinimumSystemVersion", "14.0"),
    ] {
        let line = format!("<key>{key}</key>\n\t<string>{value}</string>");
        assert!(text.contains(&line), "{line}\n{text}");
    }
    assert!(plist::AppInfo::new(&plan, "x", "1", Some("com..x")).is_err());
    assert!(plist::AppInfo::new(&plan, "x", "1", Some("com.studio.lamp")).is_ok());
}

#[test]
fn icons_are_checked_and_packed() {
    let icon = Icon::load(None).unwrap();
    let icns = icon.icns().unwrap();
    assert_eq!(&icns[..4], b"icns");
    assert_eq!(icns[4..8], (icns.len() as u32).to_be_bytes());
    let small = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fbx/checker.png");
    let error = Icon::load(Some(&small)).unwrap_err().to_string();
    assert!(error.contains("at least 256"), "{error}");
}

/// A minimal PE32+ file: one `.text` section, headers of 1024 bytes.
fn small_exe() -> Vec<u8> {
    let mut b = vec![0u8; 1536];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(0, b"MZ");
    put(0x3c, &64u32.to_le_bytes());
    put(64, b"PE\0\0");
    put(68, &0x8664u16.to_le_bytes());
    put(70, &1u16.to_le_bytes());
    put(84, &240u16.to_le_bytes());
    put(86, &0x22u16.to_le_bytes());
    let optional = 88;
    put(optional, &0x20bu16.to_le_bytes());
    for (at, v) in [
        (32, 4096u32),
        (36, 512),
        (56, 8192),
        (60, 1024),
        (64, 99),
        (68, 3),
        (108, 16),
    ] {
        put(optional + at, &v.to_le_bytes());
    }
    let section = optional + 240;
    put(section, b".text");
    for (i, v) in [512u32, 4096, 512, 1024].iter().enumerate() {
        put(section + 8 + i * 4, &v.to_le_bytes());
    }
    b
}

/// The Windows player gains an icon group Windows can walk to, opens no console, and keeps the
/// rest of its bytes.
#[test]
fn a_windows_player_gets_an_icon_and_no_console() {
    let icon = Icon::load(None).unwrap();
    let pngs = icon.pngs(&icon::WINDOWS_SIZES).unwrap();
    let mut exe = Executable::parse(small_exe()).unwrap();
    exe.set_windowed();
    exe.add_icon(&pngs).unwrap();
    assert!(exe.has_resources());
    assert!(exe.add_icon(&pngs).is_err(), "only once");
    let bytes = exe.into_bytes();
    let u32_at = |at: usize| read_u32(&bytes, at).unwrap() as usize;
    assert_eq!(read_u16(&bytes, 88 + 68), Some(2), "a GUI program");
    assert_eq!(read_u16(&bytes, 70), Some(2), "two sections");
    assert_eq!(bytes[1024..1536], small_exe()[1024..1536]);
    let header = 88 + 240 + 40;
    let (address, raw) = (u32_at(header + 12), u32_at(header + 20));
    assert_eq!((address, raw), (8192, 1536));
    assert_eq!(bytes.len(), raw + u32_at(header + 16));
    assert_eq!(u32_at(88 + 56) % 4096, 0);
    assert!(u32_at(88 + 56) >= address + u32_at(header + 8));

    // Walk type, name and language to each resource's data.
    let child = |directory: usize, i: usize| {
        let entry = raw + directory + 16 + i * 8;
        (u32_at(entry), u32_at(entry + 4) & 0x7fff_ffff)
    };
    let data = |kind: usize, i: usize| {
        let (_, language) = child(child(0, kind).1, i);
        let (_, entry) = child(language, 0);
        let start = u32_at(raw + entry) - address + raw;
        &bytes[start..start + u32_at(raw + entry + 4)]
    };
    assert_eq!((child(0, 0).0, child(0, 1).0), (3, 14));
    let group = data(1, 0);
    assert_eq!(read_u16(group, 4), Some(4));
    for (i, (side, png)) in pngs.iter().enumerate() {
        assert_eq!(data(0, i), png);
        let entry = &group[6 + i * 14..];
        assert_eq!(u32::from(entry[0]), side % 256);
        assert_eq!(read_u32(entry, 8), Some(png.len() as u32));
        assert_eq!(read_u16(entry, 12), Some(i as u16 + 1));
    }
    assert!(Executable::parse(b"\x7fELF".to_vec()).is_err());
    assert!(Executable::parse(small_exe()[..100].to_vec()).is_err());
}

fn reach(paths: &[&str], files: &[&str]) -> crate::cook::Reach {
    let mut reach = crate::cook::Reach::default();
    let mut ids = concordia_core::id::SystemIdGen;
    for path in paths {
        reach.assets.assets.insert(
            ids.next_id().unwrap(),
            concordia_assets::PackedAsset {
                path: (*path).to_owned(),
                ..Default::default()
            },
        );
    }
    reach.files = files.iter().map(|f| (*f).to_owned()).collect();
    reach
}

/// Tables, plain licence files and import reports each speak for their own folder; what nothing
/// speaks for is listed and warned about; the author's notes stay behind.
#[test]
fn licences_come_from_tables_licence_files_and_import_reports() {
    let dir = scratch();
    let put = |rel: &str, text: &str| write(&dir.path().join(rel), text.as_bytes()).unwrap();
    put(
        "assets/LICENSE.md",
        "# Ours\n\n| File | Source | License |\n|---|---|---|\n| `a/x.png` | A \\ pack | `CC0-1.0` |\n",
    );
    put("vendor/pack/LICENSE.txt", "MIT text");
    put(
        "imported/level/license-report.ron",
        r#"LicenseReport(
    entries: [
        (
            asset: "unreal:/Game/Pack/",
            evidence: [(confidence: High, detail: "order 8812", kind: Declaration, suggests: Unknown)],
            implications: [],
            key: "k",
            origin: UserDeclared(license: "Fab Standard License"),
        ),
        (asset: "unreal:/Game/B", evidence: [], implications: [], key: "l", origin: FabOrMarketplace(hint: "tag")),
        (asset: "godot:res://c", evidence: [], implications: [], key: "m", origin: Unknown),
    ],
    importer: "unreal",
    notice: "n",
    schema_version: "1.0",
    source: "s",
    summary: (entries: 1, origins: []),
)
"#,
    );
    let reach = reach(
        &[
            "assets/a/x.png",
            "assets/a/y.png",
            "vendor/pack/deep/z.png",
            "imported/level/m.glb",
            "loose.png",
        ],
        &["scenes/main.scene.ron"],
    );
    let report = licences::report(dir.path(), &reach).unwrap();
    let licence = |path: &str| report.assets[path].licence.as_deref();
    assert_eq!(licence("assets/a/x.png"), Some("CC0-1.0"));
    assert_eq!(licence("assets/a/y.png"), None);
    assert_eq!(
        licence("vendor/pack/deep/z.png"),
        Some("see vendor/pack/LICENSE.txt")
    );
    assert_eq!(licence("loose.png"), None);
    let warning = report.warning().unwrap();
    assert!(warning.contains("2 shipped assets"), "{warning}");
    let text = report.to_markdown("Lamp");
    for part in [
        "Fab Standard License",
        "    MIT text",
        "| `scenes/main.scene.ron` | not stated |",
        "| `loose.png` | not stated |",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert!(!text.contains("order 8812"), "{text}");
}

/// Real reports, as the importers write them, are readable.
#[test]
fn import_reports_of_both_engines_are_read() {
    let snapshots: PathBuf =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gates/snapshots");
    for engine in ["godot", "unreal"] {
        let snap = snapshots.join(format!(
            "integration__m5_licenses__m5_licenses_{engine}_report.snap"
        ));
        let snap = std::fs::read_to_string(snap).unwrap();
        let report = &snap[snap.find("LicenseReport(").unwrap()..];
        let dir = scratch();
        write(
            &dir.path().join("imported/license-report.ron"),
            report.as_bytes(),
        )
        .unwrap();
        let found = licences::report(dir.path(), &reach(&["imported/a.png"], &[])).unwrap();
        assert!(!found.imports["imported/license-report.ron"].is_empty());
    }
}

#[test]
fn a_server_is_a_linux_folder_of_its_own() {
    let server = |os| Plan::new(Program::Server, os, "Lamp", "1.0.0", "x86_64");
    let plan = server(Os::Linux).unwrap();
    let root = "Lamp-1.0.0-server-linux-x86_64";
    assert_eq!(plan.archive, Path::new(&format!("{root}.tar.gz")));
    assert_eq!(plan.executable, Path::new(root).join("Lamp-server"));
    let elsewhere = server(Os::MacOs).unwrap_err().to_string();
    assert!(elsewhere.contains("packaged on Linux"), "{elsewhere}");
}
