//! The CPU reference's module mirrors and RNG (M11 11.3b), checked against hand-computed values.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use concordia_core::math::{Mat4, Vec3};
use concordia_sparx::format::{AttrType, Value};
use concordia_sparx::interface::{
    DepthImage, FrameData, FrameInputs, InstanceInputs, InterfaceRegistry, MirrorSet,
    SceneDepthInputs, TransformMirror,
};
use concordia_sparx::module::{BUILTIN_MODULES, read_module};
use concordia_sparx::reference::modules::{
    MODULE_MIRRORS, MirrorCtx, ReferenceError, module_mirror, run_builtin,
};
use concordia_sparx::reference::random::{RandomKey, pcg_hash, sparx_random};

mod support;

use support::floor_clipmap;

type Particle = BTreeMap<String, Value>;

fn particle(values: &[(&str, Value)]) -> Particle {
    values
        .iter()
        .map(|(name, value)| ((*name).to_owned(), *value))
        .collect()
}

fn args(values: &[(&str, Value)]) -> BTreeMap<String, Value> {
    particle(values)
}

fn ctx(dt: f32) -> MirrorCtx<'static> {
    MirrorCtx {
        dt,
        emitter_age: 0.0,
        random: RandomKey {
            instance_seed: 0x0123_4567_89ab_cdef,
            id: 42,
            module: 3,
            tick: 600,
        },
        interfaces: None,
    }
}

fn run(name: &str, p: &mut Particle, a: &[(&str, Value)], c: &MirrorCtx) {
    run_builtin(name, p, &args(a), c).unwrap_or_else(|e| panic!("{name}: {e}"));
}

fn f3(p: &Particle, name: &str) -> [f32; 3] {
    match p[name] {
        Value::Float3(v) => v,
        other => panic!("{name} is {other:?}"),
    }
}

fn f1(p: &Particle, name: &str) -> f32 {
    match p[name] {
        Value::F32(v) => v,
        other => panic!("{name} is {other:?}"),
    }
}

