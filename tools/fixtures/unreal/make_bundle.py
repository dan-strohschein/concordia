"""Writes tests/fixtures/unreal/sample.ixbundle, the synthetic Unreal bundle (M5 5.10, D11).

    python3 -I tools/fixtures/unreal/make_bundle.py [<bundle dir>]

`just unreal-bundle` runs it and records the bundle in tests/fixtures/fixtures.lock.ron. CI has no
Unreal editor, so this writes what the exporter plugin would write for a small courtyard, with
the plugin's own writer (`concordia_exporter`: canonical JSON, paths, level documents, materials,
oracle and manifest) and its property tables, so the format can't drift. Binary assets come from
concordia-gen through the `unreal_bundle_build assets` tool. Coordinates are Unreal's: cm, Z up,
left-handed. Everything is deterministic: rerunning gives the same bytes. Our own work, MIT.
"""
import json
import math
import os
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, os.path.join(ROOT, "tools", "unreal-exporter", "ConcordiaExporter", "Content", "Python"))

from concordia_exporter import level, materials, oracle, paths, tables  # noqa: E402
from concordia_exporter.bundle import BundleWriter  # noqa: E402
from concordia_exporter.level import ActorRecord, ComponentRecord, LevelRecord, Trs  # noqa: E402

BUNDLE = os.path.join(ROOT, "tests", "fixtures", "unreal", "sample.ixbundle")
PROJECT = "ConcordiaUnrealSample"
ENGINE_VERSION = "5.4"
SOURCE = "synthetic"
LEVEL = "/Game/Courtyard.Courtyard"
LEVEL_NAME = "Courtyard"

MESHES = {n: "/Game/Meshes/%s.%s" % (n, n) for n in
          ("SM_Ground", "SM_Crate", "SM_Door", "SM_Pillar", "SM_Orb")}
TEXTURES = {n: "/Game/Textures/%s.%s" % (n, n) for n in ("T_Crate_D", "T_Crate_N", "T_Ground_D", "T_Dirt_D")}
MATS = {n: "/Game/Materials/%s.%s" % (n, n) for n in
        ("M_Master", "MI_Crate", "MI_Door", "M_Ground", "M_Noise", "M_Landscape")}
SOUND = "/Game/Audio/S_Chime.S_Chime"
PM_WOOD = "/Game/Physics/PM_Wood.PM_Wood"
BP_DOOR = "/Game/BP_Door.BP_Door"
CUBE = "/Engine/BasicShapes/Cube.Cube"
BASIC_MATERIAL = "/Engine/BasicShapes/BasicShapeMaterial.BasicShapeMaterial"
DEFAULT_TEXTURE = "/Engine/EngineResources/DefaultTexture.DefaultTexture"
DEFAULT_NORMAL = "/Engine/EngineMaterials/DefaultNormal.DefaultNormal"
CUBE_HALF = 50.0  # the engine's BasicShapes cube is 100 cm

ENGINE_REFS = set()
# Metadata tags (M5 5.13): synthetic values on our own pillar, so the licence report's tag
# evidence has a case. No Fab or Epic content: the names and values are made up here.
ASSET_TAGS = [{"object_path": MESHES["SM_Pillar"],
               "tags": {"SourceListing": "Fab synthetic-listing-0001", "Author": "The Concordia authors"}}]


def ref(path):
    """A reference as the exporter writes it: `engine_ref:` for engine content."""
    if paths.origin(path) == "engine":
        ENGINE_REFS.add(path)
        return paths.engine_ref(path)
    return paths.object_path(path)


# --- Maths (Unreal space; quaternions [x, y, z, w]) ----------------------------------------------

def quat(axis, degrees):
    """The rotation of `degrees` about the unit `axis`."""
    half = math.radians(degrees) / 2
    s = math.sin(half)
    return (axis[0] * s, axis[1] * s, axis[2] * s, math.cos(half))


def qmul(a, b):
    """`a` after `b`."""
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz)


def rotate(q, v):
    """`v` rotated by `q`."""
    x, y, z, w = q
    p = qmul(qmul(q, (v[0], v[1], v[2], 0.0)), (-x, -y, -z, w))
    return p[:3]


def apply(trs, p):
    """`p` through `trs`: scale, then rotation, then translation."""
    scaled = tuple(p[i] * trs.scale[i] for i in range(3))
    r = rotate(trs.rotation, scaled)
    return tuple(r[i] + trs.translation[i] for i in range(3))


def compose(parent, child):
    """`child` (relative to `parent`) in `parent`'s space; `parent`'s scale must be uniform."""
    if len(set(parent.scale)) != 1:
        raise ValueError("compose needs a uniform parent scale, not %r" % (parent.scale,))
    return Trs(apply(parent, child.translation), qmul(parent.rotation, child.rotation),
               tuple(parent.scale[0] * v for v in child.scale))


IDENTITY_Q = (0.0, 0.0, 0.0, 1.0)
DOWN = quat((0.0, 1.0, 0.0), 90.0)  # +X (lights' forward) onto -Z


