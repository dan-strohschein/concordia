//! OBJ imports (M15 15.2a): meshes, parts, V flip, MTL materials, missing companions, determinism.

mod common;

use std::num::NonZeroUsize;
use std::sync::Arc;

use common::{Project, fixture, import_direct, jobs};
use concordia_assets::{
    AlphaMode, AssetKind, Material, MaterialNode, SURFACE, Slab, TextureData, TextureFormat,
    import_jobs,
};
use concordia_core::jobs::JobSystem;
use concordia_core::log::{LogLevel, LogRing};
use concordia_import_model::ModelSettings;
use tracing_subscriber::layer::SubscriberExt;

const DEFAULT_MATERIAL: &str = "builtin:material/default";

fn surface(m: &Material) -> &Slab {
    assert_eq!(m.nodes.len(), 1, "one slab");
    match m.node(SURFACE) {
        Some(MaterialNode::Slab(slab)) => slab,
        other => panic!("expected the surface slab, got {other:?}"),
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn obj_without_uvs_imports() {
    let rock = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../concordia-unwrap/tests/corpus/rock.obj");
    let text = std::fs::read_to_string(rock).unwrap();
    let mut p = Project::new();
    p.bytes("rock.obj", text.as_bytes()).unwrap();
    // `uvs: keep` (M15 15.2b made `generate_if_missing` the OBJ default): the parse as authored.
    let report = p.set("rock.obj", "uvs", "keep".into()).unwrap();
    let mesh = p.mesh(&report, "mesh/rock/0");
    let lines = |tag: &str| text.lines().filter(|l| l.starts_with(tag)).count();
    assert_eq!(lines("vt "), 0, "the corpus rock has no UVs");
    assert_eq!(mesh.indices.len(), lines("f ") * 3, "triangles as authored");
    assert_eq!(
        mesh.positions.len(),
        lines("v "),
        "corners without vt/vn weld by position"
    );
    let n = mesh.positions.len();
    assert_eq!(mesh.normals.len(), n, "normals are computed when absent");
    assert!(
        mesh.normals
            .iter()
            .all(|v| close(v[0] * v[0] + v[1] * v[1] + v[2] * v[2], 1.0)),
        "{:?}",
        mesh.normals
    );
    // No `vt` and `uvs: keep`: `finish_mesh` zero-fills uv0.
    assert_eq!(mesh.uv0.len(), n);
    assert!(mesh.uv1.is_empty());
    let first: Vec<f32> = text
        .lines()
        .find(|l| l.starts_with("v "))
        .unwrap()
        .split_whitespace()
        .skip(1)
        .map(|x| x.parse().unwrap())
        .collect();
    assert!(
        mesh.positions.contains(&[first[0], first[1], first[2]]),
        "meters, Y-up: positions are not transformed"
    );
    let renderers = p.renderers(&report);
    let (mesh_ref, material) = &renderers["rock"];
    assert_eq!(mesh_ref, &format!("asset:{}#mesh/rock/0", report.id));
    assert_eq!(
        material, DEFAULT_MATERIAL,
        "no usemtl: the default material"
    );
}

#[test]
fn obj_groups_become_parts() {
    let mut p = Project::new();
    let report = p
        .fixtures(&["groups.obj", "groups.mtl", "checker.png"])
        .unwrap();
    let meshes: Vec<&str> = report
        .sub_assets
        .keys()
        .map(String::as_str)
        .filter(|k| k.starts_with("mesh/"))
        .collect();
    assert_eq!(meshes, ["mesh/Base/0", "mesh/Base/1", "mesh/Lid/0"]);
    let triangles = |p: &mut Project, sub: &str| p.mesh(&report, sub).indices.len() / 3;
    assert_eq!(
        triangles(&mut p, "mesh/Base/0"),
        3,
        "both Red runs: one part"
    );
    assert_eq!(triangles(&mut p, "mesh/Base/1"), 2);
    assert_eq!(triangles(&mut p, "mesh/Lid/0"), 2);
    let renderers = p.renderers(&report);
    let at = |sub: &str| format!("asset:{}#{sub}", report.id);
    let expect = |mesh: &str, material: &str| (at(mesh), at(material));
    assert_eq!(
        renderers["Base"],
        expect("mesh/Base/0", "material/Red"),
        "{renderers:?}"
    );
    assert_eq!(
        renderers["Base primitive 1"],
        expect("mesh/Base/1", "material/Blue")
    );
    assert_eq!(renderers["Lid"], expect("mesh/Lid/0", "material/Green"));
    assert_eq!(renderers.len(), 3, "{renderers:?}");
}

#[test]
fn obj_v_is_flipped() {
    let mut p = Project::new();
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.25 0.75\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n";
    let report = p.bytes("tri.obj", obj).unwrap();
    let mesh = p.mesh(&report, "mesh/tri/0");
    assert_eq!(
        p.renderers(&report).len(),
        1,
        "a file without o/g is one mesh, named after it"
    );
    let uv_at = |pos: [f32; 3]| {
        let i = mesh.positions.iter().position(|p| *p == pos).unwrap();
        mesh.uv0[i]
    };
    assert_eq!(uv_at([0.0, 0.0, 0.0]), [0.25, 0.25]);
    assert_eq!(uv_at([1.0, 0.0, 0.0]), [1.0, 1.0]);
    assert_eq!(uv_at([0.0, 1.0, 0.0]), [0.0, 0.0]);
    assert!(
        mesh.tangents.iter().all(|t| t[3] == 1.0 || t[3] == -1.0),
        "MikkTSpace ran on the flipped UVs: {:?}",
        mesh.tangents
    );
}

#[test]
fn obj_mtl_maps_to_material() {
    let mut p = Project::new();
    let report = p
        .fixtures(&["groups.obj", "groups.mtl", "checker.png"])
        .unwrap();
    let texture_ref = Some(format!("asset:{}#texture/checker", report.id));
    let red: Material = p.load(&report, "material/Red", AssetKind::Material);
    let slab = surface(&red);
    assert_eq!(slab.base_color, [0.8, 0.1, 0.1, 1.0]);
    assert_eq!(slab.metallic, 0.0);
    assert!(
        close(slab.roughness, (2.0f32 / 100.0).sqrt()),
        "Ns 98: {slab:?}"
    );
    assert_eq!(
        slab.base_color_texture.as_ref().map(ToString::to_string),
        texture_ref
    );
    assert_eq!(red.alpha_mode, AlphaMode::Opaque);
    let blue: Material = p.load(&report, "material/Blue", AssetKind::Material);
    let slab = surface(&blue);
    assert_eq!(slab.base_color, [0.1, 0.1, 0.8, 0.5], "d is alpha");
    assert_eq!(blue.alpha_mode, AlphaMode::Blend);
    assert_eq!(slab.emissive, [0.5, 0.5, 1.0], "Ke is emission");
    assert!(slab.emissive_strength > 0.0);
    let green: Material = p.load(&report, "material/Green", AssetKind::Material);
    let slab = surface(&green);
    assert_eq!(
        slab.normal_texture.as_ref().map(ToString::to_string),
        texture_ref,
        "map_Bump's options are skipped"
    );
    assert_eq!(
        slab.roughness,
        Slab::default().roughness,
        "no Ns: the default"
    );
    let texture: TextureData = p.load(&report, "texture/checker", AssetKind::Texture);
    assert_eq!(
        (texture.width, texture.height, texture.format),
        (2, 2, TextureFormat::Rgba8Srgb),
        "first used as a base color: sRGB"
    );
}

#[test]
fn missing_mtl_is_a_warning_not_a_failure() {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(64).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let mut p = Project::new();
        let report = p.fixtures(&["missing_mtl.obj"]).unwrap();
        assert!(
            !report.sub_assets.keys().any(|k| k.starts_with("material/")),
            "{:?}",
            report.sub_assets
        );
        assert_eq!(p.renderers(&report)["missing_mtl"].1, DEFAULT_MATERIAL);
        let bad_mtl = b"mtllib bad.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl Red\nf 1 2 3\n";
        std::fs::write(p.dir.path().join("bad.mtl"), b"newmtl Red\nKd 1 2\n").unwrap();
        let report = p.bytes("bad_mtl.obj", bad_mtl).unwrap();
        assert_eq!(p.renderers(&report)["bad_mtl"].1, DEFAULT_MATERIAL);
    });
    let warnings: Vec<String> = ring
        .tail(None)
        .into_iter()
        .filter(|r| r.level == LogLevel::Warn)
        .map(|r| format!("{} {:?}", r.message, r.fields))
        .collect();
    for library in ["nowhere.mtl", "bad.mtl"] {
        assert!(
            warnings.iter().any(|w| w.contains(library)),
            "{library}: {warnings:?}"
        );
    }
    // tobj 4.0.5 unwraps a short `Kd` line (lib.rs:783): the panic is caught, not propagated.
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("bad.mtl") && w.contains("parser gave up")),
        "{warnings:?}"
    );
}

