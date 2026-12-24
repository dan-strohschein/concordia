//! M21 21.42: assets named only by path are imported, the way Unreal's cook follows references
//! and cooks its additional directories: files data resources link to (an icon, a font), files
//! a script names in a literal, folders a script builds paths in, and `[import.godot]
//! always_import` folders. Each is registered under its source path and resolves by it; each is
//! reported Info naming its referrer. Exported `PackedScene`s and sub-resources reach bound
//! script components as a path or an asset reference, and a 5.1 Ogg imports folded to stereo.

use std::path::Path;
use std::sync::Arc;

use concordia_assets::{AssetDb, AssetRef, ScriptData, Sidecar, read_registry};
use concordia_core::id::DeterministicIdGen;
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{
    ImportPlan, IxAssetKind, IxDocument, IxFormat, ScriptAttachment, ScriptBinding, Severity,
};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_script_protocol::query::DataService;
use serde::{Deserialize, Serialize};

use crate::engine::{assert_reported, entity, get, path_of, text};
use crate::support::*;
use crate::vorbis::silent_vorbis;

const ITEM: &str = "class_name Item\nextends Resource\n\n@export var icon: Texture2D\n@export var font: FontFile\n";

const SWORD: &str = r#"[gd_resource type="Resource" script_class="Item" format=3]

[ext_resource type="Script" path="res://scripts/item.gd" id="1_item"]
[ext_resource type="Texture2D" path="res://art/items/sword.png" id="2_icon"]
[ext_resource type="FontFile" path="res://fonts/ui.ttf" id="3_font"]

[sub_resource type="AtlasTexture" id="AtlasTexture_frame"]
atlas = ExtResource("2_icon")

[resource]
script = ExtResource("1_item")
icon = ExtResource("2_icon")
font = ExtResource("3_font")
frame = SubResource("AtlasTexture_frame")
"#;

const MENU: &str = r#"extends Control

const ICONS := "res://ui/icons"
const FRAME := preload("res://ui/frame.png")

func icon(n: String) -> Texture2D:
	return load(ICONS + "/" + n + ".png")

func art(n: String) -> Texture2D:
	return load("res://ui/art/%s.png" % n)

func odd() -> Texture2D:
	return load("res://ui/odd.webp")
"#;

/// A 4 × 4 picture.
pub fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 100, 50, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn font() -> &'static [u8] {
    include_bytes!("../../../concordia-ui/fonts/NotoSansMono-Regular.ttf")
}

/// The project: an item data resource naming an icon and a font, a menu script with literal
/// paths and paths built at run time, an `always_import` folder and stray files.
fn project() -> Project {
    let p = Project::new();
    p.write("scripts/item.gd", ITEM);
    p.write("items/sword.tres", SWORD);
    p.write("ui/menu.gd", MENU);
    p.bytes("fonts/ui.ttf", font());
    for f in [
        "art/items/sword.png",
        "ui/frame.png",
        "ui/icons/potion.png",
        "ui/icons/gem.png",
        "ui/art/map.png",
        "ui/panels/corner.png",
        "ui/panels/deep/edge.png",
        "stray/unused.png",
    ] {
        p.bytes(f, &png());
    }
    p.bytes("ui/odd.webp", b"RIFF webp fixture");
    p
}

fn settings() -> serde_json::Value {
    serde_json::json!({ "always_import": ["res://ui/panels"] })
}

fn read_with(p: &Project, settings: &serde_json::Value) -> IxDocument {
    format().read_with(p.path(), Some(settings)).unwrap()
}

