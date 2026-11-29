//! The surface cache's cards (M9 9.3a): placed per mesh so every surface is seen by one, capped,
//! deterministic.

use std::num::NonZeroU32;

use concordia_assets::{MeshData, shapes};
use concordia_bvh::Triangle;
use concordia_core::math::Vec3;
use concordia_photon::cards::{CardSettings, coverage, place_cards};

fn triangles(mesh: &MeshData) -> Vec<Triangle> {
    mesh.indices
        .chunks(3)
        .map(|t| Triangle {
            v: [0, 1, 2].map(|k| Vec3::from(mesh.positions[t[k] as usize])),
        })
        .collect()
}

/// A torus in the XZ plane (its hole is what single-depth cards would miss).
fn torus(major: f32, minor: f32) -> MeshData {
    let (rings, sides) = (48u32, 24u32);
    let mut positions = Vec::new();
    for i in 0..rings {
        let u = i as f32 / rings as f32 * std::f32::consts::TAU;
        for j in 0..sides {
            let v = j as f32 / sides as f32 * std::f32::consts::TAU;
            let r = major + minor * v.cos();
            positions.push([r * u.cos(), minor * v.sin(), r * u.sin()]);
        }
    }
    let mut indices = Vec::new();
    for i in 0..rings {
        for j in 0..sides {
            let at = |a: u32, b: u32| (a % rings) * sides + (b % sides);
            let (p, q, r, s) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            indices.extend([p, r, q, p, s, r]);
        }
    }
    MeshData {
        positions,
        indices,
        ..Default::default()
    }
}

/// An open box (a room without its ceiling): its inside faces the other way from its outside.
fn open_room() -> Vec<Triangle> {
    let walls: Vec<Triangle> = triangles(&shapes::cube([4.0, 3.0, 4.0]))
        .into_iter()
        .filter(|t| t.v.iter().any(|v| v.y < 1.49))
        .collect();
    let inner: Vec<Triangle> = walls
        .iter()
        .map(|t| Triangle {
            v: [t.v[0] * 0.9, t.v[2] * 0.9, t.v[1] * 0.9],
        })
        .collect();
    walls.into_iter().chain(inner).collect()
}

#[test]
fn cards_cover_every_visible_surface_of_test_meshes() {
    let meshes: [(&str, Vec<Triangle>); 5] = [
        ("cube", triangles(&shapes::cube([1.0, 2.0, 0.5]))),
        ("sphere", triangles(&shapes::sphere(1.0, 48, 24))),
        ("torus", triangles(&torus(1.0, 0.35))),
        ("open room", open_room()),
        ("plane", triangles(&shapes::plane([3.0, 2.0]))),
    ];
    for (name, tris) in meshes {
        let cards = place_cards(&tris, &CardSettings::default()).unwrap();
        assert!(
            !cards.is_empty() && cards.len() <= 32,
            "{name}: {} cards",
            cards.len()
        );
        let covered = coverage(&tris, &cards, 2000.0);
        assert!(
            covered >= 0.99,
            "{name}: {:.2}% covered by {} cards",
            covered * 100.0,
            cards.len()
        );
    }
}

#[test]
fn card_count_is_capped_and_placement_is_deterministic() {
    let tris = triangles(&torus(1.0, 0.35));
    let few = CardSettings {
        max_cards: NonZeroU32::new(6).unwrap(),
        ..CardSettings::default()
    };
    let a = place_cards(&tris, &few).unwrap();
    assert!(a.len() <= 6, "{} cards", a.len());
    assert_eq!(
        a,
        place_cards(&tris, &few).unwrap(),
        "the same cards every time"
    );
}

#[test]
fn card_resolution_follows_its_size_and_lod() {
    let tris = triangles(&shapes::cube([2.0, 1.0, 1.0]));
    let cards = place_cards(&tris, &CardSettings::default()).unwrap();
    let side = cards
        .iter()
        .find(|c| c.normal().y > 0.9)
        .expect("a card facing up");
    // 2 × 1 m at 32 texels per metre.
    assert_eq!(side.resolution(32.0, 0), [64, 32]);
    assert_eq!(side.resolution(32.0, 1), [32, 16], "each LOD halves it");
    assert_eq!(side.resolution(32.0, 9), [1, 1], "never below a texel");
    assert_eq!(
        side.lod_for(64.0, 32.0),
        0,
        "a card filling 64 pixels needs every texel"
    );
    assert_eq!(
        side.lod_for(16.0, 32.0),
        2,
        "a quarter of that, two LODs down"
    );
}

#[test]
fn bad_meshes_and_settings_are_refused() {
    assert!(
        place_cards(&[], &CardSettings::default()).is_err(),
        "nothing"
    );
    let nan = Triangle {
        v: [Vec3::NAN, Vec3::X, Vec3::Y],
    };
    assert!(
        place_cards(&[nan], &CardSettings::default()).is_err(),
        "not finite"
    );
    let flat = Triangle {
        v: [Vec3::ZERO, Vec3::X, Vec3::X * 2.0],
    };
    assert!(
        place_cards(&[flat], &CardSettings::default()).is_err(),
        "no area"
    );
}

/// Without depth layers (one card per facing), the torus's inner surfaces are hidden behind its
/// outer ones: the layers are what cover them.
#[test]
fn depth_layers_are_what_covers_a_hole() {
    let tris = triangles(&torus(1.0, 0.35));
    let flat = CardSettings {
        layer_gap: 100.0,
        ..CardSettings::default()
    };
    let one_per_facing = place_cards(&tris, &flat).unwrap();
    assert_eq!(one_per_facing.len(), 6);
    let covered = coverage(&tris, &one_per_facing, 2000.0);
    assert!(
        covered < 0.9,
        "one card per facing covers {:.2}%",
        covered * 100.0
    );
}
