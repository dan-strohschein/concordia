//! Running the checks: a copy of the port project driven over MCP (no API key reaches the
//! engine), the oracle suites run with cargo, and the reports judged by [`super::judge`].

use std::path::{Path, PathBuf};
use std::process::Command;

use concordia_replay::{AssertEvalResult, Playtest, Replay, ReplayRunResult, read_replay};
use concordia_testkit::golden::Golden;
use concordia_translate::maps::Maps;
use concordia_translate::methods::{TranslateListResult, TranslateVerifyResult};
use concordia_translate::project::{GodotProject, SliceManifest};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::judge::{self, Snapshot};
use super::manifest::{GOLDEN_ROOT, GateManifest, Shot};
use super::{GateReport, PortEnv, PortGateError};
use crate::bins::concordia_mcp_bin;
use crate::mcp_client::McpClient;

/// Folders of the port project the copy leaves out: engine state, builds and history.
const SKIPPED: [&str; 3] = [".concordia", "target", ".git"];
/// Where the copy keeps the replay prefixes the goldens are taken from.
const PREFIXES: &str = "port/gate";
/// The actor every call is made as.
const ACTOR: &str = "agent:gate";

/// One gate run on a temporary copy of the port project.
pub(super) struct Session {
    env: PortEnv,
    manifest: GateManifest,
    _work: tempfile::TempDir,
    copy: PathBuf,
}

impl Session {
    /// Copies the port project (without engine state, builds or history).
    pub(super) fn start(env: PortEnv, manifest: GateManifest) -> Result<Self, PortGateError> {
        let work = tempfile::tempdir().map_err(|e| PortGateError::Setup(e.to_string()))?;
        let copy = work.path().join("port");
        crate::copy_project_skipping(env.project(), &copy, &SKIPPED).map_err(|e| {
            PortGateError::Setup(format!("copying {}: {e}", env.project().display()))
        })?;
        Ok(Self {
            env,
            manifest,
            _work: work,
            copy,
        })
    }

    /// Every check, in M2 2.9's order.
    pub(super) async fn run(self) -> Result<GateReport, PortGateError> {
        let mut report = GateReport::default();
        report.push("import", self.import().await?);
        report.push("oracle", self.oracle());
        report.push("units", self.units().await?);
        let (files, replay) = match self.playthrough_files() {
            Ok((problems, replay)) => (problems, Some(replay)),
            Err(e) => (vec![e], None),
        };
        report.push("playthrough files", files);
        report.push("playthrough", self.playthrough().await?);
        let goldens = match &replay {
            Some(replay) => self.goldens(replay).await?,
            None => vec!["no replay to take the goldens from".into()],
        };
        report.push("goldens", goldens);
        Ok(report)
    }

    /// Re-imports the Godot project over the committed import; nothing may change.
    async fn import(&self) -> Result<Vec<String>, PortGateError> {
        let dest = &self.manifest.import.dest;
        let (before, mut unreadable) = snapshot(&self.copy, dest);
        let client = self.server(1).await?;
        let args = json!({
            "format": self.manifest.import.format,
            "source": self.env.src().display().to_string(),
            "dest": dest,
            "actor": ACTOR,
        });
        let result = client.call("import_run", args).await;
        client.shutdown().await;
        let blocked = match result {
            Ok(out) => out["entries"]["blocked"].as_u64(),
            Err(e) => return Ok(vec![format!("import_run: {}", e.text)]),
        };
        let Some(blocked) = blocked.and_then(|b| u32::try_from(b).ok()) else {
            return Ok(vec!["import_run reported no blocked count".into()]);
        };
        let (after, unreadable_after) = snapshot(&self.copy, dest);
        unreadable.extend(unreadable_after);
        unreadable.dedup();
        let mut problems = judge::import(dest, &before, &after, blocked);
        problems.extend(unreadable);
        Ok(problems)
    }

