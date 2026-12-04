"""The whole export against the stub editor: what reaches the bundle and what never does."""

import hashlib
import json
import os

import pytest

from concordia_exporter import orchestrate, paths

ENGINE_PREFIXES = ("/Engine/", "/Script/")


def _bundle_files(root):
    out = set()
    for d, _, names in os.walk(root):
        for n in names:
            out.add(os.path.relpath(os.path.join(d, n), root).replace(os.sep, "/"))
    return out


def _read(root, rel):
    with open(os.path.join(root, rel), encoding="utf-8") as f:
        return json.load(f)


def test_engine_paths_never_exported(world, tmp_path):
    out = str(tmp_path / "Sample.ixbundle")
    orchestrate.export_levels(["/Game/Maps/Yard"], out, project="Sample")
    touched = [c for c in world.CALLS if c[0] not in ("log", "log_warning", "load_level")]
    assert touched, "the export ran"
    for call in touched:
        assert not call[1].startswith(ENGINE_PREFIXES), call
    for rel in _bundle_files(out):
        assert "Engine" not in rel.split("/")[1:2], rel
    with pytest.raises(ValueError, match="engine"):
        paths.bundle_path("/Engine/BasicShapes/Cube.Cube", "static_mesh")
    m = _read(out, "bundle.json")
    assert {"/Engine/BasicShapes/Cube.Cube",
            "/Engine/BasicShapes/BasicShapeMaterial.BasicShapeMaterial",
            "/Engine/EngineResources/DefaultTexture.DefaultTexture"} <= set(m["engine_refs"])
    assert "/Engine/EngineMaterials/Foo.Foo" in m["engine_refs"], "a C++ dump's engine reference"
    skipped = {s["object_path"]: s["reason"] for s in m["skipped"]}
    assert set(skipped) == {"/SomePlugin/Meshes/SM_Thing.SM_Thing", "/Game/Audio/SC_Mix.SC_Mix",
                            "/Game/Missing/Gone.Gone"}
    assert "include_plugins" in skipped["/SomePlugin/Meshes/SM_Thing.SM_Thing"]
    assert "SoundCue" in skipped["/Game/Audio/SC_Mix.SC_Mix"]
    assert "could not be loaded" in skipped["/Game/Missing/Gone.Gone"]
    doc = _read(out, "levels/Maps/Yard.level.json")
    nodes = {n["name"]: n for n in doc["scenes"][0]["nodes"]}
    cube = nodes["Cube_1"]["components"][1]["Unknown"]["raw"]["properties"]
    assert cube["static_mesh"] == "engine_ref:/Engine/BasicShapes/Cube.Cube"
    assert cube["override_materials"] == [
        "engine_ref:/Engine/BasicShapes/BasicShapeMaterial.BasicShapeMaterial"]
    base = _read(out, "materials/Materials/M_Base.json")
    assert base["parameters"]["textures"]["Tex"] == \
        "engine_ref:/Engine/EngineResources/DefaultTexture.DefaultTexture"


def test_plugin_content_is_exported_only_when_asked(world, tmp_path):
    out = str(tmp_path / "Sample.ixbundle")
    orchestrate.export_levels(["/Game/Maps/Yard"], out, project="Sample",
                              include_plugins=["SomePlugin"])
    assert "meshes/@SomePlugin/Meshes/SM_Thing.glb" in _bundle_files(out)
    assert "/SomePlugin/Meshes/SM_Thing.SM_Thing" not in {
        s["object_path"] for s in _read(out, "bundle.json")["skipped"]}


