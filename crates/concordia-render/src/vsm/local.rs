//! Virtual shadow maps for spot and point lights (M4 4.7c): one map per spot light, six cube faces
//! per point light, each 8192² texels in 64² pages with mips down to one page, laid out in the
//! page table after the sun's levels, coarse mips first.
//!
//! References: Lefohn, Sengupta, Owens, "Resolution-Matched Shadow Maps" (ACM TOG 2007);
//! Fernando et al., "Adaptive Shadow Maps" (SIGGRAPH 2001); Epic's public "Virtual Shadow Maps"
//! documentation (local lights as cube faces with mips), ideas only.

use concordia_core::math::camera::rh::{proj::directx, view::look_to_mat4};
use concordia_core::math::{Mat4, Vec3, Vec4};

use super::bin::ViewRun;
use crate::cull::Frustum;

/// Texels per map side at mip 0.
pub const LOCAL_TEXELS: u32 = 8192;
/// Pages per map side at mip 0.
pub const LOCAL_PAGES: u32 = LOCAL_TEXELS / super::PAGE_TEXELS;
/// Mips per map (64² pages down to 1).
pub const LOCAL_MIPS: u32 = 7;
/// Table entries per map (64² + 32² + … + 1²).
pub const MAP_ENTRIES: u32 = 5461;
/// Maps per light slot (a point light's six faces; a spot uses the first).
pub const FACES: u32 = 6;
/// Widest spot cone (full angle, radians) drawn as one map; wider cones use six faces.
pub const MAX_SPOT_FOV: f32 = 120.0 * std::f32::consts::PI / 180.0;
/// Texels of guard band past a cube face's edge at mip 0.
pub const GUARD_TEXELS: f32 = 2.0;

/// Pages per side of `mip`.
pub fn mip_side(mip: u32) -> u32 {
    debug_assert!(mip < LOCAL_MIPS, "mip {mip}");
    LOCAL_PAGES >> mip
}

/// Where `mip` starts within a map (coarsest first).
pub fn mip_offset(mip: u32) -> u32 {
    (mip + 1..LOCAL_MIPS)
        .map(|m| mip_side(m) * mip_side(m))
        .sum()
}

/// The table entry of page `page` (x, y) of `mip` of map `map`, the maps starting at entry `base`.
pub fn map_entry(base: u32, map: u32, mip: u32, page: [u32; 2]) -> u32 {
    debug_assert!(
        page[0] < mip_side(mip) && page[1] < mip_side(mip),
        "page {page:?}"
    );
    base + map * MAP_ENTRIES + mip_offset(mip) + page[1] * mip_side(mip) + page[0]
}

/// One local map: world → its reverse-Z clip space, and its full field of view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalMap {
    /// World → clip (reverse-Z: the near plane at depth 1).
    pub view_proj: Mat4,
    /// Full field of view (radians), square.
    pub fov: f32,
}

/// A map at `position` looking along `dir` with full field of view `fov` from `near` to `range`.
fn map(position: Vec3, dir: Vec3, fov: f32, near: f32, range: f32) -> LocalMap {
    let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let view = look_to_mat4(position, dir, up);
    // Reverse-Z: the far plane at depth 0, the near plane at depth 1.
    let proj = directx::perspective(fov, 1.0, range.max(near * 2.0), near);
    LocalMap {
        view_proj: proj * view,
        fov,
    }
}

/// A spot light's map (full field of view twice the outer angle), or `None` when the cone is wider
/// than [`MAX_SPOT_FOV`] (the light then takes six cube faces).
pub fn spot_map(position: Vec3, dir: Vec3, outer: f32, near: f32, range: f32) -> Option<LocalMap> {
    let fov = 2.0 * outer;
    (fov <= MAX_SPOT_FOV).then(|| map(position, dir.normalize_or(Vec3::NEG_Z), fov, near, range))
}

/// The cube face axes, in face order (+X, −X, +Y, −Y, +Z, −Z).
pub const FACE_AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