/// Every planned file under a fresh project folder, with each planned asset's sidecar (as
/// `import.run` writes them).
pub fn materialize(plan: &ImportPlan) -> tempfile::TempDir {
    let out = tempfile::tempdir().unwrap();
    let db = db(out.path());
    for f in &plan.files {
        let path = out.path().join(&f.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        match &f.content {
            PlannedContent::Text(t) | PlannedContent::TextIfAbsent(t) => {
                std::fs::write(&path, t).unwrap()
            }
            PlannedContent::Copy(from) => {
                std::fs::copy(from, &path).unwrap();
            }
            PlannedContent::Bytes(b) => std::fs::write(&path, b).unwrap(),
            PlannedContent::TomlKeys(_) => {}
        }
        if let Some(asset) = &f.asset
            && let Ok(mut sidecar) = db.sidecar_for(Path::new(&f.path), asset.id)
        {
            if let Some(s) = &asset.settings {
                sidecar.settings = s.clone();
            }
            sidecar.write(&Sidecar::path_for(&path)).unwrap();
        }
    }
    drop(db);
    out
}

fn db(root: &Path) -> AssetDb {
    let mut db = AssetDb::new(root, Box::new(DeterministicIdGen::new(3))).unwrap();
    db.register(Arc::new(concordia_ui::FontImporter));
    db.register(Arc::new(concordia_audio::SoundImporter));
    db.register(Arc::new(concordia_sparx::EffectImporter::default()));
    db
}

#[test]
fn assets_named_by_data_resources_and_scripts_are_imported_and_resolve_by_path() {
    let p = project();
    let doc = read_with(&p, &settings());
    let kind = |rel: &str| doc.assets.iter().find(|a| a.path == rel).map(|a| a.kind);
    // A data resource's links (directly and through a nested sub-resource).
    assert_eq!(kind("art/items/sword.png"), Some(IxAssetKind::Image));
    assert_eq!(kind("fonts/ui.ttf"), Some(IxAssetKind::Font));
    // A script literal, a folder built on, a format string's folder, an always_import folder.
    for rel in [
        "ui/frame.png",
        "ui/icons/potion.png",
        "ui/icons/gem.png",
        "ui/art/map.png",
        "ui/panels/corner.png",
        "ui/panels/deep/edge.png",
    ] {
        assert_eq!(kind(rel), Some(IxAssetKind::Image), "{rel}");
    }
    assert_eq!(kind("stray/unused.png"), None, "nothing names it");
    assert_eq!(kind("ui/odd.webp"), None, "the engine has no WebP importer");

    let entries = &doc.report.entries;
    let info = |object: &str, referrer: &str| {
        let found = entries.iter().find(|e| e.source_ref.object == object);
        let e = found.unwrap_or_else(|| panic!("no entry about {object}"));
        assert_eq!(e.severity, Severity::Info, "{e:?}");
        assert_eq!(e.feature, "referenced_asset");
        assert_eq!(e.source_ref.file, referrer, "{e:?}");
    };
    info(
        "godot:res://art/items/sword.png",
        "godot:res://items/sword.tres",
    );
    info("godot:res://fonts/ui.ttf", "godot:res://items/sword.tres");
    info("godot:res://ui/frame.png", "godot:res://ui/menu.gd");
    info("godot:res://ui/icons/gem.png", "godot:res://ui/menu.gd");
    info("godot:res://ui/panels/deep/edge.png", "concordia.toml");
    assert_reported(
        entries,
        "godot:res://ui/odd.webp",
        "referenced_asset",
        Severity::Dropped,
    );

    let plan = p.lower(&doc);
    let registry = read_registry(text(
        &plan,
        &format!("{DEST}/{}", concordia_assets::REGISTRY_FILE),
    ))
    .unwrap();
    let class_of = |source: &str| {
        registry
            .entries
            .iter()
            .find(|e| e.source == source)
            .map(|e| e.class.clone())
    };
    assert_eq!(
        class_of("godot:res://fonts/ui.ttf").as_deref(),
        Some("Font")
    );
    assert_eq!(
        class_of("godot:res://ui/icons/gem.png").as_deref(),
        Some("Image")
    );

    // Imported for real, then resolved by source path as gameplay scripts resolve them.
    let out = materialize(&plan);
    let mut db = db(out.path());
    let font_path = format!("{DEST}/assets/fonts/ui.ttf");
    let font_id = db.import(Path::new(&font_path)).unwrap().id;
    let font: concordia_ui::Font = db
        .load(
            &AssetRef::Asset {
                id: font_id,
                sub: None,
            },
            concordia_assets::AssetKind::Font,
        )
        .unwrap();
    assert_eq!(font.family, "Noto Sans Mono");
    let icon_path = format!("{DEST}/assets/ui/icons/gem.png");
    let icon_id = db.import(Path::new(&icon_path)).unwrap().id;
    drop(db);
    let data = ScriptData::new(out.path());
    assert_eq!(
        data.asset_ref("res://fonts/ui.ttf").unwrap(),
        AssetRef::Asset {
            id: font_id,
            sub: None
        }
    );
    assert_eq!(
        data.asset_ref("res://ui/icons/gem.png").unwrap(),
        AssetRef::Asset {
            id: icon_id,
            sub: None
        }
    );
    assert!(data.asset_ref("res://stray/unused.png").is_err());
}

const GLOW: &str = "shader_type spatial;
uniform vec4 glow : source_color = vec4(1.0, 0.5, 0.0, 1.0);
uniform float strength = 2.0;
void fragment() { ALBEDO = glow.rgb; EMISSION = glow.rgb * strength; }
";

const FX: &str = r#"extends Node3D

const GLOW := preload("res://shaders/glow.gdshader")

func make() -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = GLOW
	m.set_shader_parameter("strength", 4.0)
	return m

func stray() -> Shader:
	return load("res://shaders/missing.gdshader")
"#;

/// M21 21.45 (gap 47): a `.gdshader` only a script preloads (for a `ShaderMaterial` it builds)
/// is translated to a Slang material under the shader's own path, reported Info naming the
/// script, registered as a Material and resolved by `asset_ref`, as Unreal cooks a soft
/// reference's asset. A shader nothing names stays out.
#[test]
fn a_shader_only_a_script_preloads_becomes_a_material_under_its_path() {
    let p = Project::new();
    p.write("fx/fx.gd", FX);
    p.write("shaders/glow.gdshader", GLOW);
    p.write("shaders/unused.gdshader", GLOW);
    let doc = p.read();
    let glow = doc
        .materials
        .iter()
        .find(|m| m.id.as_str() == "godot:res://shaders/glow.gdshader")
        .unwrap_or_else(|| panic!("{:#?}", doc.materials));
    let slang = glow.slang.as_ref().expect("translated to Slang");
    assert!(slang.code.contains("strength"), "{}", slang.code);
    assert!(
        !doc.materials
            .iter()
            .any(|m| m.id.as_str().contains("unused") || m.id.as_str().contains("missing")),
        "a shader nothing names (or that doesn't exist) isn't imported"
    );
    let e = doc
        .report
        .entries
        .iter()
        .find(|e| {
            e.source_ref.object == "godot:res://shaders/glow.gdshader"
                && e.feature == "referenced_asset"
        })
        .expect("reported");
    assert_eq!(e.severity, Severity::Info);
    assert_eq!(e.source_ref.file, "godot:res://fx/fx.gd");

    let plan = p.lower(&doc);
    let registry = read_registry(text(
        &plan,
        &format!("{DEST}/{}", concordia_assets::REGISTRY_FILE),
    ))
    .unwrap();
    let entry = registry
        .entries
        .iter()
        .find(|e| e.source == "godot:res://shaders/glow.gdshader")
        .unwrap_or_else(|| panic!("{:#?}", registry.entries));
    assert_eq!(entry.class, "Material");

    let out = materialize(&plan);
    let mut db = db(out.path());
    let id = db.import(Path::new(&entry.path)).unwrap().id;
    let material = db
        .load_material(&AssetRef::Asset { id, sub: None })
        .unwrap();
    assert!(material.slang.is_some());
    assert!(material.parameters().contains_key("strength"));
    drop(db);
    let data = ScriptData::new(out.path());
    assert_eq!(
        data.asset_ref("res://shaders/glow.gdshader").unwrap(),
        AssetRef::Asset { id, sub: None }
    );
}

const MIST: &str = "shader_type fog;
void fog() {
    DENSITY = 1.0 - UVW.y;
    ALBEDO = vec3(0.9);
}
";

const MIST_FX: &str = r#"extends Node3D

const MIST := preload("res://shaders/mist.gdshader")

func make() -> ShaderMaterial:
	var m := ShaderMaterial.new()
	m.shader = MIST
	return m
"#;

/// A fog shader only a script preloads lowers in the Fog domain (its shader drives
/// `fog.density`, which only a fog volume's medium has), not as a blocked surface material.
#[test]
fn a_fog_shader_only_a_script_preloads_lowers_in_the_fog_domain() {
    let p = Project::new();
    p.write("fx/mist.gd", MIST_FX);
    p.write("shaders/mist.gdshader", MIST);
    let doc = p.read();
    let plan = p.lower(&doc);
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.severity == Severity::Blocked),
        "{:#?}",
        plan.report.entries
    );
    let text = plan
        .files
        .iter()
        .filter(|f| f.origin.as_deref() == Some("godot:res://shaders/mist.gdshader"))
        .find_map(|f| match &f.content {
            concordia_interchange::lower::PlannedContent::Text(t)
                if f.path.ends_with(".material.ron") =>
            {
                Some(t.clone())
            }
            _ => None,
        })
        .expect("the mist material is written");
    let material = concordia_assets::read_material(&text).unwrap();
    assert_eq!(material.domain, concordia_assets::MaterialDomain::Fog);
    material.validate().unwrap();
}

