"""Builds the Unreal sample (`examples/unreal-sample`, UE 5.4+) in the editor from `sample`'s
layout, the data the synthetic bundle is written from; then records its traces.

    UnrealEditor-Cmd <sample>.uproject -run=pythonscript -script="<this file> build <assets dir>"
    UnrealEditor-Cmd <sample>.uproject -ExecutePythonScript="<this file> trace <bundle dir>" \\
        -UseFixedTimeStep -FPS=60

`build` imports concordia-gen's meshes, textures and sound, makes the materials and PM_Wood, then
lays out the courtyard (every actor but the landscape, which is kept) and saves it; it checks
that the exporter reads every property back as the layout says. What Python can't make (plan
D15) is made by hand once, as examples/unreal-sample/README.md says: BP_Door's graph and the
landscape (its maps are written to `Saved/Concordia/Landscape`). `trace` records
`sample.TRACES` in play-in-editor and adds them to an exported bundle. Our own code, MIT.
"""

import os
import sys

import unreal

from concordia_exporter import canonical, editor, paths, pie, sample, tables

README = "examples/unreal-sample/README.md"

# JSON key -> the enum type its value names.
ENUMS = {
    "mobility": "ComponentMobility", "collision_enabled": "CollisionEnabled",
    "intensity_units": "LightUnits", "projection_mode": "CameraProjectionMode",
    "source_type": "SkyLightSourceType", "compression_settings": "TextureCompressionSettings",
    "lod_group": "TextureGroup", "address_x": "TextureAddress", "address_y": "TextureAddress",
    "filter": "TextureFilter", "friction_combine_mode": "FrictionCombineMode",
    "restitution_combine_mode": "FrictionCombineMode", "blend_mode": "BlendMode",
    "shading_model": "MaterialShadingModel", "sampler_type": "MaterialSamplerType",
    "noise_function": "NoiseFunction", "world_position_shader_offset": "WorldPositionIncludedOffsets",
    "blend_type": "LandscapeLayerBlendType", "auto_exposure_method": "AutoExposureMethod",
    "temperature_type": "TemperatureMethod",
}
# JSON key -> the struct a list value is.
STRUCTS = {
    "light_color": lambda v: unreal.Color(r=v[0], g=v[1], b=v[2], a=v[3]),
    "fog_inscattering_luminance": lambda v: unreal.LinearColor(r=v[0], g=v[1], b=v[2], a=v[3]),
    "default_value": lambda v: unreal.LinearColor(r=v[0], g=v[1], b=v[2], a=v[3]),
    "constant": lambda v: unreal.LinearColor(r=v[0], g=v[1], b=v[2], a=v[3]),
    "box_extent": lambda v: unreal.Vector(v[0], v[1], v[2]),
}
STRUCTS.update({k: (lambda v: unreal.Vector4(v[0], v[1], v[2], v[3]))
                for k in tables.POST_SETTINGS if k.startswith("color_") and k[6:].split("_")[0] in
                ("saturation", "contrast", "gamma", "gain", "offset")})
LIST_STRUCTS = {"layers": "LayerBlendInput"}
NAMES = ("collision_profile_name", "parameter_name", "layer_name")
# Properties read through a method (`key=method` in `tables`), and how to set them.
SETTERS = {"collision_profile_name": "set_collision_profile_name",
           "collision_enabled": "set_collision_enabled", "simulate_physics": "set_simulate_physics"}
DERIVED = ("materials",)  # read back from what is set (override_materials)
ROOT_INPUTS = {"BaseColor": "MP_BASE_COLOR", "Metallic": "MP_METALLIC", "Roughness": "MP_ROUGHNESS",
               "Normal": "MP_NORMAL", "Specular": "MP_SPECULAR", "EmissiveColor": "MP_EMISSIVE_COLOR",
               "Opacity": "MP_OPACITY", "OpacityMask": "MP_OPACITY_MASK"}


def build(assets_dir):
    """Imports the assets, makes the materials and lays out and saves the courtyard."""
    files = _asset_files(assets_dir)
    _import_assets(files)
    _texture_settings()
    _physical_material()
    _materials()
    if unreal.EditorAssetLibrary.load_asset(sample.BP_DOOR) is None:
        raise RuntimeError("%s is missing: the assets are in place now, so make BP_Door by hand as %s "
                           "says and run this again" % (sample.BP_DOOR, README))
    _layout_level()


def write_landscape_maps(out_dir):
    """Writes the landscape's height and weight maps to `out_dir`, to import by hand."""
    os.makedirs(out_dir, exist_ok=True)
    for _role, suffix, data in sample.landscape_files():
        with open(os.path.join(out_dir, "%s.%s" % (sample.LANDSCAPE, suffix)), "wb") as f:
            f.write(data)


