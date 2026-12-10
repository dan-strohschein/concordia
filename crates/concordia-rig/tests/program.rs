//! The rig compiler and evaluator (12.2): order, pure-once, pose spaces, exactness,
//! determinism, binding errors and the boundary checks.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use concordia_anim::Pose;
use concordia_core::math::{Quat, Vec3};
use concordia_rig::format::Value;
use concordia_rig::program::{
    Operand, Register, RigError, RigEvent, RigFrame, RigProgram, compile,
};
use concordia_rig::unit::{
    BuiltinUnits, OutputDesc, PinType, Purity, RigUnit, UnitCatalog, UnitDescriptor,
};
use concordia_rig::{RigDiagnosticKind, read_rig, read_rig_with};
use concordia_scene::builtin::Transform;
use proptest::prelude::*;
use support::arm::*;

fn program(body: &str) -> RigProgram {
    compile(&rig(body), &skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"))
}

fn forward(program: &RigProgram) -> RigFrame {
    let mut frame = program.frame();
    program
        .evaluate(RigEvent::Forward, &mut frame)
        .expect("evaluates");
    frame
}

fn control(program: &RigProgram, frame: &RigFrame, name: &str) -> Option<Value> {
    frame.control(program.control(name).expect("a control"))
}

// --- Order -------------------------------------------------------------------------------------

/// A random rig: pure `Add` units over earlier ones, and `SetControl` units reading them.
#[derive(Debug, Clone)]
struct Graph {
    /// Each pure unit's two operands: an earlier pure unit, or a literal.
    pure: Vec<[Option<usize>; 2]>,
    /// Each mutating unit's pure source.
    sets: Vec<usize>,
    /// Unit names: pure units first, then mutating ones.
    names: Vec<String>,
    /// The forward list, as indices into `sets`.
    forward: Vec<usize>,
}

impl Graph {
    fn operand(&self, src: Option<usize>) -> String {
        match src {
            Some(p) => format!("Out({:?}, \"result\")", self.names[p]),
            None => "Lit(F32(1.0))".into(),
        }
    }

    /// Every unit's text entry, keyed by name.
    fn entries(&self) -> Vec<String> {
        let pure = self.pure.iter().enumerate().map(|(i, [a, b])| {
            format!(
                "{:?}: Add(a: {}, b: {})",
                self.names[i],
                self.operand(*a),
                self.operand(*b)
            )
        });
        let n = self.pure.len();
        let sets = self.sets.iter().enumerate().map(|(k, &src)| {
            format!(
                "{:?}: SetControl(control: \"c{k}\", value: {})",
                self.names[n + k],
                self.operand(Some(src))
            )
        });
        pure.chain(sets).collect()
    }

    /// The rig text with its units in the order `perm` gives.
    fn text(&self, perm: &[usize]) -> String {
        let entries = self.entries();
        let units: Vec<&str> = perm.iter().map(|&i| entries[i].as_str()).collect();
        let controls: Vec<String> = (0..self.sets.len())
            .map(|k| format!("\"c{k}\": Control(value: F32)"))
            .collect();
        let n = self.pure.len();
        let forward: Vec<String> = self
            .forward
            .iter()
            .map(|&k| format!("{:?}", self.names[n + k]))
            .collect();
        rig_text(&format!(
            "controls: {{ {} }}, units: {{ {} }}, forward: [{}]",
            controls.join(", "),
            units.join(", "),
            forward.join(", ")
        ))
    }

    /// The order the plan specifies, computed independently: each listed unit after the pure
    /// units it needs that haven't run, depth first, dependencies taken in name order.
    fn expected(&self) -> Vec<String> {
        let n = self.pure.len();
        let deps = |u: usize| -> Vec<usize> {
            let mut d: Vec<usize> = if u < n {
                self.pure[u].iter().flatten().copied().collect()
            } else {
                vec![self.sets[u - n]]
            };
            d.sort_by(|a, b| self.names[*a].cmp(&self.names[*b]));
            d.dedup();
            d
        };
        fn pull(
            u: usize,
            deps: &dyn Fn(usize) -> Vec<usize>,
            seen: &mut Vec<bool>,
            out: &mut Vec<usize>,
        ) {
            for d in deps(u) {
                if !seen[d] {
                    seen[d] = true;
                    pull(d, deps, seen, out);
                    out.push(d);
                }
            }
        }
        let mut seen = vec![false; n];
        let mut out = Vec::new();
        for &k in &self.forward {
            pull(n + k, &deps, &mut seen, &mut out);
            out.push(n + k);
        }
        out.into_iter().map(|u| self.names[u].clone()).collect()
    }
}

fn graph() -> impl Strategy<Value = Graph> {
    (1usize..8, 1usize..5).prop_flat_map(|(n, m)| {
        let pure = (0..n)
            .map(|i| {
                let src = if i == 0 {
                    Just(None).boxed()
                } else {
                    proptest::option::of(0..i).boxed()
                };
                [src.clone(), src]
            })
            .collect::<Vec<_>>();
        let sets = proptest::collection::vec(0..n, m);
        let pool: Vec<String> = (0..n + m)
            .map(|i| format!("u{:02}", (i * 7) % 97))
            .collect();
        let names = Just(pool).prop_shuffle();
        let forward = Just((0..m).collect::<Vec<_>>()).prop_shuffle();
        (pure, sets, names, forward).prop_map(|(pure, sets, names, forward)| Graph {
            pure,
            sets,
            names,
            forward,
        })
    })
}

fn compiled_order(text: &str) -> Vec<String> {
    let rig = read_rig(text).unwrap_or_else(|e| panic!("{e:#?}\n{text}"));
    let program = compile(&rig, &skeleton(), &BuiltinUnits).expect("compiles");
    program
        .order(RigEvent::Forward)
        .map(str::to_owned)
        .collect()
}

proptest! {
    #[test]
    fn compiled_order_is_deterministic_and_independent_of_map_order(
        (g, perm) in graph().prop_flat_map(|g| {
            let total = g.pure.len() + g.sets.len();
            (Just(g), Just((0..total).collect::<Vec<_>>()).prop_shuffle())
        })
    ) {
        let identity: Vec<usize> = (0..perm.len()).collect();
        let first = compiled_order(&g.text(&identity));
        let shuffled = compiled_order(&g.text(&perm));
        prop_assert_eq!(&first, &shuffled);
        prop_assert_eq!(&first, &compiled_order(&g.text(&identity)));
        prop_assert_eq!(first, g.expected());
    }
}

#[test]
fn ties_between_dependencies_are_broken_by_name() {
    // `sum` reads `zeta` first and `alpha` second; `alpha` runs first anyway.
    let p = program(
        r#"controls: { "out": Control(value: F32) },
        units: {
            "zeta": Add(a: Lit(F32(1.0)), b: Lit(F32(2.0))),
            "alpha": Add(a: Lit(F32(3.0)), b: Lit(F32(4.0))),
            "sum": Add(a: Out("zeta", "result"), b: Out("alpha", "result")),
            "set": SetControl(control: "out", value: Out("sum", "result")),
        },
        forward: ["set"]"#,
    );
    let order: Vec<&str> = p.order(RigEvent::Forward).collect();
    assert_eq!(order, ["alpha", "zeta", "sum", "set"]);
    assert_eq!(p.order(RigEvent::Setup).count(), 0);
}

// --- Pure units run once -----------------------------------------------------------------------

/// A pure custom unit that counts its runs and gives 2.
struct Counter {
    desc: UnitDescriptor,
    runs: AtomicUsize,
}

impl RigUnit for Counter {
    fn descriptor(&self) -> &UnitDescriptor {
        &self.desc
    }

    fn evaluate(&self, _inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        self.runs.fetch_add(1, Ordering::Relaxed);
        frame.set_output(outputs[0], Value::F32(2.0));
    }
}

struct Catalog(Arc<Counter>);

impl UnitCatalog for Catalog {
    fn custom(&self, name: &str) -> Option<UnitDescriptor> {
        (name == "test/count").then(|| self.0.desc.clone())
    }

    fn custom_unit(&self, name: &str) -> Option<Arc<dyn RigUnit>> {
        (name == "test/count").then(|| Arc::clone(&self.0) as Arc<dyn RigUnit>)
    }
}

fn counter() -> Arc<Counter> {
    Arc::new(Counter {
        desc: UnitDescriptor {
            name: "test/count".into(),
            doc: "Counts its runs.".into(),
            purity: Purity::Pure,
            invertible: false,
            inputs: Vec::new(),
            outputs: vec![OutputDesc {
                name: "value".into(),
                ty: PinType::Is(concordia_rig::format::ControlValue::F32),
                doc: "Two.".into(),
            }],
        },
        runs: AtomicUsize::new(0),
    })
}

#[test]
fn pure_units_run_once_per_evaluation_even_with_many_users() {
    let count = counter();
    let catalog = Catalog(Arc::clone(&count));
    let text = rig_text(
        r#"controls: {
            "x": Control(value: F32), "y": Control(value: F32), "z": Control(value: F32),
        },
        units: {
            "n": Custom(unit: "test/count"),
            "a": SetControl(control: "x", value: Out("n", "value")),
            "b": SetControl(control: "y", value: Out("n", "value")),
            "twice": Add(a: Out("n", "value"), b: Out("n", "value")),
            "c": SetControl(control: "z", value: Out("twice", "result")),
        },
        forward: ["a", "b", "c"],
        backward: ["c", "a"]"#,
    );
    let rig = read_rig_with(&text, None, &catalog).unwrap_or_else(|e| panic!("{e:#?}"));
    let program = compile(&rig, &skeleton(), &catalog).unwrap_or_else(|e| panic!("{e}"));
    let order: Vec<&str> = program.order(RigEvent::Forward).collect();
    assert_eq!(order, ["n", "a", "b", "twice", "c"]);

    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(count.runs.load(Ordering::Relaxed), 1);
    assert_eq!(frame.stats().units_run, 5);
    assert_eq!(control(&program, &frame, "x"), Some(Value::F32(2.0)));
    assert_eq!(control(&program, &frame, "y"), Some(Value::F32(2.0)));
    assert_eq!(control(&program, &frame, "z"), Some(Value::F32(4.0)));

    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(count.runs.load(Ordering::Relaxed), 2, "once per evaluation");
    program.evaluate(RigEvent::Backward, &mut frame).unwrap();
    assert_eq!(
        count.runs.load(Ordering::Relaxed),
        3,
        "each event pulls its own"
    );
    assert_eq!(frame.stats().units_run, 4);
}

