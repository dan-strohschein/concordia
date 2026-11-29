//! Destruction's debug layers (M8 8.10c): the fracture preview pushed apart by its explode
//! factor, bonds coloured by strength, cluster levels, the strain heat map in play, and fields.
//!
//! The edit world's layers draw what `destruction.preview` loaded; in play, bonds and strain are
//! read from each `Fragment` and the session's breakables.

use std::sync::Arc;

use concordia_api::{DebugGeometry, DebugTriangle, Engine, WorldSel};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::{Transform, world_transform};
use concordia_terra::World;

use crate::methods::PlayLibrary;
use crate::prepared::Prepared;
use crate::{Breakable, Falloff, Field, FieldEffect, FieldShape, Fragment, Loaded};

/// The pieces, pushed apart by the preview's explode factor.
const PIECES: &str = "fracture_pieces";
/// Bonds between piece centres, coloured by strength.
const BONDS: &str = "fracture_bonds";
/// Each cluster level: spokes to its members and its bonds, coloured by level.
const CLUSTERS: &str = "fracture_clusters";
/// The strain heat map (play).
const STRAIN: &str = "destruction_strain";
/// Fields as gizmos.
const FIELDS: &str = "fields";

/// Every layer destruction draws.
pub(crate) const LAYERS: [&str; 5] = [PIECES, BONDS, CLUSTERS, STRAIN, FIELDS];

/// Segments per circle.
const SEGMENTS: usize = 32;
/// The light the preview's pieces are shaded by (towards it).
const LIGHT: Vec3 = Vec3::new(0.3, 0.8, 0.5);
/// The weights falloff rings are drawn at.
const RING_WEIGHTS: [f32; 3] = [0.75, 0.5, 0.25];
/// A plane field's drawn half size and its normal's length (m).
const PLANE_HALF: f32 = 1.0;
const NORMAL_LENGTH: f32 = 0.5;
/// Cluster level colours, lowest level first (cycling).
const LEVEL_COLORS: [[f32; 4]; 4] = [
    [0.95, 0.75, 0.2, 1.0],
    [0.3, 0.85, 0.95, 1.0],
    [0.85, 0.4, 0.95, 1.0],
    [0.95, 0.95, 0.95, 1.0],
];

/// A bond's colour for `ratio` of its damage to its strength: green, through yellow, to red.
pub fn strain_color(ratio: f32) -> [f32; 4] {
    let t = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let (green, yellow, red) = ([0.1, 0.85, 0.2], [1.0, 0.85, 0.1], [1.0, 0.1, 0.1]);
    let c = match t <= 0.5 {
        true => mix(green, yellow, t * 2.0),
        false => mix(yellow, red, (t - 0.5) * 2.0),
    };
    [c[0], c[1], c[2], 1.0]
}