/// A point light's six faces: 90° plus a guard band of [`GUARD_TEXELS`] at mip 0 on each side.
pub fn cube_faces(position: Vec3, near: f32, range: f32) -> [LocalMap; 6] {
    let half = (1.0 + 2.0 * GUARD_TEXELS / LOCAL_TEXELS as f32).atan();
    FACE_AXES.map(|axis| map(position, axis, 2.0 * half, near, range))
}

/// The cube face whose axis is `dir`'s major axis.
pub fn cube_face_of(dir: Vec3) -> u32 {
    let a = dir.abs();
    match (a.x >= a.y && a.x >= a.z, a.y >= a.z) {
        (true, _) => u32::from(dir.x < 0.0),
        (false, true) => 2 + u32::from(dir.y < 0.0),
        (false, false) => 4 + u32::from(dir.z < 0.0),
    }
}

/// The finest mip whose texel is at least `footprint · 2^bias` wide at `distance` from the light,
/// for a map of full field of view `fov`, clamped to the mips.
pub fn local_mip(footprint: f32, distance: f32, fov: f32, bias: f32) -> u32 {
    let texel0 = 2.0 * distance * (fov / 2.0).tan() / LOCAL_TEXELS as f32;
    let mip = ((footprint / texel0.max(1e-12)).log2() + bias).ceil();
    match mip.is_finite() {
        true => (mip.max(0.0) as u32).min(LOCAL_MIPS - 1),
        false if mip > 0.0 => LOCAL_MIPS - 1,
        false => 0,
    }
}

/// A selected light as its slot holds it (M4 4.7c).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotLight {
    /// World position.
    pub position: Vec3,
    /// Travel direction (spots).
    pub direction: Vec3,
    /// Range (the maps' far plane).
    pub range: f32,
    /// A spot's outer half-angle (`None`: a point light).
    pub spot: Option<f32>,
    /// Its shadow settings.
    pub settings: concordia_render_types::LocalShadowSettings,
    /// The emitting sphere's radius (4.7d; 0: a point).
    pub source_radius: f32,
}

impl SlotLight {
    /// Its maps: one for a spot that fits [`MAX_SPOT_FOV`], else six cube faces.
    pub fn maps(&self) -> Vec<LocalMap> {
        let near = self.settings.near();
        match self
            .spot
            .and_then(|outer| spot_map(self.position, self.direction, outer, near, self.range))
        {
            Some(m) => vec![m],
            None => cube_faces(self.position, near, self.range).to_vec(),
        }
    }
}

/// The locals buffer (`VsmLocal` in `vsm.slang`): a header row (slots, first local depth view,
/// first local table entry, 0), then four rows per slot (position and range; direction and the
/// cosine of the outer angle; kind, first map, field of view bits, PCF radius; depth and normal
/// bias, source radius, the maps' near plane, negative when it has a transmittance layer (`layers`,
/// M10 10.3; missing: none)).
/// Empty slots have kind 0.
pub fn local_rows(
    slots: &[Option<SlotLight>],
    view_base: u32,
    entry_base: u32,
    layers: &[bool],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 * (1 + 4 * slots.len()));
    let mut row = |w: [u32; 4]| w.iter().for_each(|x| out.extend(x.to_le_bytes()));
    row([slots.len() as u32, view_base, entry_base, 0]);
    for (s, slot) in slots.iter().enumerate() {
        let Some(l) = slot else {
            (0..4).for_each(|_| row([0; 4]));
            continue;
        };
        let maps = l.maps();
        let (kind, cos) = match (l.spot, maps.len()) {
            (Some(outer), 1) => (1, outer.cos()),
            _ => (2, -1.0f32),
        };
        let f = |v: f32| v.to_bits();
        row([
            f(l.position.x),
            f(l.position.y),
            f(l.position.z),
            f(l.range),
        ]);
        row([f(l.direction.x), f(l.direction.y), f(l.direction.z), f(cos)]);
        row([
            kind,
            s as u32 * FACES,
            f(maps[0].fov),
            l.settings.pcf.radius(),
        ]);
        row([
            f(l.settings.depth_bias),
            f(l.settings.normal_bias),
            f(l.source_radius.max(0.0)),
            f(match layers.get(s).copied().unwrap_or(false) {
                true => -l.settings.near(),
                false => l.settings.near(),
            }),
        ]);
    }
    out
}

