//! Garments (M8 8.10a): a `ClothRenderer` draws its render mesh where its simulated vertices are.
//! The renderer uploads only the simulation positions; the GPU puts every render vertex on its
//! simulation triangle (`Embedding::deform`) and recomputes its normal, and the draw reads those
//! streams. The render vertices are never on the CPU.

mod common;

use std::sync::Arc;

use common::{M1, Scene, differing, pixel, renderer};
use concordia_assets::{
    AssetRef, ClothBinding, ClothRenderer, Embedded, Embedding, MeshData, MeshRenderer,
};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, Projection, RenderRequest, RenderWorld, Renderer};

/// Quads along each side of the render mesh and of the simulation mesh.
const RENDER: u32 = 6;
const SIM: u32 = 3;

/// A 1 m square grid of `n` × `n` quads hanging in the XY plane from y = 0 to y = -1, x from
/// -0.5 to 0.5: its positions and triangles (two per quad: a b c, a c d, counter-clockwise from +z).
fn grid(n: u32) -> (Vec<Vec3>, Vec<u32>) {
    let at =
        |col: u32, row: u32| Vec3::new(col as f32 / n as f32 - 0.5, -(row as f32) / n as f32, 0.0);
    let positions = (0..=n)
        .flat_map(|row| (0..=n).map(move |col| (col, row)))
        .map(|(c, r)| at(c, r))
        .collect();
    let id = |col: u32, row: u32| row * (n + 1) + col;
    let mut indices = Vec::new();
    for row in 0..n {
        for col in 0..n {
            let (a, b) = (id(col, row + 1), id(col + 1, row + 1));
            let (c, d) = (id(col + 1, row), id(col, row));
            indices.extend([a, b, c, a, c, d]);
        }
    }
    (positions, indices)
}

/// The render grid as a skinned mesh (every vertex on joint 0), facing +z.
fn cape_mesh() -> MeshData {
    let (positions, indices) = grid(RENDER);
    let n = positions.len();
    let mut mesh = MeshData {
        positions: positions.iter().map(|p| p.to_array()).collect(),
        normals: vec![[0.0, 0.0, 1.0]; n],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; n],
        uv0: positions.iter().map(|p| [p.x + 0.5, -p.y]).collect(),
        joints: vec![[0; 4]; n],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; n],
        indices,
        ..MeshData::default()
    };
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}

/// Each render vertex on the simulation grid's triangles (`grid`'s layout), found by hand.
fn embedding() -> Embedding {
    let (render, _) = grid(RENDER);
    Embedding(
        render
            .iter()
            .map(|p| {
                let (u, v) = ((p.x + 0.5) * SIM as f32, -p.y * SIM as f32);
                let (col, row) = ((u as u32).min(SIM - 1), (v as u32).min(SIM - 1));
                // Within quad (col, row): fx along +x from its left, fy along +y from its bottom.
                let (fx, fy) = (u - col as f32, 1.0 - (v - row as f32));
                let quad = row * SIM + col;
                match fx >= fy {
                    true => Embedded {
                        triangle: quad * 2,
                        weights: [1.0 - fx, fx - fy, fy],
                        offset: 0.0,
                    },
                    false => Embedded {
                        triangle: quad * 2 + 1,
                        weights: [1.0 - fy, fx, fy - fx],
                        offset: 0.0,
                    },
                }
            })
            .collect(),
    )
}

fn binding() -> Arc<ClothBinding> {
    let (sim, triangles) = grid(SIM);
    Arc::new(
        ClothBinding::new("test-cape".into(), triangles, sim.len() as u32, embedding()).unwrap(),
    )
}

/// The simulation grid moved by `f`.
fn sim_moved(f: impl Fn(Vec3) -> Vec3) -> Vec<Vec3> {
    grid(SIM).0.into_iter().map(f).collect()
}

/// A cape billowing toward the camera, rippled across.
fn billow(p: Vec3) -> Vec3 {
    let z = 0.45 * (std::f32::consts::PI * -p.y).sin()
        + 0.12 * (std::f32::consts::PI * 2.0 * p.x).cos();
    Vec3::new(p.x, p.y + 0.1 * z, z)
}

