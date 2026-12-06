//! `concordia plugin new` (M6 6.6b): a plugin crate from the template in `templates/plugin/`,
//! one template for both kinds (the source is the same; only the manifest, the crate's features
//! and WASM's `WasmPlugin` impl differ).

use std::path::{Path, PathBuf};

use crate::{EVOLVE_API_VERSION, ModuleKind, PluginId, project_relative};

/// The template's files: where each goes, and its text.
const FILES: [(&str, &str); 7] = [
    (
        "Cargo.toml",
        include_str!("../templates/plugin/Cargo.toml.tmpl"),
    ),
    (
        "evolve.toml",
        include_str!("../templates/plugin/evolve.toml.tmpl"),
    ),
    (
        "src/lib.rs",
        include_str!("../templates/plugin/src/lib.rs.tmpl"),
    ),
    (
        "tests/plugin.rs",
        include_str!("../templates/plugin/tests/plugin.rs.tmpl"),
    ),
    (
        "AGENTS.md",
        include_str!("../templates/plugin/AGENTS.md.tmpl"),
    ),
    (
        "README.md",
        include_str!("../templates/plugin/README.md.tmpl"),
    ),
    (
        ".gitignore",
        include_str!("../templates/plugin/gitignore.tmpl"),
    ),
];

/// The engine crate a plugin's path dependencies must find in the engine checkout.
const SDK_MANIFEST: &str = "crates/concordia-evolve-api/Cargo.toml";

/// Why `concordia plugin new` refused.
#[derive(Debug, thiserror::Error)]
pub enum ScaffoldError {
    /// The id is not `vendor.name`.
    #[error("{error}; try `{suggestion}`")]
    Id {
        /// The grammar error.
        error: crate::IdError,
        /// A valid id close to the one given.
        suggestion: String,
    },
    /// The id starts with a digit, which its crate name can't.
    #[error(
        "plugin id {id} starts with a digit, and a Cargo package name cannot start with a digit; start the vendor with a letter"
    )]
    CrateName {
        /// The id.
        id: PluginId,
    },
    /// A kind there is no template for.
    #[error("there is no {0:?} plugin template; use --kind native or --kind wasm")]
    Kind(ModuleKind),
    /// The target folder already holds files.
    #[error("{} is not empty; choose another folder with --dir, or empty it", dir.display())]
    NotEmpty {
        /// The folder.
        dir: PathBuf,
    },
    /// The engine checkout lacks the plugin SDK.
    #[error(
        "{} is not a Concordia source checkout (no {SDK_MANIFEST}); pass --engine <checkout> or set CONCORDIA_ENGINE_SRC", path.display()
    )]
    Engine {
        /// The folder given.
        path: PathBuf,
    },
    /// Writing a file failed.
    #[error("writing {}: {source}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
}

/// What `concordia plugin new` generates.
#[derive(Debug, Clone, Copy)]
pub struct NewPlugin<'a> {
    /// The plugin's id.
    pub id: &'a PluginId,
    /// `Native` or `Wasm`.
    pub kind: ModuleKind,
    /// The folder to write (created; must be absent or empty).
    pub dir: &'a Path,
    /// The Concordia source checkout its path dependencies point at.
    pub engine: &'a Path,
}

/// Validates `text` as a plugin id, suggesting a valid one when it isn't.
pub fn parse_new_id(text: &str) -> Result<PluginId, ScaffoldError> {
    let id = PluginId::new(text).map_err(|error| ScaffoldError::Id {
        error,
        suggestion: suggest_id(text),
    })?;
    if id.as_str().starts_with(|c: char| c.is_ascii_digit()) {
        return Err(ScaffoldError::CrateName { id });
    }
    Ok(id)
}

/// A valid id close to `text`: lowercased, other characters as `-`, and a `<vendor>.` prefix
/// when it has one segment.
pub fn suggest_id(text: &str) -> String {
    let segments: Vec<String> = text
        .split('.')
        .map(slug_segment)
        .filter(|s| !s.is_empty())
        .collect();
    match segments.as_slice() {
        [] => "<vendor>.<name>".to_owned(),
        [one] => format!("<vendor>.{one}"),
        many => many.join("."),
    }
}

