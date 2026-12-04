"""Records behaviour traces (`trace.TraceSpec`) in play-in-editor, one tick at a time.

Run the editor at a fixed step (`-UseFixedTimeStep -FPS=60`): each post-tick callback is one tick,
and a tick of any other length stops the recording. Movers are placed in the editor world before
play (an engine sphere, overlapping dynamic objects) and moved kinematically each tick; tracked
values and named events come from the play copy of the traced actor.

    import concordia_exporter.pie as pie, concordia_exporter.sample as s
    pie.record_into_bundle("/path/Out.ixbundle", s.TRACES)
"""

import unreal

from . import paths, trace
from .bundle import BundleWriter

SPHERE = "/Engine/BasicShapes/Sphere.Sphere"
SPHERE_RADIUS = 50.0  # cm: the engine's BasicShapes sphere
MOVER_LABEL = "ConcordiaTraceMover"
MOVER_PROFILE = "OverlapAllDynamic"
RATE_TOLERANCE = 1e-4  # seconds a tick may differ from 1 / hz


def _level_editor():
    return unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)


def _named(actors, name):
    return next((a for a in actors if name in (a.get_name(), a.get_actor_label())), None)


def _component(actor, name):
    comp = next((c for c in actor.get_components_by_class(unreal.ActorComponent) if c.get_name() == name), None)
    if comp is None:
        raise RuntimeError("%s has no component %s" % (actor.get_name(), name))
    return comp


def _value(comp, what):
    if what == "relative_rotation":
        return _quat(comp.get_editor_property("relative_rotation").quaternion())
    if what == "relative_location":
        return _vec(comp.get_editor_property("relative_location"))
    if what == "world_location":
        return _vec(comp.get_world_location())
    return _quat(comp.get_world_rotation().quaternion())


def _vec(v):
    return [v.x, v.y, v.z]


def _quat(q):
    return [q.x, q.y, q.z, q.w]


class PieTrace:
    """One recording: `start` it, and the editor's ticks drive it to `on_done(document)` or
    `on_error(message)`; either way play ends and the movers are removed."""

    def __init__(self, spec, on_done, on_error):
        self.spec, self.on_done, self.on_error = spec, on_done, on_error
        self.source = None
        self._recorder = trace.Recorder(spec)
        self._editor_movers, self._play_movers, self._bound = [], [], []
        self._actor = self._at = self._handle = None

    def start(self):
        """Checks the actor, places the movers and starts play; refuses a spec the level can't meet."""
        actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem).get_all_level_actors()
        actor = _named(actors, self.spec.actor)
        if actor is None:
            raise RuntimeError("%s: no actor %s in the open level" % (self.spec.name, self.spec.actor))
        for name in [t.component for t in self.spec.tracks] + [e.component for e in self.spec.events]:
            _component(actor, name)
        for event in self.spec.events:
            if not hasattr(_component(actor, event.component), event.delegate):
                raise RuntimeError("%s.%s has no delegate %s" % (self.spec.actor, event.component, event.delegate))
        self.source = paths.blueprint_of_class(actor.get_class().get_path_name()) or actor.get_path_name()
        self._at = actor.get_actor_transform()
        self._editor_movers = [self._spawn_mover(m) for m in self.spec.movers]
        self._handle = unreal.register_slate_post_tick_callback(self._tick)
        _level_editor().editor_request_begin_play()

    def _spawn_mover(self, mover):
        start = self._at.transform_location(unreal.Vector(*mover.start))
        actor = unreal.get_editor_subsystem(unreal.EditorActorSubsystem).spawn_actor_from_class(
            unreal.StaticMeshActor, start)
        actor.set_actor_label("%s_%s" % (MOVER_LABEL, mover.name))
        comp = actor.get_editor_property("static_mesh_component")
        comp.set_editor_property("mobility", unreal.ComponentMobility.MOVABLE)
        sphere = unreal.load_asset(SPHERE)
        if sphere is None:
            raise RuntimeError("the engine sphere %s did not load" % SPHERE)
        comp.set_static_mesh(sphere)
        comp.set_collision_profile_name(MOVER_PROFILE)
        comp.set_generate_overlap_events(True)
        s = mover.radius / SPHERE_RADIUS
        actor.set_actor_scale3d(unreal.Vector(s, s, s))
        return actor

    def _tick(self, delta_seconds):
        try:
            self._step(delta_seconds)
        except Exception as e:  # noqa: BLE001 - a callback must not raise; the recording stops
            self._stop()
            self.on_error("%s: %s" % (self.spec.name, e))

    def _step(self, delta_seconds):
        world = unreal.get_editor_subsystem(unreal.UnrealEditorSubsystem).get_game_world()
        if world is None:
            return
        if self._actor is None:
            self._bind(world)  # frame 0: play has begun, before the movers' first step
        else:
            step = 1.0 / self.spec.hz
            if abs(delta_seconds - step) > RATE_TOLERANCE:
                raise RuntimeError("a tick took %.6f s, not 1/%d s: run the editor at a fixed %d Hz "
                                   "(-UseFixedTimeStep -FPS=%d)" % (delta_seconds, self.spec.hz, self.spec.hz,
                                                                    self.spec.hz))
            self._recorder.advance()
        frame = self._recorder.frame
        for mover, actor in zip(self.spec.movers, self._play_movers):
            local = trace.mover_location(mover, frame, self.spec.hz)
            actor.set_actor_location(self._at.transform_location(unreal.Vector(*local)), False, False)
        self._recorder.record(self._values)
        if frame == self.spec.frames:
            self._recorder.advance()
            doc = self._recorder.document(unreal.SystemLibrary.get_engine_version())
            self._stop()
            self.on_done(doc)

    def _bind(self, world):
        actors = unreal.GameplayStatics.get_all_actors_of_class(world, unreal.Actor)
        actor = _named(actors, self.spec.actor)
        if actor is None:
            raise RuntimeError("no actor %s in the play world" % self.spec.actor)
        for mover in self.spec.movers:
            found = _named(actors, "%s_%s" % (MOVER_LABEL, mover.name))
            if found is None:
                raise RuntimeError("mover %s is not in the play world" % mover.name)
            self._play_movers.append(found)
        for event in self.spec.events:
            delegate = getattr(_component(actor, event.component), event.delegate)
            fn = self._listener(event.name)
            delegate.add_callable(fn)
            self._bound.append((delegate, fn))
        self._actor = actor

    def _listener(self, name):
        def fired(*_args):
            self._recorder.event(name)
        return fired

    def _values(self):
        return {t.key: _value(_component(self._actor, t.component), t.value) for t in self.spec.tracks}

    def _stop(self):
        for delegate, fn in self._bound:
            delegate.remove_callable(fn)
        self._bound = []
        if self._handle is not None:
            unreal.unregister_slate_post_tick_callback(self._handle)
            self._handle = None
        _level_editor().editor_request_end_play()
        subsystem = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
        for actor in self._editor_movers:
            subsystem.destroy_actor(actor)
        self._editor_movers = []


