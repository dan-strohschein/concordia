//! Value encoding: reflect wire bytes through the codec, exact and quantized (M22 22.1b).

use concordia_core::math::{Quat, Vec3};
use concordia_core::rng::SimRng;
use concordia_net_wire::codec::{self, ValueShape};
use concordia_net_wire::{BitReader, BitWriter, Quantize, WireError};
use concordia_reflect::Reflect;

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn float_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn encode(bytes: &[u8], rule: Quantize) -> Vec<u8> {
    let mut w = BitWriter::new();
    codec::encode_value(&mut w, bytes, rule).expect("encode");
    w.finish()
}

#[test]
fn values_round_trip() {
    let samples: Vec<(Vec<u8>, &'static concordia_reflect::TypeInfo)> = vec![
        (
            concordia_reflect::wire::encode(&1.5f32, f32::type_info()).unwrap(),
            f32::type_info(),
        ),
        (
            concordia_reflect::wire::encode("a replicated name", String::type_info()).unwrap(),
            String::type_info(),
        ),
        (
            concordia_reflect::wire::encode(&vec![1u32, 2, 3], <Vec<u32>>::type_info()).unwrap(),
            <Vec<u32>>::type_info(),
        ),
        (
            concordia_reflect::wire::encode(&Some(-7i32), <Option<i32>>::type_info()).unwrap(),
            <Option<i32>>::type_info(),
        ),
        (
            concordia_reflect::wire::encode(&Vec3::new(1.0, -2.0, 3.5), Vec3::type_info()).unwrap(),
            Vec3::type_info(),
        ),
    ];
    let mut w = BitWriter::new();
    w.write_bool(true); // misalign on purpose: values are bit-packed
    for (bytes, _) in &samples {
        codec::encode_value(&mut w, bytes, Quantize::Exact).unwrap();
    }
    let packed = w.finish();
    let mut r = BitReader::new(&packed);
    assert!(r.read_bool().unwrap());
    for (bytes, info) in &samples {
        let got = codec::decode_checked(&mut r, Quantize::Exact, info).unwrap();
        assert_eq!(&got, bytes, "{}", info.name);
    }
    let name: String = concordia_reflect::wire::decode(&samples[1].0, String::type_info()).unwrap();
    assert_eq!(name, "a replicated name");
}

#[test]
fn exact_round_trip_is_identity() {
    let bytes = float_bytes(&[1.25, f32::MAX, -0.0]);
    assert_eq!(codec::round_trip(&bytes, Quantize::Exact).unwrap(), bytes);
}

fn tolerance(rule: Quantize, scale: f32) -> f32 {
    rule.max_error().unwrap() + scale * f32::EPSILON * 2.0
}

#[test]
fn quantized_values_stay_within_their_error() {
    let mut rng = SimRng::new(22);
    let rules = [
        (
            Quantize::Range {
                min: -100.0,
                max: 100.0,
                bits: 16,
            },
            -100.0f32,
            100.0f32,
        ),
        (
            Quantize::Range {
                min: 0.0,
                max: 1.0,
                bits: 8,
            },
            0.0,
            1.0,
        ),
        (
            Quantize::Range {
                min: -5.0,
                max: 5.0,
                bits: 1,
            },
            -5.0,
            5.0,
        ),
        (
            Quantize::Range {
                min: -1000.0,
                max: 1000.0,
                bits: 32,
            },
            -1000.0,
            1000.0,
        ),
        (Quantize::Unit { bits: 10 }, -1.0, 1.0),
    ];
    for (rule, min, max) in rules {
        let tol = tolerance(rule, min.abs().max(max.abs()));
        for n in 1..=4usize {
            for _ in 0..200 {
                let values: Vec<f32> = (0..n).map(|_| min + rng.next_f32() * (max - min)).collect();
                let got = floats(&codec::round_trip(&float_bytes(&values), rule).unwrap());
                assert_eq!(got.len(), n);
                for (v, g) in values.iter().zip(&got) {
                    assert!(
                        (v - g).abs() <= tol,
                        "{rule:?}: {v} -> {g} (tolerance {tol})"
                    );
                }
            }
        }
    }
}

#[test]
fn quantize_ends_are_exact() {
    let rule = Quantize::Range {
        min: -3.0,
        max: 7.0,
        bits: 12,
    };
    let got = floats(&codec::round_trip(&float_bytes(&[-3.0, 7.0]), rule).unwrap());
    assert_eq!(got, vec![-3.0, 7.0]);
}

#[test]
fn out_of_range_values_clamp() {
    let rule = Quantize::Range {
        min: -1.0,
        max: 2.0,
        bits: 10,
    };
    let got = floats(
        &codec::round_trip(
            &float_bytes(&[-50.0, 99.0, f32::INFINITY, f32::NEG_INFINITY]),
            rule,
        )
        .unwrap(),
    );
    assert_eq!(got, vec![-1.0, 2.0, 2.0, -1.0]);
}

