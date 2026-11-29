//! Cloth's debug layers (M8 8.10c): the brush's tint and ring (`garment_paint`), and in play each
//! worn garment's simulation mesh, tethers, max-distance spheres, backstop spheres (8.16) and
//! body proxies.

use std::collections::BTreeSet;

use concordia_api::{DebugGeometry, DebugTriangle, Engine, WorldSel};
use concordia_assets::{ClothRenderer, vertex_normals};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::world_transform;
use concordia_terra::World;

use crate::module::EngineState;
use crate::paint::BrushView;
use crate::play::{Library, PlayGarments, Prepared, skin, wearer};
use crate::{WornGarment, mirror_x};

/// The brush's tint and ring.
pub const PAINT_LAYER: &str = "garment_paint";
/// The simulation mesh's edges (play).
const MESH: &str = "cloth_mesh";
/// Each free vertex's tether to its anchor (play).
const TETHERS: &str = "cloth_tethers";
/// A circle of each free vertex's max distance around its skinned place (play).
const MAX_DISTANCE: &str = "cloth_max_distance";
/// Each free vertex's backstop sphere behind its skinned place (play; 8.16).
const BACKSTOP: &str = "cloth_backstop";
/// The body proxies the garment collides with (play).
const PROXIES: &str = "cloth_proxies";
/// Every layer cloth draws.
pub(crate) const LAYERS: [&str; 6] = [PAINT_LAYER, MESH, TETHERS, MAX_DISTANCE, BACKSTOP, PROXIES];

/// Segments of the brush ring, and of smaller circles.
const RING_SEGMENTS: usize = 48;
const SEGMENTS: usize = 12;
/// How far the ring sits off the surface (m), so it isn't inside it.
const LIFT: f32 = 0.002;
/// The tint's opacity.
const TINT_ALPHA: f32 = 0.65;
const RING: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const MIRRORED: [f32; 4] = [1.0, 1.0, 1.0, 0.5];
const MESH_COLOR: [f32; 4] = [0.3, 0.9, 1.0, 1.0];
const TETHER_COLOR: [f32; 4] = [1.0, 0.85, 0.2, 0.8];
const SPHERE_COLOR: [f32; 4] = [0.6, 0.6, 1.0, 0.5];
const BACKSTOP_COLOR: [f32; 4] = [1.0, 0.45, 0.35, 0.6];
const PROXY_COLOR: [f32; 4] = [0.4, 1.0, 0.45, 1.0];

/// The geometry of `layer` in `world`, if it draws anything.
pub(crate) fn geometry(engine: &Engine, world: WorldSel, layer: &str) -> Option<DebugGeometry> {
    let mut g = DebugGeometry::default();
    match (layer, world) {
        (PAINT_LAYER, _) => paint(&mut g, brush(engine, world)?),
        (MESH | TETHERS | MAX_DISTANCE | BACKSTOP | PROXIES, WorldSel::play) => {
            let library = &engine.play_state::<PlayGarments>()?.0;
            let world = engine.world(WorldSel::play).ok()?;
            for id in world.entity_ids_sorted() {
                if let Some(worn) = worn_in_play(world, library, id) {
                    constraints(&mut g, layer, &worn);
                }
            }
        }
        _ => return None,
    }
    (!(g.lines.is_empty() && g.triangles.is_empty())).then_some(g)
}

/// The brush view, when it is drawn in `world`.
fn brush(engine: &Engine, world: WorldSel) -> Option<&BrushView> {
    engine
        .state::<EngineState>()?
        .brush
        .as_ref()
        .filter(|b| b.world == world)
}

/// The garment tinted by its map (each triangle by its corners' mean), and the ring.
fn paint(g: &mut DebugGeometry, b: &BrushView) {
    let (faces, _) = b.indices.as_chunks::<3>();
    for face in faces {
        let corner = |k: usize| b.positions.get(face[k] as usize).copied();
        let (Some(p0), Some(p1), Some(p2)) = (corner(0), corner(1), corner(2)) else {
            continue;
        };
        let mean = face
            .iter()
            .map(|&v| b.values.get(v as usize).copied().unwrap_or(0.0))
            .sum::<f32>()
            / 3.0;
        let [r, gr, bl] = b.legend.color(mean).map(linear);
        g.triangles.push(DebugTriangle {
            points: [p0, p1, p2],
            color: [r, gr, bl, TINT_ALPHA],
        });
    }
    let Some((at, normal)) = b.ring else {
        return;
    };
    ring(g, at, normal, b.radius, RING);
    if let Some(frame) = b.mirror {
        let image = mirror_x(at, frame);
        let image_normal = mirror_x(at + normal, frame) - image;
        ring(g, image, image_normal, b.radius, MIRRORED);
    }
}

/// A circle of `radius` around `at` across `normal`, lifted off the surface.
fn ring(g: &mut DebugGeometry, at: Vec3, normal: Vec3, radius: f32, color: [f32; 4]) {
    let n = normal.normalize_or_zero();
    if n == Vec3::ZERO {
        return;
    }
    let u = n.any_orthonormal_vector();
    g.circle(at + n * LIFT, u, n.cross(u), radius, RING_SEGMENTS, color);
}

/// One worn garment in play: its prepared data, simulated and skinned positions, and its
/// posed body proxies.
struct InPlay<'a> {
    prepared: &'a Prepared,
    positions: Vec<Vec3>,
    skinned: Vec<Vec3>,
    proxies: Vec<(Vec3, Vec3, f32, f32)>,
}

