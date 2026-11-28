//! Welding positions (shared by fracture and garments): bit-identical points become one.

use concordia_assets::weld_positions;

#[test]
fn identical_points_merge_first_occurrence_first() {
    let points = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [-0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let welded = weld_positions(&points);
    assert_eq!(
        welded.positions,
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(welded.remap, [0, 1, 0, 1, 2], "-0 and 0 are the same place");
    assert!(weld_positions(&[]).positions.is_empty());
}