/// Every slot's map views, slot by slot, six per slot (unused ones the identity).
pub fn local_views(slots: &[Option<SlotLight>]) -> Vec<Mat4> {
    let mut out = Vec::with_capacity(slots.len() * FACES as usize);
    for slot in slots {
        let maps = slot.as_ref().map(SlotLight::maps).unwrap_or_default();
        (0..FACES as usize)
            .for_each(|f| out.push(maps.get(f).map_or(Mat4::IDENTITY, |m| m.view_proj)));
    }
    out
}

/// One frame's local slots: each slot's light (or none) and the slots whose pages must go
/// (their light changed, left or arrived).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LocalFrame {
    pub(crate) slots: Vec<Option<SlotLight>>,
    /// Each slot's light's entity.
    pub(crate) entities: Vec<Option<concordia_core::id::EntityId>>,
    /// Slot indices to release at the frame's start.
    pub(crate) released: Vec<u32>,
    /// Shadowed lights beyond the slots (shaded unshadowed).
    pub(crate) dropped: usize,
}

/// The selected local lights across frames: the selection (its slot count follows the shadowed
/// lights present, rounded up to a power of two and capped) and each slot's light last frame.
#[derive(Debug, Default)]
pub(crate) struct LocalSlots {
    selection: Option<crate::shadow_select::LocalSelection<concordia_core::id::EntityId>>,
    last: Vec<Option<SlotLight>>,
}

impl LocalSlots {
    /// Selects from `candidates` (entity, light, importance) into at most `max` slots.
    pub(crate) fn update(
        &mut self,
        max: u8,
        candidates: &[(concordia_core::id::EntityId, SlotLight, f32)],
    ) -> LocalFrame {
        let want = match candidates.len() {
            0 => 0,
            n => n.next_power_of_two().min(usize::from(max)),
        };
        if self.last.len() != want {
            self.selection = (want > 0).then(|| crate::shadow_select::LocalSelection::new(want));
            self.last = vec![None; want];
        }
        let Some(selection) = &mut self.selection else {
            return LocalFrame {
                slots: Vec::new(),
                entities: Vec::new(),
                released: Vec::new(),
                dropped: candidates.len(),
            };
        };
        let ranked: Vec<_> = candidates.iter().map(|(e, _, i)| (*e, *i)).collect();
        let picked = selection.select(&ranked);
        let slots: Vec<Option<SlotLight>> = (0..want)
            .map(|k| {
                let e = selection.key(k)?;
                candidates
                    .iter()
                    .find(|(c, _, _)| c == e)
                    .map(|(_, l, _)| *l)
            })
            .collect();
        let entities = (0..want).map(|k| selection.key(k).copied()).collect();
        let released = (0..want as u32)
            .filter(|&k| self.last[k as usize] != slots[k as usize])
            .collect();
        self.last.clone_from(&slots);
        LocalFrame {
            slots,
            entities,
            released,
            dropped: picked.dropped,
        }
    }
}

/// The slots' lights and what each of their maps sees, worked out once a frame for finding the
/// local views casters may draw into.
pub(crate) struct LocalReach(Vec<MapReach>);

/// One local map's light and volume.
struct MapReach {
    light: Vec3,
    range: f32,
    frustum: Frustum,
    /// Its mip 0's view.
    view: u32,
}

