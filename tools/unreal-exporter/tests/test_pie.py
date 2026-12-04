"""The play-in-editor trace recorder (`pie.py`) against the stub editor: a fixed 60 Hz, scripted
movers, named events and the sampled component values, written into a bundle."""

import json
import os

import pytest

import unreal
from concordia_exporter import pie, sample
from concordia_exporter.bundle import BundleWriter
from concordia_exporter.trace import Event, Mover, Track, TraceSpec

LEVEL = "/Game/Courtyard.Courtyard"
DOOR = LEVEL + ":PersistentLevel.BP_Door_C_1"


def _scene(path, **props):
    return dict(relative_location=unreal.Vector(), relative_rotation=unreal.Rotator(),
                relative_scale3d=unreal.Vector(1, 1, 1), **props)


@pytest.fixture
def door():
    """BP_Door's instance at (0, 800, 0) with its door leaf and trigger, and a fake engine: moving
    the mover into the trigger's box fires its begin-overlap, and the leaf turns 1 degree per tick
    once it has."""
    unreal.reset()
    unreal.add_asset(unreal.StaticMesh(pie.SPHERE))
    unreal.set_level(LEVEL)
    root = unreal.SceneComponent(DOOR + ".DefaultSceneRoot", **_scene(DOOR))
    leaf = unreal.StaticMeshComponent(DOOR + ".DoorMesh", attach_parent=root, **_scene(DOOR))
    trigger = unreal.BoxComponent(DOOR + ".Trigger", attach_parent=root, **_scene(DOOR))
    actor = unreal.add_actor(unreal.Actor(DOOR, "Door", "/Game/BP_Door.BP_Door_C",
                                          transform=unreal.Transform(unreal.Vector(0, 800, 0)),
                                          components=[root, leaf, trigger], root_component=root))
    state = {"open_from": None}

    def on_move(moved, location):
        inside = -184 < location.x < 184 and 750 < location.y < 1050
        if inside and moved.get_actor_label().startswith(pie.MOVER_LABEL) and state["open_from"] is None:
            state["open_from"] = unreal.tick_count()
            trigger.on_component_begin_overlap.broadcast(trigger, moved, None, 0, False, None)

    def on_tick():
        if state["open_from"] is not None:
            deg = float(unreal.tick_count() - state["open_from"])
            leaf.set_editor_property("relative_rotation", unreal.Rotator(yaw=deg, quat=unreal.Quat(0, 0, deg, 1)))

    unreal.ON_MOVE.append(on_move)
    unreal.ON_TICK.append(on_tick)
    return actor


def _run(spec, ticks=400, delta=1.0 / 60.0):
    done, errors = [], []
    recording = pie.PieTrace(spec, done.append, errors.append)
    recording.start()
    for _ in range(ticks):
        if done or errors:
            break
        unreal.tick(delta)
    return done, errors


def test_pie_trace_records_movers_events_and_values_at_60_hz(door):
    done, errors = _run(sample.DOOR_TRACE)
    assert errors == []
    doc = done[0]
    assert (doc["kind"], doc["hz"], doc["frames"], doc["unreal"]) == ("trace", 60, 150, "5.4.4-0+UE5")
    events = [s["frame"] for s in doc["samples"] if s["events"]]
    assert events == [65], "the mover's end-of-tick position first enters the box on frame 65"
    frames = [s["frame"] for s in doc["samples"]]
    assert frames == sorted(set(range(0, 151, 5)) | {65, 66})
    by_frame = {s["frame"]: s for s in doc["samples"]}
    assert by_frame[65]["door"] == [0.0, 0.0, 0.0, 1.0], "sampled after the overlap, before any tick"
    assert by_frame[66]["door"] == [0.0, 0.0, 1.0, 1.0]
    moves = [c for c in unreal.CALLS if c[0] == "set_actor_location"]
    assert moves[0][2] == (-400.0, 900.0, 100.0), "frame 0: the start, in the door's actor space"
    assert moves[60][2] == pytest.approx((-200.0, 900.0, 100.0)), "frame 60: one second at 200 cm/s"
    assert len(moves) == 151


def test_pie_trace_spawns_movers_before_play_and_cleans_up_after(door):
    _run(sample.DOOR_TRACE)
    names = [c[0] for c in unreal.CALLS]
    spawn = names.index("spawn_actor_from_class")
    assert spawn < names.index("editor_request_begin_play") < names.index("editor_request_end_play")
    assert names.index("destroy_actor") > names.index("editor_request_end_play")
    assert "unregister_slate_post_tick_callback" in names
    mover = next(c for c in unreal.CALLS if c[0] == "spawned")[1]
    comp = mover.get_editor_property("static_mesh_component")
    assert comp.get_editor_property("static_mesh").get_path_name() == pie.SPHERE
    assert comp.get_collision_profile_name() == pie.MOVER_PROFILE
    assert comp.get_editor_property("generate_overlap_events") is True
    scale = mover.get_actor_scale3d()
    assert (scale.x, scale.y, scale.z) == pytest.approx((0.68, 0.68, 0.68)), "the engine sphere is 50 cm"
    trigger = next(c for c in door.get_components_by_class(None) if c.get_name() == "Trigger")
    assert trigger.on_component_begin_overlap.callables == [], "the event is unbound"


def test_pie_trace_refuses_a_tick_that_is_not_one_sixtieth(door):
    done, errors = _run(sample.DOOR_TRACE, delta=1.0 / 30.0)
    assert done == []
    assert "60 Hz" in errors[0] and "UseFixedTimeStep" in errors[0]
    assert "editor_request_end_play" in [c[0] for c in unreal.CALLS]


def test_pie_trace_names_a_missing_actor_or_component(door):
    spec = TraceSpec(name="X", actor="Nope_1", frames=5, every=5,
                     movers=(Mover("M", (0.0, 0.0, 0.0), (0.0, 0.0, 0.0), 10.0),),
                     tracks=(Track("x", "DoorMesh", "relative_rotation"),),
                     events=(Event("overlap", "Trigger", "on_component_begin_overlap"),))
    with pytest.raises(RuntimeError, match="Nope_1"):
        pie.PieTrace(spec, print, print).start()
    spec = TraceSpec(name="X", actor="BP_Door_C_1", frames=5, every=5, movers=(),
                     tracks=(Track("x", "Hinge", "relative_rotation"),), events=())
    with pytest.raises(RuntimeError, match="Hinge"):
        pie.PieTrace(spec, print, print).start()


def test_record_into_bundle_adds_each_trace_and_quits(door, tmp_path):
    root = str(tmp_path / "S.ixbundle")
    writer = BundleWriter(root)
    rel = writer.write_json("levels/Courtyard.level.json", {}, "level", LEVEL)
    writer.finish("S", "5.4.4", "commandlet", [{"name": "Courtyard", "object_path": LEVEL, "file": rel}], [], [])
    pie.record_into_bundle(root, [sample.DOOR_TRACE])
    for _ in range(400):
        unreal.tick(1.0 / 60.0)
    with open(os.path.join(root, "bundle.json"), encoding="utf-8") as f:
        files = {f["path"]: f for f in json.load(f)["files"]}
    assert files["oracle/BP_Door.trace.json"]["kind"] == "trace"
    assert files["oracle/BP_Door.trace.json"]["source"] == "/Game/BP_Door.BP_Door"
    assert ("quit_editor",) in unreal.CALLS
