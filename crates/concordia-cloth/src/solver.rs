//! The CPU reference solver (M8 8.8a, ADR-0182): XPBD with small steps. Each substep integrates
//! gravity and damping, then projects every constraint once, in a fixed order (Gauss–Seidel):
//! stretch, bending, tethers, backstop, max distance. Each group runs colour by colour (8.8b), the
//! order the GPU solver dispatches in, so both do the same arithmetic. The same inputs give the
//! same bits. A garment's painted maps (8.16) loosen links, damp vertices at their own rates and
//! hold vertices off a backstop sphere behind the skin.

use std::collections::BTreeMap;

use concordia_assets::MeshData;
use concordia_core::math::Vec3;

use crate::collide::{TINY, collide};
use crate::colour::{Batch, Coloured, ConstraintKind};
use crate::self_collision::self_collide;
use crate::{
    ClothError, Primitive, Surroundings, Tether, TetherMode, VertexMaps, project_max_distance,
    tethers,
};

/// How a cloth is solved (a garment's `solver`).
#[derive(
    Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
)]
#[serde(default, deny_unknown_fields)]
pub struct SolverSettings {
    /// Substeps per tick, one constraint iteration each (at least 1).
    pub substeps: u32,
    /// Gravity (m/s²).
    pub gravity: Vec3,
    /// Stretch compliance (m/N; 0: inextensible).
    pub stretch_compliance: f32,
    /// Bending compliance (none: no bending constraints).
    pub bend_compliance: Option<f32>,
    /// The compliance a link at stiffness ½ adds; at stiffness s it adds this × (1 − s) / s
    /// (m/N, 0 or more; 8.16).
    pub loose_compliance: f32,
    /// Velocity damping per second (0 or more).
    pub damping: f32,
    /// The fastest a vertex may move (m/s, more than 0).
    pub max_speed: f32,
    /// How far cloth keeps from colliders (m, 0 or more; 8.9).
    pub thickness: f32,
    /// Friction against colliders (0 or more; 8.9).
    pub friction: f32,
    /// How far apart cloth keeps its own layers (m, more than 0; none: no self-collision; opt-in,
    /// CPU only for now; 8.9).
    pub self_collision: Option<f32>,
    /// A skin moving further than this in one step is a teleport: the cloth snaps to the skinned
    /// pose, still (m, more than 0; 8.9).
    pub teleport_distance: f32,
    /// Beyond this distance from the viewer the cloth is skinned, not solved (m, more than 0;
    /// none: always solved; 8.9).
    pub lod_distance: Option<f32>,
}

impl Default for SolverSettings {
    fn default() -> Self {
        Self {
            substeps: 8,
            gravity: Vec3::new(0.0, -9.81, 0.0),
            stretch_compliance: 0.0,
            bend_compliance: Some(1e-3),
            loose_compliance: 1e-3,
            damping: 0.1,
            max_speed: 50.0,
            thickness: 0.01,
            friction: 0.3,
            self_collision: None,
            teleport_distance: 1.0,
            lod_distance: None,
        }
    }
}

impl SolverSettings {
    /// Checks every setting.
    pub fn validate(&self) -> Result<(), ClothError> {
        let bad = |what: &str| Err(ClothError::Invalid(format!("solver: {what}")));
        let non_negative = |v: f32| v.is_finite() && v >= 0.0;
        if self.substeps == 0 {
            return bad("substeps must be at least 1");
        }
        if !self.gravity.is_finite() {
            return bad("gravity must be finite");
        }
        if !non_negative(self.stretch_compliance) || !self.bend_compliance.is_none_or(non_negative)
        {
            return bad("compliances must be 0 or more");
        }
        if !non_negative(self.loose_compliance) {
            return bad("loose_compliance must be 0 or more");
        }
        if !non_negative(self.damping) {
            return bad("damping must be 0 or more");
        }
        if !(self.max_speed.is_finite() && self.max_speed > 0.0) {
            return bad("max_speed must be more than 0");
        }
        if !non_negative(self.thickness) || !non_negative(self.friction) {
            return bad("thickness and friction must be 0 or more");
        }
        let positive = |v: f32| v.is_finite() && v > 0.0;
        if !self.self_collision.is_none_or(positive) {
            return bad("self_collision must be more than 0");
        }
        if !positive(self.teleport_distance) {
            return bad("teleport_distance must be more than 0");
        }
        if !self.lod_distance.is_none_or(positive) {
            return bad("lod_distance must be more than 0");
        }
        Ok(())
    }
}