    /// Runs the oracle suites; their results land in the copy's `port/oracle/results`.
    fn oracle(&self) -> Vec<String> {
        let results = self.copy.join("port/oracle/results");
        let _ = std::fs::remove_dir_all(&results);
        if let Err(e) = std::fs::create_dir_all(&results) {
            return vec![format!("{}: {e}", results.display())];
        }
        let mut problems: Vec<String> = self
            .manifest
            .oracle
            .runs
            .iter()
            .filter_map(|run| {
                let status = oracle_command(self.env.project(), &results, &run.args).status();
                match status {
                    Ok(s) if s.success() => None,
                    Ok(s) => Some(format!("run {}: cargo nextest {s}", run.name)),
                    Err(e) => Some(format!("run {}: cannot start cargo: {e}", run.name)),
                }
            })
            .collect();
        let written = std::fs::read_dir(&results).map_or(0, Iterator::count);
        if written == 0 {
            problems.push(format!(
                "no oracle results were written to {} (do the suites run through \
                 concordia-translate-harness?)",
                results.display()
            ));
        }
        problems
    }

    /// Every script of the slice closure is a verified unit at parity with the baseline.
    async fn units(&self) -> Result<Vec<String>, PortGateError> {
        let closure = match self.closure() {
            Ok(closure) => closure,
            Err(e) => return Ok(vec![e]),
        };
        let client = self.server(1).await?;
        let mut problems =
            match call::<TranslateListResult>(&client, "translate_list", json!({})).await {
                Ok(list) => judge::units(&closure, &list),
                Err(e) => vec![e],
            };
        for id in &closure {
            match call::<TranslateVerifyResult>(&client, "translate_verify", json!({"unit": id}))
                .await
            {
                Ok(verify) => problems.extend(judge::parity(id, &verify)),
                Err(e) => problems.push(format!("{id}: {e}")),
            }
        }
        client.shutdown().await;
        Ok(problems)
    }

    /// The slice closure's scripts, as unit ids (paths relative to the Godot project).
    fn closure(&self) -> Result<Vec<String>, String> {
        let slice = &self.manifest.slice;
        let text =
            std::fs::read_to_string(self.copy.join(slice)).map_err(|e| format!("{slice}: {e}"))?;
        let slice_manifest = SliceManifest::read(&text).map_err(|e| format!("{slice}: {e}"))?;
        let maps = Maps::builtin().map_err(|e| e.to_string())?;
        let project = GodotProject::scan(self.env.src(), &maps.api).map_err(|e| e.to_string())?;
        project
            .graph()
            .closure_scripts(&slice_manifest)
            .map_err(|e| format!("{slice}: {e}"))
    }

    /// The playtest and the replay, read and checked against the manifest.
    fn playthrough_files(&self) -> Result<(Vec<String>, Replay), String> {
        let p = &self.manifest.playthrough;
        let read = |file: &str| {
            std::fs::read_to_string(self.copy.join(file)).map_err(|e| format!("{file}: {e}"))
        };
        let playtest: Playtest = concordia_scene::read_document(&read(&p.playtest)?)
            .map_err(|e| format!("{}: {e}", p.playtest))?;
        let replay = read_replay(&read(&p.replay)?).map_err(|e| format!("{}: {e}", p.replay))?;
        let problems = judge::playthrough_files(&self.manifest, &playtest, &replay);
        Ok((problems, replay))
    }