/// Lowercase ASCII letters and digits, with every other run as one `-`, trimmed of `-`.
fn slug_segment(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

/// Writes a new plugin from the template; returns the files written, relative to its folder.
pub fn new_plugin(spec: NewPlugin<'_>) -> Result<Vec<&'static str>, ScaffoldError> {
    if !matches!(spec.kind, ModuleKind::Native | ModuleKind::Wasm) {
        return Err(ScaffoldError::Kind(spec.kind));
    }
    if !spec.engine.join(SDK_MANIFEST).is_file() {
        return Err(ScaffoldError::Engine {
            path: spec.engine.to_owned(),
        });
    }
    ensure_empty(spec.dir)?;
    let vars = variables(&spec)?;
    for (rel, template) in FILES {
        write(&spec.dir.join(rel), &render(template, &vars))?;
    }
    Ok(FILES.iter().map(|(rel, _)| *rel).collect())
}

/// Refuses a folder that holds anything; an absent folder is fine.
fn ensure_empty(dir: &Path) -> Result<(), ScaffoldError> {
    let io = |source| ScaffoldError::Io {
        path: dir.to_owned(),
        source,
    };
    match std::fs::read_dir(dir) {
        Ok(mut entries) => match entries.next() {
            None => Ok(()),
            Some(_) => Err(ScaffoldError::NotEmpty {
                dir: dir.to_owned(),
            }),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(e)),
    }
}

fn write(path: &Path, text: &str) -> Result<(), ScaffoldError> {
    let io = |source| ScaffoldError::Io {
        path: path.to_owned(),
        source,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    std::fs::write(path, text).map_err(io)
}

/// Fills every `{{name}}` in `template`.
fn render(template: &str, vars: &[(&str, String)]) -> String {
    let text = vars
        .iter()
        .fold(template.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{{{name}}}}}"), value)
        });
    debug_assert!(!text.contains("{{"), "a template placeholder is unfilled");
    text
}

/// The template's placeholders for `spec`.
fn variables(spec: &NewPlugin<'_>) -> Result<Vec<(&'static str, String)>, ScaffoldError> {
    let id = spec.id.as_str();
    let krate = id.replace('.', "-");
    let lib = krate.replace('-', "_");
    let wasm = spec.kind == ModuleKind::Wasm;
    let kind = if wasm { "wasm" } else { "native" };
    let module_path = if wasm {
        format!("build/{lib}.wasm")
    } else {
        format!("build/{lib}")
    };
    Ok(vec![
        ("id", id.to_owned()),
        ("last", spec.id.last_segment().to_owned()),
        ("crate", krate),
        ("Type", type_name(id)),
        ("lib", lib),
        ("kind", kind.to_owned()),
        ("module_path", module_path),
        ("engine", engine_path(spec.dir, spec.engine)?),
        ("concordia", format!(">={}", env!("CARGO_PKG_VERSION"))),
        ("evolve_api", format!("^{EVOLVE_API_VERSION}")),
        ("features", features(wasm).to_owned()),
        ("evolve_api_features", api_features(wasm).to_owned()),
        ("capabilities", capabilities(wasm).to_owned()),
        ("wasm_impl", wasm_impl(wasm, &type_name(id))),
        ("build_hint", build_hint(wasm, id)),
        ("trust_hint", trust_hint(wasm, id)),
        ("capability_task", capability_task(wasm).to_owned()),
    ])
}

/// The plugin type's name: the id's segments in PascalCase (`acme.my-tool` → `AcmeMyTool`).
fn type_name(id: &str) -> String {
    id.split(['.', '-'])
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut chars = s.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

/// The engine checkout as the plugin's `Cargo.toml` names it: relative when it can be.
fn engine_path(dir: &Path, engine: &Path) -> Result<String, ScaffoldError> {
    let absolute = |p: &Path| {
        std::path::absolute(p).map_err(|source| ScaffoldError::Io {
            path: p.to_owned(),
            source,
        })
    };
    let (dir, engine) = (absolute(dir)?, absolute(engine)?);
    Ok(project_relative(&dir, &engine)
        .unwrap_or_else(|_| engine.to_string_lossy().replace('\\', "/")))
}

fn features(wasm: bool) -> &'static str {
    if wasm {
        ""
    } else {
        "\n[features]\n# Export the native C ABI from the cdylib (`concordia plugin build` turns it on).\ndylib = []\n"
    }
}

