//! One client process: started, watched and closed.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use concordia_net_engine::ConnectionState;
use concordia_net_engine::methods::{NetStatsResult, SimulatedLink};
use serde_json::{Value, json};

use crate::PlaytestError;
use crate::methods::{ClientState, PlaytestClient};
use crate::pipe::{CallError, Pipe};

/// How often a client is asked how it does.
const WATCH_EVERY: Duration = Duration::from_millis(500);
/// The longest a watcher waits for an answer (a starting client takes seconds).
const WATCH_WAIT: Duration = Duration::from_secs(30);
/// The longest a closing client may take before it is killed.
const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// Who the watcher acts as.
const WATCHER: &str = "tool:play-test";
/// Lines of a failed client's log to show.
const LOG_LINES: usize = 6;

/// What to start.
#[derive(Debug, Clone)]
pub struct ClientSpec {
    /// The `concordia` program.
    pub program: PathBuf,
    /// The project folder.
    pub project: PathBuf,
    /// The server's address.
    pub address: String,
    /// The server's certificate, project-relative.
    pub pin_file: String,
    /// The scene to play, when not the project's main one.
    pub scene: String,
    /// Open a window.
    pub window: bool,
    /// Its connection at the start.
    pub link: SimulatedLink,
}

impl ClientSpec {
    fn command(&self, number: u16) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["run", "--serve-stdio", "--project"])
            .arg(&self.project)
            .args(["--connect", &self.address, "--pin-file", &self.pin_file])
            .args(["--scene", &self.scene])
            .args(["--latency-ms", &self.link.latency_ms.to_string()])
            .args(["--jitter-ms", &self.link.jitter_ms.to_string()])
            .args(["--loss", &self.link.loss.to_string()]);
        match self.window {
            true => command.args(["--title", &format!("Play-test client {number}")]),
            false => command.arg("--no-window"),
        };
        command
    }
}

/// A running client; dropping it closes its window.
#[derive(Debug)]
pub struct Client {
    number: u16,
    /// Taken when it is closed.
    child: Option<Child>,
    ended: Option<ExitStatus>,
    pipe: Pipe,
    seen: Arc<Mutex<Seen>>,
    log: PathBuf,
}

/// What the watcher shares.
#[derive(Debug)]
struct Seen {
    /// The connection asked for.
    link: SimulatedLink,
    /// The client's last `net.stats`.
    stats: Option<NetStatsResult>,
}

impl Client {
    /// Starts client `number` (from 1), logging to a file in `logs`.
    pub fn start(spec: &ClientSpec, number: u16, logs: &Path) -> Result<Self, PlaytestError> {
        let log = logs.join(format!("client-{number}.log"));
        let writing = |source| PlaytestError::Io {
            what: "writing",
            path: log.clone(),
            source,
        };
        let starting = |source| PlaytestError::Io {
            what: "starting",
            path: spec.program.clone(),
            source,
        };
        let mut child = spec
            .command(number)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(&log).map_err(writing)?)
            .spawn()
            .map_err(starting)?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(PlaytestError::Closed(number));
        };
        let seen = Arc::new(Mutex::new(Seen {
            link: spec.link,
            stats: None,
        }));
        let pipe = Pipe::new(stdin, stdout).map_err(starting)?;
        let (watched, shared) = (pipe.clone(), Arc::clone(&seen));
        let client = Self {
            number,
            child: Some(child),
            ended: None,
            pipe,
            seen,
            log,
        };
        std::thread::Builder::new()
            .name("playtest-watch".into())
            .spawn(move || watch(&watched, &shared))
            .map_err(starting)?;
        Ok(client)
    }

    /// Its number, from 1.
    pub fn number(&self) -> u16 {
        self.number
    }

    /// The connection asked for.
    pub fn link(&self) -> SimulatedLink {
        lock(&self.seen).link
    }

    /// Asks for `link` (checked by the caller); the watcher applies it, also to a client that is
    /// still starting.
    pub fn set_link(&self, link: SimulatedLink) {
        lock(&self.seen).link = link;
    }

    /// Its pipe, to call its engine.
    pub fn pipe(&self) -> Pipe {
        self.pipe.clone()
    }

    /// How it does now.
    pub fn report(&mut self) -> PlaytestClient {
        if let Some(Ok(Some(status))) = self.child.as_mut().map(Child::try_wait) {
            self.ended = Some(status);
        }
        let seen = lock(&self.seen);
        let connection = seen.stats.as_ref().and_then(|s| s.connection.as_ref());
        let state = state(self.ended, connection.map(|c| c.state));
        let error = match state {
            ClientState::refused => connection.and_then(|c| c.refused.clone()),
            ClientState::failed => Some(last_lines(&self.log)),
            _ => None,
        };
        PlaytestClient {
            client: self.number,
            state,
            player: connection.and_then(|c| c.player),
            link: seen.link,
            prediction: seen.stats.as_ref().and_then(|s| s.prediction.clone()),
            interpolation: seen.stats.as_ref().and_then(|s| s.interpolation.clone()),
            error,
        }
    }
}

