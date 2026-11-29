//! Cards (M9 9.3a, ADR-0202): axis-aligned boxes in a mesh's space, each seeing the surfaces that
//! face along one of the six axes from its front face, so a ray's hit can read the surface cache
//! instead of shading the material. Triangles are grouped by their dominant axis, each group split
//! into depth layers (a torus's hole, a room's inside, get cards of their own), and the nearest
//! layers merged until the count fits.

use std::num::NonZeroU32;

use concordia_bvh::{Bvh, Ray, Triangle};
use concordia_core::math::Vec3;

use crate::PhotonError;

/// How cards are placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardSettings {
    /// Cards per mesh at most (6 or more: one per axis).
    pub max_cards: NonZeroU32,
    /// A gap between depth layers, as a share of the mesh's size, that starts a new card.
    pub layer_gap: f32,
}

impl Default for CardSettings {
    fn default() -> Self {
        Self {
            max_cards: NonZeroU32::new(32).unwrap_or(NonZeroU32::MIN),
            layer_gap: 0.05,
        }
    }
}

/// One of the six directions a card faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Facing {
    /// 0, 1 or 2: x, y or z.
    pub axis: usize,
    /// Facing the positive direction.
    pub positive: bool,
}

impl Facing {
    /// The unit vector it faces.
    pub fn normal(self) -> Vec3 {
        let mut v = Vec3::ZERO;
        v[self.axis] = if self.positive { 1.0 } else { -1.0 };
        v
    }

    /// The two axes across the card (its texture's u and v).
    pub fn tangents(self) -> [usize; 2] {
        match self.axis {
            0 => [1, 2],
            1 => [0, 2],
            _ => [0, 1],
        }
    }

    /// The direction `n` faces most.
    fn of(n: Vec3) -> Self {
        let a = n.abs();
        let axis = if a.x >= a.y && a.x >= a.z {
            0
        } else if a.y >= a.z {
            1
        } else {
            2
        };
        Self {
            axis,
            positive: n[axis] >= 0.0,
        }
    }
}

/// A card: a box in the mesh's space, seen from its face toward `facing`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Card {
    /// The direction its surfaces face.
    pub facing: Facing,
    /// The box's minimum corner.
    pub min: Vec3,
    /// The box's maximum corner.
    pub max: Vec3,
    /// The surface area it was placed for, in m².
    pub area: f32,
}

impl Card {
    /// The direction its surfaces face.
    pub fn normal(&self) -> Vec3 {
        self.facing.normal()
    }

    /// Texels across (u, v) at `texels_per_metre`, halved per `lod`, at least one each.
    pub fn resolution(&self, texels_per_metre: f32, lod: u32) -> [u32; 2] {
        self.facing.tangents().map(|t| {
            let full = ((self.max[t] - self.min[t]) * texels_per_metre)
                .round()
                .max(1.0) as u32;
            (full >> lod.min(31)).max(1)
        })
    }

    /// The LOD whose resolution matches `screen_pixels` across the card's longer side.
    pub fn lod_for(&self, screen_pixels: f32, texels_per_metre: f32) -> u32 {
        let full =
            self.resolution(texels_per_metre, 0)[0].max(self.resolution(texels_per_metre, 0)[1]);
        if screen_pixels.is_nan() || screen_pixels <= 0.0 {
            return 31;
        }
        (full as f32 / screen_pixels).log2().floor().max(0.0) as u32
    }

    /// Whether `p` lies inside the box (grown by `eps`).
    fn holds(&self, p: Vec3, eps: f32) -> bool {
        p.cmpge(self.min - Vec3::splat(eps)).all() && p.cmple(self.max + Vec3::splat(eps)).all()
    }
}

/// A group of triangles facing one way, spanning `depth` along it.
#[derive(Debug, Clone)]
struct Layer {
    facing: Facing,
    depth: (f32, f32),
    min: Vec3,
    max: Vec3,
    area: f32,
}

/// Cards for the mesh `triangles`, at most `settings.max_cards`, the same every time.
pub fn place_cards(
    triangles: &[Triangle],
    settings: &CardSettings,
) -> Result<Vec<Card>, PhotonError> {
    if settings.max_cards.get() < 6 {
        return Err(PhotonError::invalid(
            "max_cards",
            "fewer than one card per axis",
        ));
    }
    if !(settings.layer_gap.is_finite() && settings.layer_gap > 0.0) {
        return Err(PhotonError::invalid(
            "layer_gap",
            "must be a positive share",
        ));
    }
    if triangles.iter().any(|t| t.v.iter().any(|v| !v.is_finite())) {
        return Err(PhotonError::invalid("mesh", "a position is not finite"));
    }
    let faced: Vec<(Facing, &Triangle, f32)> = triangles
        .iter()
        .filter_map(|t| {
            let n = (t.v[1] - t.v[0]).cross(t.v[2] - t.v[0]);
            let area = n.length() * 0.5;
            (area > 1e-12).then(|| (Facing::of(n), t, area))
        })
        .collect();
    if faced.is_empty() {
        return Err(PhotonError::invalid("mesh", "no triangle has area"));
    }
    let (lo, hi) = bounds(triangles);
    let gap = settings.layer_gap * (hi - lo).max_element();
    let mut layers = layers(&faced, gap);
    while layers.len() > settings.max_cards.get() as usize {
        merge_closest(&mut layers);
    }
    let eps = 1e-4 * (hi - lo).max_element();
    Ok(layers
        .into_iter()
        .map(|l| Card {
            facing: l.facing,
            min: l.min - Vec3::splat(eps),
            max: l.max + Vec3::splat(eps),
            area: l.area,
        })
        .collect())
}

