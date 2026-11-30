//! `VfxModuleImporter`: project modules under `assets/vfx/modules/` (M11 11.3b).

use std::path::Path;
use std::sync::Arc;

use concordia_assets::{AssetDb, AssetError, AssetKind, AssetRef};
use concordia_core::id::DeterministicIdGen;
use concordia_sparx::DiagnosticKind;
use concordia_sparx::module::ModuleDescriptor;
use concordia_sparx::module_import::{
    ProjectModule, VfxModuleImporter, load_project_module, read_project_module,
};

const DESCRIPTOR: &str = "\
ModuleDescriptor(
    doc: \"Cools each particle's heat.\",
    params: {
        \"rate\": (
            default: F32(1.0),
            doc: \"Heat lost per second.\",
            ty: F32,
        ),
    },
    reads: {
        \"heat\": F32,
    },
    stages: [
        Update,
    ],
    writes: {
        \"heat\": F32,
    },
)
";

const SOURCE: &str = "\
// Cools each particle's heat.
void cool(in CoolReads r, inout CoolWrites w, CoolParams p, SparxCtx ctx)
{
    w.heat = max(0.0, r.heat - p.rate * ctx.dt);
}
";

struct Project {
    dir: tempfile::TempDir,
    db: AssetDb,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut db =
            AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(11))).expect("asset db");
        db.register(Arc::new(VfxModuleImporter));
        Self { dir, db }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
        std::fs::write(path, text).expect("writes");
    }

    fn module(&mut self, descriptor: &str, source: &str) {
        self.write("assets/vfx/modules/cool.vfxmod.ron", descriptor);
        self.write("assets/vfx/modules/cool.slang", source);
    }
}

const COOL: &str = "assets/vfx/modules/cool.vfxmod.ron";

#[test]
fn module_import_is_deterministic_and_cached() {
    let mut p = Project::new();
    p.module(DESCRIPTOR, SOURCE);
    let first = p.db.import(Path::new(COOL)).expect("imports");
    let again = p.db.import(Path::new(COOL)).expect("imports again");
    assert!(!first.cached && again.cached, "{first:?} {again:?}");
    assert_eq!(first.key, again.key);

    let reference: AssetRef = format!("asset:{}", first.id).parse().expect("a reference");
    let module: ProjectModule = p.db.load(&reference, AssetKind::VfxModule).expect("loads");
    assert_eq!(module.name, "cool");
    assert_eq!(module.source, SOURCE);
    assert_eq!(module.descriptor.reads.len(), 1);

    // The same files in another project give the same key and artifact.
    let mut other = Project::new();
    other.module(DESCRIPTOR, SOURCE);
    let elsewhere = other.db.import(Path::new(COOL)).expect("imports");
    assert_eq!(elsewhere.key, first.key);
    let theirs: ProjectModule = other
        .db
        .load(
            &format!("asset:{}", elsewhere.id)
                .parse()
                .expect("a reference"),
            AssetKind::VfxModule,
        )
        .expect("loads");
    assert_eq!(theirs, module);

    // Editing only the source re-imports: the `.slang` is part of the key.
    p.write(
        "assets/vfx/modules/cool.slang",
        &SOURCE.replace("0.0,", "0.5,"),
    );
    let edited = p.db.import(Path::new(COOL)).expect("imports the edit");
    assert!(!edited.cached, "a source edit re-imports");
    assert_ne!(edited.key, first.key);
}

fn import_error(descriptor: &str, source: &str) -> String {
    let mut p = Project::new();
    p.module(descriptor, source);
    match p.db.import(Path::new(COOL)) {
        Err(AssetError::Import { reason, .. }) => reason,
        other => panic!("expected an import error, got {other:?}"),
    }
}

