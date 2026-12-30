//! Safe RAII wrappers over jolt-sys. The only module with `unsafe`.

use std::num::NonZeroUsize;

use concordia_core::math::{Quat, Vec3};
use jolt_sys as j;

use crate::error::PhysicsError;
use crate::settings::PhysicsSettings;

/// A Jolt body id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BodyId(u32);

/// Position, rotation and velocities of a body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BodyState {
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) linear: Vec3,
    pub(crate) angular: Vec3,
    /// Awake (Jolt's `IsActive`).
    pub(crate) active: bool,
}

/// A raycast hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Hit {
    pub(crate) user: u64,
    pub(crate) fraction: f32,
    pub(crate) point: Vec3,
    pub(crate) normal: Vec3,
}

/// Which bodies a query sees; `ignore` holds user ids, sorted.
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueryFilter<'a> {
    pub(crate) mask: u16,
    /// Member groups it sees (ungrouped bodies are in all).
    pub(crate) groups: u32,
    pub(crate) solids: bool,
    pub(crate) sensors: bool,
    pub(crate) characters: bool,
    pub(crate) ignore: &'a [u64],
}

impl QueryFilter<'_> {
    /// The shim's form, borrowing `ignore`.
    fn raw(&self) -> j::CjQueryFilter {
        j::CjQueryFilter {
            layer_mask: self.mask,
            groups: self.groups,
            solids: self.solids,
            sensors: self.sensors,
            characters: self.characters,
            ignore: self.ignore.as_ptr(),
            ignore_count: u32::try_from(self.ignore.len()).unwrap_or(u32::MAX),
        }
    }
}

/// A character's contact state after its last move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CharacterContacts {
    pub(crate) ground: j::CjGround,
    pub(crate) ground_normal: Vec3,
    pub(crate) ground_user: u64,
    pub(crate) velocity: Vec3,
    pub(crate) wall_normal: Option<Vec3>,
    pub(crate) on_ceiling: bool,
}

/// Runs a hit query: one hit, or as many as there are (asking again with room for all).
fn collect_hits(all: bool, mut query: impl FnMut(*mut j::CjRayHit, usize) -> usize) -> Vec<Hit> {
    let empty = j::CjRayHit {
        user: 0,
        fraction: 0.0,
        point: [0.0; 3],
        normal: [0.0; 3],
    };
    let mut out = vec![empty; if all { 16 } else { 1 }];
    let mut n = query(out.as_mut_ptr(), out.len());
    if n > out.len() {
        out.resize(n, empty);
        n = query(out.as_mut_ptr(), out.len());
    }
    out.truncate(n.min(out.len()));
    out.iter()
        .map(|h| Hit {
            user: h.user,
            fraction: h.fraction,
            point: Vec3::from_array(h.point),
            normal: Vec3::from_array(h.normal),
        })
        .collect()
}

/// A saved state's bytes: asks `save` for the size, then for the bytes.
fn saved_bytes(save: impl Fn(*mut u8, usize) -> usize) -> Vec<u8> {
    let mut out = vec![0; save(std::ptr::null_mut(), 0)];
    let written = save(out.as_mut_ptr(), out.len());
    debug_assert_eq!(written, out.len());
    out
}

/// A Jolt physics world (owned; destroyed on drop).
#[derive(Debug)]
pub(crate) struct JoltWorld(*mut j::CjWorld);

// SAFETY: the shim world has no thread affinity; Rust's &/&mut rules serialize access to it.
unsafe impl Send for JoltWorld {}

impl Drop for JoltWorld {
    fn drop(&mut self) {
        // SAFETY: created by cj_world_create and destroyed exactly once.
        unsafe { j::cj_world_destroy(self.0) };
    }
}

