"""The synthetic bundle generator's own maths (tools/fixtures/unreal/make_bundle.py)."""

import importlib.util
import json
import os
import struct

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "..", "..", "fixtures", "unreal", "make_bundle.py")


def _load():
    spec = importlib.util.spec_from_file_location("make_bundle", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _glb(lo, hi):
    doc = json.dumps({"meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
                      "accessors": [{"min": lo, "max": hi}]}).encode()
    doc += b" " * (-len(doc) % 4)
    return struct.pack("<4sII", b"glTF", 2, 20 + len(doc)) + struct.pack("<I4s", len(doc), b"JSON") + doc


def test_glb_bounds_map_gltf_axes_to_unreal():
    mb = _load()
    # glTF (x, y, z) m -> Unreal (z, -x, y) * 100 cm: +X glTF is -Y Unreal.
    lo, hi = mb.glb_bounds(_glb([1.0, 2.0, 3.0], [2.0, 4.0, 7.0]))
    assert lo == [300.0, -200.0, 200.0]
    assert hi == [700.0, -100.0, 400.0]


def test_composed_transforms_apply_parent_after_child():
    mb = _load()
    parent = mb.trs(100, 0, 0, mb.quat((0.0, 0.0, 1.0), 90.0), (3.0, 3.0, 3.0))
    child = mb.trs(10, 0, 0, s=(2.0, 2.0, 2.0))
    world = mb.compose(parent, child)
    assert world.scale == (6.0, 6.0, 6.0)
    p = mb.apply(world, (1.0, 0.0, 0.0))
    assert [round(v, 6) for v in p] == [100.0, 36.0, 0.0]
    assert [round(v, 6) for v in p] == [round(v, 6) for v in mb.apply(parent, mb.apply(child, (1.0, 0.0, 0.0)))]
    with pytest.raises(ValueError, match="uniform"):
        mb.compose(mb.trs(s=(1.0, 2.0, 1.0)), child)


def test_oracle_bounds_follow_attach_chains_and_component_offsets():
    mb = _load()
    unit = ([-50.0] * 3, [50.0] * 3)
    mesh = "/Game/Meshes/SM_Crate.SM_Crate"

    def record(name, at, parent=None, child_offset=None):
        comps = [mb.component("StaticMeshComponent0", "StaticMeshComponent", at, {"static_mesh": mesh})]
        if child_offset is not None:
            comps.append(mb.component("Leaf", "StaticMeshComponent", child_offset, {"static_mesh": mesh},
                                      parent="StaticMeshComponent0"))
        r = mb.actor(name, "StaticMeshActor", at, comps)
        r.parent = mb.actor_path(parent) if parent else None
        return r

    base = record("Base", mb.trs(1000, 0, 0, mb.quat((0.0, 0.0, 1.0), 90.0)), child_offset=mb.trs(200, 0, 0))
    top = record("Top", mb.trs(0, 0, 100, s=(0.5, 0.5, 0.5)), parent="Base")
    out = {e["name"]: e for e in mb.bounds([base, top], {mesh: unit}, None)}
    # Base: its own box at (1000, 0, 0) plus the leaf 200 cm along its +X, turned onto world +Y.
    assert [round(v, 6) for v in out["Base"]["origin"]] == [1000.0, 100.0, 0.0]
    assert [round(v, 6) for v in out["Base"]["extent"]] == [50.0, 150.0, 50.0]
    # Top: attached to Base, so it sits 100 cm above Base's origin at half size.
    assert [round(v, 6) for v in out["Top"]["origin"]] == [1000.0, 0.0, 100.0]
    assert [round(v, 6) for v in out["Top"]["extent"]] == [25.0, 25.0, 25.0]
    assert [round(v, 6) for v in out["Top"]["world_transform"]["translation"]] == [1000.0, 0.0, 100.0]
