//! UV generation before `finish_mesh` (M15 15.2b): the `uvs` / `uv1` / `uv_resolution`
//! settings, the vertex split, the derived cache and the notes.

use std::collections::BTreeMap;
use std::sync::Mutex;

use concordia_assets::{
    AssetError, DerivedCache, ImportOutput, MeshData, NoDerivedCache, UvGeneration, import_jobs,
};
use concordia_core::ddc::DdcKey;
use concordia_import_model::{
    ModelSettings, Uv1Mode, UvContext, UvSettings, UvsMode, finish_part, generate_uvs,
};

/// An in-memory cache counting hits and puts.
#[derive(Default)]
struct Counting {
    blobs: Mutex<BTreeMap<DdcKey, Vec<u8>>>,
    hits: Mutex<usize>,
    puts: Mutex<usize>,
}

impl DerivedCache for Counting {
    fn get(&self, key: &DdcKey) -> Result<Option<Vec<u8>>, AssetError> {
        let found = self.blobs.lock().unwrap().get(key).cloned();
        *self.hits.lock().unwrap() += usize::from(found.is_some());
        Ok(found)
    }
    fn put(&self, key: &DdcKey, bytes: &[u8]) -> Result<(), AssetError> {
        *self.puts.lock().unwrap() += 1;
        self.blobs.lock().unwrap().insert(*key, bytes.to_vec());
        Ok(())
    }
}

/// A closed cube over 8 shared vertices (12 triangles), positions and indices only.
fn cube() -> MeshData {
    let positions = (0..8)
        .map(|i| [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32])
        .collect();
    #[rustfmt::skip]
    let indices = vec![
        0, 2, 1, 1, 2, 3, // z = 0
        4, 5, 6, 5, 7, 6, // z = 1
        0, 1, 4, 1, 5, 4, // y = 0
        2, 6, 3, 3, 6, 7, // y = 1
        0, 4, 2, 2, 4, 6, // x = 0
        1, 3, 5, 3, 7, 5, // x = 1
    ];
    MeshData {
        positions,
        indices,
        ..Default::default()
    }
}

/// The cube with every per-vertex stream filled with distinct values.
fn full_cube() -> MeshData {
    let mut m = cube();
    let n = m.positions.len();
    let f = |i: usize, k: f32| i as f32 * 0.1 + k;
    m.normals = (0..n).map(|i| [f(i, 0.1), f(i, 0.2), f(i, 0.3)]).collect();
    m.tangents = (0..n)
        .map(|i| [f(i, 0.4), f(i, 0.5), f(i, 0.6), 1.0])
        .collect();
    m.uv0 = (0..n).map(|i| [f(i, 0.01), f(i, 0.02)]).collect();
    m.colors = (0..n)
        .map(|i| [f(i, 0.7), f(i, 0.8), f(i, 0.9), 1.0])
        .collect();
    m.joints = (0..n).map(|i| [i as u16, 1, 2, 3]).collect();
    m.weights = (0..n).map(|i| [f(i, 0.0), 0.5, 0.25, 0.25]).collect();
    m
}

fn settings(uvs: UvsMode, uv1: Uv1Mode) -> UvSettings {
    UvSettings {
        uvs,
        uv1,
        ..UvSettings::default()
    }
}

fn ctx(settings: UvSettings, cache: &dyn DerivedCache) -> UvContext<'_> {
    UvContext {
        settings,
        jobs: import_jobs().unwrap(),
        cache,
    }
}

/// Each corner's value of a stream, in triangle order.
fn corners<T: Copy>(m: &MeshData, stream: &[T]) -> Vec<T> {
    m.indices.iter().map(|&i| stream[i as usize]).collect()
}

fn bits2(v: Vec<[f32; 2]>) -> Vec<[u32; 2]> {
    v.into_iter().map(|a| a.map(f32::to_bits)).collect()
}
fn bits3(v: Vec<[f32; 3]>) -> Vec<[u32; 3]> {
    v.into_iter().map(|a| a.map(f32::to_bits)).collect()
}
fn bits4(v: Vec<[f32; 4]>) -> Vec<[u32; 4]> {
    v.into_iter().map(|a| a.map(f32::to_bits)).collect()
}