impl JoltWorld {
    pub(crate) fn new(
        settings: &PhysicsSettings,
        threads: NonZeroUsize,
    ) -> Result<Self, PhysicsError> {
        j::init().map_err(|e| PhysicsError::World(e.to_string()))?;
        let desc = j::CjWorldDesc {
            max_bodies: settings.max_bodies,
            threads: u32::try_from(threads.get()).unwrap_or(u32::MAX),
            gravity: settings.gravity.to_array(),
            collide: settings.matrix(),
        };
        // SAFETY: desc is a valid, fully initialized struct for the duration of the call.
        let world = unsafe { j::cj_world_create(&desc) };
        match world.is_null() {
            true => Err(PhysicsError::World(format!(
                "max_bodies must be 1..=65536 (got {}) and threads 1..=64 (got {})",
                settings.max_bodies,
                threads.get()
            ))),
            false => Ok(Self(world)),
        }
    }

    pub(crate) fn add(&mut self, desc: &j::CjBodyDesc) -> Option<BodyId> {
        // SAFETY: valid world and desc; the shim validates the desc's contents.
        let id = unsafe { j::cj_body_add(self.0, desc) };
        (id != j::CJ_NO_BODY).then_some(BodyId(id))
    }

    /// Adds a soft body (the desc's arrays must outlive the call).
    pub(crate) fn add_soft(&mut self, desc: &j::CjSoftBodyDesc) -> Option<BodyId> {
        // SAFETY: valid world and desc; the shim validates lengths, indices and values.
        let id = unsafe { j::cj_soft_body_add(self.0, desc) };
        (id != j::CJ_NO_BODY).then_some(BodyId(id))
    }

    /// A soft body's vertices in world space (empty if `body` isn't one).
    pub(crate) fn soft_positions(&self, body: BodyId) -> Vec<Vec3> {
        // SAFETY: valid world; a null `out` with no room only counts.
        let n = unsafe { j::cj_soft_body_positions(self.0, body.0, std::ptr::null_mut(), 0) };
        let mut out = vec![0.0f32; 3 * n];
        // SAFETY: `out` has room for `n` vertices.
        unsafe { j::cj_soft_body_positions(self.0, body.0, out.as_mut_ptr(), n) };
        out.as_chunks::<3>()
            .0
            .iter()
            .map(|p| Vec3::from_array(*p))
            .collect()
    }

    pub(crate) fn remove(&mut self, body: BodyId) {
        // SAFETY: valid world; unknown ids are ignored by the shim.
        unsafe { j::cj_body_remove(self.0, body.0) };
    }

    pub(crate) fn state(&self, body: BodyId) -> Option<BodyState> {
        let mut out = j::CjBodyState {
            position: [0.0; 3],
            rotation: [0.0; 4],
            linear_velocity: [0.0; 3],
            angular_velocity: [0.0; 3],
            active: false,
        };
        // SAFETY: valid world and out pointer.
        let found = unsafe { j::cj_body_state(self.0, body.0, &mut out) };
        found.then(|| BodyState {
            position: Vec3::from_array(out.position),
            rotation: Quat::from_array(out.rotation),
            linear: Vec3::from_array(out.linear_velocity),
            angular: Vec3::from_array(out.angular_velocity),
            active: out.active,
        })
    }

    pub(crate) fn move_kinematic(&mut self, body: BodyId, position: Vec3, rotation: Quat, dt: f32) {
        let (p, r) = (position.to_array(), rotation.to_array());
        // SAFETY: valid world; arrays live for the call.
        unsafe { j::cj_body_move_kinematic(self.0, body.0, p.as_ptr(), r.as_ptr(), dt) };
    }

    pub(crate) fn add_impulse(&mut self, body: BodyId, linear: Vec3, angular: Vec3) {
        let (l, a) = (linear.to_array(), angular.to_array());
        // SAFETY: valid world; arrays live for the call.
        unsafe { j::cj_body_add_impulse(self.0, body.0, l.as_ptr(), a.as_ptr()) };
    }

    /// Moves a body to a pose at once (woken), keeping its velocity unless `reset_velocity`.
    pub(crate) fn teleport(&mut self, body: BodyId, position: Vec3, rotation: Quat, reset: bool) {
        let (p, r) = (position.to_array(), rotation.to_array());
        // SAFETY: valid world; arrays live for the call; the shim ignores non-finite input.
        unsafe { j::cj_body_teleport(self.0, body.0, p.as_ptr(), r.as_ptr(), reset) };
    }