# --- Assets --------------------------------------------------------------------------------------

def _asset_files(assets_dir):
    """(object path, file) of every binary asset; refuses a missing file."""
    wanted = [(p, n + ".glb") for n, p in sample.MESHES.items()]
    wanted += [(p, n + ".png") for n, p in sample.TEXTURES.items()]
    wanted.append((sample.SOUND, paths.split_object_path(sample.SOUND)[2] + ".wav"))
    out = []
    for path, name in sorted(wanted):
        full = os.path.join(assets_dir, name)
        if not os.path.isfile(full):
            raise RuntimeError("%s is missing from %s (run `unreal_bundle_build assets`)" % (name, assets_dir))
        out.append((path, full))
    return out


def _folder(path):
    mount, folders, _name, _obj = paths.split_object_path(path)
    return "/" + "/".join([mount] + folders)


def _import_assets(files):
    tasks = []
    for path, full in files:
        task = unreal.AssetImportTask()
        for key, value in (("filename", full), ("destination_path", _folder(path)),
                           ("destination_name", paths.split_object_path(path)[2]), ("automated", True),
                           ("replace_existing", True), ("save", True)):
            task.set_editor_property(key, value)
        tasks.append(task)
    unreal.AssetToolsHelpers.get_asset_tools().import_asset_tasks(tasks)
    for path, full in files:
        _load(path)


def _texture_settings():
    for name, path in sorted(sample.TEXTURES.items()):
        texture = _load(path)
        for key, value in sample.texture_properties(name).items():
            texture.set_editor_property(key, _convert(key, value))
        unreal.EditorAssetLibrary.save_loaded_asset(texture)


def _asset(path, cls, factory):
    """The asset at `path`, made with `factory` if it doesn't exist."""
    existing = unreal.EditorAssetLibrary.load_asset(path)
    if existing is not None:
        return existing
    name = paths.split_object_path(path)[2]
    made = unreal.AssetToolsHelpers.get_asset_tools().create_asset(name, _folder(path), cls, factory())
    if made is None:
        raise RuntimeError("could not make %s" % path)
    return made


def _physical_material():
    wood = _asset(sample.PM_WOOD, unreal.PhysicalMaterial, unreal.PhysicalMaterialFactoryNew)
    for key, value in sample.wood_properties().items():
        wood.set_editor_property(key, _convert(key, value))
    unreal.EditorAssetLibrary.save_loaded_asset(wood)


def _materials():
    lib = unreal.MaterialEditingLibrary
    for name, ((graph, _refs), _params) in sorted(sample.material_graphs().items()):
        material = _asset(sample.MATS[name], unreal.Material, unreal.MaterialFactoryNew)
        if hasattr(lib, "delete_all_material_expressions"):
            lib.delete_all_material_expressions(material)
        for key, value in sample.OPAQUE.items():
            material.set_editor_property(key, _convert(key, value))
        _graph(material, graph)
        lib.recompile_material(material)
        unreal.EditorAssetLibrary.save_loaded_asset(material)
    for name, params in sorted(sample.material_instances().items()):
        instance = _asset(sample.MATS[name], unreal.MaterialInstanceConstant,
                          unreal.MaterialInstanceConstantFactoryNew)
        lib.set_material_instance_parent(instance, _load(sample.INSTANCE_PARENT))
        for kind, setter in (("scalars", "scalar"), ("vectors", "vector"), ("textures", "texture"),
                             ("static_switches", "static_switch")):
            for param, value in sorted(params[kind].items()):
                value = _convert("default_value" if kind == "vectors" else param, value)
                getattr(lib, "set_material_instance_%s_parameter_value" % setter)(instance, param, value)
        unreal.EditorAssetLibrary.save_loaded_asset(instance)


def _graph(material, graph):
    """Recreates a dumped graph: expressions, their properties, links and root inputs."""
    lib = unreal.MaterialEditingLibrary
    made, by_id = {}, {e["id"]: e for e in graph["expressions"]}
    for i, e in enumerate(graph["expressions"]):
        expr = lib.create_material_expression(material, getattr(unreal, e["class"]), -300 * (i + 1), 0)
        for key, value in e["properties"].items():
            expr.set_editor_property(key, _convert(key, value))
        made[e["id"]] = expr
    for e in graph["expressions"]:
        for pin, link in sorted(e["inputs"].items()):
            lib.connect_material_expressions(made[link["expression"]], _output(by_id, link), made[e["id"]], pin)
    for root, link in sorted(graph["root"].items()):
        prop = getattr(unreal.MaterialProperty, ROOT_INPUTS[root])
        lib.connect_material_property(made[link["expression"]], _output(by_id, link), prop)