def record_into_bundle(bundle_dir, specs, quit_editor=True):
    """Records each spec in turn, adds `oracle/<name>.trace.json` to the finished bundle at
    `bundle_dir`, then quits the editor (on an error, logs it and writes nothing)."""
    BundleWriter.reopen(bundle_dir)  # fail now, not after recording, if the bundle is wrong
    _Sequence(bundle_dir, list(specs), quit_editor).next()


class _Sequence:
    def __init__(self, bundle_dir, specs, quit_editor):
        self.bundle_dir, self.specs, self.quit_editor = bundle_dir, specs, quit_editor
        self.done = []
        self._wait = None

    def next(self):
        if len(self.done) == len(self.specs):
            self._write()
            return
        if _level_editor().is_in_play_in_editor():
            if self._wait is None:
                self._wait = unreal.register_slate_post_tick_callback(lambda _dt: self._resume())
            return
        recording = PieTrace(self.specs[len(self.done)], None, self._failed)
        recording.on_done = lambda doc: self._recorded(recording, doc)
        try:
            recording.start()
        except Exception as e:  # noqa: BLE001 - reported, then the editor quits
            self._failed(str(e))

    def _resume(self):
        if not _level_editor().is_in_play_in_editor():
            unreal.unregister_slate_post_tick_callback(self._wait)
            self._wait = None
            self.next()

    def _recorded(self, recording, doc):
        self.done.append((recording.spec, recording.source, doc))
        self.next()

    def _write(self):
        writer = BundleWriter.reopen(self.bundle_dir)
        for spec, source, doc in self.done:
            writer.write_json(trace.trace_path(spec.name), doc, trace.KIND, source)
        writer.refinish()
        unreal.log("Concordia Exporter: added %d trace(s) to %s" % (len(self.done), self.bundle_dir))
        self._quit()

    def _failed(self, message):
        unreal.log_error("Concordia Exporter: trace recording failed: %s" % message)
        self._quit()

    def _quit(self):
        if self.quit_editor:
            unreal.SystemLibrary.quit_editor()