/// A bond's colour for its strength relative to the recipe's strongest (0 to 1): blue to red.
pub fn strength_color(relative: f32) -> [f32; 4] {
    let t = if relative.is_finite() {
        relative.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let c = mix([0.2, 0.45, 1.0], [1.0, 0.25, 0.15], t);
    [c[0], c[1], c[2], 1.0]
}

/// The geometry of `layer` in `world`, if it draws anything.
pub(crate) fn geometry(engine: &Engine, world: WorldSel, layer: &str) -> Option<DebugGeometry> {
    let mut g = DebugGeometry::default();
    match (layer, world) {
        (PIECES, WorldSel::edit) => for_each_preview(engine, |b| pieces(&mut g, b)),
        (BONDS, WorldSel::edit) => for_each_preview(engine, |b| preview_bonds(&mut g, b)),
        (CLUSTERS, WorldSel::edit) => for_each_preview(engine, |b| clusters(&mut g, b)),
        (BONDS, WorldSel::play) => for_each_fragment(engine, |f| fragment_bonds(&mut g, f, false)),
        (STRAIN, WorldSel::play) => for_each_fragment(engine, |f| fragment_bonds(&mut g, f, true)),
        (FIELDS, _) => fields(&mut g, engine.world(world).ok()?),
        _ => return None,
    }
    (!(g.lines.is_empty() && g.triangles.is_empty())).then_some(g)
}

/// A previewed breakable: its pieces' lookups, world matrix and each piece's explode offset.
struct Previewed {
    prepared: Prepared,
    at: Mat4,
    offsets: Vec<Vec3>,
    explode: f32,
    whole: Vec3,
}

impl Previewed {
    /// Piece `p`'s centre, pushed apart, in the world.
    fn centre(&self, p: u32) -> Vec3 {
        self.at
            .transform_point3(self.prepared.centre(p) + self.offsets[p as usize])
    }

    /// A mesh-space point `c` (a cluster's centre) pushed apart like a piece, in the world.
    fn pushed(&self, c: Vec3) -> Vec3 {
        self.at
            .transform_point3(c + (c - self.whole) * self.explode)
    }
}

/// Calls `draw` for each edit-world breakable the preview loaded, in entity order.
fn for_each_preview(engine: &Engine, mut draw: impl FnMut(&Previewed)) {
    let Some(preview) = engine
        .state::<crate::module::EngineState>()
        .map(|s| &s.preview)
    else {
        return;
    };
    let Ok(world) = engine.world(WorldSel::edit) else {
        return;
    };
    for id in world.entity_ids_sorted() {
        let Some(b) = world.get::<Breakable>(id) else {
            continue;
        };
        let (Some(loaded), Some(at)) = (preview.recipes.get(&b.recipe), world_transform(world, id))
        else {
            continue;
        };
        draw(&previewed(loaded, at, preview.explode));
    }
}

fn previewed(loaded: &Arc<Loaded>, at: Mat4, explode: f32) -> Previewed {
    let prepared = Prepared::new(loaded.clone());
    let all: Vec<u32> = (0..loaded.fracture.pieces.len() as u32).collect();
    let (_, whole) = prepared.mass_and_centre(&all);
    let offsets = all
        .iter()
        .map(|&p| (prepared.centre(p) - whole) * explode)
        .collect();
    Previewed {
        prepared,
        at,
        offsets,
        explode,
        whole,
    }
}

/// Each piece's triangles, moved by its offset, in its own colour shaded towards `LIGHT`.
fn pieces(g: &mut DebugGeometry, b: &Previewed) {
    let light = LIGHT.normalize();
    for (i, piece) in b.prepared.loaded.fracture.pieces.iter().enumerate() {
        let base = piece_color(i);
        let corner = |k: u32| {
            b.at.transform_point3(Vec3::from_array(piece.positions[k as usize]) + b.offsets[i])
        };
        for t in &piece.triangles {
            let points = t.map(corner);
            let normal = (points[1] - points[0])
                .cross(points[2] - points[0])
                .normalize_or_zero();
            let shade = 0.45 + 0.55 * normal.dot(light).max(0.0);
            let color = [base[0] * shade, base[1] * shade, base[2] * shade, 1.0];
            g.triangles.push(DebugTriangle { points, color });
        }
    }
}

/// A piece's colour: hues a golden angle apart.
fn piece_color(i: usize) -> [f32; 3] {
    let hue = (i as f32 * 0.618_034).fract();
    hsv(hue, 0.55, 0.95)
}

/// Each bond between pushed-apart piece centres, coloured by strength.
fn preview_bonds(g: &mut DebugGeometry, b: &Previewed) {
    let edges = &b.prepared.loaded.structure.edges;
    let strongest = edges.iter().map(|e| e.strength).fold(0.0, f64::max);
    for (k, &(pa, pb)) in b.prepared.bond_pieces.iter().enumerate() {
        let relative = relative(edges[k].strength, strongest);
        g.line(b.centre(pa), b.centre(pb), strength_color(relative));
    }
}

/// `strength` over `strongest` (0 when there is none).
fn relative(strength: f64, strongest: f64) -> f32 {
    match strongest > 0.0 {
        true => (strength / strongest) as f32,
        false => 0.0,
    }
}

/// Each level's spokes (cluster centre to its members' centres) and bonds (between its
/// clusters' centres), in the level's colour.
fn clusters(g: &mut DebugGeometry, b: &Previewed) {
    let levels = &b.prepared.loaded.structure.levels;
    let centre = |c: [f64; 3]| b.pushed(Vec3::from_array(c.map(|x| x as f32)));
    for (l, level) in levels.iter().enumerate() {
        let color = LEVEL_COLORS[l % LEVEL_COLORS.len()];
        for cluster in &level.clusters {
            let at = centre(cluster.centre);
            for &m in &cluster.members {
                let member = match l {
                    0 => b.centre(m),
                    _ => centre(levels[l - 1].clusters[m as usize].centre),
                };
                g.line(at, member, color);
            }
        }
        for e in &level.edges {
            let (a, z) = (&level.clusters[e.a as usize], &level.clusters[e.b as usize]);
            g.line(centre(a.centre), centre(z.centre), color);
        }
    }
}

/// A fragment in play: its state, world matrix and its breakable's lookups.
struct InPlay<'a> {
    fragment: &'a Fragment,
    at: Mat4,
    prepared: Prepared,
}

