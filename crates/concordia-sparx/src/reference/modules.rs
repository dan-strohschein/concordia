//! One Rust mirror per built-in module, in `f32`, with the Slang's math and random streams.
//!
//! A mirror sees what its generated Slang structs would hold: [`run_module`] fills its reads,
//! writes (inout: the particle's current values) and parameters (defaults, then the effect's
//! arguments) from the descriptor, so touching an undeclared name is an error here as it is a
//! compile error there.

use std::collections::BTreeMap;

use crate::contract::{ALIVE, COLLIDED};
use crate::format::{AttrType, Value};
use crate::interface::{
    InterfaceMirror, MirrorSet, SceneDepthInterface, SceneDepthMirror, SceneSdfInterface,
    SceneSdfMirror, TransformInterface, TransformMirror,
};
use crate::module::{ModuleDescriptor, builtin_module, read_module};
use crate::reference::random::{RandomKey, sparx_random};

/// A problem running a mirror.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ReferenceError {
    /// No built-in module or mirror has this name.
    #[error("no built-in module `{module}` with a CPU mirror")]
    NoModule {
        /// The name asked for.
        module: String,
    },
    /// A built-in's descriptor doesn't read (a bug in the library).
    #[error("the `{module}` descriptor is invalid: {reason}")]
    Descriptor {
        /// The module.
        module: String,
        /// Why.
        reason: String,
    },
    /// A name the module's structs don't hold.
    #[error("`{name}` is not declared by this module")]
    Undeclared {
        /// The name.
        name: String,
    },
    /// The particle lacks an attribute the module reads.
    #[error("the particle has no `{name}` for this module to read")]
    Missing {
        /// The attribute.
        name: String,
    },
    /// An argument names no parameter of the module.
    #[error("`{name}` is not a parameter of this module")]
    UnknownArgument {
        /// The argument.
        name: String,
    },
    /// Something the reference simulator can't run (a project module's code, a `Curve`
    /// argument, a bad step) or an effect it can't lay out.
    #[error("the reference can't simulate {what}")]
    Unsupported {
        /// What.
        what: String,
    },
    /// The context lacks a data interface's mirror the module uses.
    #[error("no CPU mirror of the `{name}` data interface was given")]
    NoInterface {
        /// The interface.
        name: String,
    },
    /// A value of the wrong type.
    #[error("`{name}` is {found:?}, not {expected:?}")]
    Type {
        /// The attribute or parameter.
        name: String,
        /// The declared type.
        expected: AttrType,
        /// The type given.
        found: AttrType,
    },
}

/// Named, typed values: a mirror's reads, writes or parameters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slots(BTreeMap<String, Value>);

impl Slots {
    /// The value of `name`.
    pub fn get(&self, name: &str) -> Result<Value, ReferenceError> {
        self.0
            .get(name)
            .copied()
            .ok_or_else(|| ReferenceError::Undeclared {
                name: name.to_owned(),
            })
    }

    /// `name` as an `F32`.
    pub fn f32(&self, name: &str) -> Result<f32, ReferenceError> {
        match self.get(name)? {
            Value::F32(v) => Ok(v),
            other => Err(mismatch(name, AttrType::F32, other)),
        }
    }

    /// `name` as a `Float2`.
    pub fn float2(&self, name: &str) -> Result<[f32; 2], ReferenceError> {
        match self.get(name)? {
            Value::Float2(v) => Ok(v),
            other => Err(mismatch(name, AttrType::Float2, other)),
        }
    }

    /// `name` as a `Float3`.
    pub fn float3(&self, name: &str) -> Result<[f32; 3], ReferenceError> {
        match self.get(name)? {
            Value::Float3(v) => Ok(v),
            other => Err(mismatch(name, AttrType::Float3, other)),
        }
    }

    /// `name` as a `Float4`.
    pub fn float4(&self, name: &str) -> Result<[f32; 4], ReferenceError> {
        match self.get(name)? {
            Value::Float4(v) => Ok(v),
            other => Err(mismatch(name, AttrType::Float4, other)),
        }
    }

    /// `name` as a `U32`.
    pub fn u32(&self, name: &str) -> Result<u32, ReferenceError> {
        match self.get(name)? {
            Value::U32(v) => Ok(v),
            other => Err(mismatch(name, AttrType::U32, other)),
        }
    }

    /// Sets a declared `name` to a value of its type.
    pub fn set(&mut self, name: &str, value: Value) -> Result<(), ReferenceError> {
        let slot = self
            .0
            .get_mut(name)
            .ok_or_else(|| ReferenceError::Undeclared {
                name: name.to_owned(),
            })?;
        if slot.ty() != value.ty() {
            return Err(mismatch(name, slot.ty(), value));
        }
        *slot = value;
        Ok(())
    }