// --- Pose spaces -------------------------------------------------------------------------------

/// A rig that writes `arm` with `set` (a `SetBone` body) and then reads `hand` in component space.
fn set_arm(set: &str) -> RigProgram {
    program(&format!(
        r#"controls: {{ "hand_c": Control(value: Transform), "arm_before": Control(value: Transform) }},
        units: {{
            "before": GetBone(bone: "arm", space: Component),
            "keep": SetControl(control: "arm_before", value: Out("before", "transform")),
            "place": SetBone({set}),
            "hand": GetBone(bone: "hand", space: Component),
            "read": SetControl(control: "hand_c", value: Out("hand", "transform")),
        }},
        forward: ["keep", "place", "read"]"#
    ))
}

fn expect_local(frame: &RigFrame, bone: usize, want: Transform) {
    let got = frame.pose().bones[bone];
    assert!(
        close(&got, &want, 1e-5),
        "bone {bone}: {got:?}\nwant {want:?}"
    );
}

#[test]
fn set_bone_in_component_space_matches_hand_computed_transforms() {
    let target = lit(&at(1.0, 2.0, 0.0));
    // The arm's parent frame is spine · offset: translation (0, 1, 0.5), 90° about z, so
    // component (1, 2, 0) is local R(−90°)·(1, 1, −0.5) = (1, −1, −0.5), turned −90°.
    let placed = Transform {
        rotation: about_z(-90.0),
        ..at(1.0, -1.0, -0.5)
    };

    let p = set_arm(&format!(
        "bone: \"arm\", space: Component, value: {target}, weight: Lit(F32(1.0)), propagate: true"
    ));
    let frame = forward(&p);
    let before = Transform {
        rotation: about_z(90.0),
        ..at(0.0, 2.0, 0.5)
    };
    assert!(close(
        &as_transform(control(&p, &frame, "arm_before")),
        &before,
        1e-5
    ));
    expect_local(&frame, ARM, placed);
    // The hand follows: (1, 2, 0) + (0.5, 0, 0).
    assert!(close(
        &as_transform(control(&p, &frame, "hand_c")),
        &at(1.5, 2.0, 0.0),
        1e-5
    ));

    // Without propagation the hand stays at (0, 2.5, 0.5), 90° about z.
    let p = set_arm(&format!(
        "bone: \"arm\", space: Component, value: {target}, weight: Lit(F32(1.0)), propagate: false"
    ));
    let frame = forward(&p);
    expect_local(&frame, ARM, placed);
    let kept = Transform {
        rotation: about_z(90.0),
        ..at(0.0, 2.5, 0.5)
    };
    assert!(close(
        &as_transform(control(&p, &frame, "hand_c")),
        &kept,
        1e-5
    ));
    expect_local(
        &frame,
        HAND,
        Transform {
            rotation: about_z(90.0),
            ..at(-1.0, 0.5, 0.5)
        },
    );

    // Half weight: halfway in component space, (0.5, 2, 0.25) at 45°, so local
    // R(−90°)·(0.5, 1, −0.25) = (1, −0.5, −0.25) at −45°.
    let p = set_arm(&format!(
        "bone: \"arm\", space: Component, value: {target}, weight: Lit(F32(0.5)), propagate: true"
    ));
    expect_local(
        &forward(&p),
        ARM,
        Transform {
            rotation: about_z(-45.0),
            ..at(1.0, -0.5, -0.25)
        },
    );

    // World space, with the skeleton at (10, 0, 0): world (11, 2, 0) is component (1, 2, 0).
    let p = set_arm(&format!(
        "bone: \"arm\", space: World, value: {}, weight: Lit(F32(1.0)), propagate: true",
        lit(&at(11.0, 2.0, 0.0))
    ));
    let mut frame = p.frame();
    frame.set_world(at(10.0, 0.0, 0.0)).unwrap();
    p.evaluate(RigEvent::Forward, &mut frame).unwrap();
    expect_local(&frame, ARM, placed);

    // Local space writes the value itself.
    let local = Transform {
        rotation: Quat::from_rotation_x(0.3),
        ..at(2.0, 0.0, 0.0)
    };
    let p = set_arm(&format!(
        "bone: \"arm\", space: Local, value: {}, weight: Lit(F32(1.0)), propagate: true",
        lit(&local)
    ));
    assert_eq!(bits(&forward(&p).pose().bones[ARM]), bits(&local));
}

