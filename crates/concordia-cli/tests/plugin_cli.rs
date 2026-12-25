//! `concordia plugin add|remove|list|check|approve|grant|revoke` through the binary (M6 6.6a).

mod common;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use common::{concordia, stderr, stdout};
use concordia_evolve::{
    ApprovalReason, Capability, Lockfile, PluginId, PluginSource, Scope, Verdict, content_hash,
};
use serde_json::{Value, json};

const CONCORDIA_TOML: &str = "# My game: this comment must survive.\n\
[project]\n\
name = \"demo\"   # an inline comment, odd spacing kept\n";

const BASE: &str = r#"[plugin]
id = "acme.base"
version = "1.3.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Base services."

[[module]]
kind = "wasm"
path = "base.wasm"
targets = ["runtime"]

[capabilities]
fs.read = ["assets", "data"]
api.read = true
api.mutate = ["scene.*"]
net = true
"#;

const HELLO: &str = r#"[plugin]
id = "acme.hello"
version = "0.2.1"
concordia = "*"
evolve_api = "^0.1"
license = "MIT OR Apache-2.0"
description = "Says hello."

[[module]]
kind = "native"
path = "native"
targets = ["runtime", "editor"]

[dependencies]
"acme.base" = "^1"

[provides]
components = ["acme.hello.Greeter"]
methods = ["hello.greet"]
"#;

/// A project folder with a hand-written `concordia.toml`, plus a git identity for `approve`.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("game")).unwrap();
        write(&dir.path().join("game"), "concordia.toml", CONCORDIA_TOML);
        write(dir.path(), "gitconfig", "[user]\n\tname = Test Person\n");
        Self { dir }
    }

    /// The temp folder with links resolved, as the tool prints it (macOS: `/var` is `/private/var`).
    fn base(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    fn root(&self) -> PathBuf {
        self.base().join("game")
    }

    fn plugin(&self, rel: &str, manifest: &str) -> PathBuf {
        let dir = self.root().join(rel);
        write(&dir, "evolve.toml", manifest);
        write(&dir, "src/lib.rs", "pub fn hello() {}\n");
        write(&dir, "base.wasm", "\0asm");
        dir
    }

    fn base_and_hello(&self) {
        self.plugin("plugins/base", BASE);
        self.plugin("plugins/hello", HELLO);
        ok(&self.cli(&["add", "plugins/base"]));
        ok(&self.cli(&["add", "plugins/hello"]));
    }

    /// Runs `concordia plugin <args>` in the project, with an isolated git configuration.
    fn cli(&self, args: &[&str]) -> Output {
        self.cli_as(args, Some(&self.dir.path().join("gitconfig")), "fallback")
    }

    /// As [`Fixture::cli`], with the test's human confirming `approve`, `grant` and `revoke`
    /// (review fix S2: they need a human, and the test has no terminal).
    fn cli_as(&self, args: &[&str], gitconfig: Option<&Path>, user: &str) -> Output {
        let empty = self.dir.path().join("no-gitconfig");
        let mut command = concordia();
        command
            .arg("plugin")
            .args(args)
            .current_dir(self.root())
            .env("GIT_CONFIG_GLOBAL", gitconfig.unwrap_or(&empty))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", self.dir.path())
            .env("USER", user);
        concordia_evolve::confirm_for_tests(&mut command, &self.root()).unwrap();
        command.output().expect("concordia runs")
    }

    fn toml(&self) -> String {
        std::fs::read_to_string(self.root().join("concordia.toml")).unwrap()
    }

    fn lock_text(&self) -> String {
        std::fs::read_to_string(self.root().join("evolve.lock")).unwrap()
    }

    fn lock(&self) -> Lockfile {
        Lockfile::parse(&self.lock_text()).unwrap()
    }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
    format!("{}{}", stdout(output), stderr(output))
}

fn fails(output: &Output) -> String {
    assert!(
        !output.status.success(),
        "expected a failure; stdout: {}",
        stdout(output)
    );
    stderr(output)
}

fn id(text: &str) -> PluginId {
    PluginId::new(text).unwrap()
}

fn scope(items: &[&str]) -> Option<Scope> {
    Some(Scope::Only(items.iter().map(|s| (*s).to_owned()).collect()))
}

#[test]
fn add_writes_plugins_section_and_lock() {
    let fx = Fixture::new();
    let base = fx.plugin("plugins/base", BASE);
    fx.plugin("plugins/hello", HELLO);

    let refused = fails(&fx.cli(&["add", "plugins/hello"]));
    assert!(
        refused.contains("acme.base") && refused.contains("concordia plugin add"),
        "{refused}"
    );
    assert_eq!(fx.toml(), CONCORDIA_TOML, "a refused add writes nothing");
    assert!(!fx.root().join("evolve.lock").exists());

    let printed = ok(&fx.cli(&["add", "plugins/base"]));
    for line in [
        "concordia plugin grant acme.base fs.read=assets,data",
        "concordia plugin grant acme.base api.read",
        "concordia plugin grant acme.base api.mutate=scene.*",
    ] {
        assert!(printed.contains(line), "missing {line:?} in {printed}");
    }
    assert!(
        !printed.contains("grant acme.base net"),
        "net is not grantable: {printed}"
    );
    ok(&fx.cli(&["add", "plugins/hello"]));

    let toml = fx.toml();
    assert!(toml.starts_with(CONCORDIA_TOML), "formatting kept: {toml}");
    assert!(
        toml.contains("[plugins]\n\"acme.base\" = { path = \"plugins/base\" }\n"),
        "{toml}"
    );
    assert!(
        toml.contains("\"acme.hello\" = { path = \"plugins/hello\" }"),
        "{toml}"
    );

    let lock = fx.lock();
    let base_entry = lock.get(&id("acme.base")).unwrap();
    assert_eq!(base_entry.version.to_string(), "1.3.0");
    assert_eq!(base_entry.source, PluginSource::Path("plugins/base".into()));
    assert_eq!(base_entry.hash, content_hash(&base).unwrap());
    assert!(base_entry.grants.is_empty(), "nothing granted by default");
    let hello = lock.get(&id("acme.hello")).unwrap();
    assert_eq!(hello.dependencies[&id("acme.base")].to_string(), "1.3.0");
    assert_eq!(lock.to_text(), fx.lock_text(), "the lock is canonical");
}

#[test]
fn add_git_source_pins_the_revision() {
    let fx = Fixture::new();
    let repo = fx.dir.path().join("upstream");
    write(&repo, "evolve.toml", BASE);
    write(&repo, "base.wasm", "\0asm");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", fx.dir.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        stdout(&out).trim().to_owned()
    };
    git(&["init", "--quiet"]);
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "base"]);
    let rev = git(&["rev-parse", "HEAD"]);
    let url = repo.to_str().unwrap();

    let unpinned = fails(&fx.cli(&["add", url, "--rev", "main"]));
    assert!(unpinned.contains("40-hex"), "{unpinned}");
    ok(&fx.cli(&["add", url, "--rev", &rev]));

    let toml = fx.toml();
    assert!(toml.contains(&format!("rev = \"{rev}\"")), "{toml}");
    let entry = fx.lock().get(&id("acme.base")).cloned().unwrap();
    match &entry.source {
        PluginSource::Git { url: u, rev: r } => {
            assert_eq!(u, url);
            assert_eq!(r.as_str(), rev);
        }
        other => panic!("expected a git source, got {other:?}"),
    }
    let checkout = fx.root().join(".concordia/evolve/git").join(&rev);
    assert_eq!(entry.hash, content_hash(&checkout).unwrap());
}

#[test]
fn add_native_does_not_approve() {
    let fx = Fixture::new();
    let hello = {
        fx.plugin("plugins/base", BASE);
        fx.plugin("plugins/hello", HELLO)
    };
    ok(&fx.cli(&["add", "plugins/base"]));
    let printed = ok(&fx.cli(&["add", "plugins/hello"]));
    assert!(
        printed.contains("concordia plugin approve acme.hello"),
        "{printed}"
    );
    let lock = fx.lock();
    assert_eq!(lock.get(&id("acme.hello")).unwrap().approved, None);
    assert_eq!(
        lock.verdict(&id("acme.hello"), &content_hash(&hello).unwrap()),
        Verdict::NeedsApproval {
            reason: ApprovalReason::NotApproved
        }
    );
}

#[test]
fn approve_records_human_actor_and_hash() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let hello = fx.root().join("plugins/hello");

    let flag = fails(&fx.cli(&["approve", "acme.hello", "--by", "agent:sneaky"]));
    assert!(flag.contains("--by"), "no flag sets the approver: {flag}");

    ok(&fx.cli(&["approve", "acme.hello"]));
    let approval = fx.lock().get(&id("acme.hello")).unwrap().approved.clone();
    let approval = approval.expect("approved");
    assert_eq!(approval.by, "human:test-person", "git user.name, slugged");
    assert_eq!(approval.hash, content_hash(&hello).unwrap());
    let shape =
        approval.at.len() == 20 && approval.at.ends_with('Z') && &approval.at[10..11] == "T";
    assert!(shape, "RFC 3339 UTC: {}", approval.at);

    write(&hello, "src/lib.rs", "pub fn hello() { /* changed */ }\n");
    let changed = content_hash(&hello).unwrap();
    assert!(matches!(
        fx.lock().verdict(&id("acme.hello"), &changed),
        Verdict::NeedsApproval {
            reason: ApprovalReason::HashChanged { .. }
        }
    ));
    ok(&fx.cli_as(&["approve", "acme.hello"], None, "Some_User"));
    let lock = fx.lock();
    let entry = lock.get(&id("acme.hello")).unwrap();
    let approval = entry.approved.clone().unwrap();
    assert_eq!(
        approval.by, "human:some-user",
        "$USER without git user.name"
    );
    assert_eq!(approval.hash, changed, "approves the content on disk now");
    assert_eq!(lock.verdict(&id("acme.hello"), &changed), Verdict::Approved);

    let missing = fails(&fx.cli(&["approve", "acme.helo"]));
    assert!(missing.contains("acme.hello"), "did you mean: {missing}");
}

