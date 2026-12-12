//! The M5 gate's imports (5.14): a fresh project importing a sample through `import.run` as the
//! gate's agent, on the scene tools' engine ([`SceneBuilder`]), with the private port gate's file
//! hashes ([`port_gate::snapshot`]) and reproducibility verdict ([`port_gate::judge::import`]).
//! Shared by `m5_uv`, `m5_godot_import`, `m5_unreal_import`, `m5_licenses` and `m21_port_gaps`.

use std::path::{Path, PathBuf};

use concordia_testkit::golden::RgbaImage;
use concordia_tests::port_gate::judge::{self, Snapshot};
use concordia_tests::port_gate::snapshot;
use concordia_tests::repo_root;
use concordia_tests::scene_build::SceneBuilder;
use serde_json::{Value, json};

/// The actor every gate call is made as.
pub const ACTOR: &str = "agent:gate";
/// The scene the importing agent works in (an import is a command: it needs an open scene).
const START: &str = "scenes/start.scene.ron";

/// A sample the gate imports: its format, its folder in the repository, and where it goes.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    /// The `import.run` format.
    pub format: &'static str,
    /// The source folder, relative to the repository root.
    pub source: &'static str,
    /// The project folder the import writes (`import.run`'s `dest`).
    pub dest: &'static str,
    /// The project's manifest (the modules its content needs).
    pub manifest: &'static str,
}

/// The Godot sample (5.3), with the modules its level's components need (as 5.8's port project
/// lists them; its particles need the `[vfx]` importer, M11 11.5). Photon GI is off, so
/// view-mode captures taken one after another don't drift (12.6c).
pub const GODOT: Sample = Sample {
    format: "godot",
    source: "examples/godot-sample",
    dest: "imported/sample",
    manifest: "[physics]\n[assets]\n[anim]\n[audio]\n[ui]\n[nav]\n[vfx]\n\n[render]\ngi = \"off\"\n",
};

/// The synthetic Unreal bundle (5.10), with the modules its level's components need.
pub const UNREAL: Sample = Sample {
    format: "unreal",
    source: "tests/fixtures/unreal/sample.ixbundle",
    dest: "imported/courtyard",
    manifest: "[physics]\n[assets]\n[audio]\n[render]\n",
};

/// A fresh project for one sample, an engine on it acting as [`ACTOR`], the start scene open.
pub struct ImportGate {
    /// The sample.
    pub sample: Sample,
    source: PathBuf,
    dir: tempfile::TempDir,
    /// The engine.
    pub b: SceneBuilder,
}

impl ImportGate {
    /// A fresh project for `sample` with its start scene saved and open.
    pub fn new(sample: Sample) -> Self {
        Self::from_dir(sample, repo_root().join(sample.source))
    }

