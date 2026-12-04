"""The editor menu's action: export the open level next to the project."""

import os

import unreal

from . import orchestrate


def export_current_level():
    """Exports the open level to `<Project>/Saved/Concordia/<Project>.ixbundle`."""
    world = unreal.get_editor_subsystem(unreal.UnrealEditorSubsystem).get_editor_world()
    if world is None:
        raise RuntimeError("no level is open")
    project = unreal.SystemLibrary.get_game_name()
    out = os.path.join(unreal.Paths.project_saved_dir(), "Concordia", project + ".ixbundle")
    orchestrate.export_levels([world.get_path_name()], out, project=project)
    unreal.log("Concordia Exporter: wrote %s" % out)
    return out
