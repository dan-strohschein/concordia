"""The oracle (`oracle/bounds.json`): every actor's world bounds and transform as the editor
measures them, in Unreal space (cm). The importer's bounds test compares against it."""

from . import level

PATH = "oracle/bounds.json"


def actor_entry(actor_path, label, origin, extent, world):
    """One actor's bounds: centre and half size (cm), and its world `Trs`."""
    for name, value in (("origin", origin), ("extent", extent)):
        if len(value) != 3:
            raise ValueError("%s: %s must have 3 numbers" % (actor_path, name))
    if any(e < 0 for e in extent):
        raise ValueError("%s: extent must not be negative" % actor_path)
    return {"id": level.ID_PREFIX + actor_path, "name": label, "origin": list(origin),
            "extent": list(extent), "world_transform": level.trs_json(world, actor_path)}


def bounds_document(levels):
    """The document for `{level name: [actor entries]}`; levels and actors sorted."""
    return {
        "kind": "bounds", "units": "cm", "space": "unreal_world",
        "levels": [{"level": name, "actors": sorted(actors, key=lambda a: a["id"])}
                   for name, actors in sorted(levels.items())],
    }
