//! Precompiled shaders (M19 19.2, ADR-0400 D3): the logical request key, the store-backed
//! compiler and the recording decorator.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_shaders::{
    CompileRequest, MemoryStore, PrecompiledCompiler, RecordingCompiler, ShaderCode,
    ShaderCompiler, ShaderError, ShaderModule, ShaderRoots, Stage, Target,
};

/// Answers every request with a module naming its entry, without compiling.
struct Fake;

impl ShaderCompiler for Fake {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        let code = match request.target {
            Target::Msl => ShaderCode::Msl(format!("// {}", request.entry)),
            Target::SpirV => ShaderCode::SpirV(vec![0x0723_0203, request.entry.len() as u32]),
        };
        Ok(ShaderModule {
            entry: request.entry.clone(),
            code,
            reflection: Default::default(),
        })
    }

    fn version(&self) -> &str {
        "fake"
    }
}

/// The roots of an engine checked out at `base`, with its DDC under `project`.
fn roots(base: &Path, project: &Path) -> ShaderRoots {
    ShaderRoots::new()
        .with("builtin", base.join("crates/concordia-shaders/shaders"))
        .unwrap()
        .with("render", base.join("crates/concordia-render/shaders"))
        .unwrap()
        .with(
            "material-shaders",
            project.join(".concordia/ddc/material-shaders"),
        )
        .unwrap()
}

/// A shaped forward fragment request: a define and a generated module on the include path.
fn shaped(base: &Path, project: &Path, target: Target) -> CompileRequest {
    CompileRequest {
        path: base.join("crates/concordia-render/shaders/forward.slang"),
        entry: "fs".into(),
        stage: Stage::Fragment,
        target,
        defines: BTreeMap::from([("SHAPE_SHADER".to_owned(), "1".to_owned())]),
        include_dirs: vec![
            base.join("crates/concordia-shaders/shaders"),
            project.join(".concordia/ddc/material-shaders/ab12"),
        ],
    }
}

fn here() -> (PathBuf, PathBuf) {
    ("/work/a/concordia".into(), "/work/a/game".into())
}

#[test]
fn the_key_is_path_free_and_stable() {
    let (base, project) = here();
    let (other_base, other_project) = (PathBuf::from("/opt/x/engine"), PathBuf::from("/srv/g"));
    let key = roots(&base, &project)
        .key(&shaped(&base, &project, Target::SpirV))
        .unwrap();
    let moved = roots(&other_base, &other_project)
        .key(&shaped(&other_base, &other_project, Target::SpirV))
        .unwrap();
    assert_eq!(
        key, moved,
        "the key doesn't depend on where the engine or game is"
    );
    assert_eq!(key.digest(), moved.digest());
    assert_eq!(key.file, "render:forward.slang");
    assert_eq!(key.modules, ["builtin:", "material-shaders:ab12"]);
    let text = serde_json::to_string(&key).unwrap();
    assert!(!text.contains("/home") && !text.contains("/opt"), "{text}");
    // Pinned: a pack written by one build is read by the next.
    assert_eq!(
        key.digest(),
        "c97ef89aa21d6d48f869b80890148359f721315b1b4ee23b840941c4244ccce4",
        "the key's digest changed; bump the key version if that's meant"
    );
    let msl = roots(&base, &project)
        .key(&shaped(&base, &project, Target::Msl))
        .unwrap();
    assert_ne!(key.digest(), msl.digest(), "targets are kept apart");
}

#[test]
fn a_path_under_no_root_has_no_key() {
    let (base, project) = here();
    let mut request = shaped(&base, &project, Target::Msl);
    request.path = "/tmp/elsewhere/forward.slang".into();
    let e = roots(&base, &project).key(&request).unwrap_err();
    assert!(
        e.to_string().contains("/tmp/elsewhere/forward.slang"),
        "{e}"
    );
}

#[test]
fn a_missing_variant_is_an_error_that_names_it() {
    let (base, project) = here();
    let compiler = PrecompiledCompiler::new(
        roots(&base, &project),
        Arc::new(MemoryStore::new()),
        "engine 0.0.0",
    );
    let e = compiler
        .compile(&shaped(&base, &project, Target::SpirV))
        .unwrap_err();
    assert!(matches!(e, ShaderError::MissingVariant(_)), "{e:?}");
    let text = e.to_string();
    for part in [
        "render:forward.slang",
        "fs",
        "fragment",
        "spirv",
        "SHAPE_SHADER=1",
        "material-shaders:ab12",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

#[test]
fn precompiled_compiler_serves_what_was_recorded() {
    let (base, project) = here();
    let roots = roots(&base, &project);
    let recording = RecordingCompiler::new(Fake, roots.clone());
    let mut plain = shaped(&base, &project, Target::Msl);
    plain.defines.clear();
    plain.include_dirs.truncate(1);
    let requests = [
        shaped(&base, &project, Target::Msl),
        shaped(&base, &project, Target::SpirV),
        plain,
    ];
    let compiled: Vec<ShaderModule> = requests
        .iter()
        .map(|r| recording.compile(r).unwrap())
        .collect();
    let recorded = recording.recorded();
    assert_eq!(recorded.keys.len(), 3);
    assert!(recorded.unkeyed.is_empty());

    // The cook: compile every recorded request once more and store it by key.
    let mut store = MemoryStore::new();
    for request in &requests {
        let key = roots.key(request).unwrap();
        assert!(recorded.keys.contains(&key));
        store.insert(key, &Fake.compile(request).unwrap()).unwrap();
    }
    let player = PrecompiledCompiler::new(roots, Arc::new(store), "engine 0.0.0");
    for (request, module) in requests.iter().zip(&compiled) {
        assert_eq!(&player.compile(request).unwrap(), module);
    }
}

#[test]
fn a_recorded_request_outside_the_roots_is_named() {
    let (base, project) = here();
    let recording = RecordingCompiler::new(Fake, roots(&base, &project));
    let mut request = shaped(&base, &project, Target::Msl);
    request.include_dirs.push("/var/stray".into());
    recording.compile(&request).unwrap();
    let recorded = recording.recorded();
    assert!(recorded.keys.is_empty());
    assert!(
        recorded.unkeyed.iter().any(|e| e.contains("/var/stray")),
        "{recorded:?}"
    );
}

#[test]
fn a_store_holding_another_targets_code_is_refused() {
    let (base, project) = here();
    let roots = roots(&base, &project);
    let spirv = shaped(&base, &project, Target::SpirV);
    let mut wrong = Fake.compile(&spirv).unwrap();
    wrong.code = ShaderCode::Msl("// metal".into());
    let mut store = MemoryStore::new();
    store.insert(roots.key(&spirv).unwrap(), &wrong).unwrap();
    let player = PrecompiledCompiler::new(roots, Arc::new(store), "engine 0.0.0");
    let e = player.compile(&spirv).unwrap_err();
    assert!(e.to_string().contains("another target"), "{e}");
}

#[test]
fn roots_are_named_once_without_colons() {
    assert!(ShaderRoots::new().with("a:b", "/x").is_err());
    assert!(ShaderRoots::new().with("", "/x").is_err());
    assert!(
        ShaderRoots::new()
            .with("a", "/x")
            .unwrap()
            .with("a", "/y")
            .is_err()
    );
}
