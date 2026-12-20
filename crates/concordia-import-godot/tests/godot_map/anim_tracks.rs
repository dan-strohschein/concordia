//! Property tracks past the player's own scene (M21, after 21.20): tracks reach into instanced
//! scenes and models, tracks on nodes the scene lacks are kept by name, and material colour and
//! per-instance parameter tracks key the node's `MaterialParams`.

use concordia_assets::ParamValue;
use concordia_interchange::*;

use crate::support::*;

/// The sampled clip named `name`.
fn clip<'d>(doc: &'d IxDocument, name: &str) -> &'d IxSampledClip {
    doc.animations
        .iter()
        .find(|a| a.name == name)
        .and_then(|a| a.sampled.as_ref())
        .unwrap_or_else(|| panic!("{name} is sampled: {:?}", doc.report.entries))
}

/// The track keying node `node`.
fn track<'c>(clip: &'c IxSampledClip, node: &str) -> &'c IxPropertyTrack {
    clip.properties
        .iter()
        .find(|t| t.node == node)
        .unwrap_or_else(|| panic!("no track on {node}: {:?}", clip.properties))
}

/// Report entries whose message contains `needle`.
fn entries<'d>(doc: &'d IxDocument, needle: &str) -> Vec<&'d ReportEntry> {
    doc.report
        .entries
        .iter()
        .filter(|e| e.message.contains(needle))
        .collect()
}

/// The numbers of key `k`.
fn numbers(t: &IxPropertyTrack, k: usize) -> &[f64] {
    match &t.keys[k].value {
        IxPropertyValue::Numbers(v) => v,
        other => panic!("numbers: {other:?}"),
    }
}

/// A value track `i` on `path` with two keys.
fn value_track(i: usize, path: &str, a: &str, b: &str) -> String {
    format!(
        "tracks/{i}/type = \"value\"\ntracks/{i}/path = NodePath(\"{path}\")\ntracks/{i}/interp = 1\n\
         tracks/{i}/keys = {{\n\"times\": PackedFloat32Array(0, 1),\n\"transitions\": \
         PackedFloat32Array(1, 1),\n\"update\": 0,\n\"values\": [{a}, {b}]\n}}\n"
    )
}

/// A `position_3d` track `i` on `path`.
fn position_track(i: usize, path: &str) -> String {
    format!(
        "tracks/{i}/type = \"position_3d\"\ntracks/{i}/path = NodePath(\"{path}\")\n\
         tracks/{i}/interp = 1\ntracks/{i}/keys = PackedFloat32Array(0, 1, 0, 0, 0, 1, 1, 0, 2, 0)\n"
    )
}

/// A scene whose player autoplays clip `go` of `tracks`, with `head` resources and `nodes`.
fn scene(head: &str, tracks: &str, nodes: &str) -> String {
    format!(
        "[gd_scene format=3]\n\n{head}\n[sub_resource type=\"Animation\" id=\"go\"]\n\
         resource_name = \"go\"\nlength = 1.0\n{tracks}\n\
         [sub_resource type=\"AnimationLibrary\" id=\"lib\"]\n_data = {{\n&\"go\": SubResource(\"go\")\n}}\n\n\
         [node name=\"Root\" type=\"Node3D\"]\n\n{nodes}\n\
         [node name=\"AnimationPlayer\" type=\"AnimationPlayer\" parent=\".\"]\n\
         libraries = {{\n&\"\": SubResource(\"lib\")\n}}\nautoplay = \"go\"\n"
    )
}

/// The sub-scene instanced as `Door`: a `Panel` under its root.
const DOOR: &str = r#"[gd_scene format=3]

[node name="Door" type="Node3D"]

[node name="Frame" type="Node3D" parent="."]

[node name="Panel" type="Node3D" parent="Frame"]
"#;

