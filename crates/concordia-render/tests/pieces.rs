//! Rigid pieces (M8 8.5b): a breakable's parts share one surface and one interior mesh whose
//! vertices sit on their piece's joint; each part (`PieceRenderer`) draws through the skinning
//! path with its own palette, so every part of one breakable is one instanced draw per mesh.
//! Parts of one `group` (8.5c) share a single palette, each piece placed by its part, so the
//! whole breakable is one instance per mesh.

mod common;

use common::{Scene, pixel, renderer, unlit};
use concordia_assets::{AssetRef, MeshData, MeshRenderer, PieceRenderer, shapes};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_render::{Camera, Msaa, Projection, RenderRequest, RenderWorld, Tonemap};

/// `n` cubes of side `size` in a row along x from `x0`, 1.5 × `size` apart, each on its own joint.
fn row(n: u32, size: f32, x0: f32) -> MeshData {
    let mut mesh = MeshData::default();
    for i in 0..n {
        let cube = shapes::cube([size; 3]);
        let base = mesh.positions.len() as u32;
        let dx = x0 + i as f32 * size * 1.5;
        mesh.positions
            .extend(cube.positions.iter().map(|p| [p[0] + dx, p[1], p[2]]));
        mesh.normals.extend(&cube.normals);
        mesh.tangents.extend(&cube.tangents);
        mesh.uv0.extend(&cube.uv0);
        mesh.joints
            .extend(cube.positions.iter().map(|_| [i as u16, 0, 0, 0]));
        mesh.weights
            .extend(cube.positions.iter().map(|_| [1.0, 0.0, 0.0, 0.0]));
        mesh.indices.extend(cube.indices.iter().map(|i| i + base));
    }
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}

/// A breakable of `n` pieces: a surface row and a smaller interior row, two materials.
struct Pieces {
    meshes: Vec<MeshRenderer>,
    pieces: u32,
}

fn breakable(s: &mut Scene, n: u32) -> Pieces {
    let size = 4.0 / (n as f32 * 1.5);
    let surface = s
        .assets
        .insert_mesh(&format!("surface{n}"), row(n, size, -2.0));
    let interior = s
        .assets
        .insert_mesh(&format!("interior{n}"), row(n, size * 0.5, -2.0));
    let red = s.material("red", unlit([0.8, 0.1, 0.1, 1.0]));
    let grey = s.material("grey", unlit([0.4, 0.4, 0.4, 1.0]));
    let renderer = |mesh: AssetRef, material: AssetRef| MeshRenderer {
        mesh,
        material,
        cast_shadows: true,
        ..MeshRenderer::default()
    };
    Pieces {
        meshes: vec![renderer(surface, red), renderer(interior, grey)],
        pieces: n,
    }
}

fn fragment(s: &mut Scene, b: &Pieces, at: Vec3, shown: Vec<u32>) -> EntityId {
    part(s, b, None, (at, Quat::IDENTITY), shown)
}

/// A part of `group` at `(translation, rotation)`, showing `shown`.
fn part(
    s: &mut Scene,
    b: &Pieces,
    group: Option<EntityId>,
    (at, rotation): (Vec3, Quat),
    shown: Vec<u32>,
) -> EntityId {
    let id = s.entity(at, rotation, Vec3::ONE);
    let r = PieceRenderer {
        meshes: b.meshes.clone(),
        pieces: b.pieces,
        shown,
        group,
    };
    s.world.insert(id, r).unwrap();
    id
}

/// A group id that is no live entity (the breakable a split despawned).
fn gone(s: &mut Scene) -> EntityId {
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world.despawn(id).unwrap();
    id
}

/// `n` pieces split into `parts` parts of consecutive pieces, part k moved and turned by k;
/// the last piece is held by no part. Each part's (matrix, pieces).
fn split_into(s: &mut Scene, b: &Pieces, group: EntityId, parts: u32) -> Vec<(Mat4, Vec<u32>)> {
    let held = b.pieces - 1;
    let per = held.div_ceil(parts);
    (0..parts)
        .map(|k| {
            let pieces: Vec<u32> = (k * per..((k + 1) * per).min(held)).collect();
            let at = Vec3::new(0.1 * k as f32, 0.3 * k as f32, -0.2 * k as f32);
            let turn = Quat::from_rotation_z(0.25 * k as f32);
            part(s, b, Some(group), (at, turn), pieces.clone());
            (Mat4::from_rotation_translation(turn, at), pieces)
        })
        .collect()
}