/// Calls `draw` for each play-world fragment whose breakable loaded, in entity order.
fn for_each_fragment(engine: &Engine, mut draw: impl FnMut(&InPlay<'_>)) {
    let (Some(library), Ok(world)) = (
        engine.play_state::<PlayLibrary>(),
        engine.world(WorldSel::play),
    ) else {
        return;
    };
    for id in world.entity_ids_sorted() {
        if let Some(f) = in_play(world, library, id) {
            draw(&f);
        }
    }
}

fn in_play<'a>(world: &'a World, library: &PlayLibrary, id: EntityId) -> Option<InPlay<'a>> {
    let fragment = world.get::<Fragment>(id)?;
    let loaded = library.0.load(&fragment.recipe).ok()?;
    Some(InPlay {
        fragment,
        at: world_transform(world, id)?,
        prepared: Prepared::new(loaded),
    })
}

/// A fragment's unbroken bonds between its piece centres: by damage over strength (`strain`),
/// else by strength.
fn fragment_bonds(g: &mut DebugGeometry, f: &InPlay<'_>, strain: bool) {
    let edges = &f.prepared.loaded.structure.edges;
    let strongest = edges.iter().map(|e| e.strength).fold(0.0, f64::max);
    for k in f.prepared.internal_bonds(&f.fragment.pieces) {
        if f.fragment.broken.binary_search(&(k as u32)).is_ok() {
            continue;
        }
        let (pa, pb) = f.prepared.bond_pieces[k];
        let damage = f64::from(f.fragment.damage.get(k).copied().unwrap_or(0.0));
        let color = match strain {
            true => strain_color(relative(damage, edges[k].strength)),
            false => strength_color(relative(edges[k].strength, strongest)),
        };
        let centre = |p: u32| f.at.transform_point3(f.prepared.centre(p));
        g.line(centre(pa), centre(pb), color);
    }
}

/// Every field in `world`, in entity order: its shape and its falloff rings.
fn fields(g: &mut DebugGeometry, world: &World) {
    for id in world.entity_ids_sorted() {
        let (Some(field), Some(at)) = (world.get::<Field>(id), world.get::<Transform>(id)) else {
            continue;
        };
        let color = effect_color(field.effect);
        shape(g, field, at, color);
        rings(g, field, at, color);
    }
}

/// A field's shape: three great circles, a box's edges, a square in a plane and its normal, or
/// an axis cross for everywhere.
fn shape(g: &mut DebugGeometry, field: &Field, at: &Transform, color: [f32; 4]) {
    let (c, axes) = frame(at);
    match &field.shape {
        FieldShape::Sphere { radius } => {
            for (u, v) in [(0, 1), (1, 2), (2, 0)] {
                g.circle(c, axes[u], axes[v], *radius, SEGMENTS, color);
            }
        }
        FieldShape::Box { half_extents } => box_edges(g, c, axes, *half_extents, color),
        FieldShape::Plane { normal } => plane(g, c, at.rotation * *normal, color),
        FieldShape::Everywhere => {
            for a in axes {
                g.line(c - a * NORMAL_LENGTH, c + a * NORMAL_LENGTH, color);
            }
        }
    }
}

