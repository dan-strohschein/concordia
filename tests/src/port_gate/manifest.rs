//! `port/gate.ron`: what the private gate expects of the port, kept in the port project so no
//! name, path or number of the game is in this repository.

use std::path::{Component, Path};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The manifest version this harness reads.
pub const VERSION: u32 = 1;
/// Where the port project keeps its goldens (`<suite>/<name>.png`, `<suite>/tolerances.ron`).
pub const GOLDEN_ROOT: &str = "tests/golden";
/// The largest capture side `capture.screenshot` takes.
const MAX_SIDE: u32 = 8192;

/// The gate's expectations (version 1); every path is relative to the port project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GateManifest {
    /// Format version (1).
    pub version: u32,
    /// The level's scene, opened before every replay.
    pub scene: String,
    /// The slice manifest (`entries`: `res://` scenes and scripts) whose closure must be verified.
    pub slice: String,
    /// The reproducible import.
    pub import: ImportExpect,
    /// The oracle suites' runs.
    pub oracle: OracleExpect,
    /// The scripted playthrough and its replay.
    pub playthrough: PlaythroughExpect,
    /// The golden screenshots taken during the replay.
    pub goldens: GoldensExpect,
}

/// The import the port project commits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportExpect {
    /// The `import.run` format ("godot").
    pub format: String,
    /// The folder the committed import is under (`import.run`'s `dest`).
    pub dest: String,
}

/// The oracle suites, run with `cargo nextest run` in the port project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct OracleExpect {
    /// Each run (e.g. the native build, then the WASM one); all must be green.
    pub runs: Vec<OracleRun>,
}

/// One `cargo nextest run` of oracle suites.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct OracleRun {
    /// A name for the report.
    pub name: String,
    /// Arguments after `cargo nextest run --manifest-path <port>/Cargo.toml`.
    pub args: Vec<String>,
}

/// The headless playthrough: a playtest whose assertions run over the recorded replay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PlaythroughExpect {
    /// The `.playtest.ron` (its `replay` must name `replay`).
    pub playtest: String,
    /// The recorded `.replay.ron`.
    pub replay: String,
    /// Job thread counts to replay at: 1 and at least one more.
    pub threads: Vec<u32>,
}

/// The goldens: shots of the replayed world at pinned ticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GoldensExpect {
    /// The suite under the port project's `tests/golden`.
    pub suite: String,
    /// The shots.
    pub shots: Vec<Shot>,
}

/// One golden: the play world after `tick` ticks of the replay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    /// The golden's name (`<suite>/<name>.png`).
    pub name: String,
    /// Ticks of the replay run before the capture.
    pub tick: u64,
    /// The camera entity (id or name); default: the highest-priority camera.
    #[serde(default)]
    pub camera: Option<String>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl GateManifest {
    /// Parses and validates a manifest.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let manifest: Self =
            concordia_scene::read_document(text).map_err(|e| format!("port/gate.ron: {e}"))?;
        manifest
            .validate()
            .map_err(|e| format!("port/gate.ron: {e}"))?;
        Ok(manifest)
    }

    /// Every field the gate relies on, checked; the first problem is returned.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!(
                "version {} is not {VERSION}, the version this harness reads",
                self.version
            ));
        }
        for (field, path) in self.paths() {
            relative(field, path)?;
        }
        plain("import.format", &self.import.format)?;
        self.validate_oracle()?;
        self.validate_threads()?;
        self.validate_goldens()
    }

    /// Every project-relative path, with its field.
    fn paths(&self) -> [(&'static str, &str); 5] {
        [
            ("scene", &self.scene),
            ("slice", &self.slice),
            ("import.dest", &self.import.dest),
            ("playthrough.playtest", &self.playthrough.playtest),
            ("playthrough.replay", &self.playthrough.replay),
        ]
    }

    fn validate_oracle(&self) -> Result<(), String> {
        if self.oracle.runs.is_empty() {
            return Err("oracle.runs is empty: list at least one run of the oracle suites".into());
        }
        for (i, run) in self.oracle.runs.iter().enumerate() {
            plain(&format!("oracle.runs[{i}].name"), &run.name)?;
        }
        Ok(())
    }

    fn validate_threads(&self) -> Result<(), String> {
        let threads = &self.playthrough.threads;
        let mut sorted = threads.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != threads.len() || sorted.first() != Some(&1) || sorted.len() < 2 {
            return Err(format!(
                "playthrough.threads {threads:?} must hold 1 and at least one more count, once each"
            ));
        }
        Ok(())
    }

    fn validate_goldens(&self) -> Result<(), String> {
        plain("goldens.suite", &self.goldens.suite)?;
        if self.goldens.shots.is_empty() {
            return Err("goldens.shots is empty: list at least one shot".into());
        }
        for (i, shot) in self.goldens.shots.iter().enumerate() {
            let at = format!("goldens.shots[{i}]");
            file_safe(&format!("{at}.name"), &shot.name)?;
            if shot.tick == 0 {
                return Err(format!("{at}.tick must be at least 1"));
            }
            for (side, value) in [("width", shot.width), ("height", shot.height)] {
                if !(1..=MAX_SIDE).contains(&value) {
                    return Err(format!("{at}.{side} {value} is not in 1..={MAX_SIDE}"));
                }
            }
        }
        let mut names: Vec<&str> = self.goldens.shots.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        match names.windows(2).find(|w| w[0] == w[1]) {
            Some(w) => Err(format!("goldens.shots names {:?} twice", w[0])),
            None => Ok(()),
        }
    }
}

