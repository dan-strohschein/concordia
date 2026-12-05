"""The Unreal sample (`examples/unreal-sample`): its courtyard level, assets and traces as data.

One description for both builders, so they can't drift: `build_sample` lays it out in the editor
and `tools/fixtures/unreal/make_bundle.py` writes the synthetic bundle from it. Values are what the
exporter reads back (`tables`' JSON keys; references as the exporter writes them). Coordinates are
Unreal's: cm, Z up, left-handed; rotations are quaternions [x, y, z, w]. Our own work, MIT.
"""

import math
import struct

from . import materials, paths, tables
from .level import ActorRecord, ComponentRecord, Trs
from .trace import Event, Mover, Track, TraceSpec

PROJECT = "ConcordiaUnrealSample"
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


def ref(path):
    """A reference as the exporter writes it: `engine_ref:` for engine content."""
    if paths.origin(path) == "engine":
        return paths.engine_ref(path)
    return paths.object_path(path)


# --- Rotations -----------------------------------------------------------------------------------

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


IDENTITY_Q = (0.0, 0.0, 0.0, 1.0)
DOWN = quat((0.0, 1.0, 0.0), 90.0)  # +X (lights' forward) onto -Z


def trs(x=0.0, y=0.0, z=0.0, q=IDENTITY_Q, s=(1.0, 1.0, 1.0)):
    """A `Trs` from a location, a quaternion and a scale."""
    return Trs((float(x), float(y), float(z)), tuple(q), tuple(float(v) for v in s))


def trs_dict(t):
    """`t` as the exporter writes a transform value (an instance, a Blueprint component)."""
    return {"translation": list(t.translation), "rotation": list(t.rotation), "scale": list(t.scale)}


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
                       constrain_aspect_ratio=False, projection_mode="PERSPECTIVE", ortho_width=512.0,
                       post_process_blend_weight=1.0, post_process_settings={})


def props(cls, base, **values):
    """Properties of a `cls` component, checked against the exporter's table for `cls`."""
    out = dict(base, **values)
    want = set(tables.json_keys(tables.PROPERTIES[cls])) | set(tables.extra_keys(cls))
    if set(out) != want:
        raise ValueError("%s: properties %s differ from the exporter's table: missing %s, extra %s"
                         % (cls, sorted(out), sorted(want - set(out)), sorted(set(out) - want)))
    return out


def component(name, cls, relative, properties, parent=None, module="Engine"):
    """A component record of class `/Script/<module>.<cls>`."""
    return ComponentRecord(name=name, class_path="/Script/%s.%s" % (module, cls),
                           attach_parent=parent, relative=relative, properties=properties)


def mesh_props(mesh, material, cls="StaticMeshComponent", **extra):
    """A mesh component's properties: `mesh` drawn with `material`."""
    material = ref(material)
    return props(cls, PRIMITIVE_DEFAULTS, static_mesh=ref(mesh),
                 override_materials=[material], materials=[material], **extra)


# --- The level -----------------------------------------------------------------------------------

def actor_path(name):
    """The object path of actor `name` in the courtyard."""
    return "%s:PersistentLevel.%s" % (LEVEL, name)


def actor(name, cls, transform, components, label=None, module="Engine", **kw):
    """An actor record; `cls` is a class name in `/Script/<module>` or a full class path."""
    return ActorRecord(path=actor_path(name), label=label or name,
                       class_path=cls if cls.startswith("/") else "/Script/%s.%s" % (module, cls),
                       parent=None, transform=transform, tags=kw.pop("tags", []),
                       components=sorted(components, key=lambda c: c.name), **kw)


def mesh_actor(name, mesh, material, transform, parent=None, **extra):
    """A `StaticMeshActor`; `parent` names the actor it is attached to."""
    comp = component("StaticMeshComponent0", "StaticMeshComponent", transform,
                     mesh_props(mesh, material, **extra))
    record = actor(name, "StaticMeshActor", transform, [comp])
    record.parent = actor_path(parent) if parent else None
    return record


