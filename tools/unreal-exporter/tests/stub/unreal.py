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


def reset():
    """Empties the world and the call log."""
    CALLS.clear()
    _ASSETS.clear()
    _ACTORS.clear()
    _LOADED.clear()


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


class Quat(StructBase):
    def __init__(self, x=0.0, y=0.0, z=0.0, w=1.0):
        self.x, self.y, self.z, self.w = float(x), float(y), float(z), float(w)


class Rotator(StructBase):
    """Unreal's Python constructor order is (roll, pitch, yaw)."""

    def __init__(self, roll=0.0, pitch=0.0, yaw=0.0, quat=None):
        self.roll, self.pitch, self.yaw = float(roll), float(pitch), float(yaw)
        self._quat = quat or Quat()

    def quaternion(self):
        return self._quat


class Transform(StructBase):
    def __init__(self, location=None, rotation=None, scale=None):
        self.translation = location or Vector()
        self.rotation = rotation or Quat()
        self.scale3d = scale or Vector(1, 1, 1)


class LinearColor(StructBase):
    def __init__(self, r=0.0, g=0.0, b=0.0, a=1.0):
        self.r, self.g, self.b, self.a = float(r), float(g), float(b), float(a)


class Color(StructBase):
    def __init__(self, r=0, g=0, b=0, a=255):
        self.r, self.g, self.b, self.a = int(r), int(g), int(b), int(a)


class Name(str):
    pass


class EnumBase:
    def __init__(self, name):
        self.name = name

    def __str__(self):
        return "<%s.%s: 0>" % (type(self).__name__, self.name)


class LightUnits(EnumBase):
    pass


class GLTFMaterialBakeMode(EnumBase):
    pass


GLTFMaterialBakeMode.USE_MESH_DATA = GLTFMaterialBakeMode("USE_MESH_DATA")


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


class ActorComponent(Object):
    CLASS = "/Script/Engine.ActorComponent"

    def __init__(self, path, cls=None, attach_parent=None, **props):
        super().__init__(path, cls, **props)
        self._attach = attach_parent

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


class SceneComponent(ActorComponent):
    CLASS = "/Script/Engine.SceneComponent"


class CameraComponent(SceneComponent):
    CLASS = "/Script/Engine.CameraComponent"


class CineCameraComponent(CameraComponent):
    CLASS = "/Script/CinematicCamera.CineCameraComponent"


class PointLightComponent(SceneComponent):
    CLASS = "/Script/Engine.PointLightComponent"


class SoundCue(Object):
    CLASS = "/Script/Engine.SoundCue"


class Actor(Object):
    CLASS = "/Script/Engine.Actor"

    def __init__(self, path, label, cls=None, transform=None, components=(), parent=None,
                 bounds=None, folder="", **props):
        props.setdefault("tags", [])
        super().__init__(path, cls, **props)
        self._label = label
        self._transform = transform or Transform()
        self._components = list(components)
        self._parent = parent
        self._bounds = bounds or (Vector(), Vector())
        self._folder = folder

    def get_actor_label(self):
        return self._label

    def get_actor_transform(self):
        return self._transform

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


# --- Editor API ---------------------------------------------------------------------------------

def load_asset(path):
    return _ASSETS.get(path)


class EditorAssetLibrary:
    @staticmethod
    def load_asset(path):
        return _ASSETS.get(path)

    @staticmethod
    def get_metadata_tag_values(obj):
        CALLS.append(("get_metadata_tag_values", obj.get_path_name()))
        return {Name(k): v for k, v in obj._props.get("_metadata", {}).items()}


class LevelEditorSubsystem:
    def load_level(self, path):
        _LOADED.append(path)
        CALLS.append(("load_level", path))
        return True


class EditorActorSubsystem:
    def get_all_level_actors(self):
        return list(_ACTORS)


def get_editor_subsystem(cls):
    return cls()


class SystemLibrary:
    @staticmethod
    def get_engine_version():
        return "5.4.4-0+UE5"

    @staticmethod
    def get_game_name():
        return "StubProject"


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
