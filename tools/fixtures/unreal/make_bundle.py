"""Writes tests/fixtures/unreal/sample.ixbundle, the synthetic Unreal bundle (M5 5.10, D11).

    python3 -I tools/fixtures/unreal/make_bundle.py [<bundle dir>]

`just unreal-bundle` runs it and records the bundle in tests/fixtures/fixtures.lock.ron. CI has no
Unreal editor, so this writes what the exporter plugin would write for a small courtyard, with
the plugin's own writer (`concordia_exporter`: canonical JSON, paths, level documents, materials,
oracle and manifest) and its property tables, so the format can't drift. Binary assets come from
concordia-gen through the `unreal_bundle_build assets` tool. Coordinates are Unreal's: cm, Z up,
left-handed. Everything is deterministic: rerunning gives the same bytes. Our own work, MIT.
"""
import json
import math
import os
import struct
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
sys.path.insert(0, os.path.join(ROOT, "tools", "unreal-exporter", "ConcordiaExporter", "Content", "Python"))

from concordia_exporter import level, materials, oracle, paths, sample, trace  # noqa: E402
from concordia_exporter.bundle import BundleWriter  # noqa: E402
from concordia_exporter.level import LevelRecord, Trs  # noqa: E402
from concordia_exporter.sample import (  # noqa: E402,F401 (the layout, shared with build_sample)
    BP_DOOR, CUBE, IDENTITY_Q, LEVEL, LEVEL_NAME, MATS, MESHES, PROJECT, SOUND, TEXTURES, actor, actor_path,
    actors, component, quat, qmul, ref, trs)

BUNDLE = os.path.join(ROOT, "tests", "fixtures", "unreal", "sample.ixbundle")
ENGINE_VERSION = "5.4"
SOURCE = "synthetic"
CUBE_HALF = 50.0  # the engine's BasicShapes cube is 100 cm

# Metadata tags (M5 5.13): synthetic values on our own pillar, so the licence report's tag
# evidence has a case. No Fab or Epic content: the names and values are made up here.
ASSET_TAGS = [{"object_path": MESHES["SM_Pillar"],
               "tags": {"SourceListing": "Fab synthetic-listing-0001", "Author": "The Concordia authors"}}]


class SyntheticWriter(BundleWriter):
    """The plugin's writer, collecting the `engine_ref:` references every JSON file makes."""

    def __init__(self, root):
        super().__init__(root)
        self.engine_refs = set()

    def write_json(self, rel, value, kind, source):
        _collect_engine_refs(value, self.engine_refs)
        return super().write_json(rel, value, kind, source)


def _collect_engine_refs(value, out):
    if isinstance(value, str) and value.startswith(paths.ENGINE_REF):
        out.add(value[len(paths.ENGINE_REF):])
    elif isinstance(value, dict):
        for v in value.values():
            _collect_engine_refs(v, out)
    elif isinstance(value, (list, tuple)):
        for v in value:
            _collect_engine_refs(v, out)


# --- Maths (Unreal space; quaternions [x, y, z, w]) ----------------------------------------------

def rotate(q, v):
    """`v` rotated by `q`."""
    x, y, z, w = q
    p = qmul(qmul(q, (v[0], v[1], v[2], 0.0)), (-x, -y, -z, w))
    return p[:3]


def apply(t, p):
    """`p` through the transform `t`: scale, then rotation, then translation."""
    scaled = tuple(p[i] * t.scale[i] for i in range(3))
    r = rotate(t.rotation, scaled)
    return tuple(r[i] + t.translation[i] for i in range(3))


def compose(parent, child):
    """`child` (relative to `parent`) in `parent`'s space; `parent`'s scale must be uniform."""
    if len(set(parent.scale)) != 1:
        raise ValueError("compose needs a uniform parent scale, not %r" % (parent.scale,))
    return Trs(apply(parent, child.translation), qmul(parent.rotation, child.rotation),
               tuple(parent.scale[0] * v for v in child.scale))


def corners(lo, hi):
    return [(a, b, c) for a in (lo[0], hi[0]) for b in (lo[1], hi[1]) for c in (lo[2], hi[2])]


def world_box(points):
    lo = [min(p[i] for p in points) for i in range(3)]
    hi = [max(p[i] for p in points) for i in range(3)]
    return lo, hi


