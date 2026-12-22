//! A static tile (M21 21.100): polygons used as they are, joined at shared edges, in either
//! winding; queries walk them as they walk a built tile.

use std::sync::Arc;

use recast_sys::{
    AreaCosts, BuildConfig, DtNavMesh, DtQuery, NavMeshParams, RecastError, TileInput, build_tile,
    static_tile, winding,
};

/// An L of three quads around a 8 × 8 m hole: (0..8, 0..2), (8..10, 0..2) and (8..10, 2..10).
const L_VERTS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [8.0, 0.0, 0.0],
    [10.0, 0.0, 0.0],
    [0.0, 0.0, 2.0],
    [8.0, 0.0, 2.0],
    [10.0, 0.0, 2.0],
    [8.0, 0.0, 10.0],
    [10.0, 0.0, 10.0],
];

fn l_polys() -> Vec<Vec<u32>> {
    // The first in one winding, the others in the other: both are taken.
    vec![vec![0, 1, 4, 3], vec![1, 4, 5, 2], vec![4, 6, 7, 5]]
}

fn mesh(polys: &[Vec<u32>]) -> Arc<DtNavMesh> {
    let tile = static_tile(&L_VERTS, polys, [2.0, 0.5, 0.5]).expect("a static tile");
    let mut mesh = DtNavMesh::new(&NavMeshParams {
        origin: [0.0, 0.0, 0.0],
        tile_width: 10.0,
        tile_depth: 10.0,
        max_tiles: 1,
        max_polys_per_tile: 16,
    })
    .expect("navmesh");
    mesh.add_tile(&tile).expect("adds");
    Arc::new(mesh)
}

fn path_length(query: &mut DtQuery, from: [f32; 3], to: [f32; 3]) -> f32 {
    let costs = AreaCosts::default();
    let reach = [0.5, 1.0, 0.5];
    let a = query.nearest(&costs, from, reach).unwrap().expect("on it");
    let b = query.nearest(&costs, to, reach).unwrap().expect("on it");
    let corridor = query.find_path(&costs, a, b, 64).expect("path");
    assert!(!corridor.partial, "reached");
    let points = query.straight_path(a.1, b.1, &corridor.polys, 16).unwrap();
    points
        .windows(2)
        .map(|w| {
            let d: [f32; 3] = std::array::from_fn(|i| w[1][i] - w[0][i]);
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        })
        .sum()
}

/// Recast's own polygons wind negatively (the winding a static tile turns its polygons to).
#[test]
fn recast_polygons_wind_negatively() {
    let config = BuildConfig {
        cell_size: 0.25,
        cell_height: 0.2,
        agent_height: 1.8,
        agent_radius: 0.5,
        agent_max_climb: 0.3,
        agent_max_slope_deg: 45.0,
        tile_size: 40,
        region_min_size: 8,
        region_merge_size: 20,
        edge_max_len: 12.0,
        edge_max_error: 1.3,
        verts_per_poly: 6,
        detail_sample_dist: 1.5,
        detail_sample_max_error: 0.2,
    };
    let plane = [
        [-5.0, 0.0, -5.0],
        [5.0, 0.0, -5.0],
        [5.0, 0.0, 5.0],
        [-5.0, 0.0, 5.0],
    ];
    let input = TileInput {
        vertices: &plane,
        triangles: &[[0, 2, 1], [0, 3, 2]],
        marks: &[],
        tile: [0, 0],
        min: [-5.0, -1.0, -5.0],
        max: [5.0, 1.0, 5.0],
    };
    let tile = build_tile(&config, &input).unwrap().expect("walkable");
    let mut mesh = DtNavMesh::new(&NavMeshParams {
        origin: [-5.0, 0.0, -5.0],
        tile_width: 10.0,
        tile_depth: 10.0,
        max_tiles: 1,
        max_polys_per_tile: 64,
    })
    .unwrap();
    mesh.add_tile(&tile).unwrap();
    let polys = mesh.polys();
    assert!(!polys.is_empty());
    for p in polys {
        assert!(winding(&p.vertices) < 0.0, "{:?}", p.vertices);
    }
}

/// M21 21.100 fidelity: a path across the L bends at its inner corner (8, 2), as the polygons
/// say: |(1, 1)→(8, 2)| + |(8, 2)→(9, 9)| = 2√50 = 14.142 m, not the 11.314 m straight line
/// over the hole. The polygons come back as given, three of them.
#[test]
fn a_static_tile_walks_its_own_polygons() {
    let mesh = mesh(&l_polys());
    let polys = mesh.polys();
    assert_eq!(polys.len(), 3);
    for (p, want) in polys.iter().zip(l_polys()) {
        let mut got: Vec<[f32; 3]> = p.vertices.clone();
        let mut given: Vec<[f32; 3]> = want.iter().map(|v| L_VERTS[*v as usize]).collect();
        let key = |a: &[f32; 3], b: &[f32; 3]| a.partial_cmp(b).unwrap();
        got.sort_by(key);
        given.sort_by(key);
        for (g, w) in got.iter().zip(&given) {
            assert!(
                g.iter().zip(w).all(|(a, b)| (a - b).abs() < 1e-3),
                "{g:?} {w:?}"
            );
        }
    }
    let mut query = DtQuery::new(mesh, 64).unwrap();
    let length = path_length(&mut query, [1.0, 0.0, 1.0], [9.0, 0.0, 9.0]);
    let want = 2.0 * 50f32.sqrt();
    assert!((length - want).abs() < 1e-2, "{length} vs {want}");
}

/// Bad polygons are refused with a reason, never a crash.
#[test]
fn a_static_tile_refuses_bad_polygons() {
    let agent = [2.0, 0.5, 0.5];
    for polys in [
        vec![],
        vec![vec![0, 1]],
        vec![vec![0, 1, 1]],
        vec![vec![0, 1, 99]],
        vec![vec![0, 1, 2, 3, 4, 5, 6]],
    ] {
        assert!(
            matches!(
                static_tile(&L_VERTS, &polys, agent),
                Err(RecastError::Input(_))
            ),
            "{polys:?}"
        );
    }
    let bad = [[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    assert!(static_tile(&bad, &[vec![0, 1, 2]], agent).is_err());
}