/// Each facing's triangles split into depth layers `gap` apart, facings in order.
fn layers(faced: &[(Facing, &Triangle, f32)], gap: f32) -> Vec<Layer> {
    let mut out = Vec::new();
    for axis in 0..3 {
        for positive in [true, false] {
            let facing = Facing { axis, positive };
            let mut group: Vec<(f32, f32, &Triangle, f32)> = faced
                .iter()
                .filter(|(f, _, _)| *f == facing)
                .map(|(_, t, a)| {
                    let d = t.v.map(|v| v[axis]);
                    (
                        d.iter().copied().fold(f32::INFINITY, f32::min),
                        d.iter().copied().fold(f32::NEG_INFINITY, f32::max),
                        *t,
                        *a,
                    )
                })
                .collect();
            group.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let mut current: Option<Layer> = None;
            for (dmin, dmax, t, area) in group {
                let (tlo, thi) = bounds(std::slice::from_ref(t));
                match &mut current {
                    Some(l) if dmin <= l.depth.1 + gap => {
                        l.depth.1 = l.depth.1.max(dmax);
                        (l.min, l.max) = (l.min.min(tlo), l.max.max(thi));
                        l.area += area;
                    }
                    _ => {
                        out.extend(current.take());
                        current = Some(Layer {
                            facing,
                            depth: (dmin, dmax),
                            min: tlo,
                            max: thi,
                            area,
                        });
                    }
                }
            }
            out.extend(current);
        }
    }
    out
}

/// Merges the two layers of one facing whose depths are nearest (the first such pair on ties).
fn merge_closest(layers: &mut Vec<Layer>) {
    let mut best: Option<(f32, usize)> = None;
    for i in 0..layers.len().saturating_sub(1) {
        let (a, b) = (&layers[i], &layers[i + 1]);
        if a.facing != b.facing {
            continue;
        }
        let gap = b.depth.0 - a.depth.1;
        if best.is_none_or(|(g, _)| gap < g) {
            best = Some((gap, i));
        }
    }
    let Some((_, i)) = best else {
        return;
    };
    let b = layers.remove(i + 1);
    let a = &mut layers[i];
    a.depth = (a.depth.0.min(b.depth.0), a.depth.1.max(b.depth.1));
    (a.min, a.max) = (a.min.min(b.min), a.max.max(b.max));
    a.area += b.area;
}

fn bounds(triangles: &[Triangle]) -> (Vec3, Vec3) {
    triangles.iter().flat_map(|t| t.v).fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(lo, hi), v| (lo.min(v), hi.max(v)),
    )
}

/// The share of the mesh's area some card sees: points `samples_per_m2` per square metre (at
/// least one per triangle), each seen by a card facing within 60° of its normal that holds it with
/// nothing between it and the card's face.
pub fn coverage(triangles: &[Triangle], cards: &[Card], samples_per_m2: f32) -> f32 {
    let bvh = Bvh::build(triangles);
    let (lo, hi) = bvh.bounds();
    let eps = 1e-3 * (hi - lo).max_element().max(1e-6);
    let (mut total, mut seen) = (0.0f64, 0.0f64);
    for t in triangles {
        let n = (t.v[1] - t.v[0]).cross(t.v[2] - t.v[0]);
        let area = n.length() * 0.5;
        if area <= 1e-12 {
            continue;
        }
        let n = n.normalize();
        let count = ((area * samples_per_m2).ceil() as u32).max(1);
        let weight = f64::from(area) / f64::from(count);
        for k in 0..count {
            let p = sample(t, k);
            total += weight;
            if cards.iter().any(|c| sees(c, &bvh, p, n, eps)) {
                seen += weight;
            }
        }
    }
    if total == 0.0 {
        return 0.0;
    }
    (seen / total) as f32
}

/// Whether card `c` sees point `p` (normal `n`): facing within 60°, inside the box, and nothing
/// between `p` and the box's front face.
fn sees(c: &Card, bvh: &Bvh, p: Vec3, n: Vec3, eps: f32) -> bool {
    let toward = c.normal();
    if toward.dot(n) < 0.5 || !c.holds(p, eps) {
        return false;
    }
    let axis = c.facing.axis;
    let front = if c.facing.positive {
        c.max[axis]
    } else {
        c.min[axis]
    };
    let reach = (front - p[axis]).abs();
    let ray = Ray {
        origin: p + toward * eps,
        dir: toward,
        t_min: 0.0,
        t_max: reach,
    };
    !bvh.occluded(&ray)
}

/// Point `k` spread over triangle `t` (Roberts's R2 low-discrepancy sequence, folded into it).
fn sample(t: &Triangle, k: u32) -> Vec3 {
    const A1: f32 = 0.754_877_7;
    const A2: f32 = 0.569_840_3;
    let (mut u, mut v) = (
        (0.5 + A1 * (k + 1) as f32).fract(),
        (0.5 + A2 * (k + 1) as f32).fract(),
    );
    if u + v > 1.0 {
        (u, v) = (1.0 - u, 1.0 - v);
    }
    t.v[0] + (t.v[1] - t.v[0]) * u + (t.v[2] - t.v[0]) * v
}
