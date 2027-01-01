//! `evolve.toml` and `[plugins]` parsing (M6 6.1).

use concordia_command::{Actor, ActorKind};
use concordia_evolve::{
    ManifestError, ModuleKind, PluginId, PluginManifest, PluginSource, PluginsSection, Scope,
    Target,
};

const GOOD: &str = r#"
[plugin]
id = "acme.hello"
version = "0.2.1"
concordia = ">=0.0.0"
evolve_api = "^0.1"
license = "MIT OR Apache-2.0"
description = "Says hello."

[[module]]
kind = "native"
path = "native"
targets = ["runtime", "editor"]

[[module]]
kind = "wasm"
path = "wasm/hello.wasm"
targets = ["runtime"]

[[module]]
kind = "process"
path = "bin/gen"
targets = ["tool"]
gen = { id = "acme-gen", kind = "texture", extensions = ["png"] }

[dependencies]
"acme.base" = "^1.2"

[capabilities]
fs.read = ["assets"]
api.read = true

[provides]
components = ["acme.hello.Greeter"]
methods = ["hello.greet"]
"#;

fn without_line(text: &str, key: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with(&format!("{key} =")))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn manifest_parses_and_validates_required_fields() {
    let manifest = PluginManifest::parse(GOOD).unwrap();
    assert_eq!(manifest.plugin.id.as_str(), "acme.hello");
    assert_eq!(manifest.plugin.version.to_string(), "0.2.1");
    assert_eq!(manifest.plugin.license.to_string(), "MIT OR Apache-2.0");
    assert_eq!(manifest.plugin.description, "Says hello.");
    let kinds: Vec<ModuleKind> = manifest.modules.iter().map(|m| m.kind).collect();
    assert_eq!(
        kinds,
        [ModuleKind::Native, ModuleKind::Wasm, ModuleKind::Process]
    );
    assert_eq!(
        manifest.modules[0].targets,
        [Target::Runtime, Target::Editor]
    );
    assert_eq!(manifest.modules[2].targets, [Target::Tool]);
    let base = PluginId::new("acme.base").unwrap();
    assert_eq!(manifest.dependencies[&base].to_string(), "^1.2");
    assert_eq!(
        manifest.capabilities.fs.read,
        Some(Scope::Only(vec!["assets".into()]))
    );
    assert_eq!(manifest.capabilities.api.read, Some(Scope::All));
    assert_eq!(manifest.capabilities.net, None);
    assert_eq!(manifest.provides.methods, ["hello.greet"]);

    for field in [
        "id",
        "version",
        "concordia",
        "evolve_api",
        "license",
        "description",
    ] {
        let err = PluginManifest::parse(&without_line(GOOD, field)).unwrap_err();
        assert!(
            err.to_string().contains(&format!("`{field}`")),
            "{field}: {err}"
        );
    }

    let bad_version = GOOD.replace("version = \"0.2.1\"", "version = \"1.x\"");
    let err = PluginManifest::parse(&bad_version).unwrap_err();
    assert!(err.to_string().contains("version"), "{err}");

    let bad_target = GOOD.replace("targets = [\"tool\"]", "targets = []");
    let err = PluginManifest::parse(&bad_target).unwrap_err();
    assert!(err.to_string().contains("targets"), "{err}");

    let escaping = GOOD.replace("path = \"native\"", "path = \"../outside\"");
    let err = PluginManifest::parse(&escaping).unwrap_err();
    assert!(err.to_string().contains("path"), "{err}");

    let self_dep = GOOD.replace("\"acme.base\" = \"^1.2\"", "\"acme.hello\" = \"*\"");
    let err = PluginManifest::parse(&self_dep).unwrap_err();
    assert!(err.to_string().contains("itself"), "{err}");
}

#[test]
fn unknown_manifest_field_is_an_error_with_suggestion() {
    let typo = GOOD.replace("description =", "descripton =");
    let err = PluginManifest::parse(&typo).unwrap_err();
    match &err {
        ManifestError::UnknownField {
            field, suggestion, ..
        } => {
            assert_eq!(field, "descripton");
            assert_eq!(suggestion.as_deref(), Some("description"));
        }
        other => panic!("expected UnknownField, got {other:?}"),
    }
    assert!(
        err.to_string().contains("did you mean `description`"),
        "{err}"
    );

    let module_typo = GOOD.replace("targets = [\"tool\"]", "targts = [\"tool\"]");
    let err = PluginManifest::parse(&module_typo).unwrap_err();
    assert!(err.to_string().contains("did you mean `targets`"), "{err}");

    let bad_target = GOOD.replace("targets = [\"tool\"]", "targets = [\"tools\"]");
    let err = PluginManifest::parse(&bad_target).unwrap_err();
    assert!(err.to_string().contains("did you mean `tool`"), "{err}");

    let section = format!("{GOOD}\n[dependancies]\n");
    let err = PluginManifest::parse(&section).unwrap_err();
    assert!(
        err.to_string().contains("did you mean `dependencies`"),
        "{err}"
    );
}

