"""Mutation checks in parallel (`just mutants <file.json> [workers]`; 2026-11-25).

Each mutant is `{"name", "file", "old", "new", "args"}`: `old` must occur exactly once in `file`
(repo-relative), and `args` are what follows `cargo nextest run` (a mutant is killed when those
tests fail). Two optional fields serve code the tests reach only through a built artifact (e.g. a
guest library): `"setup"`, a shell command run in the worker's worktree after the mutation is
applied and before nextest (e.g. `just evolve-native-fixtures target/mutfx`), and `"env"`, a map
added to the setup's and nextest's environment, where `$PWD` in a value is the worker's worktree
(e.g. `{"CONCORDIA_NATIVE_FIXTURES_DIR": "$PWD/target/mutfx"}`). Setup output must stay inside the
worker: a path under a worker's target/ that is linked to the shared target is refused. A failing
setup kills the mutant only when the unmutated setup passes (checked once per selection). Workers run in git worktrees of the committed HEAD under target/mutants/ (so the tree
must be clean), each with its own target folder; the main target's toolchains and fixtures are
linked in; both are removed when the run ends, however it ends. A mutated file is restored, and its mtime refreshed, before the next mutant, so cargo
never keeps a mutated build. Prints one line per mutant and writes target/mutants/results.json.
"""

import json
import os
import queue
import shutil
import subprocess
import sys
import threading
import time

ROOT = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True,
                      check=True).stdout.strip()
BASE = os.path.join(ROOT, "target", "mutants")
# Build outputs stay per worker; everything else in target/ (toolchains, fixtures) is shared.
BUILD_DIRS = {"debug", "release", "lint", "mutants", "check", "tmp", "doc", "criterion"}
# A worker's debug build of the render or gate crates takes about this much disk.
GB_PER_WORKER = 20
# Compile jobs shared by all workers: builds are memory-bound (an 18 GB Mac under a 10 GB cap
# per command), so workers split CARGO_BUILD_JOBS (default 6) rather than each taking it.
TOTAL_JOBS = int(os.environ.get("CARGO_BUILD_JOBS", "6"))


def git(*args, cwd=ROOT):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=True).stdout


def check_inputs(mutants):
    """Every mutant names an existing file whose `old` text occurs exactly once."""
    problems = []
    for m in mutants:
        path = os.path.join(ROOT, m["file"])
        count = open(path).read().count(m["old"]) if os.path.isfile(path) else -1
        if count != 1:
            problems.append(f"{m['name']}: {m['file']} has {count} matches of its old text")
    return problems


def worktree(index):
    """A fresh worktree of HEAD for worker `index`, with the shared target entries linked in."""
    path = os.path.join(BASE, f"w{index}")
    if os.path.exists(path):
        git("worktree", "remove", "--force", path)
    git("worktree", "add", "--detach", path, "HEAD")
    os.makedirs(os.path.join(path, "target"), exist_ok=True)
    for entry in os.listdir(os.path.join(ROOT, "target")):
        if entry not in BUILD_DIRS:
            os.symlink(os.path.join(ROOT, "target", entry), os.path.join(path, "target", entry))
    return path


def cleanup(workers):
    """Removes every worker's worktree and target folder (each takes up to GB_PER_WORKER)."""
    for i in range(workers):
        tree = os.path.join(BASE, f"w{i}")
        if os.path.exists(tree):
            subprocess.run(["git", "worktree", "remove", "--force", tree], cwd=ROOT,
                           capture_output=True)
        shutil.rmtree(tree, ignore_errors=True)
        shutil.rmtree(os.path.join(BASE, f"target-{i}"), ignore_errors=True)
    subprocess.run(["git", "worktree", "prune"], cwd=ROOT, capture_output=True)


def mutant_env(tree, m):
    """`m`'s extra environment, with `$PWD` (or `${PWD}`) in a value meaning the worker's tree."""
    return {k: str(v).replace("${PWD}", tree).replace("$PWD", tree)
            for k, v in m.get("env", {}).items()}


def environment(tree, target, jobs, m):
    """The environment for `m`'s setup and tests in `tree`."""
    return dict(os.environ, CARGO_TARGET_DIR=target, CARGO_BUILD_JOBS=str(jobs),
                CONCORDIA_REQUIRE_GPU=os.environ.get("CONCORDIA_REQUIRE_GPU", "1"),
                PWD=tree, **mutant_env(tree, m))


def shared_outputs(tree, m):
    """Paths in `m`'s env that lie under a target entry linked to the shared target."""
    target = os.path.join(tree, "target") + os.sep
    shared = []
    for value in mutant_env(tree, m).values():
        if value.startswith(target):
            top = os.path.join(target, value[len(target):].split(os.sep)[0])
            if os.path.islink(top):
                shared.append(value)
    return shared


