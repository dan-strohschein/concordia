//! The process runner's limits (M6 review S8): a background child neither outlasts the time limit
//! nor outlives the run.
#![cfg(unix)]

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use concordia_gen_api::process::{Finished, run};

fn sh(script: &str, dir: Option<&Path>, stdin: &[u8], limit_s: u64) -> Result<Finished, String> {
    let command: Vec<OsString> = ["sh", "-c", script].map(OsString::from).into();
    run(&command, dir, stdin, Duration::from_secs(limit_s)).map_err(|e| e.to_string())
}

/// Whether process `pid` still runs (a killed one may wait for its parent as a zombie).
fn alive(pid: &str) -> bool {
    let state = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&state.stdout).trim().to_owned();
    !state.is_empty() && !state.starts_with('Z')
}

fn assert_dies(pid: &str) {
    let started = Instant::now();
    while alive(pid) {
        assert!(started.elapsed().as_secs() < 5, "{pid} still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_finished_process_returns_its_code_and_output() {
    let done = sh("cat; echo oops >&2; exit 3", None, b"hello", 30).unwrap();
    assert_eq!(done.code, Some(3));
    assert_eq!(
        (done.stdout.as_str(), done.stderr.as_str()),
        ("hello", "oops\n")
    );
}

#[test]
fn a_background_child_holding_the_output_is_timed_out_and_killed() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let script = "sleep 12 & echo $! > pid; exit 0";
    let err = sh(script, Some(dir.path()), b"", 1).unwrap_err();
    assert!(err.contains("timed out after 1 s"), "{err}");
    assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
    let pid = std::fs::read_to_string(dir.path().join("pid")).unwrap();
    assert_dies(pid.trim());
}

#[test]
fn a_silent_background_child_is_killed_when_the_run_ends() {
    let script = "sleep 60 > /dev/null 2>&1 < /dev/null & echo $!";
    let done = sh(script, None, b"", 30).unwrap();
    assert_eq!(done.code, Some(0));
    assert_dies(done.stdout.trim());
}

#[test]
fn input_nobody_reads_does_not_block_the_run() {
    // More than a pipe holds, with a child that keeps the pipe open and never reads it.
    let input = vec![b'x'; 1 << 20];
    let started = Instant::now();
    let done = sh("sleep 12 > /dev/null 2>&1 & exit 0", None, &input, 10).unwrap();
    assert_eq!(done.code, Some(0));
    assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
}

#[test]
fn a_process_runs_in_the_folder_given() {
    let dir = tempfile::tempdir().unwrap();
    let done = sh("pwd -P", Some(dir.path()), b"", 30).unwrap();
    let real = std::fs::canonicalize(dir.path()).unwrap();
    assert_eq!(done.stdout.trim(), real.to_str().unwrap());
}
