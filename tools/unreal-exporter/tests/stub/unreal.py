"""A stand-in for Unreal's `unreal` Python module, enough to test the exporter without an editor.

It models the parts of the editor scripting API the plugin calls, as Unreal's public Python API
reference describes them: subsystems, actors and components with editor properties, the math
structs, asset loading, `AssetExportTask`, the glTF exporter, `MaterialEditingLibrary` and the
plugin's own C++ library (`ConcordiaExportLibrary`). Tests build a world with `reset()`,
`add_asset()` and `add_actor()`; exports write placeholder bytes and are logged in `CALLS`.
Our own code (MIT OR Apache-2.0); no Unreal source.
"""

import json
import os

CALLS = []
_ASSETS = {}
_ACTORS = []
_LOADED = []
# Play in editor: tick callbacks, whether play was asked for or is running, and the tick count.
_CALLBACKS = {}
_PIE = {"requested": False, "running": False, "ticks": 0}
_LEVEL = ["/Game/Maps/Yard.Yard"]
# Test hooks: the fake engine. ON_MOVE(actor, location) runs when an actor is moved, ON_TICK()
# when the world ticks (before the post-tick callbacks).
ON_MOVE = []
ON_TICK = []


def reset():
    """Empties the world, the hooks and the call log."""
    CALLS.clear()
    _ASSETS.clear()
    _ACTORS.clear()
    _LOADED.clear()
    _CALLBACKS.clear()
    _PIE.update(requested=False, running=False, ticks=0)
    _LEVEL[0] = "/Game/Maps/Yard.Yard"
    ON_MOVE.clear()
    ON_TICK.clear()


def set_level(object_path):
    """Makes `object_path` the open level (spawned actors are named in it)."""
    _LEVEL[0] = object_path


def tick(delta_seconds):
    """One editor frame: the play world ticks (if playing), then the post-tick callbacks run."""
    if _PIE["requested"]:
        _PIE["running"] = True
    if _PIE["running"]:
        _PIE["ticks"] += 1
        for hook in list(ON_TICK):
            hook()
    for callback in list(_CALLBACKS.values()):
        callback(delta_seconds)


def tick_count():
    """How many times the play world has ticked."""
    return _PIE["ticks"]


def register_slate_post_tick_callback(callback):
    handle = object()
    _CALLBACKS[handle] = callback
    CALLS.append(("register_slate_post_tick_callback",))
    return handle


def unregister_slate_post_tick_callback(handle):
    _CALLBACKS.pop(handle, None)
    CALLS.append(("unregister_slate_post_tick_callback",))


def log_error(message):
    CALLS.append(("log_error", str(message)))


def add_asset(asset):
    """Registers an asset under its object path and its package path."""
    path = asset.get_path_name()
    _ASSETS[path] = asset
    _ASSETS[path.split(".")[0]] = asset
    return asset


def add_actor(actor):
    """Places an actor in the level."""
    _ACTORS.append(actor)
    return actor


def log(message):
    CALLS.append(("log", str(message)))


def log_warning(message):
    CALLS.append(("log_warning", str(message)))


# --- Math structs -------------------------------------------------------------------------------

class StructBase:
    pass


class Vector(StructBase):
    def __init__(self, x=0.0, y=0.0, z=0.0):
        self.x, self.y, self.z = float(x), float(y), float(z)


class Vector2D(StructBase):
    def __init__(self, x=0.0, y=0.0):
        self.x, self.y = float(x), float(y)


class Vector4(StructBase):
    def __init__(self, x=0.0, y=0.0, z=0.0, w=0.0):
        self.x, self.y, self.z, self.w = x, y, z, w


class Quat(StructBase):
    def __init__(self, x=0.0, y=0.0, z=0.0, w=1.0):
        self.x, self.y, self.z, self.w = float(x), float(y), float(z), float(w)

    def rotator(self):
        return Rotator(quat=self)

    def rotate_vector(self, v):
        x, y, z, w = self.x, self.y, self.z, self.w
        # v + 2w(q × v) + 2 q × (q × v)
        cx, cy, cz = y * v.z - z * v.y, z * v.x - x * v.z, x * v.y - y * v.x
        dx, dy, dz = y * cz - z * cy, z * cx - x * cz, x * cy - y * cx
        return Vector(v.x + 2 * (w * cx + dx), v.y + 2 * (w * cy + dy), v.z + 2 * (w * cz + dz))