#[test]
fn bad_descriptor_is_a_diagnostic_with_file_and_line() {
    // An unknown field on line 6, inside `params/rate`.
    let typo = DESCRIPTOR.replace(
        "            doc: \"Heat lost",
        "            dok: \"Heat lost",
    );
    let reason = import_error(&typo, SOURCE);
    assert!(
        reason.contains("assets/vfx/modules/cool.vfxmod.ron:6:"),
        "{reason}"
    );
    assert!(reason.contains("dok"), "{reason}");

    // A syntax error names its line too.
    let broken = DESCRIPTOR.replace("        Update,", "        Update,,");
    let reason = import_error(&broken, SOURCE);
    assert!(
        reason.contains("assets/vfx/modules/cool.vfxmod.ron:14:"),
        "{reason}"
    );

    // Structured, from the reader: each diagnostic keeps its kind and pointer.
    let problems = read_project_module(Path::new(COOL), &typo, SOURCE).expect_err("invalid");
    assert!(problems.iter().any(|d| {
        d.kind == DiagnosticKind::Schema
            && d.path == "/params/rate/dok"
            && d.message
                .starts_with("assets/vfx/modules/cool.vfxmod.ron:6: ")
    }));
}

#[test]
fn source_lint_failure_is_a_diagnostic_with_file_and_line() {
    let impure = SOURCE.replace(
        "{\n    w.heat",
        "{\n    static float calls = 0.0;\n    w.heat",
    );
    let reason = import_error(DESCRIPTOR, &impure);
    assert!(
        reason.contains("assets/vfx/modules/cool.slang:4: `static`"),
        "{reason}"
    );
    let problems = read_project_module(Path::new(COOL), DESCRIPTOR, &impure).expect_err("impure");
    assert!(
        problems.iter().all(|d| d.kind == DiagnosticKind::Contract),
        "{problems:?}"
    );
}

#[test]
fn module_source_must_define_the_generated_signature() {
    let renamed = SOURCE.replace("void cool(", "void chill(");
    let reason = import_error(DESCRIPTOR, &renamed);
    assert!(
        reason.contains("assets/vfx/modules/cool.slang:1:"),
        "{reason}"
    );
    assert!(
        reason
            .contains("void cool(in CoolReads r, inout CoolWrites w, CoolParams p, SparxCtx ctx)"),
        "{reason}"
    );

    // A missing source is an import error naming the file it looked for.
    let mut p = Project::new();
    p.write(COOL, DESCRIPTOR);
    match p.db.import(Path::new(COOL)) {
        Err(AssetError::Import { reason, .. }) => {
            assert!(reason.contains("cool.slang"), "{reason}")
        }
        other => panic!("expected an import error, got {other:?}"),
    }
}

#[test]
fn imported_modules_resolve_asset_references() {
    let mut p = Project::new();
    p.module(DESCRIPTOR, SOURCE);
    let id = p.db.import(Path::new(COOL)).expect("imports").id;
    let db = std::cell::RefCell::new(p.db);
    // The shape effect validation's `asset:` resolver takes.
    let resolve = |reference: &str| -> Result<Option<ModuleDescriptor>, String> {
        load_project_module(&mut db.borrow_mut(), reference).map(|m| m.map(|m| m.descriptor))
    };
    let found = resolve(&format!("asset:{id}")).expect("resolves");
    assert_eq!(found.expect("a module").doc, "Cools each particle's heat.");
    // It is a real `ModuleResolver`: effect validation finds the imported module through it.
    let effect = concordia_sparx::read_effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": Emitter(capacity: 8,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
            update_stack: [(module: "asset:{id}", args: {{ "rate": Lit(F32(2.0)), "rater": Lit(F32(1.0)) }})]) }})"#
    ))
    .expect("structurally valid");
    let found = concordia_sparx::validate_with(&effect, &resolve);
    let paths: Vec<_> = found.iter().map(|d| d.path.as_str()).collect();
    assert!(
        paths.contains(&"/emitters/e/update_stack/0/args/rater"),
        "the descriptor was resolved and its parameters checked: {found:#?}"
    );
    assert!(
        !paths.contains(&"/emitters/e/update_stack/0/module"),
        "{found:#?}"
    );
    let none = concordia_sparx::validate_with(&effect, &concordia_sparx::NoAssetModules);
    assert!(
        none.iter()
            .any(|d| d.path == "/emitters/e/update_stack/0/module"),
        "{none:#?}"
    );
    let unknown = "asset:01890a5d-ac96-774b-bcce-b302099a8057";
    assert_eq!(resolve(unknown), Ok(None), "an unknown id is no module");
    assert!(resolve("not a reference").is_err());
}
