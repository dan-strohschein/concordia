//! Coordinate normalization: one basis change `B` from the declared system to engine space,
//! applied to transforms as T' = B·T·B⁻¹ and to positions and lengths as B·p.

use glam::{DMat3, DMat4, DQuat, DVec3};

use crate::error::IxError;
use crate::model::{
    Axis, IxAnimProperty, IxBehaviorTrace, IxCamera, IxCollider, IxComponent, IxCoordSys,
    IxCullBounds, IxDocument, IxEmission, IxEnvironment, IxLightKind, IxMesh, IxMeshGeometry,
    IxMeshSurface, IxNavVolume, IxNode, IxOverride, IxParticleForce, IxParticles, IxProjection,
    IxPropertyTrack, IxPropertyValue, IxShape, IxShapeAxis, IxTerrain, IxTrs,
};
use crate::report::{ImportReport, ReportCategory, ReportEntry, Severity, SourceRef};

/// A change of basis between two coordinate systems.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Basis {
    /// The axis part: a signed permutation (orthonormal, det ±1).
    pub axes: DMat3,
    /// Metres per unit of the source over the target's.
    pub scale: f64,
}

/// The columns (right, up, forward) of a coordinate system, in its own coordinates.
fn frame(sys: &IxCoordSys) -> Result<DMat3, IxError> {
    let m = sys.meters_per_unit;
    if !(m.is_finite() && m > 0.0) {
        return Err(IxError::CoordinateSystem(format!(
            "meters_per_unit must be finite and above 0, got {m}"
        )));
    }
    let up = DVec3::from_array(sys.up.vector());
    let forward = DVec3::from_array(sys.forward.vector());
    if up.dot(forward) != 0.0 {
        return Err(IxError::CoordinateSystem(format!(
            "up {:?} and forward {:?} must be different axes",
            sys.up, sys.forward
        )));
    }
    let right = match sys.handedness {
        crate::model::Handedness::Right => forward.cross(up),
        crate::model::Handedness::Left => up.cross(forward),
    };
    Ok(DMat3::from_cols(right, up, forward))
}

impl Basis {
    /// The basis taking `from` coordinates to `to` coordinates.
    pub fn between(from: &IxCoordSys, to: &IxCoordSys) -> Result<Self, IxError> {
        let (a, b) = (frame(from)?, frame(to)?);
        Ok(Self {
            axes: b * a.transpose(),
            scale: from.meters_per_unit / to.meters_per_unit,
        })
    }

    /// The full linear map `B` (axes times scale).
    pub fn matrix(&self) -> DMat4 {
        DMat4::from_mat3(self.axes * self.scale)
    }

    /// A position.
    pub fn point(&self, p: [f64; 3]) -> [f64; 3] {
        (self.axes * DVec3::from_array(p) * self.scale).to_array()
    }

    /// A length.
    pub fn length(&self, l: f64) -> f64 {
        l * self.scale
    }

    /// A rotation quaternion [x, y, z, w], conjugated by the axes.
    pub fn rotation(&self, q: [f64; 4]) -> [f64; 4] {
        let r = DMat3::from_quat(DQuat::from_array(q).normalize());
        DQuat::from_mat3(&(self.axes * r * self.axes.transpose()))
            .normalize()
            .to_array()
    }

    /// Per-axis sizes (scale factors, half extents): permuted with the axes, never negated.
    pub fn sizes(&self, s: [f64; 3]) -> [f64; 3] {
        let abs = DMat3::from_cols(
            self.axes.x_axis.abs(),
            self.axes.y_axis.abs(),
            self.axes.z_axis.abs(),
        );
        (abs * DVec3::from_array(s)).to_array()
    }

    /// A local transform, as T' = B·T·B⁻¹.
    pub fn trs(&self, t: &IxTrs) -> IxTrs {
        IxTrs {
            translation: self.point(t.translation),
            rotation: self.rotation(t.rotation),
            scale: self.sizes(t.scale),
        }
    }

    /// A column-major matrix mapping between two document spaces, as B·M·B⁻¹.
    pub fn conjugate(&self, m: &[f64; 16]) -> [f64; 16] {
        let b = self.matrix();
        (b * DMat4::from_cols_array(m) * b.inverse()).to_cols_array()
    }

