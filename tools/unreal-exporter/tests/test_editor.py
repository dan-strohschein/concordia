"""Reading editor values into records (`editor.py`): conventions per Unreal's public Python API.

FRotator is (Pitch about Y, Yaw about Z, Roll about X), and Python's `unreal.Rotator` takes
(roll, pitch, yaw); FTransform holds translation, rotation (a quaternion) and scale3d."""

import pytest

import unreal
from concordia_exporter import editor, tables


def _refs():
    refs = editor.References()
    refs.push()
    return refs


def test_rotators_and_transforms_keep_unreal_field_meanings():
    rot = unreal.Rotator(roll=1.0, pitch=2.0, yaw=3.0)
    assert editor.to_json(rot, _refs()) == {"pitch": 2.0, "yaw": 3.0, "roll": 1.0}
    t = unreal.Transform(unreal.Vector(1, 2, 3), unreal.Quat(0, 0, 0.6, 0.8), unreal.Vector(4, 5, 6))
    assert editor.to_json(t, _refs()) == {"translation": [1.0, 2.0, 3.0], "rotation": [0.0, 0.0, 0.6, 0.8],
                                          "scale": [4.0, 5.0, 6.0]}
    trs = editor.trs_of_transform(t)
    assert (trs.translation, trs.rotation, trs.scale) == ((1.0, 2.0, 3.0), (0.0, 0.0, 0.6, 0.8),
                                                          (4.0, 5.0, 6.0))


def test_enums_are_written_by_name():
    assert editor.to_json(unreal.LightUnits("CANDELAS"), _refs()) == "CANDELAS"


def test_unreadable_properties_are_listed_sorted_and_dotted_keys_flattened():
    body = unreal.Object("/Game/X.X:Body", mass_in_kg_override=12.0)
    comp = unreal.ActorComponent("/Game/X.X:C", "/Script/Engine.StaticMeshComponent",
                                 body_instance=body, simulate_physics=True, cast_shadow=False)
    names = ("zeta", "cast_shadow", "alpha", "body_instance.mass_in_kg_override",
             "simulate_physics=is_simulating_physics", "collision_profile_name=get_collision_profile_name")
    out = editor.read_properties(comp, names, _refs())
    assert out == {"cast_shadow": False, "body_instance_mass_in_kg_override": 12.0,
                   "simulate_physics": True,
                   "_unread": ["alpha", "collision_profile_name", "zeta"]}


def _component(cls, class_path, **props):
    return cls("/Game/X.X:PersistentLevel.A.C", class_path, **props)


def test_unlisted_classes_take_their_nearest_listed_base():
    cine = _component(unreal.CineCameraComponent, "/Game/BP_Cam.BP_Cam_C", relative_location=unreal.Vector())
    assert editor.table_for(cine) == tables.PROPERTIES["CineCameraComponent"]
    light = _component(unreal.PointLightComponent, "/Game/BP_L.BP_L_C", relative_location=unreal.Vector())
    assert editor.table_for(light) == tables.PROPERTIES["PointLightComponent"]
    scene = _component(unreal.ActorComponent, "/Game/BP_S.BP_S_C", relative_location=unreal.Vector())
    assert editor.table_for(scene) == tables.PROPERTIES["SceneComponent"]
    plain = _component(unreal.ActorComponent, "/Game/BP_M.BP_M_C")
    assert editor.table_for(plain) == ()


def test_attach_parents_outside_the_actor_are_not_named():
    other = unreal.ActorComponent("/Game/X.X:PersistentLevel.B.Root", "/Script/Engine.SceneComponent")
    comp = unreal.ActorComponent("/Game/X.X:PersistentLevel.A.Leaf", "/Script/Engine.SceneComponent",
                                 attach_parent=other)
    assert editor.component_record(comp, {"Leaf"}, _refs()).attach_parent is None
    assert editor.component_record(comp, {"Leaf", "Root"}, _refs()).attach_parent == "Root"


@pytest.mark.parametrize("cls,yes", [("Landscape", True), ("LandscapeProxy", True),
                                     ("LandscapeStreamingProxy", True), ("StaticMeshActor", False)])
def test_landscapes_and_their_proxies_are_recognised(cls, yes):
    actor = unreal.Actor("/Game/X.X:PersistentLevel.L", "L", "/Script/Landscape." + cls)
    assert editor.is_landscape(actor) is yes


