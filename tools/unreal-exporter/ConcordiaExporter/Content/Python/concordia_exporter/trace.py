"""Behaviour traces (`oracle/<Name>.trace.json`): values sampled per tick in play-in-editor.

The document has the Godot trace's shape (`concordia-translate`'s `read_godot_trace`):
`{"kind": "trace", "hz", "frames", "unreal": <engine version>, "samples": [{"frame", "events",
<key>: value}]}`; the `unreal` key marks Unreal space (cm, left-handed, Z up). Frame f is sampled
at the end of the f-th tick (frame 0 before the first). `pie` records it in the editor; the
synthetic bundle computes it. Pure: never imports `unreal`."""

import math
import re
from dataclasses import dataclass

KIND = "trace"
HZ = 60
FOLDER = "oracle"
# What a track samples: a component's relative or world location or rotation (quaternion).
TRACK_VALUES = ("relative_location", "relative_rotation", "world_location", "world_rotation")
_NAME = re.compile(r"^[A-Za-z0-9_\-]+$")


def _vec3(value, what):
    if len(value) != 3 or not all(isinstance(v, (int, float)) and math.isfinite(v) for v in value):
        raise ValueError("%s must be 3 finite numbers, not %r" % (what, value))
    return tuple(float(v) for v in value)


def _name(value, what):
    if not isinstance(value, str) or not _NAME.match(value):
        raise ValueError("%s must be a plain name, not %r" % (what, value))
    return value


@dataclass(frozen=True)
class Mover:
    """A sphere moved kinematically each tick: start + velocity · t (cm, cm/s, the actor's space)."""
    name: str
    start: tuple
    velocity: tuple
    radius: float

    def __post_init__(self):
        _name(self.name, "a mover's name")
        object.__setattr__(self, "start", _vec3(self.start, "%s: start" % self.name))
        object.__setattr__(self, "velocity", _vec3(self.velocity, "%s: velocity" % self.name))
        if not isinstance(self.radius, (int, float)) or not self.radius > 0:
            raise ValueError("%s: radius must be above 0, not %r" % (self.name, self.radius))


@dataclass(frozen=True)
class Track:
    """A sampled value: sample key `key` is `value` of the actor's component `component`."""
    key: str
    component: str
    value: str

    def __post_init__(self):
        _name(self.key, "a track's key")
        if self.key in ("frame", "events"):
            raise ValueError("a track can't be keyed %r (the frame and events keys are the trace's)" % self.key)
        _name(self.component, "%s: component" % self.key)
        if self.value not in TRACK_VALUES:
            raise ValueError("%s: value must be one of %s, not %r" % (self.key, ", ".join(TRACK_VALUES), self.value))


@dataclass(frozen=True)
class Event:
    """A named event: the component's multicast `delegate` firing (e.g. begin-overlap)."""
    name: str
    component: str
    delegate: str

    def __post_init__(self):
        _name(self.name, "an event's name")
        _name(self.component, "%s: component" % self.name)
        _name(self.delegate, "%s: delegate" % self.name)


@dataclass(frozen=True)
class TraceSpec:
    """What to record about actor `actor` (its object name) for `frames` ticks at `hz`, sampling
    every `every` frames plus each frame with an event and the one after."""
    name: str
    actor: str
    frames: int
    every: int
    movers: tuple = ()
    tracks: tuple = ()
    events: tuple = ()
    hz: int = HZ

    def __post_init__(self):
        _name(self.name, "a trace's name")
        _name(self.actor, "%s: actor" % self.name)
        for field in ("hz", "frames", "every"):
            value = getattr(self, field)
            if not isinstance(value, int) or isinstance(value, bool) or value <= 0:
                raise ValueError("%s: %s must be a whole number above 0, not %r" % (self.name, field, value))
        keys = [t.key for t in self.tracks]
        if len(set(keys)) != len(keys):
            raise ValueError("%s: a track key is used twice in %s" % (self.name, keys))


def trace_path(name):
    """`oracle/<name>.trace.json`."""
    return "%s/%s.trace.json" % (FOLDER, _name(name, "a trace's name"))