/// A cloth's moving state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClothState {
    /// Positions.
    pub positions: Vec<Vec3>,
    /// Velocities.
    pub velocities: Vec<Vec3>,
    /// The skinned pose at the end of the last step (substeps interpolate from it).
    pub skinned: Vec<Vec3>,
}

/// A distance constraint between two vertices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Link {
    pub(crate) a: u32,
    pub(crate) b: u32,
    pub(crate) rest: f32,
    /// (1 − s) / s for the link's stiffness s, the lower of its vertices' (0 at full stiffness;
    /// below 0: skipped, at stiffness 0).
    pub(crate) looseness: f32,
}

impl Link {
    /// Its compliance over h², given the solver's `compliance` and `loose` compliance, each
    /// already over h² (none: the link is skipped).
    pub(crate) fn compliance(&self, compliance: f32, loose: f32) -> Option<f32> {
        (self.looseness >= 0.0).then_some(compliance + loose * self.looseness)
    }
}

/// [`Link::looseness`] for stiffness `s` (0 to 1).
fn looseness(s: f32) -> f32 {
    debug_assert!((0.0..=1.0).contains(&s));
    if s > 0.0 { (1.0 - s) / s } else { -1.0 }
}

/// What a garment paints beyond max distance and mass (8.16); a plain sheet has none of it.
#[derive(Debug, Clone, PartialEq, Default)]
struct Painted {
    /// Per vertex, 0 to 1 (none: every link at full stiffness).
    stiffness: Option<Vec<f32>>,
    /// Per vertex, per second (none: the solver's own rate).
    damping: Option<Vec<f32>>,
    /// Per vertex `[distance behind, radius]` (empty: no backstop).
    backstop: Vec<[f32; 2]>,
}

/// A cloth's constraints, ready to solve.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cloth {
    rest: Vec<Vec3>,
    faces: Vec<[u32; 3]>,
    inv_masses: Vec<f32>,
    max_distance: Vec<f32>,
    /// Per-vertex damping rates (none: the solver's own).
    damping: Option<Vec<f32>>,
    /// Per-vertex `[distance behind, radius]` of the backstop (empty: none).
    backstop: Vec<[f32; 2]>,
    stretch: Coloured<Link>,
    bend: Coloured<Link>,
    tethers: Coloured<Tether>,
}

impl Cloth {
    /// A sheet: vertices with inverse mass 0 follow the skinned pose; the rest are free.
    pub fn from_sheet(
        positions: &[Vec3],
        faces: &[[u32; 3]],
        inv_masses: &[f32],
        settings: &SolverSettings,
        tethers: Option<TetherMode>,
    ) -> Result<Self, ClothError> {
        if inv_masses.len() != positions.len() {
            return Err(ClothError::Invalid(format!(
                "{} inverse masses for {} vertices",
                inv_masses.len(),
                positions.len()
            )));
        }
        if inv_masses.iter().any(|w| !(w.is_finite() && *w >= 0.0)) {
            return Err(ClothError::Invalid(
                "inverse masses must be 0 or more".into(),
            ));
        }
        let max_distance = inv_masses
            .iter()
            .map(|&w| if w == 0.0 { 0.0 } else { f32::INFINITY })
            .collect();
        let vertices = Vertices {
            inv_masses: inv_masses.to_vec(),
            max_distance,
            painted: Painted::default(),
        };
        Self::build(positions.to_vec(), faces, vertices, settings, tethers)
    }