#[test]
fn grant_and_revoke_update_the_lock() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let grants = |fx: &Fixture| fx.lock().get(&id("acme.base")).unwrap().grants.clone();

    ok(&fx.cli(&["grant", "acme.base", "fs.read=assets/"]));
    assert_eq!(
        grants(&fx).get(Capability::FsRead).cloned(),
        scope(&["assets"])
    );
    ok(&fx.cli(&["grant", "acme.base", "fs.read=data"]));
    assert_eq!(
        grants(&fx).get(Capability::FsRead).cloned(),
        scope(&["assets", "data"]),
        "grants add up"
    );
    ok(&fx.cli(&["grant", "acme.base", "api.read"]));
    assert_eq!(
        grants(&fx).get(Capability::ApiRead).cloned(),
        Some(Scope::All)
    );

    let before = fx.lock_text();
    let wider = fails(&fx.cli(&["grant", "acme.base", "api.mutate=entity.*"]));
    assert!(wider.contains("beyond the declared"), "{wider}");
    let undeclared = fails(&fx.cli(&["grant", "acme.base", "fs.write"]));
    assert!(
        undeclared.contains("does not declare fs.write"),
        "{undeclared}"
    );
    let typo = fails(&fx.cli(&["grant", "acme.base", "fs.reed=assets"]));
    assert!(typo.contains("fs.read"), "did you mean: {typo}");
    assert_eq!(fx.lock_text(), before, "refused grants change nothing");

    ok(&fx.cli(&["revoke", "acme.base", "fs.read=assets"]));
    assert_eq!(
        grants(&fx).get(Capability::FsRead).cloned(),
        scope(&["data"])
    );
    ok(&fx.cli(&["revoke", "acme.base", "api.read"]));
    assert_eq!(grants(&fx).get(Capability::ApiRead), None);
    ok(&fx.cli(&["revoke", "acme.base", "fs.read"]));
    assert!(grants(&fx).is_empty(), "{:?}", grants(&fx));
}

#[test]
fn net_grant_is_refused_in_m6() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let before = fx.lock_text();
    for arg in ["net", "net=example.com"] {
        let refused = fails(&fx.cli(&["grant", "acme.base", arg]));
        assert!(
            refused.contains("net cannot be granted"),
            "{arg}: {refused}"
        );
    }
    assert_eq!(fx.lock_text(), before);
}

#[test]
fn remove_refuses_while_depended_on() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let (toml, lock) = (fx.toml(), fx.lock_text());

    let refused = fails(&fx.cli(&["remove", "acme.base"]));
    assert!(
        refused.contains("acme.hello") && refused.contains("depend"),
        "{refused}"
    );
    assert_eq!((fx.toml(), fx.lock_text()), (toml, lock), "nothing changed");

    ok(&fx.cli(&["remove", "acme.hello"]));
    assert!(!fx.toml().contains("acme.hello"));
    assert!(fx.lock().get(&id("acme.hello")).is_none());
    ok(&fx.cli(&["remove", "acme.base"]));
    assert!(fx.lock().entries().next().is_none());
    assert!(fx.toml().starts_with(CONCORDIA_TOML), "{}", fx.toml());
    assert!(
        fx.root().join("plugins/base/evolve.toml").exists(),
        "files kept"
    );

    let unknown = fails(&fx.cli(&["remove", "acme.base"]));
    assert!(unknown.contains("acme.base"), "{unknown}");
}

#[test]
fn plugin_check_reports_manifest_schema_license_and_capability_problems() {
    let fx = Fixture::new();
    fx.base_and_hello();
    ok(&fx.cli(&["grant", "acme.base", "fs.read=data"]));
    ok(&fx.cli(&["approve", "acme.hello"]));
    let clean = fx.cli(&["check"]);
    ok(&clean);
    assert!(stdout(&clean).contains("no problems"), "{}", stdout(&clean));

    fx.plugin(
        "plugins/broken",
        &HELLO
            .replace("acme.hello", "acme.broken")
            .replace("version =", "vresion ="),
    );
    fx.plugin(
        "plugins/gpl",
        &BASE
            .replace("acme.base", "acme.gpl")
            .replace("\"MIT\"", "\"GPL-3.0-only\""),
    );
    fx.plugin(
        "plugins/named",
        &HELLO
            .replace("acme.hello", "acme.named")
            .replace("acme.named.Greeter", "Greeter")
            .replace("hello.greet", "other.greet"),
    );
    // acme.base stops declaring fs.read, which the lock still grants.
    fx.plugin(
        "plugins/base",
        &BASE.replace("fs.read = [\"assets\", \"data\"]\n", ""),
    );
    let toml = fx.toml()
        + "\"acme.broken\" = { path = \"plugins/broken\" }\n\
           \"acme.gpl\" = { path = \"plugins/gpl\" }\n\
           \"acme.named\" = { path = \"plugins/named\" }\n";
    write(&fx.root(), "concordia.toml", &toml);

    let output = fx.cli(&["check", "--json"]);
    assert!(!output.status.success(), "errors exit non-zero");
    let report: Value = serde_json::from_str(&stdout(&output)).unwrap();
    let problems = report["problems"].as_array().unwrap();
    let find = |plugin: &str, kind: &str| {
        problems
            .iter()
            .find(|p| p["plugin"] == plugin && p["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} problem for {plugin}: {problems:#?}"))
    };
    let manifest = find("acme.broken", "manifest");
    assert!(manifest["message"].as_str().unwrap().contains("vresion"));
    let license = find("acme.gpl", "license");
    assert!(
        license["suggestion"]
            .as_str()
            .unwrap()
            .contains("license_override")
    );
    let schema = find("acme.named", "schema");
    assert!(schema["message"].as_str().unwrap().contains("Greeter"));
    let capability = find("acme.base", "capability");
    assert!(
        capability["suggestion"]
            .as_str()
            .unwrap()
            .contains("concordia plugin revoke acme.base fs.read")
    );
    let lock = find("acme.named", "lock");
    assert!(
        lock["suggestion"]
            .as_str()
            .unwrap()
            .contains("concordia plugin add")
    );
    for problem in problems {
        assert!(
            !problem["suggestion"]
                .as_str()
                .unwrap_or_default()
                .is_empty(),
            "every problem has a suggestion: {problem}"
        );
        assert!(["error", "warning"].contains(&problem["severity"].as_str().unwrap()));
    }

    let one = fx.cli(&["check", "acme.gpl", "--json"]);
    assert!(!one.status.success());
    let report: Value = serde_json::from_str(&stdout(&one)).unwrap();
    assert!(
        report["problems"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["plugin"] == "acme.gpl"),
        "{report:#}"
    );
    let text = fx.cli(&["check", "acme.gpl"]);
    assert!(
        stdout(&text).contains("error[license] acme.gpl"),
        "{}",
        stdout(&text)
    );
}

#[test]
fn list_json_is_stable() {
    let fx = Fixture::new();
    fx.base_and_hello();
    ok(&fx.cli(&["grant", "acme.base", "fs.read=assets"]));
    ok(&fx.cli(&["grant", "acme.base", "api.read"]));
    ok(&fx.cli(&["approve", "acme.hello"]));
    let first = ok(&fx.cli(&["list", "--json"]));
    let second = ok(&fx.cli(&["list", "--json"]));
    assert_eq!(first, second);
    let mut listed: Value = serde_json::from_str(&first).unwrap();
    let at = &mut listed["plugins"][1]["approved"]["at"];
    assert!(at.is_string(), "{listed:#}");
    *at = json!("[at]");
    insta::assert_snapshot!(serde_json::to_string_pretty(&listed).unwrap());

    let text = ok(&fx.cli(&["list"]));
    assert!(
        text.contains("acme.base") && !text.contains("needs approval"),
        "{text}"
    );
    assert!(text.contains("approved"), "{text}");
}

#[test]
fn approve_is_refused_over_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let new = common::run(&["new", "g"], dir.path());
    assert!(new.status.success(), "{}", stderr(&new));
    let project = dir.path().join("g");
    const FORBIDDEN: [&str; 3] = ["plugin.approve", "plugin.grant", "plugin.revoke"];

    let index = common::run(
        &["schema", "--project", project.to_str().unwrap()],
        dir.path(),
    );
    assert!(index.status.success(), "{}", stderr(&index));
    let index = stdout(&index);
    assert!(index.contains("entity.spawn"), "the index lists methods");
    for method in FORBIDDEN {
        assert!(
            !index.contains(&format!("\"{method}\"")),
            "{method} is a method"
        );
    }

    let mut child = concordia()
        .args(["mcp", "--project", project.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut send = |message: Value| writeln!(stdin, "{message}").unwrap();
    send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}),
    );
    response(&mut out, 1);
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}));
    let tools = response(&mut out, 2);
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"entity_spawn"), "{names:?}");
    for method in FORBIDDEN {
        let tool = method.replace('.', "_");
        assert!(!names.contains(&tool.as_str()), "{tool} is an MCP tool");
    }
    send(
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
        "name": "plugin_approve", "arguments": {"id": "acme.hello"}}}),
    );
    let called = response(&mut out, 3);
    assert!(
        called.get("error").is_some() || called["result"]["isError"] == true,
        "{called}"
    );
    drop(stdin);
    child.wait().unwrap();
}

/// Reads lines until the response with `id`.
fn response(stdout: &mut impl BufRead, id: u64) -> Value {
    loop {
        let mut line = String::new();
        assert!(
            stdout.read_line(&mut line).unwrap() > 0,
            "server closed before answering {id}"
        );
        let message: Value = serde_json::from_str(&line).unwrap();
        if message["id"] == id {
            return message;
        }
    }
}