#[test]
fn obj_import_is_deterministic() {
    let bytes = std::fs::read(fixture("groups.obj")).unwrap();
    let mut settings = ModelSettings::defaults();
    settings["meshlets"] = true.into();
    let run = |jobs: &JobSystem| {
        import_direct("groups.obj", &bytes, settings.clone(), jobs)
            .unwrap()
            .artifacts
            .into_iter()
            .map(|(k, a)| (k, a.kind, a.bytes))
            .collect::<Vec<_>>()
    };
    let first = run(import_jobs().unwrap());
    assert!(first.iter().any(|(k, _, _)| k == "mesh/Base/0"));
    assert_eq!(first, run(import_jobs().unwrap()), "twice");
    assert_eq!(first, run(&jobs(1)), "one thread");
    assert_eq!(first, run(&jobs(8)), "eight threads");
    let mesh: concordia_assets::MeshData =
        concordia_assets::decode(&first.iter().find(|(k, _, _)| k == "mesh/Lid/0").unwrap().2)
            .unwrap();
    assert!(!mesh.meshlets.is_empty(), "meshlets ran on the pool");
}

const TRIANGLE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\n";

#[test]
fn importer_identity_is_pinned() {
    use concordia_assets::Importer;
    use concordia_import_obj::ObjImporter;
    assert_eq!(ObjImporter.name(), "obj");
    assert_eq!(ObjImporter.version(), 2);
    assert_eq!(ObjImporter.extensions(), ["obj"]);
    let mut defaults = ModelSettings::defaults();
    defaults["uvs"] = "generate_if_missing".into();
    assert_eq!(ObjImporter.default_settings(), defaults);
}

