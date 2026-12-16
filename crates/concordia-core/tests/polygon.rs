//! Simple polygons (M21 21.31 moved these from the procedural sweep): signed area, ear clipping
//! and triangulation of either winding. Areas derived by hand.

use concordia_core::math::polygon::{ear_clip, signed_area2, triangulate};

fn area(poly: &[[f32; 2]], tris: &[[usize; 3]]) -> f32 {
    tris.iter()
        .map(|&[a, b, c]| signed_area2(&[poly[a], poly[b], poly[c]]) / 2.0)
        .sum()
}

/// A unit square counter-clockwise (y up) has twice-area +2; reversed, −2.
#[test]
fn signed_area_follows_the_winding() {
    let ccw = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    assert_eq!(signed_area2(&ccw), 2.0);
    let cw: Vec<[f32; 2]> = ccw.iter().rev().copied().collect();
    assert_eq!(signed_area2(&cw), -2.0);
}

/// An arrow (concave, 7 points, area 6 + 4 = 10): five triangles keeping its winding in both
/// directions; under three points, no area or a bow tie give none.
#[test]
fn triangulate_handles_concave_polygons_of_either_winding() {
    let arrow = [
        [0.0, 0.0],
        [3.0, 0.0],
        [3.0, -1.0],
        [5.0, 1.0],
        [3.0, 3.0],
        [3.0, 2.0],
        [0.0, 2.0],
    ];
    let tris = triangulate(&arrow).unwrap();
    assert_eq!(tris.len(), 5);
    assert!((area(&arrow, &tris) - 10.0).abs() < 1e-5);
    let rev: Vec<[f32; 2]> = arrow.iter().rev().copied().collect();
    let tris = triangulate(&rev).unwrap();
    assert!(
        (area(&rev, &tris) + 10.0).abs() < 1e-5,
        "keeps the clockwise winding"
    );
    assert!(ear_clip(&[[0.0, 0.0], [1.0, 0.0]]).is_none());
    assert!(triangulate(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]).is_none());
    assert!(triangulate(&[[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]]).is_none());
}