fn u1(p: &Particle, name: &str) -> u32 {
    match p[name] {
        Value::U32(v) => v,
        other => panic!("{name} is {other:?}"),
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5 * (1.0 + b.abs())
}

fn assert_close3(got: [f32; 3], want: [f32; 3], what: &str) {
    assert!(
        got.iter().zip(want).all(|(g, w)| close(*g, w)),
        "{what}: got {got:?}, want {want:?}"
    );
}

#[test]
fn every_builtin_module_has_a_cpu_mirror() {
    let builtins: Vec<_> = BUILTIN_MODULES.iter().map(|m| m.name).collect();
    let mirrors: Vec<_> = MODULE_MIRRORS.iter().map(|m| m.name).collect();
    for name in &builtins {
        assert!(module_mirror(name).is_some(), "{name} has a CPU mirror");
    }
    for name in &mirrors {
        assert!(
            builtins.contains(name),
            "the {name} mirror has a built-in module"
        );
    }
    assert_eq!(builtins.len(), mirrors.len());
}

#[test]
fn every_mirror_runs_on_its_declared_attributes_alone() {
    // A particle holding exactly what each module reads: the mirror touches nothing else. The
    // interfaces modules name have mirrors over a floor (depth and distance field).
    let frame = FrameData {
        depth: Some(floor_depth(16)),
        sdf: Some(floor_clipmap()),
        ..FrameData::default()
    };
    let set = interface_mirrors(&["scene_depth", "scene_sdf", "transform"], &frame);
    let mut c = ctx(0.016);
    c.interfaces = Some(&set);
    for module in BUILTIN_MODULES {
        let d = read_module(module.descriptor).expect("valid");
        let mut p: Particle = d.reads.iter().map(|(n, t)| (n.clone(), zero(*t))).collect();
        if let Some(Value::F32(l)) = p.get_mut("lifetime") {
            *l = 1.0;
        }
        run_builtin(module.name, &mut p, &BTreeMap::new(), &c)
            .unwrap_or_else(|e| panic!("{}: {e}", module.name));
        let names: Vec<_> = p.keys().cloned().collect();
        let declared: Vec<_> = d.reads.keys().chain(d.writes.keys()).cloned().collect();
        assert!(
            names.iter().all(|n| declared.contains(n)),
            "{}: {names:?}",
            module.name
        );
        for name in d.writes.keys() {
            assert!(p.contains_key(name), "{} writes {name}", module.name);
        }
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

#[test]
fn mirror_inputs_are_checked_against_the_descriptor() {
    let mut p = particle(&[]);
    let missing = run_builtin("drag", &mut p, &BTreeMap::new(), &ctx(0.1));
    assert!(
        matches!(missing, Err(ReferenceError::Missing { .. })),
        "{missing:?}"
    );
    let mut p = particle(&[("velocity", Value::Float3([1.0, 0.0, 0.0]))]);
    let unknown = run_builtin(
        "drag",
        &mut p,
        &args(&[("strength", Value::F32(1.0))]),
        &ctx(0.1),
    );
    assert!(
        matches!(unknown, Err(ReferenceError::UnknownArgument { .. })),
        "{unknown:?}"
    );
    let typed = run_builtin(
        "drag",
        &mut p,
        &args(&[("coefficient", Value::U32(1))]),
        &ctx(0.1),
    );
    assert!(
        matches!(typed, Err(ReferenceError::Type { .. })),
        "{typed:?}"
    );
    let none = run_builtin("no_such_module", &mut p, &BTreeMap::new(), &ctx(0.1));
    assert!(
        matches!(none, Err(ReferenceError::NoModule { .. })),
        "{none:?}"
    );
}

#[test]
fn sparx_random_matches_the_pcg_hash_known_answers() {
    // Jarzynski and Olano (2020), computed independently.
    assert_eq!(pcg_hash(0), 129_708_002);
    assert_eq!(pcg_hash(1), 2_831_084_092);
    assert_eq!(pcg_hash(0xdead_beef), 1_730_779_506);
    // The key: pcg over (seed low, seed high, id, module, tick, stream), the top 24 bits.
    assert_eq!(
        sparx_random(&RandomKey::default(), 0),
        801_582_109_u32.wrapping_shr(8) as f32 / 16_777_216.0
    );
    let key = ctx(0.0).random;
    assert_eq!(
        sparx_random(&key, 1),
        (4_035_716_672_u32 >> 8) as f32 / 16_777_216.0
    );
    let small = RandomKey {
        instance_seed: 7,
        id: 1,
        module: 0,
        tick: 0,
    };
    assert_eq!(
        sparx_random(&small, 2),
        (1_289_003_585_u32 >> 8) as f32 / 16_777_216.0
    );
    // Every key component changes the stream.
    let base = sparx_random(&key, 0);
    for other in [
        RandomKey {
            instance_seed: key.instance_seed ^ (1 << 40),
            ..key
        },
        RandomKey { id: 43, ..key },
        RandomKey { module: 4, ..key },
        RandomKey { tick: 601, ..key },
    ] {
        assert_ne!(sparx_random(&other, 0), base, "{other:?}");
    }
    assert_ne!(sparx_random(&key, 1), base);
}

#[test]
fn sparx_random_stays_in_the_unit_interval() {
    for id in 0..4096 {
        let key = RandomKey {
            id,
            ..RandomKey::default()
        };
        let x = sparx_random(&key, 0);
        assert!((0.0..1.0).contains(&x), "{x}");
    }
}

#[test]
fn spawn_point_box_and_sphere_place_positions() {
    let c = ctx(0.0);
    let u = |s| c.random(s);
    let mut p = particle(&[]);
    run(
        "spawn_point",
        &mut p,
        &[("location", Value::Float3([1.0, 2.0, 3.0]))],
        &c,
    );
    assert_eq!(f3(&p, "position"), [1.0, 2.0, 3.0]);

    let mut p = particle(&[]);
    let a = [
        ("center", Value::Float3([1.0, 0.0, -1.0])),
        ("extent", Value::Float3([2.0, 0.5, 1.0])),
    ];
    run("spawn_box", &mut p, &a, &c);
    let want = [
        1.0 + (2.0 * u(0) - 1.0) * 2.0,
        (2.0 * u(1) - 1.0) * 0.5,
        -1.0 + (2.0 * u(2) - 1.0),
    ];
    assert_close3(f3(&p, "position"), want, "spawn_box");

    let mut p = particle(&[]);
    run("spawn_sphere", &mut p, &[("radius", Value::F32(2.0))], &c);
    let (z, phi) = (2.0 * u(0) - 1.0, TAU * u(1));
    let ring = (1.0f32 - z * z).sqrt();
    let reach = 2.0 * u(2).cbrt();
    let want = [
        reach * ring * phi.cos(),
        reach * ring * phi.sin(),
        reach * z,
    ];
    assert_close3(f3(&p, "position"), want, "spawn_sphere");
}

/// M21 21.75: a ring spawns along its `arc` of a turn: a quarter turn and three quarters lie
/// opposite each other, and a tenth of a turn stays within that tenth.
#[test]
fn spawn_ring_spawns_along_its_arc() {
    let c = ctx(0.0);
    let at = |arc: [f32; 2]| {
        let mut p = particle(&[]);
        let a = [
            ("axis", Value::Float3([0.0, 1.0, 0.0])),
            ("radius", Value::F32(1.0)),
            ("inner_radius", Value::F32(1.0)),
            ("arc", Value::Float2(arc)),
        ];
        run("spawn_ring", &mut p, &a, &c);
        f3(&p, "position")
    };
    let (a, b) = (at([0.25, 0.25]), at([0.75, 0.75]));
    for i in 0..3 {
        assert!(close(a[i], -b[i]), "opposite: {a:?} {b:?}");
    }
    let (start, within) = (at([0.0, 0.0]), at([0.0, 0.1]));
    let cos = start[0] * within[0] + start[1] * within[1] + start[2] * within[2];
    let turn = cos.clamp(-1.0, 1.0).acos() / std::f32::consts::TAU;
    assert!(turn <= 0.1 + 1e-5, "{turn} of a turn from the arc's start");
}

#[test]
fn spawn_ring_places_positions_in_the_annulus_around_its_axis() {
    let c = ctx(0.0);
    let u = |s| c.random(s);
    let mut p = particle(&[]);
    let a = [
        ("center", Value::Float3([1.0, 2.0, 3.0])),
        ("axis", Value::Float3([0.0, 4.0, 0.0])),
        ("radius", Value::F32(2.0)),
        ("inner_radius", Value::F32(1.0)),
        ("height", Value::F32(0.5)),
    ];
    run("spawn_ring", &mut p, &a, &c);
    let got = f3(&p, "position");
    let reach = (1.0 + (4.0 - 1.0) * u(0)).sqrt();
    let along = (u(2) - 0.5) * 0.5;
    let (dx, dy, dz) = (got[0] - 1.0, got[1] - 2.0, got[2] - 3.0);
    assert!(close(dy, along), "height {dy} != {along}");
    assert!(close((dx * dx + dz * dz).sqrt(), reach), "radius");
    assert!((1.0..=2.0).contains(&reach));

    // A zero axis is +Z; an inner radius past the radius is the radius (a circle).
    let mut p = particle(&[]);
    let a = [
        ("center", Value::Float3([0.0; 3])),
        ("axis", Value::Float3([0.0; 3])),
        ("radius", Value::F32(1.5)),
        ("inner_radius", Value::F32(9.0)),
        ("height", Value::F32(0.0)),
    ];
    run("spawn_ring", &mut p, &a, &c);
    let got = f3(&p, "position");
    assert!(close(got[2], 0.0), "on the plane normal to +Z: {got:?}");
    assert!(
        close((got[0] * got[0] + got[1] * got[1]).sqrt(), 1.5),
        "{got:?}"
    );
}

#[test]
fn spawn_cone_places_positions_inside_the_cone() {
    let c = ctx(0.0);
    let u = |s| c.random(s);
    let mut p = particle(&[]);
    let a = [
        ("apex", Value::Float3([0.0, 1.0, 0.0])),
        ("height", Value::F32(2.0)),
        ("angle", Value::F32(0.5)),
    ];
    run("spawn_cone", &mut p, &a, &c);
    let h = 2.0 * u(0).cbrt();
    let reach = h * 0.5_f32.tan() * u(1).sqrt();
    let phi = TAU * u(2);
    assert_close3(
        f3(&p, "position"),
        [reach * phi.cos(), 1.0 + h, reach * phi.sin()],
        "spawn_cone",
    );
}

#[test]
fn init_lifetime_and_velocity_cone_draw_from_their_ranges() {
    let c = ctx(0.0);
    let u = |s| c.random(s);
    let mut p = particle(&[]);
    run(
        "init_lifetime",
        &mut p,
        &[("shortest", Value::F32(1.0)), ("longest", Value::F32(3.0))],
        &c,
    );
    assert!(close(f1(&p, "lifetime"), 1.0 + 2.0 * u(3)));

    // Straight up (+Y): Duff et al.'s basis for n = (0, 1, 0) is t1 = (1, 0, 0), t2 = (0, 0, -1).
    let mut p = particle(&[]);
    let a = [
        ("angle", Value::F32(0.5)),
        ("slowest", Value::F32(2.0)),
        ("fastest", Value::F32(4.0)),
    ];
    run("init_velocity_cone", &mut p, &a, &c);
    let cos = 1.0 - u(0) * (1.0 - 0.5_f32.cos());
    let sin = (1.0f32 - cos * cos).sqrt();
    let phi = TAU * u(1);
    let speed = 2.0 + 2.0 * u(2);
    let want = [
        speed * sin * phi.cos(),
        speed * cos,
        -speed * sin * phi.sin(),
    ];
    assert_close3(f3(&p, "velocity"), want, "init_velocity_cone");

    // A zero angle fires exactly along the (normalized) direction.
    let mut p = particle(&[]);
    let a = [
        ("direction", Value::Float3([0.0, 0.0, -5.0])),
        ("angle", Value::F32(0.0)),
        ("slowest", Value::F32(3.0)),
        ("fastest", Value::F32(3.0)),
    ];
    run("init_velocity_cone", &mut p, &a, &c);
    assert_close3(f3(&p, "velocity"), [0.0, 0.0, -3.0], "along the axis");
}

/// M11 11.8b follow-up: `inherit_motion` adds a rigid body's velocity at the spawn point,
/// `linear + angular × position`, to what the stack wrote; no random stream.
#[test]
fn inherit_motion_adds_a_rigid_bodys_velocity_at_the_spawn_point() {
    let mut p = particle(&[
        ("position", Value::Float3([1.0, 0.0, 0.5])),
        ("velocity", Value::Float3([0.0, 1.0, 0.0])),
    ]);
    run(
        "inherit_motion",
        &mut p,
        &[
            ("linear", Value::Float3([2.0, 0.0, -1.0])),
            ("angular", Value::Float3([0.0, 0.0, 3.0])),
        ],
        &ctx(0.0),
    );
    // (0, 0, 3) × (1, 0, 0.5) = (0, 3, 0).
    assert_eq!(f3(&p, "velocity"), [2.0, 4.0, -1.0]);
    // The defaults add nothing.
    let mut still = particle(&[
        ("position", Value::Float3([1.0, 0.0, 0.5])),
        ("velocity", Value::Float3([0.0, 1.0, 0.0])),
    ]);
    run("inherit_motion", &mut still, &[], &ctx(0.0));
    assert_eq!(f3(&still, "velocity"), [0.0, 1.0, 0.0]);
}

#[test]
fn inherit_velocity_adds_the_emitters_velocity() {
    // The entity moved from the origin to (1, 0, -2) in the last 0.5 s tick.
    let mut set = MirrorSet::default();
    set.insert(
        "transform",
        Box::new(TransformMirror {
            world: Mat4::from_translation(Vec3::new(1.0, 0.0, -2.0)),
            previous: Mat4::IDENTITY,
            dt: 0.5,
            entities: Vec::new(),
        }),
    );
    let mut c = ctx(0.0);
    c.interfaces = Some(&set);
    let mut p = particle(&[("velocity", Value::Float3([1.0, 1.0, 1.0]))]);
    run(
        "inherit_velocity",
        &mut p,
        &[("factor", Value::F32(0.5))],
        &c,
    );
    assert_eq!(f3(&p, "velocity"), [2.0, 1.0, -1.0]);
    // Without the interface's mirror, the module can't run.
    let mut p = particle(&[("velocity", Value::Float3([1.0, 1.0, 1.0]))]);
    let e = run_builtin("inherit_velocity", &mut p, &BTreeMap::new(), &ctx(0.0)).unwrap_err();
    assert!(
        matches!(e, ReferenceError::NoInterface { ref name } if name == "transform"),
        "{e}"
    );
}

/// M21 21.22: `radial_velocity` moves the position along the line from the pivot, never the
/// velocity; inwards it stops at the pivot, and `follow` places the pivot by the transform.
#[test]
fn radial_velocity_moves_particles_along_the_line_from_the_pivot() {
    let speed = |s: f32, k: f32, follow: u32| {
        [
            ("pivot", Value::Float3([1.0, 0.0, 0.0])),
            ("speed", Value::F32(s)),
            ("scale", Value::F32(k)),
            ("follow", Value::U32(follow)),
        ]
    };
    let start = || {
        particle(&[
            ("position", Value::Float3([1.0, 3.0, 4.0])),
            ("velocity", Value::Float3([7.0, 7.0, 7.0])),
        ])
    };
    // 5 m from the pivot along (0, 0.6, 0.8); 2 m/s × 0.5 for 2 s is 2 m further.
    let mut p = start();
    run("radial_velocity", &mut p, &speed(2.0, 0.5, 0), &ctx(2.0));
    assert_close3(f3(&p, "position"), [1.0, 4.2, 5.6], "outwards");
    assert_eq!(f3(&p, "velocity"), [7.0, 7.0, 7.0], "velocity untouched");
    // Inwards faster than the distance left: stops on the pivot, and stays there.
    let mut p = start();
    run("radial_velocity", &mut p, &speed(-10.0, 1.0, 0), &ctx(1.0));
    assert_close3(f3(&p, "position"), [1.0, 0.0, 0.0], "inwards");
    run("radial_velocity", &mut p, &speed(-10.0, 1.0, 0), &ctx(1.0));
    assert_close3(f3(&p, "position"), [1.0, 0.0, 0.0], "on the pivot");
    // Following the emitter moved by (0, 3, 4): the pivot is (1, 3, 4), so a particle at
    // (1, 3, 6) moves along +Z.
    let mut set = MirrorSet::default();
    set.insert(
        "transform",
        Box::new(TransformMirror {
            world: Mat4::from_translation(Vec3::new(0.0, 3.0, 4.0)),
            previous: Mat4::IDENTITY,
            dt: 0.5,
            entities: Vec::new(),
        }),
    );
    let mut c = ctx(1.0);
    c.interfaces = Some(&set);
    let mut p = particle(&[("position", Value::Float3([1.0, 3.0, 6.0]))]);
    run("radial_velocity", &mut p, &speed(1.5, 1.0, 1), &c);
    assert_close3(f3(&p, "position"), [1.0, 3.0, 7.5], "followed pivot");
}

/// M21 21.22: `limit_speed` scales a faster velocity down to the limit and keeps slower ones.
#[test]
fn limit_speed_caps_the_speed_keeping_the_direction() {
    let mut fast = particle(&[("velocity", Value::Float3([0.0, 6.0, 8.0]))]);
    run(
        "limit_speed",
        &mut fast,
        &[("limit", Value::F32(5.0))],
        &ctx(0.1),
    );
    assert_close3(f3(&fast, "velocity"), [0.0, 3.0, 4.0], "capped");
    let mut slow = particle(&[("velocity", Value::Float3([0.0, 3.0, 0.0]))]);
    run(
        "limit_speed",
        &mut slow,
        &[("limit", Value::F32(5.0))],
        &ctx(0.1),
    );
    assert_eq!(f3(&slow, "velocity"), [0.0, 3.0, 0.0], "kept");
    let mut stopped = particle(&[("velocity", Value::Float3([1.0, 0.0, 0.0]))]);
    run(
        "limit_speed",
        &mut stopped,
        &[("limit", Value::F32(0.0))],
        &ctx(0.1),
    );
    assert_eq!(f3(&stopped, "velocity"), [0.0; 3], "a zero limit stops it");
}

fn f4(p: &Particle, name: &str) -> [f32; 4] {
    match p[name] {
        Value::Float4(v) => v,
        other => panic!("{name} is {other:?}"),
    }
}

fn f2(p: &Particle, name: &str) -> [f32; 2] {
    match p[name] {
        Value::Float2(v) => v,
        other => panic!("{name} is {other:?}"),
    }
}

/// M21 21.22: `init_color` draws one blend between its two colours and keeps it as the base;
/// `scale_color` multiplies the base, whatever the colour was.
#[test]
fn init_color_draws_a_base_that_scale_color_multiplies() {
    let c = ctx(0.1);
    let t = c.random(0);
    let mut p = particle(&[]);
    let a = [
        ("low", Value::Float4([0.0, 1.0, 0.0, 1.0])),
        ("high", Value::Float4([1.0, 1.0, 0.0, 0.5])),
    ];
    run("init_color", &mut p, &a, &c);
    let want = [t, 1.0, 0.0, 1.0 - 0.5 * t];
    assert_eq!(
        f4(&p, "color"),
        f4(&p, "base_color"),
        "the colour is its base"
    );
    assert!(f4(&p, "color").iter().zip(want).all(|(g, w)| close(*g, w)));

    let mut q = particle(&[
        ("base_color", Value::Float4([0.5, 1.0, 2.0, 1.0])),
        ("color", Value::Float4([9.0; 4])),
    ]);
    run(
        "scale_color",
        &mut q,
        &[("factor", Value::Float4([2.0, 0.5, 1.0, 0.25]))],
        &c,
    );
    assert_eq!(f4(&q, "color"), [1.0, 0.5, 2.0, 0.25]);
}

/// M21 21.22: `init_size` draws one size for both axes (or one per axis) between its bounds
/// and keeps it as the base; `scale_size` multiplies the base.
#[test]
fn init_size_draws_a_base_that_scale_size_multiplies() {
    let c = ctx(0.1);
    let (u, v) = (c.random(0), c.random(1));
    let bounds = [
        ("smallest", Value::Float2([1.0, 2.0])),
        ("largest", Value::Float2([3.0, 6.0])),
    ];
    let mut one = particle(&[]);
    let mut a = bounds.to_vec();
    a.push(("per_axis", Value::U32(0)));
    run("init_size", &mut one, &a, &c);
    let got = f2(&one, "size");
    assert!(
        close(got[0], 1.0 + 2.0 * u) && close(got[1], 2.0 + 4.0 * u),
        "{got:?}"
    );
    assert_eq!(got, f2(&one, "base_size"));

    let mut apart = particle(&[]);
    let mut a = bounds.to_vec();
    a.push(("per_axis", Value::U32(1)));
    run("init_size", &mut apart, &a, &c);
    let got = f2(&apart, "size");
    assert!(
        close(got[0], 1.0 + 2.0 * u) && close(got[1], 2.0 + 4.0 * v),
        "{got:?}"
    );

    let mut q = particle(&[
        ("base_size", Value::Float2([2.0, 4.0])),
        ("size", Value::Float2([0.0; 2])),
    ]);
    run(
        "scale_size",
        &mut q,
        &[("factor", Value::Float2([0.5, 3.0]))],
        &c,
    );
    assert_eq!(f2(&q, "size"), [1.0, 12.0]);
}

/// M21 21.22: `init_velocity_box` adds a per-axis draw between its corners to the velocity.
#[test]
fn init_velocity_box_adds_a_per_axis_draw() {
    let c = ctx(0.0);
    let u = [c.random(0), c.random(1), c.random(2)];
    let mut p = particle(&[("velocity", Value::Float3([1.0, 0.0, 0.0]))]);
    let a = [
        ("low", Value::Float3([-1.0, 2.0, 0.0])),
        ("high", Value::Float3([1.0, 2.0, 4.0])),
    ];
    run("init_velocity_box", &mut p, &a, &c);
    let want = [2.0 * u[0], 2.0, 4.0 * u[2]];
    assert_close3(f3(&p, "velocity"), want, "init_velocity_box");
}

/// M21 21.22: `init_velocity_from_point` adds speed along the line from its origin, or in a
/// random unit direction for a particle at the origin.
#[test]
fn init_velocity_from_point_pushes_away_from_its_origin() {
    let c = ctx(0.0);
    let speed = 2.0 + 2.0 * c.random(2);
    let a = [
        ("origin", Value::Float3([0.0, 1.0, 0.0])),
        ("slowest", Value::F32(2.0)),
        ("fastest", Value::F32(4.0)),
    ];
    let mut p = particle(&[
        ("position", Value::Float3([3.0, 5.0, 0.0])),
        ("velocity", Value::Float3([0.0, 0.0, 1.0])),
    ]);
    run("init_velocity_from_point", &mut p, &a, &c);
    assert_close3(
        f3(&p, "velocity"),
        [0.6 * speed, 0.8 * speed, 1.0],
        "away from the origin",
    );
    let mut at = particle(&[
        ("position", Value::Float3([0.0, 1.0, 0.0])),
        ("velocity", Value::Float3([0.0; 3])),
    ]);
    run("init_velocity_from_point", &mut at, &a, &c);
    let v = f3(&at, "velocity");
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    assert!(close(len, speed), "a random direction at full speed: {v:?}");
    let z = 2.0 * c.random(0) - 1.0;
    assert!(close(v[2], z * speed), "z follows the first draw: {v:?}");
}

/// M21 21.22: `init_frame` picks a cell uniformly and stays inside the flipbook.
#[test]
fn init_frame_picks_a_cell_inside_the_flipbook() {
    let c = ctx(0.0);
    let mut p = particle(&[]);
    run("init_frame", &mut p, &[("frames", Value::U32(12))], &c);
    let want = ((c.random(0) * 12.0).floor() as u32).min(11);
    assert_eq!(u1(&p, "frame"), want);
    let mut one = particle(&[]);
    run("init_frame", &mut one, &[("frames", Value::U32(1))], &c);
    assert_eq!(u1(&one, "frame"), 0);
}

/// A camera 5 m above a floor at y = 0, looking straight down (orthographic, 10 × 10 m), and the
/// depth image of that floor at `size` texels a side.
fn floor_depth(size: u32) -> SceneDepthInputs {
    use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
    let view = look_at_mat4(Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO, Vec3::NEG_Z);
    let view_proj = directx::orthographic(-5.0, 5.0, -5.0, 5.0, 0.1, 10.0) * view;
    let z = view_proj.project_point3(Vec3::ZERO).z;
    SceneDepthInputs {
        width: size,
        height: size,
        view_proj,
        camera: [0.0, 5.0, 0.0],
        cpu: Some(DepthImage {
            width: size,
            height: size,
            texels: vec![z; (size * size) as usize],
        }),
    }
}

/// Mirrors of `names` for one instance of a one-emitter effect with `frame`.
fn interface_mirrors(names: &[&str], frame: &FrameData) -> MirrorSet {
    let effect = concordia_sparx::read_effect(
        "Effect(version: 1, emitters: { \"e\": (capacity: 4, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0))) })",
    )
    .unwrap();
    let instance = InstanceInputs::default();
    let inputs = FrameInputs {
        effect: &effect,
        emitter: "e",
        instance: &instance,
        frame,
    };
    InterfaceRegistry::builtins()
        .mirrors(names.iter().copied(), &inputs)
        .unwrap_or_else(|e| panic!("{names:?}: {e}"))
}

#[test]
fn collide_depth_pushes_out_and_reflects_on_screen_only() {
    let frame = FrameData {
        depth: Some(floor_depth(64)),
        ..FrameData::default()
    };
    let set = interface_mirrors(&["scene_depth"], &frame);
    let mut c = ctx(0.0);
    c.interfaces = Some(&set);
    let a = [
        ("restitution", Value::F32(0.5)),
        ("friction", Value::F32(0.0)),
    ];
    let mut p = particle(&[
        ("position", Value::Float3([1.0, -0.1, 1.0])),
        ("velocity", Value::Float3([1.0, -2.0, 0.0])),
    ]);
    run("collide_depth", &mut p, &a, &c);
    assert_close3(f3(&p, "position"), [1.0, 0.0, 1.0], "pushed onto the floor");
    assert_close3(f3(&p, "velocity"), [1.0, 1.0, 0.0], "normal reflected");
    // Off screen, or deeper behind the surface than `thickness`, nothing happens.
    for at in [[100.0, -0.1, 0.0], [1.0, -2.0, 1.0]] {
        let mut p = particle(&[
            ("position", Value::Float3(at)),
            ("velocity", Value::Float3([1.0, -2.0, 0.0])),
        ]);
        run("collide_depth", &mut p, &a, &c);
        assert_eq!(f3(&p, "position"), at, "{at:?}");
        assert_eq!(f3(&p, "velocity"), [1.0, -2.0, 0.0], "{at:?}");
    }
}

#[test]
fn collide_sdf_pushes_out_and_reflects() {
    let frame = FrameData {
        sdf: Some(floor_clipmap()),
        ..FrameData::default()
    };
    let set = interface_mirrors(&["scene_sdf"], &frame);
    let mut c = ctx(0.0);
    c.interfaces = Some(&set);
    let a = [
        ("restitution", Value::F32(0.5)),
        ("friction", Value::F32(0.25)),
        ("radius", Value::F32(0.1)),
    ];
    let mut p = particle(&[
        ("position", Value::Float3([0.3, -0.05, 0.1])),
        ("velocity", Value::Float3([4.0, -2.0, 0.0])),
    ]);
    run("collide_sdf", &mut p, &a, &c);
    assert_close3(
        f3(&p, "position"),
        [0.3, 0.1, 0.1],
        "pushed out to its radius",
    );
    assert_close3(
        f3(&p, "velocity"),
        [3.0, 1.0, 0.0],
        "tangent slowed, normal reflected",
    );
    // Clear of the floor, or beyond the clipmap, nothing happens.
    for at in [[0.0, 1.0, 0.0], [50.0, -1.0, 0.0]] {
        let mut p = particle(&[
            ("position", Value::Float3(at)),
            ("velocity", Value::Float3([0.0, -1.0, 0.0])),
        ]);
        run("collide_sdf", &mut p, &a, &c);
        assert_eq!(f3(&p, "position"), at, "{at:?}");
    }
}

#[test]
fn gravity_and_drag_change_velocity() {
    let mut p = particle(&[("velocity", Value::Float3([1.0, 0.0, 0.0]))]);
    run("gravity", &mut p, &[], &ctx(0.5));
    assert_close3(f3(&p, "velocity"), [1.0, -4.905, 0.0], "gravity");
    let mut p = particle(&[("velocity", Value::Float3([2.0, 0.0, 0.0]))]);
    run(
        "drag",
        &mut p,
        &[("coefficient", Value::F32(2.0))],
        &ctx(0.5),
    );
    assert_close3(
        f3(&p, "velocity"),
        [2.0 / std::f32::consts::E, 0.0, 0.0],
        "drag",
    );
}

#[test]
fn curl_noise_force_is_the_curl_of_its_potential() {
    // Bridson et al. (2007): velocity is the curl of a vector potential. Check the mirror's
    // analytic curl against central differences of the potential, and that it is divergence-free.
    let potential = |q: [f64; 3]| -> [f64; 3] {
        let wave = |a: [f64; 3], phase: f64, b: [f64; 3], chi: f64| {
            let dot = |v: [f64; 3]| v[0] * q[0] + v[1] * q[1] + v[2] * q[2];
            (dot(a) + phase).sin() + 0.5 * (dot(b) + chi).sin()
        };
        [
            wave([0.0, 1.13, 0.71], 0.0, [1.66, 0.0, 2.74], 1.7),
            wave([0.79, 0.0, 1.21], 2.1, [2.58, 1.34, 0.0], 0.4),
            wave([1.07, 0.89, 0.0], 4.3, [0.0, 2.82, 1.18], 3.1),
        ]
    };
    let h = 1e-4_f64;
    let d = |q: [f32; 3], i: usize, axis: usize| {
        let (mut a, mut b) = (q.map(f64::from), q.map(f64::from));
        a[axis] += h;
        b[axis] -= h;
        (potential(a)[i] - potential(b)[i]) / (2.0 * h)
    };
    for q in [[0.0, 0.0, 0.0], [0.3, -1.2, 2.5], [4.0, 1.0, -0.7]] {
        let curl = [
            d(q, 2, 1) - d(q, 1, 2),
            d(q, 0, 2) - d(q, 2, 0),
            d(q, 1, 0) - d(q, 0, 1),
        ];
        // frequency 1, no scroll: q is the position; strength 2 over dt 0.25 adds curl / 2.
        let mut p = particle(&[
            ("position", Value::Float3(q)),
            ("velocity", Value::Float3([1.0, 0.0, 0.0])),
        ]);
        run(
            "curl_noise_force",
            &mut p,
            &[("strength", Value::F32(2.0))],
            &ctx(0.25),
        );
        let v = f3(&p, "velocity");
        let want = [
            1.0 + curl[0] as f32 * 0.5,
            curl[1] as f32 * 0.5,
            curl[2] as f32 * 0.5,
        ];
        assert!(
            v.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-3),
            "{q:?}: {v:?} vs {want:?}"
        );
    }
    // Divergence-free: the summed central differences of the field vanish.
    let field = |q: [f32; 3]| {
        let mut p = particle(&[
            ("position", Value::Float3(q)),
            ("velocity", Value::Float3([0.0; 3])),
        ]);
        run(
            "curl_noise_force",
            &mut p,
            &[("strength", Value::F32(1.0))],
            &ctx(1.0),
        );
        f3(&p, "velocity")
    };
    let q = [0.4_f32, 0.9, -1.3];
    let h = 1e-2_f32;
    let div: f32 = (0..3)
        .map(|axis| {
            let (mut a, mut b) = (q, q);
            a[axis] += h;
            b[axis] -= h;
            (field(a)[axis] - field(b)[axis]) / (2.0 * h)
        })
        .sum();
    assert!(div.abs() < 1e-2, "divergence {div}");
    // Frequency and scroll move the sample point: q = position * frequency + scroll * age.
    let mut c = ctx(1.0);
    c.emitter_age = 2.0;
    let mut p = particle(&[
        ("position", Value::Float3([0.5, 0.0, 0.0])),
        ("velocity", Value::Float3([0.0; 3])),
    ]);
    let a = [
        ("frequency", Value::F32(2.0)),
        ("scroll", Value::Float3([0.0, 0.25, 0.0])),
    ];
    run("curl_noise_force", &mut p, &a, &c);
    assert_close3(
        f3(&p, "velocity"),
        field([1.0, 0.5, 0.0]),
        "frequency and scroll",
    );
}

#[test]
fn vortex_force_spins_around_its_axis_and_pulls_inward() {
    // At (2, 5, 0) around +Y: the tangent is axis × outward = (0, 0, -1), outward (1, 0, 0).
    let mut p = particle(&[
        ("position", Value::Float3([2.0, 5.0, 0.0])),
        ("velocity", Value::Float3([0.0; 3])),
    ]);
    run(
        "vortex_force",
        &mut p,
        &[("strength", Value::F32(3.0)), ("pull", Value::F32(1.0))],
        &ctx(0.5),
    );
    assert_close3(f3(&p, "velocity"), [-0.5, 0.0, -1.5], "vortex");
    // On the axis there is no direction to spin in: no force.
    let mut p = particle(&[
        ("position", Value::Float3([0.0, 5.0, 0.0])),
        ("velocity", Value::Float3([1.0, 0.0, 0.0])),
    ]);
    run("vortex_force", &mut p, &[], &ctx(0.5));
    assert_eq!(f3(&p, "velocity"), [1.0, 0.0, 0.0]);
}

#[test]
fn point_attractor_pulls_with_a_linear_falloff() {
    let at = |x: f32| {
        particle(&[
            ("position", Value::Float3([x, 0.0, 0.0])),
            ("velocity", Value::Float3([0.0; 3])),
        ])
    };
    let a = [
        ("target", Value::Float3([0.0; 3])),
        ("strength", Value::F32(4.0)),
        ("radius", Value::F32(4.0)),
    ];
    let mut p = at(2.0);
    run("point_attractor", &mut p, &a, &ctx(0.5));
    assert_close3(
        f3(&p, "velocity"),
        [-1.0, 0.0, 0.0],
        "half way: half strength",
    );
    let mut p = at(5.0);
    run("point_attractor", &mut p, &a, &ctx(0.5));
    assert_eq!(f3(&p, "velocity"), [0.0, 0.0, 0.0], "outside the radius");
    let mut p = at(10.0);
    run(
        "point_attractor",
        &mut p,
        &[("strength", Value::F32(-2.0))],
        &ctx(0.5),
    );
    assert_close3(
        f3(&p, "velocity"),
        [1.0, 0.0, 0.0],
        "unlimited radius; negative repels",
    );
}

#[test]
fn over_life_modules_blend_by_normalized_age() {
    let mut p = particle(&[("age", Value::F32(0.5)), ("lifetime", Value::F32(2.0))]);
    let a = [
        ("start", Value::Float2([1.0, 2.0])),
        ("end", Value::Float2([3.0, 0.0])),
    ];
    run("size_over_life", &mut p, &a, &ctx(0.0));
    assert_eq!(p["size"], Value::Float2([1.5, 1.5]));
    run("color_over_life", &mut p, &[], &ctx(0.0));
    assert_eq!(p["color"], Value::Float4([1.0, 1.0, 1.0, 0.75]));
}

#[test]
fn init_rotation_draws_from_its_range_and_wraps() {
    let c = ctx(0.0);
    let u = c.random(0);
    let mut p = particle(&[]);
    run(
        "init_rotation",
        &mut p,
        &[("smallest", Value::F32(0.5)), ("largest", Value::F32(1.5))],
        &c,
    );
    assert!(close(f1(&p, "rotation"), 0.5 + u), "{}", f1(&p, "rotation"));

    // The defaults cover the whole turn.
    let mut p = particle(&[]);
    run("init_rotation", &mut p, &[], &c);
    assert!(close(f1(&p, "rotation"), TAU * u), "{}", f1(&p, "rotation"));

    // A negative range is wrapped into [0, 2 pi), as `rotate` keeps it.
    let mut p = particle(&[]);
    let a = [
        ("smallest", Value::F32(-0.5)),
        ("largest", Value::F32(-0.5)),
    ];
    run("init_rotation", &mut p, &a, &c);
    assert!(
        close(f1(&p, "rotation"), TAU - 0.5),
        "{}",
        f1(&p, "rotation")
    );
}

#[test]
fn rotate_spins_and_wraps() {
    let mut p = particle(&[("rotation", Value::F32(1.0))]);
    run("rotate", &mut p, &[("rate", Value::F32(2.0))], &ctx(0.25));
    assert!(close(f1(&p, "rotation"), 1.5));
    let mut p = particle(&[("rotation", Value::F32(TAU - 0.25))]);
    run("rotate", &mut p, &[("rate", Value::F32(1.0))], &ctx(0.5));
    assert!(close(f1(&p, "rotation"), 0.25), "{}", f1(&p, "rotation"));
    let mut p = particle(&[("rotation", Value::F32(0.25))]);
    run("rotate", &mut p, &[("rate", Value::F32(-1.0))], &ctx(0.5));
    assert!(
        close(f1(&p, "rotation"), TAU - 0.25),
        "{}",
        f1(&p, "rotation")
    );
}

#[test]
fn kill_modules_only_ever_clear_the_alive_flag() {
    let aged = |age: f32, alive: u32| {
        particle(&[
            ("age", Value::F32(age)),
            ("lifetime", Value::F32(1.0)),
            ("alive", Value::U32(alive)),
        ])
    };
    for (age, alive, want) in [(0.5, 1, 1), (1.0, 1, 0), (1.5, 1, 0), (0.5, 0, 0)] {
        let mut p = aged(age, alive);
        run("kill_by_age", &mut p, &[], &ctx(0.0));
        assert_eq!(u1(&p, "alive"), want, "age {age}, alive {alive}");
    }
    // The flag defaults to alive when the particle doesn't carry it yet.
    let mut p = particle(&[("age", Value::F32(0.5)), ("lifetime", Value::F32(1.0))]);
    run("kill_by_age", &mut p, &[], &ctx(0.0));
    assert_eq!(u1(&p, "alive"), 1);

    let boxed = [
        ("center", Value::Float3([0.0; 3])),
        ("extent", Value::Float3([1.0, 2.0, 1.0])),
    ];
    for (pos, invert, want) in [
        ([0.5, 1.9, -1.0], 0, 0),
        ([0.5, 2.1, 0.0], 0, 1),
        ([0.5, 1.9, -1.0], 1, 1),
        ([0.5, 2.1, 0.0], 1, 0),
    ] {
        let mut p = particle(&[("position", Value::Float3(pos))]);
        let mut a = boxed.to_vec();
        a.push(("invert", Value::U32(invert)));
        run("kill_in_box", &mut p, &a, &ctx(0.0));
        assert_eq!(u1(&p, "alive"), want, "{pos:?} invert {invert}");
    }
}

#[test]
fn collide_plane_pushes_out_and_reflects() {
    let a = [
        ("restitution", Value::F32(0.5)),
        ("friction", Value::F32(0.25)),
    ];
    let mut p = particle(&[
        ("position", Value::Float3([1.0, -0.2, 0.0])),
        ("size", Value::Float2([0.0; 2])),
        ("velocity", Value::Float3([4.0, -2.0, 0.0])),
    ]);
    run("collide_plane", &mut p, &a, &ctx(0.0));
    assert_close3(f3(&p, "position"), [1.0, 0.0, 0.0], "pushed onto the plane");
    assert_close3(
        f3(&p, "velocity"),
        [3.0, 1.0, 0.0],
        "tangent slowed, normal reflected",
    );
    // Above the plane, or below but already leaving it, the velocity is kept.
    let mut p = particle(&[
        ("position", Value::Float3([0.0, 1.0, 0.0])),
        ("size", Value::Float2([0.0; 2])),
        ("velocity", Value::Float3([0.0, -1.0, 0.0])),
    ]);
    run("collide_plane", &mut p, &a, &ctx(0.0));
    assert_eq!(
        (f3(&p, "position"), f3(&p, "velocity")),
        ([0.0, 1.0, 0.0], [0.0, -1.0, 0.0])
    );
    let mut p = particle(&[
        ("position", Value::Float3([0.0, -1.0, 0.0])),
        ("size", Value::Float2([0.0; 2])),
        ("velocity", Value::Float3([0.0, 1.0, 0.0])),
    ]);
    run("collide_plane", &mut p, &a, &ctx(0.0));
    assert_eq!(
        (f3(&p, "position"), f3(&p, "velocity")),
        ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    );
    // A tilted plane through (0, 1, 0) facing +X.
    let tilted = [
        ("origin", Value::Float3([0.0, 1.0, 0.0])),
        ("normal", Value::Float3([2.0, 0.0, 0.0])),
        ("restitution", Value::F32(1.0)),
    ];
    let mut p = particle(&[
        ("position", Value::Float3([-0.5, 3.0, 0.0])),
        ("size", Value::Float2([0.0; 2])),
        ("velocity", Value::Float3([-1.0, 0.0, 0.0])),
    ]);
    run("collide_plane", &mut p, &tilted, &ctx(0.0));
    assert_close3(f3(&p, "position"), [0.0, 3.0, 0.0], "tilted push");
    assert_close3(f3(&p, "velocity"), [1.0, 0.0, 0.0], "tilted bounce");
}

#[test]
fn flipbook_frame_plays_over_life_or_at_a_rate() {
    let frame = |age: f32, a: &[(&str, Value)]| {
        let mut p = particle(&[("age", Value::F32(age)), ("lifetime", Value::F32(2.0))]);
        run("flipbook_frame", &mut p, a, &ctx(0.0));
        u1(&p, "frame")
    };
    let life = [("frames", Value::U32(8))];
    assert_eq!(frame(0.0, &life), 0);
    assert_eq!(frame(0.99, &life), 3);
    assert_eq!(frame(1.0, &life), 4);
    assert_eq!(
        frame(2.0, &life),
        7,
        "the last frame holds at the end of life"
    );
    let looping = [("frames", Value::U32(4)), ("rate", Value::F32(10.0))];
    assert_eq!(frame(0.25, &looping), 2);
    assert_eq!(frame(0.55, &looping), 1, "frame 5 wraps to 1");
}

/// M21 21.47: `spawn_sphere` on part of the sphere draws its height from the top down and its
/// angle over its share of a turn; `surface` puts it on the sphere.
#[test]
fn spawn_sphere_covers_part_of_the_sphere_and_its_surface() {
    let c = ctx(0.0);
    let u = |s| c.random(s);
    let mut p = particle(&[]);
    let a = [
        ("center", Value::Float3([0.0, 1.0, 0.0])),
        ("radius", Value::F32(2.0)),
        ("surface", Value::U32(1)),
        ("coverage", Value::Float2([0.5, 0.25])),
    ];
    run("spawn_sphere", &mut p, &a, &c);
    let h = 1.0 - 0.5 * u(0);
    let angle = 0.5 * u(1) * TAU;
    let ring = (1.0 - h * h).sqrt();
    let want = [
        2.0 * angle.cos() * ring,
        1.0 + 2.0 * h,
        2.0 * angle.sin() * ring,
    ];
    assert_close3(f3(&p, "position"), want, "partial surface");
    let got = f3(&p, "position");
    let r = (got[0].powi(2) + (got[1] - 1.0).powi(2) + got[2].powi(2)).sqrt();
    assert!(close(r, 2.0), "on the surface: {r}");
    assert!(got[1] - 1.0 >= 1.0 - 1e-4, "the top quarter: {got:?}");

    // The whole sphere's surface: the volume's direction at the full radius.
    let mut p = particle(&[]);
    let a = [("radius", Value::F32(2.0)), ("surface", Value::U32(1))];
    run("spawn_sphere", &mut p, &a, &c);
    let (z, phi) = (2.0 * u(0) - 1.0, TAU * u(1));
    let ring = (1.0f32 - z * z).sqrt();
    let want = [2.0 * ring * phi.cos(), 2.0 * ring * phi.sin(), 2.0 * z];
    assert_close3(f3(&p, "position"), want, "whole surface");
}

/// M21 21.47: `collide_plane` with a size reach keeps the particle's edge above the plane.
#[test]
fn collide_plane_bounces_the_particles_edge_by_its_size_reach() {
    let a = [
        ("restitution", Value::F32(0.5)),
        ("friction", Value::F32(0.0)),
        ("size_reach", Value::F32(0.5)),
    ];
    let mut p = particle(&[
        ("position", Value::Float3([0.0, 0.1, 0.0])),
        ("velocity", Value::Float3([1.0, -1.0, 0.0])),
        ("size", Value::Float2([0.4, 0.2])),
    ]);
    run("collide_plane", &mut p, &a, &ctx(0.0));
    // Its reach is 0.5 × 0.4 = 0.2: the centre goes to 0.2 above the plane.
    assert_close3(f3(&p, "position"), [0.0, 0.2, 0.0], "pushed by its reach");
    assert_close3(f3(&p, "velocity"), [1.0, 0.5, 0.0], "reflected");
    // Above its reach, it is untouched.
    let mut p = particle(&[
        ("position", Value::Float3([0.0, 0.3, 0.0])),
        ("velocity", Value::Float3([0.0, -1.0, 0.0])),
        ("size", Value::Float2([0.4, 0.2])),
    ]);
    run("collide_plane", &mut p, &a, &ctx(0.0));
    assert_eq!(f3(&p, "velocity"), [0.0, -1.0, 0.0]);
}

/// M21 21.53: each collider's `kill` response kills a touching particle where it stands and
/// leaves one clear of the surface alive (Niagara's Kill Particles; Godot's hide on contact).
#[test]
fn colliders_kill_particles_on_contact_when_asked() {
    let frame = FrameData {
        depth: Some(floor_depth(64)),
        sdf: Some(floor_clipmap()),
        ..FrameData::default()
    };
    let set = interface_mirrors(&["scene_depth", "scene_sdf"], &frame);
    let mut c = ctx(0.0);
    c.interfaces = Some(&set);
    let kill = [("kill", Value::U32(1)), ("radius", Value::F32(0.1))];
    for module in ["collide_plane", "collide_depth", "collide_sdf"] {
        let args: Vec<_> = kill
            .iter()
            .filter(|(n, _)| *n != "radius" || module == "collide_sdf")
            .cloned()
            .collect();
        let touching = [1.0, -0.05, 0.1];
        let mut p = particle(&[
            ("position", Value::Float3(touching)),
            ("velocity", Value::Float3([1.0, -2.0, 0.0])),
            ("size", Value::Float2([0.0; 2])),
        ]);
        run(module, &mut p, &args, &c);
        assert_eq!(u1(&p, "alive"), 0, "{module}: killed on contact");
        assert_eq!(f3(&p, "position"), touching, "{module}: not pushed out");
        assert_eq!(
            f3(&p, "velocity"),
            [1.0, -2.0, 0.0],
            "{module}: not bounced"
        );
        let mut p = particle(&[
            ("position", Value::Float3([1.0, 1.0, 0.1])),
            ("velocity", Value::Float3([0.0, -1.0, 0.0])),
            ("size", Value::Float2([0.0; 2])),
        ]);
        run(module, &mut p, &args, &c);
        assert_eq!(u1(&p, "alive"), 1, "{module}: clear of the surface, alive");
    }
}

fn moved_by(world: Mat4) -> MirrorSet {
    let mut set = MirrorSet::default();
    set.insert(
        "transform",
        Box::new(TransformMirror {
            world,
            previous: world,
            dt: 0.5,
            entities: Vec::new(),
        }),
    );
    set
}

/// M21 21.47: `keep_velocity` keeps the spawn velocity (placed in the world when asked) and
/// `scale_velocity` sets the velocity to it times a factor, not compounding (Niagara's Scale
/// Velocity).
#[test]
fn keep_and_scale_velocity_rescale_the_spawn_velocity() {
    let set = moved_by(Mat4::from_scale(Vec3::splat(2.0)));
    let mut c = ctx(0.0);
    c.interfaces = Some(&set);
    let mut p = particle(&[("velocity", Value::Float3([1.0, 2.0, 3.0]))]);
    run("keep_velocity", &mut p, &[], &c);
    assert_eq!(f3(&p, "base_velocity"), [1.0, 2.0, 3.0]);
    run("keep_velocity", &mut p, &[("world", Value::U32(1))], &c);
    assert_eq!(f3(&p, "base_velocity"), [2.0, 4.0, 6.0]);

    let mut p = particle(&[
        ("velocity", Value::Float3([9.0, 9.0, 9.0])),
        ("base_velocity", Value::Float3([1.0, 2.0, 3.0])),
    ]);
    let a = [("factor", Value::Float3([1.0, 0.5, 2.0]))];
    run("scale_velocity", &mut p, &a, &ctx(0.1));
    assert_eq!(f3(&p, "velocity"), [1.0, 1.0, 6.0]);
    run("scale_velocity", &mut p, &a, &ctx(0.1));
    assert_eq!(f3(&p, "velocity"), [1.0, 1.0, 6.0], "it does not compound");
}

/// M21 21.47: `orbit` places a particle on its circle at (phase + rate × age) turns, stopped,
/// and with `follow` moves the circle with the emitter (Niagara's Rotate Around Point).
#[test]
fn orbit_places_particles_on_a_turning_circle() {
    let set = moved_by(Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0)));
    let mut c = ctx(0.0);
    c.interfaces = Some(&set);
    let a = [
        ("center", Value::Float3([1.0, 0.0, 0.0])),
        ("radius", Value::F32(2.0)),
        ("rate", Value::F32(1.0)),
        ("phase", Value::F32(0.0)),
        ("x_axis", Value::Float3([2.0, 0.0, 0.0])),
        ("y_axis", Value::Float3([0.0, 0.0, 1.0])),
    ];
    let mut p = particle(&[
        ("age", Value::F32(0.25)),
        ("velocity", Value::Float3([1.0, 1.0, 1.0])),
    ]);
    run("orbit", &mut p, &a, &c);
    assert_close3(f3(&p, "position"), [1.0, 0.0, 2.0], "a quarter turn");
    assert_eq!(f3(&p, "velocity"), [0.0; 3]);
    let mut follow = a.to_vec();
    follow.push(("follow", Value::U32(1)));
    follow.push(("phase", Value::F32(0.5)));
    let mut p = particle(&[("age", Value::F32(0.0))]);
    run("orbit", &mut p, &follow, &c);
    assert_close3(f3(&p, "position"), [-1.0, 5.0, 0.0], "half a turn, moved");
}