def trs(x=0.0, y=0.0, z=0.0, q=IDENTITY_Q, s=(1.0, 1.0, 1.0)):
    return Trs((float(x), float(y), float(z)), tuple(q), tuple(float(v) for v in s))


def corners(lo, hi):
    return [(a, b, c) for a in (lo[0], hi[0]) for b in (lo[1], hi[1]) for c in (lo[2], hi[2])]


def world_box(points):
    lo = [min(p[i] for p in points) for i in range(3)]
    hi = [max(p[i] for p in points) for i in range(3)]
    return lo, hi


# --- GLB bounds ----------------------------------------------------------------------------------

def glb_bounds(data):
    """The Unreal-space (cm) box of a GLB's POSITION accessors (glTF: 0.01 * (-Y, Z, X))."""
    magic, _, _ = struct.unpack_from("<4sII", data, 0)
    length, kind = struct.unpack_from("<I4s", data, 12)
    if magic != b"glTF" or kind != b"JSON":
        raise ValueError("not a GLB")
    gltf = json.loads(data[20:20 + length])
    points = []
    for mesh in gltf["meshes"]:
        for prim in mesh["primitives"]:
            acc = gltf["accessors"][prim["attributes"]["POSITION"]]
            points += corners(acc["min"], acc["max"])
    ue = [(100.0 * z, -100.0 * x, 100.0 * y) for x, y, z in points]
    return world_box(ue)


# --- Components ----------------------------------------------------------------------------------

SCENE_DEFAULTS = {"mobility": "STATIC", "visible": True, "hidden_in_game": False}
PRIMITIVE_DEFAULTS = dict(
    SCENE_DEFAULTS, cast_shadow=True, collision_profile_name="BlockAll",
    collision_enabled="QUERY_AND_PHYSICS", simulate_physics=False,
    body_instance_phys_material_override=None, body_instance_override_mass=False,
    body_instance_mass_in_kg_override=100.0, body_instance_linear_damping=0.01,
    body_instance_angular_damping=0.0, body_instance_enable_gravity=True)
LIGHT_DEFAULTS = dict(SCENE_DEFAULTS, mobility="MOVABLE", cast_shadows=True, use_temperature=False,
                      temperature=6500.0, indirect_lighting_intensity=1.0, affects_world=True)
POINT_DEFAULTS = dict(LIGHT_DEFAULTS, source_radius=0.0, soft_source_radius=0.0, source_length=0.0,
                      use_inverse_squared_falloff=True, light_falloff_exponent=8.0)
CAMERA_DEFAULTS = dict(SCENE_DEFAULTS, mobility="MOVABLE", field_of_view=90.0, aspect_ratio=1.777778,
                       constrain_aspect_ratio=False, projection_mode="PERSPECTIVE", ortho_width=512.0)


def props(cls, base, **values):
    """Properties of a `cls` component, checked against the exporter's table for `cls`."""
    out = dict(base, **values)
    want = set(tables.json_keys(tables.PROPERTIES[cls]))
    if set(out) != want:
        raise ValueError("%s: properties %s differ from the exporter's table: missing %s, extra %s"
                         % (cls, sorted(out), sorted(want - set(out)), sorted(set(out) - want)))
    return out


def component(name, cls, relative, properties, parent=None, module="Engine"):
    return ComponentRecord(name=name, class_path="/Script/%s.%s" % (module, cls),
                           attach_parent=parent, relative=relative, properties=properties)


def mesh_props(mesh, material, **extra):
    material = ref(material)
    return props("StaticMeshComponent", PRIMITIVE_DEFAULTS, static_mesh=ref(mesh),
                 override_materials=[material], materials=[material], **extra)


# --- The level -----------------------------------------------------------------------------------

def actor_path(name):
    return "%s:PersistentLevel.%s" % (LEVEL, name)


def actor(name, cls, transform, components, label=None, module="Engine", **kw):
    return ActorRecord(path=actor_path(name), label=label or name,
                       class_path=cls if cls.startswith("/") else "/Script/%s.%s" % (module, cls),
                       parent=None, transform=transform, tags=kw.pop("tags", []),
                       components=sorted(components, key=lambda c: c.name), **kw)


def mesh_actor(name, mesh, material, transform, parent=None, **extra):
    comp = component("StaticMeshComponent0", "StaticMeshComponent", transform,
                     mesh_props(mesh, material, **extra))
    record = actor(name, "StaticMeshActor", transform, [comp])
    record.parent = actor_path(parent) if parent else None
    return record


def light_actor(name, cls, component_cls, transform, properties):
    return actor(name, cls, transform, [component("LightComponent0", component_cls, transform, properties)])