/// A camera on +z looking at the cape's middle (orthographic, 3 m tall in 128 × 96: (x, y) is at
/// pixel (64 + 32x, 32 − 32y)), and a sun from the front, above and to the left; returns the sun.
fn stage(s: &mut Scene) -> EntityId {
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 3.0,
            near: 0.1,
            far: 20.0,
        },
        msaa: Msaa::Off,
        clear: [0.02, 0.02, 0.03, 1.0],
        ..Camera::reference()
    };
    let middle = Vec3::new(0.0, -0.5, 0.0);
    s.camera(middle + Vec3::new(0.0, 0.0, 6.0), middle, camera);
    s.sun(Vec3::new(0.4, -0.5, -1.0), 20_000.0)
}

fn cloth_material(s: &mut Scene) -> AssetRef {
    s.material(
        "cloth",
        M1 {
            base_color: [0.6, 0.15, 0.1, 1.0],
            metallic: 0.0,
            roughness: 0.7,
            double_sided: true,
            ..M1::default()
        },
    )
}

/// A garment entity at the origin wearing the cape mesh both ways: its skinned `MeshRenderer`
/// (what is drawn without cloth) and a `ClothRenderer` of `positions` in `space`'s space.
fn garment(s: &mut Scene, positions: Vec<Vec3>, space: Option<EntityId>) -> EntityId {
    let mesh = s.assets.insert_mesh("cape", cape_mesh());
    let material = cloth_material(s);
    let drawn = MeshRenderer {
        mesh,
        material,
        cast_shadows: true,
        ..MeshRenderer::default()
    };
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world.insert(id, drawn.clone()).unwrap();
    let cloth = ClothRenderer {
        mesh: drawn,
        space,
        positions,
        binding: binding(),
    };
    s.world.insert(id, cloth).unwrap();
    id
}

fn request() -> RenderRequest {
    RenderRequest {
        camera: None,
        view: None,
        width: 128,
        height: 96,
        overlays: None,
        view_mode: Default::default(),
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    }
}

fn render(r: &mut Renderer, s: &mut Scene) -> Image {
    let world = RenderWorld::extract(&s.world);
    r.render(&world, &mut s.assets, &request()).unwrap()
}

fn at(image: &Image, x: f32, y: f32) -> [u8; 4] {
    pixel(image, (64.0 + 32.0 * x) as u32, (32.0 - 32.0 * y) as u32)
}

#[test]
fn a_cloth_renderer_draws_its_render_mesh_in_its_wearers_space() {
    let mut s = Scene::new();
    let wearer = s.entity(Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE);
    let positions = sim_moved(billow);
    let id = garment(&mut s, positions.clone(), Some(wearer));
    let world = RenderWorld::extract(&s.world);
    let draws: Vec<_> = world.draws.iter().filter(|d| d.entity == id).collect();
    assert_eq!(draws.len(), 1, "the cloth replaces the skinned mesh");
    let cloth = draws[0].cloth.as_ref().expect("deformed by its cloth");
    assert_eq!(cloth.positions, positions);
    assert_eq!(cloth.binding, binding());
    assert_eq!(
        draws[0].world,
        Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0))
    );
    assert_eq!(draws[0].skin, None, "drawn unskinned");

    // A cloth renderer that doesn't fit its binding leaves the skinned mesh.
    let mut s = Scene::new();
    let id = garment(&mut s, vec![Vec3::ZERO; 3], None);
    let world = RenderWorld::extract(&s.world);
    let draw = world.draws.iter().find(|d| d.entity == id).unwrap();
    assert!(
        draw.cloth.is_none(),
        "3 positions for 16 simulation vertices"
    );
}