    /// At each thread count: the replay matches its recording and the playtest's assertions pass.
    async fn playthrough(&self) -> Result<Vec<String>, PortGateError> {
        let p = &self.manifest.playthrough;
        let mut problems = Vec::new();
        let mut runs = Vec::new();
        for &threads in &p.threads {
            let client = self.server(threads).await?;
            if let Err(e) = self.open_scene(&client).await {
                problems.push(format!("{threads} threads: {e}"));
                client.shutdown().await;
                continue;
            }
            match call::<ReplayRunResult>(&client, "replay_run", json!({"path": p.replay})).await {
                Ok(run) => runs.push((threads, run)),
                Err(e) => problems.push(format!("{threads} threads: {e}")),
            }
            let args = json!({"source": "scenario", "path": p.playtest, "actor": ACTOR});
            match call::<AssertEvalResult>(&client, "assert_eval", args).await {
                Ok(eval) => problems.extend(judge::assertions(threads, &eval)),
                Err(e) => problems.push(format!("{threads} threads: {e}")),
            }
            client.shutdown().await;
        }
        problems.extend(judge::replays(&runs));
        Ok(problems)
    }

    /// Each shot: the replay's first `tick` ticks, then a capture compared with its golden.
    async fn goldens(&self, replay: &Replay) -> Result<Vec<String>, PortGateError> {
        let store = Golden::from_env_at(
            self.env.project().join(GOLDEN_ROOT),
            crate::repo_root().join("target/golden-failures/port"),
        );
        let client = self.server(1).await?;
        let mut problems = Vec::new();
        if let Err(e) = self.open_scene(&client).await {
            problems.push(e);
        } else {
            for shot in &self.manifest.goldens.shots {
                if let Err(e) = self.shot(&client, &store, replay, shot).await {
                    problems.push(format!("golden {}: {e}", shot.name));
                }
            }
        }
        client.shutdown().await;
        Ok(problems)
    }