#[test]
fn set_bone_in_world_space_under_a_turned_world_and_offset_matches_hand_computed_transforms() {
    // World W = T(5, 0, 0)·R(90°); tip's parent frame = base · offset = T(0, 2, 0)·R(90°).
    let rig = rig(&format!(
        r#"controls: {{ "before": Control(value: Transform) }},
        units: {{
            "read": GetBone(bone: "tip", space: World),
            "keep": SetControl(control: "before", value: Out("read", "transform")),
            "place": SetBone(bone: "tip", space: World, value: {}, weight: Lit(F32(1.0)), propagate: true),
        }},
        forward: ["keep", "place"]"#,
        lit(&at(5.0, 2.0, 0.0))
    ));
    let p = compile(&rig, &bent_skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"));
    let mut frame = p.frame();
    frame
        .set_world(Transform {
            rotation: about_z(90.0),
            ..at(5.0, 0.0, 0.0)
        })
        .unwrap();
    p.evaluate(RigEvent::Forward, &mut frame).unwrap();
    // At rest the tip is at component (0, 2, 0) + R(90°)·(0.5, 0, 0) = (0, 2.5, 0), turned 180°;
    // in the world (5, 0, 0) + R(90°)·(0, 2.5, 0) = (2.5, 0, 0), turned 270°.
    let before = as_transform(control(&p, &frame, "before"));
    let want = Transform {
        rotation: about_z(-90.0),
        ..at(2.5, 0.0, 0.0)
    };
    assert!(close(&before, &want, 1e-5), "{before:?}");
    // World (5, 2, 0) is component W⁻¹·(5, 2, 0) = R(−90°)·(0, 2, 0) = (2, 0, 0), turned −90°;
    // local = R(−90°)·((2, 0, 0) − (0, 2, 0)) = (−2, −2, 0), turned −180°.
    expect_local(
        &frame,
        1,
        Transform {
            rotation: about_z(180.0),
            ..at(-2.0, -2.0, 0.0)
        },
    );
}

#[test]
fn a_write_marks_every_cached_descendant_stale() {
    let p = program(&format!(
        r#"controls: {{
            "hand_before": Control(value: Transform), "hand_after": Control(value: Transform),
            "finger_before": Control(value: Transform),
            "finger_after": Control(value: Transform),
        }},
        units: {{
            "hand_0": GetBone(bone: "hand", space: Component),
            "finger_0": GetBone(bone: "finger", space: Component),
            "keep": SetControl(control: "hand_before", value: Out("hand_0", "transform")),
            "keep_finger": SetControl(control: "finger_before", value: Out("finger_0", "transform")),
            "place": SetBone(bone: "arm", space: Component, value: {}, weight: Lit(F32(1.0)), propagate: true),
            "hand_1": GetBone(bone: "hand", space: Component),
            "finger_1": GetBone(bone: "finger", space: Component),
            "after": SetControl(control: "hand_after", value: Out("hand_1", "transform")),
            "after_finger": SetControl(control: "finger_after", value: Out("finger_1", "transform")),
        }},
        forward: ["keep", "keep_finger", "place", "after", "after_finger"]"#,
        lit(&at(1.0, 2.0, 0.0))
    ));
    let frame = forward(&p);
    let read = |n| as_transform(control(&p, &frame, n));
    let turned = |x, y, z| Transform {
        rotation: about_z(90.0),
        ..at(x, y, z)
    };
    assert!(close(&read("hand_before"), &turned(0.0, 2.5, 0.5), 1e-5));
    assert!(close(&read("finger_before"), &turned(0.0, 2.6, 0.5), 1e-5));
    // Both were cached before the arm moved; both follow it.
    assert!(
        close(&read("hand_after"), &at(1.5, 2.0, 0.0), 1e-5),
        "{:?}",
        read("hand_after")
    );
    assert!(
        close(&read("finger_after"), &at(1.6, 2.0, 0.0), 1e-5),
        "{:?}",
        read("finger_after")
    );
}

