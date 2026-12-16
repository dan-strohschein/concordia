//! M21 21.29 acceptance: a GDScript level generator (FastNoiseLite height field, a CPU mask image
//! uploaded as an ImageTexture and updated, an imported texture read back), a RegEx name check
//! and a WorkerThreadPool task resolve every one of those calls to a `Mapped` entry (property
//! writes are not reported by `structure`, so properties are checked on the map); the map's
//! noise properties name only `NoiseSettings` fields, and its thread rules never keep a thread.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::{EngineTarget, Maps, MemberKind};

const GENERATOR: &str = r#"extends Node3D

const SIZE := 64

var _noise: FastNoiseLite
var _mask: Image
var _texture: ImageTexture

func _ready() -> void:
	_noise = FastNoiseLite.new()
	_noise.seed = 1234
	_noise.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
	_noise.frequency = 0.006
	_noise.fractal_type = FastNoiseLite.FRACTAL_FBM
	_noise.fractal_octaves = 3
	_noise.fractal_lacunarity = 2.0
	_noise.fractal_gain = 0.45
	_noise.offset = Vector3(10.0, 0.0, 5.0)
	_mask = Image.create(SIZE, SIZE, false, Image.FORMAT_RG8)
	_mask.fill(Color(0.0, 0.0, 0.0))
	_texture = ImageTexture.create_from_image(_mask)

func height_at(x: float, z: float) -> float:
	return _noise.get_noise_2d(x, z) * 12.0 + _noise.get_noise_3d(x, 0.0, z) + _noise.get_noise_1d(x)

func stamp(ix: int, iz: int) -> void:
	var old: Color = _mask.get_pixel(ix, iz)
	_mask.set_pixel(ix, iz, Color(minf(old.r + 0.1, 1.0), old.g, 0.0))
	_texture.update(_mask)

func mask_size() -> int:
	return _mask.get_width() * _mask.get_height()

func baked(texture: Texture2D) -> float:
	var image: Image = texture.get_image()
	return image.get_pixel(0, 0).r

func preview() -> Image:
	return _noise.get_image(SIZE, SIZE)

func is_valid_name(text: String) -> bool:
	return RegEx.create_from_string("^[A-Za-z0-9_.-]+$").search(text) != null

func pinned(text: String) -> String:
	var re := RegEx.new()
	re.compile("\\s#([A-Za-z_]+)$")
	var found: RegExMatch = re.search(text)
	if found == null:
		return ""
	return found.get_string(1)

func shatter() -> void:
	var task := WorkerThreadPool.add_task(func(): pass, false, "Shatter")
	WorkerThreadPool.wait_for_task_completion(task)
"#;

const CLASSES: [&str; 10] = [
    "FastNoiseLite",
    "Noise",
    "Image",
    "ImageTexture",
    "Texture2D",
    "RegEx",
    "RegExMatch",
    "WorkerThreadPool",
    "Thread",
    "Mutex",
];