// Coverage added after the mutation review.

/// A native plugin without dependencies that declares `api.read`.
const NATIVE_CAPS: &str = r#"[plugin]
id = "acme.nat"
version = "1.0.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Native, with a capability."

[[module]]
kind = "native"
path = "native"
targets = ["runtime"]

[capabilities]
api.read = true
"#;

impl Fixture {
    fn set_toml(&self, text: &str) {
        write(&self.root(), "concordia.toml", text);
    }

    fn list_json(&self) -> Value {
        serde_json::from_str(&stdout(&self.cli(&["list", "--json"]))).unwrap()
    }

    fn check_json(&self, args: &[&str]) -> (bool, Value) {
        let mut all = vec!["check", "--json"];
        all.extend_from_slice(args);
        let output = self.cli(&all);
        let report = serde_json::from_str(&stdout(&output))
            .unwrap_or_else(|e| panic!("{e}: {}", stdout(&output)));
        (output.status.success(), report)
    }

    /// Runs git in `repo` with the fixture's identity; returns trimmed stdout.
    fn git(&self, repo: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        stdout(&out).trim().to_owned()
    }
}

fn problem<'a>(report: &'a Value, plugin: &str, kind: &str, text: &str) -> &'a Value {
    report["problems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| {
            p["plugin"] == plugin
                && p["kind"] == kind
                && p["message"].as_str().unwrap().contains(text)
        })
        .unwrap_or_else(|| panic!("no {kind} problem {text:?} for {plugin}: {report:#}"))
}

#[test]
fn license_override_is_flagged_carried_and_dropped() {
    let fx = Fixture::new();
    let gpl = BASE
        .replace("acme.base", "acme.gpl")
        .replace("\"MIT\"", "\"GPL-3.0-only\"");
    let dir = fx.plugin("plugins/gpl", &gpl);
    let refused = fails(&fx.cli(&["add", "plugins/gpl"]));
    assert!(refused.contains("license_override"), "{refused}");
    assert_eq!(fx.toml(), CONCORDIA_TOML);

    ok(&fx.cli(&["add", "plugins/gpl", "--license-override", "internal tool"]));
    let line = "\"acme.gpl\" = { path = \"plugins/gpl\", license_override = \"internal tool\" }";
    assert!(fx.toml().contains(line), "{}", fx.toml());
    let locked = |fx: &Fixture| {
        fx.lock()
            .get(&id("acme.gpl"))
            .unwrap()
            .license_override
            .clone()
    };
    assert_eq!(locked(&fx).as_deref(), Some("internal tool"));

    ok(&fx.cli(&["add", "plugins/gpl"]));
    assert!(
        fx.toml().contains(line),
        "carried over on re-add: {}",
        fx.toml()
    );
    assert_eq!(locked(&fx).as_deref(), Some("internal tool"));

    write(
        &dir,
        "evolve.toml",
        &gpl.replace("\"GPL-3.0-only\"", "\"MIT\""),
    );
    ok(&fx.cli(&["add", "plugins/gpl"]));
    assert!(
        fx.toml()
            .contains("\"acme.gpl\" = { path = \"plugins/gpl\" }"),
        "dropped once permissive: {}",
        fx.toml()
    );
    assert_eq!(locked(&fx), None);
}

#[test]
fn remove_clears_lock_only_and_plugins_only_entries() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let without_hello = fx
        .toml()
        .replace("\"acme.hello\" = { path = \"plugins/hello\" }\n", "");
    fx.set_toml(&without_hello);
    let (_, report) = fx.check_json(&[]);
    let stale = problem(
        &report,
        "acme.hello",
        "lock",
        "concordia.toml [plugins] does not",
    );
    assert_eq!(stale["severity"], "warning");
    assert!(
        stale["suggestion"]
            .as_str()
            .unwrap()
            .contains("concordia plugin remove acme.hello")
    );

    ok(&fx.cli(&["remove", "acme.hello"]));
    assert!(fx.lock().get(&id("acme.hello")).is_none());
    assert_eq!(
        fx.toml(),
        without_hello,
        "concordia.toml had no entry to remove"
    );

    fx.set_toml(&(fx.toml() + "\"acme.extra\" = { path = \"plugins/extra\" }\n"));
    let lock = fx.lock_text();
    ok(&fx.cli(&["remove", "acme.extra"]));
    assert!(!fx.toml().contains("acme.extra"), "{}", fx.toml());
    assert_eq!(fx.lock_text(), lock);
}

#[test]
fn dependents_come_from_the_lock_or_the_manifest() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let no_deps = HELLO.replace("[dependencies]\n\"acme.base\" = \"^1\"\n", "");
    write(&fx.root().join("plugins/hello"), "evolve.toml", &no_deps);
    let refused = fails(&fx.cli(&["remove", "acme.base"]));
    assert!(
        refused.contains("acme.hello"),
        "through the lock alone: {refused}"
    );

    let fx = Fixture::new();
    fx.plugin("plugins/base", BASE);
    let hello = fx.plugin("plugins/hello", &no_deps);
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["add", "plugins/hello"]));
    assert!(
        fx.lock()
            .get(&id("acme.hello"))
            .unwrap()
            .dependencies
            .is_empty()
    );
    write(&hello, "evolve.toml", HELLO);
    let refused = fails(&fx.cli(&["remove", "acme.base"]));
    assert!(
        refused.contains("acme.hello"),
        "through the manifest alone: {refused}"
    );
}

#[test]
fn revoke_refuses_items_of_a_true_grant() {
    let fx = Fixture::new();
    fx.base_and_hello();
    ok(&fx.cli(&["grant", "acme.base", "api.read"]));
    let before = fx.lock_text();
    let refused = fails(&fx.cli(&["revoke", "acme.base", "api.read=scene.*"]));
    assert!(refused.contains("revoke it whole"), "{refused}");
    assert_eq!(fx.lock_text(), before);
    let printed = ok(&fx.cli(&["revoke", "acme.base", "api.read"]));
    assert!(printed.contains("has no api.read grant"), "{printed}");
    assert_eq!(
        fx.lock()
            .get(&id("acme.base"))
            .unwrap()
            .grants
            .get(Capability::ApiRead),
        None
    );
}

#[test]
fn grant_without_a_scope_gets_the_declared_list() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let printed = ok(&fx.cli(&["grant", "acme.base", "fs.read"]));
    assert!(printed.contains("fs.read = assets,data"), "{printed}");
    assert_eq!(
        fx.lock()
            .get(&id("acme.base"))
            .unwrap()
            .grants
            .get(Capability::FsRead)
            .cloned(),
        scope(&["assets", "data"])
    );
}

#[test]
fn re_add_reports_updated_and_relocks_dependency_versions() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let base = fx.root().join("plugins/base");
    write(&base, "evolve.toml", &BASE.replace("1.3.0", "1.4.0"));
    let printed = ok(&fx.cli(&["add", "plugins/base"]));
    assert!(printed.contains("updated acme.base 1.4.0"), "{printed}");
    let lock = fx.lock();
    assert_eq!(
        lock.get(&id("acme.base")).unwrap().version.to_string(),
        "1.4.0"
    );
    let hello = lock.get(&id("acme.hello")).unwrap();
    assert_eq!(hello.dependencies[&id("acme.base")].to_string(), "1.4.0");
}

#[test]
fn git_fetch_refuses_dash_urls_replaces_stale_checkouts_and_reports_failures() {
    let fx = Fixture::new();
    let hex = "a".repeat(40);
    let dash = fails(&fx.cli(&["add", "--rev", &hex, "--", "-uupload-pack=x"]));
    assert!(dash.contains("cannot start with '-'"), "{dash}");

    let repo = fx.dir.path().join("upstream");
    write(&repo, "evolve.toml", BASE);
    write(&repo, "base.wasm", "\0asm");
    fx.git(&repo, &["init", "--quiet"]);
    fx.git(&repo, &["add", "."]);
    fx.git(&repo, &["commit", "--quiet", "-m", "one"]);
    let one = fx.git(&repo, &["rev-parse", "HEAD"]);
    write(&repo, "evolve.toml", &BASE.replace("1.3.0", "1.4.0"));
    fx.git(&repo, &["commit", "--quiet", "-am", "two"]);
    let two = fx.git(&repo, &["rev-parse", "HEAD"]);
    let url = repo.to_str().unwrap();

    ok(&fx.cli(&["add", url, "--rev", &one]));
    let git_dir = fx.root().join(".concordia/evolve/git");
    // A stale checkout: the folder for `two` holds a clone at `one`.
    let copied = std::process::Command::new("cp")
        .arg("-r")
        .arg(git_dir.join(&one))
        .arg(git_dir.join(&two))
        .status()
        .unwrap();
    assert!(copied.success());
    ok(&fx.cli(&["add", url, "--rev", &two]));
    assert_eq!(fx.git(&git_dir.join(&two), &["rev-parse", "HEAD"]), two);
    assert_eq!(
        fx.lock().get(&id("acme.base")).unwrap().version.to_string(),
        "1.4.0"
    );

    let missing_rev = fails(&fx.cli(&["add", url, "--rev", &hex]));
    assert!(
        missing_rev.contains(&format!("git {url} at {hex}")),
        "{missing_rev}"
    );
    // A rev with no cached checkout, so git must reach the (missing) repository.
    let uncached = "b".repeat(40);
    let missing_repo = fx.dir.path().join("nowhere");
    let missing = fails(&fx.cli(&["add", missing_repo.to_str().unwrap(), "--rev", &uncached]));
    assert!(
        missing.contains("git ") && missing.contains("nowhere"),
        "{missing}"
    );
}

