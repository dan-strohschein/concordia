//! `asset.uv_layout` through the Engine API (M15 15.4d): a PNG of a part's UV charts (R = chart
//! mask, G = coverage and padding, B = 0) and a legend of where each chart is on the model. A
//! scripted importer writes the meshes; the Fox's generated `uv1` is laid out in
//! `concordia-import-gltf`.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, MethodInfo};
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetUvLayout, AssetsModule, ImportInput, ImportOutput,
    Importer, LAYOUT_COVERED, LAYOUT_PADDING, LayoutSize, MeshData, UV_LAYOUT_DIR, UvChart, encode,
};
use concordia_core::id::AssetId;
use concordia_uv_metrics::touched_texels;
use serde_json::{Value, json};

/// Writes `mesh/Two/0` (two charts in uv0, no uv1), `mesh/Both/0` (one chart in each set) and
/// `mesh/Many/0` (300 one-triangle charts in uv0), plus `mesh/Rock-2.lod/0` (Two's charts).
struct Scripted;

impl Importer for Scripted {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "scripted-layout"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["scripted"]
    }
    fn default_settings(&self) -> Value {
        json!({})
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let mut out = ImportOutput::default();
        for (sub, mesh) in [
            ("mesh/Two/0", two_charts()),
            ("mesh/Both/0", both_sets()),
            ("mesh/Many/0", many_charts(300)),
            ("mesh/Rock-2.lod/0", two_charts()),
        ] {
            input.sub_ids.id(sub);
            out.artifacts.insert(
                sub.to_owned(),
                Artifact {
                    kind: AssetKind::Mesh,
                    bytes: encode(&mesh).unwrap(),
                },
            );
        }
        Ok(out)
    }
}

fn mesh(positions: Vec<[f32; 3]>, uv0: Vec<[f32; 2]>, indices: Vec<u32>) -> MeshData {
    MeshData {
        normals: vec![[0.0, 0.0, 1.0]; positions.len()],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; positions.len()],
        aabb: MeshData::compute_aabb(&positions),
        uv0,
        positions,
        indices,
        ..MeshData::default()
    }
}

/// A unit square at `x` (two triangles over four vertices).
fn square(x: f32) -> [[f32; 3]; 4] {
    [
        [x, 0.0, 0.0],
        [x + 1.0, 0.0, 0.0],
        [x + 1.0, 1.0, 0.0],
        [x, 1.0, 0.0],
    ]
}

/// Squares at x = 0 and x = 2: one a slanted chart low in UV space, the other a chart high in it.
fn two_charts() -> MeshData {
    let positions = [square(0.0), square(2.0)].concat();
    let uv0 = vec![
        [0.05, 0.05],
        [0.45, 0.1],
        [0.4, 0.45],
        [0.1, 0.4],
        [0.55, 0.6],
        [0.95, 0.6],
        [0.95, 0.95],
        [0.55, 0.95],
    ];
    mesh(positions, uv0, vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7])
}

/// A square with uv0 its xy and uv1 a half-size copy.
fn both_sets() -> MeshData {
    let positions = square(0.0).to_vec();
    let uv0: Vec<[f32; 2]> = positions.iter().map(|p| [p[0], p[1]]).collect();
    let uv1 = uv0
        .iter()
        .map(|[u, v]| [0.25 + u / 2.0, 0.25 + v / 2.0])
        .collect();
    MeshData {
        uv1,
        ..mesh(positions, uv0, vec![0, 1, 2, 0, 2, 3])
    }
}

/// `n` separate triangles, each its own chart in its own cell of a 20 × 20 UV grid.
fn many_charts(n: u32) -> MeshData {
    let mut positions = Vec::new();
    let mut uv0 = Vec::new();
    for i in 0..n {
        let (x, y) = ((i % 20) as f32, (i / 20) as f32);
        positions.extend([[x, y, 0.0], [x + 0.5, y, 0.0], [x, y + 0.5, 0.0]]);
        let (u, v) = (x / 20.0, y / 20.0);
        uv0.extend([[u, v], [u + 0.03, v], [u, v + 0.03]]);
    }
    mesh(positions, uv0, (0..n * 3).collect())
}