    /// A garment's simulation mesh with its painted `maps` (one value per vertex each): vertices
    /// with max distance 0 follow the skin; the rest have their mass and stay within their max
    /// distance of it.
    pub fn from_sim(
        sim: &MeshData,
        maps: &VertexMaps,
        settings: &SolverSettings,
        tethers: Option<TetherMode>,
    ) -> Result<Self, ClothError> {
        let n = sim.positions.len();
        maps.check(n)?;
        let inv_masses = maps
            .max_distance
            .iter()
            .zip(&maps.mass)
            .map(|(&d, &m)| if d == 0.0 { 0.0 } else { 1.0 / m })
            .collect();
        let backstop = match maps.backstop_radius.iter().any(|&r| r > 0.0) {
            true => maps
                .backstop_distance
                .iter()
                .zip(&maps.backstop_radius)
                .map(|(&d, &r)| [d, r])
                .collect(),
            false => Vec::new(),
        };
        let vertices = Vertices {
            inv_masses,
            max_distance: maps.max_distance.clone(),
            painted: Painted {
                stiffness: Some(maps.stiffness.clone()),
                damping: Some(maps.damping.clone()),
                backstop,
            },
        };
        let positions = sim.positions.iter().map(|p| Vec3::from_array(*p)).collect();
        let faces: Vec<[u32; 3]> = sim.indices.as_chunks::<3>().0.to_vec();
        Self::build(positions, &faces, vertices, settings, tethers)
    }

    fn build(
        rest: Vec<Vec3>,
        faces: &[[u32; 3]],
        vertices: Vertices,
        settings: &SolverSettings,
        mode: Option<TetherMode>,
    ) -> Result<Self, ClothError> {
        let Vertices {
            inv_masses,
            max_distance,
            painted,
        } = vertices;
        settings.validate()?;
        if faces.iter().flatten().any(|&i| i as usize >= rest.len()) {
            return Err(ClothError::Mesh(
                "a face uses a vertex past the last".into(),
            ));
        }
        let stiffness = |v: u32| painted.stiffness.as_ref().map_or(1.0, |s| s[v as usize]);
        let link = |a: u32, b: u32| Link {
            a,
            b,
            rest: rest[a as usize].distance(rest[b as usize]),
            looseness: looseness(stiffness(a).min(stiffness(b))),
        };
        let mut opposite: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
        for &[x, y, z] in faces {
            for (a, b, o) in [(x, y, z), (y, z, x), (z, x, y)] {
                opposite.entry((a.min(b), a.max(b))).or_default().push(o);
            }
        }
        let stretch: Vec<Link> = opposite.keys().map(|&(a, b)| link(a, b)).collect();
        let bend: Vec<Link> = opposite
            .values()
            .filter_map(|o| match o.as_slice() {
                [p, q] if p != q => Some(link(*p.min(q), *p.max(q))),
                _ => None,
            })
            .collect();
        let tethers = match mode {
            Some(mode) => {
                let mesh = MeshData {
                    positions: rest.iter().map(|p| p.to_array()).collect(),
                    indices: faces.iter().flatten().copied().collect(),
                    ..MeshData::default()
                };
                tethers(&mesh, &max_distance, mode)?
            }
            None => Vec::new(),
        };
        let n = rest.len();
        let ends = |l: &Link| [l.a, l.b];
        Ok(Self {
            stretch: Coloured::new(n, stretch, ends)?,
            bend: Coloured::new(n, bend, ends)?,
            tethers: Coloured::new(n, tethers, |t: &Tether| [t.vertex])?,
            rest,
            faces: faces.to_vec(),
            inv_masses,
            max_distance,
            damping: painted.damping,
            backstop: painted.backstop,
        })
    }

    /// Rest positions.
    pub fn rest(&self) -> &[Vec3] {
        &self.rest
    }

    /// Triangles.
    pub fn faces(&self) -> &[[u32; 3]] {
        &self.faces
    }

    /// Inverse masses (0: follows the skin).
    pub fn inv_masses(&self) -> &[f32] {
        &self.inv_masses
    }

    /// Max distances from the skin (0: skinned; infinite: unbounded).
    pub fn max_distance(&self) -> &[f32] {
        &self.max_distance
    }