#[test]
fn plugin_id_must_be_vendor_dot_name() {
    for good in [
        "acme.hello",
        "acme.hello-world",
        "concordia.obj",
        "a1.b2.c3",
    ] {
        let id = PluginId::new(good).unwrap();
        assert_eq!(id.as_str(), good);
        assert!(
            Actor::new(ActorKind::Tool, id.as_str(), None).is_ok(),
            "{good} must fit the actor grammar"
        );
    }
    let long = format!("acme.{}", "x".repeat(60));
    for bad in [
        "hello",
        "Acme.hello",
        "acme..hello",
        ".acme.hello",
        "acme.hello.",
        "acme.hello_world",
        "acme.hello world",
        "-acme.hello",
        "",
        long.as_str(),
    ] {
        let err = PluginId::new(bad).unwrap_err();
        assert!(err.to_string().contains("plugin id"), "{bad}: {err}");
    }

    let bad = GOOD.replace("id = \"acme.hello\"", "id = \"hello\"");
    let err = PluginManifest::parse(&bad).unwrap_err();
    assert!(err.to_string().contains("vendor.name"), "{err}");
}

#[test]
fn reserved_extension_points_are_refused_with_the_backlog_pointer() {
    for point in ["editor_panels", "render_passes"] {
        let text = format!("{GOOD}{point} = [\"x\"]\n");
        let err = PluginManifest::parse(&text).unwrap_err();
        assert!(
            matches!(&err, ManifestError::ReservedExtensionPoint { point: p } if p == point),
            "{err:?}"
        );
        let message = err.to_string();
        assert!(
            message.contains("Evolve editor panels and render passes"),
            "{message}"
        );
        assert!(message.contains("plans/later-backlog.md"), "{message}");
    }
}

#[derive(Debug, serde::Deserialize)]
struct Project {
    plugins: PluginsSection,
}

fn plugins(body: &str) -> Result<PluginsSection, toml::de::Error> {
    toml::from_str::<Project>(&format!("[plugins]\n{body}\n")).map(|p| p.plugins)
}

const REV: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn git_sources_must_pin_a_revision() {
    let section = plugins(&format!(
        "\"acme.local\" = {{ path = \"plugins/local\" }}\n\
         \"acme.remote\" = {{ git = \"https://example.com/remote.git\", rev = \"{REV}\", enabled = false }}\n\
         \"acme.gpl\" = {{ path = \"plugins/gpl\", license_override = \"internal tool only\" }}"
    ))
    .unwrap();
    let local = &section[&PluginId::new("acme.local").unwrap()];
    assert_eq!(local.source, PluginSource::Path("plugins/local".into()));
    assert!(local.enabled, "enabled defaults to true");
    let remote = &section[&PluginId::new("acme.remote").unwrap()];
    match &remote.source {
        PluginSource::Git { url, rev } => {
            assert_eq!(url, "https://example.com/remote.git");
            assert_eq!(rev.as_str(), REV);
        }
        other => panic!("expected git, got {other:?}"),
    }
    assert!(!remote.enabled);
    let gpl = &section[&PluginId::new("acme.gpl").unwrap()];
    assert_eq!(gpl.license_override.as_deref(), Some("internal tool only"));

    for (body, needle) in [
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\", rev = \"main\" }",
            "40",
        ),
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\", rev = \"0123abc\" }",
            "40",
        ),
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\", branch = \"main\" }",
            "pin",
        ),
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\", tag = \"v1.0.0\" }",
            "pin",
        ),
        ("\"acme.x\" = { git = \"https://e.com/x.git\" }", "rev"),
        ("\"acme.x\" = { }", "path"),
        (
            "\"acme.x\" = { path = \"p\", git = \"https://e.com/x.git\" }",
            "both",
        ),
        ("\"acme.x\" = { path = \"/abs/p\" }", "relative"),
        ("\"x\" = { path = \"p\" }", "vendor.name"),
        ("\"acme.x\" = { pth = \"p\" }", "pth"),
    ] {
        let err = plugins(body).unwrap_err();
        assert!(err.to_string().contains(needle), "{body}: {err}");
    }
}

