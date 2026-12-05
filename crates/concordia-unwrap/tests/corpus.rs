//! The M15 reference corpus (15.0a): every entry loads, and the metrics run on each.

use concordia_unwrap::corpus::{Corpus, CorpusError, CorpusMesh, NAMES, generate_obj};
use concordia_unwrap::{MetricSettings, UvMesh, measure};

fn loaded() -> Vec<CorpusMesh> {
    let corpus = Corpus::workspace();
    let mut meshes = Vec::new();
    for result in corpus.load_all() {
        match result {
            Ok(mesh) => meshes.push(mesh),
            Err(CorpusError::Missing { name, path, hint }) => {
                eprintln!("skipping {name}: {} is missing ({hint})", path.display());
            }
            Err(e) => panic!("{e}"),
        }
    }
    meshes
}

#[test]
fn corpus_loads_every_mesh() {
    let meshes = loaded();
    let own = NAMES
        .iter()
        .filter(|n| !matches!(**n, "fox" | "flight_helmet" | "boom_box"));
    for name in own {
        assert!(
            meshes.iter().any(|m| m.name == *name),
            "{name} must load without fetched files"
        );
    }
    for m in &meshes {
        assert!(
            !m.indices.is_empty() && m.indices.len() % 3 == 0,
            "{}",
            m.name
        );
        let n = m.positions.len() as u32;
        assert!(
            m.indices.iter().all(|i| *i < n),
            "{}: index out of range",
            m.name
        );
        assert!(
            m.positions.iter().flatten().all(|v| v.is_finite()),
            "{}",
            m.name
        );
    }
    let get = |name: &str| meshes.iter().find(|m| m.name == name).unwrap();
    assert_eq!(get("one_triangle").indices.len(), 3);
    // Identity, not just validity: the strip is 320×120 cells, the rock a surface-nets mesh of
    // a few metres.
    assert_eq!(get("canyon_tile").indices.len() / 3, 320 * 120 * 2);
    assert_eq!(get("gen_sdf_rock").indices.len() / 3, 151_092);
    let extent = |m: &CorpusMesh| {
        (0..3)
            .map(|k| {
                let v = m.positions.iter().map(|p| p[k]);
                v.clone().fold(f32::MIN, f32::max) - v.fold(f32::MAX, f32::min)
            })
            .fold(0.0, f32::max)
    };
    assert!(
        extent(get("gen_sdf_rock")) < 20.0,
        "a rock, not a ground strip"
    );
    assert!(
        extent(get("canyon_tile")) > 50.0,
        "a ground strip, not a rock"
    );
    assert!(
        get("canyon_tile").indices.len() / 3 > 50_000,
        "canyon_tile is a large mesh"
    );
    assert!(
        get("gen_sdf_rock").indices.len() / 3 > 5_000,
        "gen_sdf_rock is a large mesh"
    );
    assert_eq!(
        edge_use_max(get("non_manifold_edge")),
        3,
        "an edge with three faces"
    );
    assert_eq!(
        edge_use_max(get("obj_torus")),
        2,
        "the torus is closed and manifold"
    );
    let zero = get("zero_area_triangles");
    assert!(
        zero.indices.chunks(3).any(|t| area(zero, t) == 0.0),
        "a zero-area triangle"
    );
    assert!(Corpus::workspace().load("nope").is_err());
}

#[test]
fn corpus_obj_files_match_their_generator() {
    for (name, file) in [("obj_rock", "rock.obj"), ("obj_torus", "torus.obj")] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/corpus")
            .join(file);
        let text = generate_obj(name).unwrap();
        assert!(
            !text.contains("\nvt "),
            "{name}: the corpus OBJs have no UVs"
        );
        if std::env::var_os("CONCORDIA_UNWRAP_WRITE_CORPUS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap();
        assert!(
            committed == text,
            "{name}: {file} is stale; rerun with CONCORDIA_UNWRAP_WRITE_CORPUS=1"
        );
    }
}

#[test]
fn measure_runs_on_every_corpus_mesh() {
    for m in loaded() {
        let uvs = planar_xz(&m.positions);
        let mesh = UvMesh {
            positions: &m.positions,
            indices: &m.indices,
            uvs: &uvs,
        };
        let r = measure(&mesh, &MetricSettings::default())
            .unwrap_or_else(|e| panic!("{}: {e}", m.name));
        eprintln!("{}: {} tris, {r:?}", m.name, m.indices.len() / 3);
        assert!(
            r.l2_stretch.is_finite() && r.l2_stretch >= 1.0 - 1e-9,
            "{}: {r:?}",
            m.name
        );
        assert!((0.0..=1.0).contains(&r.utilisation), "{}: {r:?}", m.name);
    }
}

/// A top-down projection scaled into the unit square.
fn planar_xz(p: &[[f32; 3]]) -> Vec<[f32; 2]> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for q in p {
        for (k, v) in [q[0], q[2]].into_iter().enumerate() {
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v);
        }
    }
    let size = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(f32::MIN_POSITIVE);
    p.iter()
        .map(|q| [(q[0] - lo[0]) / size, (q[2] - lo[1]) / size])
        .collect()
}

/// The most faces any welded edge has.
fn edge_use_max(m: &CorpusMesh) -> usize {
    let key = |i: u32| m.positions[i as usize].map(f32::to_bits);
    let mut edges: Vec<_> = m
        .indices
        .chunks(3)
        .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
        .map(|(a, b)| {
            if key(a) < key(b) {
                (key(a), key(b))
            } else {
                (key(b), key(a))
            }
        })
        .collect();
    edges.sort_unstable();
    edges
        .chunk_by(|a, b| a == b)
        .map(<[_]>::len)
        .max()
        .unwrap_or(0)
}

fn area(m: &CorpusMesh, t: &[u32]) -> f64 {
    let p = |k: usize| m.positions[t[k] as usize].map(f64::from);
    let (a, b, c) = (p(0), p(1), p(2));
    let (u, v) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0
}