#[test]
fn the_gpu_puts_the_render_mesh_where_the_embedding_does() {
    let Some(mut r) = renderer() else { return };
    let sim = sim_moved(billow);
    let mut gpu = Scene::new();
    stage(&mut gpu);
    garment(&mut gpu, sim.clone(), None);
    let gpu = render(&mut r, &mut gpu);

    // The same surface deformed on the CPU (`Embedding::deform`), drawn as a plain mesh.
    // Each under its own name: the renderer keeps meshes by reference.
    let scene = |name: &str, mesh: MeshData| {
        let mut s = Scene::new();
        stage(&mut s);
        let mesh = s.assets.insert_mesh(name, mesh);
        let material = cloth_material(&mut s);
        let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
        s.world
            .insert(
                id,
                MeshRenderer {
                    mesh,
                    material,
                    cast_shadows: true,
                    ..MeshRenderer::default()
                },
            )
            .unwrap();
        s
    };
    let rest = cape_mesh();
    let (_, triangles) = grid(SIM);
    let deformed = embedding().deform(&sim, &triangles, &rest.tangents);
    let cpu_mesh = MeshData {
        positions: deformed.positions.iter().map(|p| p.to_array()).collect(),
        normals: deformed.normals.iter().map(|n| n.to_array()).collect(),
        tangents: deformed.tangents.clone(),
        aabb: MeshData::compute_aabb(
            &deformed
                .positions
                .iter()
                .map(|p| p.to_array())
                .collect::<Vec<_>>(),
        ),
        ..rest.clone()
    };
    let cpu = render(&mut r, &mut scene("cpu billow", cpu_mesh));
    let flat = render(&mut r, &mut scene("cpu rest", rest));
    assert!(differing(&cpu, &flat, 2) > 300, "the billow shows");
    let off = differing(&gpu, &cpu, 2);
    assert!(off <= 12, "{off} pixels differ from the CPU-deformed mesh");
}

#[test]
fn simulated_vertices_reach_the_renderer_without_readback() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    stage(&mut s);
    // The cloth has swung 1.5 m to the right of where the skinned mesh would be.
    garment(&mut s, sim_moved(|p| p + Vec3::new(1.5, 0.0, 0.0)), None);
    let image = render(&mut r, &mut s);
    let background = at(&image, -1.5, 0.8);
    assert_ne!(
        at(&image, 1.5, -0.5),
        background,
        "the cape is where its cloth is"
    );
    assert_eq!(at(&image, 0.0, -0.5), background, "not where its skin is");
    let first = r.stats().cloth;
    let sim_vertices = (SIM + 1) * (SIM + 1);
    assert_eq!(first.garments, 1, "{first:?}");
    assert_eq!(first.simulated_vertices, u64::from(sim_vertices));
    assert_eq!(
        first.deformed_vertices,
        u64::from((RENDER + 1) * (RENDER + 1)),
        "the GPU wrote every render vertex"
    );
    assert_eq!(
        first.uploaded_bytes,
        u64::from(sim_vertices) * 16,
        "only the simulation positions travel from the CPU"
    );
    assert!(
        first.binding_bytes > 0,
        "the binding goes up once: {first:?}"
    );
    assert_eq!(first.refused, 0);
    render(&mut r, &mut s);
    let second = r.stats().cloth;
    assert_eq!(second.binding_bytes, 0, "and stays: {second:?}");
    assert_eq!(second.uploaded_bytes, first.uploaded_bytes);
}

#[test]
fn garments_sharing_a_mesh_each_draw_where_their_cloth_is() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    stage(&mut s);
    garment(&mut s, sim_moved(|p| p + Vec3::new(-1.2, 0.0, 0.0)), None);
    garment(&mut s, sim_moved(|p| p + Vec3::new(1.2, 0.5, 0.0)), None);
    let image = render(&mut r, &mut s);
    let background = at(&image, 0.0, 0.8);
    assert_ne!(at(&image, -1.2, -0.5), background, "the first garment");
    assert_ne!(
        at(&image, 1.2, 0.0),
        background,
        "the second, where its own cloth is"
    );
    assert_eq!(
        at(&image, 1.2, -0.9),
        background,
        "not the first one's shape again"
    );
    assert_eq!(at(&image, -1.2, 0.3), background);
    assert_eq!(r.stats().cloth.garments, 2);
}

#[test]
fn a_binding_that_does_not_fit_its_mesh_is_drawn_at_its_skin() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    stage(&mut s);
    let id = garment(&mut s, sim_moved(|p| p + Vec3::new(1.5, 0.0, 0.0)), None);
    // An embedding of 10 render vertices for a mesh of 49.
    let mut short = embedding();
    short.0.truncate(10);
    let (sim, triangles) = grid(SIM);
    let bad = ClothBinding::new("short".into(), triangles, sim.len() as u32, short).unwrap();
    s.world.get_mut::<ClothRenderer>(id).unwrap().binding = Arc::new(bad);
    let image = render(&mut r, &mut s);
    let background = at(&image, -1.5, 0.8);
    assert_ne!(at(&image, 0.0, -0.5), background, "the bind mesh");
    assert_eq!(at(&image, 1.5, -0.5), background, "not the cloth");
    assert_eq!(r.stats().cloth.refused, 1);
}