// --- Coverage for paths the mutation review found unreached (6.1 follow-up). ---

#[test]
fn manifest_refuses_blank_descriptions_repeated_targets_and_outside_paths() {
    let blank = GOOD.replace("description = \"Says hello.\"", "description = \"  \"");
    let err = PluginManifest::parse(&blank).unwrap_err();
    assert!(
        err.to_string().contains("`description` must not be empty"),
        "{err}"
    );

    let repeated = GOOD.replace("targets = [\"tool\"]", "targets = [\"tool\", \"tool\"]");
    let err = PluginManifest::parse(&repeated).unwrap_err();
    assert!(
        err.to_string().contains("must not repeat a target"),
        "{err}"
    );

    for path in ["/abs", "a\\\\b", "c:x", "a//b"] {
        let text = GOOD.replace("path = \"native\"", &format!("path = \"{path}\""));
        let err = PluginManifest::parse(&text).unwrap_err();
        assert!(err.to_string().contains("module path"), "{path}: {err}");
    }
}

#[test]
fn manifest_capabilities_are_validated_and_false_means_absent() {
    let bad_dir = GOOD.replace("fs.read = [\"assets\"]", "fs.read = [\"../up\"]");
    let err = PluginManifest::parse(&bad_dir).unwrap_err();
    assert!(err.to_string().contains("fs.read"), "{err}");

    let bad_type = GOOD.replace("api.read = true", "api.read = \"yes\"");
    let err = PluginManifest::parse(&bad_type).unwrap_err();
    assert!(
        err.to_string()
            .contains("api.read must be true, false or a list"),
        "{err}"
    );

    let empty = GOOD.replace("api.read = true", "api.read = []");
    let err = PluginManifest::parse(&empty).unwrap_err();
    assert!(err.to_string().contains("empty list"), "{err}");

    let off = GOOD.replace("api.read = true", "api.read = false\nnet = false");
    let manifest = PluginManifest::parse(&off).unwrap();
    assert_eq!(manifest.capabilities.api.read, None);
    assert_eq!(manifest.capabilities.net, None);
}

#[test]
fn plugin_id_last_segment_is_the_method_prefix() {
    assert_eq!(
        PluginId::new("acme.tools.obj").unwrap().last_segment(),
        "obj"
    );
    assert_eq!(PluginId::new("acme.hello").unwrap().last_segment(), "hello");
}

#[test]
fn source_errors_are_specific() {
    for (body, phrase) in [
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\", branch = \"main\" }",
            "replace `branch = \"main\"`",
        ),
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\", tag = \"v1\" }",
            "replace `tag = \"v1\"`",
        ),
        (
            "\"acme.x\" = { git = \"https://e.com/x.git\" }",
            "add `rev = ",
        ),
        ("\"acme.x\" = { }", "a plugin source needs `path"),
        (
            &format!("\"acme.x\" = {{ path = \"p\", rev = \"{REV}\" }}"),
            "`rev` only applies to a `git` source",
        ),
        (
            &format!("\"acme.x\" = {{ git = \" \", rev = \"{REV}\" }}"),
            "git URL must not be empty",
        ),
        (
            "\"acme.x\" = { path = \"p\", license_override = \" \" }",
            "license_override needs a reason",
        ),
    ] {
        let err = plugins(body).unwrap_err();
        assert!(err.to_string().contains(phrase), "{body}: {err}");
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize, PartialEq)]
struct Written {
    plugins: PluginsSection,
}

#[test]
fn plugin_entries_serialise_only_what_differs_from_the_default() {
    let text = format!(
        "[plugins]\n\"acme.a\" = {{ path = \"plugins/a\" }}\n\
         \"acme.b\" = {{ git = \"https://e.com/b.git\", rev = \"{REV}\", enabled = false, \
         license_override = \"demo\" }}\n"
    );
    let parsed: Written = toml::from_str(&text).unwrap();
    let out = toml::to_string(&parsed).unwrap();
    assert!(out.contains("enabled = false"), "{out}");
    assert_eq!(
        out.matches("enabled").count(),
        1,
        "enabled = true is omitted: {out}"
    );
    assert!(out.contains("license_override = \"demo\""), "{out}");
    assert!(!out.contains("branch") && !out.contains("tag"), "{out}");
    assert_eq!(toml::from_str::<Written>(&out).unwrap(), parsed);
}