#[test]
fn missing_uvs_are_detected_before_the_zero_fill() {
    let mut out = ImportOutput::default();
    let mut m = cube();
    let c = ctx(
        settings(UvsMode::GenerateIfMissing, Uv1Mode::Keep),
        &NoDerivedCache,
    );
    finish_part(&mut m, "mesh/cube/0", &c, &mut out).unwrap();
    assert_eq!(m.uv0.len(), m.positions.len());
    assert!(m.uv0.iter().any(|uv| *uv != [0.0, 0.0]), "not zero-filled");
    assert!(m.uv0.iter().flatten().all(|c| (0.0..=1.0).contains(c)));
    assert!(m.positions.len() > 8, "the seams split the shared corners");
    m.validate().unwrap();
    let p = &out.uv_provenance["mesh/cube/0"];
    assert_eq!((p.uv0, p.uv1), (Some(UvGeneration::Filled), None));
    assert_eq!(p.source_vertices, 8);
    assert_eq!(p.vertices as usize, m.positions.len());
    assert_eq!(out.notes.len(), 1);
    assert!(
        out.notes[0].starts_with("mesh/cube/0: uv0 generated ("),
        "{:?}",
        out.notes
    );

    // A source that has uv0 keeps it under generate_if_missing.
    let mut m = full_cube();
    let before = m.clone();
    assert_eq!(generate_uvs(&mut m, &c).unwrap(), None);
    assert_eq!(m, before);
}

#[test]
fn keep_is_the_default_and_changes_nothing() {
    assert_eq!(
        ModelSettings::default().uv_settings(),
        UvSettings::default()
    );
    let s = UvSettings::default();
    assert_eq!(
        (s.uvs, s.uv1, s.resolution),
        (UvsMode::Keep, Uv1Mode::Keep, 1024)
    );
    let mut m = cube();
    let mut out = ImportOutput::default();
    finish_part(&mut m, "mesh/cube/0", &ctx(s, &NoDerivedCache), &mut out).unwrap();
    assert_eq!(m.positions.len(), 8);
    assert!(
        m.uv0.iter().all(|uv| *uv == [0.0, 0.0]),
        "zero-filled as before"
    );
    assert!(out.notes.is_empty() && out.uv_provenance.is_empty());
}

#[test]
fn uv1_generate_leaves_uv0_and_shading_unchanged() {
    let source = full_cube();
    let mut m = source.clone();
    let p = generate_uvs(
        &mut m,
        &ctx(settings(UvsMode::Keep, Uv1Mode::Generate), &NoDerivedCache),
    )
    .unwrap()
    .expect("uv1 was generated");
    assert_eq!((p.uv0, p.uv1), (None, Some(UvGeneration::Filled)));
    assert!(m.positions.len() > source.positions.len(), "vertices split");
    assert_eq!(m.uv1.len(), m.positions.len());
    assert_eq!(m.indices.len(), source.indices.len(), "triangles kept");
    assert_eq!(
        bits2(corners(&m, &m.uv0)),
        bits2(corners(&source, &source.uv0))
    );
    assert_eq!(
        bits3(corners(&m, &m.normals)),
        bits3(corners(&source, &source.normals))
    );
    assert_eq!(
        bits4(corners(&m, &m.tangents)),
        bits4(corners(&source, &source.tangents))
    );
    assert_eq!(
        bits3(corners(&m, &m.positions)),
        bits3(corners(&source, &source.positions))
    );
}

#[test]
fn split_vertices_carry_every_stream() {
    let source = full_cube();
    let mut m = source.clone();
    generate_uvs(
        &mut m,
        &ctx(
            settings(UvsMode::Regenerate, Uv1Mode::Keep),
            &NoDerivedCache,
        ),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        bits4(corners(&m, &m.colors)),
        bits4(corners(&source, &source.colors))
    );
    assert_eq!(corners(&m, &m.joints), corners(&source, &source.joints));
    assert_eq!(
        bits4(corners(&m, &m.weights)),
        bits4(corners(&source, &source.weights))
    );
    for len in [
        m.normals.len(),
        m.uv0.len(),
        m.colors.len(),
        m.joints.len(),
        m.weights.len(),
    ] {
        assert_eq!(len, m.positions.len());
    }
    assert!(m.uv1.is_empty(), "an absent stream stays absent");
}