    /// A shape axis.
    pub fn shape_axis(&self, axis: IxShapeAxis) -> IxShapeAxis {
        let local = match axis {
            IxShapeAxis::X => DVec3::X,
            IxShapeAxis::Y => DVec3::Y,
            IxShapeAxis::Z => DVec3::Z,
        };
        let v = (self.axes * local).abs();
        match v.max_position() {
            0 => IxShapeAxis::X,
            1 => IxShapeAxis::Y,
            _ => IxShapeAxis::Z,
        }
    }

    /// A signed axis.
    pub fn axis(&self, axis: Axis) -> Axis {
        let v = self.axes * DVec3::from_array(axis.vector());
        let i = v.abs().max_position();
        let positive = v[i] > 0.0;
        match (i, positive) {
            (0, true) => Axis::PosX,
            (0, false) => Axis::NegX,
            (1, true) => Axis::PosY,
            (1, false) => Axis::NegY,
            (_, true) => Axis::PosZ,
            (_, false) => Axis::NegZ,
        }
    }

    fn is_identity(&self) -> bool {
        self.axes == DMat3::IDENTITY && self.scale == 1.0
    }
}

/// The document in engine space (unchanged when it already is).
pub fn normalize(doc: IxDocument) -> Result<IxDocument, IxError> {
    let b = Basis::between(&doc.coordinate_system, &IxCoordSys::ENGINE)?;
    check_rotations(&doc)?;
    if b.is_identity() {
        let mut doc = doc;
        doc.coordinate_system = IxCoordSys::ENGINE;
        return Ok(doc);
    }
    let mut doc = doc;
    let flat = default_terrain_axes(&doc.coordinate_system);
    for terrain in terrains(&mut doc) {
        terrain.axes.get_or_insert(flat);
    }
    for scene in &mut doc.scenes {
        scene.nodes.iter_mut().for_each(|n| node(&b, n));
    }
    for prefab in &mut doc.prefabs {
        prefab.nodes.iter_mut().for_each(|n| node(&b, n));
        prefab.added_nodes.iter_mut().for_each(|n| node(&b, n));
        prefab
            .overrides
            .iter_mut()
            .for_each(|o| override_value(&b, o));
    }
    doc.meshes.iter_mut().for_each(|m| mesh(&b, m));
    if let Some(g) = &mut doc.physics.gravity {
        *g = b.point(*g);
    }
    doc.traces.iter_mut().for_each(|t| trace(&b, t));
    doc.animations
        .iter_mut()
        .filter_map(|a| a.sampled.as_mut())
        .for_each(|s| sampled_clip(&b, s, &mut doc.report));
    for rest in doc.skeletons.iter_mut().flat_map(|s| s.rests.iter_mut()) {
        rest.transform = b.trs(&rest.transform);
    }
    for pose in doc.skeletons.iter_mut().flat_map(|s| s.pose.iter_mut()) {
        *pose = b.trs(pose);
    }
    for effect in &mut doc.effects {
        effect
            .system
            .emitters
            .iter_mut()
            .for_each(|p| particles(&b, p));
    }
    report_rigs(&mut doc);
    doc.coordinate_system = IxCoordSys::ENGINE;
    Ok(doc)
}

/// A terrain's default grid axes: the system's two axes other than up, in X, Y, Z order.
pub fn default_terrain_axes(sys: &IxCoordSys) -> [Axis; 2] {
    let up = DVec3::from_array(sys.up.vector()).abs();
    let mut flat = [Axis::PosX, Axis::PosY, Axis::PosZ]
        .into_iter()
        .filter(|a| DVec3::from_array(a.vector()).dot(up) == 0.0);
    match (flat.next(), flat.next()) {
        (Some(a), Some(b)) => [a, b],
        _ => [Axis::PosX, Axis::PosZ],
    }
}

/// Every terrain component in the document's scenes and prefabs.
fn terrains(doc: &mut IxDocument) -> impl Iterator<Item = &mut IxTerrain> {
    let scenes = doc.scenes.iter_mut().flat_map(|s| s.nodes.iter_mut());
    let prefabs = doc
        .prefabs
        .iter_mut()
        .flat_map(|p| p.nodes.iter_mut().chain(p.added_nodes.iter_mut()));
    scenes
        .chain(prefabs)
        .flat_map(|n| n.components.iter_mut())
        .filter_map(|c| match c {
            IxComponent::Terrain(t) => Some(t),
            _ => None,
        })
}