/// An engine over a project with one scripted model.
struct Fixture {
    engine: Engine,
    session: concordia_core::id::SessionId,
    id: AssetId,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("model.scripted"), "model").unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.threads = NonZeroUsize::MIN;
        config.modules = vec![Arc::new(
            AssetsModule::new(dir.path()).with_importer(Arc::new(Scripted)),
        )];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let report = engine
            .call(
                session,
                "asset.import",
                json!({"path": "model.scripted", "actor": "agent:modeler#1"}),
            )
            .unwrap();
        let id = report["id"].as_str().unwrap().parse().unwrap();
        Self {
            engine,
            session,
            id,
            dir,
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn layout(
        &mut self,
        part: &str,
        set: &str,
        size: Option<u32>,
    ) -> Result<Value, concordia_api::ApiError> {
        let mut params = json!({"asset": format!("asset:{}", self.id), "part": part, "set": set});
        if let Some(size) = size {
            params["size"] = json!(size);
        }
        self.call("asset.uv_layout", params)
    }

    /// The PNG a result names, as RGB8.
    fn png(&self, result: &Value) -> image::RgbImage {
        let path = result["path"].as_str().unwrap();
        image::open(self.dir.path().join(path)).unwrap().to_rgb8()
    }

    fn uv_charts(&mut self, part: &str) -> u64 {
        let stats = self
            .call(
                "asset.uv_stats",
                json!({"asset": format!("asset:{}#{part}", self.id)}),
            )
            .unwrap();
        stats["meshes"][0]["uv0"]["charts"].as_u64().unwrap()
    }
}

fn legend(result: &Value) -> Vec<UvChart> {
    serde_json::from_value(result["legend"].clone()).unwrap()
}

/// Each triangle's UVs.
fn corners(mesh: &MeshData) -> Vec<[[f32; 2]; 3]> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| mesh.uv0[i as usize]))
        .collect()
}

#[test]
fn layout_marks_every_chart_texel() {
    let mut fx = Fixture::new();
    for (part, mesh) in [
        ("mesh/Two/0", two_charts()),
        ("mesh/Many/0", many_charts(300)),
    ] {
        let result = fx.layout(part, "Uv0", Some(256)).unwrap();
        let png = fx.png(&result);
        assert_eq!(png.dimensions(), (256, 256), "{part}");
        let touched = touched_texels(&corners(&mesh), 256).unwrap();
        let mut charts = 0;
        for (i, (pixel, t)) in png.pixels().zip(&touched).enumerate() {
            let [r, g, b] = pixel.0;
            assert_eq!(r != 0, *t, "{part}: texel {i} (row {}) R = {r}", i / 256);
            assert_eq!(b, 0, "{part}: B is reserved");
            match t {
                true => assert_eq!(g, LAYOUT_COVERED, "{part}: texel {i}"),
                false => assert!(g == LAYOUT_PADDING || g == 0, "{part}: texel {i} G = {g}"),
            }
            charts += usize::from(*t);
        }
        assert!(charts > 0, "{part}: something is drawn");
        let padding = png.pixels().filter(|p| p.0[1] == LAYOUT_PADDING).count();
        assert!(padding > 0, "{part}: the padding is shown");
    }
    // Row 0 of the PNG is v = 0: Two's first chart sits low in v, its second high.
    let two = fx.layout("mesh/Two/0", "Uv0", Some(256)).unwrap();
    let png = fx.png(&two);
    assert_eq!(
        png.get_pixel(64, 64).0[0],
        1,
        "chart 0 near uv (0.25, 0.25)"
    );
    assert_eq!(
        png.get_pixel(192, 200).0[0],
        2,
        "chart 1 near uv (0.75, 0.78)"
    );
}