def light_actor(name, cls, component_cls, transform, properties):
    """A light actor with its one light component."""
    return actor(name, cls, transform, [component("LightComponent0", component_cls, transform, properties)])


def actors(landscape):
    """Every actor of the courtyard, with `landscape` (its record; None leaves it out)."""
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
    out += [door_actor(), camera_actor(), sound_actor(), fog_actor(), crate_row_actor()]
    out += post_volumes()
    out += [landscape] if landscape is not None else []
    out += lights()
    return out


DOOR_AT = trs(0, 800, 0)
DOOR_ACTOR = "BP_Door_C_1"


def door_actor():
    """An instance of BP_Door (made by hand in the editor: examples/unreal-sample/README.md)."""
    root = component("DefaultSceneRoot", "SceneComponent", DOOR_AT, props("SceneComponent", SCENE_DEFAULTS))
    leaf = component("DoorMesh", "StaticMeshComponent", trs(0, 100, 130),
                     mesh_props(MESHES["SM_Door"], MATS["MI_Door"], mobility="MOVABLE"),
                     parent="DefaultSceneRoot")
    trigger = component("Trigger", "BoxComponent", trs(0, 100, 100),
                        props("BoxComponent", PRIMITIVE_DEFAULTS, collision_profile_name="Trigger",
                              collision_enabled="QUERY_ONLY", cast_shadow=False,
                              box_extent=[150.0, 150.0, 100.0]),
                        parent="DefaultSceneRoot")
    return actor(DOOR_ACTOR, "/Game/BP_Door.BP_Door_C", DOOR_AT, [root, leaf, trigger], label="Door",
                 tags=["door"], blueprint=ref(BP_DOOR))


def camera_actor():
    at = trs(-800, 0, 250, quat((0.0, 1.0, 0.0), 10.0))
    root = component("SceneComponent", "SceneComponent", at, props("SceneComponent", SCENE_DEFAULTS))
    cam = component("CameraComponent", "CineCameraComponent", trs(),
                    props("CineCameraComponent", CAMERA_DEFAULTS, field_of_view=37.84,
                          filmback_sensor_width=23.76, filmback_sensor_height=13.365,
                          current_focal_length=35.0, current_aperture=2.8,
                          focus_settings_manual_focus_distance=800.0,
                          post_process_settings=CAMERA_POST),
                    parent="SceneComponent", module="CinematicCamera")
    return actor("CineCameraActor_1", "CineCameraActor", at, [root, cam], module="CinematicCamera")


# Post-processing (bundle 1.3, M16 16.7c): overridden `FPostProcessSettings` fields only.
CAMERA_POST = {"depth_of_field_fstop": 2.8, "depth_of_field_focal_distance": 800.0,
               "vignette_intensity": 0.2}
# The level's look: an unbound volume (applies everywhere).
LEVEL_POST = {
    "bloom_intensity": 0.675, "bloom_threshold": -1.0, "auto_exposure_method": "AEM_HISTOGRAM",
    "auto_exposure_bias": 0.5, "auto_exposure_min_brightness": -2.0, "auto_exposure_max_brightness": 14.0,
    "auto_exposure_speed_up": 3.0, "auto_exposure_speed_down": 1.0, "auto_exposure_low_percent": 75.0,
    "auto_exposure_high_percent": 92.0, "motion_blur_amount": 0.5, "motion_blur_max": 5.0,
    "motion_blur_target_fps": 30, "white_temp": 5000.0, "color_saturation": [1.0, 1.0, 1.0, 0.9],
    "color_gain_highlights": [1.1, 1.0, 0.9, 1.0], "vignette_intensity": 0.4,
    "scene_fringe_intensity": 0.5, "film_grain_intensity": 0.1,
}
# A bounded volume (applies only inside its brush): a bright glow near the door.
DOOR_POST = {"bloom_intensity": 2.0}