    /// Each vertex's backstop, `[distance behind, radius]` (empty: no backstop).
    pub fn backstop(&self) -> &[[f32; 2]] {
        &self.backstop
    }

    /// Each vertex's velocity kept over a substep of `h`: 1 − rate × h, at least 0, with its own
    /// damping rate or else the solver's.
    pub(crate) fn keep(&self, h: f32, s: &SolverSettings) -> Vec<f32> {
        let keep = |rate: f32| (1.0 - rate * h).max(0.0);
        match &self.damping {
            Some(rates) => rates.iter().map(|&r| keep(r)).collect(),
            None => vec![keep(s.damping); self.rest.len()],
        }
    }

    /// The skin's normals at `skinned` when the cloth has a backstop (else none).
    pub(crate) fn skin_normals(&self, skinned: &[Vec3]) -> Option<Vec<Vec3>> {
        if self.backstop.is_empty() {
            return None;
        }
        let positions: Vec<[f32; 3]> = skinned.iter().map(|p| p.to_array()).collect();
        let indices: Vec<u32> = self.faces.iter().flatten().copied().collect();
        let normals = concordia_assets::vertex_normals(&positions, &indices);
        Some(normals.into_iter().map(Vec3::from_array).collect())
    }

    /// The constraints colour by colour, in solve order: stretch, bending, then tethers.
    pub fn batches(&self) -> Vec<Batch> {
        let links = |kind, c: &Coloured<Link>| {
            c.colours()
                .map(|colour| Batch {
                    kind,
                    moved: colour.iter().map(|l| vec![l.a, l.b]).collect(),
                })
                .collect::<Vec<_>>()
        };
        let mut batches = links(ConstraintKind::Stretch, &self.stretch);
        batches.extend(links(ConstraintKind::Bend, &self.bend));
        batches.extend(self.tethers.colours().map(|colour| Batch {
            kind: ConstraintKind::Tether,
            moved: colour.iter().map(|t| vec![t.vertex]).collect(),
        }));
        batches
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn stretch(&self) -> &Coloured<Link> {
        &self.stretch
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn bend(&self) -> &Coloured<Link> {
        &self.bend
    }

    #[cfg(feature = "gpu")]
    pub(crate) fn tethers(&self) -> &Coloured<Tether> {
        &self.tethers
    }

    /// The cloth at rest and still, its skin at rest.
    pub fn rest_state(&self) -> ClothState {
        ClothState {
            positions: self.rest.clone(),
            velocities: vec![Vec3::ZERO; self.rest.len()],
            skinned: self.rest.clone(),
        }
    }

    /// Advances `state` by `dt` while the skin moves to `skinned`, with nothing around it.
    pub fn step(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
    ) -> Result<(), ClothError> {
        self.step_in(state, skinned, dt, settings, &Surroundings::default())
    }

    /// Advances `state` by `dt` while the skin moves to `skinned`, among `around` (8.9).
    pub fn step_in(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
        around: &Surroundings,
    ) -> Result<(), ClothError> {
        let Some(accel) = self.begin(state, skinned, dt, settings, around)? else {
            return Ok(());
        };
        let h = dt / settings.substeps as f32;
        let from = state.skinned.clone();
        let mut target = vec![Vec3::ZERO; skinned.len()];
        let mut predicted = state.positions.clone();
        let keep = self.keep(h, settings);
        let forces = Forces {
            accel: &accel,
            keep: &keep,
            wind: around.wind.velocity,
            blend: around.wind_blend(h),
        };
        let normals = self.skin_normals(skinned);
        for k in 1..=settings.substeps {
            let f = k as f32 / settings.substeps as f32;
            for (t, (a, b)) in target.iter_mut().zip(from.iter().zip(skinned)) {
                *t = a.lerp(*b, f);
            }
            self.predict(state, &target, &mut predicted, h, settings, &forces);
            let skin = Skin {
                at: &target,
                normals: normals.as_deref(),
            };
            self.solve(&mut predicted, &state.positions, skin, h, settings)?;
            self.collide(
                &mut predicted,
                &state.positions,
                settings,
                &around.colliders,
            );
            for (v, p) in predicted.iter().enumerate() {
                state.velocities[v] = (*p - state.positions[v]) / h;
                state.positions[v] = *p;
            }
        }
        state.skinned = skinned.to_vec();
        Ok(())
    }

    /// What every backend does before solving (8.9): checks the input; beyond the LOD distance
    /// skins the cloth and returns `None`; after a teleport snaps it, still, to the skinned pose;
    /// applies the impulses; and returns each vertex's acceleration from the forces.
    pub(crate) fn begin(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
        around: &Surroundings,
    ) -> Result<Option<Vec<Vec3>>, ClothError> {
        self.check(state, skinned, dt)?;
        settings.validate()?;
        around.validate(self.rest.len())?;
        if beyond_lod(skinned, around.viewer, settings.lod_distance) {
            snap(state, skinned);
            return Ok(None);
        }
        if teleported(&state.skinned, skinned, settings.teleport_distance) {
            snap(state, skinned);
        }
        let w = &self.inv_masses;
        for ((v, push), w) in state.velocities.iter_mut().zip(&around.pushes).zip(w) {
            *v += push.impulse * *w;
        }
        Ok(Some(match around.pushes.is_empty() {
            true => vec![Vec3::ZERO; w.len()],
            false => around
                .pushes
                .iter()
                .zip(w)
                .map(|(p, w)| p.force * *w)
                .collect(),
        }))
    }

    /// Pushes each free vertex out of the colliders, with friction (last in a substep).
    fn collide(&self, p: &mut [Vec3], from: &[Vec3], s: &SolverSettings, colliders: &[Primitive]) {
        if colliders.is_empty() {
            return;
        }
        for (v, p) in p.iter_mut().enumerate() {
            if self.inv_masses[v] > 0.0 {
                collide(p, from[v], colliders, s.thickness, s.friction);
            }
        }
    }

    /// One state per vertex, one skinned position per vertex, and a positive finite step.
    pub(crate) fn check(
        &self,
        state: &ClothState,
        skinned: &[Vec3],
        dt: f32,
    ) -> Result<(), ClothError> {
        let n = self.rest.len();
        let sizes = [
            state.positions.len(),
            state.velocities.len(),
            state.skinned.len(),
            skinned.len(),
        ];
        if sizes.iter().any(|&s| s != n) {
            return Err(ClothError::Invalid(format!(
                "the state and skinned pose need {n} vertices each, got {sizes:?}"
            )));
        }
        if !(dt.is_finite() && dt > 0.0) {
            return Err(ClothError::Invalid(format!(
                "the step must be more than 0, got {dt}"
            )));
        }
        Ok(())
    }

    /// Free vertices fall under gravity and the forces, take up the wind, are damped (speed
    /// clamped); skinned ones go to `target`.
    fn predict(
        &self,
        state: &mut ClothState,
        target: &[Vec3],
        predicted: &mut [Vec3],
        h: f32,
        s: &SolverSettings,
        forces: &Forces,
    ) {
        for v in 0..predicted.len() {
            if self.inv_masses[v] == 0.0 {
                predicted[v] = target[v];
                continue;
            }
            let mut velocity = state.velocities[v] + (s.gravity + forces.accel[v]) * h;
            if forces.blend > 0.0 {
                velocity += (forces.wind - velocity) * forces.blend;
            }
            let velocity = (velocity * forces.keep[v]).clamp_length_max(s.max_speed);
            state.velocities[v] = velocity;
            predicted[v] = state.positions[v] + velocity * h;
        }
    }

    /// Projects every constraint once (self-collision, when on, after the tethers).
    fn solve(
        &self,
        p: &mut [Vec3],
        from: &[Vec3],
        skin: Skin,
        h: f32,
        s: &SolverSettings,
    ) -> Result<(), ClothError> {
        let w = &self.inv_masses;
        let target = skin.at;
        let loose = s.loose_compliance / (h * h);
        let stretch = s.stretch_compliance / (h * h);
        for link in self.stretch.items() {
            if let Some(compliance) = link.compliance(stretch, loose) {
                distance(p, w, link, compliance);
            }
        }
        if let Some(bend) = s.bend_compliance {
            let bend = bend / (h * h);
            for link in self.bend.items() {
                if let Some(compliance) = link.compliance(bend, loose) {
                    distance(p, w, link, compliance);
                }
            }
        }
        if let Some(gap) = s.self_collision {
            self_collide(p, from, &self.rest, &self.faces, w, gap);
        }
        for t in self.tethers.items() {
            let anchor = target[t.anchor as usize];
            let away = p[t.vertex as usize] - anchor;
            let gap = away.length();
            if gap > t.length && w[t.vertex as usize] > 0.0 {
                p[t.vertex as usize] = anchor + away * (t.length / gap);
            }
        }
        if let Some(normals) = skin.normals {
            for (v, p) in p.iter_mut().enumerate() {
                let [behind, radius] = self.backstop[v];
                if w[v] > 0.0 && radius > 0.0 {
                    *p = backstop(*p, target[v], normals[v], behind, radius);
                }
            }
        }
        project_max_distance(p, target, &self.max_distance)
    }
}

/// A cloth's vertices before its constraints are built.
struct Vertices {
    inv_masses: Vec<f32>,
    max_distance: Vec<f32>,
    painted: Painted,
}

/// The skin at a substep: where each vertex's skinned place is, and the skin's normals (only
/// when the cloth has a backstop).
#[derive(Clone, Copy)]
struct Skin<'a> {
    at: &'a [Vec3],
    normals: Option<&'a [Vec3]>,
}

/// `p` pushed out of the sphere of `radius` centred `behind` + `radius` behind `skinned` along
/// `normal` (8.16; straight out along the normal from the centre itself).
fn backstop(p: Vec3, skinned: Vec3, normal: Vec3, behind: f32, radius: f32) -> Vec3 {
    let centre = skinned - normal * (behind + radius);
    let away = p - centre;
    let d = away.length();
    if d >= radius {
        return p;
    }
    let out = if d > TINY { away / d } else { normal };
    centre + out * radius
}

/// The forces in a step: accelerations per vertex, and the wind with how much of it a substep
/// takes up.
struct Forces<'a> {
    accel: &'a [Vec3],
    /// Each vertex's velocity kept over a substep.
    keep: &'a [f32],
    wind: Vec3,
    blend: f32,
}