def _output(by_id, link):
    """An output's name; "" for an expression's only, unnamed output."""
    outputs = by_id[link["expression"]]["outputs"]
    return "" if outputs == ["Output"] else outputs[link["output"]]


# --- The level -----------------------------------------------------------------------------------

def _layout_level():
    level_package = sample.LEVEL.split(".")[0]
    levels = unreal.get_editor_subsystem(unreal.LevelEditorSubsystem)
    actors = unreal.get_editor_subsystem(unreal.EditorActorSubsystem)
    if unreal.EditorAssetLibrary.does_asset_exist(level_package):
        if not levels.load_level(level_package):
            raise RuntimeError("could not load %s" % level_package)
        for actor in actors.get_all_level_actors():
            if not editor.is_landscape(actor):
                actors.destroy_actor(actor)
    elif not levels.new_level(level_package):
        raise RuntimeError("could not make %s" % level_package)
    records = sample.actors(None)
    placed = {r.path: _spawn(actors, r) for r in records}
    refs = editor.References()
    problems = []
    for record in records:
        if not record.blueprint:
            for comp in record.components:
                _apply_component(placed[record.path], comp, refs)
        if tables.VOLUME_KEY in record.extra:
            _apply_volume(placed[record.path], record.extra[tables.VOLUME_KEY])
    for record in records:
        _place(placed[record.path], record, placed)
        if not record.blueprint:
            problems += _check(placed[record.path], record, refs)
    if problems:
        raise RuntimeError("the exporter would read back other values than the layout's:\n" + "\n".join(problems))
    levels.save_current_level()


def _spawn(actors, record):
    if record.blueprint:
        cls = unreal.EditorAssetLibrary.load_blueprint_class(paths.object_path(record.blueprint))
    else:
        cls = getattr(unreal, record.class_path.rsplit(".", 1)[-1], None)
    if cls is None:
        raise RuntimeError("%s: no class %s" % (record.label, record.class_path))
    actor = actors.spawn_actor_from_class(cls, unreal.Vector(*record.transform.translation))
    name = record.path.rsplit(".", 1)[-1]
    try:
        actor.rename(name)
    except Exception as e:  # noqa: BLE001 - the export then names the actor differently; say so
        unreal.log_warning("could not name %s %s (%s); its bundle id will differ" % (actor.get_name(), name, e))
    actor.set_actor_label(record.label)
    actor.set_editor_property("tags", [unreal.Name(t) for t in record.tags])
    if record.folder:
        actor.set_folder_path(unreal.Name(record.folder))
    return actor


def _place(actor, record, placed):
    t = _transform(record.transform)
    if record.parent is None:
        actor.set_actor_transform(t, False, True)
        return
    keep = unreal.AttachmentRule.KEEP_RELATIVE
    actor.attach_to_actor(placed[record.parent], unreal.Name(""), keep, keep, keep, False)
    actor.set_actor_relative_transform(t, False, True)


def _transform(t):
    return unreal.Transform(unreal.Vector(*t.translation), unreal.Quat(*t.rotation).rotator(),
                            unreal.Vector(*t.scale))


def _component(actor, record):
    """The actor's component the layout's `record` describes (a root is found as the root, since
    native actors may name theirs differently); made when the actor lacks it."""
    if record.attach_parent is None:
        root = actor.get_editor_property("root_component")
        if root is not None:
            return root
    found = next((c for c in actor.get_components_by_class(unreal.ActorComponent)
                  if c.get_name() == record.name), None)
    return found if found is not None else _add_component(actor, record)


def _add_component(actor, record):
    sub = unreal.get_engine_subsystem(unreal.SubobjectDataSubsystem)
    lib = unreal.SubobjectDataBlueprintFunctionLibrary
    handles = sub.k2_gather_subobject_data_for_instance(actor)
    cls = getattr(unreal, record.class_path.rsplit(".", 1)[-1])
    handle, fail = sub.add_new_subobject(unreal.AddNewSubobjectParams(parent_handle=handles[0], new_class=cls))
    comp = lib.get_object(lib.get_data(handle))
    if comp is None:
        raise RuntimeError("%s: could not add %s (%s)" % (actor.get_actor_label(), record.name, fail))
    sub.rename_subobject(handle, unreal.Text(record.name))
    return comp


