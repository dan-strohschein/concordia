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
    assert {s["object_path"] for s in m["skipped"]} == {"/SomePlugin/Meshes/SM_Thing.SM_Thing"}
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
    assert _read(out, "bundle.json")["skipped"] == []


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