#[test]
fn a_level_generator_translates_as_mapped() {
    let maps = Maps::builtin().unwrap();
    let s = structure(GENERATOR, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let calls: Vec<_> = s
        .api_calls
        .iter()
        .filter(|c| CLASSES.contains(&c.godot.split('.').next().unwrap_or_default()))
        .collect();
    for expected in [
        "FastNoiseLite.new",
        "Noise.get_noise_1d",
        "Noise.get_noise_2d",
        "Noise.get_noise_3d",
        "Noise.get_image",
        "Image.create",
        "Image.fill",
        "Image.get_pixel",
        "Image.set_pixel",
        "Image.get_width",
        "ImageTexture.create_from_image",
        "ImageTexture.update",
        "Texture2D.get_image",
        "RegEx.create_from_string",
        "RegEx.new",
        "RegEx.compile",
        "RegEx.search",
        "RegExMatch.get_string",
        "WorkerThreadPool.add_task",
        "WorkerThreadPool.wait_for_task_completion",
    ] {
        assert!(
            calls.iter().any(|c| c.godot == expected),
            "{expected} resolved: {calls:#?}"
        );
    }
    for call in &calls {
        assert_eq!(
            call.status,
            ApiStatus::Mapped,
            "{} at {:?}",
            call.godot,
            call.span
        );
    }
}

#[test]
fn noise_properties_are_settings_fields() {
    let maps = Maps::builtin().unwrap();
    let props: Vec<_> = maps
        .api
        .entries
        .iter()
        .filter(|e| e.godot.starts_with("FastNoiseLite.") && e.member == MemberKind::Property)
        .collect();
    assert_eq!(props.len(), 21, "every FastNoiseLite property");
    let fields = include_str!("../../concordia-script-guest/src/noise.rs");
    for e in props {
        let field = e.godot.trim_start_matches("FastNoiseLite.");
        assert!(
            fields.contains(&format!("pub {field}:")),
            "{field} is a NoiseSettings field"
        );
        assert_eq!(
            e.engine,
            [EngineTarget::Rust(
                "concordia_script_guest::noise::NoiseSettings".into()
            )]
        );
    }
}

#[test]
fn thread_rules_run_the_work_in_the_run() {
    let maps = Maps::builtin().unwrap();
    let threads: Vec<_> = maps
        .api
        .entries
        .iter()
        .filter(|e| {
            ["Thread.", "Mutex.", "WorkerThreadPool."]
                .iter()
                .any(|c| e.godot.starts_with(c))
        })
        .collect();
    assert!(threads.len() >= 14);
    for e in threads {
        assert_eq!(e.status, ApiStatus::Mapped, "{}", e.godot);
        let rule = e.rule.to_lowercase();
        assert!(
            !rule.contains("std::thread") && !rule.contains("spawn"),
            "{}: {}",
            e.godot,
            e.rule
        );
    }
}

/// Every `concordia_script_guest::` target in the map names an item the SDK defines or
/// re-exports (the validator counts these paths as engine targets, M21 21.29). Items the SDK
/// re-exports from the script protocol (21.34's input types) are found in the protocol's
/// sources, once the SDK's own sources name their type.
#[test]
fn guest_sdk_targets_name_real_items() {
    let maps = Maps::builtin().unwrap();
    let guest = sources("../concordia-script-guest/src");
    let protocol = sources("../concordia-script-protocol/src");
    let mut checked = 0;
    for e in &maps.api.entries {
        for t in &e.engine {
            let EngineTarget::Rust(path) = t else {
                continue;
            };
            let Some(rest) = path.strip_prefix("concordia_script_guest::") else {
                continue;
            };
            if rest.starts_with("regex::") {
                assert!(guest.contains("pub use regex;"), "{}", e.godot);
                continue;
            }
            let mut segments = rest.rsplit("::");
            let last = segments.next().unwrap();
            let owner = segments.next();
            let re_exported = owner.is_some_and(|o| {
                guest.contains(&format!("{o},")) || guest.contains(&format!("pub mod {o} {{"))
            });
            let re_exported = re_exported || braced_pub_use(&guest, last);
            let defined = defines(&guest, last) || (re_exported && defines(&protocol, last));
            assert!(
                defined,
                "{}: {path} names nothing in the guest SDK",
                e.godot
            );
            checked += 1;
        }
    }
    assert!(checked > 60, "{checked}");
}

/// The text of every `.rs` file under `dir` (relative to this crate).
fn sources(dir: &str) -> String {
    let mut text = String::new();
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                text.push_str(&std::fs::read_to_string(path).unwrap());
            }
        }
    }
    text
}

/// Whether a `pub use path::{…}` line in `text` lists `name` (e.g. 21.53's mesh types).
fn braced_pub_use(text: &str, name: &str) -> bool {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with("pub use ") && l.contains('{'))
        .filter_map(|l| l.split_once('{').map(|(_, list)| list))
        .any(|list| {
            list.trim_end_matches(['}', ';'])
                .split(',')
                .any(|item| item.trim() == name)
        })
}

/// Whether `text` defines or re-exports `name`.
fn defines(text: &str, name: &str) -> bool {
    [
        format!("fn {name}("),
        format!("fn {name}<"),
        format!("struct {name}"),
        format!("enum {name}"),
        format!("mod {name}"),
        format!("type {name}"),
        format!("::{name};"),
    ]
    .iter()
    .any(|p| text.contains(p.as_str()))
}