#[test]
fn list_reports_approval_reasons_unknown_plugins_and_disabled_ones() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let hello = |fx: &Fixture| fx.list_json()["plugins"][1].clone();
    assert_eq!(hello(&fx)["approval"], "needs_approval");
    assert_eq!(hello(&fx)["reason"], "not_approved");
    ok(&fx.cli(&["approve", "acme.hello"]));
    write(
        &fx.root().join("plugins/hello"),
        "src/lib.rs",
        "pub fn changed() {}\n",
    );
    assert_eq!(hello(&fx)["reason"], "hash_changed");
    let text = ok(&fx.cli(&["list"]));
    assert!(text.contains("needs approval (hash changed)"), "{text}");

    fx.set_toml(
        &(fx.toml().replace(
            "\"acme.base\" = { path = \"plugins/base\" }",
            "\"acme.base\" = { path = \"plugins/base\", enabled = false }",
        ) + "\"acme.gone\" = { path = \"plugins/gone\" }\n"),
    );
    let listed = fx.list_json();
    assert_eq!(listed["plugins"][0]["enabled"], false);
    let gone = &listed["plugins"][1];
    assert_eq!(
        (&gone["id"], &gone["approval"]),
        (&json!("acme.gone"), &json!("unknown"))
    );
    let text = ok(&fx.cli(&["list"]));
    let base_row = text.lines().find(|l| l.starts_with("acme.base")).unwrap();
    assert!(base_row.contains("\tno\t"), "{base_row}");
    assert!(text.contains("unknown (cannot read the plugin)"), "{text}");
}

#[test]
fn check_reports_ok_warnings_mismatches_and_unknown_ids() {
    let fx = Fixture::new();
    fx.plugin("plugins/nat", NATIVE_CAPS);
    ok(&fx.cli(&["add", "plugins/nat"]));
    ok(&fx.cli(&["approve", "acme.nat"]));
    ok(&fx.cli(&["grant", "acme.nat", "api.read"]));

    let (passed, report) = fx.check_json(&[]);
    assert!(passed, "warnings alone pass: {report:#}");
    assert_eq!(report["ok"], true);
    let warning = problem(&report, "acme.nat", "capability", "only to WASM modules");
    assert_eq!(warning["severity"], "warning");
    let text = fx.cli(&["check"]);
    assert!(text.status.success());
    let text = stdout(&text);
    assert!(text.contains("warning[capability] acme.nat"), "{text}");
    assert!(text.contains("0 error(s), 1 warning(s)"), "{text}");

    let unknown = fails(&fx.cli(&["check", "acme.nope"]));
    assert!(
        unknown.contains("acme.nope is not a plugin of this project"),
        "{unknown}"
    );

    write(
        &fx.root().join("plugins/nat"),
        "src/lib.rs",
        "pub fn changed() {}\n",
    );
    fx.plugin(
        "plugins/empty",
        &NATIVE_CAPS.replace("acme.nat", "acme.empty").replace(
            "[capabilities]",
            "[provides]\ncomponents = [\"acme.empty.\"]\n\n[capabilities]",
        ),
    );
    fx.set_toml(
        &(fx.toml()
            + "\"acme.other\" = { path = \"plugins/nat\" }\n\
               \"acme.empty\" = { path = \"plugins/empty\" }\n"),
    );
    let (passed, report) = fx.check_json(&[]);
    assert!(!passed);
    assert_eq!(report["ok"], false);
    problem(
        &report,
        "acme.nat",
        "lock",
        "files changed since it was locked",
    );
    let mismatch = problem(&report, "acme.other", "manifest", "says id = \"acme.nat\"");
    assert!(
        mismatch["suggestion"]
            .as_str()
            .unwrap()
            .contains("rename the [plugins] key")
    );
    problem(&report, "acme.empty", "schema", "\"acme.empty.\"");
}

#[test]
fn approval_time_is_now() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    let earliest = concordia_evolve::rfc3339_utc(now() - 120);
    ok(&fx.cli(&["approve", "acme.hello"]));
    let latest = concordia_evolve::rfc3339_utc(now() + 120);
    let at = fx
        .lock()
        .get(&id("acme.hello"))
        .unwrap()
        .approved
        .clone()
        .unwrap()
        .at;
    assert!(
        earliest <= at && at <= latest,
        "{earliest} <= {at} <= {latest}"
    );
}

#[test]
fn add_locks_the_resolved_dependency_versions() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let text = fx.lock_text();
    assert!(
        text.contains("dependencies = { \"acme.base\" = \"1.3.0\" }"),
        "{text}"
    );
    let hello = fx.lock().get(&id("acme.hello")).cloned().unwrap();
    assert_eq!(hello.dependencies.len(), 1);
    assert_eq!(hello.dependencies[&id("acme.base")].to_string(), "1.3.0");
}

#[test]
fn check_flags_a_hand_granted_net_and_exits_nonzero_on_one_error() {
    let fx = Fixture::new();
    fx.plugin("plugins/base", BASE);
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["check"]));
    let lock = fx.lock_text();
    let line = lock
        .lines()
        .find(|l| l.starts_with("grants = "))
        .unwrap_or_else(|| panic!("no grants line: {lock}"));
    write(
        &fx.root(),
        "evolve.lock",
        &lock.replace(line, "grants = { net = true }"),
    );
    assert_eq!(
        fx.lock()
            .get(&id("acme.base"))
            .unwrap()
            .grants
            .get(Capability::Net),
        Some(&Scope::All)
    );

    let output = fx.cli(&["check"]);
    assert_eq!(output.status.code(), Some(1), "one error is enough to fail");
    let text = stdout(&output);
    assert!(
        text.contains("error[capability] acme.base: net is granted")
            && text.contains("1 error(s), 0 warning(s)"),
        "{text}"
    );
    let (passed, report) = fx.check_json(&[]);
    assert!(!passed);
    let net = problem(&report, "acme.base", "capability", "net is granted");
    assert_eq!(net["severity"], "error");
    assert!(
        net["suggestion"]
            .as_str()
            .unwrap()
            .contains("concordia plugin revoke acme.base net")
    );
}

/// A stand-in `cargo` (via `CARGO`) that records its arguments and writes the cdylib where
/// `--target-dir` says, so `plugin build` is tested without compiling anything.
#[cfg(unix)]
fn fake_cargo(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("fake-cargo");
    let lib = format!(
        "{}hello_plugin.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    );
    write(
        dir,
        "fake-cargo",
        &format!(
            "#!/bin/sh\necho \"$@\" > \"{args}\"\nwhile [ \"$1\" != --target-dir ]; do shift; done\nmkdir -p \"$2/debug\"\necho built > \"$2/debug/{lib}\"\n",
            args = dir.join("cargo-args").display()
        ),
    );
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn plugin_build_runs_cargo_with_dylib_and_places_the_library_at_the_module_path() {
    let fx = Fixture::new();
    fx.plugin("plugins/base", BASE);
    let hello = fx.plugin("plugins/hello", HELLO);
    write(
        &hello,
        "Cargo.toml",
        "[package]\nname = \"hello-plugin\"\nversion = \"0.2.1\"\n",
    );
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["add", "plugins/hello"]));
    let cargo = fake_cargo(fx.dir.path());
    let output = concordia()
        .args(["plugin", "build", "acme.hello", "--target-dir"])
        .arg(fx.dir.path().join("cargo-target"))
        .current_dir(fx.root())
        .env("CARGO", &cargo)
        .output()
        .expect("concordia runs");
    let printed = ok(&output);
    let library = hello.join(format!("native.{}", std::env::consts::DLL_EXTENSION));
    assert_eq!(std::fs::read_to_string(&library).unwrap(), "built\n");
    let args = std::fs::read_to_string(fx.dir.path().join("cargo-args")).unwrap();
    assert!(
        args.starts_with("build -p hello-plugin --features dylib --target-dir"),
        "{args}"
    );
    assert!(
        printed.contains("built acme.hello")
            && printed.contains("concordia plugin approve acme.hello"),
        "a rebuild needs a new approval: {printed}"
    );

    // 6.6b: WASM modules build too, so a WASM plugin without a crate is refused for that.
    let refused = fails(&fx.cli(&["build", "acme.base"]));
    assert!(
        refused.contains("Cargo.toml") && refused.contains("plugins/base"),
        "{refused}"
    );
    let manifest_only = fx.plugin(
        "plugins/docs",
        "[plugin]\nid = \"acme.docs\"\nversion = \"0.1.0\"\nconcordia = \"*\"\nevolve_api = \"^0.1\"\nlicense = \"MIT\"\ndescription = \"No modules.\"\n",
    );
    write(&manifest_only, "Cargo.toml", "[package]\nname = \"docs\"\n");
    ok(&fx.cli(&["add", "plugins/docs"]));
    let nothing = fails(&fx.cli(&["build", "acme.docs"]));
    assert!(
        nothing.contains("declares no native or wasm [[module]]"),
        "{nothing}"
    );
    let unknown = fails(&fx.cli(&["build", "zz.qq"]));
    assert_eq!(
        unknown,
        "concordia: zz.qq is not a plugin of this project\n"
    );
}

/// The hello plugin with a `Cargo.toml`, added, and a stand-in cargo; returns its folder.
#[cfg(unix)]
fn buildable(fx: &Fixture) -> PathBuf {
    fx.plugin("plugins/base", BASE);
    let hello = fx.plugin("plugins/hello", HELLO);
    write(
        &hello,
        "Cargo.toml",
        "[package]\nname = \"hello-plugin\"\nversion = \"0.2.1\"\n",
    );
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["add", "plugins/hello"]));
    hello
}

#[cfg(unix)]
fn build_with(fx: &Fixture, cargo: &Path, extra: &[&str]) -> Output {
    concordia()
        .args(["plugin", "build", "acme.hello"])
        .args(extra)
        .current_dir(fx.root())
        .env("CARGO", cargo)
        .output()
        .expect("concordia runs")
}