/// Every sampled bone transform in engine space (the skeleton's rest converts the same way), and
/// every property track that has a direction; the ones that can't convert are reported.
fn sampled_clip(b: &Basis, clip: &mut crate::model::IxSampledClip, report: &mut ImportReport) {
    let keyed = clip.keyed.values_mut().map(|k| &mut k.values);
    for bone in clip.bones.values_mut().chain(keyed) {
        bone.translation.iter_mut().for_each(|t| *t = b.point(*t));
        bone.rotation.iter_mut().for_each(|r| *r = b.rotation(*r));
        bone.scale.iter_mut().for_each(|s| *s = b.sizes(*s));
    }
    for track in &mut clip.properties {
        if !property_track(b, track) {
            report.push(ReportEntry::new(
                Severity::Approximated,
                ReportCategory::Animation,
                SourceRef {
                    file: String::new(),
                    object: track.node.clone(),
                    property_path: String::new(),
                },
                "coordinate_system",
                format!(
                    "the {:?} track stays in the source's coordinate system",
                    track.property
                ),
            ));
        }
    }
}

/// One property track's keys (and slopes) in engine space; false when it can't convert (one
/// element of a vector under turned axes, Euler angles under turned axes).
fn property_track(b: &Basis, track: &mut IxPropertyTrack) -> bool {
    let turned = b.axes != DMat3::IDENTITY;
    let map: fn(&Basis, [f64; 3]) -> [f64; 3] = match (&track.property, track.element) {
        (IxAnimProperty::Translation, None) => Basis::point,
        (IxAnimProperty::Scale, None) => Basis::sizes,
        (IxAnimProperty::Translation, Some(_)) if !turned => {
            each_number(track, |v| b.length(v));
            return true;
        }
        (IxAnimProperty::Rotation, None) => {
            for key in &mut track.keys {
                if let IxPropertyValue::Numbers(v) = &mut key.value
                    && let Ok(q) = <[f64; 4]>::try_from(v.as_slice())
                {
                    *v = b.rotation(q).to_vec();
                }
                key.tangents.clear();
            }
            return true;
        }
        (IxAnimProperty::EulerRotation(_) | IxAnimProperty::Scale, _) => return !turned,
        (IxAnimProperty::Translation | IxAnimProperty::Rotation, Some(_)) => return false,
        _ => return true,
    };
    for key in &mut track.keys {
        if let IxPropertyValue::Numbers(v) = &mut key.value
            && let Ok(a) = <[f64; 3]>::try_from(v.as_slice())
        {
            *v = map(b, a).to_vec();
        }
        if let Ok(a) = <[f64; 3]>::try_from(key.tangents.as_slice()) {
            key.tangents = map(b, a).to_vec();
        }
    }
    true
}

/// Applies `f` to every number of the track's keys and slopes.
fn each_number(track: &mut IxPropertyTrack, f: impl Fn(f64) -> f64) {
    for key in &mut track.keys {
        if let IxPropertyValue::Numbers(v) = &mut key.value {
            v.iter_mut().for_each(|x| *x = f(*x));
        }
        key.tangents.iter_mut().for_each(|x| *x = f(*x));
    }
}

/// Rigs name axes and literal positions in the source's space, which this pass doesn't convert.
fn report_rigs(doc: &mut IxDocument) {
    for r in &doc.rigs {
        doc.report.push(crate::report::ReportEntry::new(
            crate::report::Severity::Approximated,
            crate::report::ReportCategory::Animation,
            crate::report::SourceRef {
                file: String::new(),
                object: r.id.to_string(),
                property_path: String::new(),
            },
            "coordinate_system",
            "the rig's axes and literal positions stay in the source's coordinate system",
        ));
    }
}