class Rotator(StructBase):
    """Unreal's Python constructor order is (roll, pitch, yaw)."""

    def __init__(self, roll=0.0, pitch=0.0, yaw=0.0, quat=None):
        self.roll, self.pitch, self.yaw = float(roll), float(pitch), float(yaw)
        self._quat = quat or Quat()

    def quaternion(self):
        return self._quat


class Transform(StructBase):
    """Unreal's Python constructor takes a Rotator; the stub also takes a Quat."""

    def __init__(self, location=None, rotation=None, scale=None):
        self.translation = location or Vector()
        self.rotation = rotation.quaternion() if isinstance(rotation, Rotator) else (rotation or Quat())
        self.scale3d = scale or Vector(1, 1, 1)

    def transform_location(self, v):
        s = Vector(v.x * self.scale3d.x, v.y * self.scale3d.y, v.z * self.scale3d.z)
        r = self.rotation.rotate_vector(s)
        return Vector(r.x + self.translation.x, r.y + self.translation.y, r.z + self.translation.z)


class LinearColor(StructBase):
    def __init__(self, r=0.0, g=0.0, b=0.0, a=1.0):
        self.r, self.g, self.b, self.a = float(r), float(g), float(b), float(a)


class Color(StructBase):
    def __init__(self, r=0, g=0, b=0, a=255):
        self.r, self.g, self.b, self.a = int(r), int(g), int(b), int(a)


class Name(str):
    pass


class Text(str):
    pass


class _EnumMeta(type):
    """`unreal.SomeEnum.MEMBER` gives a member named MEMBER."""

    def __getattr__(cls, name):
        if name.startswith("_") or not name.isupper():
            raise AttributeError(name)
        return cls(name)


class EnumBase(metaclass=_EnumMeta):
    def __init__(self, name):
        self.name = name

    def __eq__(self, other):
        return type(self) is type(other) and self.name == other.name

    def __hash__(self):
        return hash((type(self).__name__, self.name))

    def __str__(self):
        return "<%s.%s: 0>" % (type(self).__name__, self.name)


class LightUnits(EnumBase):
    pass


class GLTFMaterialBakeMode(EnumBase):
    pass


for _enum in ("ComponentMobility", "CollisionEnabled", "CameraProjectionMode", "SkyLightSourceType",
              "TextureCompressionSettings", "TextureGroup", "TextureAddress", "TextureFilter",
              "FrictionCombineMode", "BlendMode", "MaterialShadingModel", "MaterialSamplerType",
              "NoiseFunction", "WorldPositionIncludedOffsets", "LandscapeLayerBlendType",
              "MaterialProperty", "AttachmentRule", "AutoExposureMethod", "TemperatureMethod"):
    globals()[_enum] = _EnumMeta(_enum, (EnumBase,), {})


class _Struct(StructBase):
    """A struct with editor properties (copied on read and write, as Unreal's are)."""

    def __init__(self, **props):
        self._props = dict(props)

    def get_editor_property(self, name):
        if name not in self._props:
            raise AttributeError("%s has no property %s" % (type(self).__name__, name))
        return self._props[name]

    def set_editor_property(self, name, value):
        self._props[name] = value

    def copy(self):
        return type(self)(**self._props)


class BodyInstance(_Struct):
    pass


class CameraFilmbackSettings(_Struct):
    pass


class CameraFocusSettings(_Struct):
    pass


class LayerBlendInput(_Struct):
    pass


class PostProcessSettings(_Struct):
    """`FPostProcessSettings`: every `override_*` flag is False until set."""

    def get_editor_property(self, name):
        if name.startswith("override_") and name not in self._props:
            return False
        return super().get_editor_property(name)