#[test]
fn layout_is_deterministic() {
    let mut a = Fixture::new();
    let mut b = Fixture::new();
    let first = a.layout("mesh/Two/0", "Uv0", Some(512)).unwrap();
    let again = a.layout("mesh/Two/0", "Uv0", Some(512)).unwrap();
    let other = b.layout("mesh/Two/0", "Uv0", Some(512)).unwrap();
    assert_eq!(first, again);
    let bytes = |fx: &Fixture, r: &Value| {
        std::fs::read(fx.dir.path().join(r["path"].as_str().unwrap())).unwrap()
    };
    assert_eq!(
        bytes(&a, &first),
        bytes(&b, &other),
        "same mesh, same PNG bytes"
    );
    assert_eq!(first["legend"], other["legend"]);
    assert_eq!(
        first["path"],
        json!(format!("{UV_LAYOUT_DIR}/{}/mesh_Two_0-uv0-512.png", a.id)),
        "a stable, project-relative path"
    );
    assert!(Path::new(first["path"].as_str().unwrap()).is_relative());
}

#[test]
fn layout_refuses_a_missing_set() {
    let mut fx = Fixture::new();
    let err = fx.layout("mesh/Two/0", "Uv1", None).unwrap_err();
    assert_eq!(err.code(), -32602, "{err:?}");
    assert_eq!(err.data.pointer.as_deref(), Some("/set"));
    for needle in ["mesh/Two/0", "uv1", "generate"] {
        assert!(err.message.contains(needle), "{needle} in {}", err.message);
    }
    let both = fx.layout("mesh/Both/0", "Uv1", None).unwrap();
    assert_eq!(both["charts"], json!(1));
    assert_eq!(fx.png(&both).dimensions(), (1024, 1024), "1024 by default");
    assert!(
        !fx.dir
            .path()
            .join(UV_LAYOUT_DIR)
            .join(fx.id.to_string())
            .join("mesh_Two_0-uv1-1024.png")
            .exists(),
        "nothing is written for a refused call"
    );
}

#[test]
fn layout_legend_matches_the_charts() {
    let mut fx = Fixture::new();
    let result = fx.layout("mesh/Two/0", "Uv0", Some(256)).unwrap();
    let legend = legend(&result);
    assert_eq!(result["charts"], json!(2));
    assert_eq!(legend.len() as u64, fx.uv_charts("mesh/Two/0"));
    let png = fx.png(&result);
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
    for (chart, x) in legend.iter().zip([0.5, 2.5]) {
        assert_eq!(chart.mask as u32, chart.chart + 1);
        assert!((chart.area - 1.0).abs() < 1e-9, "{chart:?}");
        assert!(near(chart.centroid, [x, 0.5, 0.0]), "{chart:?}");
        let owned = png.pixels().filter(|p| p.0[0] == chart.mask).count();
        assert_eq!(chart.texels as usize, owned, "{chart:?}");
    }

    // Past 254 charts the mask wraps: 1 + (chart % 254).
    let many = fx.layout("mesh/Many/0", "Uv0", Some(256)).unwrap();
    let legend = self::legend(&many);
    assert_eq!(many["charts"], json!(300));
    assert_eq!(legend.len() as u64, fx.uv_charts("mesh/Many/0"));
    for chart in &legend {
        assert_eq!(chart.mask as u32, 1 + chart.chart % 254, "{chart:?}");
        assert!(chart.texels > 0, "{chart:?}");
    }
    assert_eq!(legend[254].mask, 1);
    let last = legend[299].centroid;
    let third = 0.5 / 3.0;
    assert!(near(last, [19.0 + third, 14.0 + third, 0.0]), "{last:?}");
}

#[test]
fn layout_refuses_bad_params() {
    let mut fx = Fixture::new();
    for size in [0, 255, 4097] {
        let err = fx.layout("mesh/Two/0", "Uv0", Some(size)).unwrap_err();
        assert_eq!(err.code(), -32602, "{size}: {err:?}");
        assert_eq!(err.data.pointer.as_deref(), Some("/size"), "{size}");
    }
    for part in ["mesh/Nope/0", "material/x", ""] {
        let err = fx.layout(part, "Uv0", None).unwrap_err();
        assert_eq!(err.code(), -32602, "{part}: {err:?}");
    }
    let id = fx.id;
    for asset in [
        format!("asset:{id}#mesh/Two/0"),
        "not a reference".to_owned(),
        "builtin:mesh/cube".to_owned(),
        "asset:018bcfe5-6800-7fff-bfff-ffffffffffff".to_owned(),
    ] {
        let err = fx
            .call(
                "asset.uv_layout",
                json!({"asset": asset, "part": "mesh/Two/0", "set": "Uv0"}),
            )
            .unwrap_err();
        assert_eq!(err.code(), -32602, "{asset}: {err:?}");
    }
    let err = fx
        .call(
            "asset.uv_layout",
            json!({"asset": format!("asset:{id}"), "part": "mesh/Two/0", "set": "Uv0", "extra": 1}),
        )
        .unwrap_err();
    assert_eq!(err.code(), -32602, "unknown params are refused: {err:?}");
}