/// An orthographic camera on +z: 4 m tall in a 96 × 64 image, so (x, y) is at pixel
/// (48 + 16x, 32 − 16y).
fn camera(s: &mut Scene) {
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 4.0,
            near: 0.1,
            far: 20.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        clear: [0.02, 0.02, 0.03, 1.0],
        ..Camera::reference()
    };
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera);
}

fn request() -> RenderRequest {
    RenderRequest {
        camera: None,
        view: None,
        width: 96,
        height: 64,
        overlays: None,
        view_mode: Default::default(),
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    }
}

#[test]
fn piece_renderers_draw_each_mesh_skinned_by_a_palette_of_their_pieces() {
    let mut s = Scene::new();
    let b = breakable(&mut s, 4);
    let id = fragment(&mut s, &b, Vec3::X, vec![1, 3, 9]);
    let world = RenderWorld::extract(&s.world);
    let draws: Vec<_> = world.draws.iter().filter(|d| d.entity == id).collect();
    assert_eq!(draws.len(), 2, "surface and interior");
    assert!(draws.iter().all(|d| d.skin == Some(id)));
    assert_eq!(draws[0].world, Mat4::from_translation(Vec3::X));
    let drawn = world.represented(Vec3::ZERO);
    let skin = drawn.skins.iter().find(|k| k.entity == id).unwrap();
    assert_eq!(
        skin.palette,
        [Mat4::ZERO, Mat4::IDENTITY, Mat4::ZERO, Mat4::IDENTITY],
        "its pieces in place, the rest collapsed; piece 9 isn't one"
    );
    assert!(skin.skeleton.is_none() && skin.joints.is_empty());

    let mut empty = Scene::new();
    let b = breakable(&mut empty, 4);
    fragment(&mut empty, &b, Vec3::ZERO, Vec::new());
    let none = PieceRenderer {
        pieces: 0,
        ..PieceRenderer::default()
    };
    let other = empty.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    empty.world.insert(other, none).unwrap();
    assert!(
        RenderWorld::extract(&empty.world).draws.is_empty(),
        "nothing shown, nothing drawn"
    );
}

#[test]
fn one_draw_per_breakable_regardless_of_piece_count() {
    let Some(mut r) = renderer() else { return };
    let mut calls = Vec::new();
    for n in [4, 32] {
        for split in [false, true] {
            let mut s = Scene::new();
            camera(&mut s);
            let b = breakable(&mut s, n);
            match split {
                false => {
                    fragment(&mut s, &b, Vec3::ZERO, (0..n).collect());
                }
                // Every piece its own fragment, each nudged so they are separate bodies.
                true => (0..n).for_each(|p| {
                    fragment(&mut s, &b, Vec3::new(0.0, 0.01 * p as f32, 0.0), vec![p]);
                }),
            }
            let world = RenderWorld::extract(&s.world);
            r.render(&world, &mut s.assets, &request()).unwrap();
            let stats = r.stats();
            assert_eq!(stats.culled, 0, "{n} pieces, split {split}: {stats:?}");
            calls.push((n, split, stats.draw_calls));
        }
    }
    assert_eq!(
        calls,
        [(4, false, 2), (4, true, 2), (32, false, 2), (32, true, 2)],
        "one draw per mesh of the breakable, however many pieces and parts"
    );
}

#[test]
fn parts_out_of_view_do_not_split_the_instanced_draw() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    camera(&mut s);
    let b = breakable(&mut s, 8);
    // Every other part flew far out of view; in entity order the culled sit between the seen.
    for p in 0..8 {
        let x = if p % 2 == 0 { 0.0 } else { 100.0 };
        fragment(&mut s, &b, Vec3::new(x, 0.0, 0.0), vec![p]);
    }
    let world = RenderWorld::extract(&s.world);
    r.render(&world, &mut s.assets, &request()).unwrap();
    let stats = r.stats();
    assert_eq!((stats.draws, stats.culled), (8, 8), "{stats:?}");
    assert_eq!(stats.draw_calls, 2, "{stats:?}");
}

