"""The bundle manifest (`bundle.json`)."""

import json

import pytest

from concordia_exporter import canonical, manifest


def _file(path, kind="level", source="/Game/X.X"):
    return {"path": path, "kind": kind, "sha256": "0" * 64, "size": 1, "source": source}


def _build(levels, files, refs=(), skipped=(), asset_tags=()):
    return manifest.build_manifest(
        project="Sample", engine_version="5.4.4", mode="editor", levels=levels, files=files,
        engine_refs=list(refs), skipped=list(skipped), asset_tags=list(asset_tags))


def test_manifest_writer_sorts_and_versions():
    levels = [
        {"name": "Yard", "object_path": "/Game/Yard.Yard", "file": "levels/Yard.level.json"},
        {"name": "Atrium", "object_path": "/Game/Atrium.Atrium", "file": "levels/Atrium.level.json"},
    ]
    files = [_file("levels/Yard.level.json"), _file("meshes/A.glb", "static_mesh", "/Game/A.A"),
             _file("levels/Atrium.level.json")]
    refs = ["/Engine/B.B", "/Engine/A.A", "/Engine/B.B"]
    skipped = [{"object_path": "/P/Z.Z", "reason": "plugin"}, {"object_path": "/P/A.A", "reason": "plugin"}]
    m = _build(levels, files, refs, skipped)
    assert m["format"] == "concordia-ixbundle"
    assert m["bundle_version"] == manifest.BUNDLE_VERSION == "1.2"
    assert m["interchange_version"] == manifest.INTERCHANGE_VERSION == "1.0"
    assert m["exporter"] == {"name": "ConcordiaExporter", "version": manifest.EXPORTER_VERSION,
                             "mode": "editor"}
    assert m["coordinate_system"] == {"handedness": "Left", "up": "PosZ", "forward": "PosX",
                                      "meters_per_unit": 0.01}
    assert [l["name"] for l in m["levels"]] == ["Atrium", "Yard"]
    assert [f["path"] for f in m["files"]] == sorted(f["path"] for f in files)
    assert m["engine_refs"] == ["/Engine/A.A", "/Engine/B.B"]
    assert [s["object_path"] for s in m["skipped"]] == ["/P/A.A", "/P/Z.Z"]
    again = _build(list(reversed(levels)), list(reversed(files)), list(reversed(refs)),
                   list(reversed(skipped)))
    assert canonical.dumps(again) == canonical.dumps(m)
    assert json.loads(canonical.dumps(m)) == m


def test_manifest_refuses_inconsistent_input():
    level = {"name": "Yard", "object_path": "/Game/Yard.Yard", "file": "levels/Yard.level.json"}
    with pytest.raises(ValueError, match="twice"):
        _build([level], [_file("levels/Yard.level.json"), _file("levels/Yard.level.json")])
    with pytest.raises(ValueError, match="not in the bundle"):
        _build([level], [])
    with pytest.raises(ValueError, match="path"):
        _build([level], [_file("levels/Yard.level.json"), _file("../escape.json")])
    with pytest.raises(ValueError, match="sha256"):
        _build([level], [dict(_file("levels/Yard.level.json"), sha256="xyz")])
    with pytest.raises(ValueError, match="engine"):
        _build([level], [_file("levels/Yard.level.json")], refs=["/Game/NotEngine.NotEngine"])
    with pytest.raises(ValueError, match="mode"):
        manifest.build_manifest(project="P", engine_version="5.4", mode="magic", levels=[level],
                                files=[_file("levels/Yard.level.json")], engine_refs=[], skipped=[])


def test_manifest_lists_asset_tags_sorted_and_validated():
    level = {"name": "Yard", "object_path": "/Game/Yard.Yard", "file": "levels/Yard.level.json"}
    files = [_file("levels/Yard.level.json")]
    tags = [{"object_path": "/Game/B.B", "tags": {"Z": "1", "A": "2"}},
            {"object_path": "/Game/A.A", "tags": {"K": "v"}}]
    m = _build([level], files, asset_tags=tags)
    assert [t["object_path"] for t in m["asset_tags"]] == ["/Game/A.A", "/Game/B.B"]
    assert list(m["asset_tags"][1]["tags"]) == ["A", "Z"]
    assert _build([level], files)["asset_tags"] == []
    for bad, match in [([{"object_path": "/Engine/A.A", "tags": {"K": "v"}}], "engine"),
                       ([{"object_path": "/Game/A.A", "tags": {"K": 1}}], "text"),
                       ([{"object_path": "/Game/A.A", "tags": {"": "v"}}], "text"),
                       ([{"object_path": "/Game/A.A", "tags": {}}], "no tags"),
                       (tags + tags[:1], "twice")]:
        with pytest.raises(ValueError, match=match):
            _build([level], files, asset_tags=bad)
