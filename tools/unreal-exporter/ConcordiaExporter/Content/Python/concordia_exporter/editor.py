"""Reads the editor's actors, components and asset properties into plain records.

Only what `tables` names is read; a property that can't be read is listed under
`_unread`, never silently left out. Object references go through `References`, which applies the
`/Engine` and `/Script` filter and collects what the export must write."""

import unreal

from . import paths
from . import level
from .level import ActorRecord, ComponentRecord, Trs
from .tables import (BASES, CAMERAS, INSTANCED, INSTANCES, POST_PROCESS, POST_SETTINGS, POST_VOLUME,
                     PROPERTIES, VOLUME_KEY, VOLUMES)

LANDSCAPES = ("Landscape", "LandscapeProxy", "LandscapeStreamingProxy")


class References:
    """Object references met while reading: engine ones become `engine_ref:`, plugin ones not
    asked for are skipped (with a reason), the rest are queued for export in the current scope."""

    def __init__(self, include_plugins=()):
        self.include_plugins = set(include_plugins)
        self.engine_refs = set()
        self.skipped = {}
        self._scopes = []

    def push(self):
        """Starts collecting the references of one level or asset."""
        self._scopes.append({})

    def pop(self):
        """The objects referenced since the matching `push`, by path."""
        return self._scopes.pop()

    def reference(self, obj):
        """The JSON text for a reference to `obj`."""
        path = paths.object_path(obj.get_path_name())
        where = paths.origin(path)
        if where == "engine":
            self.engine_refs.add(path)
            return paths.engine_ref(path)
        if where == "plugin" and paths.mount(path) not in self.include_plugins:
            self.skip(path, "plugin content; export it with include_plugins=[%r]" % paths.mount(path))
            return path
        if self._scopes:
            self._scopes[-1][path] = obj
        return path

    def skip(self, path, reason):
        """Records content that is referenced but not written."""
        self.skipped[paths.object_path(path)] = reason

    def skipped_list(self):
        """`skipped` entries for the manifest."""
        return [{"object_path": p, "reason": r} for p, r in sorted(self.skipped.items())]


def to_json(value, refs):
    """A JSON value for an editor value; objects become references."""
    if value is None or isinstance(value, (bool, int, float)):
        return value
    if isinstance(value, str):
        return str(value)
    if isinstance(value, unreal.EnumBase):
        return value.name
    if isinstance(value, (list, tuple)):
        return [to_json(v, refs) for v in value]
    if isinstance(value, dict):
        return {str(k): to_json(v, refs) for k, v in value.items()}
    if isinstance(value, unreal.Object):
        return refs.reference(value)
    return _struct(value)


def _struct(value):
    for fields in (("x", "y", "z", "w"), ("x", "y", "z"), ("x", "y"), ("r", "g", "b", "a")):
        if isinstance(value, _STRUCTS.get(fields, ())):
            return [getattr(value, f) for f in fields]
    if isinstance(value, unreal.Rotator):
        return {"pitch": value.pitch, "yaw": value.yaw, "roll": value.roll}
    if isinstance(value, unreal.Transform):
        return {"translation": _struct(value.translation), "rotation": _struct(value.rotation),
                "scale": _struct(value.scale3d)}
    return {"_text": str(value)}


_STRUCTS = {
    ("x", "y", "z", "w"): (unreal.Quat, unreal.Vector4),
    ("x", "y", "z"): (unreal.Vector,),
    ("x", "y"): (unreal.Vector2D,),
    ("r", "g", "b", "a"): (unreal.LinearColor, unreal.Color),
}


def read_properties(obj, names, refs):
    """`{key: value}` for each entry of `names`, plus `_unread` for those that failed."""
    out, unread = {}, []
    for entry in names:
        key, _, how = entry.partition("=")
        try:
            out[key.replace(".", "_")] = to_json(_read(obj, key, how), refs)
        except Exception:  # noqa: BLE001 - any failure is reported in `_unread`
            unread.append(key)
    if unread:
        out["_unread"] = sorted(unread)
    return out


def _read(obj, key, method):
    if method:
        return getattr(obj, method)()
    value = obj
    for part in key.split("."):
        value = value.get_editor_property(part)
    return value


def table_for(component):
    """The property list for `component`'s class, or its nearest listed base."""
    name = component.get_class().get_name()
    if name in PROPERTIES:
        return PROPERTIES[name]
    for base in BASES:
        cls = getattr(unreal, base, None)
        if isinstance(cls, type) and isinstance(component, cls):
            return PROPERTIES[base]
    return PROPERTIES["SceneComponent"] if _has(component, "relative_location") else ()


def trs_of_transform(transform):
    """A `Trs` from an `unreal.Transform`."""
    return Trs(tuple(_struct(transform.translation)), tuple(_struct(transform.rotation)),
               tuple(_struct(transform.scale3d)))


def relative_trs(component):
    """A scene component's transform relative to its attach parent (None for other components)."""
    if not _has(component, "relative_location"):
        return None
    rotation = component.get_editor_property("relative_rotation").quaternion()
    return Trs(tuple(_struct(component.get_editor_property("relative_location"))),
               tuple(_struct(rotation)),
               tuple(_struct(component.get_editor_property("relative_scale3d"))))