    /// Sets a moving body's velocities.
    pub(crate) fn set_velocity(&mut self, body: BodyId, linear: Vec3, angular: Vec3) {
        let (l, a) = (linear.to_array(), angular.to_array());
        // SAFETY: valid world; arrays live for the call; the shim ignores non-finite input.
        unsafe { j::cj_body_set_velocity(self.0, body.0, l.as_ptr(), a.as_ptr()) };
    }

    /// Rebuilds the broad phase (a step does it as it goes).
    pub(crate) fn optimize(&mut self) {
        // SAFETY: valid world.
        unsafe { j::cj_world_optimize(self.0) };
    }

    pub(crate) fn set_active(&mut self, body: BodyId, active: bool) {
        // SAFETY: valid world.
        unsafe { j::cj_body_set_active(self.0, body.0, active) };
    }

    /// Replaces the body pairs that never touch.
    pub(crate) fn set_ignored(&mut self, pairs: &[(BodyId, BodyId)]) {
        let flat: Vec<u32> = pairs.iter().flat_map(|(a, b)| [a.0, b.0]).collect();
        // SAFETY: valid world; `flat` holds `pairs.len()` pairs of ids and outlives the call.
        unsafe { j::cj_world_set_ignored(self.0, flat.as_ptr(), pairs.len()) };
    }

    pub(crate) fn step(&mut self, dt: f32) -> Result<(), PhysicsError> {
        // SAFETY: valid world.
        match unsafe { j::cj_world_step(self.0, dt, 1) } {
            0 => Ok(()),
            bits => Err(PhysicsError::Step(bits)),
        }
    }

    /// Every pending contact event.
    pub(crate) fn drain_events(&mut self) -> Vec<j::CjContactEvent> {
        // SAFETY: valid world.
        let pending = unsafe { j::cj_world_pending_events(self.0) };
        let mut out = vec![
            j::CjContactEvent {
                a: 0,
                b: 0,
                started: false,
                sensor: false,
                strength: 0.0,
                point: [0.0; 3],
                normal: [0.0; 3],
            };
            pending
        ];
        // SAFETY: out has room for `pending` events.
        let n = unsafe { j::cj_world_drain_events(self.0, out.as_mut_ptr(), out.len()) };
        out.truncate(n);
        out
    }

    /// Ray hits from `origin` along `dir_len` (the nearest, or every body's nearest).
    pub(crate) fn cast_ray(
        &self,
        origin: Vec3,
        dir_len: Vec3,
        filter: &QueryFilter<'_>,
        all: bool,
    ) -> Vec<Hit> {
        let (o, d) = (origin.to_array(), dir_len.to_array());
        let f = filter.raw();
        collect_hits(all, |out, cap| {
            // SAFETY: valid world, arrays, filter (its ignore list outlives the call) and `out`
            // with room for `cap` hits.
            unsafe { j::cj_cast_ray(self.0, o.as_ptr(), d.as_ptr(), &f, all, out, cap) }
        })
    }

    /// Hits of `shape` swept along `dir_len` (the nearest, or every body's nearest).
    pub(crate) fn cast_shape(
        &self,
        shape: &j::CjQueryShape,
        dir_len: Vec3,
        filter: &QueryFilter<'_>,
        all: bool,
    ) -> Vec<Hit> {
        let d = dir_len.to_array();
        let f = filter.raw();
        collect_hits(all, |out, cap| {
            // SAFETY: as for `cast_ray`, with a valid shape.
            unsafe { j::cj_cast_shape(self.0, shape, d.as_ptr(), &f, all, out, cap) }
        })
    }