#[test]
fn nan_is_refused() {
    let mut w = BitWriter::new();
    let err = codec::encode_value(
        &mut w,
        &float_bytes(&[f32::NAN]),
        Quantize::Unit { bits: 8 },
    );
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");
    let q = float_bytes(&[f32::NAN, 0.0, 0.0, 1.0]);
    let err = codec::encode_value(&mut w, &q, Quantize::Rotation { bits: 10 });
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");
}

#[test]
fn quantized_values_use_fewer_bits() {
    let v = float_bytes(&[1.0, 2.0, 3.0]);
    let rule = Quantize::Range {
        min: -10.0,
        max: 10.0,
        bits: 10,
    };
    let mut w = BitWriter::new();
    codec::encode_value(&mut w, &v, rule).unwrap();
    assert_eq!(w.bit_len(), 2 + 3 * 10);
}

fn random_unit_quat(rng: &mut SimRng) -> [f32; 4] {
    loop {
        let q = [0; 4].map(|_: i32| rng.next_f32() * 2.0 - 1.0);
        let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
        if len > 0.1 {
            return q.map(|c| c / len);
        }
    }
}

fn largest_index(q: [f32; 4]) -> usize {
    (0..4)
        .max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()))
        .unwrap()
}

#[test]
fn rotations_use_smallest_three_within_their_error() {
    let mut rng = SimRng::new(4);
    for bits in [8u32, 10, 12, 16] {
        let rule = Quantize::Rotation { bits };
        let tol = rule.max_error().unwrap() + 1e-6;
        for _ in 0..500 {
            let q = random_unit_quat(&mut rng);
            let got = floats(&codec::round_trip(&float_bytes(&q), rule).unwrap());
            let largest = largest_index(q);
            let sign = q[largest].signum();
            assert!(
                got[largest] >= 0.0,
                "the dropped component is sent positive"
            );
            for i in (0..4).filter(|&i| i != largest) {
                assert!(
                    (q[i] * sign - got[i]).abs() <= tol,
                    "bits {bits}: {q:?} -> {got:?}"
                );
            }
            let dot: f32 = q.iter().zip(&got).map(|(a, b)| a * b).sum();
            assert!(dot.abs() >= 1.0 - 1e-3, "bits {bits}: {q:?} -> {got:?}");
            let len: f32 = got.iter().map(|c| c * c).sum::<f32>().sqrt();
            assert!((len - 1.0).abs() < 1e-5);
        }
    }
}

