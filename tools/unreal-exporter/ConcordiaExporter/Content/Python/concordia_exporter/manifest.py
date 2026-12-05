"""`bundle.json`: what a bundle holds (levels, files with hashes, engine references, skipped
content, asset metadata tags) and which format versions it uses."""

import re

from . import paths

FORMAT = "concordia-ixbundle"
# The bundle layout and its JSON shapes (tools/unreal-exporter/schema/ixbundle-v1.schema.json).
BUNDLE_VERSION = "1.3"  # 1.1 (M5 5.13): asset_tags; 1.2 (M5 5.12): ISM `instances`, timeline key tangents, `oracle/*.trace.json`; 1.3 (M16 16.7c): post-process settings
# The interchange version the level documents use (ADR-0120).
INTERCHANGE_VERSION = "1.0"
EXPORTER_VERSION = "0.1.0"
MODES = ("editor", "commandlet", "synthetic")
# Unreal: left-handed, +Z up, +X forward, centimetres (interchange's IxCoordSys::UNREAL).
UNREAL_COORDINATES = {"handedness": "Left", "up": "PosZ", "forward": "PosX", "meters_per_unit": 0.01}
# GLBs are glTF 2.0: +Y up, +Z front, -X right, metres. Rows map Unreal axes to glTF ones, so a
# glTF position is 0.01 * (-Y, Z, X) of the Unreal one.
GLB_FROM_UNREAL = [[0, -1, 0], [0, 0, 1], [1, 0, 0]]

_SHA256 = re.compile(r"^[0-9a-f]{64}$")


def build_manifest(project, engine_version, mode, levels, files, engine_refs, skipped, asset_tags=()):
    """The manifest, with every list sorted; refuses duplicates, unsafe paths and dangling levels.

    `asset_tags` are `{"object_path", "tags"}` records: an exported asset's metadata tags, kept as
    licence evidence (the importer reports them; nothing here interprets them)."""
    _text(project, "project")
    _text(engine_version, "engine_version")
    if mode not in MODES:
        raise ValueError("mode %r is not one of %s" % (mode, ", ".join(MODES)))
    files = _files(files)
    listed = {f["path"] for f in files}
    return {
        "format": FORMAT,
        "bundle_version": BUNDLE_VERSION,
        "interchange_version": INTERCHANGE_VERSION,
        "exporter": {"name": "ConcordiaExporter", "version": EXPORTER_VERSION, "mode": mode},
        "project": project,
        "engine_version": engine_version,
        "coordinate_system": dict(UNREAL_COORDINATES),
        "glb_from_unreal": [list(r) for r in GLB_FROM_UNREAL],
        "levels": _levels(levels, listed),
        "files": files,
        "engine_refs": _engine_refs(engine_refs),
        "skipped": sorted((_skip(s) for s in skipped), key=lambda s: s["object_path"]),
        "asset_tags": _asset_tags(asset_tags),
    }


def _text(value, what):
    if not isinstance(value, str) or not value.strip():
        raise ValueError("%s must be non-empty text, not %r" % (what, value))


def _files(files):
    out, seen = [], set()
    for f in files:
        path = f.get("path")
        if not paths.is_safe_relative(path):
            raise ValueError("file path %r is not a relative path inside the bundle" % (path,))
        if path in seen:
            raise ValueError("file %s is listed twice" % path)
        if not _SHA256.match(str(f.get("sha256", ""))):
            raise ValueError("file %s: sha256 %r is not 64 lowercase hex digits" % (path, f.get("sha256")))
        if not isinstance(f.get("size"), int) or f["size"] < 0:
            raise ValueError("file %s: size must be a non-negative integer" % path)
        _text(f.get("kind"), "file %s: kind" % path)
        _text(f.get("source"), "file %s: source" % path)
        seen.add(path)
        out.append({k: f[k] for k in ("path", "kind", "sha256", "size", "source")})
    return sorted(out, key=lambda f: f["path"])


def _levels(levels, listed):
    out, names = [], set()
    for level in levels:
        name, file = level.get("name"), level.get("file")
        _text(name, "level name")
        if name in names:
            raise ValueError("level %s is listed twice" % name)
        if file not in listed:
            raise ValueError("level %s: its file %r is not in the bundle" % (name, file))
        names.add(name)
        out.append({"name": name, "object_path": paths.object_path(level["object_path"]),
                    "file": file})
    return sorted(out, key=lambda l: l["name"])


def _engine_refs(refs):
    for ref in refs:
        if paths.origin(ref) != "engine":
            raise ValueError("engine_refs: %r is not engine content" % ref)
    return sorted({paths.object_path(r) for r in refs})


def _skip(entry):
    _text(entry.get("reason"), "skipped reason")
    return {"object_path": paths.object_path(entry["object_path"]), "reason": entry["reason"]}


def _asset_tags(records):
    out, seen = [], set()
    for record in records:
        path = paths.object_path(record.get("object_path"))
        if paths.origin(path) == "engine":
            raise ValueError("asset_tags: %s is engine content, which is never exported" % path)
        if path in seen:
            raise ValueError("asset_tags: %s is listed twice" % path)
        tags = record.get("tags")
        if not isinstance(tags, dict) or not tags:
            raise ValueError("asset_tags: %s has no tags" % path)
        for key, value in tags.items():
            if not isinstance(key, str) or not key or not isinstance(value, str):
                raise ValueError("asset_tags: %s: tag %r = %r must be text with a name" % (path, key, value))
        seen.add(path)
        out.append({"object_path": path, "tags": dict(sorted(tags.items()))})
    return sorted(out, key=lambda r: r["object_path"])