    /// The user ids of the bodies `shape` overlaps, ascending.
    pub(crate) fn collide_shape(
        &self,
        shape: &j::CjQueryShape,
        filter: &QueryFilter<'_>,
    ) -> Vec<u64> {
        let f = filter.raw();
        // SAFETY: valid world, shape and filter; a null `out` with no room only counts.
        let n = unsafe { j::cj_collide_shape(self.0, shape, &f, std::ptr::null_mut(), 0) };
        let mut out = vec![0u64; n];
        // SAFETY: `out` has room for `n` ids.
        let written = unsafe { j::cj_collide_shape(self.0, shape, &f, out.as_mut_ptr(), n) };
        out.truncate(written.min(n));
        out
    }

    /// The user ids of the bodies `body`'s own shape overlaps where it is now, itself left out,
    /// ascending (M21 21.38).
    pub(crate) fn collide_body(
        &self,
        body: BodyId,
        filter: &QueryFilter<'_>,
    ) -> Vec<j::CjBodyOverlap> {
        let f = filter.raw();
        // SAFETY: valid world and filter; a null `out` with no room only counts.
        let n = unsafe { j::cj_collide_body(self.0, body.0, &f, std::ptr::null_mut(), 0) };
        let empty = j::CjBodyOverlap {
            user: 0,
            part: 0,
            other_part: 0,
        };
        let mut out = vec![empty; n];
        // SAFETY: `out` has room for `n` ids.
        let written = unsafe { j::cj_collide_body(self.0, body.0, &f, out.as_mut_ptr(), n) };
        out.truncate(written.min(n));
        out
    }

    /// The user ids of the solid bodies on `mask` whose bounds overlap the box (any order).
    pub(crate) fn overlap_box(&self, min: Vec3, max: Vec3, mask: u16) -> Vec<u64> {
        let (lo, hi) = (min.to_array(), max.to_array());
        // SAFETY: valid world and arrays; a null `out` with no room only counts.
        let n = unsafe {
            j::cj_overlap_box(
                self.0,
                lo.as_ptr(),
                hi.as_ptr(),
                mask,
                std::ptr::null_mut(),
                0,
            )
        };
        let mut out = vec![0u64; n];
        // SAFETY: `out` has room for `n` ids.
        let written = unsafe {
            j::cj_overlap_box(self.0, lo.as_ptr(), hi.as_ptr(), mask, out.as_mut_ptr(), n)
        };
        out.truncate(written.min(n));
        out
    }

    pub(crate) fn save(&self) -> Vec<u8> {
        // SAFETY: valid world; a null `out` only asks for the size, else it has room for `cap`.
        saved_bytes(|out, cap| unsafe { j::cj_world_save(self.0, out, cap) })
    }

    pub(crate) fn restore(&mut self, data: &[u8]) -> bool {
        // SAFETY: valid world; the slice lives for the call.
        unsafe { j::cj_world_restore(self.0, data.as_ptr(), data.len()) }
    }

    pub(crate) fn character(&mut self, desc: &j::CjCharacterDesc) -> Option<JoltCharacter> {
        // SAFETY: valid world and desc; the shim validates the contents.
        let character = unsafe { j::cj_character_create(self.0, desc) };
        (!character.is_null()).then_some(JoltCharacter(character))
    }

    pub(crate) fn move_character(
        &mut self,
        character: &mut JoltCharacter,
        velocity: Vec3,
        launch: f32,
        dt: f32,
    ) {
        let v = velocity.to_array();
        // SAFETY: the character was created in this world, which outlives it (runtime field order).
        unsafe { j::cj_character_move(self.0, character.0, v.as_ptr(), launch, dt) };
    }
}

/// A virtual character (owned; destroyed on drop, before its world).
#[derive(Debug)]
pub(crate) struct JoltCharacter(*mut j::CjCharacter);

// SAFETY: as for JoltWorld.
unsafe impl Send for JoltCharacter {}

impl Drop for JoltCharacter {
    fn drop(&mut self) {
        // SAFETY: created by cj_character_create and destroyed exactly once.
        unsafe { j::cj_character_destroy(self.0) };
    }
}

impl JoltCharacter {
    /// Its inner body (the id its collision exceptions use).
    pub(crate) fn inner_body(&self) -> BodyId {
        // SAFETY: valid character.
        BodyId(unsafe { j::cj_character_inner_body(self.0) })
    }