def _apply_component(actor, record, refs):
    comp = _component(actor, record)
    if record.attach_parent is not None and record.relative is not None:
        comp.set_relative_transform(_transform(record.relative), False, True)
    entries = {e.partition("=")[0].replace(".", "_"): e for e in editor.table_for(comp)}
    for key, value in record.properties.items():
        if key == tables.INSTANCES:
            for t in value:
                comp.add_instance(_transform(_trs(t)), world_space=False)
            continue
        if key == tables.POST_PROCESS:
            comp.set_editor_property(key, _post_settings(comp.get_editor_property(key), value))
            continue
        if key not in entries:
            raise RuntimeError("%s.%s: %s is not in the exporter's table" % (actor.get_actor_label(), record.name, key))
        current = editor.read_properties(comp, [entries[key]], refs)
        if key in current and _same(current[key], value):
            continue
        _set(comp, entries[key], value)


def _post_settings(settings, values):
    """`settings` with each of `values` set and its override flag on."""
    for field, value in values.items():
        settings.set_editor_property("override_" + field, True)
        settings.set_editor_property(field, _convert(field, value))
    return settings


def _apply_volume(actor, post):
    for key in tables.POST_VOLUME:
        actor.set_editor_property(key, post[key])
    actor.set_editor_property("settings", _post_settings(actor.get_editor_property("settings"), post["settings"]))


def _trs(t):
    return sample.trs(*t["translation"], q=t["rotation"], s=t["scale"])


def _set(obj, entry, value):
    key, _, method = entry.partition("=")
    json_key = key.replace(".", "_")
    if json_key in DERIVED:
        return
    if method:
        getattr(obj, SETTERS[json_key])(_convert(json_key, value))
    elif key == "override_materials":
        for i, material in enumerate(value):
            obj.set_material(i, _convert(key, material))
    elif key == "static_mesh":
        obj.set_static_mesh(_convert(key, value))
    elif "." in key:
        outer, field = key.split(".", 1)
        struct = obj.get_editor_property(outer)
        struct.set_editor_property(field, _convert(field, value))
        obj.set_editor_property(outer, struct)
    else:
        obj.set_editor_property(key, _convert(key, value))


def _check(actor, record, refs):
    """What the exporter would read differently from the layout, as lines."""
    out = []
    want_post = record.extra.get(tables.VOLUME_KEY)
    if want_post is not None and not _same(editor.read_post_volume(actor, refs), want_post):
        out.append("%s.%s: %r, not %r" % (record.label, tables.VOLUME_KEY,
                                          editor.read_post_volume(actor, refs), want_post))
    for comp_record in record.components:
        comp = _component(actor, comp_record)
        read = editor.component_record(comp, set(), refs).properties
        for key, want in comp_record.properties.items():
            if key not in read or not _same(read[key], want):
                out.append("%s.%s.%s: %r, not %r" % (record.label, comp_record.name, key, read.get(key), want))
    return out


def _same(a, b):
    return canonical.normalize(a) == canonical.normalize(b)


def _convert(key, value):
    """An editor value for the layout's JSON `value` of property `key`."""
    if isinstance(value, str):
        if value.startswith(paths.ENGINE_REF) or value.startswith("/"):
            return _load(value[len(paths.ENGINE_REF):] if value.startswith(paths.ENGINE_REF) else value)
        if key in ENUMS:
            return getattr(getattr(unreal, ENUMS[key]), value)
        return unreal.Name(value) if key in NAMES else value
    if isinstance(value, list):
        if key in STRUCTS:
            return STRUCTS[key](value)
        if key in LIST_STRUCTS:
            return [_struct(LIST_STRUCTS[key], v) for v in value]
        return [_convert(key, v) for v in value]
    return value


def _struct(type_name, fields):
    out = getattr(unreal, type_name)()
    for key, value in fields.items():
        out.set_editor_property(key, _convert(key, value))
    return out


def _load(path):
    asset = unreal.EditorAssetLibrary.load_asset(path)
    if asset is None:
        raise RuntimeError("%s did not load" % path)
    return asset


def main(argv):
    """`build <assets dir>` or `trace <bundle dir>`."""
    if len(argv) != 3 or argv[1] not in ("build", "trace"):
        raise SystemExit("usage: build_sample.py build <assets dir> | trace <bundle dir>")
    if argv[1] == "build":
        build(argv[2])
        write_landscape_maps(os.path.join(unreal.Paths.project_saved_dir(), "Concordia", "Landscape"))
    else:
        pie.record_into_bundle(argv[2], sample.TRACES)


if __name__ == "__main__":
    main(sys.argv)