/// A field's centre and its rotated unit axes.
fn frame(at: &Transform) -> (Vec3, [Vec3; 3]) {
    let r = at.rotation;
    (at.translation, [r * Vec3::X, r * Vec3::Y, r * Vec3::Z])
}

/// A box's twelve edges.
fn box_edges(g: &mut DebugGeometry, c: Vec3, axes: [Vec3; 3], half: Vec3, color: [f32; 4]) {
    let corner = |k: usize| {
        let s = |bit: usize| if k >> bit & 1 == 1 { 1.0 } else { -1.0 };
        c + axes[0] * (half.x * s(0)) + axes[1] * (half.y * s(1)) + axes[2] * (half.z * s(2))
    };
    for k in 0..8 {
        for bit in 0..3 {
            if k >> bit & 1 == 0 {
                g.line(corner(k), corner(k | 1 << bit), color);
            }
        }
    }
}

/// A square of the plane through `c` facing `normal`, and the normal.
fn plane(g: &mut DebugGeometry, c: Vec3, normal: Vec3, color: [f32; 4]) {
    let n = normal.normalize_or_zero();
    if n == Vec3::ZERO {
        return;
    }
    let u = n.any_orthonormal_vector();
    let v = n.cross(u);
    let corner = |a: f32, b: f32| c + (u * a + v * b) * PLANE_HALF;
    let square = [
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ];
    for k in 0..4 {
        g.line(square[k], square[(k + 1) % 4], color);
    }
    g.line(c, c + n * NORMAL_LENGTH, color);
}

/// Horizontal rings (in the field's x–z plane) where its weight falls to each of `RING_WEIGHTS`,
/// within its reach.
fn rings(g: &mut DebugGeometry, field: &Field, at: &Transform, color: [f32; 4]) {
    let reach = match &field.shape {
        FieldShape::Sphere { radius } => Some(*radius),
        FieldShape::Box { half_extents } => Some(half_extents.length()),
        _ => None,
    };
    let (c, axes) = frame(at);
    let faded = [color[0], color[1], color[2], 0.6];
    for w in RING_WEIGHTS {
        let d = match (field.falloff, reach) {
            (Falloff::Linear, Some(r)) => r * (1.0 - w),
            (Falloff::InverseSquare, _) => (1.0 / w - 1.0).sqrt(),
            _ => continue,
        };
        if reach.is_none_or(|r| d < r) {
            g.circle(c, axes[0], axes[2], d, SEGMENTS, faded);
        }
    }
}

/// Each effect's colour.
fn effect_color(effect: FieldEffect) -> [f32; 4] {
    let c = match effect {
        FieldEffect::Strain => [1.0, 0.55, 0.1],
        FieldEffect::Crumble => [0.9, 0.2, 0.2],
        FieldEffect::Anchor => [0.3, 0.5, 1.0],
        FieldEffect::Kill => [0.6, 0.6, 0.6],
        FieldEffect::Force => [0.2, 0.9, 0.5],
        FieldEffect::Impulse => [0.95, 0.9, 0.2],
        FieldEffect::Sleep => [0.6, 0.4, 0.95],
        FieldEffect::Disable => [0.9, 0.4, 0.75],
    };
    [c[0], c[1], c[2], 1.0]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// Linear RGB of a hue (0 to 1), saturation and value.
fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let k = |n: f32| (n + h * 6.0) % 6.0;
    let f = |n: f32| v - v * s * k(n).min(4.0 - k(n)).clamp(0.0, 1.0);
    [f(5.0), f(3.0), f(1.0)]
}