#[test]
fn without_the_setting_always_import_folders_stay_out_and_bad_settings_are_refused() {
    let p = project();
    let doc = p.read();
    assert!(
        !doc.assets.iter().any(|a| a.path == "ui/panels/corner.png"),
        "no script names res://ui/panels"
    );
    let bad = serde_json::json!({ "always_import": ["res://../outside"] });
    let err = format().read_with(p.path(), Some(&bad)).unwrap_err();
    assert!(err.to_string().contains("always_import"), "{err}");
    let unknown = serde_json::json!({ "import_everything": true });
    assert!(format().read_with(p.path(), Some(&unknown)).is_err());
}

/// What a translated weapon script became.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "test.Weapon", default)]
struct Weapon {
    weapon_scene: String,
    terrain_material: Option<AssetRef>,
    icon: Option<AssetRef>,
    drops: Vec<String>,
    level: Option<AssetRef>,
    trail: String,
}

const WEAPON_GD: &str = "extends Node3D\n\n@export var weapon_scene: PackedScene\n@export var terrain_material: ShaderMaterial\n@export var icon: Texture2D\n@export var drops: Array[PackedScene]\n@export var level: PackedScene\n@export var trail: Material\n";

const ARENA: &str = r#"[gd_scene load_steps=6 format=3]

