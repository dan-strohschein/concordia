//! tscn/tres sections and instanced-scene flattening.

use concordia_import_godot::document::{DocumentKind, ResourceDocument};
use concordia_import_godot::instance::{FlatScene, SceneLibrary, SourceId, flatten};
use concordia_import_godot::text::{
    Format, GodotVariant, ParseErrorKind, PropertyList, ResourceRef,
};
use concordia_import_godot::{ResPath, Uid};

use crate::support::fixture;

fn parse(name: &str) -> ResourceDocument {
    ResourceDocument::parse(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn res(path: &str) -> ResPath {
    ResPath::new(path).expect("res path")
}

fn uid(text: &str) -> Uid {
    Uid::parse(text).expect("uid").expect("not invalid")
}

#[test]
fn tscn_parser_reads_header_ext_sub_nodes_connections() {
    let src = fixture("level.tscn");
    let doc = parse("level.tscn");
    let h = &doc.header;
    assert_eq!(h.kind, DocumentKind::Scene);
    assert_eq!(h.format, Format::V3);
    assert_eq!(h.load_steps, Some(5));
    assert_eq!(h.uid, Some(uid("uid://blevel0scene0f1")));

    let ext: Vec<_> = doc
        .ext_resources
        .iter()
        .map(|e| (e.id.as_str(), e.type_name.as_str(), e.path.as_str()))
        .collect();
    assert_eq!(
        ext,
        [
            ("1_door", "PackedScene", "res://door.tscn"),
            ("2_lvl", "Script", "res://scripts/level.gd")
        ]
    );
    assert_eq!(doc.ext_resources[0].uid, Some(uid("uid://bdoor0scene0fx1")));
    assert_eq!(doc.ext_resources[1].uid, None);

    let sub: Vec<_> = doc
        .sub_resources
        .iter()
        .map(|s| (s.id.as_str(), s.type_name.as_str()))
        .collect();
    assert_eq!(
        sub,
        [
            ("Environment_fog", "Environment"),
            ("StandardMaterial3D_red", "StandardMaterial3D")
        ]
    );
    assert_eq!(
        doc.sub_resources[1].properties.value("uv1_scale"),
        Some(&GodotVariant::Vector3([2.0, 2.0, 1.0]))
    );

    let names: Vec<_> = doc.nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Level",
            "World",
            "Props",
            "Crate",
            "FrontDoor",
            "Panel",
            "Knob",
            "LateDoor"
        ]
    );
    let root = &doc.nodes[0];
    assert_eq!(
        (
            root.type_name.as_deref(),
            root.parent.as_deref(),
            root.unique_id
        ),
        (Some("Node3D"), None, Some(1))
    );
    assert_eq!(
        root.properties.value("script"),
        Some(&GodotVariant::Resource(ResourceRef::External(
            "2_lvl".into()
        )))
    );
    let props = &doc.nodes[2];
    assert_eq!(props.groups, ["props", "static"]);
    let door = &doc.nodes[4];
    assert_eq!(door.parent.as_deref(), Some("Props"));
    assert_eq!(door.type_name, None);
    assert_eq!(door.instance, Some(ResourceRef::External("1_door".into())));
    assert_eq!(
        door.properties.value("locked"),
        Some(&GodotVariant::Bool(true))
    );
    let panel = &doc.nodes[5];
    assert_eq!(
        (panel.parent.as_deref(), panel.index, panel.unique_id),
        (Some("Props/FrontDoor/Hinge"), Some(0), Some(1004))
    );
    let late = &doc.nodes[7];
    assert_eq!(late.instance_placeholder, Some(res("res://door.tscn")));
    assert_eq!(
        &src[late.span.start..late.span.end],
        "[node name=\"LateDoor\" parent=\".\" unique_id=7 instance_placeholder=\"res://door.tscn\"]"
    );

    assert_eq!(doc.connections.len(), 2);
    let c = &doc.connections[0];
    assert_eq!(
        (
            c.signal.as_str(),
            c.from.as_str(),
            c.to.as_str(),
            c.method.as_str(),
            c.flags
        ),
        (
            "body_entered",
            "Props/FrontDoor",
            ".",
            "_on_door_entered",
            Some(3)
        )
    );
    assert_eq!(
        c.binds,
        [GodotVariant::Int(1), GodotVariant::String("front".into())]
    );
    assert_eq!(doc.connections[1].unbinds, Some(1));
    assert_eq!(
        doc.editables
            .iter()
            .map(|e| e.path.as_str())
            .collect::<Vec<_>>(),
        ["Props/FrontDoor"]
    );
    assert_eq!(doc.resource, None);
}

