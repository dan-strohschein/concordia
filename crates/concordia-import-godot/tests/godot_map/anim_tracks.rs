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
        entries(&doc, "names no node").is_empty(),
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
    let kept_notes = entries(&doc, "resolves by name when the clip plays");
    assert_eq!(kept_notes.len(), 2, "{:?}", doc.report.entries);
    assert!(
        kept_notes
            .iter()
            .all(|e| e.severity == Severity::Approximated)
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

    let shared = entries(&doc, "every node sharing it");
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