#[test]
fn uv_layout_is_read_only() {
    assert!(!MethodInfo::of::<AssetUvLayout>().mutates);
    let mut fx = Fixture::new();
    fx.call(
        "scene.new",
        json!({"path": "scenes/a.scene.ron", "name": "A", "actor": "agent:t"}),
    )
    .unwrap();
    let history = fx.call("txn.history", json!({})).unwrap();
    fx.layout("mesh/Two/0", "Uv0", Some(256))
        .expect("no actor needed");
    assert_eq!(
        fx.call("txn.history", json!({})).unwrap(),
        history,
        "not journaled"
    );
}

#[test]
fn sizes_at_both_ends_are_accepted() {
    assert_eq!(
        LayoutSize::try_from(256).map(LayoutSize::get).ok(),
        Some(256)
    );
    assert_eq!(
        LayoutSize::try_from(4096).map(LayoutSize::get).ok(),
        Some(4096)
    );
    assert!(LayoutSize::try_from(255).is_err());
    assert!(LayoutSize::try_from(4097).is_err());
    assert_eq!(LayoutSize::DEFAULT.get(), 1024);
    let mut fx = Fixture::new();
    for size in [256, 4096] {
        let result = fx.layout("mesh/Both/0", "Uv1", Some(size)).unwrap();
        assert_eq!(fx.png(&result).dimensions(), (size, size), "{size}");
    }
}

#[test]
fn a_missing_part_points_at_part() {
    let mut fx = Fixture::new();
    for part in ["mesh/Nope/0", "material/x"] {
        let err = fx.layout(part, "Uv0", None).unwrap_err();
        assert_eq!(err.code(), -32602, "{part}: {err:?}");
        assert_eq!(err.data.pointer.as_deref(), Some("/part"), "{part}");
    }
}

#[test]
fn coverage_and_padding_have_the_documented_values() {
    assert_eq!((LAYOUT_COVERED, LAYOUT_PADDING), (255, 128));
    let mut fx = Fixture::new();
    // Both's uv1 is the square [0.25, 0.75]²: texels 64..=191 on each axis at 256.
    let result = fx.layout("mesh/Both/0", "Uv1", Some(256)).unwrap();
    let png = fx.png(&result);
    let g = |x: u32| png.get_pixel(x, 100).0[1];
    let r = |x: u32| png.get_pixel(x, 100).0[0];
    assert_eq!((g(64), g(191)), (255, 255), "chart texels");
    assert_eq!((r(64), r(191)), (1, 1));
    assert_eq!(
        (g(62), g(63), g(192), g(193)),
        (128, 128, 128, 128),
        "2 texels of padding"
    );
    assert_eq!((r(63), r(192)), (0, 0), "padding has no chart");
    assert_eq!((g(61), g(194)), (0, 0), "free beyond the padding");
}

#[test]
fn part_names_keep_dashes_and_dots_in_the_file_name() {
    let mut fx = Fixture::new();
    let result = fx.layout("mesh/Rock-2.lod/0", "Uv0", Some(256)).unwrap();
    assert_eq!(
        result["path"],
        json!(format!(
            "{UV_LAYOUT_DIR}/{}/mesh_Rock-2.lod_0-uv0-256.png",
            fx.id
        ))
    );
    assert!(
        fx.dir
            .path()
            .join(result["path"].as_str().unwrap())
            .is_file()
    );
}