const PROCESS: &str = r#"
[plugin]
id = "acme.echo"
version = "0.1.0"
concordia = ">=0.0.0"
evolve_api = "^0.1"
license = "MIT"
description = "Echoes."

[[module]]
kind = "process"
path = "bin/echo.py"
targets = ["tool"]
launcher = ["python3", "-I"]
args = ["--quiet"]
timeout_s = 30
gen = { id = "echo", kind = "texture", extensions = ["txt"] }
"#;

/// A process module (M6 6.7b) declares its launcher, args, timeout and gen provider.
#[test]
fn process_module_declares_its_launcher_and_gen_provider() {
    let manifest = PluginManifest::parse(PROCESS).unwrap();
    let process = manifest.modules[0]
        .process
        .as_ref()
        .expect("process fields");
    assert_eq!(process.launcher, ["python3", "-I"]);
    assert_eq!(process.args, ["--quiet"]);
    assert_eq!(process.timeout_s.map(|t| t.get()), Some(30));
    let generator = &process.generator;
    assert_eq!(
        (generator.id.as_str(), generator.kind.as_str()),
        ("echo", "texture")
    );
    assert_eq!(generator.extensions, ["txt"]);
    // The optional fields default when absent (GOOD's process module gives only `gen`).
    let good = PluginManifest::parse(GOOD).unwrap();
    let process = good.modules[2].process.as_ref().expect("process fields");
    assert!(process.launcher.is_empty() && process.args.is_empty() && process.timeout_s.is_none());
    assert_eq!(process.generator.id, "acme-gen");
    assert!(good.modules[0].process.is_none(), "native has none");
}

/// In M6 a process module is a gen provider, so one without `gen` is refused with the line to
/// add (never accepted to run nothing).
#[test]
fn process_module_without_gen_is_refused_with_a_suggestion() {
    let text = PROCESS.replace(
        "gen = { id = \"echo\", kind = \"texture\", extensions = [\"txt\"] }\n",
        "",
    );
    assert_ne!(text, PROCESS);
    let err = PluginManifest::parse(&text).unwrap_err().to_string();
    for part in [
        "process module",
        "gen = { id = ",
        "kind = ",
        "extensions = ",
    ] {
        assert!(err.contains(part), "{part:?} in {err}");
    }
}

/// A module's process fields survive serialisation (the lock's module rows) and read back.
#[test]
fn process_module_fields_roundtrip_through_toml() {
    let manifest = PluginManifest::parse(PROCESS).unwrap();
    let module = &manifest.modules[0];
    let text = toml::to_string(module).unwrap();
    let back: concordia_evolve::ModuleDecl = toml::from_str(&text).unwrap();
    assert_eq!(&back, module, "{text}");
    assert!(
        text.contains("timeout_s = 30") && text.contains("[gen]"),
        "{text}"
    );
}

/// Process fields are refused on other kinds, a bad provider is refused naming the field, and
/// an executable where the content hash doesn't look (`target/`, `.git/`) is refused.
#[test]
fn process_module_fields_are_validated() {
    for (from, to, needle) in [
        ("kind = \"process\"", "kind = \"native\"", "launcher"),
        ("timeout_s = 30", "timeout_s = 0", "timeout_s"),
        ("id = \"echo\"", "id = \"Echo\"", "echo"),
        ("kind = \"texture\"", "kind = \"Texture\"", "kind"),
        ("extensions = [\"txt\"]", "extensions = []", "extensions"),
        (
            "extensions = [\"txt\"]",
            "extensions = [\".txt\"]",
            "extension",
        ),
        ("path = \"bin/echo.py\"", "path = \"target/echo\"", "target"),
        ("path = \"bin/echo.py\"", "path = \"bin/.git/echo\"", ".git"),
        (
            "path = \"bin/echo.py\"",
            "path = \"bin/target/x\"",
            "target",
        ),
        ("path = \"bin/echo.py\"", "path = \".git/x\"", ".git"),
        (
            "launcher = [\"python3\", \"-I\"]",
            "launcher = [\"\"]",
            "launcher",
        ),
    ] {
        let text = PROCESS.replace(from, to);
        assert_ne!(text, PROCESS, "{from}");
        let err = PluginManifest::parse(&text).unwrap_err().to_string();
        assert!(err.contains(needle), "{to}: {err}");
    }
}