[ext_resource type="Script" path="res://scripts/weapon.gd" id="1_weapon"]
[ext_resource type="PackedScene" path="res://weapons/sword.tscn" id="2_sword"]
[ext_resource type="PackedScene" path="res://weapons/axe.tscn" id="3_axe"]
[ext_resource type="Shader" path="res://shaders/terrain.gdshader" id="4_shader"]
[ext_resource type="Texture2D" path="res://art/axe_icon.png" id="5_icon"]

[sub_resource type="ShaderMaterial" id="ShaderMaterial_ground"]
shader = ExtResource("4_shader")

[node name="Arena" type="Node3D"]

[node name="Rack" type="Node3D" parent="."]
script = ExtResource("1_weapon")
weapon_scene = ExtResource("2_sword")
terrain_material = SubResource("ShaderMaterial_ground")
icon = ExtResource("5_icon")
drops = Array[PackedScene]([ExtResource("2_sword"), ExtResource("3_axe")])
level = ExtResource("2_sword")
trail = SubResource("ShaderMaterial_ground")
"#;

fn weapon_registry() -> TypeRegistry {
    let mut reg = registry();
    concordia_terra::register_component::<Weapon>(&mut reg).unwrap();
    reg
}

#[test]
fn exported_scenes_and_sub_resources_fill_bound_component_fields() {
    let p = Project::new();
    p.write("scripts/weapon.gd", WEAPON_GD);
    p.write("arena.tscn", ARENA);
    for w in ["sword", "axe"] {
        p.write(
            &format!("weapons/{w}.tscn"),
            &format!("[gd_scene format=3]\n\n[node name=\"{w}\" type=\"Node3D\"]\n"),
        );
    }
    p.write(
        "shaders/terrain.gdshader",
        "shader_type spatial;\n\nvoid fragment() {\n\tALBEDO = vec3(0.2, 0.6, 0.1);\n}\n",
    );
    p.bytes("art/axe_icon.png", &png());
    let doc = p.read();

    let rack = node(scene(&doc, "arena.tscn"), "Rack");
    let concordia_interchange::IxComponent::Script(s) = component(rack, "Script") else {
        unreachable!()
    };
    let sword = concordia_interchange::IxScriptRef::asset_ref(&s.field_values["weapon_scene"])
        .expect("a resource reference");
    assert_eq!(sword.id.as_str(), "godot:res://weapons/sword.tscn");
    assert_eq!(sword.path, "res://weapons/sword.tscn");
    assert!(
        doc.materials
            .iter()
            .any(|m| m.id.as_str() == "godot:res://arena.tscn::ShaderMaterial_ground"),
        "the exported sub-resource material is mapped"
    );
    assert!(
        doc.assets.iter().any(|a| a.path == "art/axe_icon.png"),
        "the exported texture is imported"
    );

    let reg = weapon_registry();
    let mut opts = opts(p.path());
    opts.scripts.insert(
        "scripts/weapon.gd".into(),
        ScriptAttachment {
            binding: ScriptBinding {
                component: "test.Weapon".into(),
                nodes: Default::default(),
                with: Default::default(),
            },
            builder: reg.get_by_name("test.Weapon").map(|r| r.json_builder()),
            with: Default::default(),
        },
    );
    let plan = concordia_interchange::lower(&doc, &opts).unwrap();
    let path = format!("{DEST}/scenes/arena.scene.ron");
    let arena = concordia_scene::read_scene(text(&plan, &path), &reg).unwrap();
    let weapon: Weapon = get(entity(&arena, "Rack"), "test.Weapon");
    assert_eq!(weapon.weapon_scene, "res://weapons/sword.tscn");
    assert_eq!(
        weapon.drops,
        ["res://weapons/sword.tscn", "res://weapons/axe.tscn"]
    );
    let material = weapon.terrain_material.expect("the material reference");
    // M21 21.111 (the reference port's gap 102): a text field naming a sub-resource holds the
    // asset it became (a script's `asset_ref` reads it), not `res://arena.tscn::<id>`.
    assert_eq!(weapon.trail, material.to_string());
    assert!(
        path_of(&plan, &material).ends_with(".material.ron"),
        "{material:?} is the lowered material"
    );
    let icon = weapon.icon.expect("the texture reference");
    assert_eq!(
        path_of(&plan, &icon),
        format!("{DEST}/assets/art/axe_icon.png")
    );
    assert_eq!(
        weapon.level, None,
        "a scene has no asset id: it keeps its default"
    );
    assert_reported(
        &plan.report.entries,
        "Rack",
        "Script.level",
        Severity::NeedsAgent,
    );
}