/// M21 21.47: `dynamic_parameter` writes its value; with life channels x is the rotation and
/// y the share of life gone (the material's instance custom data).
#[test]
fn dynamic_parameter_writes_the_materials_custom_data() {
    let mut p = particle(&[
        ("age", Value::F32(0.5)),
        ("lifetime", Value::F32(2.0)),
        ("rotation", Value::F32(0.7)),
    ]);
    let value = ("value", Value::Float4([1.0, 2.0, 3.0, 4.0]));
    run("dynamic_parameter", &mut p, &[value], &ctx(0.0));
    assert_eq!(f4(&p, "dynamic_param"), [1.0, 2.0, 3.0, 4.0]);
    run(
        "dynamic_parameter",
        &mut p,
        &[value, ("life_channels", Value::U32(1))],
        &ctx(0.0),
    );
    assert_eq!(f4(&p, "dynamic_param"), [0.7, 0.25, 3.0, 4.0]);
}

/// Many spawns of a spawn-stage module, one per particle id.
fn spawned(name: &str, a: &[(&str, Value)], n: u32) -> Vec<[f32; 3]> {
    (0..n)
        .map(|id| {
            let mut c = ctx(0.0);
            c.random.id = id;
            let mut p = particle(&[]);
            run(name, &mut p, a, &c);
            f3(&p, "position")
        })
        .collect()
}

