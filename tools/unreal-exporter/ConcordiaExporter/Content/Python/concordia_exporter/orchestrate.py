"""The export: levels, then every asset they reach, then the oracle and the manifest.

    import concordia_exporter.orchestrate as o
    o.export_levels(["/Game/Maps/Courtyard"], "/path/Out.ixbundle")
"""

import json
import os

import unreal

from . import editor, gltf, level, materials, oracle, paths
from .tables import INSTANCE_PROPS, MATERIAL_PROPS, PHYSICAL_PROPS, TEXTURE_PROPS
from .bundle import BundleWriter

# IxAssetKind of each binary file kind.
IX_KIND = {"static_mesh": "Model", "skeletal_mesh": "Model", "animation": "Model",
           "texture": "Image", "sound": "Audio", "landscape": "Other"}


def export_levels(level_paths, out_dir, project=None, include_plugins=(), mode="editor"):
    """Exports `level_paths` and everything they use into the bundle folder `out_dir`."""
    if not level_paths:
        raise ValueError("no levels to export")
    writer = BundleWriter(out_dir)
    refs = editor.References(include_plugins)
    assets = AssetExporter(writer, refs)
    engine_version = unreal.SystemLibrary.get_engine_version()
    levels, bounds = [], {}
    for path in level_paths:
        levels.append(_export_level(paths.object_path(path), engine_version, writer, refs, assets,
                                    bounds))
    writer.write_json(oracle.PATH, oracle.bounds_document(bounds), "oracle", "editor")
    return writer.finish(project or unreal.SystemLibrary.get_game_name(), engine_version, mode,
                         levels, sorted(refs.engine_refs), refs.skipped_list(), assets.tag_list())


def _export_level(object_path, engine_version, writer, refs, assets, bounds):
    package = object_path.split(".")[0]
    name = paths.split_object_path(object_path)[2]
    if not unreal.get_editor_subsystem(unreal.LevelEditorSubsystem).load_level(package):
        raise RuntimeError("could not load level %s" % package)
    actors = sorted(unreal.get_editor_subsystem(unreal.EditorActorSubsystem).get_all_level_actors(),
                    key=lambda a: a.get_path_name())
    refs.push()
    records, files = [], []
    for actor in actors:
        record = editor.actor_record(actor, refs)
        if editor.is_landscape(actor):
            record.extra["landscape"], made = _export_landscape(actor, name, writer, refs)
            files += made
        records.append(record)
    for path, obj in sorted(refs.pop().items()):
        files += assets.export(path, obj)
    rel = paths.bundle_path(object_path, "level")
    record = level.LevelRecord(name, object_path, records, _ix_assets(files))
    writer.write_json(rel, level.level_document(record, engine_version), "level", object_path)
    bounds[name] = _bounds(actors)
    return {"name": name, "object_path": object_path, "file": rel}


def _ix_assets(files):
    unique = {rel: (kind, ident) for rel, kind, ident in files}
    return [{"id": ident, "path": rel, "kind": kind} for rel, (kind, ident) in sorted(unique.items())]


def _bounds(actors):
    out = []
    for actor in actors:
        origin, extent = editor.actor_bounds(actor)
        if any(e > 0 for e in extent):
            out.append(oracle.actor_entry(actor.get_path_name(), actor.get_actor_label(), origin,
                                          extent, editor.trs_of_transform(actor.get_actor_transform())))
    return out


def _export_landscape(actor, level_name, writer, refs):
    """The C++ module writes the height and weight maps; they are checked and recorded here."""
    name = actor.get_name()
    directory = os.path.dirname(writer.path(paths.landscape_path(level_name, name, "height.r16")))
    dump = _json_object(unreal.ConcordiaExportLibrary.export_landscape(actor, directory), name)
    dump["references"] = resolve_references(dump, refs)
    source = actor.get_path_name()
    files = []

    def adopt(file_name, role):
        if not isinstance(file_name, str) or not file_name.startswith(name + "."):
            raise RuntimeError("landscape %s: unexpected file %r" % (name, file_name))
        rel = paths.landscape_path(level_name, name, file_name[len(name) + 1:])
        writer.adopt(rel, "landscape", source)
        files.append((rel, IX_KIND["landscape"], "%s%s:%s" % (level.ID_PREFIX, source, role)))
        return rel

    dump["heightmap"] = adopt(dump.get("heightmap"), "heightmap")
    for layer in dump.get("layers", []):
        layer["weightmap"] = adopt(layer.get("weightmap"), "weightmap:" + str(layer.get("name")))
    return dump, files


def _json_object(text, what):
    value = json.loads(text)
    if not isinstance(value, dict):
        raise RuntimeError("%s: the C++ dump is not a JSON object" % what)
    if "error" in value:
        raise RuntimeError("%s: %s" % (what, value["error"]))
    return value