def actors(landscape):
    yaw30 = quat((0.0, 0.0, 1.0), 30.0)
    wood = dict(mobility="MOVABLE", simulate_physics=True, body_instance_phys_material_override=ref(PM_WOOD),
                body_instance_override_mass=True, body_instance_mass_in_kg_override=20.0)
    out = [
        mesh_actor("Ground", MESHES["SM_Ground"], MATS["M_Ground"], trs(z=-25),
                   collision_profile_name="BlockAll"),
        mesh_actor("Crate_1", MESHES["SM_Crate"], MATS["MI_Crate"], trs(300, -200, 50)),
        mesh_actor("Crate_2", MESHES["SM_Crate"], MATS["MI_Crate"], trs(450, -150, 50, yaw30)),
        # Attached: its transform is relative to Crate_2 (a small crate on top, turned 30 degrees more).
        mesh_actor("Crate_3", MESHES["SM_Crate"], MATS["MI_Crate"], trs(0, 0, 75, yaw30, (0.5, 0.5, 0.5)),
                   parent="Crate_2"),
        mesh_actor("Pillar_1", MESHES["SM_Pillar"], MATS["MI_Door"], trs(-600, 600, 150)),
        mesh_actor("Orb_1", MESHES["SM_Orb"], MATS["M_Noise"], trs(-500, -500, 100)),
        mesh_actor("Marker_1", CUBE, BASIC_MATERIAL, trs(600, 600, 50, s=(0.5, 0.5, 0.5))),
    ]
    out += [mesh_actor("Stack_%d" % i, MESHES["SM_Crate"], MATS["MI_Crate"], trs(-300, 300, 50 + 100 * (i - 1)),
                       **wood) for i in (1, 2, 3)]
    out += [door_actor(), camera_actor(), sound_actor(), fog_actor(), landscape]
    out += lights()
    return out


def door_actor():
    at = trs(0, 800, 0)
    root = component("DefaultSceneRoot", "SceneComponent", at, props("SceneComponent", SCENE_DEFAULTS))
    leaf = component("DoorMesh", "StaticMeshComponent", trs(0, 100, 130),
                     mesh_props(MESHES["SM_Door"], MATS["MI_Door"], mobility="MOVABLE"),
                     parent="DefaultSceneRoot")
    trigger = component("Trigger", "BoxComponent", trs(0, 100, 100),
                        props("BoxComponent", PRIMITIVE_DEFAULTS, collision_profile_name="Trigger",
                              collision_enabled="QUERY_ONLY", cast_shadow=False,
                              box_extent=[150.0, 150.0, 100.0]),
                        parent="DefaultSceneRoot")
    return actor("BP_Door_C_1", "/Game/BP_Door.BP_Door_C", at, [root, leaf, trigger], label="Door",
                 tags=["door"], blueprint=ref(BP_DOOR))


def camera_actor():
    at = trs(-800, 0, 250, quat((0.0, 1.0, 0.0), 10.0))
    root = component("SceneComponent", "SceneComponent", at, props("SceneComponent", SCENE_DEFAULTS))
    cam = component("CameraComponent", "CineCameraComponent", trs(),
                    props("CineCameraComponent", CAMERA_DEFAULTS, field_of_view=37.84,
                          filmback_sensor_width=23.76, filmback_sensor_height=13.365,
                          current_focal_length=35.0, current_aperture=2.8,
                          focus_settings_manual_focus_distance=800.0),
                    parent="SceneComponent", module="CinematicCamera")
    return actor("CineCameraActor_1", "CineCameraActor", at, [root, cam], module="CinematicCamera")


def sound_actor():
    at = trs(0, 0, 100)
    audio = component("AudioComponent0", "AudioComponent", at,
                      props("AudioComponent", SCENE_DEFAULTS, sound=ref(SOUND), volume_multiplier=0.8,
                            pitch_multiplier=1.0, auto_activate=True, override_attenuation=False,
                            attenuation_settings=None))
    return actor("AmbientSound_1", "AmbientSound", at, [audio])


def fog_actor():
    at = trs(0, 0, 200)
    fog = component("HeightFogComponent0", "ExponentialHeightFogComponent", at,
                    props("ExponentialHeightFogComponent", SCENE_DEFAULTS, fog_density=0.02,
                          fog_height_falloff=0.2, fog_inscattering_luminance=[0.447, 0.638, 1.0, 1.0],
                          fog_max_opacity=1.0, start_distance=0.0, enable_volumetric_fog=False))
    return actor("ExponentialHeightFog_1", "ExponentialHeightFog", at, [fog])


def lights():
    sun_q = qmul(quat((0.0, 0.0, 1.0), 30.0), quat((0.0, 1.0, 0.0), 50.0))
    return [
        light_actor("DirectionalLight_1", "DirectionalLight", "DirectionalLightComponent", trs(0, 0, 1000, sun_q),
                    props("DirectionalLightComponent", LIGHT_DEFAULTS, intensity=10.0,
                          light_color=[255, 244, 214, 255], atmosphere_sun_light=True)),
        light_actor("PointLight_1", "PointLight", "PointLightComponent", trs(0, 0, 300),
                    props("PointLightComponent", POINT_DEFAULTS, intensity=8.0, light_color=[255, 200, 150, 255],
                          intensity_units="CANDELAS", attenuation_radius=1000.0)),
        light_actor("SpotLight_1", "SpotLight", "SpotLightComponent", trs(-200, 200, 400, DOWN),
                    props("SpotLightComponent", POINT_DEFAULTS, intensity=1200.0, light_color=[255, 255, 255, 255],
                          intensity_units="LUMENS", attenuation_radius=1500.0, inner_cone_angle=20.0,
                          outer_cone_angle=40.0)),
        light_actor("RectLight_1", "RectLight", "RectLightComponent", trs(200, 600, 300, DOWN),
                    props("RectLightComponent", LIGHT_DEFAULTS, intensity=15.0, light_color=[200, 220, 255, 255],
                          intensity_units="UNITLESS", attenuation_radius=1000.0, source_width=100.0,
                          source_height=50.0, barn_door_angle=88.0, barn_door_length=20.0)),
        light_actor("SkyLight_1", "SkyLight", "SkyLightComponent", trs(0, 0, 500),
                    props("SkyLightComponent", LIGHT_DEFAULTS, mobility="STATIONARY", intensity=1.0,
                          light_color=[255, 255, 255, 255], source_type="SLS_CAPTURED_SCENE",
                          cubemap=None, real_time_capture=False)),
    ]