def mover_location(mover, frame, hz):
    """Where `mover` is at the end of tick `frame` (its own space)."""
    if not isinstance(frame, int) or frame < 0:
        raise ValueError("frame must be a whole number from 0, not %r" % (frame,))
    t = frame / hz
    return tuple(s + v * t for s, v in zip(mover.start, mover.velocity))


def trace_document(engine_version, hz, frames, samples):
    """The trace document; refuses bad counts, unordered frames and malformed samples."""
    if not isinstance(engine_version, str) or not engine_version.strip():
        raise ValueError("the engine version must be non-empty text, not %r" % (engine_version,))
    for what, value in (("hz", hz), ("frames", frames)):
        if not isinstance(value, int) or isinstance(value, bool) or value <= 0:
            raise ValueError("%s must be a whole number above 0, not %r" % (what, value))
    last = -1
    for i, sample in enumerate(samples):
        frame = _check_sample(sample, i, frames)
        if frame <= last:
            raise ValueError("samples[%d]: frames must be increasing (%d after %d)" % (i, frame, last))
        last = frame
    return {"kind": KIND, "hz": hz, "frames": frames, "unreal": engine_version, "samples": list(samples)}


def _check_sample(sample, i, frames):
    if not isinstance(sample, dict):
        raise ValueError("samples[%d] must be an object" % i)
    frame = sample.get("frame")
    if not isinstance(frame, int) or isinstance(frame, bool) or not 0 <= frame <= frames:
        raise ValueError("samples[%d]: frame must be a whole number from 0 to %d, not %r" % (i, frames, frame))
    events = sample.get("events")
    if not isinstance(events, list) or not all(isinstance(e, str) for e in events):
        raise ValueError("samples[%d]: events must be a list of names" % i)
    for key, value in sample.items():
        _check_value(value, "samples[%d].%s" % (i, key))
    return frame


def _check_value(value, where):
    if isinstance(value, float) and not math.isfinite(value):
        raise ValueError("%s: %r is not a finite number" % (where, value))
    if isinstance(value, (list, tuple)):
        for v in value:
            _check_value(v, where)


class Recorder:
    """Per-frame bookkeeping for one spec: events land on the current frame, and values are read
    only on the frames that are sampled."""

    def __init__(self, spec):
        self.spec = spec
        self.frame = 0
        self._events = {}
        self._samples = []
        self._known = {e.name for e in spec.events}

    @property
    def done(self):
        """Whether the last frame has been recorded."""
        return self.frame > self.spec.frames

    def event(self, name):
        """Records event `name` on the current frame."""
        if name not in self._known:
            raise ValueError("unknown event %r (the spec names %s)" % (name, sorted(self._known)))
        self._events.setdefault(self.frame, []).append(name)

    def wants(self):
        """Whether the current frame is sampled."""
        f = self.frame
        return (f % self.spec.every == 0 or f == self.spec.frames or f in self._events
                or (f - 1) in self._events)

    def record(self, read_values):
        """Samples the current frame with `read_values()` (`{track key: value}`) if it is wanted."""
        if not self.wants():
            return
        values = read_values()
        missing = [t.key for t in self.spec.tracks if t.key not in values]
        if missing:
            raise ValueError("frame %d: no value for %s" % (self.frame, ", ".join(missing)))
        sample = {"frame": self.frame, "events": list(self._events.get(self.frame, []))}
        sample.update({k: [float(v) for v in values[k]] for k in values})
        self._samples.append(sample)

    def advance(self):
        """Moves to the next frame."""
        if self.done:
            raise RuntimeError("%s: the recording is done" % self.spec.name)
        self.frame += 1

    def document(self, engine_version):
        """The trace document, once every frame is recorded."""
        if not self.done:
            raise RuntimeError("%s: the recording is not done (frame %d of %d)"
                               % (self.spec.name, self.frame, self.spec.frames))
        return trace_document(engine_version, self.spec.hz, self.spec.frames, self._samples)