#[test]
fn a_five_one_ogg_imports_folded_to_stereo_and_is_info() {
    let p = Project::new();
    p.bytes("sfx/ambience.ogg", &silent_vorbis(6, 48_000, 9));
    let doc = p.read();
    let entry = doc
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.file == "godot:res://sfx/ambience.ogg" && e.feature == "channels")
        .expect("the downmix is reported");
    // M21 21.98: the fold is BS.775's (concordia-audio downmix_bs775), so Info.
    assert_eq!(entry.severity, Severity::Info);
    assert!(
        entry.message.contains("6 channels (5.1)"),
        "{}",
        entry.message
    );
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.severity == Severity::Blocked),
        "{:#?}",
        doc.report.entries
    );

    let plan = p.lower(&doc);
    let out = materialize(&plan);
    let mut db = db(out.path());
    let report = db
        .import(Path::new(&format!("{DEST}/assets/sfx/ambience.ogg")))
        .unwrap();
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("downmixed 6 channels")),
        "{:?}",
        report.notes
    );
    let sound: concordia_audio::Sound = db
        .load(
            &AssetRef::Asset {
                id: report.id,
                sub: None,
            },
            concordia_assets::AssetKind::Sound,
        )
        .unwrap();
    let concordia_audio::SoundBody::Decoded(data) = sound.body else {
        panic!("a short sound is decoded");
    };
    assert_eq!(data.channels(), concordia_audio::Channels::Stereo);
    assert_eq!(data.frames(), 8 * 128, "every short block after the first");
    assert!(data.samples().iter().all(|s| *s == 0.0), "silent");
}

const ARROW: &str = r#"extends Node3D

const ARROW_CODE := """
shader_type spatial;
render_mode unshaded, cull_disabled;
uniform vec4 color : source_color;
uniform float energy = 4.0;
void fragment() {
	ALBEDO = color.rgb * energy;
}
"""

const TRAIL_CODE: String = "shader_type spatial;\nrender_mode unshaded, blend_add;\nuniform float fade = 1.0;\nvoid fragment() { ALBEDO = vec3(fade); }"

const GREETING := """hello"""

func make() -> ShaderMaterial:
	var s := Shader.new()
	s.code = ARROW_CODE
	var m := ShaderMaterial.new()
	m.shader = s
	return m
"#;