/// M21 21.94 fidelity check (the reference port's torus: an angle uniform round the ring, a point
/// uniform over the tube's circular cross-section, `r = tube * sqrt(u)`). Expected for ring 2,
/// tube 0.5 about +Y: every point within 0.5 of the ring circle, the mean of (d / tube)² 0.5,
/// the mean height 0 and the points spread evenly round the ring. Before: a ring band 1.5..2.5
/// wide and 1 tall (corners outside the tube). After: measured below.
#[test]
fn spawn_torus_fills_its_tube_round_the_ring() {
    let a = [
        ("center", Value::Float3([1.0, 2.0, 3.0])),
        ("axis", Value::Float3([0.0, 1.0, 0.0])),
        ("radius", Value::F32(2.0)),
        ("tube_radius", Value::F32(0.5)),
    ];
    let points = spawned("spawn_torus", &a, 4000);
    let mut d2 = 0.0;
    let mut height = 0.0;
    let mut around = [0.0f64; 2];
    let mut worst = 0.0f32;
    for q in &points {
        let (x, y, z) = (q[0] - 1.0, q[1] - 2.0, q[2] - 3.0);
        let ring = (x * x + z * z).sqrt();
        let d = ((ring - 2.0).powi(2) + y * y).sqrt();
        worst = worst.max(d);
        d2 += f64::from((d / 0.5).powi(2));
        height += f64::from(y);
        around[0] += f64::from(x / ring);
        around[1] += f64::from(z / ring);
    }
    let n = points.len() as f64;
    eprintln!(
        "torus: farthest from the ring {worst:.4}, mean (d/tube)^2 {:.4}, mean height {:.4}, \
         mean direction ({:.4}, {:.4})",
        d2 / n,
        height / n,
        around[0] / n,
        around[1] / n
    );
    assert!(worst <= 0.5 + 1e-5, "inside the tube: {worst}");
    assert!(
        (d2 / n - 0.5).abs() < 0.02,
        "uniform over the cross-section"
    );
    assert!((height / n).abs() < 0.02, "centred on the ring's plane");
    assert!(
        around.iter().all(|m| (m / n).abs() < 0.04),
        "even round the ring"
    );
}