# --- The landscape (64 × 64 quads, two paint layers) -----------------------------------------------

QUADS = 64
LAND_AT = trs(2500, -3200, 0, s=(100.0, 100.0, 100.0))
HEIGHT_ZERO, HEIGHT_PER_UNIT = 32768, 128  # z (cm) = (h - 32768) / 128 * scale z


def heights():
    n = QUADS + 1
    return [[HEIGHT_ZERO + round(256 * math.sin(2 * math.pi * i / QUADS) * math.cos(2 * math.pi * j / QUADS))
             for i in range(n)] for j in range(n)]


def grass_weights():
    n = QUADS + 1
    return [[round(255 * (0.5 + 0.5 * math.cos(2 * math.pi * (i + j) / QUADS))) for i in range(n)]
            for j in range(n)]


def write_landscape(writer):
    name, source = "Landscape_1", actor_path("Landscape_1")
    h, g = heights(), grass_weights()
    files = {}
    height = struct.pack("<%dH" % (len(h) ** 2), *[v for row in h for v in row])
    files["heightmap"] = writer.write_bytes(paths.landscape_path(LEVEL_NAME, name, "height.r16"),
                                            height, "landscape", source)
    layers = []
    for layer, rows in (("Grass", g), ("Dirt", [[255 - v for v in row] for row in g])):
        rel = writer.write_bytes(paths.landscape_path(LEVEL_NAME, name, "%s.weight.r8" % layer),
                                 bytes(v for row in rows for v in row), "landscape", source)
        layers.append({"name": layer, "weightmap": rel, "format": "r8"})
        files["weightmap:" + layer] = rel
    dump = {"resolution": [QUADS + 1, QUADS + 1], "quads": [QUADS, QUADS], "heightmap": files["heightmap"],
            "height_format": "r16le", "height_zero": HEIGHT_ZERO, "height_per_unit": HEIGHT_PER_UNIT,
            "layers": layers, "material": ref(MATS["M_Landscape"]), "references": [ref(MATS["M_Landscape"])]}
    record = actor(name, "Landscape", LAND_AT, [], module="Landscape", extra={"landscape": dump})
    assets = [{"id": "%s%s:%s" % (level.ID_PREFIX, source, role), "path": rel, "kind": "Other"}
              for role, rel in files.items()]
    zs = [(v - HEIGHT_ZERO) / HEIGHT_PER_UNIT * LAND_AT.scale[2] for row in h for v in row]
    lo = (LAND_AT.translation[0], LAND_AT.translation[1], min(zs))
    hi = (LAND_AT.translation[0] + QUADS * LAND_AT.scale[0], LAND_AT.translation[1] + QUADS * LAND_AT.scale[1],
          max(zs))
    return record, assets, (lo, hi)


# --- Oracle --------------------------------------------------------------------------------------

def bounds(records, mesh_boxes, landscape_box):
    """World bounds of every actor with a primitive component, as the editor reports them."""
    by_path = {r.path: r for r in records}
    out = []
    for record in records:
        world = world_trs(record, by_path)
        points = []
        for comp in record.components:
            local = _local_box(comp, mesh_boxes)
            if local is None:
                continue
            for p in corners(*local):
                if comp.attach_parent is not None:
                    p = apply(comp.relative, p)
                points.append(apply(world, p))
        if record.extra.get("landscape"):
            points += corners(*landscape_box)
        if points:
            lo, hi = world_box(points)
            out.append(oracle.actor_entry(record.path, record.label,
                                          [(a + b) / 2 for a, b in zip(lo, hi)],
                                          [(b - a) / 2 for a, b in zip(lo, hi)], world))
    return out


def world_trs(record, by_path):
    """An actor's world transform: its own, composed with its attach parents'."""
    if record.parent is None:
        return record.transform
    return compose(world_trs(by_path[record.parent], by_path), record.transform)


def _local_box(comp, mesh_boxes):
    p = comp.properties
    if "static_mesh" in p:
        mesh = p["static_mesh"]
        if mesh == paths.engine_ref(CUBE):
            return (-CUBE_HALF,) * 3, (CUBE_HALF,) * 3
        return mesh_boxes[mesh]
    if "box_extent" in p:
        e = p["box_extent"]
        return tuple(-v for v in e), tuple(e)
    return None