fn worn_in_play<'a>(world: &World, library: &'a Library, id: EntityId) -> Option<InPlay<'a>> {
    let worn = world.get::<WornGarment>(id)?;
    let drawn = world.get::<ClothRenderer>(id)?;
    let prepared = library.garments.get(&worn.garment)?;
    let at = drawn
        .space
        .and_then(|s| world_transform(world, s))
        .unwrap_or(Mat4::IDENTITY);
    let posed = wearer(world, id).ok()?;
    let proxies = worn
        .proxies
        .as_ref()
        .and_then(|p| library.proxies.get(p))
        .and_then(|p| p.posed(&posed.palette).ok())
        .unwrap_or_default();
    Some(InPlay {
        prepared,
        positions: drawn
            .positions
            .iter()
            .map(|p| at.transform_point3(*p))
            .collect(),
        skinned: skin(&prepared.sim, &posed.palette).ok()?,
        proxies,
    })
}

/// One of the play layers for one garment.
fn constraints(g: &mut DebugGeometry, layer: &str, worn: &InPlay<'_>) {
    match layer {
        MESH => mesh(g, worn),
        TETHERS => tethers(g, worn),
        MAX_DISTANCE => spheres(g, worn),
        BACKSTOP => backstops(g, worn),
        _ => proxies(g, &worn.proxies),
    }
}

/// Each simulation edge once, between the simulated positions.
fn mesh(g: &mut DebugGeometry, worn: &InPlay<'_>) {
    let mut edges = BTreeSet::new();
    for t in worn.prepared.sim.indices.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            edges.insert((a.min(b), a.max(b)));
        }
    }
    for (a, b) in edges {
        if let (Some(&p), Some(&q)) = (
            worn.positions.get(a as usize),
            worn.positions.get(b as usize),
        ) {
            g.line(p, q, MESH_COLOR);
        }
    }
}

/// Each tether, from its free vertex to its anchor, where they are now.
fn tethers(g: &mut DebugGeometry, worn: &InPlay<'_>) {
    for t in &worn.prepared.tethers {
        let (Some(&v), Some(&a)) = (
            worn.positions.get(t.vertex as usize),
            worn.positions.get(t.anchor as usize),
        ) else {
            continue;
        };
        g.line(v, a, TETHER_COLOR);
    }
}

/// The skinned pose's unit normals.
fn skinned_normals(worn: &InPlay<'_>) -> Vec<Vec3> {
    let positions: Vec<[f32; 3]> = worn.skinned.iter().map(|p| p.to_array()).collect();
    vertex_normals(&positions, &worn.prepared.sim.indices)
        .into_iter()
        .map(|n| Vec3::from_array(n).normalize_or(Vec3::Y))
        .collect()
}

/// A circle of each free vertex's max distance around its skinned place, across its normal.
fn spheres(g: &mut DebugGeometry, worn: &InPlay<'_>) {
    let normals = skinned_normals(worn);
    for (v, &d) in worn.prepared.maps.max_distance.iter().enumerate() {
        if !(d > 0.0 && d.is_finite()) {
            continue;
        }
        let (Some(&at), Some(&n)) = (worn.skinned.get(v), normals.get(v)) else {
            continue;
        };
        let u = n.any_orthonormal_vector();
        g.circle(at, u, n.cross(u), d, SEGMENTS, SPHERE_COLOR);
    }
}

/// Each free vertex's backstop sphere, `distance` + `radius` behind its skinned place along the
/// normal: a circle across the normal and one through it.
fn backstops(g: &mut DebugGeometry, worn: &InPlay<'_>) {
    let normals = skinned_normals(worn);
    let maps = &worn.prepared.maps;
    for (v, (&behind, &radius)) in maps
        .backstop_distance
        .iter()
        .zip(&maps.backstop_radius)
        .enumerate()
    {
        if maps.max_distance[v] <= 0.0 || radius <= 0.0 {
            continue;
        }
        let (Some(&at), Some(&n)) = (worn.skinned.get(v), normals.get(v)) else {
            continue;
        };
        let centre = at - n * (behind + radius);
        let u = n.any_orthonormal_vector();
        g.circle(centre, u, n.cross(u), radius, SEGMENTS, BACKSTOP_COLOR);
        g.circle(centre, n, u, radius, SEGMENTS, BACKSTOP_COLOR);
    }
}

/// Each body proxy: circles at its ends across its axis and four lines along its sides (three
/// circles for a sphere).
fn proxies(g: &mut DebugGeometry, posed: &[(Vec3, Vec3, f32, f32)]) {
    for &(a, b, ra, rb) in posed {
        let Some(axis) = (b - a).try_normalize() else {
            for (u, v) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                g.circle(a, u, v, ra, SEGMENTS, PROXY_COLOR);
            }
            continue;
        };
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        g.circle(a, u, v, ra, SEGMENTS, PROXY_COLOR);
        g.circle(b, u, v, rb, SEGMENTS, PROXY_COLOR);
        for side in [u, v, -u, -v] {
            g.line(a + side * ra, b + side * rb, PROXY_COLOR);
        }
    }
}

/// An sRGB channel in linear light.
fn linear(c: f32) -> f32 {
    match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    }
}