#[test]
fn writes_that_are_not_finite_or_not_expressible_are_refused_and_counted() {
    // A composition that overflows gives a non-finite SetBone value; a control in the space of
    // a zero-scale bone can't be written (the space has no inverse).
    let huge = "Lit(Transform((translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1e30, 1e30, 1e30))))";
    let p = program(&format!(
        r#"controls: {{ "in_arm": Control(value: Vec3, space: Bone("arm")) }},
        units: {{
            "overflow": Compose(parent: {huge}, child: {huge}),
            "blow_up": SetBone(bone: "hand", space: Local, value: Out("overflow", "result"), weight: Lit(F32(1.0)), propagate: true),
            "squash": SetControl(control: "in_arm", value: Lit(Vec3((1.0, 1.0, 1.0)))),
        }},
        forward: ["blow_up", "squash"]"#
    ));
    let mut pose = skeleton().rest_pose();
    pose.bones[ARM].scale = Vec3::ZERO;
    let mut frame = p.frame();
    frame.set_pose(&pose).unwrap();
    let slot = p.control("in_arm").unwrap();
    let before = frame.control(slot);
    p.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(frame.stats().rejected_writes, 2);
    assert_eq!(
        pose_bits(frame.pose()),
        pose_bits(&pose),
        "the pose is unchanged"
    );
    assert_eq!(frame.control(slot), before, "the control is unchanged");
    // The count is per evaluation.
    frame.set_pose(&skeleton().rest_pose()).unwrap();
    p.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(
        frame.stats().rejected_writes,
        1,
        "only the overflow, once the arm has scale"
    );
}

/// A pose away from rest, so "unchanged" can't pass by accident.
fn posed() -> Pose {
    let mut pose = skeleton().rest_pose();
    for (j, t) in pose.bones.iter_mut().enumerate() {
        let f = j as f32 + 1.0;
        t.translation += Vec3::new(0.1 * f, -0.07 * f, 0.03 * f);
        t.rotation = (Quat::from_rotation_y(0.2 * f) * t.rotation).normalize();
        t.scale = Vec3::splat(1.0 + 0.01 * f);
    }
    pose
}

#[test]
fn untouched_bones_are_bit_identical_to_the_input_pose() {
    let input = posed();
    let run = |p: &RigProgram| {
        let mut frame = p.frame();
        frame.set_pose(&input).unwrap();
        p.evaluate(RigEvent::Forward, &mut frame).unwrap();
        frame.pose().clone()
    };

    // The spine moves without propagating, so its child (the arm) is rewritten; nothing else is.
    let p = program(&format!(
        r#"controls: {{ "seen": Control(value: Transform) }},
        units: {{
            "read": GetBone(bone: "finger", space: World),
            "see": SetControl(control: "seen", value: Out("read", "transform")),
            "turn": SetBone(bone: "spine", space: Component, value: {}, weight: Lit(F32(0.7)), propagate: false),
        }},
        forward: ["see", "turn"]"#,
        lit(&at(0.3, 0.2, 0.1))
    ));
    let out = run(&p);
    for j in [ROOT, HAND, FINGER, LEG] {
        assert_eq!(bits(&out.bones[j]), bits(&input.bones[j]), "bone {j}");
    }
    assert_ne!(bits(&out.bones[SPINE]), bits(&input.bones[SPINE]));
    assert_ne!(bits(&out.bones[ARM]), bits(&input.bones[ARM]));

    // A zero weight writes nothing, and reads write nothing.
    let p = program(&format!(
        r#"units: {{
            "turn": SetBone(bone: "arm", space: World, value: {}, weight: Lit(F32(0.0)), propagate: true),
        }},
        forward: ["turn"]"#,
        lit(&at(5.0, 5.0, 5.0))
    ));
    assert_eq!(pose_bits(&run(&p)), pose_bits(&input));
}

// --- Determinism -------------------------------------------------------------------------------

fn determinism_rig() -> RigProgram {
    program(
        r#"params: { "gain": F32(0.5) },
        controls: {
            "target": Control(value: Transform),
            "amount": Control(value: F32),
            "offset": Control(value: Vec3, space: Bone("spine")),
            "out": Control(value: Vec3),
        },
        units: {
            "toward": BlendTransforms(a: Bone("hand"), b: Control("target"), weight: Control("amount")),
            "hand": SetBone(bone: "hand", space: Component, value: Out("toward", "result"), weight: Param("gain"), propagate: false),
            "twist": QuatFromEuler(degrees: Lit(Vec3((10.0, 20.0, 30.0))), order: Zyx),
            "spin": Compose(parent: Bone("spine"), child: Lit(Transform((translation: (0.0, 0.1, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0))))),
            "spine": SetBone(bone: "spine", space: Component, value: Out("spin", "result"), weight: Control("amount"), propagate: true),
            "sum": Add(a: Control("offset"), b: Lit(Vec3((0.1, 0.2, 0.3)))),
            "store": SetControl(control: "out", value: Out("sum", "result")),
        },
        forward: ["hand", "spine", "store"]"#,
    )
}