fn rock() -> String {
    let rock = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../concordia-unwrap/tests/corpus/rock.obj");
    std::fs::read_to_string(rock).unwrap()
}

#[test]
fn obj_without_uvs_gets_generated_uv0() {
    let text = rock();
    let mut p = Project::new();
    let report = p.bytes("rock.obj", text.as_bytes()).unwrap();
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
    assert!(
        report.notes[0].starts_with("mesh/rock/0: uv0 generated ("),
        "{:?}",
        report.notes
    );
    let mesh = p.mesh(&report, "mesh/rock/0");
    let source_vertices = text.lines().filter(|l| l.starts_with("v ")).count();
    assert!(
        mesh.positions.len() > source_vertices,
        "seams split vertices"
    );
    assert_eq!(mesh.uv0.len(), mesh.positions.len());
    assert!(mesh.uv0.iter().flatten().all(|c| (0.0..=1.0).contains(c)));
    assert!(
        mesh.uv0.iter().any(|uv| *uv != [0.0, 0.0]),
        "not zero-filled"
    );
    assert!(mesh.uv1.is_empty(), "uv1 stays as the source had it");
    let provenance =
        p.db.uv_provenance(&Project::sub(&report, "mesh/rock/0"))
            .unwrap()
            .unwrap();
    assert_eq!(provenance.uv0, Some(concordia_assets::UvGeneration::Filled));
    assert_eq!(provenance.source_vertices as usize, source_vertices);

    // An existing sidecar without `uvs` (written by version 1) gets the OBJ default too.
    let path = concordia_assets::Sidecar::path_for(&p.dir.path().join("rock.obj"));
    let mut sidecar = concordia_assets::Sidecar::read(&path).unwrap();
    sidecar.settings.as_object_mut().unwrap().remove("uvs");
    sidecar.write(&path).unwrap();
    let again = p.db.import(std::path::Path::new("rock.obj")).unwrap();
    assert_eq!(p.mesh(&again, "mesh/rock/0"), mesh);
}

