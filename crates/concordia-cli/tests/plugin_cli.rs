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

    fn root(&self) -> PathBuf {
        self.dir.path().join("game")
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

    fn cli_as(&self, args: &[&str], gitconfig: Option<&Path>, user: &str) -> Output {
        let empty = self.dir.path().join("no-gitconfig");
        concordia()
            .arg("plugin")
            .args(args)
            .current_dir(self.root())
            .env("GIT_CONFIG_GLOBAL", gitconfig.unwrap_or(&empty))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", self.dir.path())
            .env("USER", user)
            .output()
            .expect("concordia runs")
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
