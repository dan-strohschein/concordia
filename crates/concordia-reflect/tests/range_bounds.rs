//! Ranges compare in the field's own precision: an `f32` field accepts its bounds as `f32`.

use concordia_reflect::{Reflect, validate_json};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Fields whose bounds aren't exact in `f32`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct Tuning {
    /// A tolerance.
    #[reflect(range(min = 0.000001, max = 0.1))]
    single: f32,
    /// An optional tolerance.
    #[reflect(range(min = 0.000001, max = 0.1))]
    maybe: Option<f32>,
    /// A double-precision tolerance.
    #[reflect(range(min = 0.000001, max = 0.1))]
    double: f64,
}

fn check(single: f32, maybe: Option<f32>, double: f64) -> Vec<String> {
    match validate_json(
        &json!({"single": f64::from(single), "maybe": maybe.map(f64::from), "double": double}),
        Tuning::type_info(),
    ) {
        Ok(()) => Vec::new(),
        Err(e) => vec![e.path()],
    }
}

#[test]
fn f32_fields_accept_their_bounds_as_f32_and_refuse_the_next_value_out() {
    let (min, max) = (0.000001_f32, 0.1_f32);
    assert_eq!(check(min, Some(min), 0.000001), Vec::<String>::new());
    assert_eq!(check(max, Some(max), 0.1), Vec::<String>::new());
    assert_eq!(check(min.next_down(), None, 0.01), vec!["/single"]);
    assert_eq!(check(max.next_up(), None, 0.01), vec!["/single"]);
    assert_eq!(check(0.01, Some(min.next_down()), 0.01), vec!["/maybe"]);
    assert_eq!(check(0.01, Some(max.next_up()), 0.01), vec!["/maybe"]);
}

#[test]
fn f64_fields_keep_their_exact_bounds() {
    // The f32 nearest 0.000001 lies below it, so an f64 field refuses it.
    assert_eq!(check(0.01, None, f64::from(0.000001_f32)), vec!["/double"]);
    assert_eq!(check(0.01, None, 0.1_f64.next_up()), vec!["/double"]);
}
