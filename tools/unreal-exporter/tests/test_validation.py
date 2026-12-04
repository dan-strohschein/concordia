"""Bad input is refused with a named error (the Validate parameters rule)."""

import json
import os

import pytest

from concordia_exporter import bundle, canonical, level, materials, oracle, orchestrate, paths, tables
from concordia_exporter.level import Trs

NO_PARAMS = {k: {} for k in materials.PARAMETER_KINDS}


def test_canonical_json_keeps_non_ascii_text_as_utf8():
    assert canonical.dumps({"label": "Tür"}) == '{\n  "label": "Tür"\n}\n'


@pytest.mark.parametrize("bad", ["a\\b", "/abs/x.json", "", "a//b", "a/../b", None])
def test_unsafe_bundle_paths_are_refused(bad):
    assert not paths.is_safe_relative(bad)


@pytest.mark.parametrize("level_name,actor", [("Court yard", "L"), ("C", "../L"), ("C", ""), (None, "L")])
def test_bad_landscape_names_are_refused(level_name, actor):
    with pytest.raises(ValueError, match="landscape"):
        paths.landscape_path(level_name, actor, "height.r16")


def test_material_documents_are_validated():
    with pytest.raises(ValueError, match="kind"):
        materials.material_document("/Game/M.M", "texture", {}, NO_PARAMS, graph={})
    with pytest.raises(ValueError, match="needs its parent"):
        materials.material_document("/Game/MI.MI", "material_instance", {}, NO_PARAMS)
    with pytest.raises(ValueError, match="graph and no parent"):
        materials.material_document("/Game/M.M", "material", {}, NO_PARAMS, parent="/Game/P.P", graph={})
    with pytest.raises(ValueError, match="graph and no parent"):
        materials.material_document("/Game/M.M", "material", {}, NO_PARAMS)
    with pytest.raises(ValueError, match="parameters"):
        materials.material_document("/Game/M.M", "material", {}, {"scalars": {}}, graph={})
    doc = materials.material_document("/Game/M.M", "material", {}, NO_PARAMS, graph={},
                                      references=["/Game/B.B", "/Game/A.A", "/Game/B.B"])
    assert doc["references"] == ["/Game/A.A", "/Game/B.B"]


def _level(actors=(), assets=()):
    return level.LevelRecord("Yard", "/Game/Yard.Yard", list(actors), list(assets))


def _actor(transform=None, parent=None, path="/Game/Yard.Yard:PersistentLevel.A"):
    return level.ActorRecord(path=path, label="A", class_path="/Script/Engine.Actor", parent=parent,
                             transform=transform or Trs((0.0,) * 3, (0.0, 0.0, 0.0, 1.0), (1.0,) * 3),
                             tags=[], components=[])


def test_level_documents_are_validated():
    with pytest.raises(ValueError, match="engine_version"):
        level.level_document(_level(), engine_version="")
    nan = Trs((0.0, float("nan"), 0.0), (0.0, 0.0, 0.0, 1.0), (1.0,) * 3)
    with pytest.raises(ValueError, match="translation"):
        level.level_document(_level([_actor(nan)]), engine_version="5.4")
    with pytest.raises(ValueError, match="IxAssetKind"):
        level.level_document(_level(assets=[{"id": "unreal:/Game/A.A", "path": "a.glb", "kind": "Mesh"}]), "5.4")
    with pytest.raises(ValueError, match="inside the bundle"):
        level.level_document(_level(assets=[{"id": "unreal:/Game/A.A", "path": "../a.glb", "kind": "Model"}]),
                             "5.4")


def test_attached_actors_name_their_parent_node():
    parent = _actor()
    child = _actor(parent=parent.path, path="/Game/Yard.Yard:PersistentLevel.B")
    doc = level.level_document(_level([parent, child]), "5.4")
    nodes = {n["id"]: n for n in doc["scenes"][0]["nodes"]}
    assert nodes["unreal:" + child.path]["parent"] == "unreal:" + parent.path
    assert "parent" not in nodes["unreal:" + parent.path]


def test_oracle_entries_are_validated_and_levels_sorted():
    world = Trs((0.0,) * 3, (0.0, 0.0, 0.0, 1.0), (1.0,) * 3)
    with pytest.raises(ValueError, match="negative"):
        oracle.actor_entry("/Game/Y.Y:P.A", "A", [0, 0, 0], [1, -1, 1], world)
    with pytest.raises(ValueError, match="3 numbers"):
        oracle.actor_entry("/Game/Y.Y:P.A", "A", [0, 0], [1, 1, 1], world)
    flat = oracle.actor_entry("/Game/Y.Y:P.A", "A", [0, 0, 0], [100, 100, 0], world)
    assert flat["extent"] == [100, 100, 0], "a flat actor has zero extent on one axis"
    doc = oracle.bounds_document({"Zed": [], "Atrium": [flat]})
    assert [l["level"] for l in doc["levels"]] == ["Atrium", "Zed"]


def test_bundle_writer_refuses_unsafe_writes(tmp_path):
    w = bundle.BundleWriter(str(tmp_path / "b.ixbundle"))
    for bad in ("../x.json", "/abs.json", "a\\b.json", bundle.MANIFEST):
        with pytest.raises(ValueError, match="bundle file path"):
            w.write_json(bad, {}, "k", "s")
    w.write_json("a.json", {}, "k", "s")
    with pytest.raises(ValueError, match="written twice"):
        w.write_json("a.json", {}, "k", "s")
    with pytest.raises(RuntimeError, match="did not write"):
        w.adopt("missing.glb", "static_mesh", "/Game/M.M")
    assert w.has("a.json") and not w.has("missing.glb")


