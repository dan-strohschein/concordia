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
                  "ortho_width", "post_process_blend_weight")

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


# Post-processing (bundle 1.3, M16 16.7c): the `FPostProcessSettings` fields the importer maps.
# Only fields whose `override_<field>` flag is set are written, as `{field: value}`: a camera's
# under `post_process_settings` (beside `post_process_blend_weight`), a post-process volume's in
# its actor record under `post_process` with the volume's own `POST_VOLUME` properties.
POST_SETTINGS = (
    "bloom_intensity", "bloom_threshold", "bloom_dirt_mask", "bloom_dirt_mask_intensity",
    "auto_exposure_method", "auto_exposure_bias", "auto_exposure_min_brightness",
    "auto_exposure_max_brightness", "auto_exposure_speed_up", "auto_exposure_speed_down",
    "auto_exposure_low_percent", "auto_exposure_high_percent",
    "auto_exposure_apply_physical_camera_exposure", "camera_iso", "camera_shutter_speed",
    "depth_of_field_fstop", "depth_of_field_focal_distance", "depth_of_field_sensor_width",
    "motion_blur_amount", "motion_blur_max", "motion_blur_target_fps",
    "temperature_type", "white_temp", "white_tint",
) + tuple("color_%s%s" % (op, rng) for rng in ("", "_shadows", "_midtones", "_highlights")
          for op in ("saturation", "contrast", "gamma", "gain", "offset")) + (
    "color_correction_shadows_max", "color_correction_highlights_min", "color_grading_lut",
    "color_grading_intensity", "vignette_intensity", "scene_fringe_intensity",
    "chromatic_aberration_start_offset", "film_grain_intensity", "film_grain_intensity_shadows",
    "film_grain_intensity_midtones", "film_grain_intensity_highlights", "film_grain_texel_size",
)
POST_PROCESS = "post_process_settings"
CAMERAS = ("CameraComponent", "CineCameraComponent")
POST_VOLUME = ("enabled", "unbound", "priority", "blend_radius", "blend_weight")
VOLUMES = ("PostProcessVolume",)
VOLUME_KEY = "post_process"


def extra_keys(cls):
    """JSON keys written for class `cls` beyond its table (read by code, not by name)."""
    if cls in INSTANCED:
        return (INSTANCES,)
    return (POST_PROCESS,) if cls in CAMERAS else ()


def json_keys(entries):
    """The JSON keys `read_properties` writes for `entries`."""
    return [e.partition("=")[0].replace(".", "_") for e in entries]
