//! A breakable's split under Photon (the M8 quarry's dark pop): a wall of rigid pieces drawn as
//! one group (`PieceRenderer`, M8 8.5c) splits, a small part flies off and the rest stays; the
//! light the standing wall gathers must not drop when the split happens.

use concordia_assets::{AssetRef, MeshData, PieceRenderer, shapes};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::{Boxes, known_gap};
use crate::{DirectionalLight, Renderer};

/// Bricks across and up, and each brick's size (m).
const COLUMNS: u32 = 6;
const ROWS: u32 = 4;
const BRICK: Vec3 = Vec3::new(0.5, 0.5, 0.2);
/// Frames before the split (the gather settles), and frames watched after it.
const SETTLE: u32 = 48;
const AFTER: u32 = 30;

/// The wall as one piece mesh: brick `i` (row-major from the bottom left) on joint `i`, the wall
/// standing on y = 0, centred on x = 0, its faces at z = ±0.1.
fn wall_mesh() -> MeshData {
    bricks(0..COLUMNS * ROWS, true)
}

/// Bricks `pieces` of the wall as one mesh, each on its own joint when `skinned`.
fn bricks(pieces: impl Iterator<Item = u32>, skinned: bool) -> MeshData {
    let mut mesh = MeshData::default();
    for i in pieces {
        let (c, r) = (i % COLUMNS, i / COLUMNS);
        let centre = Vec3::new(
            (c as f32 + 0.5 - COLUMNS as f32 / 2.0) * BRICK.x,
            (r as f32 + 0.5) * BRICK.y,
            0.0,
        );
        let cube = shapes::cube(BRICK.to_array());
        let base = mesh.positions.len() as u32;
        mesh.positions.extend(
            cube.positions
                .iter()
                .map(|p| (Vec3::from(*p) + centre).to_array()),
        );
        mesh.normals.extend(&cube.normals);
        mesh.tangents.extend(&cube.tangents);
        mesh.uv0.extend(&cube.uv0);
        if skinned {
            mesh.joints
                .extend(cube.positions.iter().map(|_| [i as u16, 0, 0, 0]));
            mesh.weights
                .extend(cube.positions.iter().map(|_| [1.0, 0.0, 0.0, 0.0]));
        }
        mesh.indices.extend(cube.indices.iter().map(|i| i + base));
    }
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}

/// Ground, a sun in front of the wall (+z) and low enough to light the ground behind it, and
/// the wall's mesh and material.
fn scene(boxes: &mut Boxes) -> (AssetRef, AssetRef) {
    let ground = boxes.material("ground", 0.5, 0.0);
    boxes.block(
        &ground,
        Vec3::new(0.0, -0.1, 0.0),
        Vec3::new(16.0, 0.2, 16.0),
    );
    let sun = boxes.spawn_at(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(0.3, -0.6, -1.0).normalize()),
    );
    let light = DirectionalLight {
        illuminance_lux: 20_000.0,
        ..DirectionalLight::default()
    };
    boxes.world.insert(sun, light).unwrap();
    let mesh = boxes.assets.insert_mesh("wall", wall_mesh());
    (mesh, boxes.material("brick", 0.6, 0.0))
}

/// A part of the wall's group placed by `t`, showing `shown`.
fn place(
    boxes: &mut Boxes,
    id: EntityId,
    group: EntityId,
    (mesh, material): &(AssetRef, AssetRef),
    t: Transform,
    shown: Vec<u32>,
) {
    boxes.world.insert(id, t).unwrap();
    let renderer = PieceRenderer {
        meshes: vec![concordia_assets::MeshRenderer {
            mesh: mesh.clone(),
            material: material.clone(),
            cast_shadows: true,
            ..Default::default()
        }],
        pieces: COLUMNS * ROWS,
        shown,
        group: Some(group),
    };
    boxes.world.insert(id, renderer).unwrap();
}

/// The gathered irradiance (green) on the wall's back face, its right half (away from the
/// piece that flies off), as the camera behind the wall sees it.
fn back_face(r: &mut Renderer) -> f32 {
    let (texels, (w, h)) = r.read_screen_gi().expect("Photon gathered this frame");
    let (mut sum, mut n) = (0.0, 0);
    // The camera looks along +z at the back face: its right half is the image's left half
    // (x < 0 in the wall lies on the image's right). Rows clear of the ground and the top.
    for y in h * 3 / 8..h * 5 / 8 {
        for x in w * 2 / 8..w * 4 / 8 {
            sum += texels[(y * w + x) as usize][1];
            n += 1;
        }
    }
    sum / n as f32
}