    /// Every value, by name.
    pub fn values(&self) -> &BTreeMap<String, Value> {
        &self.0
    }
}

fn mismatch(name: &str, expected: AttrType, found: Value) -> ReferenceError {
    ReferenceError::Type {
        name: name.to_owned(),
        expected,
        found: found.ty(),
    }
}

/// What a mirror sees of `SparxCtx`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MirrorCtx<'a> {
    /// The tick's step in seconds.
    pub dt: f32,
    /// The emitter instance's age in seconds.
    pub emitter_age: f32,
    /// The particle's random key (its module index set per module).
    pub random: RandomKey,
    /// The data interfaces' CPU mirrors for this instance (`InterfaceRegistry::mirrors`).
    pub interfaces: Option<&'a MirrorSet>,
}

impl MirrorCtx<'_> {
    /// `sparx_random(ctx, stream)`.
    pub fn random(&self, stream: u32) -> f32 {
        sparx_random(&self.random, stream)
    }

    /// The CPU mirror of interface `name`, as `T`.
    pub fn interface<T: InterfaceMirror>(&self, name: &str) -> Result<&T, ReferenceError> {
        self.interfaces
            .and_then(|set| set.get::<T>(name))
            .ok_or_else(|| ReferenceError::NoInterface {
                name: name.to_owned(),
            })
    }
}

/// A mirror's body: reads, inout writes, parameters and the context.
pub type MirrorFn = fn(&Slots, &mut Slots, &Slots, &MirrorCtx) -> Result<(), ReferenceError>;

/// The Rust mirror of one built-in module.
#[derive(Debug, Clone, Copy)]
pub struct ModuleMirror {
    /// The built-in's name.
    pub name: &'static str,
    /// Its body.
    pub run: MirrorFn,
}

/// Every mirror, by name (the same names as `BUILTIN_MODULES`).
pub const MODULE_MIRRORS: &[ModuleMirror] = &[
    ModuleMirror {
        name: "collide_depth",
        run: collide_depth,
    },
    ModuleMirror {
        name: "collide_plane",
        run: collide_plane,
    },
    ModuleMirror {
        name: "collide_sdf",
        run: collide_sdf,
    },
    ModuleMirror {
        name: "color_over_life",
        run: color_over_life,
    },
    ModuleMirror {
        name: "curl_noise_force",
        run: curl_noise_force,
    },
    ModuleMirror {
        name: "drag",
        run: drag,
    },
    ModuleMirror {
        name: "dynamic_parameter",
        run: dynamic_parameter,
    },
    ModuleMirror {
        name: "flipbook_frame",
        run: flipbook_frame,
    },
    ModuleMirror {
        name: "gravity",
        run: gravity,
    },
    ModuleMirror {
        name: "inherit_motion",
        run: inherit_motion,
    },
    ModuleMirror {
        name: "inherit_velocity",
        run: inherit_velocity,
    },
    ModuleMirror {
        name: "follow_emitter",
        run: follow_emitter,
    },
    ModuleMirror {
        name: "init_color",
        run: init_color,
    },
    ModuleMirror {
        name: "init_frame",
        run: init_frame,
    },
    ModuleMirror {
        name: "init_lifetime",
        run: init_lifetime,
    },
    ModuleMirror {
        name: "init_rotation",
        run: init_rotation,
    },
    ModuleMirror {
        name: "init_size",
        run: init_size,
    },
    ModuleMirror {
        name: "init_velocity_box",
        run: init_velocity_box,
    },
    ModuleMirror {
        name: "init_velocity_cone",
        run: init_velocity_cone,
    },
    ModuleMirror {
        name: "init_velocity_from_point",
        run: init_velocity_from_point,
    },
    ModuleMirror {
        name: "keep_velocity",
        run: keep_velocity,
    },
    ModuleMirror {
        name: "kill_by_age",
        run: kill_by_age,
    },
    ModuleMirror {
        name: "kill_in_box",
        run: kill_in_box,
    },
    ModuleMirror {
        name: "limit_speed",
        run: limit_speed,
    },
    ModuleMirror {
        name: "orbit",
        run: orbit,
    },
    ModuleMirror {
        name: "point_attractor",
        run: point_attractor,
    },
    ModuleMirror {
        name: "radial_velocity",
        run: radial_velocity,
    },
    ModuleMirror {
        name: "rotate",
        run: rotate,
    },
    ModuleMirror {
        name: "scale_color",
        run: scale_color,
    },
    ModuleMirror {
        name: "scale_size",
        run: scale_size,
    },
    ModuleMirror {
        name: "scale_velocity",
        run: scale_velocity,
    },
    ModuleMirror {
        name: "size_over_life",
        run: size_over_life,
    },
    ModuleMirror {
        name: "spawn_box",
        run: spawn_box,
    },
    ModuleMirror {
        name: "spawn_cone",
        run: spawn_cone,
    },
    ModuleMirror {
        name: "spawn_point",
        run: spawn_point,
    },
    ModuleMirror {
        name: "spawn_ring",
        run: spawn_ring,
    },
    ModuleMirror {
        name: "spawn_sphere",
        run: spawn_sphere,
    },
    ModuleMirror {
        name: "spawn_torus",
        run: spawn_torus,
    },
    ModuleMirror {
        name: "vortex_force",
        run: vortex_force,
    },
];

