//! The closest-triangle query (M9 9.1a): the BVH finds what testing every triangle finds, and
//! the closest point on a triangle is right in each of its regions.

use concordia_bvh::{Bvh, Triangle};
use concordia_core::math::Vec3;
use proptest::prelude::*;

fn v3() -> impl Strategy<Value = Vec3> {
    (-10.0f32..10.0, -10.0f32..10.0, -10.0f32..10.0).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

fn soup() -> impl Strategy<Value = Vec<Triangle>> {
    proptest::collection::vec(
        (v3(), v3(), v3()).prop_map(|(a, b, c)| Triangle { v: [a, b, c] }),
        1..120,
    )
}

#[test]
fn closest_point_on_a_triangle_covers_its_regions() {
    let t = Triangle {
        v: [Vec3::ZERO, Vec3::X, Vec3::Y],
    };
    let near = |p: Vec3, want: Vec3| {
        let got = t.closest_point(p);
        assert!((got - want).length() < 1e-6, "{p}: {got} not {want}");
    };
    near(Vec3::new(0.25, 0.25, 3.0), Vec3::new(0.25, 0.25, 0.0)); // the face
    near(Vec3::new(-1.0, -1.0, 0.5), Vec3::ZERO); // corner a
    near(Vec3::new(2.0, -0.5, 0.0), Vec3::X); // corner b
    near(Vec3::new(0.5, -2.0, 0.0), Vec3::new(0.5, 0.0, 0.0)); // edge ab
    near(Vec3::new(-2.0, 0.5, 0.0), Vec3::new(0.0, 0.5, 0.0)); // edge ac
    near(Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.5, 0.5, 0.0)); // edge bc
}

#[test]
fn an_empty_hierarchy_has_nothing_close() {
    assert!(Bvh::build(&[]).closest(Vec3::ZERO, f32::INFINITY).is_none());
}

#[test]
fn nothing_beyond_the_search_radius_is_found() {
    let t = Triangle {
        v: [
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            Vec3::new(5.0, 1.0, 0.0),
        ],
    };
    let bvh = Bvh::build(&[t]);
    assert!(bvh.closest(Vec3::ZERO, 4.0).is_none());
    let found = bvh.closest(Vec3::ZERO, 6.0).expect("within 6 m");
    assert!(
        (found.distance - 5.0).abs() < 1e-6 && found.prim == 0,
        "{found:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn closest_triangle_matches_brute_force(triangles in soup(), p in v3()) {
        let bvh = Bvh::build(&triangles);
        let found = bvh.closest(p, f32::INFINITY).expect("a triangle");
        let best = triangles
            .iter()
            .map(|t| (t.closest_point(p) - p).length())
            .fold(f32::INFINITY, f32::min);
        prop_assert!((found.distance - best).abs() <= 1e-4 * best.max(1.0), "{} vs {best}", found.distance);
        let own = (triangles[found.prim as usize].closest_point(p) - p).length();
        prop_assert!((own - found.distance).abs() <= 1e-4 * own.max(1.0));
        prop_assert!(((found.point - p).length() - found.distance).abs() <= 1e-4 * best.max(1.0));
    }
}