#[test]
fn a_rotation_is_index_plus_three_components() {
    let mut w = BitWriter::new();
    Quantize::Rotation { bits: 9 }
        .encode_rotation(&mut w, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert_eq!(w.bit_len(), 2 + 3 * 9);
}

#[test]
fn rotations_are_normalised_and_q_equals_minus_q() {
    let rule = Quantize::Rotation { bits: 12 };
    let identity = codec::round_trip(&float_bytes(&[0.0, 0.0, 0.0, 1.0]), rule).unwrap();
    let scaled = codec::round_trip(&float_bytes(&[0.0, 0.0, 0.0, -3.0]), rule).unwrap();
    assert_eq!(identity, scaled);
    assert_eq!(floats(&identity), vec![0.0, 0.0, 0.0, 1.0]);
    let zero = codec::round_trip(&float_bytes(&[0.0; 4]), rule);
    assert!(matches!(zero, Err(WireError::Invalid(_))), "{zero:?}");
}

#[test]
fn rotation_bytes_are_a_valid_quat() {
    let q = Quat::from_rotation_y(0.7);
    let bytes = concordia_reflect::wire::encode(&q, Quat::type_info()).unwrap();
    let packed = encode(&bytes, Quantize::Rotation { bits: 14 });
    let mut r = BitReader::new(&packed);
    let got =
        codec::decode_checked(&mut r, Quantize::Rotation { bits: 14 }, Quat::type_info()).unwrap();
    let back: Quat = concordia_reflect::wire::decode(&got, Quat::type_info()).unwrap();
    assert!(back.angle_between(q) < 1e-3);
}

#[test]
fn invalid_rules_are_refused() {
    let bad = [
        Quantize::Range {
            min: 1.0,
            max: 1.0,
            bits: 8,
        },
        Quantize::Range {
            min: 2.0,
            max: 1.0,
            bits: 8,
        },
        Quantize::Range {
            min: f32::NAN,
            max: 1.0,
            bits: 8,
        },
        Quantize::Range {
            min: 0.0,
            max: f32::INFINITY,
            bits: 8,
        },
        Quantize::Range {
            min: 0.0,
            max: 1.0,
            bits: 0,
        },
        Quantize::Range {
            min: 0.0,
            max: 1.0,
            bits: 33,
        },
        Quantize::Unit { bits: 0 },
        Quantize::Unit { bits: 40 },
        Quantize::Rotation { bits: 1 },
        Quantize::Rotation { bits: 33 },
    ];
    for rule in bad {
        assert!(rule.validate().is_err(), "{rule:?}");
        let mut w = BitWriter::new();
        assert!(
            codec::encode_value(&mut w, &float_bytes(&[0.5]), rule).is_err(),
            "{rule:?}"
        );
        assert!(
            codec::decode_value(&mut BitReader::new(&[0; 64]), rule).is_err(),
            "{rule:?}"
        );
    }
    assert!(Quantize::Exact.validate().is_ok());
    assert_eq!(Quantize::Exact.max_error().unwrap(), 0.0);
}

#[test]
fn values_of_the_wrong_size_are_refused() {
    let unit = Quantize::Unit { bits: 8 };
    for len in [0usize, 3, 5, 20] {
        let mut w = BitWriter::new();
        assert!(
            codec::encode_value(&mut w, &vec![0u8; len], unit).is_err(),
            "{len}"
        );
    }
    let rot = Quantize::Rotation { bits: 8 };
    let mut w = BitWriter::new();
    assert!(codec::encode_value(&mut w, &float_bytes(&[0.0, 0.0, 1.0]), rot).is_err());
}

#[test]
fn exact_values_over_the_limit_are_refused() {
    let big = vec![0u8; codec::MAX_VALUE_BYTES + 1];
    let mut w = BitWriter::new();
    assert!(codec::encode_value(&mut w, &big, Quantize::Exact).is_err());
    let mut w = BitWriter::new();
    w.write_varint(codec::MAX_VALUE_BYTES as u64 + 1);
    let packed = w.finish();
    let err = codec::decode_value(&mut BitReader::new(&packed), Quantize::Exact);
    assert!(matches!(err, Err(WireError::Invalid(_))), "{err:?}");
}

#[test]
fn a_truncated_value_is_refused() {
    let packed = encode(b"twelve bytes", Quantize::Exact);
    let err = codec::decode_value(&mut BitReader::new(&packed[..5]), Quantize::Exact);
    assert!(matches!(err, Err(WireError::Truncated { .. })), "{err:?}");
}

#[test]
fn decode_checked_refuses_bytes_of_another_type() {
    let packed = encode(&[0xff, 0xff, 0xff, 0xff, 0xff], Quantize::Exact);
    let err = codec::decode_checked(
        &mut BitReader::new(&packed),
        Quantize::Exact,
        f32::type_info(),
    );
    assert!(matches!(err, Err(WireError::Reflect(_))), "{err:?}");
}

#[test]
fn shapes_come_from_reflection() {
    assert_eq!(ValueShape::of(f32::type_info()), ValueShape::Floats(1));
    assert_eq!(ValueShape::of(Vec3::type_info()), ValueShape::Floats(3));
    assert_eq!(
        ValueShape::of(<[f32; 2]>::type_info()),
        ValueShape::Floats(2)
    );
    assert_eq!(ValueShape::of(Quat::type_info()), ValueShape::Quat);
    assert_eq!(ValueShape::of(f64::type_info()), ValueShape::Opaque);
    assert_eq!(ValueShape::of(String::type_info()), ValueShape::Opaque);
    assert_eq!(ValueShape::of(<[f32; 5]>::type_info()), ValueShape::Opaque);
}

#[test]
fn check_rule_refuses_mismatches() {
    let range = Quantize::Range {
        min: 0.0,
        max: 1.0,
        bits: 8,
    };
    let rot = Quantize::Rotation { bits: 10 };
    assert!(codec::check_rule(ValueShape::Floats(3), range).is_ok());
    assert!(codec::check_rule(ValueShape::Floats(1), Quantize::Unit { bits: 8 }).is_ok());
    assert!(codec::check_rule(ValueShape::Quat, rot).is_ok());
    for shape in [ValueShape::Opaque, ValueShape::Floats(3), ValueShape::Quat] {
        assert!(codec::check_rule(shape, Quantize::Exact).is_ok());
    }
    let refused = [
        (ValueShape::Opaque, range),
        (ValueShape::Quat, range),
        (ValueShape::Floats(0), range),
        (ValueShape::Floats(5), range),
        (ValueShape::Floats(4), rot),
        (ValueShape::Opaque, rot),
        (ValueShape::Floats(3), Quantize::Unit { bits: 0 }),
    ];
    for (shape, rule) in refused {
        let err = codec::check_rule(shape, rule);
        assert!(
            matches!(err, Err(WireError::Invalid(_))),
            "{shape:?} {rule:?}"
        );
    }
}

#[test]
fn float_rules_and_rotation_rules_do_not_mix() {
    let mut w = BitWriter::new();
    assert!(
        Quantize::Rotation { bits: 8 }
            .encode_f32(&mut w, 0.5)
            .is_err()
    );
    assert!(
        Quantize::Unit { bits: 8 }
            .encode_rotation(&mut w, [0.0, 0.0, 0.0, 1.0])
            .is_err()
    );
    let mut r = BitReader::new(&[0; 16]);
    assert!(Quantize::Rotation { bits: 8 }.decode_f32(&mut r).is_err());
    assert!(Quantize::Unit { bits: 8 }.decode_rotation(&mut r).is_err());
}