    /// [`ImportGate::new`] importing from `source` instead of the sample's folder (a project the
    /// gate assembled: M21's fixture reuses other fixtures' files).
    pub fn from_dir(sample: Sample, source: PathBuf) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), sample.manifest).unwrap();
        let mut b = SceneBuilder::open(dir.path(), ACTOR, "m5-gate")
            .unwrap_or_else(|e| panic!("opening the gate's project: {e}"));
        b.fresh(START, "Start").unwrap();
        b.save().unwrap();
        Self {
            sample,
            source,
            dir,
            b,
        }
    }

    /// The project's folder.
    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// The sample's source folder.
    pub fn source(&self) -> PathBuf {
        self.source.clone()
    }

    /// Calls `method`, panicking with its error.
    pub fn ok(&mut self, method: &str, params: Value) -> Value {
        self.b
            .call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e}"))
    }

    /// `import.run` of the sample as [`ACTOR`]; its result.
    pub fn import(&mut self) -> Value {
        let source = self.source();
        let Sample { format, dest, .. } = self.sample;
        self.ok(
            "import.run",
            json!({"format": format, "source": source.to_str().unwrap(), "dest": dest, "actor": ACTOR}),
        )
    }

    /// Every file under `dir` (project-relative), hashed.
    pub fn files(&self, dir: &str) -> Snapshot {
        let (files, unreadable) = snapshot(self.root(), dir);
        assert!(unreadable.is_empty(), "{unreadable:?}");
        files
    }

    /// The text of project file `rel`.
    pub fn read(&self, rel: &str) -> String {
        let path = self.root().join(rel);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// The text of `<dest>/<name>`, with the machine's paths (the repository, the project) named
    /// `[repo]` and `[project]` so it can be snapshotted.
    pub fn read_written(&self, name: &str) -> String {
        let text = self.read(&format!("{}/{name}", self.sample.dest));
        let repo = repo_root().canonicalize().unwrap();
        let project = self.root().canonicalize().unwrap();
        text.replace(repo.to_str().unwrap(), "[repo]")
            .replace(project.to_str().unwrap(), "[project]")
            .replace(self.root().to_str().unwrap(), "[project]")
    }

    /// The transaction history's commits.
    pub fn commits(&mut self) -> Vec<Value> {
        self.ok("txn.history", json!({}))["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "commit")
            .cloned()
            .collect()
    }

    /// Item 2's transaction checks: one `import.run` is one commit by [`ACTOR`] that undo removes
    /// and redo writes back byte for byte, and a second import changes nothing. The files the
    /// import wrote (under `dest` and the translation units under `port`).
    pub fn assert_one_undoable_reproducible_import(&mut self) -> Snapshot {
        let dest = self.sample.dest;
        let before = self.written();
        let committed = self.commits().len();
        let run = self.import();
        assert_eq!(run["entries"]["blocked"], 0, "{run:#}");
        assert!(run["files_written"].as_u64().unwrap() > 0, "{run:#}");
        let commits = self.commits();
        assert_eq!(
            commits.len(),
            committed + 1,
            "one transaction: {commits:#?}"
        );
        let last = commits.last().unwrap();
        assert_eq!(
            (last["actor"].as_str(), last["label"].as_str()),
            (Some(ACTOR), Some("import.run")),
            "{last:#}"
        );
        let after = self.written();

        let again = self.import();
        assert_eq!(again["files_written"], 0, "{again:#}");
        let blocked = u32::try_from(again["entries"]["blocked"].as_u64().unwrap()).unwrap();
        let problems = judge::import(dest, &after, &self.written(), blocked);
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(
            self.commits().len(),
            committed + 1,
            "nothing to commit again"
        );

        self.ok("txn.undo", json!({"actor": ACTOR}));
        assert_eq!(
            self.written(),
            before,
            "undo removes every file the import wrote"
        );
        self.ok("txn.redo", json!({"actor": ACTOR}));
        assert_eq!(self.written(), after, "redo writes them back byte for byte");
        after
    }

    /// The files an import writes: everything under `dest`, and the translation units.
    fn written(&self) -> Snapshot {
        let mut files = self.files(self.sample.dest);
        files.extend(self.files("port"));
        files
    }

    /// Opens the imported scene `path`, saving the start scene first (`import.run` leaves the
    /// scene the agent worked in with unsaved changes).
    pub fn open(&mut self, path: &str) {
        self.b.save().unwrap();
        self.ok("scene.open", json!({"path": path}));
    }

    /// The id of the camera named `name` in the open scene, or of its only camera.
    pub fn camera(&mut self, name: Option<&str>) -> Value {
        let rows = self.b.rows(&["Camera", "Name"]).unwrap();
        let found: Vec<&Value> = rows
            .iter()
            .filter(|r| name.is_none_or(|n| r["components"]["Name"] == n))
            .collect();
        assert_eq!(found.len(), 1, "one camera named {name:?}: {rows:#?}");
        found[0]["id"].clone()
    }

    /// [`ImportGate::capture`] from `view` (a `concordia_render::View`) instead of a camera.
    pub fn capture_view(&mut self, view: &Value, (width, height): (u32, u32)) -> Option<RgbaImage> {
        self.shot(json!({"view": view, "width": width, "height": height}))
    }

    /// `capture.screenshot` of `width` × `height` through camera `camera` (an entity id) in
    /// `view_mode` (None: lit); None with no GPU here (allowed unless `CONCORDIA_REQUIRE_GPU=1`).
    pub fn capture(
        &mut self,
        camera: &Value,
        (width, height): (u32, u32),
        view_mode: Option<&str>,
    ) -> Option<RgbaImage> {
        let mut params = json!({"camera": camera, "width": width, "height": height});
        if let Some(mode) = view_mode {
            params["view_mode"] = json!(mode);
        }
        self.shot(params)
    }

    /// `capture.screenshot` with `params`; None with no GPU here.
    fn shot(&mut self, params: Value) -> Option<RgbaImage> {
        match self.b.screenshot(params) {
            Ok(image) => Some(image),
            Err(e) if e.to_string().contains("GpuUnavailable") => {
                assert!(
                    !concordia_testkit::gpu_required(),
                    "capture failed on a required GPU: {e}"
                );
                None
            }
            Err(e) => panic!("capture.screenshot: {e}"),
        }
    }
}

/// Checks each `(name, image)` against golden `suite/name` on this machine's backend, then fails
/// naming every mismatch (the actuals are written under `target/golden-failures/<suite>/`).
pub fn assert_goldens(suite: &str, images: &[(&str, RgbaImage)]) {
    let backend = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    let store = concordia_testkit::golden::Golden::from_env();
    let failed: Vec<String> = images
        .iter()
        .filter_map(|(name, image)| {
            store
                .check_on(Some(backend), suite, name, image)
                .err()
                .map(|e| format!("{suite}/{name} on {backend:?}: {e}"))
        })
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
