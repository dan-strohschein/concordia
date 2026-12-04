"""Meshes and animations through Unreal's glTF Exporter plugin, one GLB per asset."""

import os

import unreal


def export_glb(asset, file_path):
    """Writes `asset` as a GLB at `file_path`, baking materials to textures from mesh data."""
    options = unreal.GLTFExportOptions()
    options.set_editor_property("bake_material_inputs", unreal.GLTFMaterialBakeMode.USE_MESH_DATA)
    result = unreal.GLTFExporter.export_to_gltf(asset, file_path, options, set())
    ok = result[0] if isinstance(result, tuple) else result
    if not ok or not os.path.isfile(file_path):
        raise RuntimeError("the glTF exporter failed on %s" % asset.get_path_name())


def export_file(asset, file_path):
    """Writes `asset` with its editor exporter (PNG for textures, WAV for sounds)."""
    task = unreal.AssetExportTask()
    for key, value in (("object", asset), ("filename", file_path), ("automated", True),
                       ("prompt", False), ("replace_identical", True)):
        task.set_editor_property(key, value)
    if not unreal.Exporter.run_asset_export_task(task) or not os.path.isfile(file_path):
        raise RuntimeError("exporting %s to %s failed" % (asset.get_path_name(), file_path))