# --- GLB bounds ----------------------------------------------------------------------------------

def glb_bounds(data):
    """The Unreal-space (cm) box of a GLB's POSITION accessors (glTF: 0.01 * (-Y, Z, X))."""
    magic, _, _ = struct.unpack_from("<4sII", data, 0)
    length, kind = struct.unpack_from("<I4s", data, 12)
    if magic != b"glTF" or kind != b"JSON":
        raise ValueError("not a GLB")
    gltf = json.loads(data[20:20 + length])
    points = []
    for mesh in gltf["meshes"]:
        for prim in mesh["primitives"]:
            acc = gltf["accessors"][prim["attributes"]["POSITION"]]
            points += corners(acc["min"], acc["max"])
    ue = [(100.0 * z, -100.0 * x, 100.0 * y) for x, y, z in points]
    return world_box(ue)


# --- The landscape ------------------------------------------------------------------------------

def write_landscape(writer):
    """The landscape's maps and its actor record (its dump as the C++ module writes it)."""
    name, source = sample.LANDSCAPE, actor_path(sample.LANDSCAPE)
    h = sample.heights()
    files, layers = {}, []
    for role, suffix, data in sample.landscape_files():
        rel = writer.write_bytes(paths.landscape_path(LEVEL_NAME, name, suffix), data, "landscape", source)
        files[role] = rel
        if role.startswith("weightmap:"):
            layers.append({"name": role.split(":", 1)[1], "weightmap": rel, "format": "r8"})
    quads, zero, per_unit, at = sample.QUADS, sample.HEIGHT_ZERO, sample.HEIGHT_PER_UNIT, sample.LAND_AT
    dump = {"resolution": [quads + 1, quads + 1], "quads": [quads, quads], "heightmap": files["heightmap"],
            "height_format": "r16le", "height_zero": zero, "height_per_unit": per_unit,
            "layers": layers, "material": ref(MATS["M_Landscape"]), "references": [ref(MATS["M_Landscape"])]}
    record = actor(name, "Landscape", at, [], module="Landscape", extra={"landscape": dump})
    assets = [{"id": "%s%s:%s" % (level.ID_PREFIX, source, role), "path": rel, "kind": "Other"}
              for role, rel in files.items()]
    zs = [(v - zero) / per_unit * at.scale[2] for row in h for v in row]
    lo = (at.translation[0], at.translation[1], min(zs))
    hi = (at.translation[0] + quads * at.scale[0], at.translation[1] + quads * at.scale[1], max(zs))
    return record, assets, (lo, hi)


# --- Oracle --------------------------------------------------------------------------------------

def bounds(records, mesh_boxes, landscape_box):
    """World bounds of every actor with a primitive component, as the editor reports them."""
    by_path = {r.path: r for r in records}
    out = []
    for record in records:
        world = world_trs(record, by_path)
        points = []
        for comp in record.components:
            for p in _local_points(comp, mesh_boxes):
                if comp.attach_parent is not None:
                    p = apply(comp.relative, p)
                points.append(apply(world, p))
        if record.extra.get("landscape"):
            points += corners(*landscape_box)
        if points:
            lo, hi = world_box(points)
            out.append(oracle.actor_entry(record.path, record.label,
                                          [(a + b) / 2 for a, b in zip(lo, hi)],
                                          [(b - a) / 2 for a, b in zip(lo, hi)], world))
    return out


def world_trs(record, by_path):
    """An actor's world transform: its own, composed with its attach parents'."""
    if record.parent is None:
        return record.transform
    return compose(world_trs(by_path[record.parent], by_path), record.transform)


def _local_points(comp, mesh_boxes):
    """The corners of a component's box in its own space; an instanced mesh's, through each instance."""
    local = _local_box(comp, mesh_boxes)
    if local is None:
        return []
    instances = comp.properties.get("instances")
    if instances is None:
        return corners(*local)
    return [apply(Trs(tuple(i["translation"]), tuple(i["rotation"]), tuple(i["scale"])), p)
            for i in instances for p in corners(*local)]