    /// One golden shot.
    async fn shot(
        &self,
        client: &McpClient,
        store: &Golden,
        replay: &Replay,
        shot: &Shot,
    ) -> Result<(), String> {
        let path = self.write_prefix(replay, shot)?;
        let run: ReplayRunResult = call(client, "replay_run", json!({"path": path})).await?;
        if let Some(problem) = judge::replay_run(1, &run) {
            return Err(problem);
        }
        let mut args = json!({"width": shot.width, "height": shot.height, "world": "play"});
        if let Some(camera) = &shot.camera {
            args["camera"] = json!(camera);
        }
        let image = client.screenshot(args).await?;
        store
            .check(&self.manifest.goldens.suite, &shot.name, &image)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Writes the replay's first `shot.tick` ticks into the copy; returns its project path.
    fn write_prefix(&self, replay: &Replay, shot: &Shot) -> Result<String, String> {
        let prefix = replay.prefix(shot.tick).map_err(|e| e.to_string())?;
        let text = concordia_replay::write_replay(&prefix).map_err(|e| e.to_string())?;
        let path = format!("{PREFIXES}/{}.replay.ron", shot.name);
        let file = self.copy.join(&path);
        std::fs::create_dir_all(self.copy.join(PREFIXES)).map_err(|e| e.to_string())?;
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(path)
    }

    async fn open_scene(&self, client: &McpClient) -> Result<(), String> {
        let path = &self.manifest.scene;
        client
            .call("scene_open", json!({"path": path}))
            .await
            .map(|_| ())
            .map_err(|e| format!("scene_open {path}: {}", e.text))
    }

    /// An engine on the copy at `threads` job threads.
    async fn server(&self, threads: u32) -> Result<McpClient, PortGateError> {
        let (root, threads) = (self.copy.display().to_string(), threads.to_string());
        let args = ["--project", &root, "--actor", ACTOR, "--threads", &threads];
        McpClient::spawn(&concordia_mcp_bin(), &args)
            .await
            .map_err(PortGateError::Setup)
    }
}

/// `cargo nextest run` of oracle suites in the port project, results written to `results`.
fn oracle_command(project: &Path, results: &Path, args: &[String]) -> Command {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let mut command = Command::new(cargo);
    command
        .args(["nextest", "run", "--manifest-path"])
        .arg(project.join("Cargo.toml"))
        .args(args)
        .env(concordia_translate_harness::RESULTS_ENV, results)
        .current_dir(project);
    command
}

/// A tool's structured result, read as `T`.
async fn call<T: DeserializeOwned>(
    client: &McpClient,
    tool: &str,
    args: Value,
) -> Result<T, String> {
    let out = client
        .call(tool, args)
        .await
        .map_err(|e| format!("{tool}: {}", e.text))?;
    serde_json::from_value(out).map_err(|e| format!("{tool}: unexpected result: {e}"))
}

/// Every file under `root/dir`, hashed, by path relative to `root` (none when it is missing),
/// and a problem for each file or folder that couldn't be read.
pub fn snapshot(root: &Path, dir: &str) -> (Snapshot, Vec<String>) {
    let (mut out, mut unreadable) = (Snapshot::new(), Vec::new());
    let start = root.join(dir);
    if !start.exists() {
        return (out, unreadable);
    }
    let rel = |path: &Path| {
        let rel = path.strip_prefix(root).unwrap_or(path);
        rel.to_string_lossy().replace('\\', "/")
    };
    let mut todo = vec![start];
    while let Some(folder) = todo.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) => {
                unreadable.push(format!("cannot read {}: {e}", rel(&folder)));
                continue;
            }
        };
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(e) => {
                    unreadable.push(format!("cannot read {}: {e}", rel(&folder)));
                    continue;
                }
            };
            if path.is_dir() {
                todo.push(path);
                continue;
            }
            match std::fs::read(&path) {
                Ok(bytes) => {
                    out.insert(rel(&path), Sha256::digest(&bytes).into());
                }
                Err(e) => unreadable.push(format!("cannot read {}: {e}", rel(&path))),
            }
        }
    }
    unreadable.sort();
    (out, unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_hashes_every_file_under_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("imported/scenes")).unwrap();
        std::fs::write(dir.path().join("imported/a.ron"), "a").unwrap();
        std::fs::write(dir.path().join("imported/scenes/b.ron"), "b").unwrap();
        std::fs::write(dir.path().join("outside.ron"), "c").unwrap();
        let (snap, unreadable) = snapshot(dir.path(), "imported");
        assert!(unreadable.is_empty(), "{unreadable:?}");
        let keys: Vec<&str> = snap.keys().map(String::as_str).collect();
        assert_eq!(keys, ["imported/a.ron", "imported/scenes/b.ron"]);
        assert_eq!(
            snap["imported/a.ron"],
            <[u8; 32]>::from(Sha256::digest(b"a"))
        );
        assert_eq!(snapshot(dir.path(), "missing"), (Snapshot::new(), vec![]));
    }

    /// A file that can't be read is reported, never left out of the comparison silently.
    #[cfg(unix)]
    #[test]
    fn a_snapshot_reports_unreadable_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("imported")).unwrap();
        std::fs::write(dir.path().join("imported/a.ron"), "a").unwrap();
        std::os::unix::fs::symlink(
            dir.path().join("nowhere"),
            dir.path().join("imported/dangling.ron"),
        )
        .unwrap();
        let (snap, unreadable) = snapshot(dir.path(), "imported");
        assert_eq!(snap.len(), 1);
        assert_eq!(unreadable.len(), 1, "{unreadable:?}");
        assert!(
            unreadable[0].contains("imported/dangling.ron"),
            "{unreadable:?}"
        );
    }

    #[test]
    fn the_oracle_runs_in_the_port_project_with_results_in_the_copy() {
        let command = oracle_command(
            Path::new("/port"),
            Path::new("/copy/port/oracle/results"),
            &["--workspace".to_owned()],
        );
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "nextest",
                "run",
                "--manifest-path",
                &*Path::new("/port").join("Cargo.toml").to_string_lossy(),
                "--workspace"
            ]
        );
        let results = command
            .get_envs()
            .find(|(k, _)| *k == concordia_translate_harness::RESULTS_ENV)
            .and_then(|(_, v)| v);
        assert_eq!(
            results,
            Some(std::ffi::OsStr::new("/copy/port/oracle/results"))
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/port")));
    }
}