#[test]
fn tracks_reach_into_instanced_scenes_and_models() {
    let p = Project::new();
    p.write("scenes/door.tscn", DOOR);
    p.cube_glb("models/crate.glb");
    let head = "[ext_resource type=\"PackedScene\" path=\"res://scenes/door.tscn\" id=\"1_door\"]\n\
                [ext_resource type=\"PackedScene\" path=\"res://models/crate.glb\" id=\"2_crate\"]\n";
    let tracks = [
        value_track(
            0,
            "Door/Frame/Panel:position",
            "Vector3(0, 0, 0)",
            "Vector3(1, 0, 0)",
        ),
        value_track(1, "Crate/mesh:visible", "true", "false"),
        position_track(2, "Crate/mesh"),
    ]
    .concat();
    let nodes = "[node name=\"Door\" parent=\".\" instance=ExtResource(\"1_door\")]\n\n\
                 [node name=\"Crate\" parent=\".\" instance=ExtResource(\"2_crate\")]\n";
    p.write("scenes/main.tscn", &scene(head, &tracks, nodes));
    let doc = p.read();
    let go = clip(&doc, "go");
    assert_eq!(go.properties.len(), 3, "{:?}", doc.report.entries);
    assert_eq!(
        track(go, "Door/Frame/Panel").property,
        IxAnimProperty::Translation
    );
    let crate_tracks: Vec<&IxAnimProperty> = go
        .properties
        .iter()
        .filter(|t| t.node == "Crate/mesh")
        .map(|t| &t.property)
        .collect();
    assert_eq!(
        crate_tracks,
        [&IxAnimProperty::Visible, &IxAnimProperty::Translation],
        "a model's node, flattened from its outline"
    );
    assert!(
        entries(&doc, "root_node doesn't have").is_empty(),
        "every path resolves: {:?}",
        doc.report.entries
    );
    let main = doc
        .scenes
        .iter()
        .find(|s| s.name == "main")
        .expect("main scene");
    for path in ["Door/Frame/Panel", "Crate/mesh"] {
        assert!(
            main.nodes.iter().any(|n| n.id.as_str() == path),
            "{path} is an entity the clip names: {:?}",
            main.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>()
        );
    }
}

#[test]
fn tracks_on_nodes_the_scene_lacks_are_kept_by_name() {
    let p = Project::new();
    let tracks = [
        position_track(0, "Ghost"),
        value_track(1, "Ghost:visible", "true", "false"),
        value_track(2, "Ghost:light_energy", "1.0", "2.0"),
        value_track(3, "Ghost:rotation", "Vector3(0, 0, 0)", "Vector3(0, 1, 0)"),
        value_track(
            4,
            "%Unique:position",
            "Vector3(0, 0, 0)",
            "Vector3(0, 1, 0)",
        ),
    ]
    .concat();
    p.write("scenes/main.tscn", &scene("", &tracks, ""));
    let doc = p.read();
    let go = clip(&doc, "go");
    let kept: Vec<(&str, &IxAnimProperty)> = go
        .properties
        .iter()
        .map(|t| (t.node.as_str(), &t.property))
        .collect();
    assert_eq!(
        kept,
        [
            ("Ghost", &IxAnimProperty::Translation),
            ("Ghost", &IxAnimProperty::Visible)
        ]
    );
    // M21 21.74: one Info entry per clip names the absent nodes (it was Approximated per track).
    let kept_notes = entries(&doc, "resolve by name when the clip plays");
    assert_eq!(kept_notes.len(), 1, "{:?}", doc.report.entries);
    assert_eq!(kept_notes[0].severity, Severity::Info);
    assert!(
        kept_notes[0]
            .message
            .contains("go: tracks on 1 node(s) the player's root_node doesn't have (\"Ghost\")"),
        "{}",
        kept_notes[0].message
    );
    for needle in ["light_energy", "Ghost:rotation\"", "scene-unique"] {
        let found = entries(&doc, needle);
        assert!(
            found
                .iter()
                .any(|e| e.severity == Severity::Dropped && e.message.contains("not imported")),
            "{needle}: {:?}",
            doc.report.entries
        );
    }
    assert_eq!(entries(&doc, "isn't in the scene").len(), 2);
}