/// M21 21.94 fidelity check (Godot's `emission_shape_scale`: "the scale of the emission_shape,
/// in local space"). Expected for a sphere surface of radius 1 scaled (2, 1, 0.5): every point on
/// the ellipsoid (x/2)² + y² + (z/0.5)² = 1, and a ring scaled (1, 1, 3) along its axis 3× as tall.
/// Before: the mean scale 1.1667 on every axis (a sphere of radius 1.1667). After: exact.
#[test]
fn spawn_shapes_scale_per_axis_about_their_centre() {
    let sphere = [
        ("center", Value::Float3([0.0, 1.0, 0.0])),
        ("radius", Value::F32(1.0)),
        ("surface", Value::U32(1)),
        ("scale", Value::Float3([2.0, 1.0, 0.5])),
    ];
    let mut worst = 0.0f32;
    for q in spawned("spawn_sphere", &sphere, 500) {
        let e = (q[0] / 2.0).powi(2) + (q[1] - 1.0).powi(2) + (q[2] / 0.5).powi(2);
        worst = worst.max((e - 1.0).abs());
    }
    assert!(worst < 1e-4, "on the ellipsoid: {worst}");
    let ring = |scale: [f32; 3]| {
        let a = [
            ("axis", Value::Float3([0.0, 0.0, 1.0])),
            ("radius", Value::F32(1.0)),
            ("height", Value::F32(1.0)),
            ("scale", Value::Float3(scale)),
        ];
        spawned("spawn_ring", &a, 500)
            .iter()
            .map(|q| q[2].abs())
            .fold(0.0f32, f32::max)
    };
    let (plain, tall) = (ring([1.0; 3]), ring([1.0, 1.0, 3.0]));
    assert!(close(tall, 3.0 * plain), "{tall} vs 3 × {plain}");
    let torus = [
        ("axis", Value::Float3([0.0, 1.0, 0.0])),
        ("radius", Value::F32(1.0)),
        ("tube_radius", Value::F32(0.1)),
        ("scale", Value::Float3([3.0, 1.0, 1.0])),
    ];
    let widest = spawned("spawn_torus", &torus, 500)
        .iter()
        .map(|q| q[0].abs())
        .fold(0.0f32, f32::max);
    assert!(
        widest > 3.0 && widest <= 3.3 + 1e-4,
        "torus stretched along x: {widest}"
    );
}