class MulticastDelegate:
    """A multicast delegate: Python callables bound with `add_callable`."""

    def __init__(self):
        self.callables = []

    def add_callable(self, fn):
        self.callables.append(fn)

    def remove_callable(self, fn):
        self.callables.remove(fn)

    def broadcast(self, *args):
        for fn in list(self.callables):
            fn(*args)


# --- Objects ------------------------------------------------------------------------------------

class Class:
    def __init__(self, path):
        self._path = path

    def get_path_name(self):
        return self._path

    def get_name(self):
        return self._path.rsplit(".", 1)[-1]


class Object:
    """An object with a path and editor properties."""

    CLASS = "/Script/CoreUObject.Object"

    def __init__(self, path, cls=None, **props):
        self._path = path
        self._class = Class(cls or self.CLASS)
        self._props = dict(props)

    def get_path_name(self):
        return self._path

    def get_name(self):
        return self._path.rsplit(".", 1)[-1].rsplit(":", 1)[-1]

    def get_class(self):
        return self._class

    def get_editor_property(self, name):
        if name not in self._props:
            raise AttributeError("%s has no property %s" % (self._path, name))
        return self._props[name]

    def set_editor_property(self, name, value):
        self._props[name] = value

    def rename(self, name=None, outer=None):
        head = self._path.rsplit(".", 1)[0]
        self._path = "%s.%s" % (head, name)
        CALLS.append(("rename", name))
        return True


class StaticMesh(Object):
    CLASS = "/Script/Engine.StaticMesh"


class Texture2D(Object):
    CLASS = "/Script/Engine.Texture2D"


class SoundWave(Object):
    CLASS = "/Script/Engine.SoundWave"


class Material(Object):
    CLASS = "/Script/Engine.Material"


class MaterialInstanceConstant(Object):
    CLASS = "/Script/Engine.MaterialInstanceConstant"


class PhysicalMaterial(Object):
    CLASS = "/Script/PhysicsCore.PhysicalMaterial"


class Blueprint(Object):
    CLASS = "/Script/Engine.Blueprint"


class World(Object):
    CLASS = "/Script/Engine.World"


class MaterialExpression(Object):
    """A material expression; `create_material_expression` makes one in a material."""


def __getattr__(name):
    """`unreal.MaterialExpression<Kind>` classes exist for every kind."""
    if name.startswith("MaterialExpression") and len(name) > len("MaterialExpression"):
        cls = type(name, (MaterialExpression,), {"CLASS": "/Script/Engine." + name})
        globals()[name] = cls
        return cls
    raise AttributeError("module 'unreal' has no attribute %r" % name)


class ActorComponent(Object):
    CLASS = "/Script/Engine.ActorComponent"

    def __init__(self, path, cls=None, attach_parent=None, **props):
        super().__init__(path, cls, **props)
        self._attach = attach_parent
        self.on_component_begin_overlap = MulticastDelegate()

    def get_attach_parent(self):
        return self._attach

    def _method(self, prop):
        if prop not in self._props:
            raise AttributeError("%s has no %s" % (self._path, prop))
        return self._props[prop]

    def get_collision_profile_name(self):
        return self._method("collision_profile_name")

    def is_simulating_physics(self):
        return self._method("simulate_physics")

    def get_materials(self):
        return self._method("override_materials")

    def get_collision_enabled(self):
        return self._method("collision_enabled")

    def set_collision_profile_name(self, name, update_overlaps=True):
        self._props["collision_profile_name"] = Name(name)

    def set_collision_enabled(self, value):
        self._props["collision_enabled"] = value

    def set_simulate_physics(self, simulate):
        self._props["simulate_physics"] = simulate

    def set_generate_overlap_events(self, generate):
        self._props["generate_overlap_events"] = generate

    def set_static_mesh(self, mesh):
        self._props["static_mesh"] = mesh
        return True

    def set_material(self, index, material):
        mats = list(self._props.get("override_materials", []))
        mats += [None] * (index + 1 - len(mats))
        mats[index] = material
        self._props["override_materials"] = mats

    def set_relative_transform(self, transform, sweep=False, teleport=False):
        self._props.update(relative_location=transform.translation,
                           relative_rotation=transform.rotation.rotator(), relative_scale3d=transform.scale3d)