/// M6 review S9: the content hash covers neither a program named by path nor files in skipped
/// folders, and macOS and Windows open `target/` as `Target/`.
#[test]
fn process_launchers_cannot_run_unhashed_files() {
    let parse = |from: &str, to: &str| {
        let text = PROCESS.replace(from, to);
        assert_ne!(text, PROCESS, "{from}");
        PluginManifest::parse(&text).map_err(|e| e.to_string())
    };
    let launcher = "launcher = [\"python3\", \"-I\"]";
    for refused in [
        r#"["target/evil"]"#,
        r#"["./run"]"#,
        r#"["bin/run"]"#,
        r#"["/usr/bin/python3"]"#,
        r#"["..\\run.exe"]"#,
        r#"["C:run.exe"]"#,
        r#"["python3", "target/evil.py"]"#,
        r#"["python3", "Target/evil.py"]"#,
        r#"["python3", "--init=target/evil.py"]"#,
        r#"["python3", ".GIT/hooks/x"]"#,
        r#"["python3", "../evil.py"]"#,
        r#"["python3", "/tmp/evil.py"]"#,
        r#"["python3", "C:\\evil.py"]"#,
    ] {
        let err = parse(launcher, &format!("launcher = {refused}")).unwrap_err();
        assert!(err.contains("`launcher`"), "{refused}: {err}");
    }
    for allowed in [
        r#"["python3"]"#,
        r#"["python3.12", "-I", "-X", "utf8"]"#,
        r#"["node", "--import", "lib/setup.mjs"]"#,
    ] {
        parse(launcher, &format!("launcher = {allowed}")).unwrap_or_else(|e| panic!("{e}"));
    }
    for path in ["Target/echo", "bin/TARGET/echo", ".Git/echo"] {
        let err = parse("path = \"bin/echo.py\"", &format!("path = {path:?}")).unwrap_err();
        assert!(err.contains("content hash skips"), "{path}: {err}");
    }
}

/// Each process-only field on its own makes a non-process module invalid.
#[test]
fn non_process_modules_refuse_each_process_field() {
    let wasm = PROCESS
        .replace("kind = \"process\"", "kind = \"wasm\"")
        .replace("path = \"bin/echo.py\"", "path = \"build/echo.wasm\"");
    let fields = [
        "launcher = [\"python3\", \"-I\"]\n",
        "args = [\"--quiet\"]\n",
        "timeout_s = 30\n",
        "gen = { id = \"echo\", kind = \"texture\", extensions = [\"txt\"] }\n",
    ];
    let bare = fields.iter().fold(wasm.clone(), |t, f| t.replace(f, ""));
    PluginManifest::parse(&bare).expect("a wasm module without process fields");
    for field in fields {
        let text = format!("{bare}{field}");
        let err = PluginManifest::parse(&text).unwrap_err().to_string();
        assert!(err.contains("only process modules take"), "{field}: {err}");
    }
}

/// An empty `args` entry is refused like an empty `launcher` one.
#[test]
fn process_module_refuses_an_empty_arg() {
    let text = PROCESS.replace("args = [\"--quiet\"]", "args = [\"--quiet\", \"\"]");
    assert_ne!(text, PROCESS);
    let err = PluginManifest::parse(&text).unwrap_err().to_string();
    assert!(err.contains("`args` entries must not be empty"), "{err}");
}

/// Two modules of one kind need one host: the plugin is not mixed.
#[test]
fn modules_of_one_kind_are_not_mixed() {
    let text = format!(
        "{PROCESS}\n[[module]]\nkind = \"process\"\npath = \"bin/other.py\"\ntargets = [\"tool\"]\n\
         gen = {{ id = \"other\", kind = \"texture\", extensions = [\"png\"] }}\n"
    );
    let manifest = PluginManifest::parse(&text).unwrap();
    assert_eq!(manifest.modules.len(), 2);
    assert_eq!(manifest.module_kinds(), [ModuleKind::Process]);
    assert_eq!(manifest.mixed_kinds(), None);
    let mixed = format!(
        "{PROCESS}\n[[module]]\nkind = \"wasm\"\npath = \"build/x.wasm\"\ntargets = [\"runtime\"]\n"
    );
    let mixed = PluginManifest::parse(&mixed)
        .unwrap()
        .mixed_kinds()
        .unwrap();
    assert_eq!(mixed.kinds, [ModuleKind::Process, ModuleKind::Wasm]);
}
