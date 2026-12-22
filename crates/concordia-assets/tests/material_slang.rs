//! Slang materials on import (M21 21.14a, ADR-0441): the `.slang` file is a companion of its
//! `.material.ron` (read, checked against the material, compiled when a compiler is given, kept
//! in the artifact, re-imported when edited); its header's parameters are reflected and its
//! values overridden per material; refusals name the file and line.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::Project;
use concordia_assets::{Material, MaterialImporter, read_material, write_material};
use concordia_material_graph::{ParamValue, SlangCompile, SlangProblem, StandIn};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/slang");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

fn write(p: &Project, rel: &str, text: &str) -> PathBuf {
    let path = p.path(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// A project holding the wobble material and its Slang file under `materials/`.
fn wobble_project(slang: &str) -> Project {
    let p = Project::new();
    write(&p, "materials/wobble.slang", slang);
    write(
        &p,
        "materials/wobble.material.ron",
        &fixture("wobble.material.ron"),
    );
    p
}

fn load(p: &mut Project, rel: &str) -> Result<Material, String> {
    let report = p.db.import(Path::new(rel)).map_err(|e| e.to_string())?;
    let reference = format!("asset:{}", report.id).parse().unwrap();
    p.db.load_material(&reference).map_err(|e| e.to_string())
}

#[test]
fn a_slang_material_imports_with_its_source_and_reflected_parameters() {
    let mut p = wobble_project(&fixture("wobble.slang"));
    let material = load(&mut p, "materials/wobble.material.ron").unwrap();
    let slang = material.slang.as_ref().expect("a Slang material");
    let module = slang.module.as_ref().expect("read on import");
    assert_eq!(module.file, "materials/wobble.slang");
    let header = &module.header;
    assert_eq!(
        header.parameters.keys().collect::<Vec<_>>(),
        ["amplitude", "speed", "tint"]
    );
    let amplitude = &header.parameters["amplitude"];
    assert_eq!(amplitude.default, ParamValue::Float(0.25));
    assert_eq!(amplitude.label.as_deref(), Some("Wobble"));
    assert_eq!((amplitude.min, amplitude.max), (Some(0.0), Some(0.5)));
    assert_eq!(header.max_world_position_offset, Some(0.5));
    assert_eq!(slang.stand_in, StandIn::Matches { tolerance: 0.02 });
    // The override and the defaults, as the program's first slots (name order).
    let program = material.shader_program().unwrap().unwrap();
    assert_eq!(program.slots()[0], [0.25, 0.0, 0.0, 0.0]);
    assert_eq!(program.slots()[1], [2.0, 0.0, 0.0, 0.0]);
    assert_eq!(program.slots()[2], [0.1, 0.4, 0.9, 1.0]);
    assert!(program.slang().is_some());
    assert_eq!(material.displacement(), Some(0.5), "the Slang's bound");
}

#[test]
fn the_text_never_holds_the_module_and_round_trips() {
    let mut p = wobble_project(&fixture("wobble.slang"));
    let imported = load(&mut p, "materials/wobble.material.ron").unwrap();
    let text = write_material(&imported).unwrap();
    assert!(
        !text.contains("module") && !text.contains("material_pixel"),
        "{text}"
    );
    let again = read_material(&text).unwrap();
    assert_eq!(again.slang.as_ref().unwrap().module, None);
    assert_eq!(write_material(&again).unwrap(), text, "canonical");
    let plain = write_material(&Material::default()).unwrap();
    assert!(!plain.contains("slang"), "absent when unused: {plain}");
}

#[test]
fn imports_are_deterministic_and_note_approximate_stand_ins() {
    let mut p = wobble_project(&fixture("wobble.slang"));
    let a =
        p.db.import(Path::new("materials/wobble.material.ron"))
            .unwrap();
    let mut q = wobble_project(&fixture("wobble.slang"));
    let b =
        q.db.import(Path::new("materials/wobble.material.ron"))
            .unwrap();
    assert_eq!(a.key, b.key);
    let blob = |p: &mut Project, id| {
        let r = format!("asset:{id}").parse().unwrap();
        p.db.load_artifact(&r).unwrap()
    };
    assert_eq!(blob(&mut p, a.id), blob(&mut q, b.id), "same bytes");
    assert!(
        a.notes
            .iter()
            .any(|n| n.contains("checked but not compiled")),
        "{:?}",
        a.notes
    );
    let approximate = fixture("wobble.material.ron").replace(
        "Matches(tolerance: 0.02)",
        "Approximate(reason: \"no sway on the CPU\")",
    );
    write(&p, "materials/wobble.material.ron", &approximate);
    let c =
        p.db.import(Path::new("materials/wobble.material.ron"))
            .unwrap();
    assert!(
        c.notes.iter().any(
            |n| n.contains("the CPU stand-in of `wobble.slang` is approximate")
                && n.contains("no sway on the CPU")
        ),
        "{:?}",
        c.notes
    );
}

#[test]
fn editing_the_slang_file_reimports_the_material() {
    let mut p = wobble_project(&fixture("wobble.slang"));
    let report =
        p.db.import(Path::new("materials/wobble.material.ron"))
            .unwrap();
    let generation = p.db.generation(report.id);
    let edited =
        fixture("wobble.slang").replace("o.surface_roughness = 0.6;", "o.surface_roughness = 0.2;");
    let changed = write(&p, "materials/wobble.slang", &edited);
    assert_eq!(p.db.on_files_changed(&[changed]), vec![report.id]);
    assert_eq!(p.db.generation(report.id), generation + 1);
    let material = load(&mut p, "materials/wobble.material.ron").unwrap();
    assert!(
        material
            .slang
            .unwrap()
            .module
            .unwrap()
            .code
            .contains("0.2;")
    );
    // A broken edit keeps the last good artifact.
    let broken = write(
        &p,
        "materials/wobble.slang",
        &edited.replace("o.surface_roughness", "o.surface_rough"),
    );
    assert!(p.db.on_files_changed(&[broken]).is_empty());
    let kept = load(&mut p, "materials/wobble.material.ron");
    assert!(
        kept.is_err()
            || kept
                .unwrap()
                .slang
                .unwrap()
                .module
                .unwrap()
                .code
                .contains("0.2;")
    );
}

fn refusal(slang: &str) -> String {
    let mut p = wobble_project(slang);
    load(&mut p, "materials/wobble.material.ron").expect_err("refused")
}

#[test]
fn source_problems_are_refused_at_their_file_and_line() {
    let missing = refusal(&fixture("wobble.slang").replace("void material_pixel", "void colour"));
    assert!(
        missing.contains(
            "materials/wobble.slang:1:1: the source does not define `void material_pixel"
        ),
        "{missing}"
    );
    let unknown =
        refusal(&fixture("wobble.slang").replace("\"surface.roughness\"", "\"surface.shine\""));
    assert!(
        unknown.contains("materials/wobble.slang:14:")
            && unknown.contains("no drivable input `surface.shine`"),
        "{unknown}"
    );
    let texture = refusal(&fixture("wobble.slang").replace(
        "return float3(",
        "float h = cx.d.sample(0, cx.i.uv0).r;\n    return h * float3(",
    ));
    assert!(
        texture.contains("materials/wobble.slang:29:") && texture.contains("reads a texture"),
        "{texture}"
    );
    let header = refusal(&fixture("wobble.slang").replace("per_frame: true", "per_frame: maybe"));
    assert!(
        header.contains("materials/wobble.slang:15:") && header.contains("header:"),
        "{header}"
    );
    let none = refusal("float4 f() { return 1.0; }\n");
    assert!(
        none.contains("materials/wobble.slang:1:1: a Slang material starts with a header block"),
        "{none}"
    );
}

#[test]
fn material_problems_are_refused() {
    let p = Project::new();
    write(&p, "m/wobble.slang", &fixture("wobble.slang"));
    let import = |text: &str| {
        write(&p, "m/x.material.ron", text);
        let mut db = concordia_assets::AssetDb::new(
            p.dir.path(),
            Box::new(concordia_core::id::DeterministicIdGen::new(9)),
        )
        .unwrap();
        db.import(Path::new("m/x.material.ron"))
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    let base = fixture("wobble.material.ron");
    let kind = import(&base.replace("\"tint\": Color((0.1", "\"tint\": Vec4((0.1"));
    assert!(
        kind.contains("`tint` is a Color parameter, not Vec4"),
        "{kind}"
    );
    let unknown = import(&base.replace("\"tint\": Color(", "\"tnt\": Color("));
    assert!(unknown.contains("`tnt` is not a parameter"), "{unknown}");
    let drives = import(&base.replace("\"surface.roughness\": Value(Float(0.6)),", ""));
    assert!(drives.contains("missing: [surface.roughness]"), "{drives}");
    let bound = import(&base.replace(
        "root: \"surface\",",
        "root: \"surface\",\n    max_world_position_offset: 2.0,",
    ));
    assert!(
        bound.contains("declares max_world_position_offset"),
        "{bound}"
    );
    let no_stand_in = read_material(&base.replace("shader: (", "shader_: (")).map(|_| ());
    assert!(no_stand_in.is_err());
    let missing_file = import(&base.replace("\"wobble.slang\"", "\"gone.slang\""));
    assert!(missing_file.contains("gone.slang"), "{missing_file}");
    let not_slang = import(&base.replace("\"wobble.slang\"", "\"wobble.txt\""));
    assert!(not_slang.contains("must name a .slang file"), "{not_slang}");
}

#[test]
fn a_declared_zero_bound_accepts_the_materials_own() {
    // A Slang file's 0 is no bound (M21 21.100, Unreal's 0), so any own bound tightens it.
    let slang = fixture("wobble.slang").replace(
        "max_world_position_offset: 0.5,",
        "max_world_position_offset: 0.0,",
    );
    let mut p = wobble_project(&slang);
    write(
        &p,
        "materials/wobble.material.ron",
        &fixture("wobble.material.ron").replace(
            "root: \"surface\",",
            "root: \"surface\",\n    max_world_position_offset: 2.0,",
        ),
    );
    let material = load(&mut p, "materials/wobble.material.ron").unwrap();
    assert_eq!(
        material.displacement(),
        Some(2.0),
        "the material's own bound"
    );
}

#[test]
fn a_material_without_a_stand_in_is_refused() {
    let text = r#"(nodes: {"surface": Slab(())}, root: "surface", slang: (file: "a.slang"))"#;
    let err = read_material(text).unwrap_err().to_string();
    assert!(
        err.contains("needs its CPU stand-in as the `shader` graph"),
        "{err}"
    );
}

/// A compiler recording what it is asked to compile and refusing on a marker.
#[derive(Default)]
struct Recording(Mutex<Vec<(String, bool)>>);

impl SlangCompile for Recording {
    fn compile(&self, code: &str, vertex: bool) -> Result<(), Vec<SlangProblem>> {
        self.0.lock().unwrap().push((code.to_owned(), vertex));
        match code.contains("BROKEN") {
            true => Err(vec![SlangProblem {
                file: "materials/wobble.slang".into(),
                line: 7,
                col: 3,
                message: "syntax error".into(),
            }]),
            false => Ok(()),
        }
    }
}

#[test]
fn a_given_compiler_compiles_the_generated_module_on_import() {
    let mut p = wobble_project(&fixture("wobble.slang"));
    let recording = Arc::new(Recording::default());
    p.db.register(Arc::new(MaterialImporter::with_compile(recording.clone())));
    let report =
        p.db.import(Path::new("materials/wobble.material.ron"))
            .unwrap();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    {
        let seen = recording.0.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].1, "with its vertex stage");
        assert!(seen[0].0.contains("#line 1 \"materials/wobble.slang\""));
    }
    write(
        &p,
        "materials/wobble.slang",
        &format!("{}// BROKEN\n", fixture("wobble.slang")),
    );
    let err =
        p.db.import(Path::new("materials/wobble.material.ron"))
            .unwrap_err()
            .to_string();
    assert!(
        err.contains("materials/wobble.slang:7:3: syntax error"),
        "{err}"
    );
}