#[test]
fn tres_header_reads_type_and_script_class() {
    let doc = parse("item_data.tres");
    assert_eq!(doc.header.kind, DocumentKind::Resource);
    assert_eq!(doc.header.resource_type.as_deref(), Some("Resource"));
    assert_eq!(doc.header.script_class.as_deref(), Some("ItemData"));
    assert_eq!(doc.header.load_steps, Some(3));
    let main = doc.resource.as_ref().expect("[resource]");
    assert_eq!(main.properties.value("stack"), Some(&GodotVariant::Int(12)));
    assert!(doc.nodes.is_empty());
}

/// Whether an error kind is the expected one.
type KindCheck = fn(&ParseErrorKind) -> bool;

#[test]
fn models_reject_what_godot_rejects() {
    let cases: &[(&str, KindCheck)] = &[
        ("[gd_scene format=2]\n", |k| {
            matches!(k, ParseErrorKind::UnsupportedFormat(2))
        }),
        ("[gd_scene]\n", |k| {
            matches!(k, ParseErrorKind::MissingAttribute { .. })
        }),
        (
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node\"]\nx = SubResource(\"S\")\n",
            |k| matches!(k, ParseErrorKind::UndeclaredReference(_)),
        ),
        (
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node\"]\nx = ExtResource(\"1\")\n",
            |k| matches!(k, ParseErrorKind::UndeclaredReference(_)),
        ),
        (
            "[gd_scene format=3]\n[ext_resource type=\"Script\" path=\"res://a.gd\" id=\"1\"]\n[ext_resource type=\"Script\" path=\"res://b.gd\" id=\"1\"]\n",
            |k| matches!(k, ParseErrorKind::DuplicateId(_)),
        ),
        (
            "[gd_scene format=3]\n[ext_resource type=\"Script\" path=\"../a.gd\" id=\"1\"]\n",
            |k| matches!(k, ParseErrorKind::InvalidResPath(_)),
        ),
        (
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node\"]\n[node name=\"B\" type=\"Node\"]\n",
            |k| matches!(k, ParseErrorKind::InvalidTree(_)),
        ),
        (
            "[gd_resource type=\"Resource\" format=3]\n[node name=\"A\" type=\"Node\"]\n",
            |k| matches!(k, ParseErrorKind::UnexpectedSection(_)),
        ),
        ("[gd_scene format=3]\n[resource]\n", |k| {
            matches!(k, ParseErrorKind::UnexpectedSection(_))
        }),
        ("[gd_scene format=3]\n[node name=3 type=\"Node\"]\n", |k| {
            matches!(k, ParseErrorKind::WrongType { .. })
        }),
        ("[gd_scene format=3 uid=\"uid://NOT VALID\"]\n", |k| {
            matches!(k, ParseErrorKind::InvalidUid(_))
        }),
    ];
    let more: &[(&str, KindCheck)] = &[
        (
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node\" parent=\".\"]\n",
            |k| matches!(k, ParseErrorKind::InvalidTree(_)),
        ),
        (
            "[gd_resource type=\"Resource\" format=3]\n[resource]\na = 1\n[resource]\nb = 2\n",
            |k| matches!(k, ParseErrorKind::UnexpectedSection(_)),
        ),
    ];
    for (src, expected) in cases.iter().chain(more) {
        let err = ResourceDocument::parse(src).expect_err(src);
        assert!(expected(&err.kind), "{src:?} gave {err}");
        assert!(err.span.end <= src.len());
    }
}