#[test]
fn regenerate_replaces_uv0_and_retangents() {
    let source = full_cube();
    let mut m = source.clone();
    let mut out = ImportOutput::default();
    finish_part(
        &mut m,
        "mesh/cube/0",
        &ctx(
            settings(UvsMode::Regenerate, Uv1Mode::Keep),
            &NoDerivedCache,
        ),
        &mut out,
    )
    .unwrap();
    assert_eq!(
        out.uv_provenance["mesh/cube/0"].uv0,
        Some(UvGeneration::Replaced)
    );
    assert_ne!(corners(&m, &m.uv0), corners(&source, &source.uv0));
    let old_tangents = corners(&source, &source.tangents);
    let new_tangents = corners(&m, &m.tangents);
    assert!(
        new_tangents.iter().zip(&old_tangents).all(|(a, b)| a != b),
        "every tangent came from MikkTSpace again"
    );
    for t in &new_tangents {
        let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-3, "{t:?}");
    }
    assert!(out.notes[0].contains("uv0 regenerated"), "{:?}", out.notes);
}

#[test]
fn both_sets_share_one_unwrap() {
    let cache = Counting::default();
    let mut m = full_cube();
    let p = generate_uvs(
        &mut m,
        &ctx(settings(UvsMode::Regenerate, Uv1Mode::Generate), &cache),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (p.uv0, p.uv1),
        (Some(UvGeneration::Replaced), Some(UvGeneration::Filled))
    );
    assert_eq!(m.uv0, m.uv1);
    assert_eq!(*cache.puts.lock().unwrap(), 1);
}

#[test]
fn unwrap_hits_the_derived_cache() {
    let cache = Counting::default();
    let c = ctx(settings(UvsMode::GenerateIfMissing, Uv1Mode::Keep), &cache);
    let mut first = cube();
    generate_uvs(&mut first, &c).unwrap();
    assert_eq!(*cache.puts.lock().unwrap(), 1);
    assert_eq!(*cache.hits.lock().unwrap(), 0);
    let mut second = cube();
    generate_uvs(&mut second, &c).unwrap();
    assert_eq!(*cache.puts.lock().unwrap(), 1, "not unwrapped again");
    assert_eq!(*cache.hits.lock().unwrap(), 1);
    assert_eq!(first, second);

    // A different resolution is a different entry.
    let other = ctx(
        UvSettings {
            resolution: 512,
            ..c.settings
        },
        &cache,
    );
    generate_uvs(&mut cube(), &other).unwrap();
    assert_eq!(*cache.puts.lock().unwrap(), 2);
}

#[test]
fn corrupt_cache_entries_are_rebuilt() {
    let cache = Counting::default();
    let c = ctx(settings(UvsMode::GenerateIfMissing, Uv1Mode::Keep), &cache);
    let mut good = cube();
    generate_uvs(&mut good, &c).unwrap();
    for bytes in cache.blobs.lock().unwrap().values_mut() {
        *bytes = vec![0xff; 3];
    }
    let mut again = cube();
    generate_uvs(&mut again, &c).unwrap();
    assert_eq!(good, again);
    assert_eq!(*cache.puts.lock().unwrap(), 2, "rebuilt and cached again");
}

#[test]
fn isolated_vertices_are_dropped() {
    let mut m = full_cube();
    m.positions.push([5.0, 5.0, 5.0]);
    m.normals.push([0.0, 1.0, 0.0]);
    m.tangents.push([1.0, 0.0, 0.0, 1.0]);
    m.uv0.push([0.0, 0.0]);
    m.colors.push([1.0; 4]);
    m.joints.push([0; 4]);
    m.weights.push([1.0, 0.0, 0.0, 0.0]);
    let p = generate_uvs(
        &mut m,
        &ctx(settings(UvsMode::Keep, Uv1Mode::Generate), &NoDerivedCache),
    )
    .unwrap()
    .unwrap();
    assert_eq!(p.source_vertices, 9);
    assert!(!m.positions.contains(&[5.0, 5.0, 5.0]));
    m.aabb = MeshData::compute_aabb(&m.positions);
    m.validate().unwrap();
}

#[test]
fn charts_that_do_not_fit_suggest_a_larger_uv_resolution() {
    // 300 disconnected triangles facing every way: one chart each, too many for 16².
    let mut m = MeshData::default();
    for i in 0..300u32 {
        let a = i as f32 * 0.37;
        let (s, c) = (a.sin(), a.cos());
        let base = i as f32 * 3.0;
        m.positions
            .extend([[base, 0.0, 0.0], [base + c, s, 0.0], [base, s, c]]);
        m.indices.extend([i * 3, i * 3 + 1, i * 3 + 2]);
    }
    let s = UvSettings {
        resolution: 16,
        ..settings(UvsMode::GenerateIfMissing, Uv1Mode::Keep)
    };
    let e = generate_uvs(&mut m, &ctx(s, &NoDerivedCache)).unwrap_err();
    assert!(e.contains("uv_resolution"), "{e}");
    assert!(e.contains("16"), "{e}");
}

