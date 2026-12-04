//! `.import` sidecars.

use concordia_import_godot::import_file::ImportFile;
use concordia_import_godot::text::{GodotVariant, PropertyList};
use concordia_import_godot::{ResPath, Uid};

use crate::support::fixture;

fn res(path: &str) -> ResPath {
    ResPath::new(path).expect("res path")
}

#[test]
fn import_file_settings_parse() {
    let model = ImportFile::parse(&fixture("model.glb.import")).expect("model import");
    assert_eq!(model.remap.importer.as_deref(), Some("scene"));
    assert_eq!(model.remap.importer_version, Some(1));
    assert_eq!(model.remap.resource_type.as_deref(), Some("PackedScene"));
    assert_eq!(
        model.remap.uid,
        Uid::parse("uid://bmodel0glb0imp1").expect("uid")
    );
    let imported = res("res://.godot/imported/model.glb-0123456789abcdef0123456789abcdef.scn");
    assert_eq!(model.remap.path.as_ref(), Some(&imported));
    assert_eq!(model.deps.source_file, Some(res("res://models/model.glb")));
    assert_eq!(model.deps.dest_files, [imported]);
    assert_eq!(
        model.params.value("nodes/root_scale"),
        Some(&GodotVariant::Float(1.0))
    );
    assert_eq!(
        model.params.value("animation/fps"),
        Some(&GodotVariant::Int(30))
    );
    let wood = model
        .params
        .value("_subresources")
        .and_then(|s| s.get("materials"))
        .and_then(|m| m.get("Wood"))
        .and_then(|w| w.get("use_external/enabled"));
    assert_eq!(wood, Some(&GodotVariant::Bool(false)));
    assert_eq!(model.params.len(), 12);

    let texture = ImportFile::parse(&fixture("texture.png.import")).expect("texture import");
    assert_eq!(texture.remap.path, None);
    let platforms: Vec<_> = texture
        .remap
        .platform_paths
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(platforms, ["s3tc", "etc2"]);
    assert!(texture.remap.extra.is_empty(), "{:?}", texture.remap.extra);
    assert_eq!(
        texture
            .remap
            .metadata
            .as_ref()
            .and_then(|m| m.get("vram_texture")),
        Some(&GodotVariant::Bool(true))
    );
    assert_eq!(texture.deps.dest_files.len(), 2);
    assert_eq!(
        texture.params.value("compress/mode"),
        Some(&GodotVariant::Int(2))
    );
}

#[test]
fn import_file_rejects_bad_paths_and_unknown_sections() {
    assert!(ImportFile::parse("[deps]\nsource_file=\"C:/x.png\"\n").is_err());
    assert!(ImportFile::parse("[remap]\nuid=5\n").is_err());
    assert!(ImportFile::parse("[node]\n").is_err());
    let skipped = ImportFile::parse("[remap]\n\nimporter=\"skip\"\n").expect("skip import");
    assert_eq!(skipped.remap.importer.as_deref(), Some("skip"));
}