/// Rotations must be non-zero and finite (they are normalized, not trusted).
fn check_rotations(doc: &IxDocument) -> Result<(), IxError> {
    let nodes = doc.scenes.iter().flat_map(|s| &s.nodes).chain(
        doc.prefabs
            .iter()
            .flat_map(|p| p.nodes.iter().chain(&p.added_nodes)),
    );
    for n in nodes {
        let q = DQuat::from_array(n.transform.rotation);
        if !(q.is_finite() && q.length_squared() > 1e-12) {
            return Err(IxError::Invalid {
                at: format!("node {}", n.id),
                problem: format!(
                    "rotation {:?} is not a usable quaternion",
                    n.transform.rotation
                ),
            });
        }
    }
    Ok(())
}

fn node(b: &Basis, n: &mut IxNode) {
    n.transform = b.trs(&n.transform);
    n.components.iter_mut().for_each(|c| component(b, c));
    if let Some(instance) = &mut n.prefab_instance {
        instance.added_nodes.iter_mut().for_each(|a| node(b, a));
        instance
            .overrides
            .iter_mut()
            .for_each(|o| override_value(b, o));
    }
}

fn component(b: &Basis, c: &mut IxComponent) {
    match c {
        IxComponent::InstancedMesh { instances, .. } => {
            instances.iter_mut().for_each(|t| *t = b.trs(t));
        }
        IxComponent::Light(light) => match &mut light.kind {
            IxLightKind::Directional => {}
            IxLightKind::Point { range } | IxLightKind::Spot { range, .. } => {
                *range = b.length(*range);
            }
        },
        IxComponent::Camera(camera) => camera_lengths(b, camera),
        IxComponent::Collider(collider) => collider_shape(b, collider),
        IxComponent::Terrain(terrain) => terrain_lengths(b, terrain),
        IxComponent::AudioSource {
            min_distance,
            max_distance,
            ..
        } => {
            for d in [min_distance, max_distance].into_iter().flatten() {
                *d = b.length(*d);
            }
        }
        IxComponent::NavVolume(v) => nav_volume(b, v),
        IxComponent::NavArea(a) => a.half_extents = half_extents(b, a.half_extents),
        IxComponent::CullBounds(c) => cull_bounds(b, c),
        IxComponent::NavAgent(a) => {
            for l in [
                &mut a.radius,
                &mut a.height,
                &mut a.max_speed,
                &mut a.path_desired_distance,
                &mut a.target_desired_distance,
                &mut a.path_max_distance,
            ] {
                *l = b.length(*l);
            }
        }
        IxComponent::Particles(p) => particles(b, p),
        IxComponent::ParticleSystem(s) => s.emitters.iter_mut().for_each(|p| particles(b, p)),
        IxComponent::Environment(e) => environment(b, e),
        IxComponent::FogVolume(v) => v.size = b.sizes(v.size).map(|l| b.length(l)),
        IxComponent::Decal(d) => {
            d.size = b.sizes(d.size).map(|l| b.length(l));
            for l in d.distance_fade.iter_mut().flatten() {
                *l = b.length(*l);
            }
        }
        IxComponent::SkinnedMesh { binds, .. } => {
            for m in binds.iter_mut().filter_map(|j| j.inverse_bind.as_mut()) {
                *m = b.conjugate(m);
            }
        }
        IxComponent::Billboard(s) => {
            s.size = s.size.map(|l| b.length(l));
            s.draw.offset = s.draw.offset.map(|l| b.length(l));
        }
        IxComponent::Text3d(t) => {
            t.size = b.length(t.size);
            t.draw.offset = t.draw.offset.map(|l| b.length(l));
        }
        IxComponent::RigidBody(body) => body_axes(b, body),
        IxComponent::MeshRenderer { .. }
        | IxComponent::OverlapEvents(_)
        | IxComponent::Animator(_)
        | IxComponent::Script(_)
        | IxComponent::Ui(_)
        | IxComponent::MaterialParams(_)
        | IxComponent::Timer(_)
        | IxComponent::PauseMode(_)
        | IxComponent::MaterialOverlay { .. }
        | IxComponent::BoneAttachment(_)
        | IxComponent::SignalLinks(_)
        | IxComponent::Meta(_)
        | IxComponent::Unknown { .. } => {}
    }
}

fn half_extents(b: &Basis, h: [f64; 3]) -> [f64; 3] {
    b.sizes(h).map(|l| b.length(l))
}