/// The quarry's dark pop, small: the light the standing part gathers stays within 10% of what
/// the whole wall gathered, every frame for half a second after the split, neither darker nor
/// brighter. Before the fix the group took the flying part's space, so GI's copy of the whole
/// wall rode on that brick: the standing wall gathered 32% of its light, then 280% as the copy,
/// sunlit, swung in front of it. Measured with the fix (RTX 3090): 99.8–100.9%.
#[test]
fn a_split_wall_keeps_its_gathered_light() {
    let Some(device) = crate::test_gpu::device() else {
        return;
    };
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(PhotonTechnique::new(PhotonSettings::fast())));
    let mut boxes = Boxes::new();
    let wall = scene(&mut boxes);
    let whole = Transform::default();
    // Ids in a known order: the split's flying part takes the lowest (the group's first part
    // in entity order), the breakable the next, the standing remainder the highest.
    let mut ids: Vec<EntityId> = (0..3)
        .map(|_| boxes.world.spawn(&mut boxes.ids).unwrap())
        .collect();
    ids.sort();
    let (flying, breakable, standing) = (ids[0], ids[1], ids[2]);
    let all: Vec<u32> = (0..COLUMNS * ROWS).collect();
    place(&mut boxes, breakable, breakable, &wall, whole, all.clone());
    let (eye, target) = (Vec3::new(0.0, 1.0, -4.0), Vec3::new(0.0, 1.0, 0.0));
    for _ in 0..SETTLE {
        boxes.frame(&mut r, eye, target);
    }
    let before = back_face(&mut r);
    assert!(
        before > 0.5,
        "the whole wall's back face gathers light: {before}"
    );
    // The split: the top-left brick (seen from the front) flies off, the rest stands.
    let corner = COLUMNS * ROWS - COLUMNS;
    boxes.world.despawn(breakable).unwrap();
    let rest: Vec<u32> = all.iter().copied().filter(|&p| p != corner).collect();
    place(&mut boxes, standing, breakable, &wall, whole, rest);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    let mut after = Vec::new();
    for k in 0..AFTER {
        // As destruction moves a part: about the wall's origin, where its Transform started.
        let s = (k + 1) as f32 / 60.0;
        let t = Transform {
            translation: Vec3::new(-1.5 * s, 2.0 * s - 4.9 * s * s, -3.0 * s),
            rotation: Quat::from_rotation_y(4.0 * s) * Quat::from_rotation_x(3.0 * s),
            scale: Vec3::ONE,
        };
        place(&mut boxes, flying, breakable, &wall, t, vec![corner]);
        boxes.frame(&mut r, eye, target);
        let now = back_face(&mut r);
        after.push(now);
        low = low.min(now / before);
        high = high.max(now / before);
    }
    eprintln!("before {before}; after {after:?}");
    assert!(
        (0.9..=1.1).contains(&low) && (0.9..=1.1).contains(&high),
        "the standing wall gathered {:.0}–{:.0}% of its light after the split (before {before}; \
         after {after:?})",
        low * 100.0,
        high * 100.0
    );
}

/// A renderer running Photon as fast settings converge, and whether it traces in hardware.
fn photon() -> Option<(Renderer, bool)> {
    let device = crate::test_gpu::device()?;
    let hardware = device.caps().ray_tracing && device.caps().hw_ray_tracing;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(PhotonTechnique::new(PhotonSettings::fast())));
    Some((r, hardware))
}

/// Where the fallen part lies: tipped back onto the ground behind the wall (towards the camera).
fn fallen() -> Transform {
    Transform {
        translation: Vec3::new(0.0, 0.1, -0.15),
        rotation: Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        scale: Vec3::ONE,
    }
}

/// The wall's left columns (seen from the front), which fall; the rest stand.
fn falls(piece: u32) -> bool {
    piece % COLUMNS < 2
}

const CAMERA: (Vec3, Vec3) = (Vec3::new(0.0, 1.6, -5.0), Vec3::new(0.0, 0.5, 0.0));

