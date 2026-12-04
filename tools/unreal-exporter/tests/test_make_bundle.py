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


def _key(t, v, interp, arrive=0.0, leave=0.0):
    return {"time": t, "value": v, "interp": interp, "arrive_tangent": arrive, "leave_tangent": leave}


def test_timeline_curves_evaluate_cubic_hermite_linear_and_constant_keys():
    mb = _load()
    flat = [_key(0.0, 0.0, "cubic"), _key(1.0, 1.0, "cubic")]
    assert mb.curve_value(flat, 0.0) == 0.0
    assert mb.curve_value(flat, 1.0) == 1.0
    assert mb.curve_value(flat, 0.5) == pytest.approx(0.5)
    assert mb.curve_value(flat, 0.25) == pytest.approx(3 * 0.25 ** 2 - 2 * 0.25 ** 3)
    # Tangents are value per second: a 2 s segment from 0 to 0 leaving at 1/s and arriving at -1/s.
    hump = [_key(0.0, 0.0, "cubic", leave=1.0), _key(2.0, 0.0, "cubic", arrive=-1.0)]
    s = 0.5
    want = (s ** 3 - 2 * s ** 2 + s) * 2.0 * 1.0 + (s ** 3 - s ** 2) * 2.0 * -1.0
    assert mb.curve_value(hump, 1.0) == pytest.approx(want)
    # Missing tangents (an older dump) are flat.
    assert mb.curve_value([{"time": 0.0, "value": 0.0, "interp": "cubic"},
                           {"time": 1.0, "value": 1.0, "interp": "cubic"}], 0.25) == pytest.approx(0.15625)
    lin = [_key(0.0, 2.0, "linear"), _key(4.0, 6.0, "constant"), _key(5.0, 0.0, "linear")]
    assert mb.curve_value(lin, 1.0) == pytest.approx(3.0)
    assert mb.curve_value(lin, 4.5) == 6.0, "a constant key holds until the next"
    assert mb.curve_value(lin, -1.0) == 2.0 and mb.curve_value(lin, 9.0) == 0.0
    with pytest.raises(ValueError):
        mb.curve_value([], 0.0)
    with pytest.raises(ValueError, match="interp"):
        mb.curve_value([_key(0.0, 0.0, "bezier"), _key(1.0, 1.0, "linear")], 0.5)


@pytest.mark.parametrize("centre,hit", [
    ((-184.0, 100.0, 100.0), False),   # touching the face from outside is not an overlap
    ((-183.9, 100.0, 100.0), True),
    ((0.0, 100.0, 100.0), True),
    ((-170.0, 270.0, 220.0), False),  # past an edge: the corner is farther than the radius
    ((-160.0, 260.0, 210.0), True),
])
def test_sphere_box_overlap_is_exact(centre, hit):
    mb = _load()
    assert mb.sphere_overlaps_box(centre, 34.0, (0.0, 100.0, 100.0), (150.0, 150.0, 100.0)) is hit


def test_door_trace_overlaps_then_swings_the_door_open_by_the_timeline():
    import math
    mb = _load()
    doc, u = mb.door_trace(mb.blueprint_door())
    assert u == 65, "x(f) = -400 + 200 f / 60 first passes -184 at frame 65"
    assert (doc["kind"], doc["hz"], doc["frames"], doc["unreal"]) == ("trace", 60, 150, mb.ENGINE_VERSION)
    by_frame = {s["frame"]: s for s in doc["samples"]}
    assert sorted(by_frame) == sorted(set(range(0, 151, 5)) | {u, u + 1})
    assert [f for f, s in by_frame.items() if s["events"]] == [u]
    assert by_frame[u]["events"] == ["overlap"]
    assert by_frame[0]["door"] == [0.0, 0.0, 0.0, 1.0]
    assert by_frame[u]["door"] == [0.0, 0.0, 0.0, 1.0], "the timeline is at 0 on the frame it plays"
    s = 1.0 / 60.0
    yaw = math.radians(90.0 * (3 * s * s - 2 * s ** 3))
    assert by_frame[u + 1]["door"] == pytest.approx([0.0, 0.0, math.sin(yaw / 2), math.cos(yaw / 2)])
    half = math.radians(45.0)
    assert by_frame[150]["door"] == pytest.approx([0.0, 0.0, math.sin(half), math.cos(half)])
    assert by_frame[125]["door"] == pytest.approx(by_frame[150]["door"]), "the timeline ends at its length"