#[test]
fn obj_with_uvs_keeps_them() {
    let bytes = std::fs::read(fixture("groups.obj")).unwrap();
    let generated = import_direct("groups.obj", &bytes, obj_defaults(), &jobs(1)).unwrap();
    let mut keep = ModelSettings::defaults();
    keep["uvs"] = "keep".into();
    let kept = import_direct("groups.obj", &bytes, keep, &jobs(1)).unwrap();
    assert_eq!(generated.artifacts, kept.artifacts, "every part had its vt");
    assert!(generated.notes.is_empty());
}

#[allow(non_snake_case)]
fn obj_defaults() -> serde_json::Value {
    use concordia_assets::Importer;
    concordia_import_obj::ObjImporter.default_settings()
}

#[test]
fn map_ke_is_the_emissive_texture() {
    let mut p = Project::new();
    std::fs::copy(fixture("checker.png"), p.dir.path().join("checker.png")).unwrap();
    std::fs::write(
        p.dir.path().join("glow.mtl"),
        "newmtl Glow\nKe 1 1 1\nmap_Ke checker.png\n",
    )
    .unwrap();
    let obj = format!("mtllib glow.mtl\n{TRIANGLE}usemtl Glow\nf 1 2 3\n");
    let report = p.bytes("glow.obj", obj.as_bytes()).unwrap();
    let glow: Material = p.load(&report, "material/Glow", AssetKind::Material);
    let slab = surface(&glow);
    assert_eq!(
        slab.emissive_texture.as_ref().map(ToString::to_string),
        Some(format!("asset:{}#texture/checker", report.id))
    );
    assert_eq!(slab.base_color_texture, None);
    assert_eq!(slab.normal_texture, None);
}