fn arb_transform() -> impl Strategy<Value = Transform> {
    (
        prop::array::uniform3(-3.0f32..3.0),
        prop::array::uniform3(-3.2f32..3.2),
        prop::array::uniform3(0.5f32..2.0),
    )
        .prop_map(|(t, r, s)| Transform {
            translation: Vec3::from(t),
            rotation: Quat::from_euler(concordia_core::math::EulerRot::XYZ, r[0], r[1], r[2]),
            scale: Vec3::from(s),
        })
}

proptest! {
    #[test]
    fn same_inputs_give_bit_identical_pose(
        target in arb_transform(),
        amount in 0.0f32..=1.0,
        offset in prop::array::uniform3(-2.0f32..2.0),
        bones in prop::collection::vec(arb_transform(), 6),
    ) {
        let pose = Pose { bones, properties: Vec::new() };
        let run = |p: &RigProgram, frame: &mut RigFrame| {
            frame.set_pose(&pose).unwrap();
            frame.set_control(p.control("target").unwrap(), Value::Transform(target)).unwrap();
            frame.set_control(p.control("amount").unwrap(), Value::F32(amount)).unwrap();
            frame.set_control(p.control("offset").unwrap(), Value::Vec3(Vec3::from(offset))).unwrap();
            p.evaluate(RigEvent::Forward, frame).unwrap();
            (pose_bits(frame.pose()), format!("{:?}", frame.control(p.control("out").unwrap())))
        };
        let p = determinism_rig();
        let mut a = p.frame();
        let mut b = p.frame();
        let first = run(&p, &mut a);
        prop_assert_eq!(&first, &run(&p, &mut b), "two frames");
        prop_assert_eq!(&first, &run(&p, &mut a), "one frame, twice");
        let q = determinism_rig();
        prop_assert_eq!(&first, &run(&q, &mut q.frame()), "a recompiled program");
    }
}

// --- Binding and the boundary ------------------------------------------------------------------

#[test]
fn binding_to_a_skeleton_without_a_named_bone_is_an_error() {
    let rig = rig(r#"units: {
            "grip": SetBone(bone: "hand", space: Local, value: Bone("hand"), weight: Lit(F32(1.0)), propagate: true),
        },
        forward: ["grip"]"#);
    let skeleton = skeleton_named(["root", "spine", "arm", "hands", "finger", "leg"]);
    let Err(RigError::Invalid(problems)) = compile(&rig, &skeleton, &BuiltinUnits) else {
        panic!("compiled against a skeleton without `hand`");
    };
    let bone = problems
        .iter()
        .find(|d| d.path == "/units/grip/SetBone/bone")
        .unwrap_or_else(|| panic!("{problems:#?}"));
    assert_eq!(bone.kind, RigDiagnosticKind::MissingBone);
    assert!(bone.message.contains("`hand`"), "{}", bone.message);
    assert!(
        bone.suggestion
            .as_deref()
            .is_some_and(|s| s.contains("hands")),
        "{bone:?}"
    );
    assert!(
        problems
            .iter()
            .any(|d| d.path.starts_with("/units/grip/SetBone/value")
                && d.kind == RigDiagnosticKind::MissingBone),
        "the input's bone too: {problems:#?}"
    );
    // The same rig binds to the skeleton that has the bone.
    compile(
        &rig,
        &skeleton_named(["root", "spine", "arm", "hand", "finger", "leg"]),
        &BuiltinUnits,
    )
    .expect("binds");
}

#[test]
fn nan_or_infinite_control_values_are_rejected_at_the_boundary() {
    let p = program(
        r#"params: { "gain": F32(1.0) },
        controls: {
            "f": Control(value: F32), "v": Control(value: Vec3),
            "r": Control(value: Rotation), "t": Control(value: Transform),
        }"#,
    );
    let mut frame = p.frame();
    let slot = |n| p.control(n).unwrap();
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    let bad: [(&str, Value); 6] = [
        ("f", Value::F32(nan)),
        ("f", Value::F32(-inf)),
        ("v", Value::Vec3(Vec3::new(0.0, inf, 0.0))),
        ("r", Value::Rotation(Quat::from_xyzw(nan, 0.0, 0.0, 1.0))),
        (
            "t",
            Value::Transform(Transform {
                scale: Vec3::splat(inf),
                ..Transform::default()
            }),
        ),
        (
            "t",
            Value::Transform(Transform {
                translation: Vec3::new(nan, 0.0, 0.0),
                ..Transform::default()
            }),
        ),
    ];
    let before: BTreeMap<&str, Option<Value>> = ["f", "v", "r", "t"]
        .into_iter()
        .map(|n| (n, frame.control(slot(n))))
        .collect();
    for (name, value) in bad {
        let err = frame.set_control(slot(name), value).expect_err(name);
        assert!(matches!(err, RigError::NonFinite { .. }), "{name}: {err}");
        assert!(err.to_string().contains(&format!("{name:?}")), "{err}");
    }
    for (name, value) in &before {
        assert_eq!(frame.control(slot(name)), *value, "{name} unchanged");
    }
    let gain = p.param("gain").unwrap();
    assert!(matches!(
        frame.set_param(gain, Value::F32(nan)),
        Err(RigError::NonFinite { .. })
    ));
    assert_eq!(frame.param(gain), Some(Value::F32(1.0)));

    // Other boundary checks: the kind, zero rotations, the pose and the world.
    assert!(matches!(
        frame.set_control(slot("f"), Value::Vec3(Vec3::ONE)),
        Err(RigError::WrongKind { .. })
    ));
    assert!(matches!(
        frame.set_control(
            slot("r"),
            Value::Rotation(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0))
        ),
        Err(RigError::ZeroRotation { .. })
    ));
    let mut pose = skeleton().rest_pose();
    pose.bones[HAND].translation.x = nan;
    assert!(matches!(
        frame.set_pose(&pose),
        Err(RigError::NonFinite { .. })
    ));
    pose.bones.pop();
    assert!(matches!(
        frame.set_pose(&pose),
        Err(RigError::PoseSize { .. })
    ));
    assert!(matches!(
        frame.set_world(Transform {
            scale: Vec3::ZERO,
            ..Transform::default()
        }),
        Err(RigError::SingularWorld)
    ));
    // Finite values go in.
    frame.set_control(slot("f"), Value::F32(2.5)).unwrap();
    assert_eq!(frame.control(slot("f")), Some(Value::F32(2.5)));
}

