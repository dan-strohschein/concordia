//! M10's gate scenes (`examples/m10-shadows`, built by `just shadows-build`): each opens headless
//! and holds what the gate items measure (10.0). The items themselves are the other
//! `tests/gates/m10_*.rs` files.

use concordia_tests::shadow_gate::{GateScene, Opened, Settings, gpu, project, vsm_unavailable};
use serde_json::Value;

/// The rows of components `with` whose `Name` starts with `prefix`.
fn named(o: &mut Opened, with: &[&str], prefix: &str) -> Vec<Value> {
    o.builder()
        .rows(with)
        .unwrap()
        .into_iter()
        .filter(|r| {
            r["components"]["Name"]
                .as_str()
                .is_some_and(|n| n.starts_with(prefix))
        })
        .collect()
}

/// The lights of kind `component` (`PointLight`, `SpotLight`) with shadows on.
fn shadowed(o: &mut Opened, component: &str) -> Vec<Value> {
    o.shadowed(component).unwrap()
}

/// The material file (text) `MeshRenderer` row `row` wears, found by its sidecar's id.
fn material_of(row: &Value) -> String {
    let reference = row["components"]["MeshRenderer"]["material"]
        .as_str()
        .unwrap_or_else(|| panic!("a material: {row}"));
    let id = reference.trim_start_matches("asset:");
    let dir = project().join("materials");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let is_sidecar = path.to_string_lossy().ends_with(".material.ron.import.ron");
        if is_sidecar && std::fs::read_to_string(&path).unwrap().contains(id) {
            let file = path
                .to_string_lossy()
                .trim_end_matches(".import.ron")
                .to_owned();
            return std::fs::read_to_string(file).unwrap();
        }
    }
    panic!("no material in {} has id {id}", dir.display())
}

/// The mobility of `MeshRenderer` row `row`.
fn mobility(row: &Value) -> &str {
    row["components"]["MeshRenderer"]["mobility"]
        .as_str()
        .unwrap_or("Auto")
}

fn lantern_hall(o: &mut Opened) {
    assert_eq!(shadowed(o, "PointLight").len(), 20, "20 shadowed lanterns");
    let casters = named(o, &["MeshRenderer", "Name"], "");
    let walkers: Vec<&Value> = casters
        .iter()
        .filter(|r| {
            r["components"]["Name"]
                .as_str()
                .is_some_and(|n| n.starts_with("Walker"))
        })
        .collect();
    let still = casters
        .iter()
        .filter(|r| r["components"]["MeshRenderer"]["cast_shadows"] == true)
        .filter(|r| mobility(r) != "Movable")
        .count();
    assert!(still >= 1900, "about 2,000 still casters: {still}");
    assert_eq!(walkers.len(), 32, "32 walkers");
    assert!(walkers.iter().all(|w| mobility(w) == "Movable"));
}

fn spell_arena(o: &mut Opened) {
    assert_eq!(shadowed(o, "SpotLight").len(), 24, "24 shadowed spots");
    assert_eq!(shadowed(o, "PointLight").len(), 24, "24 shadowed points");
    let moving = named(o, &["Name", "Transform"], "Moving").len();
    assert_eq!(moving, 16, "16 of the lights move");
    let characters = named(o, &["MeshRenderer", "Name"], "Character");
    assert_eq!(characters.len(), 64, "64 characters");
    assert!(characters.iter().all(|c| mobility(c) == "Movable"));
}

fn glass_hall(o: &mut Opened) {
    let fog = named(o, &["Fog", "Name"], "");
    assert_eq!(fog.len(), 1, "one fog");
    assert!(fog[0]["components"]["Fog"]["density"].as_f64().unwrap() > 0.0);
    let glass = named(o, &["MeshRenderer", "Name"], "Glass");
    assert_eq!(glass.len(), 3, "three stained-glass panels");
    for panel in glass
        .iter()
        .chain(&named(o, &["MeshRenderer", "Name"], "Screen"))
    {
        assert!(material_of(panel).contains("alpha_mode: Blend"), "{panel}");
    }
    let foliage = named(o, &["MeshRenderer", "Name"], "Foliage");
    assert!(!foliage.is_empty(), "alpha-cutout foliage");
    for leaf in &foliage {
        let file = material_of(leaf);
        assert!(file.contains("alpha_mode: Mask"), "{file}");
        assert!(file.contains("base_color_texture: Some("), "{file}");
    }
    assert!(!named(o, &["Name", "Transform"], "Moving glass").is_empty());
    let crates = named(o, &["MeshRenderer", "Name"], "Moving crate");
    assert!(
        crates.len() == 1 && mobility(&crates[0]) == "Movable",
        "{crates:?}"
    );
}

fn rubble(o: &mut Opened) {
    let rubble = named(o, &["MeshRenderer", "Name"], "Rubble");
    assert_eq!(rubble.len(), 6, "M4's six rubble blocks");
    let lights: Vec<Value> = shadowed(o, "SpotLight")
        .into_iter()
        .chain(shadowed(o, "PointLight"))
        .collect();
    assert_eq!(lights.len(), 8, "M4's eight lights");
    for l in &lights {
        let c = &l["components"];
        let radius = c["SpotLight"]["source_radius"]
            .as_f64()
            .or(c["PointLight"]["source_radius"].as_f64());
        assert!(
            radius.is_some_and(|r| (r - 0.4).abs() < 1e-6),
            "a 0.4 m light: {l}"
        );
    }
}

/// Every gate scene opens headless with its content; with a device, each renders a frame on VSM
/// with its shadowed lights selected and none dropped (where VSM is masked off, on the CSM
/// fallback with every shadowed local light counted unshadowed). One engine opens the four in turn.
#[test]
fn m10_gate_scenes_load_headless() {
    let csm = if gpu() { vsm_unavailable() } else { None };
    let mut o = Opened::open(GateScene::ALL[0], &Settings::default()).unwrap();
    for (i, scene) in GateScene::ALL.into_iter().enumerate() {
        if i > 0 {
            o.switch(scene)
                .unwrap_or_else(|e| panic!("{}: {e}", scene.name()));
        }
        match scene {
            GateScene::LanternHall => lantern_hall(&mut o),
            GateScene::SpellArena => spell_arena(&mut o),
            GateScene::GlassHall => glass_hall(&mut o),
            GateScene::Rubble => rubble(&mut o),
        }
        if !gpu() {
            continue;
        }
        o.frame((320, 180), None, None).unwrap();
        let s = o.shadows().unwrap();
        println!("{}: {s}", scene.name());
        match csm {
            None => {
                assert_eq!(s["technique"], "vsm", "{}: {s}", scene.name());
                assert!(s["local_lights_shadowed"].as_u64() > Some(0), "{s}");
            }
            Some(reason) => o.assert_csm_fallback(reason),
        }
        assert_eq!(s["local_lights_dropped"], 0, "{}: {s}", scene.name());
    }
}