def _scene_defaults():
    return {"relative_location": Vector(), "relative_rotation": Rotator(), "relative_scale3d": Vector(1, 1, 1)}


class SceneComponent(ActorComponent):
    CLASS = "/Script/Engine.SceneComponent"


class StaticMeshComponent(SceneComponent):
    CLASS = "/Script/Engine.StaticMeshComponent"
    DEFAULTS = {"body_instance": BodyInstance}


class InstancedStaticMeshComponent(StaticMeshComponent):
    CLASS = "/Script/Engine.InstancedStaticMeshComponent"

    fail_instance = None

    def add_instance(self, transform, world_space=False):
        self._props.setdefault("_instances", []).append(transform)
        return len(self._props["_instances"]) - 1

    def get_instance_count(self):
        return len(self._props.get("_instances", []))

    def get_instance_transform(self, index, world_space=False):
        """Unreal returns the out transform, or None when the index isn't an instance."""
        CALLS.append(("get_instance_transform", index, world_space))
        if index == self.fail_instance:
            raise RuntimeError("instance %d can't be read" % index)
        items = self._props.get("_instances", [])
        return items[index] if 0 <= index < len(items) else None


class HierarchicalInstancedStaticMeshComponent(InstancedStaticMeshComponent):
    CLASS = "/Script/Engine.HierarchicalInstancedStaticMeshComponent"


class BoxComponent(SceneComponent):
    CLASS = "/Script/Engine.BoxComponent"
    DEFAULTS = {"body_instance": BodyInstance}


class CameraComponent(SceneComponent):
    CLASS = "/Script/Engine.CameraComponent"
    DEFAULTS = {"post_process_settings": PostProcessSettings, "post_process_blend_weight": lambda: 1.0}


class CineCameraComponent(CameraComponent):
    CLASS = "/Script/CinematicCamera.CineCameraComponent"
    DEFAULTS = dict(CameraComponent.DEFAULTS, filmback=CameraFilmbackSettings,
                    focus_settings=CameraFocusSettings)


class PointLightComponent(SceneComponent):
    CLASS = "/Script/Engine.PointLightComponent"


class SpotLightComponent(PointLightComponent):
    CLASS = "/Script/Engine.SpotLightComponent"


class DirectionalLightComponent(SceneComponent):
    CLASS = "/Script/Engine.DirectionalLightComponent"


class RectLightComponent(SceneComponent):
    CLASS = "/Script/Engine.RectLightComponent"


class SkyLightComponent(SceneComponent):
    CLASS = "/Script/Engine.SkyLightComponent"


class AudioComponent(SceneComponent):
    CLASS = "/Script/Engine.AudioComponent"


class ExponentialHeightFogComponent(SceneComponent):
    CLASS = "/Script/Engine.ExponentialHeightFogComponent"


class PrimitiveComponent(SceneComponent):
    CLASS = "/Script/Engine.PrimitiveComponent"


class BrushComponent(PrimitiveComponent):
    CLASS = "/Script/Engine.BrushComponent"
    DEFAULTS = {"body_instance": BodyInstance}


class SoundCue(Object):
    CLASS = "/Script/Engine.SoundCue"