fn library() -> SceneLibrary {
    let mut lib = SceneLibrary::default();
    lib.scenes
        .insert(res("res://door.tscn"), parse("door.tscn"));
    lib
}

fn node<'a>(flat: &'a FlatScene, path: &str) -> &'a concordia_import_godot::instance::FlatNode {
    flat.nodes
        .iter()
        .find(|n| n.path == path)
        .unwrap_or_else(|| panic!("no node {path}"))
}

#[test]
fn instanced_scene_overrides_merge_in_document_order() {
    let level = parse("level.tscn");
    let flat = flatten(&res("res://level.tscn"), &level, &library()).expect("flatten");
    assert_eq!(
        flat.sources,
        [res("res://level.tscn"), res("res://door.tscn")]
    );

    let paths: Vec<_> = flat.nodes.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            ".",
            "World",
            "Props",
            "Props/Crate",
            "Props/FrontDoor",
            "Props/FrontDoor/Shape",
            "Props/FrontDoor/Hinge",
            "Props/FrontDoor/Hinge/Panel",
            "Props/FrontDoor/Hinge/Knob",
            "LateDoor",
        ]
    );

    let door = node(&flat, "Props/FrontDoor");
    assert_eq!(door.name, "FrontDoor");
    assert_eq!(door.type_name.as_deref(), Some("Area3D"));
    assert_eq!(door.unique_id, Some(5));
    assert_eq!(door.groups, ["doors"]);
    assert_eq!(door.instances, [SourceId(1)]);
    let keys: Vec<_> = door
        .properties
        .iter()
        .map(|p| (p.key.as_str(), p.source))
        .collect();
    assert_eq!(
        keys,
        [
            ("script", SourceId(1)),
            ("locked", SourceId(0)),
            ("transform", SourceId(0))
        ]
    );
    let locked = door
        .properties
        .iter()
        .find(|p| p.key == "locked")
        .expect("locked");
    assert_eq!(locked.value, GodotVariant::Bool(true));
    let script = &door.properties[0];
    assert_eq!(
        script.value,
        GodotVariant::Resource(ResourceRef::External("1_door".into()))
    );

    let panel = node(&flat, "Props/FrontDoor/Hinge/Panel");
    assert_eq!(panel.type_name.as_deref(), Some("MeshInstance3D"));
    assert_eq!(panel.source, SourceId(1));
    let values: Vec<_> = panel
        .properties
        .iter()
        .map(|p| (p.key.as_str(), p.value.clone(), p.source))
        .collect();
    assert_eq!(
        values,
        [
            ("visible", GodotVariant::Bool(false), SourceId(0)),
            ("cast_shadow", GodotVariant::Int(1), SourceId(1)),
        ]
    );
    let hinge = node(&flat, "Props/FrontDoor/Hinge");
    assert_eq!(hinge.source, SourceId(1));
    assert_eq!(
        node(&flat, "Props/FrontDoor/Hinge/Knob").source,
        SourceId(0)
    );

    let late = node(&flat, "LateDoor");
    assert_eq!(late.instance_placeholder, Some(res("res://door.tscn")));
    assert!(late.instances.is_empty());

    let conns: Vec<_> = flat
        .connections
        .iter()
        .map(|c| (c.from.as_str(), c.to.as_str(), c.method.as_str(), c.source))
        .collect();
    assert_eq!(
        conns,
        [
            (
                "Props/FrontDoor",
                "Props/FrontDoor",
                "_on_body_entered",
                SourceId(1)
            ),
            ("Props/FrontDoor", ".", "_on_door_entered", SourceId(0)),
            ("Props", ".", "_on_props_gone", SourceId(0)),
        ]
    );
    assert!(flat.unresolved.is_empty());
}