def _local_box(comp, mesh_boxes):
    p = comp.properties
    if "static_mesh" in p:
        mesh = p["static_mesh"]
        if mesh == paths.engine_ref(CUBE):
            return (-CUBE_HALF,) * 3, (CUBE_HALF,) * 3
        return mesh_boxes[mesh]
    if "box_extent" in p:
        e = p["box_extent"]
        return tuple(-v for v in e), tuple(e)
    return None


# --- Assets: meshes, textures, materials, Blueprint ----------------------------------------------

def body_setup(trace="CTF_USE_DEFAULT", boxes=(), spheres=(), sphyls=()):
    return {"collision_trace_flag": trace, "boxes": list(boxes), "spheres": list(spheres),
            "sphyls": list(sphyls), "convex": [], "phys_material": None}


BODY_SETUPS = {
    "SM_Ground": body_setup("CTF_USE_COMPLEX_AS_SIMPLE"),
    "SM_Crate": body_setup(boxes=[{"center": [0.0, 0.0, 0.0], "rotation": list(IDENTITY_Q),
                                   "x": 100.0, "y": 100.0, "z": 100.0}]),
    "SM_Door": body_setup(boxes=[{"center": [0.0, 0.0, 0.0], "rotation": list(IDENTITY_Q),
                                  "x": 20.0, "y": 200.0, "z": 260.0}]),
    "SM_Pillar": body_setup(sphyls=[{"center": [0.0, 0.0, 0.0], "rotation": list(IDENTITY_Q),
                                     "radius": 30.0, "length": 240.0}]),
    "SM_Orb": body_setup(spheres=[{"center": [0.0, 0.0, 0.0], "radius": 50.0}]),
}

def write_meshes(writer, files):
    boxes, assets = {}, []
    for name, path in sorted(MESHES.items()):
        data = files[name + ".glb"]
        rel = writer.write_bytes(paths.bundle_path(path, "static_mesh"), data, "static_mesh", path)
        boxes[path] = glb_bounds(data)
        doc = {"kind": "mesh_info", "object_path": path, "glb": rel, "references": [],
               "body_setup": BODY_SETUPS[name]}
        writer.write_json(paths.bundle_path(path, "mesh_info"), doc, "mesh_info", path)
        assets.append({"id": level.ID_PREFIX + path, "path": rel, "kind": "Model"})
    return boxes, assets


def write_textures(writer, files):
    assets = []
    for name, path in sorted(TEXTURES.items()):
        rel = writer.write_bytes(paths.bundle_path(path, "texture"), files[name + ".png"], "texture", path)
        doc = {"kind": "texture_info", "object_path": path, "image": rel,
               "properties": sample.texture_properties(name)}
        writer.write_json(paths.bundle_path(path, "texture_info"), doc, "texture_info", path)
        assets.append({"id": level.ID_PREFIX + path, "path": rel, "kind": "Image"})
    rel = writer.write_bytes(paths.bundle_path(SOUND, "sound"), files["S_Chime.wav"], "sound", SOUND)
    assets.append({"id": level.ID_PREFIX + SOUND, "path": rel, "kind": "Audio"})
    return assets


def write_physical_material(writer):
    doc = {"kind": "physical_material", "object_path": sample.PM_WOOD, "properties": sample.wood_properties()}
    writer.write_json(paths.bundle_path(sample.PM_WOOD, "physical_material"), doc, "physical_material",
                      sample.PM_WOOD)


def write_materials(writer):
    for name, ((graph, references), params) in sorted(sample.material_graphs().items()):
        path = MATS[name]
        doc = materials.material_document(path, "material", sample.OPAQUE, params, graph=graph,
                                          references=[ref(r) for r in references])
        writer.write_json(paths.bundle_path(path, "material"), doc, "material", path)
    instance_props = sample.instance_properties()
    for name, params in sorted(sample.material_instances().items()):
        path = MATS[name]
        doc = materials.material_document(path, "material_instance", instance_props, params,
                                          parent=ref(sample.INSTANCE_PARENT))
        writer.write_json(paths.bundle_path(path, "material_instance"), doc, "material_instance", path)


def pin(name, direction, category, default=None, sub=None, obj=None):
    return {"name": name, "direction": direction, "default": default, "links": [],
            "type": {"category": category, "sub_category": sub, "object": obj, "container": "none"}}


