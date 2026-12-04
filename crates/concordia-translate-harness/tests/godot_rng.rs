//! `GodotRng` (M5 5.7): Godot's `RandomNumberGenerator` (PCG32 with Godot's float and range
//! mappings), checked against the probe Godot 4.7.2 captured (`tests/fixtures/godot/oracle/probe.json`).

use concordia_translate_harness::GodotRng;
use serde_json::Value;

fn probe() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/godot/oracle/probe.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_i64().unwrap())
        .collect()
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap() as f32)
        .collect()
}

#[test]
fn godot_rng_matches_oracle_sequence() {
    let probe = probe();
    let rng_probe = &probe["rng"];
    let mut rng = GodotRng::new(rng_probe["seed"].as_u64().unwrap());
    let want = ints(&rng_probe["randi"]);
    let got: Vec<i64> = (0..want.len()).map(|_| i64::from(rng.randi())).collect();
    assert_eq!(got, want, "randi");
    let want = floats(&rng_probe["randf"]);
    let got: Vec<f32> = (0..want.len()).map(|_| rng.randf()).collect();
    assert_eq!(got, want, "randf");
    for key in ["randi_range", "randi_range_reversed"] {
        let case = &rng_probe[key];
        let (from, to) = (
            case["from"].as_i64().unwrap() as i32,
            case["to"].as_i64().unwrap() as i32,
        );
        let want = ints(&case["values"]);
        let got: Vec<i64> = (0..want.len())
            .map(|_| i64::from(rng.randi_range(from, to)))
            .collect();
        assert_eq!(got, want, "{key}");
    }
    let case = &rng_probe["randf_range"];
    let (from, to) = (
        case["from"].as_f64().unwrap() as f32,
        case["to"].as_f64().unwrap() as f32,
    );
    let want = floats(&case["values"]);
    let got: Vec<f32> = (0..want.len()).map(|_| rng.randf_range(from, to)).collect();
    assert_eq!(got, want, "randf_range");
}

#[test]
fn rng_state_round_trips_and_ranges_are_inclusive() {
    let mut a = GodotRng::new(7);
    let _ = a.randi();
    let mut b = GodotRng::from_state(a.seed(), a.state());
    assert_eq!(a.randi(), b.randi());
    let mut r = GodotRng::new(1);
    assert_eq!(r.randi_range(4, 4), 4);
    let mut seen = [false; 3];
    for _ in 0..200 {
        let v = r.randi_range(-1, 1);
        seen[(v + 1) as usize] = true;
    }
    assert_eq!(seen, [true; 3], "both ends are reachable");
    let full = r.randi_range(i32::MIN, i32::MAX);
    let _ = full;
    for _ in 0..1000 {
        let f = r.randf();
        assert!((0.0..=1.0).contains(&f), "{f}");
    }
}

/// `randi_range`'s edges, measured on the 4.7.2 binary: equal ends return without drawing, and
/// a draw exactly on the rejection threshold `(2^32 - span) % span` is accepted.
#[test]
fn godot_rng_randi_range_edges_match_oracle() {
    let probe = probe();
    let equal = &probe["rng"]["randi_range_equal"];
    let mut rng = GodotRng::new(probe["rng"]["seed"].as_u64().unwrap());
    let (from, to) = (
        equal["from"].as_i64().unwrap() as i32,
        equal["to"].as_i64().unwrap() as i32,
    );
    assert_eq!(
        i64::from(rng.randi_range(from, to)),
        equal["value"].as_i64().unwrap()
    );
    assert_eq!(
        i64::from(rng.randi()),
        equal["next"].as_i64().unwrap(),
        "an equal range draws nothing"
    );

    let edge = &probe["rng"]["randi_range_threshold"];
    let mut rng = GodotRng::new(edge["seed"].as_u64().unwrap());
    let (from, to) = (
        edge["from"].as_i64().unwrap() as i32,
        edge["to"].as_i64().unwrap() as i32,
    );
    let span = u64::from(from.abs_diff(to)) + 1;
    let draw = edge["draw"].as_u64().unwrap();
    assert_eq!((1u64 << 32) % span, draw, "the draw sits on the threshold");
    assert_eq!(
        i64::from(rng.randi_range(from, to)),
        edge["value"].as_i64().unwrap()
    );
    assert_eq!(i64::from(rng.randi()), edge["next"].as_i64().unwrap());
}
