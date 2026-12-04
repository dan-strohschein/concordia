//! Coordinate normalization: one basis change B, T' = B·T·B⁻¹ (M5 5.1).

mod common;

use common::*;
use concordia_interchange::*;
use glam::{DMat4, DQuat, DVec3};
use proptest::prelude::*;

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-9)
}

fn one_node_doc(coords: IxCoordSys, transform: IxTrs) -> IxDocument {
    let mut d = doc();
    d.coordinate_system = coords;
    let mut n = node("n", None);
    n.transform = transform;
    d.scenes.push(scene("s", vec![n]));
    d
}

fn normalized_trs(d: IxDocument) -> IxTrs {
    let out = normalize(d).unwrap();
    assert_eq!(out.coordinate_system, IxCoordSys::ENGINE);
    out.scenes[0].nodes[0].transform
}

#[test]
fn normalize_left_handed_y_up_negates_z_position() {
    let t = IxTrs {
        translation: [1.0, 2.0, 3.0],
        ..IxTrs::IDENTITY
    };
    let out = normalized_trs(one_node_doc(IxCoordSys::UNITY, t));
    assert!(close(out.translation, [1.0, 2.0, -3.0]), "{out:?}");
    let b = Basis::between(&IxCoordSys::UNITY, &IxCoordSys::ENGINE).unwrap();
    assert!(close(b.point([1.0, 2.0, 3.0]), [1.0, 2.0, -3.0]));
}

#[test]
fn normalize_unreal_cm_z_up_to_engine_meters_y_up() {
    let b = Basis::between(&IxCoordSys::UNREAL, &IxCoordSys::ENGINE).unwrap();
    // Unreal: X forward, Y right, Z up, centimetres. Engine: -Z forward, X right, Y up, metres.
    assert!(close(b.point([100.0, 200.0, 300.0]), [2.0, 3.0, -1.0]));
    let forward = b.axes * DVec3::X;
    assert!(
        close(forward.to_array(), [0.0, 0.0, -1.0]),
        "UE forward is engine forward"
    );
    let up = b.axes * DVec3::Z;
    assert!(close(up.to_array(), [0.0, 1.0, 0.0]));
    // A light pointing down UE's forward still points down engine forward after conversion.
    let yaw = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
    let t = IxTrs {
        translation: [100.0, 0.0, 0.0],
        rotation: yaw.to_array(),
        scale: [1.0, 2.0, 3.0],
    };
    let out = b.trs(&t);
    assert!(close(out.translation, [0.0, 0.0, -1.0]));
    let ue_dir = yaw * DVec3::X;
    let engine_dir = DQuat::from_array(out.rotation) * DVec3::NEG_Z;
    assert!(close((b.axes * ue_dir).to_array(), engine_dir.to_array()));
    // Scale follows the axes: UE's Y (right) is engine X, UE's Z (up) is engine Y.
    assert!(close(out.scale, [2.0, 3.0, 1.0]), "{:?}", out.scale);
}

#[test]
fn normalize_is_identity_for_engine_space() {
    let mut d = one_node_doc(
        IxCoordSys::ENGINE,
        IxTrs {
            translation: [0.1, 0.2, 0.3],
            rotation: [0.1, 0.2, 0.3, 0.927_361_849_549_570_3],
            scale: [1.5, 1.0, 0.5],
        },
    );
    d.scenes[0].nodes[0].components.push(point_light(800.0));
    assert_eq!(normalize(d.clone()).unwrap(), d);
}

#[test]
fn normalize_rejects_unusable_coordinate_systems() {
    let parallel = IxCoordSys {
        up: Axis::PosY,
        forward: Axis::NegY,
        ..IxCoordSys::ENGINE
    };
    assert!(matches!(
        Basis::between(&parallel, &IxCoordSys::ENGINE),
        Err(IxError::CoordinateSystem(_))
    ));
    let zero = IxCoordSys {
        meters_per_unit: 0.0,
        ..IxCoordSys::ENGINE
    };
    assert!(normalize(one_node_doc(zero, IxTrs::IDENTITY)).is_err());
}

fn corners(t: &IxTrs) -> Vec<DVec3> {
    let m = DMat4::from_scale_rotation_translation(
        DVec3::from_array(t.scale),
        DQuat::from_array(t.rotation).normalize(),
        DVec3::from_array(t.translation),
    );
    let mut out = Vec::new();
    for x in [-0.5, 0.5] {
        for y in [-0.5, 0.5] {
            for z in [-0.5, 0.5] {
                out.push(m.transform_point3(DVec3::new(x, y, z)));
            }
        }
    }
    out
}

fn arb_quat() -> impl Strategy<Value = DQuat> {
    proptest::array::uniform4(-1.0f64..1.0)
        .prop_filter("non-zero", |q| q.iter().map(|v| v * v).sum::<f64>() > 1e-3)
        .prop_map(|q| DQuat::from_array(q).normalize())
}