def post_volume(name, at, unbound, priority, settings):
    """A `PostProcessVolume` with its brush and its volume properties and overridden settings."""
    brush = component("BrushComponent0", "BrushComponent", at, props("PrimitiveComponent", PRIMITIVE_DEFAULTS,
                                                                    collision_profile_name="NoCollision",
                                                                    collision_enabled="NO_COLLISION"))
    post = {"enabled": True, "unbound": unbound, "priority": priority, "blend_radius": 100.0,
            "blend_weight": 1.0, "settings": settings}
    return actor(name, "PostProcessVolume", at, [brush], extra={tables.VOLUME_KEY: post})


def post_volumes():
    return [post_volume("PostProcessVolume_1", trs(), True, 1.0, LEVEL_POST),
            post_volume("PostProcessVolume_2", trs(0, 700, 150, s=(3.0, 3.0, 3.0)), False, 2.0, DOOR_POST)]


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


# A row of crates drawn by one instanced static mesh (its root), instances relative to it.
CRATE_ROW_INSTANCES = (trs(0, 0, 0), trs(120, 0, 0), trs(240, 0, 0),
                       trs(60, 0, 100, quat((0.0, 0.0, 1.0), 45.0)))


def crate_row_actor():
    """A plain actor whose root is an `InstancedStaticMeshComponent` of four crates."""
    at = trs(500, -600, 50)
    ism = component("Instances", "InstancedStaticMeshComponent", at,
                    mesh_props(MESHES["SM_Crate"], MATS["MI_Crate"], cls="InstancedStaticMeshComponent",
                               instances=[trs_dict(t) for t in CRATE_ROW_INSTANCES]))
    return actor("CrateRow_1", "Actor", at, [ism])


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

LANDSCAPE = "Landscape_1"
QUADS = 64
LAND_AT = trs(2500, -3200, 0, s=(100.0, 100.0, 100.0))
HEIGHT_ZERO, HEIGHT_PER_UNIT = 32768, 128  # z (cm) = (h - 32768) / 128 * scale z


def heights():
    """The height map, rows of 16-bit samples."""
    n = QUADS + 1
    return [[HEIGHT_ZERO + round(256 * math.sin(2 * math.pi * i / QUADS) * math.cos(2 * math.pi * j / QUADS))
             for i in range(n)] for j in range(n)]


def grass_weights():
    """The Grass layer's weights (0–255); Dirt is the rest."""
    n = QUADS + 1
    return [[round(255 * (0.5 + 0.5 * math.cos(2 * math.pi * (i + j) / QUADS))) for i in range(n)]
            for j in range(n)]


def landscape_layers():
    """(layer name, weight rows) for each paint layer, in order."""
    g = grass_weights()
    return [("Grass", g), ("Dirt", [[255 - v for v in row] for row in g])]


def landscape_files():
    """(role, file suffix, bytes) of the height map (16-bit little-endian) and each layer's 8-bit
    weights: the bundle's landscape files, and what the author imports by hand."""
    h = heights()
    out = [("heightmap", "height.r16", struct.pack("<%dH" % (len(h) ** 2), *[v for row in h for v in row]))]
    for layer, rows in landscape_layers():
        out.append(("weightmap:" + layer, "%s.weight.r8" % layer, bytes(v for row in rows for v in row)))
    return out


# --- Textures and physical materials --------------------------------------------------------------

TEXTURE_SETTINGS = {
    "T_Crate_D": (True, "TC_DEFAULT", "TEXTUREGROUP_WORLD"),
    "T_Crate_N": (False, "TC_NORMALMAP", "TEXTUREGROUP_WORLD_NORMAL_MAP"),
    "T_Ground_D": (True, "TC_DEFAULT", "TEXTUREGROUP_WORLD"),
    "T_Dirt_D": (True, "TC_DEFAULT", "TEXTUREGROUP_WORLD"),
}