/// A path to something inside the project: relative, without `..`, naming more than the root.
fn relative(field: &str, path: &str) -> Result<(), String> {
    let components: Vec<Component> = Path::new(path).components().collect();
    let inside = components.iter().any(|c| matches!(c, Component::Normal(_)))
        && components
            .iter()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    match inside {
        true => Ok(()),
        false => Err(format!(
            "{field} {path:?} must be a non-empty path inside the port project"
        )),
    }
}

/// A non-empty name that is a single file name.
fn plain(field: &str, name: &str) -> Result<(), String> {
    let ok = !name.trim().is_empty() && !name.contains(['/', '\\']) && name != "." && name != "..";
    match ok {
        true => Ok(()),
        false => Err(format!("{field} {name:?} must be a plain, non-empty name")),
    }
}

/// A name safe in any file system: ASCII letters, digits, `_`, `-` and `.`, not starting with `.`.
fn file_safe(field: &str, name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    match ok {
        true => Ok(()),
        false => Err(format!(
            "{field} {name:?} must use only ASCII letters, digits, `_`, `-` and `.`, and not start with `.`"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"(
        version: 1,
        scene: "scenes/level.scene.ron",
        slice: "port/slice.ron",
        import: (format: "godot", dest: "imported"),
        oracle: (runs: [
            (name: "native", args: ["--workspace"]),
            (name: "wasm", args: ["--workspace", "--features", "wasm"]),
        ]),
        playthrough: (
            playtest: "tests/playtests/level.playtest.ron",
            replay: "tests/replays/level.replay.ron",
            threads: [1, 8],
        ),
        goldens: (suite: "level", shots: [
            (name: "start", tick: 1, width: 1280, height: 720),
            (name: "combat", tick: 900, camera: Some("Camera"), width: 1280, height: 720),
        ]),
    )"#;

    fn sample() -> GateManifest {
        GateManifest::from_text(SAMPLE).unwrap()
    }

    fn refused(edit: impl FnOnce(&mut GateManifest), needle: &str) {
        let mut m = sample();
        edit(&mut m);
        let err = m.validate().unwrap_err();
        assert!(err.contains(needle), "{needle:?} missing from {err}");
    }

    #[test]
    fn a_complete_manifest_reads() {
        let m = sample();
        assert_eq!(m.oracle.runs.len(), 2);
        assert_eq!(m.playthrough.threads, [1, 8]);
        assert_eq!(m.goldens.shots[1].camera.as_deref(), Some("Camera"));
        assert_eq!(m.goldens.shots[0].camera, None);
    }

    /// The guide's example manifest reads, so the guide can't drift from the format.
    #[test]
    fn the_guides_example_reads() {
        let guide = crate::read_repo_file("docs/guides/porting-from-godot.md");
        let section = guide
            .split_once("## The private port gate")
            .expect("the guide has the section")
            .1;
        let example = section
            .split_once("```ron\n")
            .and_then(|(_, rest)| rest.split_once("```"))
            .expect("the section has a RON example")
            .0;
        let m = GateManifest::from_text(example).unwrap();
        assert_eq!(m.goldens.shots.len(), 2);
    }

    #[test]
    fn unknown_fields_and_versions_are_refused() {
        let err = GateManifest::from_text(&SAMPLE.replace("version: 1,", "version: 1, extra: 2,"))
            .unwrap_err();
        assert!(err.contains("port/gate.ron"), "{err}");
        let err =
            GateManifest::from_text(&SAMPLE.replace("version: 1,", "version: 2,")).unwrap_err();
        assert!(err.contains("version 2"), "{err}");
    }

    #[test]
    fn paths_must_stay_inside_the_port_project() {
        refused(|m| m.scene = "../elsewhere.scene.ron".into(), "scene");
        refused(|m| m.slice = "/abs/slice.ron".into(), "slice");
        refused(|m| m.import.dest = String::new(), "import.dest");
        refused(
            |m| m.playthrough.replay = "a/../../b".into(),
            "playthrough.replay",
        );
        refused(|m| m.import.dest = ".".into(), "import.dest");
        refused(|m| m.import.dest = "./".into(), "import.dest");
    }

    #[test]
    fn oracle_runs_must_be_listed() {
        refused(|m| m.oracle.runs.clear(), "oracle.runs is empty");
        refused(
            |m| m.oracle.runs[0].name = " ".into(),
            "oracle.runs[0].name",
        );
    }

    #[test]
    fn threads_need_one_and_another_count() {
        for threads in [vec![1], vec![8], vec![2, 8], vec![1, 1, 8], vec![]] {
            refused(|m| m.playthrough.threads = threads, "playthrough.threads");
        }
    }

    #[test]
    fn shots_must_be_named_pinned_and_sized() {
        refused(|m| m.goldens.shots.clear(), "goldens.shots is empty");
        refused(|m| m.goldens.suite = "a/b".into(), "goldens.suite");
        refused(|m| m.goldens.shots[0].tick = 0, "tick must be at least 1");
        refused(|m| m.goldens.shots[0].width = 0, "width 0");
        refused(|m| m.goldens.shots[1].height = 9000, "height 9000");
        refused(
            |m| m.goldens.shots[1].name = "start".into(),
            "\"start\" twice",
        );
        for bad in ["mid combat", "a:b", "..", ".hidden", "é", "a*"] {
            refused(
                |m| m.goldens.shots[0].name = bad.into(),
                "goldens.shots[0].name",
            );
        }
        let mut ok = sample();
        ok.goldens.shots[0].name = "slice_start-2.v1".into();
        ok.validate().unwrap();
    }
}