/// A node's culling bounds: the margin a length, the custom box's corners turned and re-sorted.
fn cull_bounds(b: &Basis, c: &mut IxCullBounds) {
    c.margin = b.length(c.margin);
    if let Some([lo, hi]) = c.custom {
        let (p, q) = (
            DVec3::from_array(b.point(lo)),
            DVec3::from_array(b.point(hi)),
        );
        c.custom = Some([p.min(q).to_array(), p.max(q).to_array()]);
    }
}

fn nav_volume(b: &Basis, v: &mut IxNavVolume) {
    v.half_extents = half_extents(b, v.half_extents);
    if let Some(baked) = &mut v.baked {
        for p in &mut baked.vertices {
            *p = b.point(*p);
        }
    }
    for l in [
        &mut v.agent_radius,
        &mut v.agent_height,
        &mut v.agent_max_climb,
        &mut v.cell_size,
        &mut v.cell_height,
    ] {
        *l = b.length(*l);
    }
}

/// A direction: turned by the axes, never scaled.
fn direction(b: &Basis, d: [f64; 3]) -> [f64; 3] {
    (b.axes * DVec3::from_array(d)).to_array()
}

fn particles(b: &Basis, p: &mut IxParticles) {
    if let Some(bounds) = &mut p.bounds {
        let lo = DVec3::from_array(b.point([bounds[0], bounds[1], bounds[2]]));
        let hi = DVec3::from_array(b.point([bounds[3], bounds[4], bounds[5]]));
        let (min, max) = (lo.min(hi), lo.max(hi));
        *bounds = [min.x, min.y, min.z, max.x, max.y, max.z];
    }
    match &mut p.emission {
        IxEmission::Point { offset } => *offset = b.point(*offset),
        IxEmission::Sphere { offset, radius, .. } => {
            *offset = b.point(*offset);
            *radius = b.length(*radius);
        }
        IxEmission::Box {
            offset,
            half_extents: h,
        } => {
            *offset = b.point(*offset);
            *h = half_extents(b, *h);
        }
        IxEmission::Ring {
            offset,
            axis,
            radius,
            inner_radius,
            height,
            ..
        } => {
            *offset = b.point(*offset);
            *axis = direction(b, *axis);
            *radius = b.length(*radius);
            *inner_radius = b.length(*inner_radius);
            *height = b.length(*height);
        }
        IxEmission::Torus {
            offset,
            axis,
            radius,
            tube_radius,
            ..
        } => {
            *offset = b.point(*offset);
            *axis = direction(b, *axis);
            *radius = b.length(*radius);
            *tube_radius = b.length(*tube_radius);
        }
    }
    if let Some(s) = &mut p.emission_scale {
        *s = direction(b, *s).map(f64::abs);
    }
    p.direction = direction(b, p.direction);
    p.speed = p.speed.map(|s| b.length(s));
    p.gravity = b.point(p.gravity);
    p.damping = p.damping.map(|d| b.length(d));
    p.size = p.size.map(|s| b.length(s));
    if let Some(t) = &mut p.turbulence {
        // A steering push is per second: no length in it.
        if !t.steer {
            t.strength = b.length(t.strength);
        }
        t.scale = b.length(t.scale);
        t.speed = b.point(t.speed);
    }
    p.radial_speed = p.radial_speed.map(|s| b.length(s));
    p.velocity_pivot = b.point(p.velocity_pivot);
    for key in &mut p.speed_limit {
        key[1] = b.length(key[1]);
    }
    nova_lengths(b, p);
}

/// The 1.27 additions: velocities, forces and the soft-fade distance.
fn nova_lengths(b: &Basis, p: &mut IxParticles) {
    if let Some([lo, hi]) = &mut p.velocity_box {
        let (a, c) = (
            DVec3::from_array(b.point(*lo)),
            DVec3::from_array(b.point(*hi)),
        );
        (*lo, *hi) = (a.min(c).to_array(), a.max(c).to_array());
    }
    if let Some(v) = &mut p.velocity_from {
        v.origin = b.point(v.origin);
        v.speed = v.speed.map(|s| b.length(s));
    }
    if let Some(axis) = &mut p.facing_axis {
        *axis = direction(b, *axis);
    }
    p.soft_fade = b.length(p.soft_fade);
    for f in &mut p.forces {
        force(b, f);
    }
    pose_lengths(b, p);
}