fn api_features(wasm: bool) -> &'static str {
    if wasm { ", features = [\"wasm\"]" } else { "" }
}

fn capabilities(wasm: bool) -> &'static str {
    if wasm {
        "\n# What its host calls need; nothing is granted until a human runs `concordia plugin grant`.\n[capabilities]\napi.mutate = [\"entity.spawn\"]\n"
    } else {
        ""
    }
}

fn wasm_impl(wasm: bool, ty: &str) -> String {
    if wasm {
        format!(
            "\n/// The WASM-only extension points (importers, gen providers); none here.\nimpl concordia_evolve_api::wasm::WasmPlugin for {ty} {{}}\n"
        )
    } else {
        String::new()
    }
}

fn build_hint(wasm: bool, id: &str) -> String {
    if wasm {
        format!(
            "`concordia plugin build {id}` builds `wasm32-wasip2` (release) into build/; run `concordia plugin add` again afterwards to re-lock it."
        )
    } else {
        format!(
            "`concordia plugin build {id}` builds the library into build/; a human then approves it."
        )
    }
}

fn trust_hint(wasm: bool, id: &str) -> String {
    if wasm {
        format!(
            "- WASM plugins are sandboxed: a human grants each declared capability (`concordia plugin grant {id} <capability>`); `net` is never granted."
        )
    } else {
        format!(
            "- Native plugins load only after a human reviews the code and runs `concordia plugin approve {id}`, again after every change."
        )
    }
}