#[test]
fn vertex_colors_are_carried_with_alpha_one() {
    let mut p = Project::new();
    let obj = b"v 0 0 0 1 0 0\nv 1 0 0 0 1 0\nv 0 1 0 0 0.5 1\nf 1 2 3\n";
    let report = p.bytes("colors.obj", obj).unwrap();
    let mesh = p.mesh(&report, "mesh/colors/0");
    let color_at = |pos: [f32; 3]| {
        let i = mesh.positions.iter().position(|p| *p == pos).unwrap();
        mesh.colors[i]
    };
    assert_eq!(mesh.colors.len(), 3);
    assert_eq!(color_at([0.0, 0.0, 0.0]), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(color_at([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(color_at([0.0, 1.0, 0.0]), [0.0, 0.5, 1.0, 1.0]);
}

#[test]
fn authored_normals_are_kept() {
    let mut p = Project::new();
    // A flat triangle in XY: computed normals would all be +Z.
    let obj = format!("{TRIANGLE}vn 0 0.6 0.8\nvn 0.6 0 0.8\nvn 0 0 1\nf 1//1 2//2 3//3\n");
    let report = p.bytes("normals.obj", obj.as_bytes()).unwrap();
    let mesh = p.mesh(&report, "mesh/normals/0");
    let normal_at = |pos: [f32; 3]| {
        let i = mesh.positions.iter().position(|p| *p == pos).unwrap();
        mesh.normals[i]
    };
    assert_eq!(normal_at([0.0, 0.0, 0.0]), [0.0, 0.6, 0.8]);
    assert_eq!(normal_at([1.0, 0.0, 0.0]), [0.6, 0.0, 0.8]);
    assert_eq!(normal_at([0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
}

#[test]
fn merged_runs_offset_their_indices() {
    let mut p = Project::new();
    // Group A twice: its second run's vertices follow the first's.
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 5 0 0\nv 6 0 0\nv 5 1 0\nv 9 9 9\n\
g A\nf 1 2 3\ng B\nf 7 1 2\ng A\nf 4 5 6\n";
    let report = p.bytes("runs.obj", obj).unwrap();
    let a = p.mesh(&report, "mesh/A/0");
    assert_eq!(a.indices, [0, 1, 2, 3, 4, 5]);
    assert_eq!(
        a.positions,
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [5.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [5.0, 1.0, 0.0],
        ]
    );
    let b = p.mesh(&report, "mesh/B/0");
    assert_eq!(b.indices, [0, 1, 2]);
    assert_eq!(b.positions[0], [9.0, 9.0, 9.0]);
}

#[test]
fn lines_and_points_are_ignored() {
    let mut p = Project::new();
    // tobj reads a one- or two-corner `f` as a point or a line.
    let obj = format!("{TRIANGLE}v 1 1 0\nl 1 2\np 3\nl 1 2 4\nf 1 2 3\np 4\nf 1 2\nf 3\n");
    let report = p.bytes("mixed.obj", obj.as_bytes()).unwrap();
    let mesh = p.mesh(&report, "mesh/mixed/0");
    assert_eq!(mesh.indices.len(), 3, "only the face");
    assert_eq!(mesh.positions.len(), 3, "no vertex from a line or point");
}

#[test]
fn backslash_mtllib_paths_are_read() {
    let mut p = Project::new();
    std::fs::create_dir(p.dir.path().join("mats")).unwrap();
    std::fs::write(p.dir.path().join("mats/red.mtl"), "newmtl Red\nKd 1 0 0\n").unwrap();
    let obj = format!("mtllib mats\\red.mtl\n{TRIANGLE}usemtl Red\nf 1 2 3\n");
    let report = p.bytes("slash.obj", obj.as_bytes()).unwrap();
    let red: Material = p.load(&report, "material/Red", AssetKind::Material);
    assert_eq!(surface(&red).base_color, [1.0, 0.0, 0.0, 1.0]);
}

#[test]
fn duplicate_material_names_get_unique_sub_paths() {
    let mut p = Project::new();
    std::fs::write(
        p.dir.path().join("dup.mtl"),
        "newmtl Red\nKd 1 0 0\nnewmtl Red\nKd 0 0 1\n",
    )
    .unwrap();
    let obj = format!("mtllib dup.mtl\n{TRIANGLE}usemtl Red\nf 1 2 3\n");
    let report = p.bytes("dup.obj", obj.as_bytes()).unwrap();
    let first = report.sub_assets["material/Red#0"];
    let second = report.sub_assets["material/Red#1"];
    assert_ne!(first, second);
    let red0: Material = p.load(&report, "material/Red#0", AssetKind::Material);
    let red1: Material = p.load(&report, "material/Red#1", AssetKind::Material);
    assert_eq!(surface(&red0).base_color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(surface(&red1).base_color, [0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn sub_ids_are_registered_and_stable() {
    let mut p = Project::new();
    let report = p
        .fixtures(&["groups.obj", "groups.mtl", "checker.png"])
        .unwrap();
    for sub in [
        "mesh/Base/0",
        "mesh/Base/1",
        "mesh/Lid/0",
        "material/Red",
        "material/Blue",
        "material/Green",
        "texture/checker",
    ] {
        assert!(report.sub_assets.contains_key(sub), "{sub}: {report:?}");
    }
    let edited = std::fs::read_to_string(fixture("groups.obj")).unwrap() + "# edited\n";
    let again = p.bytes("groups.obj", edited.as_bytes()).unwrap();
    assert_eq!(again.id, report.id);
    assert_eq!(
        again.sub_assets, report.sub_assets,
        "re-import keeps the ids"
    );
}

#[test]
fn a_file_without_a_stem_names_its_mesh_obj() {
    let obj = format!("{TRIANGLE}f 1 2 3\n");
    let out = import_direct("", obj.as_bytes(), ModelSettings::defaults(), &jobs(1)).unwrap();
    assert!(
        out.artifacts.contains_key("mesh/obj/0"),
        "{:?}",
        out.artifacts.keys()
    );
}

#[test]
fn emission_follows_the_reference_exposure() {
    let bytes = std::fs::read(fixture("groups.obj")).unwrap();
    let strength = |ev: serde_json::Value| {
        let mut settings = ModelSettings::defaults();
        settings["emissive_reference_ev100"] = ev;
        let out = import_direct("groups.obj", &bytes, settings, &jobs(1)).unwrap();
        let blue: Material =
            concordia_assets::decode(&out.artifacts["material/Blue"].bytes).unwrap();
        surface(&blue).emissive_strength
    };
    let base = strength(serde_json::Value::Null);
    assert!(close(base, 1.2), "EV 0: 1.2 nits per unit, got {base}");
    assert!(
        close(strength(2.into()), 4.0 * base),
        "EV 2 is four times brighter"
    );
}