/// The mirror of the built-in `name`, if any.
pub fn module_mirror(name: &str) -> Option<&'static ModuleMirror> {
    MODULE_MIRRORS.iter().find(|m| m.name == name)
}

/// Runs the built-in `name`'s mirror on `particle` with the effect's `args`.
pub fn run_builtin(
    name: &str,
    particle: &mut BTreeMap<String, Value>,
    args: &BTreeMap<String, Value>,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let no_module = || ReferenceError::NoModule {
        module: name.to_owned(),
    };
    let builtin = builtin_module(&format!("{}{name}", crate::module::BUILTIN_PREFIX))
        .ok_or_else(no_module)?;
    let mirror = module_mirror(name).ok_or_else(no_module)?;
    let descriptor = read_module(builtin.descriptor).map_err(|e| ReferenceError::Descriptor {
        module: name.to_owned(),
        reason: format!("{e:?}"),
    })?;
    run_module(&descriptor, mirror, particle, args, ctx)
}

/// Runs `mirror` on `particle` as `descriptor` declares it, then stores its writes.
pub fn run_module(
    descriptor: &ModuleDescriptor,
    mirror: &ModuleMirror,
    particle: &mut BTreeMap<String, Value>,
    args: &BTreeMap<String, Value>,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let reads = read_slots(descriptor, particle)?;
    let mut writes = write_slots(descriptor, particle)?;
    let params = param_slots(descriptor, args)?;
    (mirror.run)(&reads, &mut writes, &params, ctx)?;
    particle.extend(writes.0);
    Ok(())
}

fn read_slots(
    descriptor: &ModuleDescriptor,
    particle: &BTreeMap<String, Value>,
) -> Result<Slots, ReferenceError> {
    let mut slots = BTreeMap::new();
    for (name, ty) in &descriptor.reads {
        let value = *particle
            .get(name)
            .ok_or_else(|| ReferenceError::Missing { name: name.clone() })?;
        typed(name, *ty, value)?;
        slots.insert(name.clone(), value);
    }
    Ok(Slots(slots))
}

/// Writes start as the particle's current values (inout); the alive flag starts set.
fn write_slots(
    descriptor: &ModuleDescriptor,
    particle: &BTreeMap<String, Value>,
) -> Result<Slots, ReferenceError> {
    let mut slots = BTreeMap::new();
    for (name, ty) in &descriptor.writes {
        let value = match particle.get(name) {
            Some(value) => *value,
            None if name == ALIVE => Value::U32(1),
            None => zero(*ty),
        };
        typed(name, *ty, value)?;
        slots.insert(name.clone(), value);
    }
    Ok(Slots(slots))
}

fn param_slots(
    descriptor: &ModuleDescriptor,
    args: &BTreeMap<String, Value>,
) -> Result<Slots, ReferenceError> {
    let mut slots: BTreeMap<String, Value> = descriptor
        .params
        .iter()
        .map(|(name, param)| (name.clone(), param.default))
        .collect();
    for (name, value) in args {
        let param = descriptor
            .params
            .get(name)
            .ok_or_else(|| ReferenceError::UnknownArgument { name: name.clone() })?;
        typed(name, param.ty, *value)?;
        slots.insert(name.clone(), *value);
    }
    Ok(Slots(slots))
}

fn typed(name: &str, ty: AttrType, value: Value) -> Result<(), ReferenceError> {
    match value.ty() == ty {
        true => Ok(()),
        false => Err(mismatch(name, ty, value)),
    }
}