def component_record(component, owned, refs):
    """A component as a record; `owned` holds the names of the actor's own components."""
    parent = component.get_attach_parent() if hasattr(component, "get_attach_parent") else None
    parent_name = parent.get_name() if parent is not None and parent.get_name() in owned else None
    properties = read_properties(component, table_for(component), refs)
    if is_instanced(component):
        _read_instances(component, properties)
    if is_camera(component):
        _read_post(component, properties, refs)
    return ComponentRecord(
        name=component.get_name(), class_path=component.get_class().get_path_name(),
        attach_parent=parent_name, relative=relative_trs(component), properties=properties)


def is_camera(component):
    """Whether `component` is a camera (or derives from one)."""
    if component.get_class().get_name() in CAMERAS:
        return True
    cls = getattr(unreal, CAMERAS[0], None)
    return isinstance(cls, type) and isinstance(component, cls)


def read_post_settings(settings, refs):
    """The overridden `POST_SETTINGS` fields of an `FPostProcessSettings` as `{field: value}`."""
    return {f: to_json(settings.get_editor_property(f), refs) for f in POST_SETTINGS
            if settings.get_editor_property("override_" + f)}


def _read_post(component, properties, refs):
    try:
        properties[POST_PROCESS] = read_post_settings(component.get_editor_property(POST_PROCESS), refs)
    except Exception:  # noqa: BLE001 - reported in `_unread`, like any property
        properties["_unread"] = sorted(set(properties.get("_unread", [])) | {POST_PROCESS})


def is_post_volume(actor):
    """Whether `actor` is a post-process volume."""
    return actor.get_class().get_name() in VOLUMES


def read_post_volume(actor, refs):
    """A post-process volume's `POST_VOLUME` properties and its overridden `settings`."""
    out = read_properties(actor, POST_VOLUME, refs)
    try:
        out["settings"] = read_post_settings(actor.get_editor_property("settings"), refs)
    except Exception:  # noqa: BLE001 - reported in `_unread`, like any property
        out["_unread"] = sorted(set(out.get("_unread", [])) | {"settings"})
    return out


def is_instanced(component):
    """Whether `component` is an instanced static mesh (or derives from one)."""
    if component.get_class().get_name() in INSTANCED:
        return True
    cls = getattr(unreal, INSTANCED[0], None)
    return isinstance(cls, type) and isinstance(component, cls)


def read_instances(component):
    """Each instance's transform relative to the component, as transform JSON."""
    out = []
    for i in range(component.get_instance_count()):
        got = component.get_instance_transform(i, world_space=False)
        transform = got[-1] if isinstance(got, tuple) else got
        if transform is None:
            raise RuntimeError("%s: instance %d has no transform" % (component.get_name(), i))
        out.append(level.trs_json(trs_of_transform(transform), "%s[%d]" % (component.get_name(), i)))
    return out


def _read_instances(component, properties):
    try:
        properties[INSTANCES] = read_instances(component)
    except Exception:  # noqa: BLE001 - reported in `_unread`, like any property
        properties["_unread"] = sorted(set(properties.get("_unread", [])) | {INSTANCES})


def actor_record(actor, refs):
    """An actor as a record. Attached actors keep the transform relative to their parent."""
    parent = actor.get_attach_parent_actor()
    class_path = actor.get_class().get_path_name()
    blueprint = paths.blueprint_of_class(class_path)
    if blueprint:
        asset = unreal.load_asset(blueprint)
        blueprint = refs.reference(asset) if asset is not None else blueprint
    components = sorted(actor.get_components_by_class(unreal.ActorComponent), key=lambda c: c.get_name())
    owned = {c.get_name() for c in components}
    extra = {VOLUME_KEY: read_post_volume(actor, refs)} if is_post_volume(actor) else {}
    return ActorRecord(
        path=actor.get_path_name(), label=actor.get_actor_label(), class_path=class_path,
        parent=parent.get_path_name() if parent is not None else None,
        transform=_actor_trs(actor, parent),
        tags=[str(t) for t in actor.get_editor_property("tags")],
        components=[component_record(c, owned, refs) for c in components],
        blueprint=blueprint, folder=str(actor.get_folder_path()), extra=extra)


def _actor_trs(actor, parent):
    root = _root(actor)
    if parent is not None and root is not None:
        return relative_trs(root)
    return trs_of_transform(actor.get_actor_transform())


def _root(actor):
    try:
        return actor.get_editor_property("root_component")
    except Exception:  # noqa: BLE001 - actors without a root have no relative transform
        return None


def is_landscape(actor):
    """Whether `actor` is a landscape (exported through the C++ module)."""
    return actor.get_class().get_name() in LANDSCAPES


def actor_bounds(actor):
    """(`origin`, `extent`) of the actor's components in world space, in cm."""
    origin, extent = actor.get_actor_bounds(False)
    return _struct(origin), _struct(extent)


def _has(obj, prop):
    try:
        obj.get_editor_property(prop)
        return True
    except Exception:  # noqa: BLE001 - absent property
        return False


def metadata_tags(obj):
    """The asset's metadata tags (`EditorAssetLibrary.get_metadata_tag_values`) as text, for the
    licence report's evidence; the exporter records them and never interprets them."""
    values = unreal.EditorAssetLibrary.get_metadata_tag_values(obj) or {}
    return {str(k): str(v) for k, v in values.items() if str(k)}