def blueprint_door():
    """BP_Door: the trigger's overlap plays a timeline that swings the door open by OpenAngle."""
    rotator = "/Script/CoreUObject.Rotator"
    nodes = [
        ("K2Node_ComponentBoundEvent_0", "K2Node_ComponentBoundEvent",
         {"parent": "/Script/Engine.PrimitiveComponent", "name": "OnComponentBeginOverlap"},
         {"component": "Trigger"},
         [pin("then", "output", "exec"),
          pin("OtherActor", "output", "object", obj="/Script/Engine.Actor")]),
        ("K2Node_Timeline_0", "K2Node_Timeline", None, {"timeline": "OpenTimeline"},
         [pin("Play", "input", "exec"), pin("Update", "output", "exec"),
          pin("Alpha", "output", "real", sub="float")]),
        ("K2Node_VariableGet_0", "K2Node_VariableGet", {"parent": "self", "name": "OpenAngle"}, {},
         [pin("OpenAngle", "output", "real", sub="double")]),
        ("K2Node_CallFunction_0", "K2Node_CallFunction",
         {"parent": "/Script/Engine.KismetMathLibrary", "name": "Lerp"}, {},
         [pin("A", "input", "real", "0.0", "double"), pin("B", "input", "real", "0.0", "double"),
          pin("Alpha", "input", "real", "0.0", "double"), pin("ReturnValue", "output", "real", sub="double")]),
        ("K2Node_CallFunction_1", "K2Node_CallFunction",
         {"parent": "/Script/Engine.KismetMathLibrary", "name": "MakeRotator"}, {},
         [pin("Roll", "input", "real", "0.0", "double"), pin("Pitch", "input", "real", "0.0", "double"),
          pin("Yaw", "input", "real", "0.0", "double"), pin("ReturnValue", "output", "struct", obj=rotator)]),
        ("K2Node_VariableGet_1", "K2Node_VariableGet", {"parent": "self", "name": "DoorMesh"}, {},
         [pin("DoorMesh", "output", "object", obj="/Script/Engine.StaticMeshComponent")]),
        ("K2Node_CallFunction_2", "K2Node_CallFunction",
         {"parent": "/Script/Engine.SceneComponent", "name": "K2_SetRelativeRotation"}, {},
         [pin("execute", "input", "exec"), pin("then", "output", "exec"),
          pin("self", "input", "object", obj="/Script/Engine.SceneComponent"),
          pin("NewRotation", "input", "struct", "0, 0, 0", obj=rotator),
          pin("bSweep", "input", "bool", "false"), pin("bTeleport", "input", "bool", "false")]),
    ]
    edges = [
        ("K2Node_ComponentBoundEvent_0", "then", "K2Node_Timeline_0", "Play"),
        ("K2Node_Timeline_0", "Update", "K2Node_CallFunction_2", "execute"),
        ("K2Node_Timeline_0", "Alpha", "K2Node_CallFunction_0", "Alpha"),
        ("K2Node_VariableGet_0", "OpenAngle", "K2Node_CallFunction_0", "B"),
        ("K2Node_CallFunction_0", "ReturnValue", "K2Node_CallFunction_1", "Yaw"),
        ("K2Node_CallFunction_1", "ReturnValue", "K2Node_CallFunction_2", "NewRotation"),
        ("K2Node_VariableGet_1", "DoorMesh", "K2Node_CallFunction_2", "self"),
    ]
    graph = []
    for i, (ident, cls, member, extra, pins) in enumerate(nodes):
        node = {"id": ident, "class": cls, "member": member, "position": [i * 300, 0], "pins": pins}
        node.update(extra)
        graph.append(node)
    by_id = {n["id"]: n for n in graph}
    for a, a_pin, b, b_pin in edges:
        _pin(by_id[a], a_pin)["links"].append({"node": b, "pin": b_pin})
        _pin(by_id[b], b_pin)["links"].append({"node": a, "pin": a_pin})
    scene = lambda t: {"translation": list(t), "rotation": list(IDENTITY_Q), "scale": [1.0, 1.0, 1.0]}
    return {
        "parent_class": "/Script/Engine.Actor",
        "generated_class": "/Game/BP_Door.BP_Door_C",
        "components": [
            {"name": "DefaultSceneRoot", "class": "/Script/Engine.SceneComponent", "parent": None,
             "relative_transform": scene((0.0, 0.0, 0.0)), "properties": {}},
            {"name": "DoorMesh", "class": "/Script/Engine.StaticMeshComponent", "parent": "DefaultSceneRoot",
             "relative_transform": scene((0.0, 100.0, 130.0)),
             "properties": {"static_mesh": ref(MESHES["SM_Door"]), "override_materials": [ref(MATS["MI_Door"])]}},
            {"name": "Trigger", "class": "/Script/Engine.BoxComponent", "parent": "DefaultSceneRoot",
             "relative_transform": scene((0.0, 100.0, 100.0)),
             "properties": {"box_extent": [150.0, 150.0, 100.0], "collision_profile_name": "Trigger"}},
        ],
        "variables": [{"name": "OpenAngle", "default": "90.0", "flags": ["instance_editable"],
                       "type": {"category": "real", "sub_category": "double", "object": None,
                                "container": "none"}}],
        "graphs": [{"name": "EventGraph", "kind": "ubergraph", "nodes": graph}],
        "timelines": [{"name": "OpenTimeline", "length": 1.0, "loop": False, "auto_play": False,
                       "tracks": [{"name": "Alpha", "kind": "float",
                                   "keys": [timeline_key(0.0, 0.0), timeline_key(1.0, 1.0)]}]}],
        "references": [ref(MESHES["SM_Door"]), ref(MATS["MI_Door"])],
    }


