//! M21 21.126: an import writes each material once, under one file, and a re-import that moves
//! a material to another file name (its same-named neighbours renumbered) removes the old file,
//! so no two files in the import share a sidecar id.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_api::Engine;
use concordia_app::Project;
use concordia_core::id::SessionId;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/again";

/// A `StandardMaterial3D` named `Material` (as glTF exporters name them) tinted `r`.
fn material(r: f32) -> String {
    format!(
        "[gd_resource type=\"StandardMaterial3D\" format=3]\n\n[resource]\n\
         resource_name = \"Material\"\nalbedo_color = Color({r}, 0.5, 0.5, 1)\n"
    )
}

/// A box drawn with `res://materials/b.tres` by a mesh and by two MultiMesh instances sharing
/// one mesh; `with_a` adds a second mesh drawing `a.tres`, which sorts before `b.tres`.
fn scene(with_a: bool) -> String {
    let (a_ext, a_node) = match with_a {
        true => (
            "[ext_resource type=\"Material\" path=\"res://materials/a.tres\" id=\"2\"]\n",
            "\n[node name=\"A\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Plain\")\n\
             material_override = ExtResource(\"2\")\n",
        ),
        false => ("", ""),
    };
    format!(
        r#"[gd_scene format=3]

[ext_resource type="Material" path="res://materials/b.tres" id="1"]
{a_ext}
[sub_resource type="BoxMesh" id="Box"]
material = ExtResource("1")

[sub_resource type="BoxMesh" id="Plain"]

[sub_resource type="MultiMesh" id="Rocks"]
transform_format = 1
instance_count = 1
mesh = SubResource("Box")
buffer = PackedFloat32Array(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)

[node name="Level" type="Node3D"]

[node name="B" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")

[node name="Rocks" type="MultiMeshInstance3D" parent="."]
multimesh = SubResource("Rocks")

[node name="Stones" type="MultiMeshInstance3D" parent="."]
multimesh = SubResource("Rocks")
{a_node}"#
    )
}

/// Writes the Godot project: `b.tres` always, `a.tres` and its user when `with_a`.
fn write_source(root: &Path, with_a: bool) {
    std::fs::write(
        root.join("project.godot"),
        "config_version=5\n\n[application]\n\nconfig/name=\"Again\"\nconfig/features=PackedStringArray(\"4.7\")\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    std::fs::create_dir_all(root.join("materials")).unwrap();
    std::fs::write(root.join("materials/b.tres"), material(0.25)).unwrap();
    if with_a {
        std::fs::write(root.join("materials/a.tres"), material(0.75)).unwrap();
    }
    std::fs::write(root.join("scenes/level.tscn"), scene(with_a)).unwrap();
}

struct Stage {
    project: tempfile::TempDir,
    godot: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Stage {
    fn new() -> Self {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("concordia.toml"), "[assets]\n").unwrap();
        let godot = tempfile::tempdir().unwrap();
        write_source(godot.path(), false);
        let loaded = Project::load(project.path()).unwrap();
        let mut engine = Engine::new(loaded.engine_config().unwrap()).unwrap();
        let session = engine.open_session();
        let new = json!({"path": "scenes/start.scene.ron", "name": "Start", "actor": ACTOR});
        engine.call(session, "scene.new", new).unwrap();
        Self {
            project,
            godot,
            engine,
            session,
        }
    }

    fn import(&mut self) {
        let from = self.godot.path().to_string_lossy().into_owned();
        let params = json!({"format": "godot", "source": from, "dest": DEST, "actor": ACTOR});
        let run: Value = self
            .engine
            .call(self.session, "import.run", params.clone())
            .unwrap_or_else(|e| panic!("import.run {params}: {e:?}"));
        assert_eq!(run["entries"]["blocked"], 0, "{run}");
    }

    /// Every material file of the import, by sidecar id.
    fn materials(&self) -> BTreeMap<String, Vec<String>> {
        let dir = self.project.path().join(DEST).join("materials");
        let mut by_id: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for e in std::fs::read_dir(&dir).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            let Some(source) = name.strip_suffix(".import.ron") else {
                continue;
            };
            let text = std::fs::read_to_string(dir.join(&name)).unwrap();
            let id = text.split('"').nth(1).unwrap().to_owned();
            assert!(dir.join(source).is_file(), "{name} has no {source}");
            by_id.entry(id).or_default().push(source.to_owned());
        }
        by_id
    }

    /// The text of every scene file the import wrote.
    fn scenes(&self) -> String {
        let dir = self.project.path().join(DEST).join("scenes");
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
            .collect()
    }
}

fn one_file_each(materials: &BTreeMap<String, Vec<String>>) {
    for (id, files) in materials {
        assert_eq!(files.len(), 1, "material {id} is written as {files:?}");
    }
}

#[test]
fn a_material_two_routes_reach_is_written_once() {
    let mut stage = Stage::new();
    stage.import();
    let materials = stage.materials();
    one_file_each(&materials);
    let drawn: Vec<_> = materials
        .keys()
        .filter(|id| stage.scenes().contains(*id))
        .collect();
    assert_eq!(drawn.len(), 1, "one material is drawn: {materials:?}");
}

#[test]
fn a_reimport_that_renames_a_material_file_removes_the_old_one() {
    let mut stage = Stage::new();
    stage.import();
    let before = stage.materials();
    write_source(stage.godot.path(), true);
    stage.import();
    let after = stage.materials();
    one_file_each(&after);
    let (b, was) = before.iter().next().expect("b.tres is written");
    let now = after.get(b).expect("b.tres is still written");
    assert_ne!(now, was, "the fixture renames b.tres's file");
    assert_eq!(after.len(), 2, "a.tres and b.tres: {after:?}");
    let names: Vec<_> = after.values().flatten().collect();
    let scenes = stage.scenes();
    for id in after.keys() {
        assert!(scenes.contains(id.as_str()), "{id} ({names:?}) is drawn");
    }
}
