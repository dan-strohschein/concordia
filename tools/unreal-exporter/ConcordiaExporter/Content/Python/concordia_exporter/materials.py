"""Material documents (`materials/<path>.json`): a material's graph as the C++ module dumps it,
or an instance's parent and parameter values. The Rust importer maps them to Substrate."""

from . import paths

PARAMETER_KINDS = ("scalars", "vectors", "textures", "static_switches")


def material_document(object_path, kind, properties, parameters, parent=None, graph=None,
                      references=()):
    """The document for a material (`graph`) or a material instance (`parent`)."""
    if kind not in ("material", "material_instance"):
        raise ValueError("kind must be material or material_instance, not %r" % (kind,))
    if kind == "material_instance" and not parent:
        raise ValueError("%s: a material instance needs its parent" % object_path)
    if kind == "material" and (parent or graph is None):
        raise ValueError("%s: a material has a graph and no parent" % object_path)
    if set(parameters) != set(PARAMETER_KINDS):
        raise ValueError("%s: parameters must have exactly %s" % (object_path, ", ".join(PARAMETER_KINDS)))
    return {
        "kind": kind,
        "object_path": paths.object_path(object_path),
        "parent": parent,
        "properties": dict(properties),
        "parameters": {k: dict(parameters[k]) for k in PARAMETER_KINDS},
        "graph": graph,
        "references": sorted(set(references)),
    }