/// `frames` TAA frames of `s` from a fresh history with still rejection `on`; returns the last.
fn taa_frames(r: &mut Renderer, s: &mut Scene, on: bool, frames: u32) -> Image {
    use concordia_render::temporal::{Temporal, TemporalBackend, TemporalSwitches, Upscale};
    r.set_temporal_switches(TemporalSwitches {
        still_rejection: on,
        ..Default::default()
    });
    r.set_temporal(Temporal {
        backend: TemporalBackend::own,
        upscale: Upscale::X1,
    });
    r.reset_motion_history();
    let mut last = None;
    for _ in 0..frames {
        last = Some(render(r, s));
    }
    last.expect("at least one frame")
}

/// M21 21.113: a garment at rest (its positions unchanged) animates nothing, so still rejection
/// doesn't run and the cape converges with it on as with it off, bit for bit. Before, a drawn
/// garment counted as animating every frame and still rejection clipped its history each frame.
#[test]
fn a_garment_at_rest_keeps_its_taa_convergence() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let sun = stage(&mut s);
    let mut light: concordia_render::DirectionalLight = s.world.get(sun).cloned().unwrap();
    light.shadows = Some(Default::default());
    s.world.insert(sun, light).unwrap();
    garment(&mut s, sim_moved(billow), None);
    // Thin slats toward the sun stripe the cape with shadow edges the jitter moves.
    let slat = cloth_material(&mut s);
    let toward_sun = -Vec3::new(0.4, -0.5, -1.0).normalize() * 1.6;
    for k in 0..10 {
        let at = Vec3::new(0.0, -0.05 - 0.1 * k as f32, 0.2) + toward_sun;
        s.mesh(
            "cube",
            slat.clone(),
            at,
            Quat::IDENTITY,
            Vec3::new(3.0, 0.015, 0.015),
        );
    }
    let off = taa_frames(&mut r, &mut s, false, 16);
    let on = taa_frames(&mut r, &mut s, true, 16);
    let n = differing(&off, &on, 0);
    assert_eq!(n, 0, "{n} pixels differ with still rejection on");
}

/// M21 21.110: a moving garment writes its own motion vectors (last frame's render positions are
/// kept one more frame and fed to the vertex shader), so TAA sees it move instead of holding
/// still. Before, `prev_p` was this frame's position and a moving cape's motion read zero.
#[test]
fn a_moving_garments_motion_vectors_match_its_displacement() {
    let Some(mut r) = renderer() else { return };
    r.set_motion_readback(true);
    let mut s = Scene::new();
    stage(&mut s);
    let id = garment(&mut s, sim_moved(billow), None);
    let frame = |s: &mut Scene, r: &mut Renderer| {
        render(r, s);
        r.read_motion().expect("readback on").clone()
    };
    let first = frame(&mut s, &mut r);
    assert!(first.uv.iter().all(|m| *m == [0.0, 0.0]), "first frame");
    // 0.25 m right is 8 pixels at 32 px/m (orthographic, so depth doesn't matter).
    let shift = Vec3::new(0.25, 0.0, 0.0);
    s.world.get_mut::<ClothRenderer>(id).unwrap().positions = sim_moved(|p| billow(p) + shift);
    let moved = frame(&mut s, &mut r);
    for (x, y) in [(0.25, -0.3), (0.0, -0.5), (0.4, -0.7)] {
        let got = moved.pixels((64.0 + 32.0 * x) as u32, (32.0 - 32.0 * y) as u32);
        assert!(
            (got[0] - 8.0).abs() < 0.5 && got[1].abs() < 0.5,
            "at ({x}, {y}): motion {got:?}, want [8, 0]"
        );
    }
    let held = frame(&mut s, &mut r);
    assert!(held.uv.iter().all(|m| *m == [0.0, 0.0]), "at rest again");
    r.reset_motion_history();
    s.world.get_mut::<ClothRenderer>(id).unwrap().positions = sim_moved(billow);
    let reset = frame(&mut s, &mut r);
    assert!(
        reset.uv.iter().all(|m| *m == [0.0, 0.0]),
        "a motion reset forgets last frame's positions"
    );
}