// --- The units ---------------------------------------------------------------------------------

/// Runs `units` (each stored into a control of the same name plus `_c`, of `kind`) and returns
/// each control's value.
fn run_math(cases: &[(&str, &str, &str)]) -> BTreeMap<String, Value> {
    let controls: Vec<String> = cases
        .iter()
        .map(|(n, kind, _)| format!("\"{n}_c\": Control(value: {kind})"))
        .collect();
    let mut units = Vec::new();
    let mut forward = Vec::new();
    for (n, _, unit) in cases {
        units.push(format!("\"{n}\": {unit}"));
        units.push(format!(
            "\"{n}_set\": SetControl(control: \"{n}_c\", value: Out(\"{n}\", \"result\"))"
        ));
        forward.push(format!("\"{n}_set\""));
    }
    let p = program(&format!(
        "controls: {{ {} }}, units: {{ {} }}, forward: [{}]",
        controls.join(", "),
        units.join(", "),
        forward.join(", ")
    ));
    let frame = forward_frame(&p);
    cases
        .iter()
        .map(|(n, _, _)| {
            (
                n.to_string(),
                control(&p, &frame, &format!("{n}_c")).unwrap(),
            )
        })
        .collect()
}

fn forward_frame(p: &RigProgram) -> RigFrame {
    forward(p)
}

fn t(x: f32, y: f32, z: f32, deg_z: f32) -> String {
    lit(&Transform {
        rotation: about_z(deg_z),
        ..at(x, y, z)
    })
}