/// The skin's centre is further than `lod` from the viewer.
fn beyond_lod(skinned: &[Vec3], viewer: Option<Vec3>, lod: Option<f32>) -> bool {
    let (Some(viewer), Some(lod)) = (viewer, lod) else {
        return false;
    };
    let centre = skinned.iter().sum::<Vec3>() / skinned.len().max(1) as f32;
    centre.distance(viewer) > lod
}

/// Some skinned vertex moved further than `limit` since the last step.
fn teleported(before: &[Vec3], now: &[Vec3], limit: f32) -> bool {
    before.iter().zip(now).any(|(a, b)| a.distance(*b) > limit)
}

/// The cloth on the skinned pose, still.
fn snap(state: &mut ClothState, skinned: &[Vec3]) {
    state.positions = skinned.to_vec();
    state.velocities.fill(Vec3::ZERO);
    state.skinned = skinned.to_vec();
}

/// One XPBD distance projection (small steps: one iteration, so the multiplier starts at 0).
fn distance(p: &mut [Vec3], w: &[f32], link: &Link, compliance: f32) {
    let (a, b) = (link.a as usize, link.b as usize);
    let total = w[a] + w[b] + compliance;
    let d = p[a] - p[b];
    let len = d.length();
    if total <= 0.0 || len <= f32::EPSILON {
        return;
    }
    let n = d / len;
    let lambda = -(len - link.rest) / total;
    p[a] += n * (lambda * w[a]);
    p[b] -= n * (lambda * w[b]);
}