/// M21 21.74: a scene instancing one whose player keys absent nodes doesn't report them again;
/// the instanced scene's own import does, once per clip however many tracks there are.
#[test]
fn absent_track_nodes_are_reported_once_by_the_declaring_scene() {
    let p = Project::new();
    let tracks = [
        position_track(0, "Cell"),
        position_track(1, "Cell_001"),
        value_track(2, "Cell:visible", "true", "false"),
        position_track(3, "Cell_002"),
        position_track(4, "Cell_003"),
    ]
    .concat();
    p.write("scenes/hero.tscn", &scene("", &tracks, ""));
    p.write(
        "scenes/level.tscn",
        "[gd_scene format=3]

         [ext_resource type=\"PackedScene\" path=\"res://scenes/hero.tscn\" id=\"1_hero\"]

         [node name=\"Level\" type=\"Node3D\"]

         [node name=\"Hero\" parent=\".\" instance=ExtResource(\"1_hero\")]
",
    );
    let doc = p.read();
    let kept = entries(&doc, "root_node doesn't have");
    assert_eq!(kept.len(), 1, "{kept:#?}");
    assert_eq!(kept[0].source_ref.file, "godot:res://scenes/hero.tscn");
    assert_eq!(kept[0].severity, Severity::Info);
    assert!(
        kept[0]
            .message
            .contains("4 node(s) the player's root_node doesn't have (\"Cell\", \"Cell_001\", \"Cell_002\", 1 more)"),
        "{}",
        kept[0].message
    );
}

/// Two meshes sharing the green material `green` (sRGB 0.5 red after the first key); `Body`'s
/// colour is animated.
const MESHES: &str = r#"[sub_resource type="BoxMesh" id="box"]

[sub_resource type="StandardMaterial3D" id="green"]
albedo_color = Color(0, 1, 0, 1)

[sub_resource type="StandardMaterial3D" id="glow"]
emission_enabled = true
emission = Color(1, 1, 1, 1)
"#;

const MESH_NODES: &str = r#"[node name="Body" type="MeshInstance3D" parent="."]
mesh = SubResource("box")
surface_material_override/0 = SubResource("green")

[node name="Twin" type="MeshInstance3D" parent="."]
mesh = SubResource("box")
surface_material_override/0 = SubResource("green")

[node name="Lamp" type="MeshInstance3D" parent="."]
mesh = SubResource("box")
material_override = SubResource("glow")

[node name="Bare" type="MeshInstance3D" parent="."]
mesh = SubResource("box")
"#;

#[test]
fn material_colour_tracks_become_per_instance_base_colours() {
    let p = Project::new();
    let tracks = [
        value_track(
            0,
            "Body:surface_material_override/0:albedo_color",
            "Color(0, 1, 0, 1)",
            "Color(0.5, 1, 0, 1)",
        ),
        value_track(
            1,
            "Body:surface_material_override/0:albedo_color:a",
            "1.0",
            "0.5",
        ),
        value_track(
            2,
            "Lamp:material_override:emission",
            "Color(1, 1, 1, 1)",
            "Color(0, 0, 0, 1)",
        ),
        value_track(
            3,
            "Bare:material_override:albedo_color",
            "Color(1, 1, 1, 1)",
            "Color(0, 0, 0, 1)",
        ),
    ]
    .concat();
    p.write("scenes/main.tscn", &scene(MESHES, &tracks, MESH_NODES));
    let doc = p.read();
    let go = clip(&doc, "go");
    assert_eq!(go.properties.len(), 2, "{:?}", doc.report.entries);
    let colour = IxAnimProperty::MaterialParameter {
        name: "albedo_color".into(),
        width: 4,
    };
    let (whole, alpha) = (&go.properties[0], &go.properties[1]);
    assert_eq!((&whole.property, whole.element), (&colour, None));
    let end = numbers(whole, 1);
    assert!(
        (end[0] - 0.214).abs() < 1e-3,
        "sRGB 0.5 is linear 0.214: {end:?}"
    );
    assert_eq!(end[3], 1.0, "alpha stays linear");
    assert_eq!((&alpha.property, alpha.element), (&colour, Some(3)));
    assert_eq!(numbers(alpha, 1), [0.5], "alpha keys aren't converted");

    // The shared material declares the parameter at its own colour; only the animated node holds
    // a value.
    let green = doc
        .materials
        .iter()
        .find(|m| m.id.as_str().ends_with("::green"))
        .expect("the green material");
    assert_eq!(green.instance_parameters.len(), 1, "{green:?}");
    let declared = &green.instance_parameters[0];
    assert_eq!(declared.name, "albedo_color");
    assert_eq!(declared.default, ParamValue::Color([0.0, 1.0, 0.0, 1.0]));
    assert_eq!(declared.drives, Some(IxPbrInput::BaseColor));
    let params = |node: &str| {
        doc.scenes
            .iter()
            .flat_map(|s| &s.nodes)
            .find(|n| n.id.as_str() == node)
            .and_then(|n| {
                n.components.iter().find_map(|c| match c {
                    IxComponent::MaterialParams(p) => Some(p.clone()),
                    _ => None,
                })
            })
    };
    let body = params("Body").expect("Body holds the parameter");
    assert_eq!(
        body.values["albedo_color"],
        ParamValue::Color([0.0, 1.0, 0.0, 1.0])
    );
    assert!(
        params("Twin").is_none(),
        "an unanimated node keeps the material's colour"
    );

    // Twin draws the same material in the same scene: Godot recolours it too (21.88).
    let shared = entries(&doc, "the other nodes of this scene drawing it");
    assert_eq!(shared.len(), 2, "{:?}", doc.report.entries);
    assert!(shared.iter().all(|e| e.severity == Severity::Approximated));
    let emission = entries(&doc, "only albedo_color maps");
    assert_eq!(emission.len(), 1, "{:?}", doc.report.entries);
    assert_eq!(emission[0].severity, Severity::Dropped);
    assert_eq!(entries(&doc, "names no material").len(), 1);

    // Lowered: the clip writes MaterialParams, the material's graph declares the parameter, and
    // nothing about it is dropped.
    let plan = p.lower(&doc);
    let text = crate::anim::file(&plan, "go.clip.ron");
    assert!(text.contains("\"/values/albedo_color/Color\""), "{text}");
    assert!(text.contains("\"/values/albedo_color/Color/3\""), "{text}");
    let material = plan
        .files
        .iter()
        .find_map(|f| match &f.content {
            concordia_interchange::lower::PlannedContent::Text(t)
                if f.path.ends_with(".material.ron") && t.contains("instance.color") =>
            {
                Some(t)
            }
            _ => None,
        })
        .expect("a material declaring the colour");
    assert!(material.contains("albedo_color"), "{material}");
    assert!(
        plan.report
            .entries
            .iter()
            .all(|e| e.feature != "instance_parameter"),
        "{:?}",
        plan.report.entries
    );
}

const SHADER: &str = "shader_type spatial;
instance uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
instance uniform float pulse = 0.0;
void fragment() { ALBEDO = tint.rgb * (1.0 + pulse); }
";

#[test]
fn instance_parameter_tracks_key_material_params() {
    let p = Project::new();
    p.write("shaders/glow.gdshader", SHADER);
    let head = "[ext_resource type=\"Shader\" path=\"res://shaders/glow.gdshader\" id=\"1_glow\"]\n\n\
                [sub_resource type=\"BoxMesh\" id=\"box\"]\n\n\
                [sub_resource type=\"ShaderMaterial\" id=\"glow\"]\nshader = ExtResource(\"1_glow\")\n";
    let nodes = "[node name=\"Orb\" type=\"MeshInstance3D\" parent=\".\"]\n\
                 mesh = SubResource(\"box\")\nmaterial_override = SubResource(\"glow\")\n\
                 instance_shader_parameters/pulse = 0.25\n";
    let tracks = [
        value_track(
            0,
            "Orb:instance_shader_parameters/tint",
            "Color(1, 1, 1, 1)",
            "Color(0.5, 0, 0, 1)",
        ),
        value_track(1, "Orb:instance_shader_parameters/pulse", "0.0", "1.0"),
        value_track(2, "Orb:instance_shader_parameters/tint:r", "1.0", "0.5"),
        value_track(3, "Orb:instance_shader_parameters/missing", "0.0", "1.0"),
    ]
    .concat();
    p.write("scenes/main.tscn", &scene(head, &tracks, nodes));
    let doc = p.read();
    let go = clip(&doc, "go");
    let keyed: Vec<(&IxAnimProperty, Option<u8>)> = go
        .properties
        .iter()
        .map(|t| (&t.property, t.element))
        .collect();
    let tint = IxAnimProperty::MaterialParameter {
        name: "tint".into(),
        width: 4,
    };
    let pulse = IxAnimProperty::MaterialParameter {
        name: "pulse".into(),
        width: 1,
    };
    assert_eq!(
        keyed,
        [(&tint, None), (&pulse, None), (&tint, Some(0))],
        "{:?}",
        doc.report.entries
    );
    assert!(
        (numbers(&go.properties[0], 1)[0] - 0.214).abs() < 1e-3,
        "source_color"
    );
    assert!(
        (numbers(&go.properties[2], 1)[0] - 0.214).abs() < 1e-3,
        "one sRGB channel"
    );
    assert_eq!(numbers(&go.properties[1], 1), [1.0]);
    let missing = entries(
        &doc,
        "instance_shader_parameters/missing is no instance uniform",
    );
    assert!(
        missing.iter().any(|e| e.severity == Severity::Dropped),
        "{:?}",
        doc.report.entries
    );
    let orb = doc
        .scenes
        .iter()
        .flat_map(|s| &s.nodes)
        .find(|n| n.id.as_str() == "Orb")
        .expect("Orb");
    let params = orb
        .components
        .iter()
        .find_map(|c| match c {
            IxComponent::MaterialParams(p) => Some(p),
            _ => None,
        })
        .expect("Orb's MaterialParams");
    assert_eq!(
        params.values["pulse"],
        ParamValue::Float(0.25),
        "its own value kept"
    );
    assert_eq!(
        params.values["tint"],
        ParamValue::Color([1.0; 4]),
        "the uniform's default added for the track"
    );
}

/// M21 21.88: a hit-flash scene, its colour animated on `Body`'s own material (`local` adds
/// `resource_local_to_scene`), instanced twice by `main.tscn`.
fn flash_project(local: bool) -> Project {
    let p = Project::new();
    let local = if local {
        "resource_local_to_scene = true\n"
    } else {
        ""
    };
    let head = format!(
        "[sub_resource type=\"BoxMesh\" id=\"box\"]\n\n\
         [sub_resource type=\"StandardMaterial3D\" id=\"skin\"]\n{local}albedo_color = Color(0, 1, 0, 1)\n"
    );
    let nodes = "[node name=\"Body\" type=\"MeshInstance3D\" parent=\".\"]\n\
                 mesh = SubResource(\"box\")\nsurface_material_override/0 = SubResource(\"skin\")\n";
    let tracks = value_track(
        0,
        "Body:surface_material_override/0:albedo_color",
        "Color(0, 1, 0, 1)",
        "Color(1, 1, 0, 1)",
    );
    p.write("scenes/hit.tscn", &scene(&head, &tracks, nodes));
    p.write(
        "scenes/main.tscn",
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://scenes/hit.tscn\" id=\"1\"]\n\n\
         [node name=\"Main\" type=\"Node3D\"]\n\n\
         [node name=\"A\" parent=\".\" instance=ExtResource(\"1\")]\n\n\
         [node name=\"B\" parent=\".\" instance=ExtResource(\"1\")]\n",
    );
    p
}

/// Fidelity check (21.88). Godot (class reference, `Resource.resource_local_to_scene`): a
/// material sub-resource is shared by every instance of its scene unless it is local to the
/// scene, so a track on its `albedo_color` recolours every instance; local, only its own. The
/// engine keys the animated node's `MaterialParams` (Unreal's dynamic material instance): one
/// instance only. Measured: the clip ends at linear yellow [1, 1, 0], and instances `A` and `B`
/// each hold their own value (the material's green until their own clip plays): Godot's result
/// for a local material (exact, unreported), the per-instance one for a shared material (Info,
/// the Unreal way).
#[test]
fn a_material_colour_track_changes_only_its_own_instance() {
    for local in [false, true] {
        let p = flash_project(local);
        let doc = p.read();
        let go = clip(&doc, "go");
        assert_eq!(numbers(&go.properties[0], 1), [1.0, 1.0, 0.0, 1.0]);
        let main = crate::support::scene(&doc, "scenes/main.tscn");
        let params = |path: &str| {
            node(main, path).components.iter().find_map(|c| match c {
                IxComponent::MaterialParams(p) => Some(p.values["albedo_color"]),
                _ => None,
            })
        };
        let green = ParamValue::Color([0.0, 1.0, 0.0, 1.0]);
        assert_eq!(params("A/Body"), Some(green), "local {local}");
        assert_eq!(params("B/Body"), Some(green), "local {local}");
        let notes: Vec<_> = doc
            .report
            .entries
            .iter()
            .filter(|e| e.message.contains("albedo_color"))
            .collect();
        if local {
            assert!(
                notes.is_empty(),
                "local: Godot's result exactly: {notes:#?}"
            );
        } else {
            assert!(!notes.is_empty(), "{:?}", doc.report.entries);
            assert!(
                notes.iter().all(|e| e.severity == Severity::Info
                    && e.message.contains("dynamic material instance")),
                "{notes:#?}"
            );
        }
    }
}