    /// Moves the character (and its inner body) at once, keeping its velocity unless `reset`.
    pub(crate) fn teleport(&mut self, position: Vec3, reset: bool) {
        let p = position.to_array();
        // SAFETY: valid character; the array lives for the call.
        unsafe { j::cj_character_teleport(self.0, p.as_ptr(), reset) };
    }

    /// What its next move depends on, as the shim's bytes.
    pub(crate) fn save(&self) -> Vec<u8> {
        // SAFETY: valid character; a null `out` only asks for the size, else it has room for `cap`.
        saved_bytes(|out, cap| unsafe { j::cj_character_save(self.0, out, cap) })
    }

    /// Restores [`save`](Self::save)'s bytes; false (unchanged) if they are malformed.
    pub(crate) fn restore(&mut self, data: &[u8]) -> bool {
        // SAFETY: valid character; the slice lives for the call and the shim checks its contents.
        unsafe { j::cj_character_restore(self.0, data.as_ptr(), data.len()) }
    }

    /// Puts it where another simulation of it is; false (unchanged) on a non-finite value.
    pub(crate) fn correct(
        &mut self,
        world: &mut JoltWorld,
        position: Vec3,
        velocity: Vec3,
        on_ground: bool,
    ) -> bool {
        let (p, v) = (position.to_array(), velocity.to_array());
        // SAFETY: the character was created in this world; the arrays live for the call.
        unsafe { j::cj_character_correct(world.0, self.0, p.as_ptr(), v.as_ptr(), on_ground) }
    }

    pub(crate) fn position(&self) -> Vec3 {
        let mut out = [0.0; 3];
        // SAFETY: valid character and out array.
        unsafe { j::cj_character_position(self.0, out.as_mut_ptr()) };
        Vec3::from_array(out)
    }

    /// Its contact state after its last move.
    pub(crate) fn contacts(&self) -> CharacterContacts {
        let mut out = j::CjCharacterState {
            ground: j::CjGround_CJ_GROUND_IN_AIR,
            ground_normal: [0.0; 3],
            ground_user: 0,
            velocity: [0.0; 3],
            on_wall: false,
            wall_normal: [0.0; 3],
            on_ceiling: false,
        };
        // SAFETY: valid character and out pointer.
        unsafe { j::cj_character_state(self.0, &mut out) };
        CharacterContacts {
            ground: out.ground,
            ground_normal: Vec3::from_array(out.ground_normal),
            ground_user: out.ground_user,
            velocity: Vec3::from_array(out.velocity),
            wall_normal: out.on_wall.then(|| Vec3::from_array(out.wall_normal)),
            on_ceiling: out.on_ceiling,
        }
    }
}

/// The triangles of the convex hull of `points`, as Jolt builds it for a `ConvexHull` collider.
pub fn hull_triangles(points: &[Vec3]) -> Result<Vec<[Vec3; 3]>, PhysicsError> {
    j::init().map_err(|e| PhysicsError::World(e.to_string()))?;
    let flat: Vec<f32> = points.iter().flat_map(|p| p.to_array()).collect();
    let count =
        u32::try_from(points.len()).map_err(|_| PhysicsError::Hull("too many points".into()))?;
    // SAFETY: `flat` holds 3 floats per point; a null `out` with no room only counts.
    let n = unsafe { j::cj_convex_hull_triangles(flat.as_ptr(), count, std::ptr::null_mut(), 0) };
    if n == 0 {
        return Err(PhysicsError::Hull(format!("{} points", points.len())));
    }
    let mut out = vec![0.0f32; 9 * n];
    // SAFETY: `out` has room for `n` triangles of 9 floats.
    let written = unsafe { j::cj_convex_hull_triangles(flat.as_ptr(), count, out.as_mut_ptr(), n) };
    debug_assert_eq!(written, n);
    Ok(out
        .as_chunks::<9>()
        .0
        .iter()
        .map(|t| [0, 3, 6].map(|k| Vec3::new(t[k], t[k + 1], t[k + 2])))
        .collect())
}