def test_bounds_include_non_colliding_components():
    actor = unreal.Actor("/Game/X.X:PersistentLevel.A", "A",
                         bounds=(unreal.Vector(1, 2, 3), unreal.Vector(10, 10, 10)),
                         _colliding_bounds=(unreal.Vector(), unreal.Vector(1, 1, 1)))
    assert editor.actor_bounds(actor) == ([1.0, 2.0, 3.0], [10.0, 10.0, 10.0])


def _ism(cls, transforms):
    comp = unreal.InstancedStaticMeshComponent("/Game/X.X:PersistentLevel.A.Row", "/Script/Engine." + cls,
                                               relative_location=unreal.Vector(),
                                               relative_rotation=unreal.Rotator(),
                                               relative_scale3d=unreal.Vector(1, 1, 1))
    for t in transforms:
        comp.add_instance(t, world_space=False)
    return comp


@pytest.mark.parametrize("cls", ["InstancedStaticMeshComponent", "HierarchicalInstancedStaticMeshComponent"])
def test_instanced_meshes_list_their_instance_transforms_relative_to_the_component(cls):
    assert tables.extra_keys(cls) == ("instances",)
    comp = _ism(cls, [unreal.Transform(unreal.Vector(120, 0, 0)),
                      unreal.Transform(unreal.Vector(0, 0, 100), unreal.Quat(0, 0, 0.6, 0.8),
                                       unreal.Vector(2, 2, 2))])
    record = editor.component_record(comp, {"Row"}, _refs())
    assert record.properties["instances"] == [
        {"translation": [120.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
        {"translation": [0.0, 0.0, 100.0], "rotation": [0.0, 0.0, 0.6, 0.8], "scale": [2.0, 2.0, 2.0]}]
    assert ("get_instance_transform", 1, False) in unreal.CALLS, "read in component space"


def test_unreadable_instances_are_listed_not_dropped():
    comp = _ism("InstancedStaticMeshComponent", [unreal.Transform()])
    comp.fail_instance = 0
    record = editor.component_record(comp, {"Row"}, _refs())
    assert "instances" not in record.properties
    assert "instances" in record.properties["_unread"]


def test_only_instanced_meshes_have_extra_keys():
    assert tables.extra_keys("StaticMeshComponent") == ()
    assert tables.extra_keys("NoSuchComponent") == ()


def _post(**values):
    settings = unreal.PostProcessSettings()
    for field, value in values.items():
        settings.set_editor_property(field, value)
    return settings


def test_only_overridden_post_settings_are_written():
    settings = _post(override_bloom_intensity=True, bloom_intensity=0.5, bloom_threshold=2.0,
                     override_color_saturation=True, color_saturation=unreal.Vector4(1, 1, 1, 0.9),
                     override_auto_exposure_method=True,
                     auto_exposure_method=unreal.AutoExposureMethod("AEM_MANUAL"))
    out = editor.read_post_settings(settings, _refs())
    assert out == {"bloom_intensity": 0.5, "color_saturation": [1, 1, 1, 0.9],
                   "auto_exposure_method": "AEM_MANUAL"}, "bloom_threshold isn't overridden"


@pytest.mark.parametrize("cls", ["CameraComponent", "CineCameraComponent"])
def test_cameras_list_their_post_settings(cls):
    assert tables.extra_keys(cls) == ("post_process_settings",)
    comp = getattr(unreal, cls)("/Game/X.X:PersistentLevel.A.Cam", relative_location=unreal.Vector(),
                                relative_rotation=unreal.Rotator(), relative_scale3d=unreal.Vector(1, 1, 1),
                                post_process_blend_weight=0.5,
                                post_process_settings=_post(override_vignette_intensity=True,
                                                            vignette_intensity=0.3))
    record = editor.component_record(comp, {"Cam"}, _refs())
    assert record.properties["post_process_settings"] == {"vignette_intensity": 0.3}
    assert record.properties["post_process_blend_weight"] == 0.5


def test_post_process_volumes_record_their_settings_and_bounds_flags():
    volume = unreal.PostProcessVolume("/Game/X.X:PersistentLevel.PPV", "PPV", enabled=True, unbound=False,
                                      priority=2.0, blend_radius=50.0, blend_weight=0.75,
                                      settings=_post(override_bloom_intensity=True, bloom_intensity=1.0))
    record = editor.actor_record(volume, _refs())
    assert record.extra == {"post_process": {"enabled": True, "unbound": False, "priority": 2.0,
                                             "blend_radius": 50.0, "blend_weight": 0.75,
                                             "settings": {"bloom_intensity": 1.0}}}
    plain = unreal.Actor("/Game/X.X:PersistentLevel.A", "A")
    assert editor.actor_record(plain, _refs()).extra == {}