# --- Assets: meshes, textures, materials, Blueprint ----------------------------------------------

def body_setup(trace="CTF_USE_DEFAULT", boxes=(), spheres=(), sphyls=()):
    return {"collision_trace_flag": trace, "boxes": list(boxes), "spheres": list(spheres),
            "sphyls": list(sphyls), "convex": [], "phys_material": None}


BODY_SETUPS = {
    "SM_Ground": body_setup("CTF_USE_COMPLEX_AS_SIMPLE"),
    "SM_Crate": body_setup(boxes=[{"center": [0.0, 0.0, 0.0], "rotation": list(IDENTITY_Q),
                                   "x": 100.0, "y": 100.0, "z": 100.0}]),
    "SM_Door": body_setup(boxes=[{"center": [0.0, 0.0, 0.0], "rotation": list(IDENTITY_Q),
                                  "x": 20.0, "y": 200.0, "z": 260.0}]),
    "SM_Pillar": body_setup(sphyls=[{"center": [0.0, 0.0, 0.0], "rotation": list(IDENTITY_Q),
                                     "radius": 30.0, "length": 240.0}]),
    "SM_Orb": body_setup(spheres=[{"center": [0.0, 0.0, 0.0], "radius": 50.0}]),
}

TEXTURE_SETTINGS = {
    "T_Crate_D": (True, "TC_DEFAULT", "TEXTUREGROUP_WORLD"),
    "T_Crate_N": (False, "TC_NORMALMAP", "TEXTUREGROUP_WORLD_NORMAL_MAP"),
    "T_Ground_D": (True, "TC_DEFAULT", "TEXTUREGROUP_WORLD"),
    "T_Dirt_D": (True, "TC_DEFAULT", "TEXTUREGROUP_WORLD"),
}


def write_meshes(writer, files):
    boxes, assets = {}, []
    for name, path in sorted(MESHES.items()):
        data = files[name + ".glb"]
        rel = writer.write_bytes(paths.bundle_path(path, "static_mesh"), data, "static_mesh", path)
        boxes[path] = glb_bounds(data)
        doc = {"kind": "mesh_info", "object_path": path, "glb": rel, "references": [],
               "body_setup": BODY_SETUPS[name]}
        writer.write_json(paths.bundle_path(path, "mesh_info"), doc, "mesh_info", path)
        assets.append({"id": level.ID_PREFIX + path, "path": rel, "kind": "Model"})
    return boxes, assets


def write_textures(writer, files):
    assets = []
    for name, path in sorted(TEXTURES.items()):
        rel = writer.write_bytes(paths.bundle_path(path, "texture"), files[name + ".png"], "texture", path)
        srgb, compression, group = TEXTURE_SETTINGS[name]
        properties = {"srgb": srgb, "compression_settings": compression, "lod_group": group,
                      "address_x": "TA_WRAP", "address_y": "TA_WRAP", "filter": "TF_DEFAULT"}
        if set(properties) != set(tables.json_keys(tables.TEXTURE_PROPS)):
            raise ValueError("texture properties differ from the exporter's table")
        doc = {"kind": "texture_info", "object_path": path, "image": rel, "properties": properties}
        writer.write_json(paths.bundle_path(path, "texture_info"), doc, "texture_info", path)
        assets.append({"id": level.ID_PREFIX + path, "path": rel, "kind": "Image"})
    rel = writer.write_bytes(paths.bundle_path(SOUND, "sound"), files["S_Chime.wav"], "sound", SOUND)
    assets.append({"id": level.ID_PREFIX + SOUND, "path": rel, "kind": "Audio"})
    return assets


def write_physical_material(writer):
    properties = {"friction": 0.6, "static_friction": 0.0, "restitution": 0.2, "density": 0.6,
                  "friction_combine_mode": "AVERAGE", "restitution_combine_mode": "AVERAGE",
                  "override_friction_combine_mode": False, "override_restitution_combine_mode": False}
    if set(properties) != set(tables.json_keys(tables.PHYSICAL_PROPS)):
        raise ValueError("physical material properties differ from the exporter's table")
    doc = {"kind": "physical_material", "object_path": PM_WOOD, "properties": properties}
    writer.write_json(paths.bundle_path(PM_WOOD, "physical_material"), doc, "physical_material", PM_WOOD)


class Graph:
    """A material graph as the C++ module dumps it: expressions by id, links to outputs by index."""

    def __init__(self):
        self.expressions, self.root, self._count = [], {}, {}

    def add(self, cls, outputs=("Output",), **properties):
        n = self._count.get(cls, 0)
        self._count[cls] = n + 1
        ident = "MaterialExpression%s_%d" % (cls, n)
        self.expressions.append({"id": ident, "class": "MaterialExpression" + cls,
                                 "properties": properties, "inputs": {}, "outputs": list(outputs)})
        return ident

    def link(self, target, pin, source, output=0):
        expr = next(e for e in self.expressions if e["id"] == target)
        expr["inputs"][pin] = {"expression": source, "output": output}

    def connect(self, root_input, source, output=0):
        self.root[root_input] = {"expression": source, "output": output}

    def dump(self):
        return {"expressions": self.expressions, "root": self.root}