class Actor(Object):
    CLASS = "/Script/Engine.Actor"
    # The components a spawned actor of this class has: (name, class, attach parent name).
    COMPONENTS = ()

    def __init__(self, path, label, cls=None, transform=None, components=(), parent=None,
                 bounds=None, folder="", **props):
        props.setdefault("tags", [])
        props.setdefault("root_component", None)
        super().__init__(path, cls, **props)
        self._label = label
        self._transform = transform or Transform()
        self._components = list(components)
        self._parent = parent
        self._bounds = bounds or (Vector(), Vector())
        self._folder = folder

    def get_actor_label(self):
        return self._label

    def set_actor_label(self, label, mark_dirty=True):
        self._label = label

    def get_actor_transform(self):
        return self._transform

    def set_actor_transform(self, transform, sweep=False, teleport=False):
        self._transform = transform
        root = self._props.get("root_component")
        if root is not None:
            root.set_relative_transform(transform)

    def set_actor_relative_transform(self, transform, sweep=False, teleport=False):
        self.set_actor_transform(transform)

    def get_actor_location(self):
        return self._transform.translation

    def set_actor_location(self, location, sweep=False, teleport=False):
        self._transform = Transform(location, self._transform.rotation, self._transform.scale3d)
        CALLS.append(("set_actor_location", self._label, (location.x, location.y, location.z)))
        for hook in list(ON_MOVE):
            hook(self, location)

    def get_actor_scale3d(self):
        return self._transform.scale3d

    def set_actor_scale3d(self, scale):
        self._transform = Transform(self._transform.translation, self._transform.rotation, scale)

    def attach_to_actor(self, parent, socket_name, location_rule, rotation_rule, scale_rule, weld):
        self._parent = parent
        return True

    def get_attach_parent_actor(self):
        return self._parent

    def get_components_by_class(self, cls):
        return list(self._components)

    def get_actor_bounds(self, only_colliding_components, include_from_child_actors=False):
        if only_colliding_components:
            return self._props.get("_colliding_bounds", (Vector(), Vector()))
        return self._bounds

    def get_folder_path(self):
        return Name(self._folder)

    def set_folder_path(self, path):
        self._folder = str(path)

    def _add_component(self, name, cls, parent=None):
        props = _scene_defaults() if issubclass(cls, SceneComponent) else {}
        props.update({k: v() for k, v in getattr(cls, "DEFAULTS", {}).items()})
        comp = cls("%s.%s" % (self._path, name), attach_parent=parent, **props)
        self._components.append(comp)
        if parent is None and issubclass(cls, SceneComponent) and self._props.get("root_component") is None:
            self._props["root_component"] = comp
        return comp


def _native(name, module, components):
    cls = type(name, (Actor,), {"CLASS": "/Script/%s.%s" % (module, name), "COMPONENTS": components})
    globals()[name] = cls
    return cls


_native("StaticMeshActor", "Engine", (("StaticMeshComponent0", StaticMeshComponent, None),))
_native("DirectionalLight", "Engine", (("LightComponent0", DirectionalLightComponent, None),))
_native("PointLight", "Engine", (("LightComponent0", PointLightComponent, None),))
_native("SpotLight", "Engine", (("LightComponent0", SpotLightComponent, None),))
_native("RectLight", "Engine", (("LightComponent0", RectLightComponent, None),))
# Named unlike the layout's root, as a native actor may be: builders find roots as roots.
_native("SkyLight", "Engine", (("SkyLightComponent0", SkyLightComponent, None),))
_native("AmbientSound", "Engine", (("AudioComponent0", AudioComponent, None),))
_native("ExponentialHeightFog", "Engine", (("HeightFogComponent0", ExponentialHeightFogComponent, None),))
_native("PostProcessVolume", "Engine", (("BrushComponent0", BrushComponent, None),))
PostProcessVolume.PROPS = {"enabled": lambda: True, "unbound": lambda: False, "priority": lambda: 0.0,
                           "blend_radius": lambda: 100.0, "blend_weight": lambda: 1.0,
                           "settings": PostProcessSettings}
_native("CineCameraActor", "CinematicCamera", (("SceneComponent", SceneComponent, None),
                                               ("CameraComponent", CineCameraComponent, "SceneComponent")))


class BlueprintGeneratedClass(Class):
    """A Blueprint's class: spawning it makes an actor with no components here."""


# --- Editor API ---------------------------------------------------------------------------------

def load_asset(path):
    return _ASSETS.get(path)


class EditorAssetLibrary:
    @staticmethod
    def load_asset(path):
        return _ASSETS.get(path)

    @staticmethod
    def does_asset_exist(path):
        return path in _ASSETS

    @staticmethod
    def load_blueprint_class(path):
        bp = _ASSETS.get(path)
        if bp is None:
            return None
        return BlueprintGeneratedClass(bp.get_path_name() + "_C")

    @staticmethod
    def save_loaded_asset(asset, only_if_is_dirty=True):
        CALLS.append(("save_loaded_asset", asset.get_path_name()))
        return True

    @staticmethod
    def get_metadata_tag_values(obj):
        CALLS.append(("get_metadata_tag_values", obj.get_path_name()))
        return {Name(k): v for k, v in obj._props.get("_metadata", {}).items()}