/// The 1.36 additions: custom facing, mesh pose, velocity scale and orbit.
fn pose_lengths(b: &Basis, p: &mut IxParticles) {
    if let Some([up, normal]) = &mut p.facing_custom {
        (*up, *normal) = (direction(b, *up), direction(b, *normal));
    }
    if let Some(pose) = &mut p.mesh_pose {
        pose.rotation = b.rotation(pose.rotation);
        pose.scale = b.sizes(pose.scale);
        pose.spin_axis = direction(b, pose.spin_axis);
    }
    if let Some(v) = &mut p.velocity_scale {
        v.scale = b.sizes(v.scale);
    }
    if let Some(o) = &mut p.orbit {
        o.center = b.point(o.center);
        o.radius = b.length(o.radius);
        o.x_axis = direction(b, o.x_axis);
        o.y_axis = direction(b, o.y_axis);
    }
}

fn force(b: &Basis, f: &mut IxParticleForce) {
    match f {
        IxParticleForce::Vortex {
            center,
            axis,
            strength,
            pull,
        } => {
            *center = b.point(*center);
            *axis = direction(b, *axis);
            *strength = b.length(*strength);
            *pull = b.length(*pull);
        }
        IxParticleForce::Attractor {
            target,
            strength,
            radius,
        } => {
            *target = b.point(*target);
            *strength = b.length(*strength);
            *radius = b.length(*radius);
        }
        IxParticleForce::Plane { origin, normal, .. } => {
            *origin = b.point(*origin);
            *normal = direction(b, *normal);
        }
        IxParticleForce::SceneDepth { thickness, .. } => {
            *thickness = b.length(*thickness);
        }
    }
}

fn environment(b: &Basis, e: &mut IxEnvironment) {
    if let Some(fog) = &mut e.fog {
        fog.density /= b.scale;
        fog.height_falloff /= b.scale;
        fog.base_height = b.length(fog.base_height);
    }
    if let Some(post) = &mut e.post {
        post_lengths(b, post);
    }
}

fn post_lengths(b: &Basis, post: &mut crate::model::IxPost) {
    if let Some(d) = &mut post.depth_of_field.focus_distance {
        *d = b.length(*d);
    }
}

fn camera_lengths(b: &Basis, camera: &mut IxCamera) {
    if let Some(post) = &mut camera.post {
        post_lengths(b, post);
    }
    match &mut camera.projection {
        IxProjection::Perspective { near, far, .. } => {
            *near = b.length(*near);
            *far = b.length(*far);
        }
        IxProjection::Orthographic { height, near, far } => {
            *height = b.length(*height);
            *near = b.length(*near);
            *far = b.length(*far);
        }
    }
}

/// A mesh in engine space: a primitive is built first (its layout follows the document's axes).
fn mesh(b: &Basis, m: &mut IxMesh) {
    if let IxMeshGeometry::Primitive { shape, flip_faces } = &m.geometry {
        let Ok(mut data) = shape.build() else {
            return;
        };
        if *flip_faces {
            concordia_assets::flip_faces(&mut data);
        }
        m.geometry = IxMeshGeometry::Surfaces(vec![IxMeshSurface {
            positions: data.positions,
            normals: data.normals,
            uv0: data.uv0,
            indices: data.indices,
            ..IxMeshSurface::default()
        }]);
    }
    if let IxMeshGeometry::Surfaces(surfaces) = &mut m.geometry {
        surfaces.iter_mut().for_each(|s| mesh_surface(b, s));
    }
}

fn mesh_surface(b: &Basis, s: &mut IxMeshSurface) {
    let turn = |v: [f32; 3]| {
        (b.axes * DVec3::from_array(v.map(f64::from)))
            .as_vec3()
            .to_array()
    };
    for p in &mut s.positions {
        *p = b.point(p.map(f64::from)).map(|c| c as f32);
    }
    for n in &mut s.normals {
        *n = turn(*n);
    }
    let mirror = b.axes.determinant() < 0.0;
    for t in &mut s.tangents {
        let [x, y, z] = turn([t[0], t[1], t[2]]);
        *t = [x, y, z, if mirror { -t[3] } else { t[3] }];
    }
    // A mirroring basis turns counter-clockwise into clockwise.
    if mirror {
        for tri in s.indices.as_chunks_mut::<3>().0 {
            tri.swap(1, 2);
        }
    }
}

