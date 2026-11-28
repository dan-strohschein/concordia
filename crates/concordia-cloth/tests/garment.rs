//! The garment asset (M8 8.7): a coarse simulation mesh welded and simplified from the render
//! mesh, the render mesh embedded in it, per-vertex maps, tethers to the skinned vertices, and
//! `.garment.ron` as canonical text.

use std::collections::{BTreeMap, BinaryHeap};

use concordia_assets::MeshData;
use concordia_cloth::{
    Garment, Map, Maps, SimSpec, TetherMode, embed, project_max_distance, sim_mesh, tethers,
};
use concordia_core::math::{Mat4, Quat, Vec3};

/// A 1 m square cape in the xy plane, hanging from y = 0 down to y = -1, `n` × `n` quads. The
/// left and right halves don't share vertices along x = 0.5 (a UV seam). Joint 0 holds the top,
/// joint 1 the bottom, blended by height.
fn cape(n: u32) -> MeshData {
    let mut mesh = MeshData::default();
    let half = n / 2;
    for side in [0..=half, half..=n] {
        let first = mesh.positions.len() as u32;
        let cols = side.end() - side.start() + 1;
        for row in 0..=n {
            for col in side.clone() {
                let (x, y) = (col as f32 / n as f32, -(row as f32) / n as f32);
                mesh.positions.push([x, y, 0.0]);
                mesh.normals.push([0.0, 0.0, 1.0]);
                mesh.tangents.push([1.0, 0.0, 0.0, 1.0]);
                mesh.uv0.push([x, -y]);
                mesh.joints.push([0, 1, 0, 0]);
                mesh.weights.push([1.0 + y, -y, 0.0, 0.0]);
            }
        }
        for row in 0..n {
            for c in 0..cols - 1 {
                let at = |r: u32, c: u32| first + r * cols + c;
                let (a, b, d, e) = (
                    at(row, c),
                    at(row, c + 1),
                    at(row + 1, c),
                    at(row + 1, c + 1),
                );
                mesh.indices.extend([a, d, b, b, d, e]);
            }
        }
    }
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}

fn spec() -> SimSpec {
    SimSpec {
        triangles: 64,
        max_error: 0.01,
    }
}

/// Anchors (max distance 0) along the top edge, free below.
fn top_pinned(positions: &[[f32; 3]]) -> Map {
    Map::PerVertex(
        positions
            .iter()
            .map(|p| if p[1] > -1e-4 { 0.0 } else { 0.2 })
            .collect(),
    )
}

#[test]
fn the_simulation_mesh_is_welded_coarser_and_keeps_the_skin() {
    let render = cape(16);
    let sim = sim_mesh(&render, &spec()).unwrap();
    let triangles = sim.indices.len() / 3;
    assert!((2..=64 * 2).contains(&triangles), "{triangles} triangles");
    assert_eq!(
        MeshData::compute_aabb(&sim.positions),
        render.aabb,
        "it still spans the whole cape"
    );
    assert!(sim.positions.len() < render.positions.len());
    let mut seen = std::collections::BTreeSet::new();
    for p in &sim.positions {
        assert!(seen.insert(p.map(f32::to_bits)), "welded: {p:?} twice");
    }
    assert_eq!(sim.joints.len(), sim.positions.len());
    assert_eq!(sim.weights.len(), sim.positions.len());
    assert_eq!(sim_mesh(&render, &spec()).unwrap(), sim, "deterministic");
}

#[test]
fn embedding_reproduces_the_render_mesh_at_rest() {
    let render = cape(16);
    let sim = sim_mesh(&render, &spec()).unwrap();
    let embedding = embed(&render, &sim).unwrap();
    let rest: Vec<Vec3> = sim.positions.iter().map(|p| Vec3::from_array(*p)).collect();
    let placed = embedding.apply(&rest, &sim.indices);
    assert_eq!(placed.len(), render.positions.len());
    for (v, (got, want)) in placed.iter().zip(&render.positions).enumerate() {
        let off = got.distance(Vec3::from_array(*want));
        assert!(off < 1e-4, "render vertex {v}: {off} m off");
    }
    // It follows the simulation mesh: moved as a whole, the render mesh moves with it.
    let lifted: Vec<Vec3> = rest.iter().map(|p| *p + Vec3::Y).collect();
    let moved = embedding.apply(&lifted, &sim.indices);
    assert!((moved[0] - Vec3::from_array(render.positions[0]) - Vec3::Y).length() < 1e-4);
}

#[test]
fn zero_max_distance_vertices_are_skinned_exactly() {
    let render = cape(16);
    let sim = sim_mesh(&render, &spec()).unwrap();
    let max_distance = top_pinned(&sim.positions)
        .resolve(sim.positions.len())
        .unwrap();
    // The bottom joint swings; the cloth was left somewhere else entirely.
    let palette = [
        Mat4::IDENTITY,
        Mat4::from_rotation_translation(Quat::from_rotation_x(0.6), Vec3::new(0.0, 0.0, 0.3)),
    ];
    let skinned = concordia_anim::skin_vertices(&sim_render(&sim), &palette)
        .unwrap()
        .positions;
    let mut positions: Vec<Vec3> = skinned
        .iter()
        .map(|p| *p + Vec3::new(0.5, -0.4, 0.7))
        .collect();
    project_max_distance(&mut positions, &skinned, &max_distance).unwrap();
    for v in 0..positions.len() {
        let gap = positions[v].distance(skinned[v]);
        match max_distance[v] {
            0.0 => assert_eq!(positions[v], skinned[v], "vertex {v} is skinned exactly"),
            md => assert!(gap <= md + 1e-6, "vertex {v}: {gap} past {md}"),
        }
    }
    let short = vec![0.0; positions.len() - 1];
    assert!(project_max_distance(&mut positions, &skinned, &short).is_err());
}