#[test]
fn bad_uv_settings_are_refused_naming_the_field() {
    let bad = |json: serde_json::Value, field: &str| {
        let e = ModelSettings::from_json(&json).unwrap_err();
        assert!(e.contains(field), "{json}: {e}");
    };
    bad(serde_json::json!({ "uv_resolution": 0 }), "uv_resolution");
    bad(serde_json::json!({ "uv_resolution": 15 }), "uv_resolution");
    bad(
        serde_json::json!({ "uv_resolution": 16385 }),
        "uv_resolution",
    );
    bad(
        serde_json::json!({ "uv_resolution": "big" }),
        "uv_resolution",
    );
    bad(serde_json::json!({ "uvs": "bogus" }), "uvs");
    bad(serde_json::json!({ "uvs": true }), "uvs");
    bad(serde_json::json!({ "uv1": "regenerate" }), "uv1");
    let ok = ModelSettings::from_json(&serde_json::json!({
        "uvs": "regenerate", "uv1": "generate", "uv_resolution": 16
    }))
    .unwrap()
    .uv_settings();
    assert_eq!(
        (ok.uvs, ok.uv1, ok.resolution),
        (UvsMode::Regenerate, Uv1Mode::Generate, 16)
    );
    let ok = ModelSettings::from_json(&serde_json::json!({
        "uvs": "generate_if_missing", "uv1": "keep", "uv_resolution": 16384
    }))
    .unwrap();
    assert_eq!(ok.uv_settings().uvs, UvsMode::GenerateIfMissing);
}

#[test]
fn defaults_json_does_not_list_the_uv_keys() {
    // Listing them would change every new sidecar's settings, and so every import key.
    let d = ModelSettings::defaults();
    for key in ["uvs", "uv1", "uv_resolution"] {
        assert!(d.get(key).is_none(), "{key}");
    }
}

/// The smallest gap, in texels at `resolution`, between the UV bounds of any two charts (a
/// chart: triangles joined through shared vertices).
fn min_chart_gap(indices: &[u32], uvs: &[[f32; 2]], resolution: u32) -> f32 {
    let mut parent: Vec<usize> = (0..uvs.len()).collect();
    fn root(p: &mut [usize], mut v: usize) -> usize {
        while p[v] != v {
            v = p[v];
        }
        v
    }
    for t in indices.chunks(3) {
        let a = root(&mut parent, t[0] as usize);
        for &v in &t[1..] {
            let b = root(&mut parent, v as usize);
            parent[b] = a;
        }
    }
    let mut bounds: BTreeMap<usize, [f32; 4]> = BTreeMap::new();
    for (v, uv) in uvs.iter().enumerate() {
        let r = root(&mut parent, v);
        let b = bounds
            .entry(r)
            .or_insert([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        *b = [
            b[0].min(uv[0]),
            b[1].min(uv[1]),
            b[2].max(uv[0]),
            b[3].max(uv[1]),
        ];
    }
    let boxes: Vec<[f32; 4]> = bounds.into_values().collect();
    assert!(boxes.len() > 1, "more than one chart");
    let mut gap = f32::MAX;
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let dx = (b[0] - a[2]).max(a[0] - b[2]);
            let dy = (b[1] - a[3]).max(a[1] - b[3]);
            gap = gap.min(dx.max(dy));
        }
    }
    gap * resolution as f32
}

#[test]
fn the_padding_reaches_the_unwrap() {
    let resolution = 64;
    let mut m = cube();
    let s = UvSettings {
        resolution,
        ..settings(UvsMode::Keep, Uv1Mode::Generate)
    };
    generate_uvs(&mut m, &ctx(s, &NoDerivedCache))
        .unwrap()
        .unwrap();
    let padded = min_chart_gap(&m.indices, &m.uv1, resolution);
    let source = cube();
    let tight = concordia_unwrap::unwrap(
        &concordia_unwrap::UnwrapInput {
            positions: &source.positions,
            indices: &source.indices,
        },
        &concordia_unwrap::UnwrapSettings {
            resolution,
            padding_texels: 0,
        },
        import_jobs().unwrap(),
    )
    .unwrap();
    let unpadded = min_chart_gap(&tight.indices, &tight.uvs, resolution);
    assert_eq!(concordia_import_model::UV_PADDING_TEXELS, 2);
    assert!(padded >= 1.5, "charts {padded} texels apart at padding 2");
    assert!(
        unpadded < 1.0,
        "charts {unpadded} texels apart at padding 0"
    );
}
