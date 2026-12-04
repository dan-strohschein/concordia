"""Puts the plugin's Python package and the stub `unreal` module on the path, and builds a small
stub world for the export tests."""

import os
import sys

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
PLUGIN_PYTHON = os.path.join(os.path.dirname(HERE), "ConcordiaExporter", "Content", "Python")
sys.path.insert(0, os.path.join(HERE, "stub"))
sys.path.insert(0, PLUGIN_PYTHON)

import unreal  # noqa: E402  (the stub)

LEVEL = "/Game/Maps/Yard"


def _mesh_component(owner, name, mesh, materials=(), simulate=False, parent=None):
    return unreal.ActorComponent(
        "%s.%s" % (owner, name), "/Script/Engine.StaticMeshComponent", attach_parent=parent,
        static_mesh=mesh, override_materials=list(materials), cast_shadow=True,
        relative_location=unreal.Vector(), relative_rotation=unreal.Rotator(),
        relative_scale3d=unreal.Vector(1, 1, 1), simulate_physics=simulate,
        collision_profile_name=unreal.Name("BlockAll"))


def _actor_path(name):
    return "%s.Yard:PersistentLevel.%s" % (LEVEL, name)


@pytest.fixture
def world():
    """A level with project meshes, an engine cube, a plugin mesh, a light, a Blueprint actor and
    a landscape."""
    unreal.reset()
    tex = unreal.add_asset(unreal.Texture2D("/Game/Textures/T_Box.T_Box"))
    master = unreal.add_asset(unreal.Material(
        "/Game/Materials/M_Base.M_Base",
        _dump={"expressions": [], "root": {},
               "references": ["/Engine/EngineMaterials/Foo.Foo", "/Game/Missing/Gone.Gone"]},
        _scalars={"Roughness": 0.8}, _vectors={"Tint": unreal.LinearColor(1, 1, 1, 1)},
        _textures={"Tex": unreal.Texture2D("/Engine/EngineResources/DefaultTexture.DefaultTexture")},
        _switches={}))
    inst = unreal.add_asset(unreal.MaterialInstanceConstant(
        "/Game/Materials/MI_Box.MI_Box", parent=master,
        _scalars={"Roughness": 0.5}, _vectors={"Tint": unreal.LinearColor(1, 0, 0, 1)},
        _textures={"Tex": tex}, _switches={}))
    unreal.add_asset(unreal.PhysicalMaterial("/Game/Physics/PM_Stone.PM_Stone", friction=0.7,
                                             restitution=0.1))
    box = unreal.add_asset(unreal.StaticMesh(
        "/Game/Meshes/SM_Box.SM_Box", _metadata={"Source": "Synthetic pack", "Empty": ""},
        _dump={"collision_trace_flag": "CTF_USE_DEFAULT",
                                            "phys_material": "/Game/Physics/PM_Stone.PM_Stone",
                                            "references": ["/Game/Physics/PM_Stone.PM_Stone"],
                                            "boxes": [{"center": [0, 0, 0], "x": 100, "y": 100, "z": 100,
                                                       "rotation": [0, 0, 0, 1]}]}))
    cube = unreal.StaticMesh("/Engine/BasicShapes/Cube.Cube")
    unreal.add_asset(cube)
    plugin_mesh = unreal.add_asset(unreal.StaticMesh("/SomePlugin/Meshes/SM_Thing.SM_Thing"))
    door_bp = unreal.add_asset(unreal.Blueprint(
        "/Game/Blueprints/BP_Gate.BP_Gate", _dump={"graphs": [], "variables": []}))
    del door_bp

    def mesh_actor(name, mesh, materials=(), x=0.0):
        path = _actor_path(name)
        comp = _mesh_component(path, "StaticMeshComponent0", mesh, materials)
        return unreal.add_actor(unreal.Actor(
            path, name, "/Script/Engine.StaticMeshActor",
            transform=unreal.Transform(unreal.Vector(x, 0, 50)), components=[comp],
            root_component=comp,
            bounds=(unreal.Vector(x, 0, 50), unreal.Vector(50, 50, 50))))

    box_actor = mesh_actor("Box_1", box, [inst], 0)
    lid_path = _actor_path("Lid_1")
    lid_root = unreal.ActorComponent(
        lid_path + ".StaticMeshComponent0", "/Script/Engine.StaticMeshComponent",
        static_mesh=box, override_materials=[inst],
        relative_location=unreal.Vector(0, 0, 100),
        relative_rotation=unreal.Rotator(quat=unreal.Quat(0, 0, 0.6, 0.8)),
        relative_scale3d=unreal.Vector(0.5, 0.5, 0.5))
    unreal.add_actor(unreal.Actor(
        lid_path, "Lid_1", "/Script/Engine.StaticMeshActor", parent=box_actor,
        transform=unreal.Transform(unreal.Vector(0, 0, 150), unreal.Quat(0, 0, 0.6, 0.8),
                                   unreal.Vector(0.5, 0.5, 0.5)),
        components=[lid_root], root_component=lid_root,
        bounds=(unreal.Vector(0, 0, 150), unreal.Vector(25, 25, 25))))
    ding = unreal.add_asset(unreal.SoundWave("/Game/Audio/S_Ding.S_Ding"))
    cue = unreal.add_asset(unreal.SoundCue("/Game/Audio/SC_Mix.SC_Mix"))
    for name, sound in (("Chime_1", ding), ("Cue_1", cue)):
        path = _actor_path(name)
        audio = unreal.ActorComponent(path + ".AudioComponent0", "/Script/Engine.AudioComponent",
                                      sound=sound, relative_location=unreal.Vector(),
                                      relative_rotation=unreal.Rotator(),
                                      relative_scale3d=unreal.Vector(1, 1, 1))
        unreal.add_actor(unreal.Actor(path, name, "/Script/Engine.AmbientSound",
                                      components=[audio], root_component=audio))
    mesh_actor("Cube_1", cube, [unreal.Material("/Engine/BasicShapes/BasicShapeMaterial.BasicShapeMaterial")], 300)
    mesh_actor("Thing_1", plugin_mesh, (), 600)
    light_path = _actor_path("PointLight_1")
    light = unreal.ActorComponent(
        light_path + ".LightComponent0", "/Script/Engine.PointLightComponent",
        intensity=8.0, intensity_units=unreal.LightUnits("CANDELAS"),
        light_color=unreal.Color(255, 240, 200, 255), attenuation_radius=1000.0,
        relative_location=unreal.Vector(), relative_rotation=unreal.Rotator(),
        relative_scale3d=unreal.Vector(1, 1, 1))
    unreal.add_actor(unreal.Actor(light_path, "PointLight_1", "/Script/Engine.PointLight",
                                  transform=unreal.Transform(unreal.Vector(0, 0, 300)),
                                  components=[light], root_component=light))
    gate_path = _actor_path("BP_Gate_C_1")
    root = unreal.ActorComponent(gate_path + ".DefaultSceneRoot", "/Script/Engine.SceneComponent",
                                 relative_location=unreal.Vector(), relative_rotation=unreal.Rotator(),
                                 relative_scale3d=unreal.Vector(1, 1, 1))
    leaf = _mesh_component(gate_path, "Leaf", box, [inst], parent=root)
    unreal.add_actor(unreal.Actor(gate_path, "Gate", "/Game/Blueprints/BP_Gate.BP_Gate_C",
                                  transform=unreal.Transform(unreal.Vector(0, 500, 0)),
                                  components=[leaf, root], root_component=root, tags=[unreal.Name("door")],
                                  bounds=(unreal.Vector(0, 500, 50), unreal.Vector(50, 50, 50))))
    land_path = _actor_path("Landscape_1")
    land = unreal.add_actor(unreal.Actor(
        land_path, "Landscape", "/Script/Landscape.Landscape",
        transform=unreal.Transform(unreal.Vector(-3200, -3200, 0)), components=[],
        bounds=(unreal.Vector(0, 0, 0), unreal.Vector(3200, 3200, 100)),
        _dump={"resolution": [65, 65], "heightmap": "Landscape_1.height.r16",
               "layers": [{"name": "Grass", "weightmap": "Landscape_1.Grass.weight.r8"}],
               "material": "/Game/Materials/M_Land.M_Land",
               "references": ["/Game/Materials/M_Land.M_Land"]}))
    unreal.add_asset(unreal.Material("/Game/Materials/M_Land.M_Land", _dump={"expressions": [], "root": {}},
                                     _scalars={}, _vectors={}, _textures={}, _switches={}))
    del land
    return unreal