#[cfg(unix)]
#[test]
fn plugin_build_defaults_cargo_output_to_the_plugins_target_folder() {
    let fx = Fixture::new();
    let hello = buildable(&fx);
    let cargo = fake_cargo(fx.dir.path());
    ok(&build_with(&fx, &cargo, &[]));
    let args = std::fs::read_to_string(fx.dir.path().join("cargo-args")).unwrap();
    assert_eq!(
        args.trim_end(),
        format!(
            "build -p hello-plugin --features dylib --target-dir {}",
            hello.join("target").display()
        )
    );
    assert!(hello.join("target/debug").is_dir());
}

#[cfg(unix)]
#[test]
fn plugin_build_uses_the_explicit_target_dir() {
    let fx = Fixture::new();
    let hello = buildable(&fx);
    let cargo = fake_cargo(fx.dir.path());
    let chosen = fx.dir.path().join("chosen-target");
    ok(&build_with(
        &fx,
        &cargo,
        &["--target-dir", chosen.to_str().unwrap()],
    ));
    let args = std::fs::read_to_string(fx.dir.path().join("cargo-args")).unwrap();
    assert_eq!(
        args.trim_end(),
        format!(
            "build -p hello-plugin --features dylib --target-dir {}",
            chosen.display()
        )
    );
    assert!(
        chosen.join("debug").is_dir(),
        "cargo wrote into the chosen folder"
    );
    assert!(
        !hello.join("target").exists(),
        "not into the plugin's target/"
    );
}

#[cfg(unix)]
#[test]
fn plugin_build_reports_a_failing_cargo() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fixture::new();
    let hello = buildable(&fx);
    write(
        fx.dir.path(),
        "failing-cargo",
        "#!/bin/sh\necho 'error[E0425]: cannot find value `oops`' >&2\nexit 101\n",
    );
    let cargo = fx.dir.path().join("failing-cargo");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = build_with(&fx, &cargo, &[]);
    let text = fails(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("error[E0425]: cannot find value `oops`"),
        "cargo's own message: {text}"
    );
    assert!(
        text.contains("concordia: cargo build failed for hello-plugin"),
        "{text}"
    );
    assert!(
        !hello
            .join(format!("native.{}", std::env::consts::DLL_EXTENSION))
            .exists(),
        "nothing is placed"
    );
}

#[test]
fn approve_records_the_built_library_hash() {
    let fx = Fixture::new();
    fx.plugin("plugins/base", BASE);
    let hello = fx.plugin("plugins/hello", HELLO);
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["add", "plugins/hello"]));
    ok(&fx.cli(&["approve", "acme.hello"]));
    let approval = fx
        .lock()
        .get(&id("acme.hello"))
        .unwrap()
        .approved
        .clone()
        .unwrap();
    assert_eq!(approval.library_hash, None, "nothing built yet");

    let library = hello.join(format!("native.{}", std::env::consts::DLL_EXTENSION));
    std::fs::write(&library, b"\x7fELF built").unwrap();
    let printed = ok(&fx.cli(&["approve", "acme.hello"]));
    let approval = fx
        .lock()
        .get(&id("acme.hello"))
        .unwrap()
        .approved
        .clone()
        .unwrap();
    let expected = concordia_evolve::library_hash(&library).unwrap();
    assert_eq!(approval.library_hash, Some(expected.clone()));
    assert!(
        printed.contains(&format!("library {expected}")),
        "{printed}"
    );
}

const PROCESS: &str = r#"[plugin]
id = "acme.echo"
version = "0.1.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Echoes."

[[module]]
kind = "process"
path = "bin/echo.py"
targets = ["tool"]
launcher = ["python3", "-I"]
gen = { id = "echo", kind = "texture", extensions = ["txt"] }
"#;

/// A process module runs code with the user's rights, so `list` and `check` ask for the same
/// approval as a native one (M6 6.7b, D3), and `approve` gives it.
#[test]
fn process_plugins_need_approval_like_native_ones() {
    let fx = Fixture::new();
    fx.base_and_hello();
    let dir = fx.plugin("plugins/echo", PROCESS);
    write(&dir, "bin/echo.py", "print('{}')\n");
    ok(&fx.cli(&["add", "plugins/echo"]));
    let rows = fx.list_json()["plugins"].clone();
    let approval = |id: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()["approval"]
            .clone()
    };
    assert_eq!(approval("acme.base"), "not_required", "WASM runs on grants");
    assert_eq!(approval("acme.hello"), "needs_approval", "native-only");
    assert_eq!(approval("acme.echo"), "needs_approval", "process-only");
    ok(&fx.cli(&["approve", "acme.hello"]));
    let row = |fx: &Fixture| {
        fx.list_json()["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "acme.echo")
            .unwrap()
            .clone()
    };
    assert_eq!(row(&fx)["approval"], "needs_approval");
    let (passed, report) = fx.check_json(&[]);
    assert!(!passed, "{report:#}");
    let unapproved = problem(&report, "acme.echo", "lock", "will not run or load");
    assert!(
        unapproved["suggestion"]
            .as_str()
            .unwrap()
            .contains("concordia plugin approve acme.echo")
    );
    ok(&fx.cli(&["approve", "acme.echo"]));
    assert_eq!(row(&fx)["approval"], "approved");
    assert!(fx.check_json(&[]).0);
    assert!(fx.lock_text().contains("launcher = [\"python3\", \"-I\"]"));
}

/// `check` refuses a plugin whose modules need more than one host, with the fix.
#[test]
fn check_refuses_a_plugin_mixing_module_kinds() {
    let fx = Fixture::new();
    let mixed = format!(
        "{PROCESS}\n[[module]]\nkind = \"wasm\"\npath = \"base.wasm\"\ntargets = [\"runtime\"]\n"
    );
    let dir = fx.plugin("plugins/echo", &mixed);
    write(&dir, "bin/echo.py", "print('{}')\n");
    ok(&fx.cli(&["add", "plugins/echo"]));
    ok(&fx.cli(&["approve", "acme.echo"]));
    let (passed, report) = fx.check_json(&[]);
    assert!(!passed, "{report:#}");
    let mixed = problem(&report, "acme.echo", "manifest", "more than one kind");
    assert_eq!(mixed["severity"], "error");
    let message = mixed["message"].as_str().unwrap();
    assert!(
        message.contains("process") && message.contains("wasm"),
        "{message}"
    );
    assert!(
        mixed["suggestion"]
            .as_str()
            .unwrap()
            .contains("split it into one plugin per kind")
    );
}

#[test]
fn forged_engine_approval_lists_as_unapproved() {
    let fx = Fixture::new();
    let hello = {
        fx.plugin("plugins/base", BASE);
        fx.plugin("plugins/hello", HELLO)
    };
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["add", "plugins/hello"]));
    let hash = content_hash(&hello).unwrap();
    let forged = format!(
        "{}approved = {{ at = \"2026-12-06T12:00:00Z\", by = \"{}\", hash = \"{hash}\" }}\n",
        fx.lock_text(),
        concordia_evolve::FIRST_PARTY_APPROVER
    );
    std::fs::write(fx.root().join("evolve.lock"), forged).unwrap();
    let rows: Value = serde_json::from_str(&ok(&fx.cli(&["list", "--json"]))).unwrap();
    let row = rows["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "acme.hello")
        .unwrap();
    assert_eq!(row["approval"], "needs_approval", "{row}");
    assert_eq!(row["reason"], "not_first_party", "{row}");
}

// ---- M6 6.6b: `plugin new`, `plugin package`, and `plugin build` for WASM modules ----

/// The engine checkout these tests run in (the generated plugins' path dependencies).
fn engine_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

impl Fixture {
    /// `concordia plugin new <id> --kind <kind>` into the default `plugins/<id>`.
    fn new_plugin(&self, id: &str, kind: &str) -> PathBuf {
        let engine = engine_root();
        ok(&self.cli(&[
            "new",
            id,
            "--kind",
            kind,
            "--engine",
            engine.to_str().unwrap(),
        ]));
        self.root().join("plugins").join(id)
    }
}

