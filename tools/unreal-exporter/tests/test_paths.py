"""Object paths to bundle paths, and the `/Engine` and `/Script` filter."""

import pytest

from concordia_exporter import paths


def test_asset_path_to_bundle_path_is_stable():
    forms = [
        "/Game/Meshes/SM_Crate",
        "/Game/Meshes/SM_Crate.SM_Crate",
        "StaticMesh'/Game/Meshes/SM_Crate.SM_Crate'",
    ]
    assert {paths.bundle_path(f, "static_mesh") for f in forms} == {"meshes/Meshes/SM_Crate.glb"}
    # The table is the contract the Rust importer reads: these never change without a new
    # bundle version.
    expected = {
        ("/Game/Courtyard.Courtyard", "level"): "levels/Courtyard.level.json",
        ("/Game/BP_Door.BP_Door", "blueprint"): "blueprints/BP_Door.json",
        ("/Game/Materials/M_Master.M_Master", "material"): "materials/Materials/M_Master.json",
        ("/Game/Materials/MI_Crate", "material_instance"): "materials/Materials/MI_Crate.json",
        ("/Game/Textures/T_Crate_D", "texture"): "textures/Textures/T_Crate_D.png",
        ("/Game/Audio/S_Chime", "sound"): "sounds/Audio/S_Chime.wav",
        ("/Game/Physics/PM_Wood", "physical_material"): "physics/Physics/PM_Wood.json",
        ("/Game/Meshes/SM_Crate", "mesh_info"): "meshes/Meshes/SM_Crate.mesh.json",
        ("/Game/Chars/SK_Hero", "skeletal_mesh"): "meshes/Chars/SK_Hero.glb",
        ("/Game/Chars/A_Walk", "animation"): "animations/Chars/A_Walk.glb",
        ("/MyPlugin/Meshes/SM_Thing", "static_mesh"): "meshes/@MyPlugin/Meshes/SM_Thing.glb",
    }
    for (path, kind), want in expected.items():
        assert paths.bundle_path(path, kind) == want, (path, kind)
        assert paths.bundle_path(path, kind) == paths.bundle_path(path, kind)
    assert paths.landscape_path("Courtyard", "Landscape_1", "height.r16") == \
        "landscapes/Courtyard/Landscape_1.height.r16"


@pytest.mark.parametrize("bad", [
    "", "Game/Meshes/SM_Crate", "/Game", "/Game/", "/Game//SM_Crate", "/Game/../SM_Crate",
    "/Game/Meshes\\SM_Crate", "/Game/Meshes/SM_Crate.SM_Crate.Extra", "/Game/A B/C\n",
    "StaticMesh'/Game/Meshes/SM_Crate", None, 7,
])
def test_bad_object_paths_are_refused(bad):
    with pytest.raises(ValueError):
        paths.bundle_path(bad, "static_mesh")


def test_unknown_kinds_are_refused():
    with pytest.raises(ValueError, match="kind"):
        paths.bundle_path("/Game/Meshes/SM_Crate", "hologram")


def test_blueprint_classes_name_their_blueprint():
    assert paths.blueprint_of_class("/Game/BP_Door.BP_Door_C") == "/Game/BP_Door.BP_Door"
    assert paths.blueprint_of_class("/Script/Engine.StaticMeshActor") is None
    assert paths.blueprint_of_class("/Game/Native.Thing") is None


def test_engine_and_script_paths_are_classified():
    assert paths.origin("/Engine/BasicShapes/Cube.Cube") == "engine"
    assert paths.origin("/Script/Engine.StaticMeshActor") == "engine"
    assert paths.origin("/Game/Meshes/SM_Crate") == "project"
    assert paths.origin("/MyPlugin/Meshes/SM_Thing") == "plugin"
    assert paths.engine_ref("/Engine/BasicShapes/Cube.Cube") == "engine_ref:/Engine/BasicShapes/Cube.Cube"
    with pytest.raises(ValueError):
        paths.engine_ref("/Game/Meshes/SM_Crate")
