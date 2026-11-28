//! A recipe's destruction caches (M8 8.6, ADR-0181): `.breakable.ron` names each recorded
//! collapse; the recipe hash and the pieces' key ignore them, so recording one never
//! invalidates the pieces or the cache itself.

use std::collections::BTreeMap;

use concordia_assets::shapes;
use concordia_fracture::{Breakable, CacheEntry, Pattern, StructureSpec, cache_key, recipe_hash};

fn recipe() -> Breakable {
    Breakable {
        source: "asset:01a220ac-4979-71b7-8418-4d7a8c055055#mesh/mesh/0".into(),
        pattern: Pattern::Uniform { cells: 8 },
        seed: 2,
        metres_per_tile: 0.5,
        interior_material: None,
        structure: StructureSpec::default(),
        caches: BTreeMap::new(),
    }
}

fn entry() -> CacheEntry {
    CacheEntry {
        key: "ab".repeat(32),
        recipe: "cd".repeat(32),
        ticks: 240,
        rate_hz: 60,
        checkpoint_every: 60,
        replay: None,
        file: Some("caches/collapse.dcache".into()),
    }
}

#[test]
fn a_recipe_without_caches_is_written_as_before() {
    let text = concordia_scene::write_document(&recipe()).unwrap();
    assert!(!text.contains("caches"), "{text}");
}

#[test]
fn caches_round_trip_through_breakable_ron_canonically() {
    let mut r = recipe();
    r.caches.insert("collapse".into(), entry());
    let text = concordia_scene::write_document(&r).unwrap();
    let back: Breakable = concordia_scene::read_document(&text).unwrap();
    assert_eq!(back, r);
    assert_eq!(concordia_scene::write_document(&back).unwrap(), text);
}

#[test]
fn the_recipe_hash_and_pieces_key_ignore_caches() {
    let source = shapes::cube([1.0; 3]);
    let plain = recipe();
    let mut cached = recipe();
    cached.caches.insert("collapse".into(), entry());
    assert_eq!(recipe_hash(&plain).unwrap(), recipe_hash(&cached).unwrap());
    assert_eq!(
        cache_key(&plain, &source).unwrap(),
        cache_key(&cached, &source).unwrap()
    );
    let hash = recipe_hash(&plain).unwrap();
    assert_eq!(hash.len(), 64, "blake3, hex: {hash}");
    let reseeded = Breakable {
        seed: 3,
        ..recipe()
    };
    assert_ne!(recipe_hash(&reseeded).unwrap(), hash, "the recipe changed");
}