class AssetExporter:
    """Writes each referenced asset once, then what it references in turn."""

    def __init__(self, writer, refs):
        self.writer, self.refs = writer, refs
        self._done = {}
        self._tags = {}

    def tag_list(self):
        """`asset_tags` for the manifest: the metadata tags of every exported asset that has any."""
        return [{"object_path": p, "tags": t} for p, t in sorted(self._tags.items())]

    def export(self, path, obj):
        """The binary files (`(rel, IxAssetKind, id)`) of `obj` and everything it reaches."""
        if path in self._done:
            return self._done[path]
        self._done[path] = []
        kind = paths.KIND_OF_CLASS.get(obj.get_class().get_name())
        if kind is None:
            self.refs.skip(path, "no exporter for class %s" % obj.get_class().get_name())
            return []
        tags = editor.metadata_tags(obj)
        if tags:
            self._tags[path] = tags
        self.refs.push()
        files = getattr(self, "_" + kind)(path, obj, kind)
        for dep_path, dep in sorted(self.refs.pop().items()):
            files = files + self.export(dep_path, dep)
        self._done[path] = files
        return files

    def _binary(self, path, obj, kind, write):
        rel = paths.bundle_path(path, kind)
        write(obj, self.writer.path(rel))
        self.writer.adopt(rel, kind, path)
        return [(rel, IX_KIND[kind], level.ID_PREFIX + path)]

    def _static_mesh(self, path, obj, kind):
        files = self._binary(path, obj, kind, gltf.export_glb)
        dump = _json_object(unreal.ConcordiaExportLibrary.dump_body_setup(obj), path)
        doc = {"kind": "mesh_info", "object_path": path, "glb": files[0][0],
               "references": resolve_references(dump, self.refs), "body_setup": dump}
        self.writer.write_json(paths.bundle_path(path, "mesh_info"), doc, "mesh_info", path)
        return files

    def _skeletal_mesh(self, path, obj, kind):
        return self._binary(path, obj, kind, gltf.export_glb)

    def _animation(self, path, obj, kind):
        return self._binary(path, obj, kind, gltf.export_glb)

    def _sound(self, path, obj, kind):
        return self._binary(path, obj, kind, gltf.export_file)

    def _texture(self, path, obj, kind):
        files = self._binary(path, obj, kind, gltf.export_file)
        doc = {"kind": "texture_info", "object_path": path, "image": files[0][0],
               "properties": editor.read_properties(obj, TEXTURE_PROPS, self.refs)}
        self.writer.write_json(paths.bundle_path(path, "texture_info"), doc, "texture_info", path)
        return files

    def _physical_material(self, path, obj, kind):
        doc = {"kind": kind, "object_path": path,
               "properties": editor.read_properties(obj, PHYSICAL_PROPS, self.refs)}
        self.writer.write_json(paths.bundle_path(path, kind), doc, kind, path)
        return []

    def _blueprint(self, path, obj, kind):
        dump = _json_object(unreal.ConcordiaExportLibrary.dump_blueprint(obj), path)
        references = resolve_references(dump, self.refs)
        doc = dict(dump, kind=kind, object_path=path, references=references)
        self.writer.write_json(paths.bundle_path(path, kind), doc, kind, path)
        return []

    def _material(self, path, obj, kind):
        graph = _json_object(unreal.ConcordiaExportLibrary.dump_material_graph(obj), path)
        doc = materials.material_document(
            path, kind, editor.read_properties(obj, MATERIAL_PROPS, self.refs),
            self._parameters(obj, "default"), graph=graph, references=resolve_references(graph, self.refs))
        self.writer.write_json(paths.bundle_path(path, kind), doc, kind, path)
        return []

    def _material_instance(self, path, obj, kind):
        parent = editor.to_json(obj.get_editor_property("parent"), self.refs)
        doc = materials.material_document(
            path, kind, editor.read_properties(obj, INSTANCE_PROPS, self.refs),
            self._parameters(obj, "instance"), parent=parent)
        self.writer.write_json(paths.bundle_path(path, kind), doc, kind, path)
        return []

    def _parameters(self, obj, which):
        """Parameter values: a material's defaults, or an instance's values (its own or inherited)."""
        lib = unreal.MaterialEditingLibrary
        out = {}
        for kind, names, getter in (("scalars", "scalar", "scalar"), ("vectors", "vector", "vector"),
                                    ("textures", "texture", "texture"),
                                    ("static_switches", "static_switch", "static_switch")):
            get = getattr(lib, "get_material_%s_%s_parameter_value" % (which, getter))
            out[kind] = {str(n): editor.to_json(get(obj, n), self.refs)
                         for n in getattr(lib, "get_%s_parameter_names" % names)(obj)}
        return out


def resolve_references(dump, refs):
    """Pops a C++ dump's `references` (object paths) and queues them for export; their JSON texts."""
    out = []
    for ref in dump.pop("references", []):
        if paths.origin(ref) == "engine":
            refs.engine_refs.add(paths.object_path(ref))
            out.append(paths.engine_ref(ref))
            continue
        asset = unreal.load_asset(ref)
        if asset is None:
            refs.skip(ref, "referenced by a dump but could not be loaded")
            out.append(paths.object_path(ref))
        else:
            out.append(refs.reference(asset))
    return sorted(set(out))