def test_bundle_layout(world, tmp_path):
    out = str(tmp_path / "Sample.ixbundle")
    orchestrate.export_levels(["/Game/Maps/Yard"], out, project="Sample")
    files = _bundle_files(out)
    assert files == {
        "bundle.json",
        "levels/Maps/Yard.level.json",
        "meshes/Meshes/SM_Box.glb",
        "meshes/Meshes/SM_Box.mesh.json",
        "materials/Materials/M_Base.json",
        "materials/Materials/MI_Box.json",
        "materials/Materials/M_Land.json",
        "physics/Physics/PM_Stone.json",
        "sounds/Audio/S_Ding.wav",
        "textures/Textures/T_Box.png",
        "textures/Textures/T_Box.texture.json",
        "blueprints/Blueprints/BP_Gate.json",
        "landscapes/Yard/Landscape_1.height.r16",
        "landscapes/Yard/Landscape_1.Grass.weight.r8",
        "oracle/bounds.json",
    }
    m = _read(out, "bundle.json")
    listed = {f["path"]: f for f in m["files"]}
    assert set(listed) == files - {"bundle.json"}
    for rel, entry in listed.items():
        with open(os.path.join(out, rel), "rb") as f:
            data = f.read()
        assert entry["sha256"] == hashlib.sha256(data).hexdigest(), rel
        assert entry["size"] == len(data), rel
    assert m["levels"] == [{"name": "Yard", "object_path": "/Game/Maps/Yard.Yard",
                            "file": "levels/Maps/Yard.level.json"}]
    assert m["engine_version"] == "5.4.4-0+UE5"
    doc = _read(out, "levels/Maps/Yard.level.json")
    asset_paths = {a["path"] for a in doc["assets"]}
    assert asset_paths <= files, asset_paths - files
    assert "landscapes/Yard/Landscape_1.height.r16" in asset_paths
    gate = next(n for n in doc["scenes"][0]["nodes"] if n["name"] == "Gate")
    actor = gate["components"][0]["Unknown"]
    assert actor["source_type"] == "Actor"
    assert actor["raw"]["blueprint"] == "/Game/Blueprints/BP_Gate.BP_Gate"
    land = next(n for n in doc["scenes"][0]["nodes"] if n["name"] == "Landscape")
    raw = land["components"][0]["Unknown"]["raw"]["landscape"]
    assert raw["heightmap"] == "landscapes/Yard/Landscape_1.height.r16"
    assert raw["references"] == ["/Game/Materials/M_Land.M_Land"], "the C++ dump's references are exported"
    leaf = gate["components"][2]["Unknown"]["raw"]
    assert leaf["attach_parent"] == "DefaultSceneRoot"
    bounds = _read(out, "oracle/bounds.json")
    assert bounds["units"] == "cm"
    names = [a["name"] for a in bounds["levels"][0]["actors"]]
    assert "Box_1" in names and "PointLight_1" not in names, "only actors with extent"
    for rel in files:
        if rel.endswith(".json"):
            with open(os.path.join(out, rel), encoding="utf-8") as f:
                text = f.read()
            assert text == json.dumps(json.loads(text), sort_keys=True, indent=2,
                                      ensure_ascii=False) + "\n", rel


def test_export_refuses_a_level_that_does_not_load(world, tmp_path, monkeypatch):
    monkeypatch.setattr(world.LevelEditorSubsystem, "load_level", lambda self, p: False)
    with pytest.raises(RuntimeError, match="/Game/Maps/Nope"):
        orchestrate.export_levels(["/Game/Maps/Nope"], str(tmp_path / "b"), project="Sample")


def _export(world, tmp_path, levels=("/Game/Maps/Yard",)):
    out = str(tmp_path / "Sample.ixbundle")
    orchestrate.export_levels(list(levels), out, project="Sample")
    return out


def _nodes(out):
    doc = _read(out, "levels/Maps/Yard.level.json")
    return {n["name"]: n for n in doc["scenes"][0]["nodes"]}, doc


def test_attached_actors_keep_the_transform_relative_to_their_parent(world, tmp_path):
    out = _export(world, tmp_path)
    nodes, _ = _nodes(out)
    lid = nodes["Lid_1"]
    assert lid["parent"] == "unreal:/Game/Maps/Yard.Yard:PersistentLevel.Box_1"
    assert lid["transform"] == {"translation": [0.0, 0.0, 100.0], "rotation": [0.0, 0.0, 0.6, 0.8],
                                "scale": [0.5, 0.5, 0.5]}, "the root's relative transform, not the world one"
    world_lid = next(a for a in _read(out, "oracle/bounds.json")["levels"][0]["actors"] if a["name"] == "Lid_1")
    assert world_lid["world_transform"]["translation"] == [0.0, 0.0, 150.0]