fn arb_coords() -> impl Strategy<Value = IxCoordSys> {
    prop_oneof![
        Just(IxCoordSys::UNITY),
        Just(IxCoordSys::UNREAL),
        Just(IxCoordSys::ENGINE)
    ]
}

proptest! {
    #[test]
    fn normalize_left_handed_rotation_preserves_visual_orientation(
        q in arb_quat(),
        t in proptest::array::uniform3(-50.0f64..50.0),
        s in proptest::array::uniform3(0.1f64..4.0),
        coords in arb_coords(),
    ) {
        let source = IxTrs { translation: t, rotation: q.to_array(), scale: s };
        let b = Basis::between(&coords, &IxCoordSys::ENGINE).unwrap();
        let out = b.trs(&source);
        // A cube's corners, placed in the source and converted point by point, land where the
        // converted transform places the converted cube.
        let expected: Vec<DVec3> = corners(&source)
            .into_iter()
            .map(|p| DVec3::from_array(b.point(p.to_array())))
            .collect();
        let m = DMat4::from_scale_rotation_translation(
            DVec3::from_array(out.scale),
            DQuat::from_array(out.rotation),
            DVec3::from_array(out.translation),
        );
        // T'·(B·c) for each local corner c.
        let mut got = Vec::new();
        for x in [-0.5, 0.5] {
            for y in [-0.5, 0.5] {
                for z in [-0.5, 0.5] {
                    let corner = DVec3::from_array(b.point([x, y, z]));
                    got.push(m.transform_point3(corner));
                }
            }
        }
        for (e, g) in expected.iter().zip(&got) {
            prop_assert!((*e - *g).length() < 1e-6 * (1.0 + e.length()), "{e} vs {g}");
        }
        // T' = B·T·B⁻¹ exactly.
        let conj = b.matrix() * DMat4::from_scale_rotation_translation(
            DVec3::from_array(s), q, DVec3::from_array(t)) * b.matrix().inverse();
        prop_assert!(conj.abs_diff_eq(m, 1e-6 * (1.0 + DVec3::from_array(t).length())), "{conj} vs {m}");
        let rotation = DQuat::from_array(out.rotation);
        prop_assert!((rotation.length() - 1.0).abs() < 1e-9);
    }
}

#[test]
fn normalize_rejects_zero_and_non_finite_rotations() {
    for rotation in [[0.0; 4], [f64::NAN, 0.0, 0.0, 1.0]] {
        let t = IxTrs {
            rotation,
            ..IxTrs::IDENTITY
        };
        let err = normalize(one_node_doc(IxCoordSys::UNREAL, t)).unwrap_err();
        assert!(err.to_string().contains("quaternion"), "{err}");
    }
}

#[test]
fn normalize_converts_gravity_and_trace_transforms() {
    let mut d = one_node_doc(IxCoordSys::UNREAL, IxTrs::IDENTITY);
    d.physics.gravity = Some([0.0, 0.0, -980.0]);
    let sample = |path: &str, value: serde_json::Value| IxTraceSample {
        object: id("n"),
        property_path: path.into(),
        value,
    };
    d.traces.push(IxBehaviorTrace {
        id: id("trace:walk"),
        name: "walk".into(),
        tick_rate_hz: 60.0,
        frames: vec![IxTraceFrame {
            tick: 0,
            inputs: Default::default(),
            samples: vec![
                sample(
                    "transform.translation",
                    serde_json::json!([100.0, 200.0, 300.0]),
                ),
                sample("health", serde_json::json!(100.0)),
            ],
        }],
    });
    let out = normalize(d).unwrap();
    assert!(
        close(out.physics.gravity.unwrap(), [0.0, -9.8, 0.0]),
        "{:?}",
        out.physics.gravity
    );
    let samples = &out.traces[0].frames[0].samples;
    let moved: [f64; 3] = serde_json::from_value(samples[0].value.clone()).unwrap();
    assert!(close(moved, [2.0, 3.0, -1.0]), "{moved:?}");
    assert_eq!(
        samples[1].value,
        serde_json::json!(100.0),
        "not spatial: unchanged"
    );
}

#[test]
fn a_terrain_without_axes_gets_the_sources_flat_axes_in_engine_space() {
    let mut d = one_node_doc(IxCoordSys::UNREAL, IxTrs::IDENTITY);
    d.scenes[0].nodes[0]
        .components
        .push(IxComponent::Terrain(IxTerrain {
            heightmap: id("h"),
            size: [100.0, 100.0],
            height_scale: 1.0,
            layers: Vec::new(),
            holes: None,
            grid: None,
            height_base: 0.0,
            axes: None,
        }));
    let out = normalize(d).unwrap();
    let IxComponent::Terrain(t) = &out.scenes[0].nodes[0].components[0] else {
        panic!()
    };
    // Unreal's X and Y (cm, Z up) are the engine's −Z and X.
    assert_eq!(t.axes, Some([Axis::NegZ, Axis::PosX]));
}
