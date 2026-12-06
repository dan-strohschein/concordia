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