def texture_properties(name):
    """Texture `name`'s properties, checked against the exporter's table."""
    srgb, compression, group = TEXTURE_SETTINGS[name]
    out = {"srgb": srgb, "compression_settings": compression, "lod_group": group,
           "address_x": "TA_WRAP", "address_y": "TA_WRAP", "filter": "TF_DEFAULT"}
    if set(out) != set(tables.json_keys(tables.TEXTURE_PROPS)):
        raise ValueError("texture properties differ from the exporter's table")
    return out


def wood_properties():
    """PM_Wood's properties, checked against the exporter's table."""
    out = {"friction": 0.6, "static_friction": 0.0, "restitution": 0.2, "density": 0.6,
           "friction_combine_mode": "AVERAGE", "restitution_combine_mode": "AVERAGE",
           "override_friction_combine_mode": False, "override_restitution_combine_mode": False}
    if set(out) != set(tables.json_keys(tables.PHYSICAL_PROPS)):
        raise ValueError("physical material properties differ from the exporter's table")
    return out


# --- Materials -----------------------------------------------------------------------------------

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


def material_graphs():
    """`{name: ((graph, referenced paths), parameter defaults)}` for each material."""
    master_params = {"scalars": {"Roughness": 0.5}, "vectors": {"Tint": [1.0, 1.0, 1.0, 1.0]},
                     "textures": {"BaseColorTex": ref(DEFAULT_TEXTURE), "NormalTex": ref(DEFAULT_NORMAL)},
                     "static_switches": {}}
    return {"M_Master": (master_graph(), master_params), "M_Ground": (ground_graph(), NO_PARAMETERS),
            "M_Noise": (noise_graph(), NO_PARAMETERS), "M_Landscape": (landscape_graph(), NO_PARAMETERS)}


def instance_properties():
    """The material instances' properties, checked against the exporter's table."""
    out = {"base_property_overrides_override_blend_mode": False,
           "base_property_overrides_blend_mode": "BLEND_OPAQUE",
           "base_property_overrides_override_two_sided": False,
           "base_property_overrides_two_sided": False}
    if set(out) != set(tables.json_keys(tables.INSTANCE_PROPS)):
        raise ValueError("instance properties differ from the exporter's table")
    return out


INSTANCE_PARENT = MATS["M_Master"]


def material_instances():
    """`{name: parameter values}` for each instance of `INSTANCE_PARENT`."""
    return {
        "MI_Crate": {"scalars": {"Roughness": 0.8}, "vectors": {"Tint": [1.0, 1.0, 1.0, 1.0]},
                     "textures": {"BaseColorTex": ref(TEXTURES["T_Crate_D"]),
                                  "NormalTex": ref(TEXTURES["T_Crate_N"])}, "static_switches": {}},
        "MI_Door": {"scalars": {"Roughness": 0.6}, "vectors": {"Tint": [0.35, 0.2, 0.1, 1.0]},
                    "textures": {"BaseColorTex": ref(DEFAULT_TEXTURE), "NormalTex": ref(DEFAULT_NORMAL)},
                    "static_switches": {}},
    }


# --- Traces --------------------------------------------------------------------------------------

# BP_Door's trace: a sphere moves through the trigger, the overlap plays the timeline and the door
# swings open. The mover is in the door's actor space; `door` is DoorMesh's relative rotation.
DOOR_TRACE = TraceSpec(
    name="BP_Door", actor=DOOR_ACTOR, frames=150, every=5,
    movers=(Mover("Mover", start=(-400.0, 100.0, 100.0), velocity=(200.0, 0.0, 0.0), radius=34.0),),
    tracks=(Track("door", component="DoorMesh", value="relative_rotation"),),
    events=(Event("overlap", component="Trigger", delegate="on_component_begin_overlap"),))
TRACES = (DOOR_TRACE,)
