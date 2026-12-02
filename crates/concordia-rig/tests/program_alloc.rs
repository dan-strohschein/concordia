//! Evaluation allocates nothing (12.2, 12.4b): a counting global allocator watches every built-in
//! unit run, in all three events, after the frame is made.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use concordia_core::math::{Quat, Vec3};
use concordia_rig::format::Value;
use concordia_rig::program::{RigEvent, compile};
use concordia_rig::unit::BuiltinUnits;
use concordia_rig::world::{Hit, RigWorld};
use concordia_scene::builtin::Transform;
use support::arm::{at, lit, rig, skeleton};

/// Counts allocations made on a thread while it is watching.
struct Counting;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

fn note() {
    if WATCHING.try_with(Cell::get).unwrap_or(false) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: every call is forwarded unchanged to the system allocator; counting has no effect on
// the memory handed out.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller upholds `alloc`'s contract, which `System` shares.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: `ptr` came from this allocator, which is `System` underneath.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, which is `System` underneath.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    WATCHING.with(|w| w.set(true));
    f();
    WATCHING.with(|w| w.set(false));
    ALLOCATIONS.load(Ordering::Relaxed) - before
}

#[test]
fn evaluation_allocates_nothing() {
    let turn = lit(&Transform {
        rotation: Quat::from_rotation_z(0.4),
        ..at(0.2, 0.1, 0.0)
    });
    let rig = rig(&format!(
        r#"params: {{ "gain": F32(0.5) }},
        controls: {{
            "goal": Control(value: Transform, space: Bone("spine")),
            "aim": Control(value: Vec3, space: World),
            "spin": Control(value: Rotation, space: Control("goal")),
            "amount": Control(value: F32, limits: (min: F32(0.0), max: F32(1.0))),
            "flag": Control(value: Bool),
        }},
        units: {{
            "arm": GetBone(bone: "arm", space: World),
            "local": GetBone(bone: "hand", space: Local),
            "gain": GetParam(param: "gain"),
            "goal": GetControl(control: "goal"),
            "add": Add(a: Control("aim"), b: Lit(Vec3((1.0, 0.0, 0.0)))),
            "sub": Sub(a: Out("add", "result"), b: Lit(Vec3((0.0, 1.0, 0.0)))),
            "mul": Mul(a: Out("goal", "value"), b: Bone("hand")),
            "lerp": Lerp(a: Control("spin"), b: Lit(Rotation((0.0, 0.0, 0.0, 1.0))), t: Out("gain", "value")),
            "clamp": Clamp(value: Out("sub", "result"), min: Lit(Vec3((-1.0, -1.0, -1.0))), max: Lit(Vec3((1.0, 1.0, 1.0)))),
            "remap": Remap(value: Control("amount"), from_min: Lit(F32(0.0)), from_max: Lit(F32(1.0)), to_min: Lit(F32(0.2)), to_max: Lit(F32(0.8)), clamp: true),
            "norm": Normalize(value: Out("clamp", "result")),
            "cross": Cross(a: Out("norm", "result"), b: Lit(Vec3((0.0, 0.0, 1.0)))),
            "dot": Dot(a: Out("cross", "result"), b: Out("norm", "result")),
            "euler": QuatFromEuler(degrees: Out("cross", "result"), order: Yxz),
            "axis": QuatFromAxisAngle(axis: Out("norm", "result"), degrees: Out("dot", "result")),
            "blend": BlendTransforms(a: Out("arm", "transform"), b: Out("mul", "result"), weight: Out("remap", "result")),
            "compose": Compose(parent: Out("blend", "result"), child: Out("local", "transform")),
            "inverse": Inverse(value: Out("compose", "result")),
            "project": ProjectOnPlane(value: Out("sub", "result"), normal: Lit(Vec3((0.0, 1.0, 0.0)))),
            "set_arm": SetBone(bone: "arm", space: World, value: Out("blend", "result"), weight: Out("remap", "result"), propagate: false),
            "set_hand": SetBone(bone: "hand", space: Component, value: Out("inverse", "result"), weight: Lit(F32(0.5)), propagate: true),
            "set_spine": SetBone(bone: "spine", space: Local, value: {turn}, weight: Lit(F32(1.0)), propagate: false),
            "store_spin": SetControl(control: "spin", value: Out("euler", "result")),
            "store_axis": SetControl(control: "spin", value: Out("axis", "result")),
            "store_aim": SetControl(control: "aim", value: Out("project", "result")),
            "from_bone": SetControlFromBone(control: "goal", bone: "finger"),
        }},
        setup: ["from_bone"],
        forward: ["set_spine", "set_arm", "set_hand", "store_spin", "store_axis", "store_aim"],
        backward: ["from_bone", "store_aim"]"#
    ));
    let program = compile(&rig, &skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"));
    let mut frame = program.frame();
    let pose = skeleton().rest_pose();
    let amount = program.control("amount").unwrap();
    frame.set_world(at(1.0, 0.0, 2.0)).unwrap();

    assert!(
        allocations(|| drop(std::hint::black_box(vec![0u8; 16]))) > 0,
        "the counter sees allocations"
    );
    let made = allocations(|| {
        for i in 0..50 {
            frame.set_pose(&pose).unwrap();
            frame
                .set_control(amount, Value::F32(i as f32 / 50.0))
                .unwrap();
            for event in RigEvent::ALL {
                program.evaluate(event, &mut frame).unwrap();
            }
        }
    });
    assert_eq!(made, 0, "allocations during evaluation");
    assert_eq!(frame.stats().rejected_writes, 0);
    assert!(frame.pose().bones.iter().all(|t| t.translation.is_finite()));
    assert_ne!(
        frame.pose().bones[2].translation,
        Vec3::new(1.0, 0.0, 0.0),
        "the rig ran"
    );
}

/// A floor at y = 0 that answers ray casts without allocating.
struct Floor;

impl RigWorld for Floor {
    fn raycast(&self, from: Vec3, dir: Vec3, max_distance: f32) -> Option<Hit> {
        let distance = -from.y / dir.y;
        (distance.is_finite() && (0.0..=max_distance).contains(&distance)).then(|| Hit {
            position: from + dir * distance,
            normal: Vec3::Y,
            distance,
        })
    }
}

#[test]
fn evaluation_allocates_nothing_with_every_builtin_unit() {
    let rig = rig(r#"controls: {
            "goal": Control(value: Transform, initial: Transform((translation: (0.3, 1.2, 0.4), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))),
            "reach": Control(value: Vec3, initial: Vec3((0.2, 1.4, 0.6))),
            "ground": Control(value: Vec3),
            "landed": Control(value: Bool),
        },
        units: {
            "two_bone": TwoBoneIk(root: "arm", mid: "hand", tip: "finger", target: Control("goal"), pole: Lit(Vec3((0.0, 0.0, 2.0))), max_stretch: Lit(F32(1.2)), weight: Lit(F32(0.7))),
            "fabrik": FabrikIk(chain: ["spine", "arm", "hand", "finger"], target: Control("reach"), tolerance: 0.0001, max_iterations: 20, weight: Lit(F32(1.0))),
            "ccd": CcdIk(chain: ["spine", "arm", "hand", "finger"], target: Control("reach"), tolerance: 0.0001, max_iterations: 20, damping_deg: 15.0, weight: Lit(F32(0.5))),
            "aim": Aim(bone: "hand", target: Control("reach"), aim_axis: PosX, up_axis: PosY, up_target: Some(Lit(Vec3((0.0, 5.0, 0.0)))), weight: Lit(F32(1.0))),
            "look": LookAt(chain: ["spine", "arm", "hand"], weights: [0.2, 0.3, 0.5], target: Control("reach"), aim_axis: PosX, up_axis: PosY, limit_deg: Lit(F32(50.0))),
            "parent": ParentConstraint(bone: "leg", parent: Control("goal"), weight: Lit(F32(0.5)), maintain_offset: true),
            "position": PositionConstraint(bone: "leg", target: Control("reach"), weight: Lit(F32(0.5)), maintain_offset: true),
            "rotation": RotationConstraint(bone: "leg", target: Control("goal"), weight: Lit(F32(0.5)), maintain_offset: false),
            "scale": ScaleConstraint(bone: "leg", target: Control("goal"), weight: Lit(F32(0.5)), maintain_offset: true),
            "limit": LimitRotation(bone: "hand", swing_deg: Lit(F32(30.0)), twist_deg: Lit(F32(20.0))),
            "turn": QuatFromAxisAngle(axis: Lit(Vec3((0.0, 1.0, 0.0))), degrees: Lit(F32(40.0))),
            "spread": DistributeRotation(chain: ["arm", "hand"], rotation: Out("turn", "result"), weights: [0.5, 0.5]),
            "probe": GroundProbe(from: Control("reach"), direction: Lit(Vec3((0.0, -1.0, 0.0))), max_distance: Lit(F32(10.0))),
            "store_ground": SetControl(control: "ground", value: Out("probe", "position")),
            "store_landed": SetControl(control: "landed", value: Out("probe", "hit")),
        },
        forward: ["two_bone", "fabrik", "ccd", "aim", "look", "parent", "position", "rotation", "scale", "limit", "spread", "store_ground", "store_landed"]"#);
    let program = compile(&rig, &skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"));
    let mut frame = program.frame();
    frame.set_rig_world(Some(Arc::new(Floor)));
    frame.set_world(at(0.5, 0.0, -1.0)).unwrap();
    let pose = skeleton().rest_pose();
    let reach = program.control("reach").unwrap();
    let landed = program.control("landed").unwrap();

    assert!(
        allocations(|| drop(std::hint::black_box(vec![0u8; 16]))) > 0,
        "the counter sees allocations"
    );
    let made = allocations(|| {
        for i in 0..50 {
            frame.set_pose(&pose).unwrap();
            let t = i as f32 / 50.0;
            frame
                .set_control(reach, Value::Vec3(Vec3::new(0.2 + t, 1.4 - t, 0.6)))
                .unwrap();
            for event in RigEvent::ALL {
                program.evaluate(event, &mut frame).unwrap();
            }
        }
    });
    assert_eq!(made, 0, "allocations during evaluation");
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(frame.stats().solvers.len(), 11, "{:?}", frame.stats());
    assert!(frame.stats().ik_iterations > 0);
    assert_eq!(
        frame.control(landed),
        Some(Value::Bool(true)),
        "the probe ran"
    );
    assert!(
        frame
            .pose()
            .bones
            .iter()
            .all(|t| t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite())
    );
}