#[test]
fn a_split_fragment_draws_only_its_own_pieces() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    camera(&mut s);
    // Two 1 m pieces, centred at x = -1.25 and x = 0.25.
    let surface = s.assets.insert_mesh("pair", row(2, 1.0, -1.25));
    let red = s.material("red", unlit([0.8, 0.1, 0.1, 1.0]));
    let b = Pieces {
        meshes: vec![MeshRenderer {
            mesh: surface,
            material: red,
            cast_shadows: true,
            ..MeshRenderer::default()
        }],
        pieces: 2,
    };
    // Piece 0 stays put; piece 1's part flew 1.25 m up.
    fragment(&mut s, &b, Vec3::ZERO, vec![0]);
    fragment(&mut s, &b, Vec3::new(0.0, 1.25, 0.0), vec![1]);
    let world = RenderWorld::extract(&s.world);
    let image = r.render(&world, &mut s.assets, &request()).unwrap();
    let at = |x: f32, y: f32| pixel(&image, (48.0 + 16.0 * x) as u32, (32.0 - 16.0 * y) as u32);
    let background = at(-2.5, 1.6);
    assert_ne!(at(-1.25, 0.0), background, "piece 0, where it was");
    assert_ne!(at(0.25, 1.25), background, "piece 1, where its part went");
    assert_eq!(
        at(0.25, 0.0),
        background,
        "piece 1 isn't drawn where it was: part one doesn't hold it"
    );
    assert_eq!(at(-1.25, 1.25), background, "nor piece 0 with part two");
    assert_eq!(r.stats().draw_calls, 1);
}

#[test]
fn a_breakable_has_one_palette_of_its_piece_count_whatever_its_parts() {
    for parts in [1, 2, 7] {
        let mut s = Scene::new();
        let b = breakable(&mut s, 8);
        let group = gone(&mut s);
        let placed = split_into(&mut s, &b, group, parts);
        let world = RenderWorld::extract(&s.world);
        assert_eq!(world.draws.len(), 2, "{parts} parts: one draw per mesh");
        assert!(
            world
                .draws
                .iter()
                .all(|d| d.entity == group && d.skin == Some(group)),
            "{parts} parts: drawn as the breakable"
        );
        let drawn = world.represented(Vec3::ZERO);
        assert_eq!(drawn.skins.len(), 1, "{parts} parts: one palette");
        let skin = &drawn.skins[0];
        assert_eq!(
            (skin.entity, skin.palette.len()),
            (group, 8),
            "{parts} parts"
        );
        for (matrix, pieces) in &placed {
            for &p in pieces {
                let placed = skin.world * skin.palette[p as usize];
                assert!(
                    placed.abs_diff_eq(*matrix, 1e-5),
                    "{parts} parts: piece {p} goes with its part: {placed} vs {matrix}"
                );
            }
        }
        assert_eq!(
            skin.palette[7],
            Mat4::ZERO,
            "{parts} parts: no part holds piece 7"
        );
        assert!(
            drawn.draws.iter().all(|d| d.world == skin.world),
            "{parts} parts: placed by the palette's space"
        );
    }
}

#[test]
fn breakables_sharing_meshes_keep_their_own_palettes() {
    let mut s = Scene::new();
    let b = breakable(&mut s, 4);
    let (one, two) = (gone(&mut s), gone(&mut s));
    split_into(&mut s, &b, one, 2);
    split_into(&mut s, &b, two, 3);
    let drawn = RenderWorld::extract(&s.world).represented(Vec3::ZERO);
    let palettes: Vec<_> = drawn
        .skins
        .iter()
        .map(|k| (k.entity, k.palette.len()))
        .collect();
    let mut want = vec![(one, 4), (two, 4)];
    want.sort();
    assert_eq!(palettes, want);
    assert_eq!(drawn.draws.len(), 4, "two meshes each");
}

#[test]
fn a_grouped_breakable_is_one_instance_per_mesh_whatever_its_parts() {
    let Some(mut r) = renderer() else { return };
    let mut seen = Vec::new();
    for n in [4, 32] {
        for scattered in [false, true] {
            let mut s = Scene::new();
            camera(&mut s);
            let b = breakable(&mut s, n);
            let group = gone(&mut s);
            // One part per piece; scattered, every other part flew far out of view.
            for p in 0..n {
                let x = if scattered && p % 2 == 1 { 100.0 } else { 0.0 };
                let at = Vec3::new(x, 0.01 * p as f32, 0.0);
                part(&mut s, &b, Some(group), (at, Quat::IDENTITY), vec![p]);
            }
            let world = RenderWorld::extract(&s.world);
            r.render(&world, &mut s.assets, &request()).unwrap();
            let stats = r.stats();
            seen.push((n, scattered, stats.draws, stats.culled, stats.draw_calls));
        }
    }
    assert_eq!(
        seen,
        [
            (4, false, 2, 0, 2),
            (4, true, 2, 0, 2),
            (32, false, 2, 0, 2),
            (32, true, 2, 0, 2)
        ],
        "(pieces, scattered, instances, culled, calls)"
    );
}

