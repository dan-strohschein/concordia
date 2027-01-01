//! Running an external tool with input, a time limit and its whole process group killed at the
//! end (no `unsafe`: the group is signalled with the system `kill` command).

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crate::error::GenError;

/// A finished process.
#[derive(Debug)]
pub struct Finished {
    /// Its exit code (none when killed by a signal).
    pub code: Option<i32>,
    /// What it printed.
    pub stdout: String,
    /// What it printed as errors.
    pub stderr: String,
}

/// Runs `command` in folder `dir` (`None`: the engine's own) with `stdin`, waiting at most `limit`
/// for it to exit and for its output to close. Nothing it started outlives the call.
pub fn run(
    command: &[OsString],
    dir: Option<&Path>,
    stdin: &[u8],
    limit: Duration,
) -> Result<Finished, GenError> {
    let mut child = spawn(command, dir)?;
    let deadline = Instant::now() + limit;
    feed(child.stdin.take(), stdin.to_vec());
    let out = collect(child.stdout.take());
    let err = collect(child.stderr.take());
    let finished = wait(&mut child, deadline).and_then(|code| {
        Some(Finished {
            code,
            stdout: receive(&out, deadline)?,
            stderr: receive(&err, deadline)?,
        })
    });
    // Also after success: a background child may have closed its output and still be running.
    kill_group(&mut child);
    let _ = child.wait();
    finished.ok_or_else(|| GenError::Output(format!("timed out after {} s", limit.as_secs())))
}

/// Starts `command` in its own process group, with its three streams piped.
fn spawn(command: &[OsString], dir: Option<&Path>) -> Result<Child, GenError> {
    let (program, args) = command
        .split_first()
        .ok_or_else(|| GenError::invalid("command", "is empty"))?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.spawn()
        .map_err(|e| GenError::Output(format!("{}: {e}", program.to_string_lossy())))
}

/// Writes `input` to `pipe` on its own thread, which is never joined: a child that doesn't read
/// would block it.
fn feed(pipe: Option<ChildStdin>, input: Vec<u8>) {
    if let Some(mut pipe) = pipe {
        std::thread::spawn(move || {
            let _ = pipe.write_all(&input);
        });
    }
}

/// Reads `pipe` to its end on its own thread and sends the text, which may never come: a process
/// that left the group can hold the pipe open.
fn collect(pipe: Option<impl Read + Send + 'static>) -> Receiver<String> {
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_string(&mut text);
        }
        let _ = send.send(text);
    });
    receive
}

/// The text a [`collect`] thread read, or `None` if its pipe is still open at `deadline`.
fn receive(text: &Receiver<String>, deadline: Instant) -> Option<String> {
    text.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
}

/// The exit code once `child` exits (`Some(None)`: a signal), or `None` at `deadline`.
fn wait(child: &mut Child, deadline: Instant) -> Option<Option<i32>> {
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status.code());
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Kills the child and every process it started (its process group on Unix).
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// The last `n` lines of `text`, for error messages.
pub fn tail(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}