/// M21 21.94 fidelity check (Godot's `anim_speed`: "1 means that the particles will make full 0
/// to 1 offset cycle during lifetime, 2 means 2 cycles etc.", looping above 1; per particle, over
/// its own lifetime). Expected, 4 frames, 2.5 passes: at 5% of life frame 0, at 50% frame 1
/// (5 frames in), at 95% frame 1 (9.5 in); one pass ends on the last frame; half a pass holds
/// frame 2 at the end. Before: a fixed rate over the longest lifetime, so a particle living half
/// as long stopped half way. After: by each particle's own life, as expected.
#[test]
fn flipbook_passes_play_over_each_particles_own_life() {
    let frame = |age: f32, lifetime: f32, passes: f32| {
        let mut p = particle(&[("age", Value::F32(age)), ("lifetime", Value::F32(lifetime))]);
        let a = [
            ("frames", Value::U32(4)),
            ("rate", Value::F32(0.0)),
            ("passes", Value::F32(passes)),
        ];
        run("flipbook_frame", &mut p, &a, &ctx(0.0));
        u1(&p, "frame")
    };
    assert_eq!(
        [0.05, 0.5, 0.95].map(|t| frame(t, 1.0, 2.5)),
        [0, 1, 1],
        "2.5 passes"
    );
    assert_eq!(
        [0.1, 0.25, 0.475].map(|t| frame(t, 0.5, 2.5)),
        [0.2, 0.5, 0.95].map(|t| frame(t, 1.0, 2.5)),
        "the same share of a shorter life is the same frame"
    );
    assert_eq!(frame(1.0, 1.0, 1.0), 3, "one pass ends on the last frame");
    assert_eq!(frame(1.0, 1.0, 0.5), 2, "half a pass holds where it got to");
}