fn capability_task(wasm: bool) -> &'static str {
    if wasm {
        "\n- **Call the engine:** `host.invoke(\"<method>\", params)`; declare what it needs in `[capabilities]` (`api.read`, `api.mutate`, `fs.read`, `fs.write`, `assets.import`), or the call is denied with the grant line to ask a human for."
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_valid_ids() {
        assert_eq!(suggest_id("Acme.Hello"), "acme.hello");
        assert_eq!(suggest_id("hello"), "<vendor>.hello");
        assert_eq!(suggest_id("acme.my plugin"), "acme.my-plugin");
        assert_eq!(suggest_id("acme..x_y"), "acme.x-y");
        assert_eq!(suggest_id(" . "), "<vendor>.<name>");
        for text in ["Acme.Hello", "acme.my plugin", "acme..x_y"] {
            assert!(PluginId::new(&suggest_id(text)).is_ok(), "{text}");
        }
    }

    #[test]
    fn type_names_are_pascal_case() {
        assert_eq!(type_name("acme.spinner"), "AcmeSpinner");
        assert_eq!(type_name("acme.my-tool"), "AcmeMyTool");
        assert_eq!(type_name("a1.3d--x"), "A13dX");
    }

    #[test]
    fn every_placeholder_is_filled_for_both_kinds() {
        let id = PluginId::new("acme.demo").unwrap();
        for kind in [ModuleKind::Native, ModuleKind::Wasm] {
            let spec = NewPlugin {
                id: &id,
                kind,
                dir: Path::new("/p/game/plugins/acme.demo"),
                engine: Path::new("/p/engine"),
            };
            let vars = variables(&spec).unwrap();
            for (rel, template) in FILES {
                let text = render(template, &vars);
                assert!(!text.contains("{{"), "{kind:?} {rel}: {text}");
            }
            let engine = &vars.iter().find(|(n, _)| *n == "engine").unwrap().1;
            assert_eq!(engine, "../../../engine");
        }
    }

    fn engine() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("crates/concordia-evolve-api")).unwrap();
        std::fs::write(dir.path().join(SDK_MANIFEST), "[package]\n").unwrap();
        dir
    }

    #[test]
    fn process_kinds_and_bogus_engines_are_refused_before_writing() {
        let id = PluginId::new("acme.demo").unwrap();
        let out = tempfile::tempdir().unwrap();
        let dir = out.path().join("acme.demo");
        let sdk = engine();
        let spec = |kind, engine| NewPlugin {
            id: &id,
            kind,
            dir: &dir,
            engine,
        };
        let err = new_plugin(spec(ModuleKind::Process, sdk.path())).unwrap_err();
        assert!(
            matches!(err, ScaffoldError::Kind(ModuleKind::Process)),
            "{err}"
        );
        let err = new_plugin(spec(ModuleKind::Wasm, out.path())).unwrap_err();
        assert!(matches!(err, ScaffoldError::Engine { .. }), "{err}");
        assert!(err.to_string().contains("CONCORDIA_ENGINE_SRC"), "{err}");
        assert!(!dir.exists(), "nothing written");
        let written = new_plugin(spec(ModuleKind::Wasm, sdk.path())).unwrap();
        assert_eq!(written.len(), FILES.len());
        let err = new_plugin(spec(ModuleKind::Native, sdk.path())).unwrap_err();
        assert!(matches!(err, ScaffoldError::NotEmpty { .. }), "{err}");
        assert!(matches!(
            parse_new_id("9x.y"),
            Err(ScaffoldError::CrateName { .. })
        ));
        assert!(matches!(parse_new_id("X"), Err(ScaffoldError::Id { .. })));
        assert_eq!(parse_new_id("acme.demo").unwrap(), id);
    }

    /// The fast guard on the template (the slow one builds it): each kind gets its own features,
    /// module and capabilities.
    #[test]
    fn each_kind_gets_its_features_module_and_capabilities() {
        let id = PluginId::new("acme.demo").unwrap();
        let rendered = |kind| {
            let spec = NewPlugin {
                id: &id,
                kind,
                dir: Path::new("/p/game/plugins/acme.demo"),
                engine: Path::new("/p/engine"),
            };
            let vars = variables(&spec).unwrap();
            FILES
                .iter()
                .map(|(rel, t)| (*rel, render(t, &vars)))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let native = rendered(ModuleKind::Native);
        let wasm = rendered(ModuleKind::Wasm);
        assert!(native["Cargo.toml"].contains("[features]\n"));
        assert!(native["Cargo.toml"].contains("\ndylib = []\n"));
        assert!(!native["Cargo.toml"].contains("features = [\"wasm\"]"));
        assert!(wasm["Cargo.toml"].contains(
            "concordia-evolve-api = { path = \"../../../engine/crates/concordia-evolve-api\", features = [\"wasm\"] }"
        ));
        assert!(
            !wasm["Cargo.toml"].contains("dylib = []"),
            "cdylib only, no dylib feature"
        );
        assert!(native["Cargo.toml"].contains("name = \"acme-demo\""));
        assert!(native["evolve.toml"].contains("kind = \"native\"\npath = \"build/acme_demo\"\n"));
        assert!(wasm["evolve.toml"].contains("kind = \"wasm\"\npath = \"build/acme_demo.wasm\"\n"));
        assert!(wasm["evolve.toml"].contains("[capabilities]\napi.mutate = [\"entity.spawn\"]\n"));
        assert!(!native["evolve.toml"].contains("[capabilities]"));
        for files in [&native, &wasm] {
            assert!(
                files["evolve.toml"].contains(&format!("evolve_api = \"^{EVOLVE_API_VERSION}\""))
            );
            assert!(files["evolve.toml"].contains("methods = [\"demo.spawn\"]"));
            assert!(files["src/lib.rs"].contains("pub struct AcmeDemo;"));
            assert!(files["src/lib.rs"].contains("export_plugin!(AcmeDemo, \"acme.demo\");"));
            assert!(files["tests/plugin.rs"].contains("use acme_demo::"));
        }
        assert!(
            wasm["src/lib.rs"]
                .contains("impl concordia_evolve_api::wasm::WasmPlugin for AcmeDemo {}")
        );
        assert!(!native["src/lib.rs"].contains("WasmPlugin"));
        assert!(native["AGENTS.md"].contains("concordia plugin approve acme.demo"));
        assert!(wasm["AGENTS.md"].contains("concordia plugin grant acme.demo"));
        assert!(wasm["AGENTS.md"].contains("[capabilities]"));
    }
}