TEXTURE_OUTPUTS = ("RGB", "R", "G", "B", "A", "RGBA")
OPAQUE = {"blend_mode": "BLEND_OPAQUE", "shading_model": "MSM_DEFAULT_LIT", "two_sided": False,
          "opacity_mask_clip_value": 0.3333}
NO_PARAMETERS = {k: {} for k in materials.PARAMETER_KINDS}


def master_graph():
    g = Graph()
    base = g.add("TextureSampleParameter2D", TEXTURE_OUTPUTS, parameter_name="BaseColorTex",
                 texture=ref(DEFAULT_TEXTURE), sampler_type="SAMPLERTYPE_COLOR")
    tint = g.add("VectorParameter", ("RGB", "R", "G", "B", "A"), parameter_name="Tint",
                 default_value=[1.0, 1.0, 1.0, 1.0])
    mul = g.add("Multiply")
    g.link(mul, "A", base)
    g.link(mul, "B", tint)
    rough = g.add("ScalarParameter", parameter_name="Roughness", default_value=0.5)
    metal = g.add("Constant", r=0.0)
    normal = g.add("TextureSampleParameter2D", TEXTURE_OUTPUTS, parameter_name="NormalTex",
                   texture=ref(DEFAULT_NORMAL), sampler_type="SAMPLERTYPE_NORMAL")
    for pin, source in (("BaseColor", mul), ("Metallic", metal), ("Roughness", rough), ("Normal", normal)):
        g.connect(pin, source)
    return g.dump(), [DEFAULT_TEXTURE, DEFAULT_NORMAL]


def ground_graph():
    g = Graph()
    uv = g.add("TextureCoordinate", coordinate_index=0, u_tiling=8.0, v_tiling=8.0)
    tex = g.add("TextureSample", TEXTURE_OUTPUTS, texture=ref(TEXTURES["T_Ground_D"]),
                sampler_type="SAMPLERTYPE_COLOR")
    g.link(tex, "Coordinates", uv)
    mask = g.add("ComponentMask", r=False, g=True, b=False, a=False)
    g.link(mask, "Input", tex)
    invert = g.add("OneMinus")
    g.link(invert, "Input", mask)
    metal = g.add("Constant", r=0.0)
    g.connect("BaseColor", tex)
    g.connect("Roughness", invert)
    g.connect("Metallic", metal)
    return g.dump(), [TEXTURES["T_Ground_D"]]


def noise_graph():
    g = Graph()
    pos = g.add("WorldPosition", ("XYZ", "XY", "Z"), world_position_shader_offset="WPT_DEFAULT")
    noise = g.add("Noise", scale=0.01, quality=1, noise_function="NOISEFUNCTION_SIMPLEX_TEX",
                  levels=4, output_min=0.0, output_max=1.0)
    g.link(noise, "Position", pos)
    a = g.add("Constant3Vector", ("RGB", "R", "G", "B"), constant=[0.12, 0.24, 0.63, 1.0])
    b = g.add("Constant3Vector", ("RGB", "R", "G", "B"), constant=[0.86, 0.47, 0.16, 1.0])
    lerp = g.add("LinearInterpolate")
    g.link(lerp, "A", a)
    g.link(lerp, "B", b)
    g.link(lerp, "Alpha", noise)
    rough = g.add("Constant", r=0.4)
    g.connect("BaseColor", lerp)
    g.connect("Roughness", rough)
    return g.dump(), []


def landscape_graph():
    g = Graph()
    grass = g.add("TextureSample", TEXTURE_OUTPUTS, texture=ref(TEXTURES["T_Ground_D"]),
                  sampler_type="SAMPLERTYPE_COLOR")
    dirt = g.add("TextureSample", TEXTURE_OUTPUTS, texture=ref(TEXTURES["T_Dirt_D"]),
                 sampler_type="SAMPLERTYPE_COLOR")
    blend = g.add("LandscapeLayerBlend", layers=[
        {"layer_name": "Grass", "blend_type": "LB_WEIGHT_BLEND", "preview_weight": 1.0},
        {"layer_name": "Dirt", "blend_type": "LB_WEIGHT_BLEND", "preview_weight": 0.0}])
    g.link(blend, "Layer Grass", grass)
    g.link(blend, "Layer Dirt", dirt)
    rough = g.add("Constant", r=0.9)
    g.connect("BaseColor", blend)
    g.connect("Roughness", rough)
    return g.dump(), [TEXTURES["T_Ground_D"], TEXTURES["T_Dirt_D"]]