/// M21 21.94 fidelity check (Godot's turbulence "modifies a particle's movement direction and
/// speed, but it doesn't create any"; each particle's influence is drawn between
/// `turbulence_influence_min` and `max`, times `turbulence_influence_over_life`). Expected: a
/// particle at rest stays at rest; the push doubles with the speed; `life_scale` 0 stops it.
/// Before: the flow accelerated resting particles by its strength. After: as expected.
#[test]
fn curl_noise_steers_by_speed_and_its_life_scale() {
    let push = |v: [f32; 3], by_speed: u32, life: f32| {
        let mut p = particle(&[
            ("position", Value::Float3([0.3, 0.7, -0.2])),
            ("velocity", Value::Float3(v)),
        ]);
        let a = [
            ("strength", Value::F32(2.0)),
            ("frequency", Value::F32(0.5)),
            ("by_speed", Value::U32(by_speed)),
            ("life_scale", Value::F32(life)),
        ];
        run("curl_noise_force", &mut p, &a, &ctx(0.1));
        let w = f3(&p, "velocity");
        [w[0] - v[0], w[1] - v[1], w[2] - v[2]]
    };
    let len = |d: [f32; 3]| (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    assert!(
        len(push([0.0; 3], 0, 1.0)) > 0.0,
        "an acceleration moves resting particles"
    );
    assert_eq!(
        push([0.0; 3], 1, 1.0),
        [0.0; 3],
        "steering starts no motion"
    );
    let (slow, fast) = (push([1.0, 0.0, 0.0], 1, 1.0), push([2.0, 0.0, 0.0], 1, 1.0));
    assert!(
        close(len(fast), 2.0 * len(slow)),
        "{fast:?} vs 2 × {slow:?}"
    );
    assert_eq!(push([1.0, 0.0, 0.0], 1, 0.0), [0.0; 3], "life scale 0");
}

/// M21 21.94 fidelity check (Godot's `local_coords` off: particles "use world space and stay put
/// when the node moves"; attractors and colliders placed under the node move with it). Expected,
/// emitter moved up 5: the attractor pulls towards (0, 5, 0), the vortex spins round x = 0, z = 0
/// at y 5's line, and the plane at y 0 stops particles at y 5. Before: the effect simulated in
/// the emitter's space, so its old particles moved with it. After: world particles, followed
/// forces.
#[test]
fn followed_forces_are_placed_by_the_emitters_transform() {
    let set = moved_by(Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0)));
    let mut c = ctx(1.0);
    c.interfaces = Some(&set);
    let mut p = particle(&[
        ("position", Value::Float3([0.0, 5.0, 3.0])),
        ("velocity", Value::Float3([0.0; 3])),
    ]);
    let attract = [
        ("target", Value::Float3([0.0; 3])),
        ("strength", Value::F32(1.0)),
        ("follow", Value::U32(1)),
    ];
    run("point_attractor", &mut p, &attract, &c);
    assert_close3(
        f3(&p, "velocity"),
        [0.0, 0.0, -1.0],
        "pulled to the moved target",
    );
    let mut p = particle(&[
        ("position", Value::Float3([1.0, 9.0, 0.0])),
        ("velocity", Value::Float3([0.0; 3])),
    ]);
    let vortex = [
        ("center", Value::Float3([0.0; 3])),
        ("axis", Value::Float3([0.0, 1.0, 0.0])),
        ("strength", Value::F32(1.0)),
        ("follow", Value::U32(1)),
    ];
    run("vortex_force", &mut p, &vortex, &c);
    assert_close3(f3(&p, "velocity"), [0.0, 0.0, -1.0], "spun round the axis");
    let mut p = particle(&[
        ("position", Value::Float3([0.0, 4.5, 0.0])),
        ("velocity", Value::Float3([0.0, -1.0, 0.0])),
        ("size", Value::Float2([0.0, 0.0])),
    ]);
    let plane = [
        ("origin", Value::Float3([0.0; 3])),
        ("normal", Value::Float3([0.0, 1.0, 0.0])),
        ("follow", Value::U32(1)),
    ];
    run("collide_plane", &mut p, &plane, &c);
    assert_close3(
        f3(&p, "position"),
        [0.0, 5.0, 0.0],
        "pushed onto the moved plane",
    );
}