def timeline_key(time, value, interp="cubic"):
    """A float key as the C++ module dumps an `FRichCurveKey` (flat tangents, value per second)."""
    return {"time": time, "value": value, "interp": interp, "arrive_tangent": 0.0, "leave_tangent": 0.0}


def _pin(node, name):
    return next(p for p in node["pins"] if p["name"] == name)


def write_blueprint(writer):
    dump = blueprint_door()
    references = sorted(set(dump.pop("references")))
    doc = dict(dump, kind="blueprint", object_path=BP_DOOR, references=references)
    writer.write_json(paths.bundle_path(BP_DOOR, "blueprint"), doc, "blueprint", BP_DOOR)


# --- BP_Door's trace (oracle/BP_Door.trace.json), computed from its dump -------------------------
#
# What play-in-editor records (`concordia_exporter.pie`), modelled without an editor:
# - The mover (`sample.DOOR_TRACE`) is at start + velocity · f / hz at the end of tick f, in the
#   door's actor space; the begin-overlap fires on the first frame U >= 1 whose position puts the
#   sphere inside the Trigger box (strictly: touching is not overlapping).
# - The overlap plays the timeline. Its position at frame f is clamp((f - U) / hz, 0, length): 0 on
#   frame U (played after that tick's timeline update), 1/hz one tick later.
# - The graph sets DoorMesh's relative rotation to MakeRotator(yaw = Lerp(0, OpenAngle, Alpha)), so
#   `door` is [0, 0, sin(yaw / 2), cos(yaw / 2)] (yaw in radians, about +Z).
DOOR_TIMELINE, DOOR_TRACK, DOOR_ANGLE = "OpenTimeline", "Alpha", "OpenAngle"
DOOR_TRIGGER = "Trigger"


def curve_value(keys, t):
    """A float track at time `t`: each segment interpolates as its first key says (`cubic`: Hermite
    with the keys' tangents in value per second; `linear`; `constant`), held past the ends."""
    if not keys:
        raise ValueError("a float track needs at least one key")
    if t <= keys[0]["time"]:
        return keys[0]["value"]
    for a, b in zip(keys, keys[1:]):
        if t < b["time"]:
            return _segment(a, b, t)
    return keys[-1]["value"]


def _segment(a, b, t):
    dt = b["time"] - a["time"]
    s = (t - a["time"]) / dt
    interp = a["interp"]
    if interp == "constant":
        return a["value"]
    if interp == "linear":
        return a["value"] + (b["value"] - a["value"]) * s
    if interp != "cubic":
        raise ValueError("key interp %r is not cubic, linear or constant" % (interp,))
    h00, h10 = 2 * s ** 3 - 3 * s ** 2 + 1, s ** 3 - 2 * s ** 2 + s
    h01, h11 = -2 * s ** 3 + 3 * s ** 2, s ** 3 - s ** 2
    return (h00 * a["value"] + h10 * dt * a.get("leave_tangent", 0.0)
            + h01 * b["value"] + h11 * dt * b.get("arrive_tangent", 0.0))