#[test]
fn math_units_match_hand_computed_values() {
    let half_z = t(1.0, 0.0, 0.0, 90.0);
    let step = t(1.0, 0.0, 0.0, 0.0);
    let cases = [
        ("add", "F32", "Add(a: Lit(F32(1.5)), b: Lit(F32(2.0)))".to_owned()),
        ("add_v", "Vec3", "Add(a: Lit(Vec3((1.0, 2.0, 3.0))), b: Lit(Vec3((4.0, 5.0, 6.0))))".into()),
        ("sub", "F32", "Sub(a: Lit(F32(5.0)), b: Lit(F32(2.0)))".into()),
        ("sub_v", "Vec3", "Sub(a: Lit(Vec3((1.0, 2.0, 3.0))), b: Lit(Vec3((4.0, 6.0, 8.0))))".into()),
        ("mul", "F32", "Mul(a: Lit(F32(3.0)), b: Lit(F32(4.0)))".into()),
        ("mul_v", "Vec3", "Mul(a: Lit(Vec3((1.0, 2.0, 3.0))), b: Lit(Vec3((2.0, 3.0, 4.0))))".into()),
        ("mul_r", "Rotation", "Mul(a: Lit(Rotation((0.0, 0.0, 0.70710678, 0.70710678))), b: Lit(Rotation((0.0, 0.0, 0.70710678, 0.70710678))))".into()),
        ("mul_t", "Transform", format!("Mul(a: {half_z}, b: {step})")),
        ("lerp", "F32", "Lerp(a: Lit(F32(2.0)), b: Lit(F32(4.0)), t: Lit(F32(0.25)))".into()),
        ("lerp_r", "Rotation", "Lerp(a: Lit(Rotation((0.0, 0.0, 0.0, 1.0))), b: Lit(Rotation((0.0, 0.0, 0.70710678, 0.70710678))), t: Lit(F32(0.5)))".into()),
        ("clamp", "F32", "Clamp(value: Lit(F32(5.0)), min: Lit(F32(0.0)), max: Lit(F32(2.0)))".into()),
        ("clamp_v", "Vec3", "Clamp(value: Lit(Vec3((-1.0, 0.5, 3.0))), min: Lit(Vec3((0.0, 0.0, 0.0))), max: Lit(Vec3((1.0, 1.0, 1.0))))".into()),
        ("remap", "F32", "Remap(value: Lit(F32(5.0)), from_min: Lit(F32(0.0)), from_max: Lit(F32(10.0)), to_min: Lit(F32(100.0)), to_max: Lit(F32(200.0)), clamp: false)".into()),
        ("remap_out", "F32", "Remap(value: Lit(F32(15.0)), from_min: Lit(F32(0.0)), from_max: Lit(F32(10.0)), to_min: Lit(F32(100.0)), to_max: Lit(F32(200.0)), clamp: false)".into()),
        ("remap_clamped", "F32", "Remap(value: Lit(F32(15.0)), from_min: Lit(F32(0.0)), from_max: Lit(F32(10.0)), to_min: Lit(F32(200.0)), to_max: Lit(F32(100.0)), clamp: true)".into()),
        ("remap_reversed", "F32", "Remap(value: Lit(F32(2.5)), from_min: Lit(F32(0.0)), from_max: Lit(F32(10.0)), to_min: Lit(F32(200.0)), to_max: Lit(F32(100.0)), clamp: true)".into()),
        ("remap_flat", "F32", "Remap(value: Lit(F32(3.0)), from_min: Lit(F32(1.0)), from_max: Lit(F32(1.0)), to_min: Lit(F32(7.0)), to_max: Lit(F32(9.0)), clamp: false)".into()),
        ("normalize", "Vec3", "Normalize(value: Lit(Vec3((3.0, 0.0, 4.0))))".into()),
        ("normalize_zero", "Vec3", "Normalize(value: Lit(Vec3((0.0, 0.0, 0.0))))".into()),
        ("cross", "Vec3", "Cross(a: Lit(Vec3((1.0, 0.0, 0.0))), b: Lit(Vec3((0.0, 1.0, 0.0))))".into()),
        ("dot", "F32", "Dot(a: Lit(Vec3((1.0, 2.0, 3.0))), b: Lit(Vec3((4.0, 5.0, 6.0))))".into()),
        ("euler_xyz", "Rotation", "QuatFromEuler(degrees: Lit(Vec3((90.0, 90.0, 0.0))), order: Xyz)".into()),
        ("euler_zyx", "Rotation", "QuatFromEuler(degrees: Lit(Vec3((90.0, 90.0, 0.0))), order: Zyx)".into()),
        ("euler_yzx", "Rotation", "QuatFromEuler(degrees: Lit(Vec3((0.0, 90.0, 90.0))), order: Yzx)".into()),
        ("axis_angle", "Rotation", "QuatFromAxisAngle(axis: Lit(Vec3((0.0, 0.0, 2.0))), degrees: Lit(F32(90.0)))".into()),
        ("axis_zero", "Rotation", "QuatFromAxisAngle(axis: Lit(Vec3((0.0, 0.0, 0.0))), degrees: Lit(F32(90.0)))".into()),
        ("blend", "Transform", format!("BlendTransforms(a: {}, b: {}, weight: Lit(F32(0.5)))", t(0.0, 0.0, 0.0, 0.0), t(2.0, 0.0, 0.0, 90.0))),
        ("compose", "Transform", format!("Compose(parent: {half_z}, child: {step})")),
        ("inverse", "Transform", format!("Inverse(value: {})", t(1.0, 2.0, 3.0, 90.0))),
        ("inverse_flat", "Transform", "Inverse(value: Lit(Transform((translation: (1.0, 2.0, 3.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (0.0, 1.0, 1.0)))))".into()),
        ("project", "Vec3", "ProjectOnPlane(value: Lit(Vec3((1.0, 2.0, 3.0))), normal: Lit(Vec3((0.0, 2.0, 0.0))))".into()),
        ("project_zero", "Vec3", "ProjectOnPlane(value: Lit(Vec3((1.0, 2.0, 3.0))), normal: Lit(Vec3((0.0, 0.0, 0.0))))".into()),
    ];
    let cases: Vec<(&str, &str, &str)> =
        cases.iter().map(|(n, k, u)| (*n, *k, u.as_str())).collect();
    let got = run_math(&cases);
    let f = |n: &str| match got[n] {
        Value::F32(x) => x,
        ref other => panic!("{n}: {other:?}"),
    };
    let v = |n: &str| match got[n] {
        Value::Vec3(x) => x,
        ref other => panic!("{n}: {other:?}"),
    };
    let r = |n: &str| match got[n] {
        Value::Rotation(x) => x,
        ref other => panic!("{n}: {other:?}"),
    };
    let tr = |n: &str| as_transform(Some(got[n]));
    let same_r = |n: &str, want: Quat| {
        let q = r(n);
        assert!(q.dot(want).abs() > 1.0 - 1e-5, "{n}: {q:?}, want {want:?}");
    };
    let same_t = |n: &str, want: Transform| {
        assert!(
            close(&tr(n), &want, 1e-5),
            "{n}: {:?}, want {want:?}",
            tr(n)
        );
    };
    let deg = f32::to_radians;
    assert_eq!(f("add"), 3.5);
    assert_eq!(v("add_v"), Vec3::new(5.0, 7.0, 9.0));
    assert_eq!(f("sub"), 3.0);
    assert_eq!(v("sub_v"), Vec3::new(-3.0, -4.0, -5.0));
    assert_eq!(f("mul"), 12.0);
    assert_eq!(v("mul_v"), Vec3::new(2.0, 6.0, 12.0));
    same_r("mul_r", Quat::from_rotation_z(deg(180.0)));
    same_t(
        "mul_t",
        Transform {
            rotation: about_z(90.0),
            ..at(1.0, 1.0, 0.0)
        },
    );
    assert_eq!(f("lerp"), 2.5);
    same_r("lerp_r", Quat::from_rotation_z(deg(45.0)));
    assert_eq!(f("clamp"), 2.0);
    assert_eq!(v("clamp_v"), Vec3::new(0.0, 0.5, 1.0));
    assert_eq!(f("remap"), 150.0);
    assert_eq!(f("remap_out"), 250.0);
    assert_eq!(
        f("remap_clamped"),
        100.0,
        "clamped to the target range, whichever way it runs"
    );
    assert_eq!(
        f("remap_reversed"),
        175.0,
        "inside a reversed target range, clamping changes nothing"
    );
    assert_eq!(
        f("remap_flat"),
        7.0,
        "an empty source range gives the target's start"
    );
    assert!(v("normalize").abs_diff_eq(Vec3::new(0.6, 0.0, 0.8), 1e-6));
    assert_eq!(v("normalize_zero"), Vec3::ZERO);
    assert_eq!(v("cross"), Vec3::Z);
    assert_eq!(f("dot"), 32.0);
    // X first, then Y, about the fixed axes: q = qy · qx.
    same_r(
        "euler_xyz",
        Quat::from_rotation_y(deg(90.0)) * Quat::from_rotation_x(deg(90.0)),
    );
    // Z, then Y, then X: q = qx · qy · qz.
    same_r(
        "euler_zyx",
        Quat::from_rotation_x(deg(90.0)) * Quat::from_rotation_y(deg(90.0)),
    );
    // Y, then Z, then X: q = qx · qz · qy.
    same_r(
        "euler_yzx",
        Quat::from_rotation_z(deg(90.0)) * Quat::from_rotation_y(deg(90.0)),
    );
    same_r("axis_angle", Quat::from_rotation_z(deg(90.0)));
    same_r("axis_zero", Quat::IDENTITY);
    same_t(
        "blend",
        Transform {
            rotation: about_z(45.0),
            ..at(1.0, 0.0, 0.0)
        },
    );
    same_t(
        "compose",
        Transform {
            rotation: about_z(90.0),
            ..at(1.0, 1.0, 0.0)
        },
    );
    // The inverse of T(1, 2, 3)·R(90°): R(−90°), then −R(−90°)·(1, 2, 3) = (−2, 1, −3).
    same_t(
        "inverse",
        Transform {
            rotation: about_z(-90.0),
            ..at(-2.0, 1.0, -3.0)
        },
    );
    same_t("inverse_flat", Transform::default());
    assert_eq!(v("project"), Vec3::new(1.0, 0.0, 3.0));
    assert_eq!(v("project_zero"), Vec3::new(1.0, 2.0, 3.0));
}