def setup(tree, target, jobs, m):
    """Runs `m`'s setup command in `tree`, if it has one: True when it succeeds."""
    if not m.get("setup"):
        return True
    try:
        r = subprocess.run(m["setup"], shell=True, cwd=tree, env=environment(tree, target, jobs, m),
                           capture_output=True, text=True, timeout=3600)
        return r.returncode == 0
    except subprocess.TimeoutExpired:
        return False


def nextest(tree, target, jobs, m):
    """Runs `cargo nextest run <m's args>` in `tree`: (exit code or None on timeout, output)."""
    try:
        r = subprocess.run(["cargo", "nextest", "run", *m["args"], "--no-fail-fast"], cwd=tree,
                           env=environment(tree, target, jobs, m), capture_output=True, text=True,
                           timeout=3600)
        return r.returncode, r.stdout + r.stderr
    except subprocess.TimeoutExpired:
        return None, ""


def baseline(tree, target, jobs, m):
    """The unmutated verdict for `m`'s selection: None when it can run, else why not."""
    if not setup(tree, target, jobs, m):
        return "NOT RUN: its setup fails unmutated"
    if nextest(tree, target, jobs, m)[0] != 0:
        return "NOT RUN: its tests fail unmutated"
    return None


def run_mutant(tree, target, jobs, m):
    """Applies `m` in `tree`, runs its tests and restores the file; returns the verdict."""
    path = os.path.join(tree, m["file"])
    text = open(path).read()
    open(path, "w").write(text.replace(m["old"], m["new"]))
    try:
        if not setup(tree, target, jobs, m):
            return "killed (setup failed)"
        code, out = nextest(tree, target, jobs, m)
        if code is None:
            return "killed (timeout)"
        if code == 0:
            return "SURVIVED"
        if "error[E" in out or "could not compile" in out:
            return "COMPILE ERROR"
        return "killed"
    finally:
        open(path, "w").write(text)
        os.utime(path, None)
        time.sleep(1)
        os.utime(path, None)


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: run.py <mutants.json> [workers]")
    mutants = json.load(open(sys.argv[1]))
    workers = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    if workers < 1:
        sys.exit("workers must be at least 1")
    if git("status", "--porcelain", "--untracked-files=no").strip():
        sys.exit("commit first: workers test the committed HEAD")
    problems = check_inputs(mutants)
    if problems:
        sys.exit("\n".join(problems))
    free_gb = shutil.disk_usage(ROOT).free / 1e9
    if free_gb < GB_PER_WORKER * workers + 25:
        sys.exit(f"{free_gb:.0f} GB free: {workers} workers need about "
                 f"{GB_PER_WORKER * workers + 25} GB (fewer workers, or `just clean-builds`)")
    jobs = max(1, TOTAL_JOBS // workers)
    todo = queue.Queue()
    for m in mutants:
        todo.put(m)
    results, lock = [], threading.Lock()
    # Each distinct selection (args, setup, env) runs once unmutated first: a failing baseline (a broken
    # setup, a missing fixture) would otherwise count every mutant as killed.
    baselines = {}

    def worker(index):
        tree = worktree(index)
        target = os.path.join(BASE, f"target-{index}")
        while True:
            try:
                m = todo.get_nowait()
            except queue.Empty:
                return
            key = (tuple(m["args"]), m.get("setup"), json.dumps(m.get("env", {}), sort_keys=True))
            shared = shared_outputs(tree, m)
            with lock:
                known = key in baselines
                refusal = baselines.get(key)
            if shared:
                refusal = f"NOT RUN: {', '.join(shared)} is linked to the shared target"
            elif not known:
                refusal = baseline(tree, target, jobs, m)
                with lock:
                    baselines[key] = refusal
            verdict = refusal or run_mutant(tree, target, jobs, m)
            with lock:
                results.append({"name": m["name"], "verdict": verdict})
                print(f"{m['name']}: {verdict}", flush=True)

    threads = [threading.Thread(target=worker, args=(i,), daemon=True) for i in range(workers)]
    try:
        for t in threads:
            t.start()
        for t in threads:
            t.join()
    finally:
        cleanup(workers)
    json.dump(results, open(os.path.join(BASE, "results.json"), "w"), indent=1)
    survived = [r["name"] for r in results if r["verdict"] != "killed"
                and not r["verdict"].startswith("killed")]
    print(f"{len(results) - len(survived)} of {len(results)} killed")
    for name in survived:
        print(f"  not killed: {name}")


if __name__ == "__main__":
    main()
