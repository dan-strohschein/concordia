"""Run by Unreal's Python plugin at editor startup: adds Tools > Export to Concordia."""

import unreal


def _register_menu():
    menus = unreal.ToolMenus.get()
    menu = menus.find_menu("LevelEditor.MainMenu.Tools")
    if menu is None:
        unreal.log_warning("Concordia Exporter: no Tools menu to extend")
        return
    entry = unreal.ToolMenuEntry(name="ConcordiaExport", type=unreal.MultiBlockType.MENU_ENTRY)
    entry.set_label("Export to Concordia")
    entry.set_tool_tip("Export the open level to Saved/Concordia/<Project>.ixbundle")
    entry.set_string_command(unreal.ToolMenuStringCommandType.PYTHON, "",
                             "import concordia_exporter.menu as m; m.export_current_level()")
    menu.add_menu_entry("Concordia", entry)
    menus.refresh_all_widgets()


_register_menu()
