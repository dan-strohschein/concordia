"""Unreal object paths: where an asset goes in a bundle, and which content is never exported.

`/Engine` and `/Script` content is never written to a bundle; references to it become
`engine_ref:<object path>`. Project content (`/Game`) is written under its kind's folder with
the `/Game` mount dropped; plugin content (other mounts) only when asked, under `@<Mount>/`."""

import re

ENGINE_MOUNTS = ("Engine", "Script")
PROJECT_MOUNT = "Game"
ENGINE_REF = "engine_ref:"

# kind -> (folder, suffix). The Rust importer reads this layout; a change needs a new bundle
# version (manifest.BUNDLE_VERSION).
KINDS = {
    "level": ("levels", ".level.json"),
    "static_mesh": ("meshes", ".glb"),
    "skeletal_mesh": ("meshes", ".glb"),
    "mesh_info": ("meshes", ".mesh.json"),
    "animation": ("animations", ".glb"),
    "texture": ("textures", ".png"),
    "texture_info": ("textures", ".texture.json"),
    "sound": ("sounds", ".wav"),
    "material": ("materials", ".json"),
    "material_instance": ("materials", ".json"),
    "physical_material": ("physics", ".json"),
    "blueprint": ("blueprints", ".json"),
}

# Unreal class name -> kind, for the assets a level references.
KIND_OF_CLASS = {
    "StaticMesh": "static_mesh",
    "SkeletalMesh": "skeletal_mesh",
    "AnimSequence": "animation",
    "Texture2D": "texture",
    "SoundWave": "sound",
    "Material": "material",
    "MaterialInstanceConstant": "material_instance",
    "PhysicalMaterial": "physical_material",
    "Blueprint": "blueprint",
}

_EXPORT_TEXT = re.compile(r"^[A-Za-z0-9_]+'(.*)'$")
_SEGMENT = re.compile(r"^[A-Za-z0-9_\-]+$")


def split_object_path(text):
    """(`mount`, folder segments, asset name, object name) of `/Mount/A/B.Object`; also takes
    `Class'/Mount/A/B.Object'` and a bare package path."""
    if not isinstance(text, str):
        raise ValueError("an object path must be text, not %r" % (text,))
    quoted = _EXPORT_TEXT.match(text)
    path = quoted.group(1) if quoted else text
    if not path.startswith("/") or "'" in path:
        raise ValueError("%r is not an object path (/Mount/Folder/Asset.Object)" % text)
    package, _, obj = path.partition(".")
    if "." in obj or ":" in package:
        raise ValueError("%r has more than one object name" % text)
    segments = package[1:].split("/")
    if len(segments) < 2 or not all(_SEGMENT.match(s) for s in segments):
        raise ValueError("%r is not a valid package path" % text)
    name = segments[-1]
    if obj and not _SEGMENT.match(obj.split(":")[0]):
        raise ValueError("%r has an invalid object name" % text)
    return segments[0], segments[1:-1], name, obj or name


def object_path(text):
    """The full `/Mount/A/B.Object` form of any accepted path."""
    mount, folders, name, obj = split_object_path(text)
    return "/" + "/".join([mount] + folders + [name]) + "." + obj


def origin(text):
    """`engine`, `project` or `plugin`: where content at `text` comes from."""
    mount = split_object_path(text)[0]
    if mount in ENGINE_MOUNTS:
        return "engine"
    return "project" if mount == PROJECT_MOUNT else "plugin"


def mount(text):
    """The mount point (`Game`, `Engine`, a plugin's name)."""
    return split_object_path(text)[0]


def engine_ref(text):
    """`engine_ref:<object path>` for engine content; refuses anything else."""
    if origin(text) != "engine":
        raise ValueError("%r is not engine content" % text)
    return ENGINE_REF + object_path(text)


def bundle_path(text, kind):
    """Where the asset at `text` goes in a bundle, `/`-separated; refuses engine content."""
    if kind not in KINDS:
        raise ValueError("unknown asset kind %r (known: %s)" % (kind, ", ".join(sorted(KINDS))))
    where = origin(text)
    if where == "engine":
        raise ValueError("%r is engine content and is never exported" % text)
    mount_name, folders, name, _ = split_object_path(text)
    folder, suffix = KINDS[kind]
    parts = [folder] + ([] if where == "project" else ["@" + mount_name]) + folders
    return "/".join(parts + [name + suffix])


def landscape_path(level_name, actor_name, suffix):
    """`landscapes/<Level>/<Actor>.<suffix>`, for a landscape's height and weight maps."""
    for part in (level_name, actor_name):
        if not isinstance(part, str) or not _SEGMENT.match(part):
            raise ValueError("%r is not a valid name for a landscape file" % (part,))
    if not isinstance(suffix, str) or not re.match(r"^[A-Za-z0-9_.\-]+$", suffix):
        raise ValueError("%r is not a valid file suffix" % (suffix,))
    return "landscapes/%s/%s.%s" % (level_name, actor_name, suffix)


def blueprint_of_class(class_path):
    """The Blueprint asset that generated `class_path` (`/Game/BP.BP_C` -> `/Game/BP.BP`), if any."""
    mount_name, folders, name, obj = split_object_path(class_path)
    if mount_name in ENGINE_MOUNTS or obj != name + "_C":
        return None
    return "/" + "/".join([mount_name] + folders + [name]) + "." + name


def is_safe_relative(path):
    """Whether `path` is a `/`-separated path inside the bundle."""
    if not isinstance(path, str) or not path or path.startswith("/") or "\\" in path:
        return False
    return all(part not in ("", ".", "..") for part in path.split("/"))