#[test]
fn core_units_read_and_write_controls_parameters_and_bones_through_their_spaces() {
    let p = program(
        r#"params: { "gain": F32(0.25) },
        controls: {
            "in_arm": Control(value: Vec3, space: Bone("arm")),
            "in_root": Control(value: Vec3),
            "in_world": Control(value: Vec3, space: World),
            "turn": Control(value: Rotation, space: Bone("spine")),
            "grip": Control(value: Transform, space: Control("in_arm")),
            "g": Control(value: F32),
            "limited": Control(value: F32, limits: (min: F32(0.0), max: F32(1.0))),
        },
        units: {
            "hand_in_arm": SetControlFromBone(control: "in_arm", bone: "hand"),
            "root_in_world": SetControlFromBone(control: "in_world", bone: "root"),
            "spine_turn": SetControlFromBone(control: "turn", bone: "spine"),
            "finger_grip": SetControlFromBone(control: "grip", bone: "finger"),
            "read": GetControl(control: "in_arm"),
            "copy": SetControl(control: "in_root", value: Out("read", "value")),
            "gain": GetParam(param: "gain"),
            "store_gain": SetControl(control: "g", value: Out("gain", "value")),
            "too_big": SetControl(control: "limited", value: Lit(F32(5.0))),
        },
        forward: ["hand_in_arm", "root_in_world", "spine_turn", "finger_grip", "copy", "store_gain", "too_big"]"#,
    );
    let mut frame = p.frame();
    frame.set_world(at(10.0, 0.0, 0.0)).unwrap();
    p.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let get = |n: &str| control(&p, &frame, n).unwrap();
    let Value::Vec3(in_arm) = get("in_arm") else {
        panic!()
    };
    assert!(
        in_arm.abs_diff_eq(Vec3::new(0.5, 0.0, 0.0), 1e-6),
        "{in_arm}"
    );
    let Value::Vec3(in_root) = get("in_root") else {
        panic!()
    };
    assert!(
        in_root.abs_diff_eq(Vec3::new(0.0, 2.5, 0.5), 1e-5),
        "read back in component space: {in_root}"
    );
    let Value::Vec3(in_world) = get("in_world") else {
        panic!()
    };
    assert!(
        in_world.abs_diff_eq(Vec3::new(10.0, 0.0, 0.0), 1e-6),
        "{in_world}"
    );
    let Value::Rotation(turn) = get("turn") else {
        panic!()
    };
    assert!(
        turn.dot(Quat::IDENTITY).abs() > 1.0 - 1e-6,
        "the spine in its own space: {turn}"
    );
    // The finger relative to the control "in_arm" (a translation to the hand): (0.1, 0, 0), turned 90°.
    let grip = as_transform(Some(get("grip")));
    assert!(
        close(
            &grip,
            &Transform {
                rotation: about_z(90.0),
                ..at(0.0, 0.1, 0.0)
            },
            1e-5
        ),
        "{grip:?}"
    );
    assert_eq!(get("g"), Value::F32(0.25));
    assert_eq!(get("limited"), Value::F32(1.0), "clamped to its limits");
    assert_eq!(frame.stats().units_run, 9);
    assert_eq!(frame.stats().rejected_writes, 0);
}

/// A catalogue that describes `test/count` but has no evaluator for it.
struct DescribedOnly(Arc<Counter>);

impl UnitCatalog for DescribedOnly {
    fn custom(&self, name: &str) -> Option<UnitDescriptor> {
        (name == "test/count").then(|| self.0.desc.clone())
    }
}

#[test]
fn units_without_an_evaluator_and_foreign_frames_are_errors() {
    // Every built-in has an evaluator since 12.4b; a custom unit may still lack one.
    let catalog = DescribedOnly(counter());
    let text = rig_text(
        r#"controls: { "x": Control(value: F32) },
        units: {
            "n": Custom(unit: "test/count"),
            "set": SetControl(control: "x", value: Out("n", "value")),
        },
        forward: ["set"]"#,
    );
    let rig = read_rig_with(&text, None, &catalog).unwrap_or_else(|e| panic!("{e:#?}"));
    let err = compile(&rig, &skeleton(), &catalog).expect_err("no evaluator for test/count");
    assert!(
        matches!(&err, RigError::NoEvaluator { unit, .. } if unit == "n"),
        "{err}"
    );

    let a = program("forward: []");
    let b = program("forward: []");
    let mut frame = b.frame();
    assert!(matches!(
        a.evaluate(RigEvent::Forward, &mut frame),
        Err(RigError::ForeignFrame)
    ));
}
