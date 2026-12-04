"""Level documents (`levels/<Level>.level.json`): interchange v1 in Unreal space, canonical."""

import json
import math

import pytest

from concordia_exporter import canonical, level
from concordia_exporter.level import ActorRecord, ComponentRecord, LevelRecord, Trs


def _actors():
    light = ComponentRecord(
        name="LightComponent0", class_path="/Script/Engine.PointLightComponent", attach_parent=None,
        relative=Trs((0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0), (1.0, 1.0, 1.0)),
        properties={"intensity": 8.0, "intensity_units": "CANDELAS", "attenuation_radius": 1000.0})
    mesh = ComponentRecord(
        name="StaticMeshComponent0", class_path="/Script/Engine.StaticMeshComponent",
        attach_parent=None, relative=Trs((0.0, -0.0, 0.0), (0.0, 0.0, 0.0, 1.0), (1.0, 1.0, 1.0)),
        properties={"static_mesh": "/Game/Meshes/SM_Crate.SM_Crate", "cast_shadow": True})
    return [
        ActorRecord(path="/Game/Yard.Yard:PersistentLevel.Light_1", label="Light",
                    class_path="/Script/Engine.PointLight", parent=None,
                    transform=Trs((0.0, 0.0, 300.0), (0.0, 0.0, 0.0, 1.0), (1.0, 1.0, 1.0)),
                    tags=[], components=[light]),
        ActorRecord(path="/Game/Yard.Yard:PersistentLevel.Crate_1", label="Crate",
                    class_path="/Script/Engine.StaticMeshActor", parent=None,
                    transform=Trs((100.0, -0.0, 50.0), (0.0, 0.0, 0.3826834323650898,
                                                         0.9238795325112867), (1.0, 1.0, 1.0)),
                    tags=["prop"], components=[mesh, light]),
    ]


def _level(actors):
    return LevelRecord(name="Yard", object_path="/Game/Yard.Yard", actors=actors, assets=[
        {"id": "unreal:/Game/Meshes/SM_Crate.SM_Crate", "path": "meshes/Meshes/SM_Crate.glb",
         "kind": "Model"}])


def test_level_json_is_canonical():
    doc = level.level_document(_level(_actors()), engine_version="5.4.4")
    text = canonical.dumps(doc)
    assert text.endswith("}\n") and not text.endswith("\n\n")
    assert text == json.dumps(json.loads(text), sort_keys=True, indent=2, ensure_ascii=False) + "\n"
    assert "-0.0" not in text
    again = level.level_document(_level(list(reversed(_actors()))), engine_version="5.4.4")
    assert canonical.dumps(again) == text
    parsed = json.loads(text)
    assert parsed["schema_version"] == "1.0"
    assert parsed["source"] == {"Unreal": {"engine_version": "5.4.4"}}
    assert parsed["coordinate_system"] == {"handedness": "Left", "up": "PosZ", "forward": "PosX",
                                           "meters_per_unit": 0.01}
    scene = parsed["scenes"][0]
    assert scene["id"] == "unreal:/Game/Yard.Yard" and scene["name"] == "Yard"
    ids = [n["id"] for n in scene["nodes"]]
    assert ids == sorted(ids)
    crate = scene["nodes"][0]
    assert crate["transform"]["translation"] == [100.0, 0.0, 50.0]
    assert crate["tags"] == ["prop"]
    kinds = [c["Unknown"]["source_type"] for c in crate["components"]]
    assert kinds == ["Actor", "StaticMeshComponent", "PointLightComponent"], "source order kept"
    assert crate["components"][1]["Unknown"]["raw"]["properties"]["static_mesh"] == \
        "/Game/Meshes/SM_Crate.SM_Crate"


def test_canonical_json_refuses_non_finite_numbers_and_odd_keys():
    with pytest.raises(ValueError, match=r"\$\.a\[1\]"):
        canonical.dumps({"a": [1.0, math.nan]})
    with pytest.raises(ValueError, match="inf"):
        canonical.dumps({"a": math.inf})
    with pytest.raises(ValueError, match="key"):
        canonical.dumps({1: "x"})
    with pytest.raises(ValueError, match="set"):
        canonical.dumps({"a": {1, 2}})
    assert canonical.dumps({"b": (1, -0.0), "a": 0.1 + 0.2}) == \
        '{\n  "a": 0.3,\n  "b": [\n    1,\n    0.0\n  ]\n}\n'


def test_level_records_are_validated():
    actors = _actors()
    actors[0].transform = Trs((0.0, 0.0), (0.0, 0.0, 0.0, 1.0), (1.0, 1.0, 1.0))
    with pytest.raises(ValueError, match="translation"):
        level.level_document(_level(actors), engine_version="5.4.4")
    twice = _actors() + _actors()[:1]
    with pytest.raises(ValueError, match="twice"):
        level.level_document(_level(twice), engine_version="5.4.4")
    orphan = _actors()
    orphan[0].parent = "/Game/Yard.Yard:PersistentLevel.Missing"
    with pytest.raises(ValueError, match="parent"):
        level.level_document(_level(orphan), engine_version="5.4.4")