def test_components_are_sorted_by_name_and_enums_written_by_name(world, tmp_path):
    out = _export(world, tmp_path)
    nodes, _ = _nodes(out)
    names = [c["Unknown"]["raw"].get("name") for c in nodes["Gate"]["components"][1:]]
    assert names == ["DefaultSceneRoot", "Leaf"]
    light = nodes["PointLight_1"]["components"][1]["Unknown"]["raw"]["properties"]
    assert light["intensity_units"] == "CANDELAS"
    assert light["light_color"] == [255, 240, 200, 255]
    box = nodes["Box_1"]["components"][1]["Unknown"]["raw"]["properties"]
    assert box["simulate_physics"] is False and box["collision_profile_name"] == "BlockAll"


def test_instances_write_their_own_parameter_values(world, tmp_path):
    out = _export(world, tmp_path)
    inst = _read(out, "materials/Materials/MI_Box.json")
    assert inst["parent"] == "/Game/Materials/M_Base.M_Base"
    assert inst["parameters"]["scalars"] == {"Roughness": 0.5}
    assert inst["parameters"]["vectors"] == {"Tint": [1.0, 0.0, 0.0, 1.0]}
    assert inst["parameters"]["textures"] == {"Tex": "/Game/Textures/T_Box.T_Box"}
    assert _read(out, "materials/Materials/M_Base.json")["parameters"]["scalars"] == {"Roughness": 0.8}


def test_asset_kinds_project_and_mesh_references(world, tmp_path):
    out = _export(world, tmp_path)
    _, doc = _nodes(out)
    kinds = {a["path"]: a["kind"] for a in doc["assets"]}
    assert kinds["sounds/Audio/S_Ding.wav"] == "Audio"
    assert kinds["meshes/Meshes/SM_Box.glb"] == "Model"
    assert kinds["textures/Textures/T_Box.png"] == "Image"
    assert _read(out, "bundle.json")["project"] == "Sample"
    info = _read(out, "meshes/Meshes/SM_Box.mesh.json")
    assert info["references"] == ["/Game/Physics/PM_Stone.PM_Stone"]
    assert _read(out, "physics/Physics/PM_Stone.json")["properties"]["friction"] == 0.7


def test_assets_shared_by_levels_are_written_once(world, tmp_path):
    out = str(tmp_path / "Sample.ixbundle")
    orchestrate.export_levels(["/Game/Maps/Yard", "/Game/Maps/Yard2"], out, project="Sample")
    exports = [c for c in world.CALLS if c[0] == "export_to_gltf" and c[1] == "/Game/Meshes/SM_Box.SM_Box"]
    assert len(exports) == 1
    assert [l["name"] for l in _read(out, "bundle.json")["levels"]] == ["Yard", "Yard2"]


def test_flat_actors_are_in_the_oracle(world, tmp_path):
    box = next(a for a in world._ACTORS if a.get_actor_label() == "Box_1")
    box._bounds = (world.Vector(0, 0, 0), world.Vector(100, 100, 0))
    out = _export(world, tmp_path)
    flat = next(a for a in _read(out, "oracle/bounds.json")["levels"][0]["actors"] if a["name"] == "Box_1")
    assert flat["extent"] == [100.0, 100.0, 0.0]


def _landscape(world):
    return next(a for a in world._ACTORS if a.get_actor_label() == "Landscape")


def test_landscape_files_must_be_named_after_their_actor(world, tmp_path):
    _landscape(world)._props["_dump"]["heightmap"] = "Other.height.r16"
    with pytest.raises(RuntimeError, match="unexpected file"):
        _export(world, tmp_path)


def test_errors_from_the_cpp_dumps_stop_the_export(world, tmp_path):
    _landscape(world)._props["_dump"] = {"error": "no landscape extent"}
    with pytest.raises(RuntimeError, match="no landscape extent"):
        _export(world, tmp_path)


def test_asset_metadata_tags_reach_the_manifest(world, tmp_path):
    out = str(tmp_path / "Sample.ixbundle")
    orchestrate.export_levels(["/Game/Maps/Yard"], out, project="Sample")
    tags = {t["object_path"]: t["tags"] for t in _read(out, "bundle.json")["asset_tags"]}
    assert tags == {"/Game/Meshes/SM_Box.SM_Box": {"Empty": "", "Source": "Synthetic pack"}}, tags
