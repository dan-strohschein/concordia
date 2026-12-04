//! Compute dispatches stay within the portable workgroup limit (M5 fix): command lists reject
//! counts past it, and `dispatch_rows` folds a long 1-D group count into rows (and layers) that fit.

use concordia_rhi::{Command, CommandList, MAX_DISPATCH_GROUPS, dispatch_rows};
use proptest::prelude::*;

fn dispatch(groups: [u32; 3]) -> CommandList {
    let mut list = CommandList::new("dispatch");
    list.push(Command::Dispatch { groups });
    list
}

#[test]
fn the_limit_is_vulkans_guaranteed_minimum() {
    assert_eq!(MAX_DISPATCH_GROUPS, 65_535);
}

#[test]
fn dispatches_within_the_limit_validate() {
    let max = MAX_DISPATCH_GROUPS;
    for groups in [
        [1, 1, 1],
        [0, 1, 1],
        [max, 1, 1],
        [max, max, 1],
        [1, 1, max],
    ] {
        assert!(dispatch(groups).validate().is_ok(), "{groups:?}");
    }
}

#[test]
fn dispatches_past_the_limit_on_any_axis_are_rejected() {
    let over = MAX_DISPATCH_GROUPS + 1;
    for groups in [[over, 1, 1], [1, over, 1], [1, 1, over], [82_944, 1, 1]] {
        let err = dispatch(groups).validate().unwrap_err().to_string();
        assert!(err.contains("65535"), "{groups:?}: {err}");
        assert!(err.contains("\"dispatch\""), "names the list: {err}");
    }
}

#[test]
fn short_counts_stay_one_row() {
    assert_eq!(dispatch_rows(0), [0, 1, 1]);
    assert_eq!(dispatch_rows(1), [1, 1, 1]);
    assert_eq!(
        dispatch_rows(MAX_DISPATCH_GROUPS),
        [MAX_DISPATCH_GROUPS, 1, 1]
    );
}

#[test]
fn long_counts_fold_into_full_rows() {
    let max = MAX_DISPATCH_GROUPS;
    assert_eq!(dispatch_rows(max + 1), [max, 2, 1]);
    // The regression: 1920 × 1080 × 2.56 pixels in groups of 64.
    assert_eq!(dispatch_rows(82_944), [max, 2, 1]);
    assert_eq!(dispatch_rows(max * max), [max, max, 1]);
}

#[test]
fn counts_past_a_full_layer_fold_into_layers() {
    let max = MAX_DISPATCH_GROUPS;
    assert_eq!(dispatch_rows(max * max + 1), [max, max, 2]);
    assert_eq!(dispatch_rows(u32::MAX), [max, max, 2]);
}

proptest! {
    /// Every folded dispatch validates and covers the count with less than one spare row (one
    /// spare layer past a full layer).
    #[test]
    fn folded_rows_cover_the_count(groups in any::<u32>()) {
        let rows = dispatch_rows(groups);
        prop_assert!(dispatch(rows).validate().is_ok());
        let total = u64::from(rows[0]) * u64::from(rows[1]) * u64::from(rows[2]);
        prop_assert!(total >= u64::from(groups));
        let row = u64::from(MAX_DISPATCH_GROUPS);
        let spare = if rows[2] == 1 { row } else { row * row };
        prop_assert!(total < u64::from(groups) + spare);
    }
}