/// The gathered irradiance after the wall splits and its left columns go to `down` (about the
/// wall's origin), drawn as destruction draws it: one group, settled whole first.
fn split_as_a_group(r: &mut Renderer, down_at: Transform) -> Vec<f32> {
    let mut boxes = Boxes::new();
    let wall = scene(&mut boxes);
    let mut ids: Vec<EntityId> = (0..3)
        .map(|_| boxes.world.spawn(&mut boxes.ids).unwrap())
        .collect();
    ids.sort();
    let (breakable, standing, down) = (ids[0], ids[1], ids[2]);
    let all: Vec<u32> = (0..COLUMNS * ROWS).collect();
    place(
        &mut boxes,
        breakable,
        breakable,
        &wall,
        Transform::default(),
        all.clone(),
    );
    for _ in 0..SETTLE / 2 {
        boxes.frame(r, CAMERA.0, CAMERA.1);
    }
    boxes.world.despawn(breakable).unwrap();
    let (gone, kept): (Vec<u32>, Vec<u32>) = all.into_iter().partition(|&p| falls(p));
    place(
        &mut boxes,
        standing,
        breakable,
        &wall,
        Transform::default(),
        kept,
    );
    place(&mut boxes, down, breakable, &wall, down_at, gone);
    for _ in 0..SETTLE {
        boxes.frame(r, CAMERA.0, CAMERA.1);
    }
    gathered(r)
}

/// The same bricks where they end up, as two plain meshes: what GI sees of them is exact.
fn split_as_plain_meshes(r: &mut Renderer, down_at: Transform) -> Vec<f32> {
    let mut boxes = Boxes::new();
    let (_, material) = scene(&mut boxes);
    let parts = [
        (
            "standing",
            bricks((0..COLUMNS * ROWS).filter(|&p| !falls(p)), false),
            Transform::default(),
        ),
        (
            "fallen",
            bricks((0..COLUMNS * ROWS).filter(|&p| falls(p)), false),
            down_at,
        ),
    ];
    for (name, mesh, t) in parts {
        let mesh = boxes.assets.insert_mesh(name, mesh);
        let id = boxes.world.spawn(&mut boxes.ids).unwrap();
        boxes.world.insert(id, t).unwrap();
        let renderer = concordia_assets::MeshRenderer {
            mesh,
            material: material.clone(),
            cast_shadows: true,
            ..Default::default()
        };
        boxes.world.insert(id, renderer).unwrap();
    }
    for _ in 0..SETTLE + SETTLE / 2 {
        boxes.frame(r, CAMERA.0, CAMERA.1);
    }
    gathered(r)
}

/// The gathered irradiance (green) of every texel.
fn gathered(r: &mut Renderer) -> Vec<f32> {
    let (texels, _) = r.read_screen_gi().expect("Photon gathered this frame");
    texels.iter().map(|t| t[1]).collect()
}

/// How far the gathered irradiance of a group split with its left columns at `down_at` is from
/// the same bricks as plain meshes: the mean absolute difference over the plain meshes' mean;
/// and whether Photon traced in hardware.
fn group_error(down_at: Transform) -> Option<(f32, bool)> {
    let ((mut grouped, hardware), (mut plain, _)) = (photon()?, photon()?);
    let a = split_as_a_group(&mut grouped, down_at);
    let b = split_as_plain_meshes(&mut plain, down_at);
    let diff: f32 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32;
    let mean: f32 = b.iter().sum::<f32>() / b.len() as f32;
    Some((diff / mean.max(1e-6), hardware))
}

/// The bar's floor: a split whose parts stay where they were differs from plain meshes only in
/// how the cards tile the bricks, well under the bar.
#[test]
fn a_split_group_in_place_gathers_as_plain_meshes_do() {
    let Some((error, _)) = group_error(Transform::default()) else {
        return;
    };
    println!("in place against plain meshes: {error:.4}");
    assert!(error <= 0.005, "in place against plain meshes: {error:.4}");
}

/// Known gap (M7 7.0f): GI places a fractured body's whole mesh where its anchor part is, so the
/// parts that move away keep lighting and shadowing from their sockets and have no GI where they
/// are drawn. Measured as [`group_error`] after the left columns fall flat behind the wall.
#[test]
fn moved_pieces_are_missing_from_gi_a_known_gap() {
    let Some((error, hardware)) = group_error(fallen()) else {
        return;
    };
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/m4_reference/fracture_gi_gaps.ron"
    );
    let gaps = known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bar = gaps.bar("moved_pieces").unwrap();
    let name = "wall_half_fallen";
    let gap = bar.gaps(hardware).get(name);
    let verdict = known_gap::judge(name, error, bar.limit, gap, gaps.margin);
    println!("moved pieces' GI error {error:.4} (hardware tracing {hardware}): {verdict:?}");
    verdict.unwrap();
}