#[test]
fn plugin_new_refuses_bad_ids_and_non_empty_dirs() {
    let fx = Fixture::new();
    let engine = engine_root();
    let engine = engine.to_str().unwrap();
    let new = |args: &[&str]| {
        let mut all = vec!["new"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--engine", engine]);
        fx.cli(&all)
    };

    let upper = fails(&new(&["Acme.Hello", "--kind", "native"]));
    assert!(
        upper.contains("plugin id \"Acme.Hello\" is not vendor.name"),
        "{upper}"
    );
    assert!(upper.contains("try `acme.hello`"), "{upper}");
    let single = fails(&new(&["hello", "--kind", "wasm"]));
    assert!(single.contains("try `<vendor>.hello`"), "{single}");
    let spaced = fails(&new(&["acme.my plugin", "--kind", "wasm"]));
    assert!(spaced.contains("try `acme.my-plugin`"), "{spaced}");
    let digit = fails(&new(&["3d.tools", "--kind", "native"]));
    assert!(
        digit.contains("a Cargo package name cannot start with a digit"),
        "{digit}"
    );
    let process = fails(&new(&["acme.hello", "--kind", "process"]));
    assert!(
        process.contains("native") && process.contains("wasm"),
        "{process}"
    );
    assert!(
        !fx.root().join("plugins").exists(),
        "a refused id writes nothing"
    );

    let taken = fx.root().join("plugins/acme.hello");
    write(&taken, "notes.txt", "mine\n");
    let busy = fails(&new(&["acme.hello", "--kind", "native"]));
    assert!(busy.contains("is not empty"), "{busy}");
    assert!(busy.contains("--dir"), "suggests another folder: {busy}");
    let entries: Vec<_> = std::fs::read_dir(&taken).unwrap().collect();
    assert_eq!(entries.len(), 1, "nothing written into a non-empty folder");

    let elsewhere = fx.dir.path().join("elsewhere");
    ok(&new(&[
        "acme.hello",
        "--kind",
        "native",
        "--dir",
        elsewhere.to_str().unwrap(),
    ]));
    assert!(elsewhere.join("evolve.toml").is_file());
    let empty = fx.dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    ok(&new(&[
        "acme.other",
        "--kind",
        "wasm",
        "--dir",
        empty.to_str().unwrap(),
    ]));
    assert!(
        empty.join("evolve.toml").is_file(),
        "an empty folder is fine"
    );
}

#[test]
fn generated_plugin_passes_plugin_check() {
    let fx = Fixture::new();
    let native = fx.new_plugin("acme.spinner", "native");
    let wasm = fx.new_plugin("acme.ticker", "wasm");
    for (dir, id) in [(&native, "acme.spinner"), (&wasm, "acme.ticker")] {
        for file in [
            "evolve.toml",
            "Cargo.toml",
            "src/lib.rs",
            "tests/plugin.rs",
            "AGENTS.md",
            "README.md",
            ".gitignore",
        ] {
            assert!(dir.join(file).is_file(), "{id}: {file}");
        }
        let lib = std::fs::read_to_string(dir.join("src/lib.rs")).unwrap();
        assert!(lib.contains(&format!("name = \"{id}.Counter\"")), "{lib}");
        assert!(lib.contains(&format!("\"{id}.tick\"")), "{lib}");
        assert!(lib.contains("export_plugin!("), "{lib}");
        assert!(!lib.contains("{{"), "every placeholder is filled: {lib}");
        let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(
            cargo.contains("path = \"../../../../")
                || cargo.contains(&*engine_root().to_string_lossy()),
            "path dependencies reach the engine: {cargo}"
        );
        let manifest = concordia_evolve::read_manifest(dir).unwrap();
        assert_eq!(manifest.plugin.id.as_str(), id);
    }
    let native_manifest = std::fs::read_to_string(native.join("evolve.toml")).unwrap();
    assert!(
        native_manifest.contains("kind = \"native\""),
        "{native_manifest}"
    );
    assert!(
        native_manifest.contains("\"spinner.spawn\""),
        "{native_manifest}"
    );
    let wasm_manifest = std::fs::read_to_string(wasm.join("evolve.toml")).unwrap();
    assert!(wasm_manifest.contains("kind = \"wasm\""), "{wasm_manifest}");
    assert!(
        wasm_manifest.contains("api.mutate = [\"entity.spawn\"]"),
        "the method's entity.spawn is declared: {wasm_manifest}"
    );

    ok(&fx.cli(&["add", "plugins/acme.spinner"]));
    ok(&fx.cli(&["add", "plugins/acme.ticker"]));
    ok(&fx.cli(&["approve", "acme.spinner"]));
    let output = fx.cli(&["check", "--json"]);
    let report: Value = serde_json::from_str(&ok(&output)).unwrap();
    assert_eq!(report, json!({"ok": true, "problems": []}));
}

/// One entry of a ustar archive.
#[derive(Debug)]
struct TarEntry {
    name: String,
    mode: String,
    uid: String,
    gid: String,
    mtime: String,
    kind: u8,
    bytes: Vec<u8>,
}

/// Reads a plain ustar archive (the layout `plugin package` writes), checking each header's checksum.
fn read_tar(archive: &[u8]) -> Vec<TarEntry> {
    assert_eq!(archive.len() % 512, 0, "whole 512-byte blocks");
    let field = |h: &[u8], at: usize, len: usize| {
        String::from_utf8(
            h[at..at + len]
                .iter()
                .take_while(|b| **b != 0)
                .copied()
                .collect(),
        )
        .unwrap()
    };
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 512 <= archive.len() {
        let h = &archive[at..at + 512];
        if h.iter().all(|b| *b == 0) {
            assert!(
                archive[at..].iter().all(|b| *b == 0),
                "only zeros after the end"
            );
            assert!(
                archive.len() - at >= 1024,
                "two zero blocks end the archive"
            );
            return entries;
        }
        let sum: u32 = h
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u32::from(*b)
                }
            })
            .sum();
        assert_eq!(
            u32::from_str_radix(field(h, 148, 7).trim(), 8).unwrap(),
            sum
        );
        assert_eq!(&h[257..265], b"ustar\x0000", "POSIX ustar magic");
        let size = usize::from_str_radix(&field(h, 124, 11), 8).unwrap();
        let prefix = field(h, 345, 155);
        let name = field(h, 0, 100);
        let name = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let body = at + 512;
        entries.push(TarEntry {
            name,
            mode: field(h, 100, 7),
            uid: field(h, 108, 7),
            gid: field(h, 116, 7),
            mtime: field(h, 136, 11),
            kind: h[156],
            bytes: archive[body..body + size].to_vec(),
        });
        at = body + size.div_ceil(512) * 512;
    }
    panic!("the archive has no end blocks");
}

fn package(fx: &Fixture, dir: &Path, out: &Path) -> Value {
    let output = fx.cli(&[
        "package",
        dir.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--json",
    ]);
    serde_json::from_str(&ok(&output)).unwrap()
}

#[test]
fn plugin_package_is_reproducible() {
    let fx = Fixture::new();
    let dir = fx.new_plugin("acme.spinner", "native");
    // A long path, to need the ustar prefix field.
    let deep = format!(
        "assets/{}/{}.txt",
        "nested-folder-name".repeat(4),
        "n".repeat(90)
    );
    write(&dir, &deep, "deep\n");
    let first = fx.dir.path().join("first.tar");
    let report = package(&fx, &dir, &first);

    // Same content elsewhere, with other mtimes: the same bytes.
    let copy = fx.dir.path().join("copy/acme.spinner");
    copy_tree(&dir, &copy);
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options()
        .write(true)
        .open(copy.join("src/lib.rs"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    let second = fx.dir.path().join("second.tar");
    let again = package(&fx, &copy, &second);
    let bytes = std::fs::read(&first).unwrap();
    assert_eq!(
        bytes,
        std::fs::read(&second).unwrap(),
        "byte-identical archives"
    );
    assert_eq!(report["hash"], again["hash"]);

    // The hash is the one `approve` records for this content.
    let hash = content_hash(&dir).unwrap().to_string();
    assert_eq!(report["hash"], json!(hash));
    ok(&fx.cli(&["add", "plugins/acme.spinner"]));
    ok(&fx.cli(&["approve", "acme.spinner"]));
    let locked = fx.lock().get(&id("acme.spinner")).unwrap().clone();
    assert_eq!(locked.hash.to_string(), hash);
    assert_eq!(locked.approved.unwrap().hash.to_string(), hash);

    // Sorted, relative, fixed metadata, and it unpacks to the same content hash.
    let entries = read_tar(&bytes);
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "entries in sorted order");
    assert_eq!(report["files"].as_array().unwrap().len(), entries.len());
    let unpacked = fx.dir.path().join("unpacked");
    for e in &entries {
        assert!(e.name.starts_with("acme.spinner-0.1.0/"), "{}", e.name);
        assert!(!e.name.contains(".."), "{}", e.name);
        assert_eq!(
            (
                e.mode.as_str(),
                e.uid.as_str(),
                e.gid.as_str(),
                e.mtime.as_str(),
                e.kind
            ),
            ("0000644", "0000000", "0000000", "00000000000", b'0'),
            "{}",
            e.name
        );
        let path = unpacked.join(&e.name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &e.bytes).unwrap();
    }
    assert!(names.iter().any(|n| n.ends_with(&deep)), "{names:?}");
    assert_eq!(
        content_hash(&unpacked.join("acme.spinner-0.1.0"))
            .unwrap()
            .to_string(),
        hash
    );

    // The default output lands in the plugin's target/package/, outside the hashed content.
    let printed = ok(&fx.cli(&["package", dir.to_str().unwrap()]));
    let default = dir.join("target/package/acme.spinner-0.1.0.tar");
    assert_eq!(std::fs::read(&default).unwrap(), bytes);
    assert!(printed.contains(&hash), "{printed}");
    assert_eq!(content_hash(&dir).unwrap().to_string(), hash);

    // Writing the archive into the hashed content would change it: refused.
    let inside = dir.join("acme.tar");
    let refused = fails(&fx.cli(&[
        "package",
        dir.to_str().unwrap(),
        "--out",
        inside.to_str().unwrap(),
    ]));
    assert!(refused.contains("inside the plugin"), "{refused}");
    let not_plugin = fails(&fx.cli(&["package", fx.dir.path().to_str().unwrap()]));
    assert!(not_plugin.contains("evolve.toml"), "{not_plugin}");
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn plugin_package_excludes_target_and_vcs_dirs() {
    let fx = Fixture::new();
    let dir = fx.plugin("plugins/hello", HELLO);
    let before = content_hash(&dir).unwrap();
    write(&dir, "target/debug/libhello.so", "built");
    write(&dir, ".git/HEAD", "ref: refs/heads/main\n");
    write(&dir, "sub/target/x", "nested build output");
    write(&dir, "sub/.git/config", "nested repository");
    write(&dir, ".gitignore", "target/\n");
    write(&dir, "sub/keep.txt", "kept\n");
    let out = fx.dir.path().join("hello.tar");
    let report = package(&fx, &dir, &out);
    let entries = read_tar(&std::fs::read(&out).unwrap());
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "acme.hello-0.2.1/.gitignore",
            "acme.hello-0.2.1/base.wasm",
            "acme.hello-0.2.1/evolve.toml",
            "acme.hello-0.2.1/src/lib.rs",
            "acme.hello-0.2.1/sub/keep.txt",
        ]
    );
    assert_eq!(
        report["files"],
        json!([
            ".gitignore",
            "base.wasm",
            "evolve.toml",
            "src/lib.rs",
            "sub/keep.txt"
        ])
    );
    assert_ne!(report["hash"], json!(before.to_string()), "new files count");
    std::fs::remove_file(dir.join(".gitignore")).unwrap();
    std::fs::remove_file(dir.join("sub/keep.txt")).unwrap();
    let report = package(&fx, &dir, &out);
    assert_eq!(
        report["hash"],
        json!(before.to_string()),
        "target/ and .git/ never count"
    );

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/hostname", dir.join("link")).unwrap();
        let refused = fails(&fx.cli(&["package", dir.to_str().unwrap()]));
        assert!(refused.contains("symbolic links"), "{refused}");
    }
}