#[test]
fn later_overrides_win_and_missing_targets_are_reported() {
    let outer = "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://door.tscn\" id=\"1\"]\n\n\
[node name=\"Root\" type=\"Node3D\"]\n\n\
[node name=\"D\" parent=\".\" instance=ExtResource(\"1\")]\nlocked = true\n\n\
[node name=\"Panel\" parent=\"D/Hinge\"]\nvisible = false\n\n\
[node name=\"Panel\" parent=\"D/Hinge\"]\nvisible = true\n\n\
[node name=\"Ghost\" parent=\"D/Hinge\"]\nvisible = true\n";
    let doc = ResourceDocument::parse(outer).expect("outer");
    let flat = flatten(&res("res://outer.tscn"), &doc, &library()).expect("flatten");
    let panel = node(&flat, "D/Hinge/Panel");
    assert_eq!(
        panel
            .properties
            .iter()
            .find(|p| p.key == "visible")
            .map(|p| &p.value),
        Some(&GodotVariant::Bool(true))
    );
    assert_eq!(flat.unresolved.len(), 1);
    assert_eq!(flat.unresolved[0].path, "D/Hinge/Ghost");
}

#[test]
fn inherited_scenes_and_cycles() {
    let inherited = "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://door.tscn\" id=\"1\"]\n\n\
[node name=\"BigDoor\" instance=ExtResource(\"1\")]\nlocked = true\n";
    let doc = ResourceDocument::parse(inherited).expect("inherited");
    let flat = flatten(&res("res://big_door.tscn"), &doc, &library()).expect("flatten");
    let root = node(&flat, ".");
    assert_eq!(
        (root.name.as_str(), root.type_name.as_deref()),
        ("BigDoor", Some("Area3D"))
    );
    assert_eq!(flat.nodes.len(), 4);

    let selfish = "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://loop.tscn\" id=\"1\"]\n\n\
[node name=\"Loop\" type=\"Node\"]\n\n[node name=\"Again\" parent=\".\" instance=ExtResource(\"1\")]\n";
    let loop_doc = ResourceDocument::parse(selfish).expect("loop");
    let mut lib = library();
    lib.scenes.insert(res("res://loop.tscn"), loop_doc.clone());
    let err = flatten(&res("res://loop.tscn"), &loop_doc, &lib).unwrap_err();
    assert!(
        matches!(
            err,
            concordia_import_godot::instance::InstanceError::Cycle(_)
        ),
        "{err}"
    );
    let err = flatten(&res("res://loop.tscn"), &loop_doc, &SceneLibrary::default()).unwrap_err();
    assert!(
        matches!(
            err,
            concordia_import_godot::instance::InstanceError::SceneNotFound { .. }
        ),
        "{err}"
    );
}

#[test]
fn res_paths_are_validated() {
    assert_eq!(
        ResPath::new("res://a/b.gd").map(|p| p.relative().to_owned()),
        Ok("a/b.gd".to_owned())
    );
    for bad in [
        "res://a/../b.gd",
        "res://../b.gd",
        "res:///abs.gd",
        "res://a\\b.gd",
        "res://",
        "a/b.gd",
    ] {
        assert!(
            matches!(ResPath::new(bad), Err(ParseErrorKind::InvalidResPath(_))),
            "{bad:?} accepted"
        );
    }
}

#[test]
fn override_groups_are_merged_without_duplicates() {
    let outer = "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://door.tscn\" id=\"1\"]\n\n\
[node name=\"Root\" type=\"Node3D\"]\n\n\
[node name=\"D\" parent=\".\" instance=ExtResource(\"1\") groups=[\"doors\", \"red\", \"doors\"]]\n";
    let doc = ResourceDocument::parse(outer).expect("outer");
    let flat = flatten(&res("res://outer.tscn"), &doc, &library()).expect("flatten");
    assert_eq!(node(&flat, "D").groups, ["doors", "red"]);
}