/// The simulation mesh with the render streams skinning needs.
fn sim_render(sim: &MeshData) -> MeshData {
    MeshData {
        normals: vec![[0.0, 0.0, 1.0]; sim.positions.len()],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; sim.positions.len()],
        uv0: vec![[0.0, 0.0]; sim.positions.len()],
        ..sim.clone()
    }
}

/// Shortest distances along the mesh's edges from every anchor (an independent Dijkstra).
fn graph_distances(sim: &MeshData, anchors: &[u32]) -> Vec<f32> {
    let mut edges: BTreeMap<u32, Vec<(u32, f32)>> = BTreeMap::new();
    for t in sim.indices.chunks(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let d = Vec3::from_array(sim.positions[a as usize])
                .distance(Vec3::from_array(sim.positions[b as usize]));
            edges.entry(a).or_default().push((b, d));
            edges.entry(b).or_default().push((a, d));
        }
    }
    let mut best = vec![f32::INFINITY; sim.positions.len()];
    let mut queue = BinaryHeap::new();
    for &a in anchors {
        best[a as usize] = 0.0;
        queue.push((std::cmp::Reverse(0u64), a));
    }
    while let Some((std::cmp::Reverse(d), v)) = queue.pop() {
        let d = f32::from_bits(d as u32);
        if d > best[v as usize] {
            continue;
        }
        for &(w, len) in edges.get(&v).into_iter().flatten() {
            let next = d + len;
            if next < best[w as usize] {
                best[w as usize] = next;
                queue.push((std::cmp::Reverse(u64::from(next.to_bits())), w));
            }
        }
    }
    best
}

#[test]
fn tethers_connect_every_free_vertex_to_its_nearest_anchor() {
    let render = cape(16);
    let sim = sim_mesh(&render, &spec()).unwrap();
    let max_distance = top_pinned(&sim.positions)
        .resolve(sim.positions.len())
        .unwrap();
    let anchors: Vec<u32> = (0..sim.positions.len() as u32)
        .filter(|&v| max_distance[v as usize] == 0.0)
        .collect();
    let free = sim.positions.len() - anchors.len();
    assert!(!anchors.is_empty() && free > 0);
    let at = |v: u32| Vec3::from_array(sim.positions[v as usize]);

    let euclid = tethers(&sim, &max_distance, TetherMode::Euclidean).unwrap();
    assert_eq!(euclid.len(), free, "one tether per free vertex");
    for t in &euclid {
        let nearest = anchors
            .iter()
            .map(|&a| at(t.vertex).distance(at(a)))
            .fold(f32::INFINITY, f32::min);
        assert!(anchors.contains(&t.anchor));
        assert!((t.length - nearest).abs() < 1e-5, "{t:?} against {nearest}");
    }

    let geodesic = tethers(&sim, &max_distance, TetherMode::Geodesic).unwrap();
    let along = graph_distances(&sim, &anchors);
    assert_eq!(geodesic.len(), free);
    for t in &geodesic {
        assert!(anchors.contains(&t.anchor));
        let want = along[t.vertex as usize];
        assert!((t.length - want).abs() < 1e-4, "{t:?} against {want}");
        assert!(
            t.length >= at(t.vertex).distance(at(t.anchor)) - 1e-5,
            "never shorter than straight"
        );
    }
}

fn garment() -> Garment {
    Garment {
        source: "asset:01a220ac-4979-71b7-8418-4d7a8c055055#mesh/cape".into(),
        simulation: spec(),
        maps: Maps {
            max_distance: Map::PerVertex(vec![0.0, 0.1, 0.25]),
            backstop_distance: Map::Uniform(0.0),
            backstop_radius: Map::Uniform(0.0),
            stiffness: Map::Uniform(1.0),
            mass: Map::Uniform(0.01),
            damping: Map::Uniform(0.05),
        },
        tethers: TetherMode::Geodesic,
    }
}

#[test]
fn garment_round_trips_canonically() {
    let g = garment();
    let text = concordia_scene::write_document(&g).unwrap();
    let back: Garment = concordia_scene::read_document(&text).unwrap();
    assert_eq!(back, g);
    assert_eq!(concordia_scene::write_document(&back).unwrap(), text);
    g.validate(3).unwrap();
}

#[test]
fn invalid_maps_are_errors() {
    let errors = |maps: Maps| garment_with(maps).validate(3).unwrap_err().to_string();
    let ok = garment().maps;
    let wrong_length = errors(Maps {
        max_distance: Map::PerVertex(vec![0.0, 0.1]),
        ..ok.clone()
    });
    assert!(
        wrong_length.contains("max_distance") && wrong_length.contains('3'),
        "{wrong_length}"
    );
    let nan = errors(Maps {
        stiffness: Map::PerVertex(vec![1.0, f32::NAN, 1.0]),
        ..ok.clone()
    });
    assert!(nan.contains("stiffness"), "{nan}");
    let negative = errors(Maps {
        max_distance: Map::Uniform(-0.1),
        ..ok.clone()
    });
    assert!(negative.contains("max_distance"), "{negative}");
    let massless = errors(Maps {
        mass: Map::Uniform(0.0),
        ..ok.clone()
    });
    assert!(massless.contains("mass"), "{massless}");
    let spec = Garment {
        simulation: SimSpec {
            triangles: 0,
            max_error: 0.01,
        },
        ..garment()
    };
    assert!(spec.validate(3).is_err(), "at least one triangle");
}

fn garment_with(maps: Maps) -> Garment {
    Garment { maps, ..garment() }
}