#[test]
fn a_grouped_part_draws_its_pieces_where_it_is() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    camera(&mut s);
    let surface = s.assets.insert_mesh("pair", row(2, 1.0, -1.25));
    let red = s.material("red", unlit([0.8, 0.1, 0.1, 1.0]));
    let b = Pieces {
        meshes: vec![MeshRenderer {
            mesh: surface,
            material: red,
            cast_shadows: true,
            ..MeshRenderer::default()
        }],
        pieces: 2,
    };
    let group = gone(&mut s);
    // Piece 0's part moved 0.5 m left; piece 1's flew 1.25 m up.
    part(
        &mut s,
        &b,
        Some(group),
        (Vec3::new(-0.5, 0.0, 0.0), Quat::IDENTITY),
        vec![0],
    );
    part(
        &mut s,
        &b,
        Some(group),
        (Vec3::new(0.0, 1.25, 0.0), Quat::IDENTITY),
        vec![1],
    );
    let world = RenderWorld::extract(&s.world);
    let image = r.render(&world, &mut s.assets, &request()).unwrap();
    let at = |x: f32, y: f32| pixel(&image, (48.0 + 16.0 * x) as u32, (32.0 - 16.0 * y) as u32);
    let background = at(-2.5, 1.6);
    assert_ne!(at(-1.75, 0.0), background, "piece 0, moved with its part");
    assert_eq!(at(-0.85, 0.0), background, "piece 0 left where it was");
    assert_ne!(at(0.25, 1.25), background, "piece 1, where its part went");
    assert_eq!(
        at(0.25, 0.0),
        background,
        "piece 1 isn't drawn where it was"
    );
    assert_eq!(r.stats().draw_calls, 1);
}

/// The draws' placement of a group whose lowest-id part holds one piece and flies off at `at`,
/// turned by `turn`, while the rest stands where the breakable stood.
fn split_with_a_flying_piece(at: Vec3, turn: Quat) -> (Vec<Mat4>, Mat4) {
    let mut s = Scene::new();
    let b = breakable(&mut s, 8);
    let group = gone(&mut s);
    let (one, two) = (
        part(
            &mut s,
            &b,
            Some(group),
            (Vec3::ZERO, Quat::IDENTITY),
            vec![],
        ),
        part(
            &mut s,
            &b,
            Some(group),
            (Vec3::ZERO, Quat::IDENTITY),
            vec![],
        ),
    );
    let (flying, standing) = (one.min(two), one.max(two));
    let shown = |s: &mut Scene, id: EntityId, pieces: Vec<u32>| {
        let mut r = s.world.get::<PieceRenderer>(id).unwrap().clone();
        r.shown = pieces;
        s.world.insert(id, r).unwrap();
    };
    shown(&mut s, flying, vec![0]);
    shown(&mut s, standing, (1..8).collect());
    let t = concordia_scene::builtin::Transform {
        translation: at,
        rotation: turn,
        scale: Vec3::ONE,
    };
    s.world.insert(flying, t).unwrap();
    let drawn = RenderWorld::extract(&s.world).represented(Vec3::ZERO);
    let skin = &drawn.skins[0];
    (
        drawn.draws.iter().map(|d| d.world).collect(),
        skin.world * skin.palette[0],
    )
}

/// GI places a group's whole mesh at its draws' world (M9's distance fields, proxies and cards
/// don't read the palette), so that space is the part holding the most pieces: the standing
/// wall, not whichever part has the lowest id. A flying piece then moves only its own matrix,
/// and the group's placement stays put (the M8 quarry's dark pop).
#[test]
fn a_group_is_placed_by_the_part_holding_the_most_pieces() {
    let (still, piece_still) = split_with_a_flying_piece(Vec3::ZERO, Quat::IDENTITY);
    let at = Vec3::new(1.0, 2.0, -3.0);
    let turn = Quat::from_rotation_y(1.2);
    let (moved, piece_moved) = split_with_a_flying_piece(at, turn);
    assert_eq!(still.len(), 2, "one draw per mesh");
    assert!(
        still.iter().chain(&moved).all(|w| *w == Mat4::IDENTITY),
        "placed by the standing part: {still:?} then {moved:?}"
    );
    assert!(piece_still.abs_diff_eq(Mat4::IDENTITY, 1e-5));
    assert!(
        piece_moved.abs_diff_eq(Mat4::from_rotation_translation(turn, at), 1e-5),
        "the flying piece goes with its part: {piece_moved}"
    );
}