def sphere_overlaps_box(centre, radius, box_centre, extent):
    """Whether a sphere and an axis-aligned box (half size `extent`) overlap (touching does not)."""
    d2 = sum(max(abs(c - b) - e, 0.0) ** 2 for c, b, e in zip(centre, box_centre, extent))
    return d2 < radius * radius


def door_trace(dump):
    """BP_Door's trace document and its overlap frame U, from its Blueprint dump."""
    spec = sample.DOOR_TRACE
    mover = spec.movers[0]
    comps = {c["name"]: c for c in dump["components"]}
    box = comps[DOOR_TRIGGER]
    box_centre, extent = box["relative_transform"]["translation"], box["properties"]["box_extent"]
    u = next(f for f in range(1, spec.frames + 1)
             if sphere_overlaps_box(trace.mover_location(mover, f, spec.hz), mover.radius, box_centre, extent))
    timeline = next(t for t in dump["timelines"] if t["name"] == DOOR_TIMELINE)
    keys = next(k["keys"] for k in timeline["tracks"] if k["name"] == DOOR_TRACK)
    angle = float(next(v["default"] for v in dump["variables"] if v["name"] == DOOR_ANGLE))
    rec = trace.Recorder(spec)
    while not rec.done:
        if rec.frame == u:
            rec.event(spec.events[0].name)
        position = min(max((rec.frame - u) / spec.hz, 0.0), timeline["length"])
        yaw = math.radians(angle * curve_value(keys, position))
        rec.record(lambda: {spec.tracks[0].key: [0.0, 0.0, math.sin(yaw / 2), math.cos(yaw / 2)]})
        rec.advance()
    return rec.document(ENGINE_VERSION), u


def write_door_trace(writer):
    doc, u = door_trace(blueprint_door())
    writer.write_json(trace.trace_path(sample.DOOR_TRACE.name), doc, trace.KIND, BP_DOOR)
    return u


# --- Main ----------------------------------------------------------------------------------------

def generate_assets():
    """The concordia-gen assets, by file name."""
    cargo = os.environ.get("CARGO", "cargo")
    with tempfile.TemporaryDirectory(prefix="ixbundle-assets-") as tmp:
        out = subprocess.run(
            [cargo, "run", "-q", "-p", "concordia-tests", "--bin", "unreal_bundle_build", "--", "assets", tmp],
            cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
        files = {}
        for entry in json.loads(out):
            with open(os.path.join(tmp, entry["path"]), "rb") as f:
                files[entry["path"]] = f.read()
        return files


def main(argv):
    out = os.path.abspath(argv[1]) if len(argv) > 1 else BUNDLE
    files = generate_assets()
    writer = SyntheticWriter(out)
    mesh_boxes, mesh_assets = write_meshes(writer, files)
    other_assets = write_textures(writer, files)
    write_physical_material(writer)
    write_materials(writer)
    write_blueprint(writer)
    overlap = write_door_trace(writer)
    landscape, land_assets, land_box = write_landscape(writer)
    records = actors(landscape)
    doc = level.level_document(LevelRecord(LEVEL_NAME, LEVEL, records, mesh_assets + other_assets + land_assets),
                               ENGINE_VERSION)
    level_file = writer.write_json(paths.bundle_path(LEVEL, "level"), doc, "level", LEVEL)
    writer.write_json(oracle.PATH, oracle.bounds_document({LEVEL_NAME: bounds(records, mesh_boxes, land_box)}),
                      "oracle", SOURCE)
    writer.finish(PROJECT, ENGINE_VERSION, SOURCE, [{"name": LEVEL_NAME, "object_path": LEVEL, "file": level_file}],
                  sorted(writer.engine_refs), [], ASSET_TAGS)
    print("make_bundle: wrote %s (BP_Door overlaps on frame %d)" % (os.path.relpath(out, ROOT), overlap))


if __name__ == "__main__":
    main(sys.argv)