/// M21 21.55 (gap 67): shader code a script holds in a constant (`Shader.new()` with
/// `code = NAME`) is translated to a Slang material under `res://<script>#<NAME>`, reported
/// Info naming the script, registered as a Material and resolved by `asset_ref` (Unreal authors
/// the material beside the actor). A string constant that isn't shader code stays out.
#[test]
fn shader_code_a_script_holds_in_a_constant_becomes_a_material() {
    let p = Project::new();
    p.write("fx/arrow.gd", ARROW);
    let doc = p.read();
    for (name, uniform) in [("ARROW_CODE", "energy"), ("TRAIL_CODE", "fade")] {
        let id = format!("godot:res://fx/arrow.gd#{name}");
        let m = doc
            .materials
            .iter()
            .find(|m| m.id.as_str() == id)
            .unwrap_or_else(|| panic!("{id}: {:#?}", doc.materials));
        assert_eq!(m.name, name);
        let slang = m.slang.as_ref().expect("translated to Slang");
        assert!(slang.code.contains(uniform), "{}", slang.code);
        let e = doc
            .report
            .entries
            .iter()
            .find(|e| e.source_ref.object == id && e.feature == "script_shader_code")
            .expect("reported");
        assert_eq!(e.severity, Severity::Info);
        assert_eq!(e.source_ref.file, "godot:res://fx/arrow.gd");
    }
    assert!(
        !doc.materials
            .iter()
            .any(|m| m.id.as_str().contains("GREETING")),
        "a constant that isn't shader code"
    );

    let plan = p.lower(&doc);
    let registry = read_registry(text(
        &plan,
        &format!("{DEST}/{}", concordia_assets::REGISTRY_FILE),
    ))
    .unwrap();
    let entry = registry
        .entries
        .iter()
        .find(|e| e.source == "godot:res://fx/arrow.gd#ARROW_CODE")
        .unwrap_or_else(|| panic!("{:#?}", registry.entries));
    assert_eq!(entry.class, "Material");

    let out = materialize(&plan);
    let mut db = db(out.path());
    let id = db.import(Path::new(&entry.path)).unwrap().id;
    let material = db
        .load_material(&AssetRef::Asset { id, sub: None })
        .unwrap();
    assert!(material.slang.is_some());
    assert!(material.parameters().contains_key("energy"));
    drop(db);
    let data = ScriptData::new(out.path());
    assert_eq!(
        data.asset_ref("res://fx/arrow.gd#ARROW_CODE").unwrap(),
        AssetRef::Asset { id, sub: None }
    );
}

const PILE: &str = r#"[gd_resource type="BoxMesh" format=3]

[resource]
size = Vector3(0.5, 0.25, 0.5)
"#;

const LOOT: &str = r#"extends Node3D

const PILE := preload("res://props/pile.tres")

func show_pile() -> void:
	var m := MeshInstance3D.new()
	m.mesh = PILE
	add_child(m)
"#;

/// M21 21.58: a mesh resource only a script preloads (`preload("res://….tres")`, also binary
/// `.res`) is imported as a mesh under its own path, so `asset_ref` finds it; one nothing names
/// stays out.
#[test]
fn a_mesh_resource_only_a_script_preloads_is_imported_under_its_path() {
    let p = Project::new();
    p.write("loot/loot.gd", LOOT);
    p.write("props/pile.tres", PILE);
    p.write("props/unused.tres", PILE);
    let doc = p.read();
    let ids: Vec<&str> = doc.meshes.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&"godot:res://props/pile.tres"), "{ids:?}");
    assert!(!ids.iter().any(|i| i.contains("unused")), "{ids:?}");
    let e = doc
        .report
        .entries
        .iter()
        .find(|e| {
            e.source_ref.object == "godot:res://props/pile.tres" && e.feature == "referenced_asset"
        })
        .unwrap_or_else(|| panic!("{:#?}", doc.report.entries));
    assert_eq!(e.severity, Severity::Info);
    assert_eq!(e.source_ref.file, "godot:res://loot/loot.gd");

    let plan = p.lower(&doc);
    let registry = read_registry(text(
        &plan,
        &format!("{DEST}/{}", concordia_assets::REGISTRY_FILE),
    ))
    .unwrap();
    assert!(
        registry
            .entries
            .iter()
            .any(|e| e.source.contains("props/pile.tres")),
        "registered under its source path: {:#?}",
        registry.entries
    );
}