impl LocalReach {
    /// The maps of `slots`, whose views follow the sun's `levels`.
    pub(crate) fn new(slots: &[Option<SlotLight>], levels: u32) -> Self {
        let lights = slots.iter().enumerate();
        let maps = lights.filter_map(|(k, slot)| slot.map(|l| (k as u32 * FACES, l)));
        let reach = maps.flat_map(|(first, l)| {
            let faces = l.maps().into_iter().enumerate();
            faces.map(move |(face, map)| MapReach {
                light: l.position,
                range: l.range,
                frustum: Frustum::new(map.view_proj),
                view: levels + (first + face as u32) * LOCAL_MIPS,
            })
        });
        Self(reach.collect())
    }

    /// Gives `each` the local views (`levels + map * LOCAL_MIPS + mip`) a caster with world sphere
    /// `sphere` (centre, radius) may draw into: a run of every mip for each map that may see it, of
    /// a light whose range it reaches.
    pub(crate) fn views(&self, sphere: Vec4, each: &mut dyn FnMut(ViewRun)) {
        let (center, radius) = (sphere.truncate(), sphere.w);
        for map in &self.0 {
            let reached = map.light.distance_squared(center) <= (map.range + radius).powi(2);
            // Not the near plane: a caster round the light lies on both sides of it.
            if reached && map.frustum.sees_sphere(center, radius, false) {
                each(ViewRun {
                    first: map.view as u16,
                    count: LOCAL_MIPS as u16,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(position: Vec3, spot: Option<f32>) -> SlotLight {
        SlotLight {
            position,
            direction: Vec3::NEG_Y,
            range: 10.0,
            spot,
            settings: Default::default(),
            source_radius: 0.0,
        }
    }

    fn views(reach: &LocalReach, center: Vec3, radius: f32) -> Vec<u32> {
        let mut out = Vec::new();
        reach.views(center.extend(radius), &mut |run| {
            out.extend((0..run.count).map(|k| u32::from(run.first + k)));
        });
        out
    }

    /// Every map a caster's sphere has a point in is given, with all its mips (M7).
    #[test]
    fn casters_get_every_map_they_reach() {
        let at = Vec3::new(3.0, 2.0, -5.0);
        let slots = [None, Some(lamp(at, None))];
        let reach = LocalReach::new(&slots, 4);
        let (mut given, mut casters) = (0, 0);
        let points = concordia_assets::shapes::sphere(1.0, 24, 12).positions;
        for direction in &points {
            for (distance, radius) in [(0.5, 0.2), (4.0, 1.0), (9.5, 0.3)] {
                let center = at + Vec3::from(*direction) * distance;
                let found = views(&reach, center, radius);
                for p in &points {
                    let to = center + Vec3::from(*p) * radius - at;
                    let map = FACES + cube_face_of(to);
                    let view = 4 + map * LOCAL_MIPS;
                    assert!(
                        to.length() > 10.0 || (view..view + LOCAL_MIPS).all(|v| found.contains(&v)),
                        "caster {center} of radius {radius} misses map {map}: {found:?}"
                    );
                }
                given += found.len() as u32 / LOCAL_MIPS;
                casters += 1;
            }
        }
        assert!(given < casters * 2, "{given} maps for {casters} casters");
    }

    #[test]
    fn casters_get_no_map_out_of_reach() {
        let slots = [
            Some(lamp(Vec3::ZERO, None)),
            Some(lamp(Vec3::ZERO, Some(0.5))),
        ];
        let reach = LocalReach::new(&slots, 0);
        // Round the lights: every face, and the spot's map.
        assert_eq!(views(&reach, Vec3::ZERO, 1.0).len() as u32, 7 * LOCAL_MIPS);
        // Above: the upward face, not the spot pointing down; below: both.
        let map = |m: u32| (m * LOCAL_MIPS..(m + 1) * LOCAL_MIPS).collect::<Vec<_>>();
        assert_eq!(views(&reach, Vec3::Y * 5.0, 0.5), map(2));
        assert_eq!(
            views(&reach, Vec3::NEG_Y * 5.0, 0.5),
            [map(3), map(6)].concat()
        );
        assert!(views(&reach, Vec3::Y * 11.0, 0.5).is_empty());
    }
}
