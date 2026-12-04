"""Writes a bundle's files and remembers each one's kind, source and hash for `bundle.json`."""

import hashlib
import json
import os
import shutil

from . import canonical, manifest, paths

MANIFEST = "bundle.json"


class BundleWriter:
    """Files under one bundle folder; `finish` writes the manifest."""

    def __init__(self, root, _reopen=False):
        if not isinstance(root, str) or not root:
            raise ValueError("the bundle folder must be a path")
        self.root = os.path.abspath(root)
        self._files = {}
        self._previous = None
        if not _reopen:
            _prepare(self.root)

    @classmethod
    def reopen(cls, root):
        """A finished bundle, to add files to (`refinish` rewrites its manifest); its listed files
        must still match their hashes."""
        writer = cls(root, _reopen=True)
        try:
            with open(os.path.join(writer.root, MANIFEST), "rb") as f:
                previous = json.loads(f.read().decode("utf-8"))
        except (OSError, ValueError) as e:
            raise ValueError("%s holds no readable %s: %s" % (writer.root, MANIFEST, e)) from e
        for entry in previous.get("files", []):
            writer.adopt(entry["path"], entry["kind"], entry["source"])
            if writer._files[entry["path"]]["sha256"] != entry.get("sha256"):
                raise ValueError("%s changed since the bundle was written" % entry["path"])
        writer._previous = previous
        return writer

    def path(self, rel):
        """The absolute path of bundle file `rel` (its folder is created)."""
        if not paths.is_safe_relative(rel) or rel == MANIFEST:
            raise ValueError("%r is not a bundle file path" % (rel,))
        full = os.path.join(self.root, *rel.split("/"))
        os.makedirs(os.path.dirname(full), exist_ok=True)
        return full

    def write_json(self, rel, value, kind, source):
        """Writes `value` as canonical JSON."""
        return self.write_bytes(rel, canonical.dumps(value).encode("utf-8"), kind, source)

    def write_bytes(self, rel, data, kind, source):
        """Writes `data` to `rel`."""
        with open(self.path(rel), "wb") as f:
            f.write(data)
        return self.adopt(rel, kind, source)

    def adopt(self, rel, kind, source):
        """Records a file something else (the glTF exporter, an asset export task) wrote."""
        if rel in self._files:
            raise ValueError("bundle file %s is written twice" % rel)
        full = self.path(rel)
        if not os.path.isfile(full):
            raise RuntimeError("the export did not write %s" % rel)
        with open(full, "rb") as f:
            data = f.read()
        self._files[rel] = {"path": rel, "kind": kind, "source": source, "size": len(data),
                            "sha256": hashlib.sha256(data).hexdigest()}
        return rel

    def has(self, rel):
        """Whether `rel` has been written."""
        return rel in self._files

    def finish(self, project, engine_version, mode, levels, engine_refs, skipped, asset_tags=()):
        """Writes `bundle.json` and returns the manifest."""
        m = manifest.build_manifest(project, engine_version, mode, levels,
                                    list(self._files.values()), engine_refs, skipped, asset_tags)
        with open(os.path.join(self.root, MANIFEST), "wb") as f:
            f.write(canonical.dumps(m).encode("utf-8"))
        return m


    def refinish(self):
        """Rewrites a reopened bundle's manifest with the files added since."""
        p = self._previous
        if p is None:
            raise RuntimeError("refinish is for bundles opened with BundleWriter.reopen")
        return self.finish(p["project"], p["engine_version"], p["exporter"]["mode"], p["levels"],
                           p["engine_refs"], p["skipped"])


def _prepare(root):
    """An empty folder at `root`; an earlier bundle there is replaced, anything else refused."""
    if os.path.isdir(root) and os.listdir(root):
        if not os.path.isfile(os.path.join(root, MANIFEST)):
            raise ValueError("%s is not empty and holds no %s; refusing to overwrite it" % (root, MANIFEST))
        shutil.rmtree(root)
    os.makedirs(root, exist_ok=True)