def write_materials(writer):
    master_params = {"scalars": {"Roughness": 0.5}, "vectors": {"Tint": [1.0, 1.0, 1.0, 1.0]},
                     "textures": {"BaseColorTex": ref(DEFAULT_TEXTURE), "NormalTex": ref(DEFAULT_NORMAL)},
                     "static_switches": {}}
    graphs = {"M_Master": (master_graph(), master_params), "M_Ground": (ground_graph(), NO_PARAMETERS),
              "M_Noise": (noise_graph(), NO_PARAMETERS), "M_Landscape": (landscape_graph(), NO_PARAMETERS)}
    for name, ((graph, references), params) in sorted(graphs.items()):
        path = MATS[name]
        doc = materials.material_document(path, "material", OPAQUE, params, graph=graph,
                                          references=[ref(r) for r in references])
        writer.write_json(paths.bundle_path(path, "material"), doc, "material", path)
    instance_props = {"base_property_overrides_override_blend_mode": False,
                      "base_property_overrides_blend_mode": "BLEND_OPAQUE",
                      "base_property_overrides_override_two_sided": False,
                      "base_property_overrides_two_sided": False}
    if set(instance_props) != set(tables.json_keys(tables.INSTANCE_PROPS)):
        raise ValueError("instance properties differ from the exporter's table")
    instances = {
        "MI_Crate": {"scalars": {"Roughness": 0.8}, "vectors": {"Tint": [1.0, 1.0, 1.0, 1.0]},
                     "textures": {"BaseColorTex": ref(TEXTURES["T_Crate_D"]),
                                  "NormalTex": ref(TEXTURES["T_Crate_N"])}, "static_switches": {}},
        "MI_Door": {"scalars": {"Roughness": 0.6}, "vectors": {"Tint": [0.35, 0.2, 0.1, 1.0]},
                    "textures": {"BaseColorTex": ref(DEFAULT_TEXTURE), "NormalTex": ref(DEFAULT_NORMAL)},
                    "static_switches": {}},
    }
    for name, params in sorted(instances.items()):
        path = MATS[name]
        doc = materials.material_document(path, "material_instance", instance_props, params,
                                          parent=ref(MATS["M_Master"]))
        writer.write_json(paths.bundle_path(path, "material_instance"), doc, "material_instance", path)


def pin(name, direction, category, default=None, sub=None, obj=None):
    return {"name": name, "direction": direction, "default": default, "links": [],
            "type": {"category": category, "sub_category": sub, "object": obj, "container": "none"}}


def blueprint_door():
    """BP_Door: the trigger's overlap plays a timeline that swings the door open by OpenAngle."""
    rotator = "/Script/CoreUObject.Rotator"
    nodes = [
        ("K2Node_ComponentBoundEvent_0", "K2Node_ComponentBoundEvent",
         {"parent": "/Script/Engine.PrimitiveComponent", "name": "OnComponentBeginOverlap"},
         {"component": "Trigger"},
         [pin("then", "output", "exec"),
          pin("OtherActor", "output", "object", obj="/Script/Engine.Actor")]),
        ("K2Node_Timeline_0", "K2Node_Timeline", None, {"timeline": "OpenTimeline"},
         [pin("Play", "input", "exec"), pin("Update", "output", "exec"),
          pin("Alpha", "output", "real", sub="float")]),
        ("K2Node_VariableGet_0", "K2Node_VariableGet", {"parent": "self", "name": "OpenAngle"}, {},
         [pin("OpenAngle", "output", "real", sub="double")]),
        ("K2Node_CallFunction_0", "K2Node_CallFunction",
         {"parent": "/Script/Engine.KismetMathLibrary", "name": "Lerp"}, {},
         [pin("A", "input", "real", "0.0", "double"), pin("B", "input", "real", "0.0", "double"),
          pin("Alpha", "input", "real", "0.0", "double"), pin("ReturnValue", "output", "real", sub="double")]),
        ("K2Node_CallFunction_1", "K2Node_CallFunction",
         {"parent": "/Script/Engine.KismetMathLibrary", "name": "MakeRotator"}, {},
         [pin("Roll", "input", "real", "0.0", "double"), pin("Pitch", "input", "real", "0.0", "double"),
          pin("Yaw", "input", "real", "0.0", "double"), pin("ReturnValue", "output", "struct", obj=rotator)]),
        ("K2Node_VariableGet_1", "K2Node_VariableGet", {"parent": "self", "name": "DoorMesh"}, {},
         [pin("DoorMesh", "output", "object", obj="/Script/Engine.StaticMeshComponent")]),
        ("K2Node_CallFunction_2", "K2Node_CallFunction",
         {"parent": "/Script/Engine.SceneComponent", "name": "K2_SetRelativeRotation"}, {},
         [pin("execute", "input", "exec"), pin("then", "output", "exec"),
          pin("self", "input", "object", obj="/Script/Engine.SceneComponent"),
          pin("NewRotation", "input", "struct", "0, 0, 0", obj=rotator),
          pin("bSweep", "input", "bool", "false"), pin("bTeleport", "input", "bool", "false")]),
    ]
    edges = [
        ("K2Node_ComponentBoundEvent_0", "then", "K2Node_Timeline_0", "Play"),
        ("K2Node_Timeline_0", "Update", "K2Node_CallFunction_2", "execute"),
        ("K2Node_Timeline_0", "Alpha", "K2Node_CallFunction_0", "Alpha"),
        ("K2Node_VariableGet_0", "OpenAngle", "K2Node_CallFunction_0", "B"),
        ("K2Node_CallFunction_0", "ReturnValue", "K2Node_CallFunction_1", "Yaw"),
        ("K2Node_CallFunction_1", "ReturnValue", "K2Node_CallFunction_2", "NewRotation"),
        ("K2Node_VariableGet_1", "DoorMesh", "K2Node_CallFunction_2", "self"),
    ]
    graph = []
    for i, (ident, cls, member, extra, pins) in enumerate(nodes):
        node = {"id": ident, "class": cls, "member": member, "position": [i * 300, 0], "pins": pins}
        node.update(extra)
        graph.append(node)
    by_id = {n["id"]: n for n in graph}
    for a, a_pin, b, b_pin in edges:
        _pin(by_id[a], a_pin)["links"].append({"node": b, "pin": b_pin})
        _pin(by_id[b], b_pin)["links"].append({"node": a, "pin": a_pin})
    scene = lambda t: {"translation": list(t), "rotation": list(IDENTITY_Q), "scale": [1.0, 1.0, 1.0]}
    return {
        "parent_class": "/Script/Engine.Actor",
        "generated_class": "/Game/BP_Door.BP_Door_C",
        "components": [
            {"name": "DefaultSceneRoot", "class": "/Script/Engine.SceneComponent", "parent": None,
             "relative_transform": scene((0.0, 0.0, 0.0)), "properties": {}},
            {"name": "DoorMesh", "class": "/Script/Engine.StaticMeshComponent", "parent": "DefaultSceneRoot",
             "relative_transform": scene((0.0, 100.0, 130.0)),
             "properties": {"static_mesh": ref(MESHES["SM_Door"]), "override_materials": [ref(MATS["MI_Door"])]}},
            {"name": "Trigger", "class": "/Script/Engine.BoxComponent", "parent": "DefaultSceneRoot",
             "relative_transform": scene((0.0, 100.0, 100.0)),
             "properties": {"box_extent": [150.0, 150.0, 100.0], "collision_profile_name": "Trigger"}},
        ],
        "variables": [{"name": "OpenAngle", "default": "90.0", "flags": ["instance_editable"],
                       "type": {"category": "real", "sub_category": "double", "object": None,
                                "container": "none"}}],
        "graphs": [{"name": "EventGraph", "kind": "ubergraph", "nodes": graph}],
        "timelines": [{"name": "OpenTimeline", "length": 1.0, "loop": False, "auto_play": False,
                       "tracks": [{"name": "Alpha", "kind": "float",
                                   "keys": [{"time": 0.0, "value": 0.0, "interp": "cubic"},
                                            {"time": 1.0, "value": 1.0, "interp": "cubic"}]}]}],
        "references": [ref(MESHES["SM_Door"]), ref(MATS["MI_Door"])],
    }