class LevelEditorSubsystem:
    def load_level(self, path):
        _LOADED.append(path)
        CALLS.append(("load_level", path))
        _LEVEL[0] = "%s.%s" % (path, path.rsplit("/", 1)[-1])
        return True

    def new_level(self, path):
        CALLS.append(("new_level", path))
        _ACTORS.clear()
        _LEVEL[0] = "%s.%s" % (path, path.rsplit("/", 1)[-1])
        add_asset(World(_LEVEL[0]))
        return True

    def save_current_level(self):
        CALLS.append(("save_current_level",))
        return True

    def editor_request_begin_play(self):
        CALLS.append(("editor_request_begin_play",))
        _PIE["requested"] = True

    def editor_request_end_play(self):
        CALLS.append(("editor_request_end_play",))
        _PIE.update(requested=False, running=False)

    def is_in_play_in_editor(self):
        return _PIE["running"]


class UnrealEditorSubsystem:
    def get_game_world(self):
        return World(_LEVEL[0]) if _PIE["running"] else None

    def get_editor_world(self):
        return World(_LEVEL[0])


class EditorActorSubsystem:
    def get_all_level_actors(self):
        return list(_ACTORS)

    def spawn_actor_from_class(self, actor_class, location, rotation=None, transient=False):
        if isinstance(actor_class, BlueprintGeneratedClass):
            name, cls, path = actor_class.get_name(), Actor, actor_class.get_path_name()
        else:
            name, cls, path = actor_class.__name__, actor_class, actor_class.CLASS
        n = sum(1 for a in _ACTORS if a.get_name().startswith(name + "_"))
        actor = cls("%s:PersistentLevel.%s_%d" % (_LEVEL[0], name, n), "%s%d" % (name, n), path,
                    transform=Transform(location), **{k: v() for k, v in getattr(cls, "PROPS", {}).items()})
        for comp_name, comp_cls, parent in getattr(cls, "COMPONENTS", ()):
            parent_comp = next((c for c in actor._components if c.get_name() == parent), None)
            actor._add_component(comp_name, comp_cls, parent_comp)
        if cls.__name__ == "StaticMeshActor":
            actor._props["static_mesh_component"] = actor._props["root_component"]
        _ACTORS.append(actor)
        CALLS.append(("spawn_actor_from_class", path))
        CALLS.append(("spawned", actor))
        return actor

    def destroy_actor(self, actor):
        CALLS.append(("destroy_actor", actor.get_path_name()))
        _ACTORS.remove(actor)
        return True


def get_editor_subsystem(cls):
    return cls()


class GameplayStatics:
    @staticmethod
    def get_all_actors_of_class(world, actor_class):
        return [a for a in _ACTORS if isinstance(a, actor_class)]


class AddNewSubobjectParams(_Struct):
    def __init__(self, parent_handle=None, new_class=None, blueprint_context=None, **props):
        super().__init__(parent_handle=parent_handle, new_class=new_class, blueprint_context=blueprint_context,
                         **props)


class SubobjectDataHandle:
    def __init__(self, actor, component=None):
        self.actor, self.component = actor, component


class SubobjectDataSubsystem:
    """Adds components to placed actors (the editor's Details panel "Add")."""

    def k2_gather_subobject_data_for_instance(self, actor):
        return [SubobjectDataHandle(actor)] + [SubobjectDataHandle(actor, c) for c in actor._components]

    def add_new_subobject(self, params):
        parent = params.get_editor_property("parent_handle")
        cls = params.get_editor_property("new_class")
        n = len(parent.actor._components)
        comp = parent.actor._add_component("%s_%d" % (cls.__name__, n), cls, parent.component)
        CALLS.append(("add_new_subobject", cls.__name__))
        return SubobjectDataHandle(parent.actor, comp), Text("")

    def rename_subobject(self, handle, new_name):
        handle.component.rename(str(new_name))
        return True