fn collider_shape(b: &Basis, collider: &mut IxCollider) {
    collider.offset = b.point(collider.offset);
    if collider.rotation != crate::model::IDENTITY_ROTATION {
        collider.rotation = b.rotation(collider.rotation);
    }
    match &mut collider.shape {
        IxShape::Box { half_extents } => {
            *half_extents = b.sizes(*half_extents).map(|h| b.length(h));
        }
        IxShape::Sphere { radius } => *radius = b.length(*radius),
        IxShape::Capsule {
            radius,
            half_height,
            axis,
        } => {
            *radius = b.length(*radius);
            *half_height = b.length(*half_height);
            *axis = b.shape_axis(*axis);
        }
        IxShape::Cylinder {
            radius,
            half_height,
            axis,
        } => {
            *radius = b.length(*radius);
            *half_height = b.length(*half_height);
            *axis = b.shape_axis(*axis);
        }
        IxShape::ConvexPoints { points } => {
            for p in points.iter_mut() {
                *p = b.point(*p);
            }
        }
        IxShape::Triangles { vertices, indices } => {
            for v in vertices.iter_mut() {
                *v = b.point(*v);
            }
            // A mirroring basis turns counter-clockwise into clockwise.
            if b.axes.determinant() < 0.0 {
                for t in indices.iter_mut() {
                    t.swap(1, 2);
                }
            }
        }
        IxShape::ConvexMesh { .. } | IxShape::TriMesh { .. } | IxShape::Heightfield { .. } => {}
    }
}

/// A body's locked axes permuted with the axes, and its inertia in kg m² (since 1.54).
fn body_axes(b: &Basis, body: &mut crate::model::IxBody) {
    let permute = |axes: [bool; 3]| b.sizes(axes.map(f64::from)).map(|v| v > 0.5);
    body.lock_translation = permute(body.lock_translation);
    body.lock_rotation = permute(body.lock_rotation);
    if let Some(i) = &mut body.inertia {
        *i = b.sizes(*i).map(|v| b.length(b.length(v)));
    }
}

fn terrain_lengths(b: &Basis, terrain: &mut IxTerrain) {
    terrain.size = terrain.size.map(|l| b.length(l));
    terrain.height_scale = b.length(terrain.height_scale);
    terrain.height_base = b.length(terrain.height_base);
    terrain.axes = terrain.axes.map(|axes| axes.map(|a| b.axis(a)));
    for layer in &mut terrain.layers {
        layer.tile_size = layer.tile_size.map(|l| b.length(l));
    }
}

/// Transform overrides carry source-space values too.
fn override_value(b: &Basis, o: &mut IxOverride) {
    property(b, &o.property_path, &mut o.value);
}

/// Trace samples of transform properties are source-space values like overrides.
fn trace(b: &Basis, t: &mut IxBehaviorTrace) {
    for sample in t.frames.iter_mut().flat_map(|f| &mut f.samples) {
        property(b, &sample.property_path, &mut sample.value);
    }
}

/// Converts a node property value at `path` (transform paths; others are not spatial).
fn property(b: &Basis, path: &str, value: &mut serde_json::Value) {
    let v = value.clone();
    let converted = match path {
        "transform" => serde_json::from_value::<IxTrs>(v)
            .ok()
            .and_then(|t| serde_json::to_value(b.trs(&t)).ok()),
        "transform.translation" => serde_json::from_value::<[f64; 3]>(v)
            .ok()
            .map(|p| serde_json::json!(b.point(p))),
        "transform.rotation" => serde_json::from_value::<[f64; 4]>(v)
            .ok()
            .map(|q| serde_json::json!(b.rotation(q))),
        "transform.scale" => serde_json::from_value::<[f64; 3]>(v)
            .ok()
            .map(|s| serde_json::json!(b.sizes(s))),
        _ => None,
    };
    if let Some(converted) = converted {
        *value = converted;
    }
}
