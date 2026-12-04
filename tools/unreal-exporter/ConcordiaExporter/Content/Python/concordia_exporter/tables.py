"""What the exporter reads from each class: one table for the editor export and the synthetic
bundle generator, so the two can't drift. Entries are `key`, `key=method` (read by calling it)
or `struct.field`; the JSON key is the entry's `key` with dots as underscores."""

SCENE = ("mobility", "visible", "hidden_in_game")
PRIMITIVE = SCENE + (
    "cast_shadow", "collision_profile_name=get_collision_profile_name",
    "collision_enabled=get_collision_enabled", "simulate_physics=is_simulating_physics",
    "body_instance.phys_material_override", "body_instance.override_mass",
    "body_instance.mass_in_kg_override", "body_instance.linear_damping",
    "body_instance.angular_damping", "body_instance.enable_gravity")
MESH = PRIMITIVE + ("static_mesh", "override_materials", "materials=get_materials")
LIGHT = SCENE + ("intensity", "light_color", "cast_shadows", "use_temperature", "temperature",
                 "indirect_lighting_intensity", "affects_world")
LOCAL_LIGHT = LIGHT + ("intensity_units", "attenuation_radius")
POINT = LOCAL_LIGHT + ("source_radius", "soft_source_radius", "source_length",
                       "use_inverse_squared_falloff", "light_falloff_exponent")
CAMERA = SCENE + ("field_of_view", "aspect_ratio", "constrain_aspect_ratio", "projection_mode",
                  "ortho_width")

# Component class -> what to read ("key", "key=method" or "struct.field").
PROPERTIES = {
    "SceneComponent": SCENE,
    "PrimitiveComponent": PRIMITIVE,
    "StaticMeshComponent": MESH,
    "InstancedStaticMeshComponent": MESH,
    "HierarchicalInstancedStaticMeshComponent": MESH,
    "SkeletalMeshComponent": PRIMITIVE + ("skeletal_mesh_asset", "animation_mode"),
    "BoxComponent": PRIMITIVE + ("box_extent",),
    "SphereComponent": PRIMITIVE + ("sphere_radius",),
    "CapsuleComponent": PRIMITIVE + ("capsule_half_height", "capsule_radius"),
    "DirectionalLightComponent": LIGHT + ("atmosphere_sun_light",),
    "PointLightComponent": POINT,
    "SpotLightComponent": POINT + ("inner_cone_angle", "outer_cone_angle"),
    "RectLightComponent": LOCAL_LIGHT + ("source_width", "source_height", "barn_door_angle",
                                         "barn_door_length"),
    "SkyLightComponent": LIGHT + ("source_type", "cubemap", "real_time_capture"),
    "CameraComponent": CAMERA,
    "CineCameraComponent": CAMERA + ("filmback.sensor_width", "filmback.sensor_height",
                                     "current_focal_length", "current_aperture",
                                     "focus_settings.manual_focus_distance"),
    "AudioComponent": SCENE + ("sound", "volume_multiplier", "pitch_multiplier", "auto_activate",
                               "override_attenuation", "attenuation_settings"),
    "ExponentialHeightFogComponent": SCENE + ("fog_density", "fog_height_falloff",
                                              "fog_inscattering_luminance", "fog_max_opacity",
                                              "start_distance", "enable_volumetric_fog"),
}
# Most derived first: a class the table doesn't name (a Blueprint subclass) takes its nearest base.
BASES = ("CineCameraComponent", "CameraComponent", "InstancedStaticMeshComponent",
         "StaticMeshComponent", "SkeletalMeshComponent", "BoxComponent", "SphereComponent",
         "CapsuleComponent", "SpotLightComponent", "PointLightComponent", "RectLightComponent",
         "DirectionalLightComponent", "SkyLightComponent", "AudioComponent",
         "ExponentialHeightFogComponent", "PrimitiveComponent", "SceneComponent")
TEXTURE_PROPS = ("srgb", "compression_settings", "lod_group", "address_x", "address_y", "filter")
PHYSICAL_PROPS = ("friction", "static_friction", "restitution", "density", "friction_combine_mode",
                  "restitution_combine_mode", "override_friction_combine_mode",
                  "override_restitution_combine_mode")
MATERIAL_PROPS = ("blend_mode", "shading_model", "two_sided", "opacity_mask_clip_value")
INSTANCE_PROPS = ("base_property_overrides.override_blend_mode",
                  "base_property_overrides.blend_mode",
                  "base_property_overrides.override_two_sided",
                  "base_property_overrides.two_sided")


# Instanced meshes also list `instances`: each instance's transform relative to the component
# (`get_instance_transform(i, world_space=False)`), read by `editor.read_instances`.
INSTANCED = ("InstancedStaticMeshComponent", "HierarchicalInstancedStaticMeshComponent")
INSTANCES = "instances"


def extra_keys(cls):
    """JSON keys written for class `cls` beyond its table (read by code, not by name)."""
    return (INSTANCES,) if cls in INSTANCED else ()


def json_keys(entries):
    """The JSON keys `read_properties` writes for `entries`."""
    return [e.partition("=")[0].replace(".", "_") for e in entries]