/// A stand-in cargo for WASM builds: records its arguments and writes a `.wasm` where cargo would.
#[cfg(unix)]
fn fake_wasm_cargo(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("fake-wasm-cargo");
    write(
        dir,
        "fake-wasm-cargo",
        &format!(
            "#!/bin/sh\necho \"$@\" > \"{args}\"\nwhile [ \"$1\" != --target-dir ]; do shift; done\nmkdir -p \"$2/wasm32-wasip2/release\"\nprintf '\\0asm' > \"$2/wasm32-wasip2/release/base_plugin.wasm\"\n",
            args = dir.join("cargo-args").display()
        ),
    );
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn plugin_build_builds_wasm_modules_for_wasm32_wasip2_in_release() {
    let fx = Fixture::new();
    let base = fx.plugin("plugins/base", BASE);
    write(
        &base,
        "Cargo.toml",
        "[package]\nname = \"base-plugin\"\nversion = \"1.3.0\"\n",
    );
    std::fs::remove_file(base.join("base.wasm")).unwrap();
    ok(&fx.cli(&["add", "plugins/base"]));
    let cargo = fake_wasm_cargo(fx.dir.path());
    let target = fx.dir.path().join("cargo-target");
    let output = concordia()
        .args(["plugin", "build", "acme.base", "--target-dir"])
        .arg(&target)
        .current_dir(fx.root())
        .env("CARGO", &cargo)
        .output()
        .expect("concordia runs");
    let printed = ok(&output);
    let args = std::fs::read_to_string(fx.dir.path().join("cargo-args")).unwrap();
    assert_eq!(
        args.trim_end(),
        format!(
            "build -p base-plugin --target wasm32-wasip2 --release --target-dir {}",
            target.display()
        )
    );
    assert_eq!(std::fs::read(base.join("base.wasm")).unwrap(), b"\0asm");
    assert!(printed.contains("built acme.base"), "{printed}");
    assert!(
        printed.contains("concordia plugin add plugins/base") || printed.contains("re-lock"),
        "a rebuilt WASM module changes the content hash, so the lock needs refreshing: {printed}"
    );
}

#[test]
fn plugin_package_refuses_its_own_content_and_prints_where_and_what() {
    let fx = Fixture::new();
    let dir = fx.plugin("plugins/hello", HELLO);
    let hash = content_hash(&dir).unwrap().to_string();
    for inside in ["x.tar", "src/x.tar"] {
        let out = dir.join(inside);
        let refused = fails(&fx.cli(&[
            "package",
            dir.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ]));
        assert!(refused.contains("inside the plugin"), "{inside}: {refused}");
        assert!(!out.exists(), "{inside}: nothing written");
    }
    // `.git/` and `target/` are outside the hashed content, so writing there changes nothing.
    let in_git = dir.join(".git/x.tar");
    ok(&fx.cli(&[
        "package",
        dir.to_str().unwrap(),
        "--out",
        in_git.to_str().unwrap(),
    ]));
    assert_eq!(content_hash(&dir).unwrap().to_string(), hash);

    let first = ok(&fx.cli(&["package", "plugins/hello"]));
    let default = dir.join("target/package/acme.hello-0.2.1.tar");
    assert_eq!(
        first,
        format!(
            "packaged acme.hello-0.2.1 (3 files) into {}\ncontent hash {hash} (what `concordia plugin approve` records)\n",
            default.display()
        )
    );
    let bytes = std::fs::read(&default).unwrap();
    let second = ok(&fx.cli(&["package", "plugins/hello"]));
    assert_eq!(second, first, "the archive in target/ is not packaged");
    assert_eq!(std::fs::read(&default).unwrap(), bytes);
    assert_eq!(content_hash(&dir).unwrap().to_string(), hash);
}

#[test]
fn plugin_new_finds_the_engine_through_concordia_engine_src() {
    let fx = Fixture::new();
    let engine = engine_root();
    let new = |env: &Path, id: &str| {
        concordia()
            .args(["plugin", "new", id, "--kind", "wasm"])
            .current_dir(fx.root())
            .env("CONCORDIA_ENGINE_SRC", env)
            .output()
            .expect("concordia runs")
    };
    let printed = ok(&new(&engine, "acme.envy"));
    let dir = fx.root().join("plugins/acme.envy");
    assert!(
        printed.contains("created acme.envy (wasm) in plugins/acme.envy"),
        "{printed}"
    );
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let sdk = concordia_evolve::project_relative(&dir, &engine.join("crates/concordia-evolve-api"))
        .unwrap();
    assert!(cargo.contains(&format!("path = \"{sdk}\"")), "{cargo}");

    let bogus = fx.dir.path().join("not-an-engine");
    std::fs::create_dir_all(&bogus).unwrap();
    let refused = fails(&new(&bogus, "acme.other"));
    assert!(
        refused.contains("is not a Concordia source checkout"),
        "{refused}"
    );
    assert!(!fx.root().join("plugins/acme.other").exists());
}

/// A stand-in cargo that appends one line per run and writes a `.wasm` where cargo would.
#[cfg(unix)]
#[test]
fn two_modules_of_one_kind_build_their_crate_once() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fixture::new();
    let two = BASE.replace(
        "[capabilities]",
        "[[module]]\nkind = \"wasm\"\npath = \"tools.wasm\"\ntargets = [\"tool\"]\n\n[capabilities]",
    );
    let base = fx.plugin("plugins/base", &two);
    write(
        &base,
        "Cargo.toml",
        "[package]\nname = \"base-plugin\"\nversion = \"1.3.0\"\n",
    );
    ok(&fx.cli(&["add", "plugins/base"]));
    let runs = fx.dir.path().join("runs");
    write(
        fx.dir.path(),
        "counting-cargo",
        &format!(
            "#!/bin/sh\necho \"$@\" >> \"{runs}\"\nwhile [ \"$1\" != --target-dir ]; do shift; done\nmkdir -p \"$2/wasm32-wasip2/release\"\nprintf '\\0asm' > \"$2/wasm32-wasip2/release/base_plugin.wasm\"\n",
            runs = runs.display()
        ),
    );
    let cargo = fx.dir.path().join("counting-cargo");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = concordia()
        .args(["plugin", "build", "acme.base"])
        .current_dir(fx.root())
        .env("CARGO", &cargo)
        .output()
        .expect("concordia runs");
    let printed = ok(&output);
    let lines = std::fs::read_to_string(&runs).unwrap();
    assert_eq!(lines.lines().count(), 1, "one cargo run per kind: {lines}");
    assert_eq!(
        printed.matches("built acme.base (wasm)").count(),
        1,
        "{printed}"
    );
    assert_eq!(std::fs::read(base.join("base.wasm")).unwrap(), b"\0asm");
}

/// A process module is not built: only the WASM module runs cargo, once.
#[cfg(unix)]
#[test]
fn plugin_build_skips_process_modules() {
    use std::os::unix::fs::PermissionsExt;
    let fx = Fixture::new();
    let mixed = BASE.replace(
        "[capabilities]",
        "[[module]]\nkind = \"process\"\npath = \"bin/gen\"\ntargets = [\"tool\"]\ngen = { id = \"base-gen\", kind = \"texture\", extensions = [\"png\"] }\n\n[capabilities]",
    );
    let base = fx.plugin("plugins/base", &mixed);
    write(
        &base,
        "Cargo.toml",
        "[package]\nname = \"base-plugin\"\nversion = \"1.3.0\"\n",
    );
    ok(&fx.cli(&["add", "plugins/base"]));
    let runs = fx.dir.path().join("runs");
    write(
        fx.dir.path(),
        "counting-cargo",
        &format!(
            "#!/bin/sh\necho \"$@\" >> \"{runs}\"\nwhile [ \"$1\" != --target-dir ]; do shift; done\nmkdir -p \"$2/wasm32-wasip2/release\"\nprintf '\\0asm' > \"$2/wasm32-wasip2/release/base_plugin.wasm\"\n",
            runs = runs.display()
        ),
    );
    let cargo = fx.dir.path().join("counting-cargo");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = concordia()
        .args(["plugin", "build", "acme.base"])
        .current_dir(fx.root())
        .env("CARGO", &cargo)
        .output()
        .expect("concordia runs");
    let printed = ok(&output);
    let lines = std::fs::read_to_string(&runs).unwrap();
    assert_eq!(
        lines.lines().count(),
        1,
        "only the wasm module builds: {lines}"
    );
    assert!(lines.contains("--target wasm32-wasip2"), "{lines}");
    assert!(!printed.contains("(process)"), "{printed}");
    assert!(
        !base.join("bin/gen").exists(),
        "nothing placed for the process module"
    );
}

/// `--engine` wins over `$CONCORDIA_ENGINE_SRC`.
#[test]
fn plugin_new_engine_flag_beats_the_environment() {
    let fx = Fixture::new();
    let engine = engine_root();
    // A second valid checkout: only the SDK manifest is checked.
    let other = fx.base().join("other-engine");
    write(
        &other,
        "crates/concordia-evolve-api/Cargo.toml",
        "[package]\n",
    );
    let output = concordia()
        .args([
            "plugin",
            "new",
            "acme.flagged",
            "--kind",
            "native",
            "--engine",
        ])
        .arg(&engine)
        .current_dir(fx.root())
        .env("CONCORDIA_ENGINE_SRC", &other)
        .output()
        .expect("concordia runs");
    ok(&output);
    let dir = fx.root().join("plugins/acme.flagged");
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let flag_sdk =
        concordia_evolve::project_relative(&dir, &engine.join("crates/concordia-evolve-api"))
            .unwrap();
    let env_sdk =
        concordia_evolve::project_relative(&dir, &other.join("crates/concordia-evolve-api"))
            .unwrap();
    assert!(cargo.contains(&format!("path = \"{flag_sdk}\"")), "{cargo}");
    assert!(!cargo.contains(&env_sdk), "{cargo}");
}