def _pin(node, name):
    return next(p for p in node["pins"] if p["name"] == name)


def write_blueprint(writer):
    dump = blueprint_door()
    references = sorted(set(dump.pop("references")))
    doc = dict(dump, kind="blueprint", object_path=BP_DOOR, references=references)
    writer.write_json(paths.bundle_path(BP_DOOR, "blueprint"), doc, "blueprint", BP_DOOR)


# --- Main ----------------------------------------------------------------------------------------

def generate_assets():
    """The concordia-gen assets, by file name."""
    cargo = os.environ.get("CARGO", "cargo")
    with tempfile.TemporaryDirectory(prefix="ixbundle-assets-") as tmp:
        out = subprocess.run(
            [cargo, "run", "-q", "-p", "concordia-tests", "--bin", "unreal_bundle_build", "--", "assets", tmp],
            cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
        files = {}
        for entry in json.loads(out):
            with open(os.path.join(tmp, entry["path"]), "rb") as f:
                files[entry["path"]] = f.read()
        return files


def main(argv):
    out = os.path.abspath(argv[1]) if len(argv) > 1 else BUNDLE
    files = generate_assets()
    writer = BundleWriter(out)
    mesh_boxes, mesh_assets = write_meshes(writer, files)
    other_assets = write_textures(writer, files)
    write_physical_material(writer)
    write_materials(writer)
    write_blueprint(writer)
    landscape, land_assets, land_box = write_landscape(writer)
    records = actors(landscape)
    doc = level.level_document(LevelRecord(LEVEL_NAME, LEVEL, records, mesh_assets + other_assets + land_assets),
                               ENGINE_VERSION)
    level_file = writer.write_json(paths.bundle_path(LEVEL, "level"), doc, "level", LEVEL)
    writer.write_json(oracle.PATH, oracle.bounds_document({LEVEL_NAME: bounds(records, mesh_boxes, land_box)}),
                      "oracle", SOURCE)
    writer.finish(PROJECT, ENGINE_VERSION, SOURCE, [{"name": LEVEL_NAME, "object_path": LEVEL, "file": level_file}],
                  sorted(ENGINE_REFS), [], ASSET_TAGS)
    print("make_bundle: wrote %s" % os.path.relpath(out, ROOT))


if __name__ == "__main__":
    main(sys.argv)