fn zero(ty: AttrType) -> Value {
    match ty {
        AttrType::F32 => Value::F32(0.0),
        AttrType::Float2 => Value::Float2([0.0; 2]),
        AttrType::Float3 => Value::Float3([0.0; 3]),
        AttrType::Float4 => Value::Float4([0.0; 4]),
        AttrType::U32 => Value::U32(0),
        AttrType::I32 => Value::I32(0),
    }
}

/// The Slang's `6.28318530718`, which rounds to this `f32`.
const TWO_PI: f32 = std::f32::consts::TAU;

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn mul(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// `a / |a|`, or +Y when `a` is (nearly) zero.
fn unit_or_up(a: [f32; 3]) -> [f32; 3] {
    unit_or(a, [0.0, 1.0, 0.0])
}

/// `a` normalized, else `fallback` when it is (nearly) zero.
fn unit_or(a: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let len = length(a);
    match len > 1e-6 {
        true => scale(a, 1.0 / len),
        false => fallback,
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn saturate(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// `saturate(age / max(lifetime, 1e-6))`.
fn life_fraction(r: &Slots) -> Result<f32, ReferenceError> {
    Ok(saturate(r.f32("age")? / r.f32("lifetime")?.max(1e-6)))
}

fn spawn_point(_: &Slots, w: &mut Slots, p: &Slots, _: &MirrorCtx) -> Result<(), ReferenceError> {
    w.set("position", Value::Float3(p.float3("location")?))
}

fn spawn_box(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let u = [ctx.random(0), ctx.random(1), ctx.random(2)];
    let unit = u.map(|x| 2.0 * x - 1.0);
    let position = add(p.float3("center")?, mul(unit, p.float3("extent")?));
    w.set("position", Value::Float3(position))
}

fn spawn_sphere(
    _: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let radius = p.f32("radius")?;
    let reach = match p.u32("surface")? != 0 {
        true => radius,
        false => radius * ctx.random(2).powf(1.0 / 3.0),
    };
    let coverage = p.float2("coverage")?;
    let direction = match coverage[0] >= 1.0 && coverage[1] >= 1.0 {
        true => {
            let z = 2.0 * ctx.random(0) - 1.0;
            let phi = TWO_PI * ctx.random(1);
            let ring = (1.0 - z * z).max(0.0).sqrt();
            [ring * phi.cos(), ring * phi.sin(), z]
        }
        false => {
            let h = 1.0 - 2.0 * coverage[1] * ctx.random(0);
            let a = coverage[0] * ctx.random(1) * TWO_PI;
            let ring = (1.0 - h * h).max(0.0).sqrt();
            [a.cos() * ring, h, a.sin() * ring]
        }
    };
    let offset = mul(scale(direction, reach), p.float3("scale")?);
    w.set("position", Value::Float3(add(p.float3("center")?, offset)))
}

fn spawn_ring(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let n = unit_or(p.float3("axis")?, [0.0, 0.0, 1.0]);
    let (t1, t2) = basis(n);
    let radius = p.f32("radius")?;
    let inner = p.f32("inner_radius")?.min(radius);
    let reach = lerp(inner * inner, radius * radius, ctx.random(0)).sqrt();
    let [start, end] = p.float2("arc")?;
    let phi = TWO_PI * lerp(start, end, ctx.random(1));
    let along = (ctx.random(2) - 0.5) * p.f32("height")?;
    let around = add(scale(t1, phi.cos()), scale(t2, phi.sin()));
    let offset = add(scale(around, reach), scale(n, along));
    let offset = mul(offset, p.float3("scale")?);
    w.set("position", Value::Float3(add(p.float3("center")?, offset)))
}

/// `spawn_torus` (M21 21.94).
fn spawn_torus(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let n = unit_or(p.float3("axis")?, [0.0, 0.0, 1.0]);
    let (t1, t2) = basis(n);
    let [start, end] = p.float2("arc")?;
    let phi = TWO_PI * lerp(start, end, ctx.random(0));
    let tube = TWO_PI * ctx.random(1);
    let reach = p.f32("tube_radius")? * ctx.random(2).sqrt();
    let radial = add(scale(t1, phi.cos()), scale(t2, phi.sin()));
    let offset = add(
        scale(radial, p.f32("radius")? + tube.cos() * reach),
        scale(n, tube.sin() * reach),
    );
    let offset = mul(offset, p.float3("scale")?);
    w.set("position", Value::Float3(add(p.float3("center")?, offset)))
}

fn spawn_cone(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let h = p.f32("height")? * ctx.random(0).powf(1.0 / 3.0);
    let reach = h * p.f32("angle")?.tan() * ctx.random(1).sqrt();
    let phi = TWO_PI * ctx.random(2);
    let offset = [reach * phi.cos(), h, reach * phi.sin()];
    w.set("position", Value::Float3(add(p.float3("apex")?, offset)))
}

fn init_lifetime(
    _: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let lifetime = lerp(p.f32("shortest")?, p.f32("longest")?, ctx.random(3));
    w.set("lifetime", Value::F32(lifetime))
}

fn init_rotation(
    _: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let a = lerp(p.f32("smallest")?, p.f32("largest")?, ctx.random(0));
    w.set("rotation", Value::F32(a - TWO_PI * (a / TWO_PI).floor()))
}

/// Duff et al.'s branchless orthonormal basis around the unit `n` (JCGT 2017), as the prelude's
/// `sparx_basis`.
fn basis(n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let s = if n[2] >= 0.0 { 1.0 } else { -1.0 };
    let a = -1.0 / (s + n[2]);
    let b = n[0] * n[1] * a;
    let t1 = [1.0 + s * n[0] * n[0] * a, s * b, -s * n[0]];
    let t2 = [b, s + n[1] * n[1] * a, -n[1]];
    (t1, t2)
}

fn init_velocity_cone(
    _: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let n = unit_or_up(p.float3("direction")?);
    let (t1, t2) = basis(n);
    let c = 1.0 - ctx.random(0) * (1.0 - p.f32("angle")?.cos());
    let sn = (1.0 - c * c).max(0.0).sqrt();
    let phi = TWO_PI * ctx.random(1);
    let speed = lerp(p.f32("slowest")?, p.f32("fastest")?, ctx.random(2));
    let dir = add(
        add(scale(t1, sn * phi.cos()), scale(t2, sn * phi.sin())),
        scale(n, c),
    );
    w.set("velocity", Value::Float3(scale(dir, speed)))
}

fn inherit_motion(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    _: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let spin = cross(p.float3("angular")?, r.float3("position")?);
    let added = add(p.float3("linear")?, spin);
    w.set("velocity", Value::Float3(add(r.float3("velocity")?, added)))
}

/// `follow_emitter` (M21 21.56): the velocity reaching the emitter's `offset` this step, by
/// `strength`.
fn follow_emitter(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let offset = p.float3("offset")?;
    let target = match p.u32("follow")? != 0 {
        true => ctx
            .interface::<TransformMirror>(TransformInterface::NAME)?
            .point(offset),
        false => offset,
    };
    let v = r.float3("velocity")?;
    let reach = scale(sub(target, r.float3("position")?), 1.0 / ctx.dt.max(1e-4));
    let k = p.f32("strength")?;
    let pulled = std::array::from_fn(|i| v[i] + (reach[i] - v[i]) * k);
    w.set("velocity", Value::Float3(pulled))
}

fn inherit_velocity(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let transform = ctx.interface::<TransformMirror>(TransformInterface::NAME)?;
    let inherited = scale(
        transform.local_vector(transform.velocity()),
        p.f32("factor")?,
    );
    w.set(
        "velocity",
        Value::Float3(add(r.float3("velocity")?, inherited)),
    )
}

/// `v + a * dt`, stored as the new velocity.
fn accelerate(
    r: &Slots,
    w: &mut Slots,
    accel: [f32; 3],
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let velocity = add(r.float3("velocity")?, scale(accel, ctx.dt));
    w.set("velocity", Value::Float3(velocity))
}

fn gravity(r: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    accelerate(r, w, p.float3("acceleration")?, ctx)
}

fn drag(r: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let kept = (-p.f32("coefficient")? * ctx.dt).exp();
    w.set(
        "velocity",
        Value::Float3(scale(r.float3("velocity")?, kept)),
    )
}

/// The gradient of `sin(a . q + phase) + 0.5 sin(b . q + chi)`.
fn wave_gradient(q: [f32; 3], a: [f32; 3], phase: f32, b: [f32; 3], chi: f32) -> [f32; 3] {
    add(
        scale(a, (dot(a, q) + phase).cos()),
        scale(b, 0.5 * (dot(b, q) + chi).cos()),
    )
}

/// Curl noise (Bridson et al. 2007) with the Slang's plane-wave potential.
fn curl_noise_force(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let q = add(
        scale(r.float3("position")?, p.f32("frequency")?),
        scale(p.float3("scroll")?, ctx.emitter_age),
    );
    let gx = wave_gradient(q, [0.0, 1.13, 0.71], 0.0, [1.66, 0.0, 2.74], 1.7);
    let gy = wave_gradient(q, [0.79, 0.0, 1.21], 2.1, [2.58, 1.34, 0.0], 0.4);
    let gz = wave_gradient(q, [1.07, 0.89, 0.0], 4.3, [0.0, 2.82, 1.18], 3.1);
    let curl = [gz[1] - gy[2], gx[2] - gz[0], gy[0] - gx[1]];
    let speed = match p.u32("by_speed")? != 0 {
        true => length(r.float3("velocity")?),
        false => 1.0,
    };
    let push = p.f32("strength")? * p.f32("life_scale")? * speed;
    accelerate(r, w, scale(curl, push), ctx)
}

/// `at` through the emitter's transform when the module's `follow` is set.
fn followed(p: &Slots, ctx: &MirrorCtx, at: [f32; 3]) -> Result<[f32; 3], ReferenceError> {
    match p.u32("follow")? != 0 {
        true => Ok(ctx
            .interface::<TransformMirror>(TransformInterface::NAME)?
            .point(at)),
        false => Ok(at),
    }
}

/// `v` through the emitter's transform when the module's `follow` is set.
fn followed_vector(p: &Slots, ctx: &MirrorCtx, v: [f32; 3]) -> Result<[f32; 3], ReferenceError> {
    match p.u32("follow")? != 0 {
        true => Ok(ctx
            .interface::<TransformMirror>(TransformInterface::NAME)?
            .vector(v)),
        false => Ok(v),
    }
}

fn vortex_force(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let axis = unit_or_up(followed_vector(p, ctx, p.float3("axis")?)?);
    let center = followed(p, ctx, p.float3("center")?)?;
    let offset = sub(r.float3("position")?, center);
    let radial = sub(offset, scale(axis, dot(offset, axis)));
    let d = length(radial);
    let accel = match d > 1e-6 {
        true => {
            let outward = scale(radial, 1.0 / d);
            sub(
                scale(cross(axis, outward), p.f32("strength")?),
                scale(outward, p.f32("pull")?),
            )
        }
        false => [0.0; 3],
    };
    accelerate(r, w, accel, ctx)
}

fn point_attractor(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let to = sub(
        followed(p, ctx, p.float3("target")?)?,
        r.float3("position")?,
    );
    let d = length(to);
    let radius = p.f32("radius")?;
    let falloff = if radius > 0.0 {
        saturate(1.0 - d / radius)
    } else {
        1.0
    };
    let accel = match d > 1e-6 {
        true => scale(to, p.f32("strength")? * falloff / d),
        false => [0.0; 3],
    };
    accelerate(r, w, accel, ctx)
}

fn radial_velocity(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let pivot = match p.u32("follow")? != 0 {
        true => ctx
            .interface::<TransformMirror>(TransformInterface::NAME)?
            .point(p.float3("pivot")?),
        false => p.float3("pivot")?,
    };
    let position = r.float3("position")?;
    let away = sub(position, pivot);
    let d = length(away);
    if d <= 1e-6 {
        return Ok(());
    }
    let step = (p.f32("speed")? * p.f32("scale")? * ctx.dt).max(-d);
    w.set(
        "position",
        Value::Float3(add(position, scale(away, step / d))),
    )
}

fn limit_speed(r: &Slots, w: &mut Slots, p: &Slots, _: &MirrorCtx) -> Result<(), ReferenceError> {
    let velocity = r.float3("velocity")?;
    let speed = length(velocity);
    let limit = p.f32("limit")?.max(0.0);
    match speed > limit {
        true => w.set("velocity", Value::Float3(scale(velocity, limit / speed))),
        false => Ok(()),
    }
}

fn color_over_life(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    _: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let t = life_fraction(r)?;
    let (start, end) = (p.float4("start")?, p.float4("end")?);
    let color = std::array::from_fn(|i| lerp(start[i], end[i], t));
    w.set("color", Value::Float4(color))
}

fn size_over_life(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    _: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let t = life_fraction(r)?;
    let (start, end) = (p.float2("start")?, p.float2("end")?);
    let size = std::array::from_fn(|i| lerp(start[i], end[i], t));
    w.set("size", Value::Float2(size))
}

fn rotate(r: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let a = r.f32("rotation")? + p.f32("rate")? * ctx.dt;
    w.set("rotation", Value::F32(a - TWO_PI * (a / TWO_PI).floor()))
}

fn kill_by_age(r: &Slots, w: &mut Slots, _: &Slots, _: &MirrorCtx) -> Result<(), ReferenceError> {
    if r.f32("age")? >= r.f32("lifetime")? {
        w.set(ALIVE, Value::U32(0))?;
    }
    Ok(())
}

fn kill_in_box(r: &Slots, w: &mut Slots, p: &Slots, _: &MirrorCtx) -> Result<(), ReferenceError> {
    let offset = sub(r.float3("position")?, p.float3("center")?);
    let extent = p.float3("extent")?;
    let inside = (0..3).all(|i| offset[i].abs() <= extent[i]);
    if inside != (p.u32("invert")? != 0) {
        w.set(ALIVE, Value::U32(0))?;
    }
    Ok(())
}

fn collide_plane(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let n = unit_or_up(followed_vector(p, ctx, p.float3("normal")?)?);
    let origin = followed(p, ctx, p.float3("origin")?)?;
    let position = r.float3("position")?;
    let size = r.float2("size")?;
    let reach = p.f32("size_reach")? * size[0].max(size[1]);
    let depth = dot(sub(position, origin), n) - reach;
    if depth >= 0.0 || killed(w, p)? {
        return Ok(());
    }
    w.set("position", Value::Float3(sub(position, scale(n, depth))))?;
    let velocity = r.float3("velocity")?;
    if let Some(v) = bounce(velocity, n, p.f32("restitution")?, p.f32("friction")?) {
        w.set("velocity", Value::Float3(v))?;
    }
    Ok(())
}

fn flipbook_frame(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    _: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let frames = p.u32("frames")?.max(1);
    let rate = p.f32("rate")?;
    let frame = if rate > 0.0 {
        ((r.f32("age")? * rate).floor() as u32) % frames
    } else {
        let passes = p.f32("passes")?;
        let f = (life_fraction(r)? * passes * frames as f32).floor() as u32;
        match passes > 1.0 {
            true => f % frames,
            false => f.min(frames - 1),
        }
    };
    w.set("frame", Value::U32(frame))
}

/// Reflects `v` off a surface of unit normal `n` when it moves into it: the normal part scaled by
/// `restitution`, the tangential part losing `friction` (as `collide_plane`).
fn bounce(v: [f32; 3], n: [f32; 3], restitution: f32, friction: f32) -> Option<[f32; 3]> {
    let vn = dot(v, n);
    (vn < 0.0).then(|| {
        let tangent = sub(v, scale(n, vn));
        sub(scale(tangent, 1.0 - friction), scale(n, restitution * vn))
    })
}

/// A collider's contact: it sets `collided` (M21 21.56: collision events), and with `kill` set
/// (M21 21.53) the touching particle dies; `true` when it did.
fn killed(w: &mut Slots, p: &Slots) -> Result<bool, ReferenceError> {
    w.set(COLLIDED, Value::U32(1))?;
    let kill = p.u32("kill")? != 0;
    if kill {
        w.set(ALIVE, Value::U32(0))?;
    }
    Ok(kill)
}

fn collide_depth(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let depth = ctx.interface::<SceneDepthMirror>(SceneDepthInterface::NAME)?;
    let (pos, vel) = (r.float3("position")?, r.float3("velocity")?);
    let Some((uv, _)) = depth.project(pos) else {
        return Ok(());
    };
    let px = depth.texel(uv);
    let s = depth.surface(px);
    let ray = sub(pos, depth.camera());
    let len = dot(ray, ray).sqrt();
    if len <= 0.0 {
        return Ok(());
    }
    let behind = dot(sub(pos, s), scale(ray, 1.0 / len));
    if !(0.0..=p.f32("thickness")?).contains(&behind) {
        return Ok(());
    }
    let n = depth.normal(px);
    let d = dot(sub(pos, s), n);
    if d >= 0.0 || killed(w, p)? {
        return Ok(());
    }
    w.set("position", Value::Float3(sub(pos, scale(n, d))))?;
    if let Some(v) = bounce(vel, n, p.f32("restitution")?, p.f32("friction")?) {
        w.set("velocity", Value::Float3(v))?;
    }
    Ok(())
}

fn collide_sdf(r: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let sdf = ctx.interface::<SceneSdfMirror>(SceneSdfInterface::NAME)?;
    let (pos, vel) = (r.float3("position")?, r.float3("velocity")?);
    let radius = p.f32("radius")?;
    let d = sdf.distance(pos);
    if d >= radius || killed(w, p)? {
        return Ok(());
    }
    let n = sdf.gradient(pos);
    w.set("position", Value::Float3(add(pos, scale(n, radius - d))))?;
    if let Some(v) = bounce(vel, n, p.f32("restitution")?, p.f32("friction")?) {
        w.set("velocity", Value::Float3(v))?;
    }
    Ok(())
}

fn init_color(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let (low, high) = (p.float4("low")?, p.float4("high")?);
    let t = ctx.random(0);
    let color = Value::Float4(std::array::from_fn(|i| lerp(low[i], high[i], t)));
    w.set("color", color)?;
    w.set("base_color", color)
}

fn init_size(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let (small, large) = (p.float2("smallest")?, p.float2("largest")?);
    let u = ctx.random(0);
    let v = match p.u32("per_axis")? != 0 {
        true => ctx.random(1),
        false => u,
    };
    let size = Value::Float2([lerp(small[0], large[0], u), lerp(small[1], large[1], v)]);
    w.set("size", size)?;
    w.set("base_size", size)
}

fn scale_color(r: &Slots, w: &mut Slots, p: &Slots, _: &MirrorCtx) -> Result<(), ReferenceError> {
    let (base, factor) = (r.float4("base_color")?, p.float4("factor")?);
    w.set(
        "color",
        Value::Float4(std::array::from_fn(|i| base[i] * factor[i])),
    )
}

fn scale_size(r: &Slots, w: &mut Slots, p: &Slots, _: &MirrorCtx) -> Result<(), ReferenceError> {
    let (base, factor) = (r.float2("base_size")?, p.float2("factor")?);
    w.set(
        "size",
        Value::Float2([base[0] * factor[0], base[1] * factor[1]]),
    )
}

fn keep_velocity(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let velocity = r.float3("velocity")?;
    let kept = match p.u32("world")? != 0 {
        true => ctx
            .interface::<TransformMirror>(TransformInterface::NAME)?
            .vector(velocity),
        false => velocity,
    };
    w.set("base_velocity", Value::Float3(kept))
}

fn scale_velocity(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    _: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let (base, factor) = (r.float3("base_velocity")?, p.float3("factor")?);
    w.set(
        "velocity",
        Value::Float3(std::array::from_fn(|i| base[i] * factor[i])),
    )
}

fn orbit(r: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let x = unit_or(p.float3("x_axis")?, [1.0, 0.0, 0.0]);
    let y = unit_or(p.float3("y_axis")?, [0.0, 1.0, 0.0]);
    let a = (p.f32("phase")? + p.f32("rate")? * r.f32("age")?) * TWO_PI;
    let ring = scale(add(scale(x, a.cos()), scale(y, a.sin())), p.f32("radius")?);
    let at = add(p.float3("center")?, ring);
    let at = match p.u32("follow")? != 0 {
        true => ctx
            .interface::<TransformMirror>(TransformInterface::NAME)?
            .point(at),
        false => at,
    };
    w.set("position", Value::Float3(at))?;
    w.set("velocity", Value::Float3([0.0; 3]))
}

fn dynamic_parameter(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    _: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let mut v = p.float4("value")?;
    if p.u32("life_channels")? != 0 {
        let life = r.f32("lifetime")?;
        v[0] = r.f32("rotation")?;
        v[1] = match life > 0.0 {
            true => (r.f32("age")? / life).clamp(0.0, 1.0),
            false => 0.0,
        };
    }
    w.set("dynamic_param", Value::Float4(v))
}

fn init_velocity_box(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let (low, high) = (p.float3("low")?, p.float3("high")?);
    let u = [ctx.random(0), ctx.random(1), ctx.random(2)];
    let added = std::array::from_fn(|i| lerp(low[i], high[i], u[i]));
    w.set("velocity", Value::Float3(add(r.float3("velocity")?, added)))
}

fn init_velocity_from_point(
    r: &Slots,
    w: &mut Slots,
    p: &Slots,
    ctx: &MirrorCtx,
) -> Result<(), ReferenceError> {
    let away = sub(r.float3("position")?, p.float3("origin")?);
    let d = length(away);
    let z = 2.0 * ctx.random(0) - 1.0;
    let phi = TWO_PI * ctx.random(1);
    let ring = (1.0 - z * z).max(0.0).sqrt();
    let dir = match d > 1e-5 {
        true => scale(away, 1.0 / d),
        false => [ring * phi.cos(), ring * phi.sin(), z],
    };
    let speed = lerp(p.f32("slowest")?, p.f32("fastest")?, ctx.random(2));
    w.set(
        "velocity",
        Value::Float3(add(r.float3("velocity")?, scale(dir, speed))),
    )
}

fn init_frame(_: &Slots, w: &mut Slots, p: &Slots, ctx: &MirrorCtx) -> Result<(), ReferenceError> {
    let frames = p.u32("frames")?.max(1);
    let frame = ((ctx.random(0) * frames as f32).floor() as u32).min(frames - 1);
    w.set("frame", Value::U32(frame))
}