class SubobjectData:
    def __init__(self, handle):
        self.handle = handle


class SubobjectDataBlueprintFunctionLibrary:
    @staticmethod
    def get_data(handle):
        return SubobjectData(handle)

    @staticmethod
    def get_object(data, even_if_pending_kill=False):
        return data.handle.component


def get_engine_subsystem(cls):
    return cls()


class SystemLibrary:
    @staticmethod
    def get_engine_version():
        return "5.4.4-0+UE5"

    @staticmethod
    def get_game_name():
        return "StubProject"

    @staticmethod
    def quit_editor():
        CALLS.append(("quit_editor",))


# --- Assets: import and creation -----------------------------------------------------------------

class AssetImportTask(Object):
    def __init__(self):
        super().__init__("/Script/UnrealEd.Default__AssetImportTask")


_IMPORTED = {".glb": StaticMesh, ".png": Texture2D, ".wav": SoundWave}


class AssetTools:
    def import_asset_tasks(self, tasks):
        for task in tasks:
            filename = task.get_editor_property("filename")
            CALLS.append(("import", filename))
            if not os.path.isfile(filename):
                continue
            name = task.get_editor_property("destination_name")
            folder = task.get_editor_property("destination_path")
            cls = _IMPORTED[os.path.splitext(filename)[1]]
            add_asset(cls("%s/%s.%s" % (folder, name, name)))

    def create_asset(self, asset_name, package_path, asset_class, factory):
        CALLS.append(("create_asset", package_path, asset_name))
        return add_asset(asset_class("%s/%s.%s" % (package_path, asset_name, asset_name)))


class AssetToolsHelpers:
    @staticmethod
    def get_asset_tools():
        return AssetTools()


class MaterialFactoryNew(Object):
    def __init__(self):
        super().__init__("/Script/UnrealEd.Default__MaterialFactoryNew")


class MaterialInstanceConstantFactoryNew(Object):
    def __init__(self):
        super().__init__("/Script/UnrealEd.Default__MaterialInstanceConstantFactoryNew")


class PhysicalMaterialFactoryNew(Object):
    def __init__(self):
        super().__init__("/Script/UnrealEd.Default__PhysicalMaterialFactoryNew")


def _write_placeholder(path, what):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(("stub %s\n" % what).encode())


class GLTFExportOptions(Object):
    def __init__(self):
        super().__init__("/Script/GLTFExporter.Default__GLTFExportOptions")


class GLTFExporter:
    @staticmethod
    def export_to_gltf(obj, file_path, options, selected_actors):
        CALLS.append(("export_to_gltf", obj.get_path_name(), file_path))
        _write_placeholder(file_path, obj.get_path_name())
        return True


class AssetExportTask(Object):
    def __init__(self):
        super().__init__("/Script/UnrealEd.Default__AssetExportTask")


class Exporter:
    @staticmethod
    def run_asset_export_task(task):
        obj = task.get_editor_property("object")
        filename = task.get_editor_property("filename")
        CALLS.append(("run_asset_export_task", obj.get_path_name(), filename))
        _write_placeholder(filename, obj.get_path_name())
        return True