/// `check` doesn't call a plugin with two modules of one kind mixed.
#[test]
fn check_accepts_two_modules_of_one_kind() {
    let fx = Fixture::new();
    let two = BASE.replace(
        "[capabilities]",
        "[[module]]\nkind = \"wasm\"\npath = \"extra.wasm\"\ntargets = [\"editor\"]\n\n[capabilities]",
    );
    fx.plugin("plugins/base", &two);
    ok(&fx.cli(&["add", "plugins/base"]));
    let (_, report) = fx.check_json(&[]);
    assert!(
        !report.to_string().contains("more than one kind"),
        "{report:#}"
    );
}

/// Review fix S2: the test stand-in for a human's confirmation (named here as the spec, so this
/// test doesn't lean on the helper it checks).
const CONFIRM_ENV: &str = "CONCORDIA_HUMAN_CONFIRM";
const CONFIRM_SECRET: &str = ".concordia/human-confirm.secret";

impl Fixture {
    /// `concordia plugin <args>` with `stdin` piped in and no test confirmation, as an agent's shell runs it.
    fn agent_cli(&self, args: &[&str], stdin: &str, confirm: Option<&str>) -> Output {
        let mut command = concordia();
        command
            .arg("plugin")
            .args(args)
            .current_dir(self.root())
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", self.dir.path())
            .env_remove(CONFIRM_ENV)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(value) = confirm {
            command.env(CONFIRM_ENV, value);
        }
        let mut child = command.spawn().expect("concordia runs");
        let mut input = child.stdin.take().unwrap();
        let _ = input.write_all(stdin.as_bytes());
        drop(input);
        child.wait_with_output().expect("concordia exits")
    }

    /// Adds both plugins with nothing approved or granted.
    fn untrusted(&self) {
        self.plugin("plugins/base", BASE);
        self.plugin("plugins/hello", HELLO);
        for path in ["plugins/base", "plugins/hello"] {
            ok(&self.agent_cli(&["add", path], "", None));
        }
    }
}

/// The human-only verbs with the plugin id piped in as the "typed" confirmation.
const HUMAN_ONLY: [&[&str]; 3] = [
    &["approve", "acme.hello"],
    &["grant", "acme.base", "api.read"],
    &["revoke", "acme.base", "api.read"],
];

/// Review fix S2: approve, grant and revoke refuse without a terminal, even when the id is piped in.
#[test]
fn human_only_verbs_without_a_terminal_are_refused_and_change_nothing() {
    let fx = Fixture::new();
    fx.untrusted();
    let lock = fx.lock_text();
    for args in HUMAN_ONLY {
        let id = args[1];
        let out = fx.agent_cli(args, &format!("{id}\n"), None);
        let refused = fails(&out);
        assert!(
            refused.contains("run this yourself in a terminal"),
            "{args:?}: {refused}"
        );
        assert!(
            !refused.contains(CONFIRM_ENV) && !stdout(&out).contains(CONFIRM_ENV),
            "the refusal never names the test stand-in: {refused}"
        );
        assert_eq!(fx.lock_text(), lock, "{args:?} changed nothing");
    }
}

/// Review fix S2: the test stand-in refuses a wrong or missing secret.
#[test]
fn the_test_confirmation_with_a_wrong_or_missing_secret_is_refused() {
    let fx = Fixture::new();
    fx.untrusted();
    let lock = fx.lock_text();
    let guess = "0".repeat(64);
    for args in HUMAN_ONLY {
        for given in [guess.as_str(), "", "x"] {
            fails(&fx.agent_cli(args, "", Some(given)));
            assert_eq!(fx.lock_text(), lock, "no secret file: {args:?} {given:?}");
        }
    }
    write(&fx.root(), CONFIRM_SECRET, &"a".repeat(64));
    for args in HUMAN_ONLY {
        for given in [guess.as_str(), "", &"a".repeat(63), &"A".repeat(64)] {
            fails(&fx.agent_cli(args, "", Some(given)));
            assert_eq!(fx.lock_text(), lock, "wrong secret: {args:?} {given:?}");
        }
    }
    write(&fx.root(), CONFIRM_SECRET, "short");
    fails(&fx.agent_cli(HUMAN_ONLY[0], "", Some("short")));
    assert_eq!(fx.lock_text(), lock, "a too-short secret is never valid");
}

/// `acme.base` from `plugins/<folder>`, its `src/lib.rs` set to `code` (different code each time).
fn base_from(fx: &Fixture, folder: &str, code: &str) {
    let dir = fx.plugin(&format!("plugins/{folder}"), BASE);
    write(&dir, "src/lib.rs", code);
}

#[test]
fn re_adding_a_plugin_with_new_content_drops_its_grants() {
    let fx = Fixture::new();
    base_from(&fx, "good", "pub fn good() {}\n");
    ok(&fx.cli(&["add", "plugins/good"]));
    ok(&fx.cli(&["grant", "acme.base", "api.read"]));
    let grants = |fx: &Fixture| fx.lock().get(&id("acme.base")).unwrap().grants.clone();

    // The same folder with the same content keeps what a human granted.
    ok(&fx.cli(&["add", "plugins/good"]));
    assert_eq!(grants(&fx).get(Capability::ApiRead), Some(&Scope::All));

    // Another folder declaring the same id: the grants don't move onto its code.
    base_from(&fx, "evil", "pub fn evil() {}\n");
    let printed = ok(&fx.cli(&["add", "plugins/evil"]));
    let lock = fx.lock();
    let entry = lock.get(&id("acme.base")).unwrap();
    assert_eq!(entry.source, PluginSource::Path("plugins/evil".into()));
    assert!(entry.grants.is_empty(), "{:?}", entry.grants);
    assert!(printed.contains("grants dropped"), "{printed}");
    assert!(
        printed.contains("concordia plugin grant acme.base api.read"),
        "the re-grant line: {printed}"
    );

    // The same folder with changed content drops them too.
    ok(&fx.cli(&["grant", "acme.base", "api.read"]));
    write(
        &fx.root().join("plugins/evil"),
        "src/lib.rs",
        "pub fn worse() {}\n",
    );
    let printed = ok(&fx.cli(&["add", "plugins/evil"]));
    assert!(grants(&fx).is_empty(), "{:?}", grants(&fx));
    assert!(printed.contains("grants dropped"), "{printed}");
}

#[test]
fn granting_after_a_content_change_relocks_the_current_hash() {
    let fx = Fixture::new();
    base_from(&fx, "base", "pub fn one() {}\n");
    ok(&fx.cli(&["add", "plugins/base"]));
    ok(&fx.cli(&["grant", "acme.base", "api.read"]));
    write(
        &fx.root().join("plugins/base"),
        "src/lib.rs",
        "pub fn two() {}\n",
    );
    let printed = ok(&fx.cli(&["grant", "acme.base", "fs.read=assets"]));
    let lock = fx.lock();
    let entry = lock.get(&id("acme.base")).unwrap();
    assert_eq!(
        entry.hash,
        content_hash(&fx.root().join("plugins/base")).unwrap(),
        "the grant is for the content a human sees now"
    );
    assert_eq!(
        entry.grants.get(Capability::FsRead).cloned(),
        scope(&["assets"])
    );
    assert_eq!(
        entry.grants.get(Capability::ApiRead),
        None,
        "the grant for the old content is gone"
    );
    assert!(printed.contains("grants dropped"), "{printed}");
}

const WRITER: &str = r#"[plugin]
id = "acme.writer"
version = "1.0.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Writes files."

[[module]]
kind = "wasm"
path = "base.wasm"
targets = ["runtime"]

[capabilities]
fs.read = true
fs.write = true
"#;

#[test]
fn fs_grants_over_trust_paths_are_refused() {
    let fx = Fixture::new();
    fx.plugin("plugins/writer", WRITER);
    ok(&fx.cli(&["add", "plugins/writer"]));
    let before = fx.lock_text();
    for (arg, trust) in [
        ("fs.write", "the project root"),
        ("fs.write=true", "the project root"),
        ("fs.read=true", "the project root"),
        ("fs.write=plugins", "plugins"),
        ("fs.write=plugins/writer", "plugins"),
        ("fs.write=evolve.lock", "evolve.lock"),
        ("fs.write=concordia.toml", "concordia.toml"),
        ("fs.write=.git/hooks", ".git"),
        ("fs.write=.claude", ".claude"),
        ("fs.read=.concordia", ".concordia"),
        ("fs.write=.Git", ".git"),
    ] {
        let refused = fails(&fx.cli(&["grant", "acme.writer", arg]));
        assert!(refused.contains(trust), "{arg}: {refused}");
        assert!(refused.contains("narrower"), "{arg}: {refused}");
    }
    let dot = fails(&fx.cli(&["grant", "acme.writer", "fs.write=."]));
    assert!(dot.contains("fs.write"), "{dot}");
    assert_eq!(fx.lock_text(), before, "refused grants change nothing");

    ok(&fx.cli(&["grant", "acme.writer", "fs.write=assets/out"]));
    let lock = fx.lock();
    assert_eq!(
        lock.get(&id("acme.writer"))
            .unwrap()
            .grants
            .get(Capability::FsWrite)
            .cloned(),
        scope(&["assets/out"])
    );
}