impl Drop for Client {
    /// Closes its stdin, which ends it; one that doesn't end is killed.
    fn drop(&mut self) {
        self.pipe.close();
        let Some(mut child) = self.child.take() else {
            return;
        };
        let number = self.number;
        // Closing a window and its engine takes a moment, which the server's engine needn't wait.
        let reap = move || {
            let start = Instant::now();
            while matches!(child.try_wait(), Ok(None)) {
                if start.elapsed() > CLOSE_WAIT {
                    tracing::warn!(target: "concordia::playtest", client = number, "a client didn't close; it is killed");
                    // It may end by itself meanwhile.
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let thread = std::thread::Builder::new().name("playtest-close".into());
        if let Err(e) = thread.spawn(reap) {
            tracing::warn!(target: "concordia::playtest", client = number, error = %e, "can't watch a client close");
        }
    }
}

/// Keeps `seen` current and the client's connection as asked for, until the pipe closes.
fn watch(pipe: &Pipe, seen: &Mutex<Seen>) {
    while !pipe.is_closed() {
        match pipe.call(WATCHER, "net.stats", &json!({}), WATCH_WAIT) {
            Ok(stats) => take_stats(pipe, seen, stats),
            // It doesn't play yet, or the pipe closed.
            Err(CallError::Refused(_) | CallError::Silent | CallError::Closed) => {}
        }
        std::thread::sleep(WATCH_EVERY);
    }
}

fn take_stats(pipe: &Pipe, seen: &Mutex<Seen>, stats: Value) {
    let stats: NetStatsResult = match serde_json::from_value(stats) {
        Ok(stats) => stats,
        Err(e) => {
            return tracing::warn!(target: "concordia::playtest", error = %e, "a client's net.stats can't be read");
        }
    };
    let now = stats.connection.as_ref().map(|c| c.simulated);
    let wanted = {
        let mut seen = lock(seen);
        seen.stats = Some(stats);
        seen.link
    };
    if now.is_some_and(|now| now != wanted) {
        let params = json!(wanted);
        if let Err(CallError::Refused(e)) = pipe.call(WATCHER, "net.simulate", &params, WATCH_WAIT)
        {
            tracing::warn!(target: "concordia::playtest", error = %e, "a client kept its connection");
        }
    }
}

/// A client's state from its process and its connection.
fn state(ended: Option<ExitStatus>, connection: Option<ConnectionState>) -> ClientState {
    match (ended, connection) {
        (Some(status), _) if status.success() => ClientState::closed,
        (Some(_), _) => ClientState::failed,
        (None, None) => ClientState::starting,
        (None, Some(ConnectionState::Connecting)) => ClientState::connecting,
        (None, Some(ConnectionState::Joined)) => ClientState::joined,
        (None, Some(ConnectionState::Refused)) => ClientState::refused,
        (None, Some(ConnectionState::Lost)) => ClientState::lost,
    }
}

/// The end of the log at `path`, naming it.
fn last_lines(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    format!("it ended with an error ({}):\n{tail}", path.display())
}

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_started_with_its_connection_and_scene() {
        let spec = ClientSpec {
            program: "concordia".into(),
            project: "/game".into(),
            address: "127.0.0.1:7000".into(),
            pin_file: "pin".into(),
            scene: "scenes/a.scene.ron".into(),
            window: true,
            link: SimulatedLink {
                latency_ms: 75,
                jitter_ms: 10,
                loss: 0.01,
            },
        };
        let line = |spec: &ClientSpec| format!("{:?}", spec.command(2)).replace('"', "");
        assert_eq!(
            line(&spec),
            "concordia run --serve-stdio --project /game --connect 127.0.0.1:7000 --pin-file pin \
             --scene scenes/a.scene.ron --latency-ms 75 --jitter-ms 10 --loss 0.01 \
             --title Play-test client 2"
        );
        let hidden = ClientSpec {
            window: false,
            ..spec
        };
        assert!(line(&hidden).ends_with("--no-window"));
    }

    #[test]
    fn a_failed_client_shows_the_end_of_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("client-1.log");
        let lines: Vec<String> = (1..=20).map(|i| format!("line {i}\n\n")).collect();
        std::fs::write(&log, lines.concat()).unwrap();
        let shown = last_lines(&log);
        assert!(
            shown.contains("client-1.log") && shown.ends_with("line 19\nline 20"),
            "{shown}"
        );
        assert!(!shown.contains("line 14"), "{shown}");
    }
}