def test_bundle_writer_replaces_a_bundle_but_never_a_foreign_folder(tmp_path):
    foreign = tmp_path / "docs"
    foreign.mkdir()
    (foreign / "notes.txt").write_text("mine")
    with pytest.raises(ValueError, match="refusing to overwrite"):
        bundle.BundleWriter(str(foreign))
    assert (foreign / "notes.txt").read_text() == "mine"
    old = tmp_path / "old.ixbundle"
    w = bundle.BundleWriter(str(old))
    w.write_json("levels/A.level.json", {}, "level", "/Game/A.A")
    w.finish("P", "5.4", "editor", [{"name": "A", "object_path": "/Game/A.A", "file": "levels/A.level.json"}],
             [], [])
    bundle.BundleWriter(str(old))
    assert os.listdir(old) == [], "an earlier bundle is replaced"


def _entry(path, **over):
    return dict({"path": path, "kind": "level", "sha256": "0" * 64, "size": 1, "source": "/Game/A.A"}, **over)


def _manifest(levels, files):
    from concordia_exporter import manifest
    return manifest.build_manifest("P", "5.4", "editor", levels, files, [], [])


def test_manifest_refuses_duplicate_levels_short_hashes_and_bad_sizes():
    level_a = {"name": "A", "object_path": "/Game/A.A", "file": "levels/A.level.json"}
    with pytest.raises(ValueError, match="level A is listed twice"):
        _manifest([level_a, dict(level_a)], [_entry("levels/A.level.json")])
    with pytest.raises(ValueError, match="sha256"):
        _manifest([level_a], [_entry("levels/A.level.json", sha256="0" * 32)])
    for size in (-1, "1", None):
        with pytest.raises(ValueError, match="size"):
            _manifest([level_a], [_entry("levels/A.level.json", size=size)])


def test_export_needs_levels(world, tmp_path):
    with pytest.raises(ValueError, match="no levels"):
        orchestrate.export_levels([], str(tmp_path / "b"), project="P")


def test_tables_hold_what_the_importer_reads():
    keys = lambda entries: set(tables.json_keys(entries))
    assert {"blend_mode", "shading_model", "two_sided"} <= keys(tables.MATERIAL_PROPS)
    assert {"friction", "restitution", "density", "friction_combine_mode",
            "restitution_combine_mode"} <= keys(tables.PHYSICAL_PROPS)
    assert {"srgb", "compression_settings"} <= keys(tables.TEXTURE_PROPS)
    assert "simulate_physics=is_simulating_physics" in tables.PRIMITIVE
    assert "collision_profile_name=get_collision_profile_name" in tables.PRIMITIVE
    assert "materials=get_materials" in tables.MESH
    order = tables.BASES
    assert order.index("CineCameraComponent") < order.index("CameraComponent")
    assert order.index("InstancedStaticMeshComponent") < order.index("StaticMeshComponent")
    assert order.index("SpotLightComponent") < order.index("PointLightComponent")
    assert order[-2:] == ("PrimitiveComponent", "SceneComponent")


def test_json_files_are_valid_json(tmp_path):
    w = bundle.BundleWriter(str(tmp_path / "b"))
    w.write_json("x.json", {"b": 1, "a": [1.5]}, "k", "s")
    assert json.loads((tmp_path / "b" / "x.json").read_text()) == {"a": [1.5], "b": 1}


def test_a_finished_bundle_can_be_reopened_to_add_files(tmp_path):
    from concordia_exporter.bundle import BundleWriter
    root = str(tmp_path / "B.ixbundle")
    first = BundleWriter(root)
    rel = first.write_json("levels/Yard.level.json", {"a": 1}, "level", "/Game/Yard.Yard")
    m1 = first.finish("P", "5.4.4", "commandlet", [{"name": "Yard", "object_path": "/Game/Yard.Yard",
                                                    "file": rel}], ["/Engine/A.A"],
                      [{"object_path": "/P/Z.Z", "reason": "plugin"}])
    again = BundleWriter.reopen(root)
    assert again.has(rel), "the level written before is kept"
    again.write_json("oracle/BP_Door.trace.json", {"kind": "trace"}, "trace", "/Game/BP_Door.BP_Door")
    m2 = again.refinish()
    assert [f["path"] for f in m2["files"]] == ["levels/Yard.level.json", "oracle/BP_Door.trace.json"]
    assert {k: v for k, v in m2.items() if k != "files"} == {k: v for k, v in m1.items() if k != "files"}
    with open(os.path.join(root, "bundle.json"), encoding="utf-8") as f:
        assert json.load(f) == m2
    # A bundle whose files no longer match its manifest is refused.
    with open(os.path.join(root, "levels", "Yard.level.json"), "a", encoding="utf-8") as f:
        f.write(" ")
    with pytest.raises(ValueError, match="Yard.level.json"):
        BundleWriter.reopen(root)
    with pytest.raises(ValueError, match="bundle.json"):
        BundleWriter.reopen(str(tmp_path))
    with pytest.raises(RuntimeError, match="reopen"):
        first.refinish()
