"""Level documents: one interchange v1 document per level, in Unreal space (cm, Z up,
left-handed), with every actor a node and every component kept raw. Mapping is the Rust
importer's (`concordia-import-unreal`); this only records what the editor holds."""

import math
from dataclasses import dataclass, field
from typing import List, Optional

from . import manifest, paths

ACTOR = "Actor"
ID_PREFIX = "unreal:"


@dataclass
class Trs:
    """A transform as Unreal holds it: translation (cm), rotation quaternion [x, y, z, w], scale."""
    translation: tuple
    rotation: tuple
    scale: tuple


@dataclass
class ComponentRecord:
    """One component: its name, class, attach parent (a component name) and raw properties."""
    name: str
    class_path: str
    attach_parent: Optional[str]
    relative: Optional[Trs]
    properties: dict


@dataclass
class ActorRecord:
    """One actor: its path, label, class, attach parent (an actor path) and components."""
    path: str
    label: str
    class_path: str
    parent: Optional[str]
    transform: Trs
    tags: List[str]
    components: List[ComponentRecord]
    blueprint: Optional[str] = None
    folder: str = ""
    extra: dict = field(default_factory=dict)


@dataclass
class LevelRecord:
    """A level: its name, object path, actors and the bundle files they use (`IxAsset`s)."""
    name: str
    object_path: str
    actors: List[ActorRecord]
    assets: list


def level_document(level, engine_version):
    """The interchange v1 document for `level` (nodes sorted by id)."""
    if not isinstance(engine_version, str) or not engine_version:
        raise ValueError("engine_version must be non-empty text")
    paths.split_object_path(level.object_path)
    actors = {}
    for actor in level.actors:
        if actor.path in actors:
            raise ValueError("actor %s is listed twice" % actor.path)
        actors[actor.path] = actor
    nodes = [_node(a, actors) for a in level.actors]
    return {
        "schema_version": manifest.INTERCHANGE_VERSION,
        "source": {"Unreal": {"engine_version": engine_version}},
        "coordinate_system": dict(manifest.UNREAL_COORDINATES),
        "assets": sorted((_asset(a) for a in level.assets), key=lambda a: a["id"]),
        "scenes": [{
            "id": ID_PREFIX + paths.object_path(level.object_path),
            "name": level.name,
            "nodes": sorted(nodes, key=lambda n: n["id"]),
        }],
    }


def _node(actor, actors):
    if actor.parent is not None and actor.parent not in actors:
        raise ValueError("actor %s: its parent %s is not in the level" % (actor.path, actor.parent))
    node = {
        "id": ID_PREFIX + actor.path,
        "name": actor.label,
        "transform": trs_json(actor.transform, actor.path),
        "tags": [str(t) for t in actor.tags],
        "components": [_actor_component(actor)] + [_component(c, actor.path) for c in actor.components],
    }
    if actor.parent is not None:
        node["parent"] = ID_PREFIX + actor.parent
    return node


def _actor_component(actor):
    raw = {"class": actor.class_path, "blueprint": actor.blueprint, "folder": actor.folder}
    raw.update(actor.extra)
    return {"Unknown": {"source_type": ACTOR, "raw": raw}}


def _component(component, owner):
    where = "%s.%s" % (owner, component.name)
    raw = {
        "name": component.name,
        "class": component.class_path,
        "attach_parent": component.attach_parent,
        "properties": component.properties,
    }
    if component.relative is not None:
        raw["relative_transform"] = trs_json(component.relative, where)
    source_type = component.class_path.rsplit(".", 1)[-1]
    return {"Unknown": {"source_type": source_type, "raw": raw}}


def trs_json(trs, where):
    """`IxTrs` JSON of `trs`; refuses wrong lengths and non-finite numbers."""
    out = {}
    for name, size in (("translation", 3), ("rotation", 4), ("scale", 3)):
        values = getattr(trs, name)
        if len(values) != size or not all(isinstance(v, (int, float)) and math.isfinite(v) for v in values):
            raise ValueError("%s: %s must be %d finite numbers, not %r" % (where, name, size, values))
        out[name] = [float(v) for v in values]
    return out


def _asset(asset):
    if asset.get("kind") not in ("Model", "Image", "Audio", "Font", "Other"):
        raise ValueError("asset %r: kind must be an IxAssetKind" % (asset,))
    if not paths.is_safe_relative(asset.get("path")):
        raise ValueError("asset %r: path must be inside the bundle" % (asset,))
    return {"id": asset["id"], "path": asset["path"], "kind": asset["kind"]}