class MaterialEditingLibrary:
    @staticmethod
    def create_material_expression(material, expression_class, node_pos_x=0, node_pos_y=0):
        exprs = material._props.setdefault("_expressions", [])
        name = expression_class.__name__
        n = sum(1 for e in exprs if e.get_class().get_name() == name)
        expr = expression_class("%s:%s_%d" % (material.get_path_name(), name, n))
        expr._material = material
        exprs.append(expr)
        return expr

    @staticmethod
    def connect_material_expressions(from_expression, from_output_name, to_expression, to_input_name):
        material = from_expression._material
        material._props.setdefault("_links", []).append(
            (from_expression.get_name(), from_output_name, to_expression.get_name(), to_input_name))
        return True

    @staticmethod
    def connect_material_property(from_expression, from_output_name, property_):
        material = from_expression._material
        material._props.setdefault("_root", {})[property_.name] = (from_expression.get_name(), from_output_name)
        return True

    @staticmethod
    def recompile_material(material):
        CALLS.append(("recompile_material", material.get_path_name()))

    @staticmethod
    def set_material_instance_parent(instance, parent):
        instance._props["parent"] = parent

    @staticmethod
    def _set(instance, kind, name, value):
        instance._props.setdefault("_" + kind, {})[str(name)] = value
        return True

    @staticmethod
    def set_material_instance_scalar_parameter_value(instance, name, value, association=None):
        return MaterialEditingLibrary._set(instance, "scalars", name, value)

    @staticmethod
    def set_material_instance_vector_parameter_value(instance, name, value, association=None):
        return MaterialEditingLibrary._set(instance, "vectors", name, value)

    @staticmethod
    def set_material_instance_texture_parameter_value(instance, name, value, association=None):
        return MaterialEditingLibrary._set(instance, "textures", name, value)

    @staticmethod
    def set_material_instance_static_switch_parameter_value(instance, name, value, association=None):
        return MaterialEditingLibrary._set(instance, "switches", name, value)

    @staticmethod
    def _params(material, kind):
        return [Name(n) for n in sorted(material._props.get("_" + kind, {}))]

    @staticmethod
    def get_scalar_parameter_names(material):
        return MaterialEditingLibrary._params(material, "scalars")

    @staticmethod
    def get_vector_parameter_names(material):
        return MaterialEditingLibrary._params(material, "vectors")

    @staticmethod
    def get_texture_parameter_names(material):
        return MaterialEditingLibrary._params(material, "textures")

    @staticmethod
    def get_static_switch_parameter_names(material):
        return MaterialEditingLibrary._params(material, "switches")

    @staticmethod
    def _defaults(material):
        """A material's own values; an instance's defaults are its parent's."""
        while "parent" in material._props:
            material = material._props["parent"]
        return material

    @staticmethod
    def get_material_default_scalar_parameter_value(material, name):
        return MaterialEditingLibrary._defaults(material)._props["_scalars"][str(name)]

    @staticmethod
    def get_material_default_vector_parameter_value(material, name):
        return MaterialEditingLibrary._defaults(material)._props["_vectors"][str(name)]

    @staticmethod
    def get_material_default_texture_parameter_value(material, name):
        return MaterialEditingLibrary._defaults(material)._props["_textures"][str(name)]

    @staticmethod
    def get_material_default_static_switch_parameter_value(material, name):
        return MaterialEditingLibrary._defaults(material)._props["_switches"][str(name)]

    @staticmethod
    def get_material_instance_scalar_parameter_value(instance, name):
        return instance._props["_scalars"][str(name)]

    @staticmethod
    def get_material_instance_vector_parameter_value(instance, name):
        return instance._props["_vectors"][str(name)]

    @staticmethod
    def get_material_instance_texture_parameter_value(instance, name):
        return instance._props["_textures"][str(name)]

    @staticmethod
    def get_material_instance_static_switch_parameter_value(instance, name):
        return instance._props["_switches"][str(name)]


class ConcordiaExportLibrary:
    """The plugin's C++ library; the stub answers from each object's `_dump` property."""

    @staticmethod
    def dump_blueprint(blueprint):
        CALLS.append(("dump_blueprint", blueprint.get_path_name()))
        return json.dumps(blueprint._props.get("_dump", {}))

    @staticmethod
    def dump_material_graph(material):
        CALLS.append(("dump_material_graph", material.get_path_name()))
        return json.dumps(material._props.get("_dump", {}))

    @staticmethod
    def dump_body_setup(mesh):
        CALLS.append(("dump_body_setup", mesh.get_path_name()))
        return json.dumps(mesh._props.get("_dump", {}))

    @staticmethod
    def export_landscape(landscape, directory):
        CALLS.append(("export_landscape", landscape.get_path_name(), directory))
        dump = landscape._props.get("_dump", {})
        files = [dump.get("heightmap")] + [l.get("weightmap") for l in dump.get("layers", [])]
        for name in filter(None, files):
            _write_placeholder(os.path.join(directory, name), name)
        return json.dumps(dump)
