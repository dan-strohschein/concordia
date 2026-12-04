"""Behaviour traces (`trace.py`): the recorder's bookkeeping and the trace document, the same JSON
shape as the Godot trace (`concordia-translate`'s `read_godot_trace`) with `unreal` marking
Unreal space."""

import pytest

from concordia_exporter import canonical, trace
from concordia_exporter.trace import Event, Mover, Recorder, Track, TraceSpec


def _spec(**kw):
    base = dict(name="BP_Gate", actor="BP_Gate_C_1", frames=20, every=5,
                movers=(Mover("Ball", start=(-100.0, 0.0, 50.0), velocity=(60.0, 0.0, 0.0), radius=10.0),),
                tracks=(Track("gate", component="Leaf", value="relative_rotation"),),
                events=(Event("overlap", component="Trigger", delegate="on_component_begin_overlap"),))
    base.update(kw)
    return TraceSpec(**base)


def test_trace_document_has_the_godot_trace_shape_marked_unreal():
    samples = [{"frame": 0, "events": [], "gate": [0.0, 0.0, 0.0, 1.0]},
               {"frame": 5, "events": ["overlap"], "gate": [0.0, 0.0, 0.5, 0.8660254]}]
    doc = trace.trace_document("5.4.4-0+UE5", 60, 5, samples)
    assert doc == {"kind": "trace", "hz": 60, "frames": 5, "unreal": "5.4.4-0+UE5", "samples": samples}
    assert "godot" not in doc
    assert canonical.dumps(doc) == canonical.dumps(dict(doc))
    assert trace.trace_path("BP_Door") == "oracle/BP_Door.trace.json"
    assert trace.KIND == "trace"


@pytest.mark.parametrize("args,match", [
    (("", 60, 5, []), "engine"),
    (("5.4", 0, 5, []), "hz"),
    (("5.4", 60.0, 5, []), "hz"),
    (("5.4", 60, 0, []), "frames"),
    (("5.4", 60, 5, [{"events": []}]), "frame"),
    (("5.4", 60, 5, [{"frame": 6, "events": []}]), "frame"),
    (("5.4", 60, 5, [{"frame": -1, "events": []}]), "frame"),
    (("5.4", 60, 5, [{"frame": 2, "events": []}, {"frame": 2, "events": []}]), "increasing"),
    (("5.4", 60, 5, [{"frame": 3, "events": []}, {"frame": 2, "events": []}]), "increasing"),
    (("5.4", 60, 5, [{"frame": 1}]), "events"),
    (("5.4", 60, 5, [{"frame": 1, "events": "overlap"}]), "events"),
    (("5.4", 60, 5, [{"frame": 1, "events": [3]}]), "events"),
    (("5.4", 60, 5, [{"frame": 1, "events": [], "x": float("nan")}]), "finite"),
    (("5.4", 60, 5, ["frame"]), "object"),
])
def test_trace_document_refuses_bad_input(args, match):
    with pytest.raises(ValueError, match=match):
        trace.trace_document(*args)


@pytest.mark.parametrize("bad", ["", "a/b", "../x", None])
def test_trace_path_refuses_bad_names(bad):
    with pytest.raises(ValueError):
        trace.trace_path(bad)


def test_movers_move_kinematically_from_their_start():
    m = Mover("Ball", start=(-100.0, 0.0, 50.0), velocity=(60.0, 30.0, 0.0), radius=10.0)
    assert trace.mover_location(m, 0, 60) == (-100.0, 0.0, 50.0)
    assert trace.mover_location(m, 60, 60) == (-40.0, 30.0, 50.0)
    assert trace.mover_location(m, 30, 60) == (-70.0, 15.0, 50.0)
    with pytest.raises(ValueError):
        trace.mover_location(m, -1, 60)


def test_specs_are_validated():
    with pytest.raises(ValueError, match="hz"):
        _spec(hz=0)
    with pytest.raises(ValueError, match="every"):
        _spec(every=0)
    with pytest.raises(ValueError, match="frames"):
        _spec(frames=0)
    with pytest.raises(ValueError, match="radius"):
        Mover("Ball", start=(0.0, 0.0, 0.0), velocity=(0.0, 0.0, 0.0), radius=0.0)
    with pytest.raises(ValueError, match="value"):
        Track("gate", component="Leaf", value="scale")
    with pytest.raises(ValueError, match="frame"):
        Track("frame", component="Leaf", value="relative_rotation")
    with pytest.raises(ValueError, match="twice"):
        _spec(tracks=(Track("gate", "Leaf", "relative_rotation"), Track("gate", "Leaf", "relative_location")))


def test_recorder_samples_every_n_frames_plus_each_event_frame_and_the_next():
    rec = Recorder(_spec())
    seen = []
    while not rec.done:
        if rec.frame == 7:
            rec.event("overlap")
        rec.record(lambda: seen.append(rec.frame) or {"gate": [0.0, 0.0, 0.0, float(rec.frame)]})
        rec.advance()
    doc = rec.document("5.4.4-0+UE5")
    frames = [s["frame"] for s in doc["samples"]]
    assert frames == [0, 5, 7, 8, 10, 15, 20]
    assert seen == frames, "values are read only on sampled frames"
    assert [s["events"] for s in doc["samples"]] == [[], [], ["overlap"], [], [], [], []]
    assert doc["samples"][2]["gate"] == [0.0, 0.0, 0.0, 7.0]
    assert (doc["frames"], doc["hz"], doc["unreal"]) == (20, 60, "5.4.4-0+UE5")
    with pytest.raises(RuntimeError, match="done"):
        rec.advance()


def test_recorder_refuses_unknown_events_and_values_that_miss_a_track():
    rec = Recorder(_spec())
    with pytest.raises(ValueError, match="unknown event"):
        rec.event("hit")
    with pytest.raises(ValueError, match="gate"):
        rec.record(lambda: {})
    with pytest.raises(RuntimeError, match="not done"):
        rec.document("5.4")
