//! Lowering: deterministic ids, flattened instances with overrides, lights, provenance
//! (M5 5.1, ADR-0121, ADR-0122).

mod common;

use std::path::Path;

use common::*;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use serde_json::json;

const DEST: &str = "imported/level1";

fn level() -> IxDocument {
    let mut d = doc();
    d.scenes.push(scene(
        "godot:level",
        vec![
            at(node("root", None), [0.0, 1.0, 0.0]),
            with(node("lamp", Some("root")), point_light(800.0)),
        ],
    ));
    d
}

fn read_scene(plan: &ImportPlan, path: &str) -> concordia_scene::SceneDoc {
    concordia_scene::read_scene(text(plan, path), &registry())
        .unwrap_or_else(|e| panic!("{path} reads back: {e}\n{}", text(plan, path)))
}

fn entity_named<'s>(
    scene: &'s concordia_scene::SceneDoc,
    name: &str,
) -> &'s concordia_scene::EntityDoc {
    scene
        .entities
        .iter()
        .find(|e| {
            e.components
                .get("Name")
                .and_then(|c| c.to_json().ok())
                .is_some_and(|v| v == json!(name))
        })
        .unwrap_or_else(|| panic!("no entity named {name}"))
}

fn component(e: &concordia_scene::EntityDoc, name: &str) -> serde_json::Value {
    e.components
        .get(name)
        .unwrap_or_else(|| panic!("no {name}"))
        .to_json()
        .unwrap()
}

#[test]
fn lower_assigns_deterministic_entity_ids() {
    let d = level();
    let o = opts(DEST, Path::new("/src"));
    let a = lower(&d, &o).unwrap();
    let b = lower(&d, &o).unwrap();
    assert_eq!(a, b, "lowering is pure and deterministic");
    let path = "imported/level1/scenes/godot-level.scene.ron";
    let ids = |p: &ImportPlan| -> Vec<concordia_core::id::EntityId> {
        read_scene(p, path).entities.iter().map(|e| e.id).collect()
    };
    let mine = ids(&a);
    assert_eq!(mine.len(), 2);
    let expected: concordia_core::id::EntityId =
        o.namespace.derive("entity", "godot:level/root").unwrap();
    assert!(
        mine.contains(&expected),
        "UUIDv5 of the source id in the namespace"
    );
    assert!(mine.iter().all(|e| e.as_uuid().get_version_num() == 5));
    let other = LowerOptions {
        namespace: ImportNamespace::for_destination("imported/other"),
        ..o.clone()
    };
    let theirs = ids(&lower(&d, &other).unwrap());
    assert!(
        mine.iter().all(|id| !theirs.contains(id)),
        "another namespace, other ids"
    );
    let scene = read_scene(&a, path);
    let lamp = entity_named(&scene, "lamp");
    assert_eq!(
        component(lamp, "Parent"),
        json!(expected.to_string()),
        "parents link by derived id"
    );
}

#[test]
fn light_unitless_intensity_is_converted_and_reported_info() {
    let mut d = level();
    let IxComponent::Light(light) = &mut d.scenes[0].nodes[1].components[0] else {
        unreachable!()
    };
    light.intensity = IxLightIntensity {
        value: 2.0,
        unit: IxLightUnit::Unitless {
            source_pipeline: "godot-energy".into(),
        },
    };
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let point = component(entity_named(&s, "lamp"), "PointLight");
    let lumens = point["intensity_lumens"].as_f64().unwrap();
    // A unit lights a surface 1 m away as a unit sun (M21 21.101).
    assert!(
        (lumens / (2.0 * UNITLESS_LUMENS) - 1.0).abs() < 1e-6,
        "{point}"
    );
    assert!((point["range"].as_f64().unwrap() - 8.0).abs() < 1e-6);
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.category == ReportCategory::Light)
        .expect("a light entry");
    assert_eq!(entry.severity, Severity::Info, "exact since 21.101");
    assert!(entry.message.contains("godot-energy"), "{}", entry.message);
    assert!(
        entry.message.contains("1256637"),
        "names the scale: {}",
        entry.message
    );
    // Physical units convert exactly and need no entry.
    let mut exact = level();
    let IxComponent::Light(light) = &mut exact.scenes[0].nodes[1].components[0] else {
        unreachable!()
    };
    light.intensity = IxLightIntensity {
        value: 100.0,
        unit: IxLightUnit::Candela,
    };
    let plan = lower(&exact, &opts(DEST, Path::new("/src"))).unwrap();
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let lumens = component(entity_named(&s, "lamp"), "PointLight")["intensity_lumens"]
        .as_f64()
        .unwrap();
    assert!((lumens - 400.0 * std::f64::consts::PI).abs() < 1e-2);
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.category == ReportCategory::Light)
    );
}

fn door_prefab() -> IxPrefab {
    IxPrefab {
        id: id("godot:door.tscn"),
        name: "door".into(),
        nodes: vec![
            node("Door", None),
            at(node("Hinge", Some("Door")), [0.5, 0.0, 0.0]),
            with(node("Lamp", Some("Door")), point_light(100.0)),
        ],
        variant_of: None,
        overrides: Vec::new(),
        removed_components: Vec::new(),
        added_nodes: Vec::new(),
    }
}

#[test]
fn instances_flatten_with_overrides_applied() {
    let mut d = doc();
    d.prefabs.push(door_prefab());
    let mut red = door_prefab();
    red.id = id("godot:red_door.tscn");
    red.name = "red_door".into();
    red.nodes.clear();
    red.variant_of = Some(id("godot:door.tscn"));
    red.overrides.push(IxOverride {
        target: id("Hinge"),
        property_path: "name".into(),
        value: json!("RedHinge"),
    });
    d.prefabs.push(red);
    let mut instance = at(node("FrontDoor", None), [10.0, 0.0, 0.0]);
    instance.prefab_instance = Some(IxPrefabInstance {
        prefab: id("godot:red_door.tscn"),
        overrides: vec![
            IxOverride {
                target: id("Hinge"),
                property_path: "transform.translation".into(),
                value: json!([1.0, 2.0, 3.0]),
            },
            // Later overrides win: document order.
            IxOverride {
                target: id("Hinge"),
                property_path: "transform.translation".into(),
                value: json!([4.0, 5.0, 6.0]),
            },
            IxOverride {
                target: id("Hinge"),
                property_path: "glow_color".into(),
                value: json!("red"),
            },
        ],
        removed_components: vec![IxComponentRemoval {
            target: id("Lamp"),
            index: 0,
        }],
        added_nodes: vec![node("Knocker", Some("Hinge"))],
    });
    d.scenes.push(scene("godot:level", vec![instance]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let names: std::collections::BTreeSet<String> = s
        .entities
        .iter()
        .map(|e| component(e, "Name").as_str().unwrap().to_owned())
        .collect();
    let expected: std::collections::BTreeSet<String> = ["FrontDoor", "RedHinge", "Lamp", "Knocker"]
        .map(String::from)
        .into();
    assert_eq!(
        names, expected,
        "the single prefab root merges into the instance"
    );
    let front = entity_named(&s, "FrontDoor");
    assert_eq!(
        component(front, "Transform")["translation"],
        json!([10.0, 0.0, 0.0])
    );
    let hinge = entity_named(&s, "RedHinge");
    assert_eq!(
        component(hinge, "Transform")["translation"],
        json!([4.0, 5.0, 6.0])
    );
    assert_eq!(component(hinge, "Parent"), json!(front.id.to_string()));
    let knocker = entity_named(&s, "Knocker");
    assert_eq!(component(knocker, "Parent"), json!(hinge.id.to_string()));
    assert!(
        !entity_named(&s, "Lamp")
            .components
            .contains_key("PointLight"),
        "removed in the instance"
    );
    // The unsupported override path is reported and kept in provenance, not dropped silently.
    let dropped = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.property_path == "glow_color")
        .expect("an entry for the unknown override");
    assert_eq!(dropped.severity, Severity::Dropped);
    let provenance = text(&plan, "imported/level1/import-provenance.ron");
    assert!(
        provenance.contains("godot:red_door.tscn"),
        "instance origin kept"
    );
    assert!(provenance.contains("glow_color"), "{provenance}");
    // The prefabs themselves are written too, flattened (the variant includes its base).
    let red = concordia_scene::read_prefab(
        text(&plan, "imported/level1/prefabs/red_door.prefab.ron"),
        &registry(),
    )
    .unwrap();
    assert_eq!(red.entities.len(), 3);
}

#[test]
fn instance_cycles_are_blocked_not_infinite() {
    let mut d = doc();
    let mut a = door_prefab();
    a.nodes[1].prefab_instance = Some(IxPrefabInstance {
        prefab: a.id.clone(),
        overrides: Vec::new(),
        removed_components: Vec::new(),
        added_nodes: Vec::new(),
    });
    d.prefabs.push(a);
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.severity == Severity::Blocked && e.category == ReportCategory::Prefab),
        "{:?}",
        plan.report.entries
    );
}

#[test]
fn unmapped_component_goes_to_provenance_not_scene() {
    let mut d = level();
    d.scenes[0].nodes[0]
        .components
        .push(unknown("GPUParticles3D"));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let scene_text = text(&plan, "imported/level1/scenes/godot-level.scene.ron");
    assert!(!scene_text.contains("GPUParticles3D"), "{scene_text}");
    read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let provenance: ImportProvenance =
        concordia_scene::read_document(text(&plan, "imported/level1/import-provenance.ron"))
            .unwrap();
    let record = provenance
        .records
        .iter()
        .find(|r| r.source == "godot:level/root")
        .expect("a record for the node");
    let item = &record.unmapped[0];
    assert_eq!(item.feature, "Unknown:GPUParticles3D");
    assert_eq!(item.value["Unknown"]["raw"]["amount"], 64);
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.key == item.report_key)
        .expect("the provenance names its report entry");
    assert_eq!(entry.severity, Severity::Dropped);
    assert_eq!(entry.source_ref.property_path, "components[0]");
    assert!(record.entity.is_some());
}

#[test]
fn silent_drop_helper_catches_an_unaccounted_component() {
    let mut d = level();
    d.scenes[0].nodes[0].components.push(unknown("Path3D"));
    let plan = lower(&level(), &opts(DEST, Path::new("/src"))).unwrap();
    let caught = std::panic::catch_unwind(|| assert_no_silent_drop(&d, &plan));
    assert!(
        caught.is_err(),
        "a component missing from coverage fails the helper"
    );
}

#[test]
fn light_unitless_directional_uses_the_lux_scale() {
    let mut d = level();
    d.scenes[0].nodes[1].components[0] = IxComponent::Light(IxLight {
        kind: IxLightKind::Directional,
        color: [1.0; 3],
        intensity: IxLightIntensity {
            value: 1.0,
            unit: IxLightUnit::Unitless {
                source_pipeline: "godot-energy".into(),
            },
        },
        shadows: false,
        angular_radius: 0.0,
        shadow: None,
        falloff_exponent: None,
        angle_attenuation: None,
        indirect_scale: 1.0,
        specular_scale: 1.0,
        volumetric_scale: 1.0,
    });
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let sun = component(entity_named(&s, "lamp"), "DirectionalLight");
    assert_eq!(sun["illuminance_lux"], json!(UNITLESS_LUX), "{sun}");
    assert_eq!(UNITLESS_LUX, 100_000.0, "a unitless 1.0 is full sun");
}

/// A door instance in a scene: the prefab root carries a light, and one override names a node
/// the prefab doesn't have.
fn door_level(scene_id: &str) -> IxDocument {
    let mut d = doc();
    let mut door = door_prefab();
    door.nodes[0].components.push(point_light(50.0));
    d.prefabs.push(door);
    let mut instance = at(node("FrontDoor", None), [10.0, 0.0, 0.0]);
    instance.prefab_instance = Some(IxPrefabInstance {
        prefab: id("godot:door.tscn"),
        overrides: vec![IxOverride {
            target: id("Missing"),
            property_path: "name".into(),
            value: json!("Ghost"),
        }],
        removed_components: Vec::new(),
        added_nodes: Vec::new(),
    });
    d.scenes.push(scene(scene_id, vec![instance]));
    d
}

fn record<'p>(plan: &'p ImportPlan, source: &str) -> &'p ProvenanceRecord {
    plan.provenance
        .records
        .iter()
        .find(|r| r.source == source)
        .unwrap_or_else(|| panic!("no record {source}: {:?}", plan.provenance.records))
}

#[test]
fn flattened_instances_keep_ids_origins_root_components_and_orphans() {
    let d = door_level("godot:level");
    let o = opts(DEST, Path::new("/src"));
    let plan = lower(&d, &o).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    // Instanced nodes are `<instance>/<prefab node>`; the single root is the instance node.
    let hinge = entity_named(&s, "Hinge");
    let expected: concordia_core::id::EntityId = o
        .namespace
        .derive("entity", "godot:level/FrontDoor/Hinge")
        .unwrap();
    assert_eq!(hinge.id, expected);
    let front = entity_named(&s, "FrontDoor");
    assert_eq!(
        front.id,
        o.namespace
            .derive::<concordia_core::id::EntityId>("entity", "godot:level/FrontDoor")
            .unwrap()
    );
    // The root's own components merge into the instance node.
    assert_eq!(
        component(front, "PointLight")["intensity_lumens"],
        json!(50.0)
    );
    // Every instanced entity remembers the prefab it came from.
    for source in [
        "godot:level/FrontDoor",
        "godot:level/FrontDoor/Hinge",
        "godot:level/FrontDoor/Lamp",
    ] {
        assert_eq!(
            record(&plan, source).instance_of,
            ["godot:door.tscn"],
            "{source}"
        );
    }
    // An override of a node the prefab lacks is kept on the instance's record, with its entry.
    let orphan = record(&plan, "godot:level/FrontDoor")
        .unmapped
        .iter()
        .find(|u| u.value["target"] == "Missing")
        .expect("the orphan override is in provenance");
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.key == orphan.report_key)
        .unwrap();
    assert_eq!(entry.severity, Severity::Dropped);
}

#[test]
fn plan_files_and_provenance_are_in_canonical_order() {
    // Scene source "a:..." sorts before prefab source "godot:...", but its output does not.
    let plan = lower(&door_level("a:level"), &opts(DEST, Path::new("/src"))).unwrap();
    let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.is_sorted(), "{paths:?}");
    let keys: Vec<(&str, &str)> = plan
        .provenance
        .records
        .iter()
        .map(|r| (r.output.as_str(), r.source.as_str()))
        .collect();
    assert!(keys.is_sorted(), "by output, then source: {keys:?}");
    assert!(keys.first().unwrap().0.contains("/prefabs/"), "{keys:?}");
}

/// A format that flattened its own instances (Godot, M5 5.4a) names their origins on the node;
/// they reach provenance, outermost first, ahead of any interchange instancing.
#[test]
fn format_flattened_instance_origins_reach_provenance() {
    let mut d = doc();
    let mut gem = node("Gem/mesh", Some("Gem"));
    gem.instance_of = vec![
        "godot:res://pickup.tscn".into(),
        "godot:res://gem.glb".into(),
    ];
    d.scenes
        .push(scene("godot:level", vec![node("Gem", None), gem]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_eq!(
        record(&plan, "godot:level/Gem/mesh").instance_of,
        ["godot:res://pickup.tscn", "godot:res://gem.glb"]
    );
    assert!(record(&plan, "godot:level/Gem").instance_of.is_empty());
}

fn capsule(offset_y: f64) -> IxComponent {
    IxComponent::Collider(IxCollider {
        shape: IxShape::Capsule {
            radius: 0.4,
            half_height: 0.5,
            axis: IxShapeAxis::Y,
        },
        offset: [0.0, offset_y, 0.0],
        is_sensor: false,
        material: None,
        rotation: concordia_interchange::IDENTITY_ROTATION,
    })
}

fn character() -> IxComponent {
    IxComponent::RigidBody(IxBody {
        kind: IxBodyKind::Character,
        mass: None,
        linear_damping: 0.0,
        angular_damping: 0.0,
        gravity_scale: 1.0,
        ccd: false,
        lock_translation: [false; 3],
        lock_rotation: [false; 3],
        inertia: None,
    })
}

/// A character body with a capsule becomes a `CharacterController` (its feet where the capsule's
/// are) on the capsule's layer; the capsule is the controller's, so no separate collider or body.
#[test]
fn character_body_lowers_to_character_controller() {
    let mut d = doc();
    let mut player = with(with(node("Player", None), character()), capsule(0.9));
    player.layer = Some(1);
    let mut lifted = with(with(node("Lifted", None), character()), capsule(1.5));
    lifted.layer = Some(1);
    let bare = with(node("Bare", None), character());
    let mut side = capsule(0.9);
    if let IxComponent::Collider(c) = &mut side {
        c.offset[0] = 0.3;
    }
    let side = with(with(node("Side", None), character()), side);
    d.scenes
        .push(scene("godot:level", vec![player, lifted, bare, side]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let p = entity_named(&s, "Player");
    let c = component(p, "CharacterController");
    assert!((c["height"].as_f64().unwrap() - 1.8).abs() < 1e-6, "{c}");
    assert!((c["radius"].as_f64().unwrap() - 0.4).abs() < 1e-6, "{c}");
    assert_eq!(c["layer"], 1);
    assert!(
        !p.components.contains_key("Collider"),
        "the capsule is the controller's"
    );
    assert!(!p.components.contains_key("RigidBody"));
    let entries = |object: &str| -> Vec<&ReportEntry> {
        plan.report
            .entries
            .iter()
            .filter(|e| e.source_ref.object == object)
            .collect()
    };
    assert!(
        entries("Player")
            .iter()
            .all(|e| e.severity < Severity::Dropped && e.feature != "character_offset"),
        "a capsule centred {{0.9}} above the feet stands on the origin: {:?}",
        entries("Player")
    );
    // M21 21.95: a capsule not standing on the origin keeps its place through the controller's
    // offset (its feet 0.6 above the origin), so nothing is reported.
    // A zero offset is the default, which canonical text leaves out (21.117).
    assert_eq!(
        component(p, "CharacterController").get("offset"),
        None,
        "zero offset"
    );
    let lifted = component(entity_named(&s, "Lifted"), "CharacterController");
    assert!(
        (lifted["offset"][1].as_f64().unwrap() - 0.6).abs() < 1e-5,
        "{lifted}"
    );
    assert!(
        !entries("Lifted")
            .iter()
            .any(|e| e.feature == "character_offset"),
        "{:?}",
        entries("Lifted")
    );
    assert!(
        entity_named(&s, "Lifted")
            .components
            .contains_key("CharacterController")
    );
    // M21 21.97: a sideways offset turns with the body, so it maps as it is and isn't reported.
    let side = component(entity_named(&s, "Side"), "CharacterController");
    assert!(
        (side["offset"][0].as_f64().unwrap() - 0.3).abs() < 1e-5,
        "{side}"
    );
    assert!(
        entries("Side")
            .iter()
            .all(|e| e.feature != "character_offset"),
        "{:?}",
        entries("Side")
    );
    // Without a capsule there is nothing to build the controller from: reported, not guessed.
    assert!(
        entries("Bare")
            .iter()
            .any(|e| e.feature == "character" && e.severity == Severity::NeedsAgent),
        "{:?}",
        entries("Bare")
    );
    assert!(
        !entity_named(&s, "Bare")
            .components
            .contains_key("CharacterController")
    );
}

/// Only a character's upright capsule is its controller's; on another body the same capsule
/// is a collider. A layer beyond the engine's 16 is reported and falls back to 0.
#[test]
fn capsules_of_other_bodies_stay_colliders_and_far_layers_fall_back() {
    let mut d = doc();
    let rolling = IxComponent::RigidBody(IxBody {
        kind: IxBodyKind::Dynamic,
        mass: Some(1.0),
        linear_damping: 0.0,
        angular_damping: 0.0,
        gravity_scale: 1.0,
        ccd: false,
        lock_translation: [false; 3],
        lock_rotation: [false; 3],
        inertia: None,
    });
    let pill = with(with(node("Pill", None), rolling), capsule(0.0));
    let mut far = with(with(node("Far", None), character()), capsule(0.9));
    far.layer = Some(16);
    d.scenes.push(scene("godot:level", vec![pill, far]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let pill = entity_named(&s, "Pill");
    assert!(
        pill.components.contains_key("Collider"),
        "{:?}",
        pill.components.keys()
    );
    assert!(!pill.components.contains_key("CharacterController"));
    assert_eq!(
        component(entity_named(&s, "Far"), "CharacterController")["layer"],
        0
    );
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == "Far"
                && e.feature == "layer"
                && e.severity == Severity::Approximated)
    );
}

fn door(unit_id: &str) -> IxScriptRef {
    IxScriptRef {
        unit_id: unit_id.into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/door.gd".into(),
        field_values: Default::default(),
        singleton: None,
    }
}

/// Units join the plan's files (counted in its summary); one unit path planned twice is an error.
#[test]
fn planned_units_are_counted_and_never_planned_twice() {
    let mut plan = lower(&level(), &opts(DEST, Path::new("/src"))).unwrap();
    let before = plan.files.len();
    plan.add_units(&[door("scripts/door.gd")], &StubUnits)
        .unwrap();
    assert_eq!(plan.files.len(), before + 1);
    assert_eq!(plan.summary.files as usize, plan.files.len());
    let err = plan
        .add_units(&[door("scripts/door.gd")], &StubUnits)
        .unwrap_err();
    assert!(err.to_string().contains("planned twice"), "{err}");
}

/// A stub names the script it translates, which need not be its id.
#[test]
fn unit_stubs_name_their_source_script() {
    let file = StubUnits.unit(&door("doors/main")).unwrap();
    assert_eq!(file.path, "port/units/doors/main.unit.ron");
    let stub: UnitStub = concordia_scene::read_document(&file.text).unwrap();
    assert_eq!(stub.id, "doors/main");
    assert_eq!(stub.source, "scripts/door.gd");
}

fn body(kind: IxBodyKind) -> IxComponent {
    IxComponent::RigidBody(IxBody {
        kind,
        mass: None,
        linear_damping: 0.0,
        angular_damping: 0.0,
        gravity_scale: 1.0,
        ccd: false,
        lock_translation: [false; 3],
        lock_rotation: [false; 3],
        inertia: None,
    })
}

fn shaped(shape: IxShape) -> IxComponent {
    IxComponent::Collider(IxCollider {
        shape,
        offset: [0.0; 3],
        is_sensor: false,
        material: None,
        rotation: concordia_interchange::IDENTITY_ROTATION,
    })
}

fn quad() -> IxShape {
    IxShape::Triangles {
        vertices: vec![
            [-1.0, 0.0, -1.0],
            [1.0, 0.0, -1.0],
            [1.0, 0.0, 1.0],
            [-1.0, 0.0, 1.0],
        ],
        indices: vec![[0, 2, 1], [0, 3, 2]],
    }
}

/// Cylinders, point hulls and triangle soups (since 1.2) become the engine's shapes; a moving
/// body can't have a mesh, so its triangles become their hull, reported.
#[test]
fn cylinder_hull_and_triangle_shapes_lower_to_engine_colliders() {
    let mut d = doc();
    let corners: Vec<[f64; 3]> = (0..8)
        .map(|i| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64])
        .collect();
    d.scenes.push(scene(
        "godot:level",
        vec![
            with(
                with(node("Post", None), body(IxBodyKind::Static)),
                shaped(IxShape::Cylinder {
                    radius: 0.5,
                    half_height: 2.0,
                    axis: IxShapeAxis::Y,
                }),
            ),
            with(
                with(node("Log", None), body(IxBodyKind::Static)),
                shaped(IxShape::Cylinder {
                    radius: 0.5,
                    half_height: 2.0,
                    axis: IxShapeAxis::X,
                }),
            ),
            with(
                with(node("Rock", None), body(IxBodyKind::Dynamic)),
                shaped(IxShape::ConvexPoints {
                    points: corners.clone(),
                }),
            ),
            with(
                with(node("Floor", None), body(IxBodyKind::Static)),
                shaped(quad()),
            ),
            with(
                with(node("Raft", None), body(IxBodyKind::Dynamic)),
                shaped(quad()),
            ),
            with(
                with(node("Lift", None), body(IxBodyKind::Kinematic)),
                shaped(quad()),
            ),
        ],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let shape = |name: &str| component(entity_named(&s, name), "Collider")["shape"].clone();
    assert_eq!(
        shape("Post"),
        json!({"Cylinder": {"half_height": 2.0, "radius": 0.5}})
    );
    assert_eq!(
        shape("Rock")["ConvexHull"]["points"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(
        shape("Floor"),
        json!({"TriMesh": {
            "vertices": [[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0]],
            "triangles": [[0, 2, 1], [0, 3, 2]]
        }})
    );
    assert_eq!(
        shape("Raft")["ConvexHull"]["points"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let reported = |object: &str, feature: &str| {
        plan.report.entries.iter().any(|e| {
            e.source_ref.object == object
                && e.feature == feature
                && e.severity == Severity::Approximated
        })
    };
    // A cylinder along X is a Y cylinder turned onto X (M21 21.78), not an approximation.
    assert!(!reported("Log", "cylinder_axis"));
    let turn: Vec<f64> =
        serde_json::from_value(component(entity_named(&s, "Log"), "Collider")["rotation"].clone())
            .unwrap();
    let h = std::f64::consts::FRAC_1_SQRT_2;
    for (got, want) in turn.iter().zip([0.0, 0.0, -h, h]) {
        assert!((got - want).abs() < 1e-6, "{turn:?}");
    }
    assert!(reported("Raft", "moving_mesh"));
    assert!(!reported("Floor", "moving_mesh"));
    // A kinematic body is moved by its transform, not by forces: its mesh stays a mesh.
    assert_eq!(shape("Lift"), shape("Floor"));
    assert!(!reported("Lift", "moving_mesh"));
}

/// Bodies are root entities in the engine (it simulates them in world space): a nested body is
/// lifted to the root at its world transform, its own children stay under it, and the source
/// parent is kept in provenance with a report entry naming it.
#[test]
fn nested_bodies_lower_as_roots_at_their_world_transform() {
    let mut d = doc();
    let mut cart = at(node("Cart", Some("World")), [10.0, 0.0, 0.0]);
    cart.transform.rotation = [
        0.0,
        std::f64::consts::FRAC_1_SQRT_2,
        0.0,
        std::f64::consts::FRAC_1_SQRT_2,
    ];
    cart.transform.scale = [2.0, 2.0, 2.0];
    d.scenes.push(scene(
        "godot:level",
        vec![
            node("World", None),
            cart,
            with(
                with(
                    at(node("Box", Some("Cart")), [1.0, 0.0, 0.0]),
                    body(IxBodyKind::Dynamic),
                ),
                shaped(IxShape::Sphere { radius: 0.5 }),
            ),
            at(node("Lid", Some("Box")), [0.0, 1.0, 0.0]),
        ],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let boxed = entity_named(&s, "Box");
    assert!(
        !boxed.components.contains_key("Parent"),
        "the body is a root"
    );
    let t = component(boxed, "Transform");
    let close = |a: &serde_json::Value, b: [f64; 3]| {
        (0..3).all(|i| (a[i].as_f64().unwrap() - b[i]).abs() < 1e-5)
    };
    assert!(close(&t["translation"], [10.0, 0.0, -2.0]), "{t}");
    assert!(close(&t["scale"], [2.0, 2.0, 2.0]), "{t}");
    assert!(
        (t["rotation"][1].as_f64().unwrap().abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-5
    );
    let lid = entity_named(&s, "Lid");
    assert_eq!(
        component(lid, "Parent"),
        json!(boxed.id),
        "its children stay under it"
    );
    let record = plan
        .provenance
        .records
        .iter()
        .find(|r| r.source == "godot:level/Box")
        .unwrap();
    assert_eq!(record.hoisted_from.as_deref(), Some("Cart"));
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == "Box"
                && e.feature == "hoisted_body"
                && e.severity == Severity::Approximated
                && e.message.contains("Cart"))
    );
    assert!(component(entity_named(&s, "Cart"), "Transform")["translation"][0] == 10.0);
}

/// M21 21.74: a body under the scene's root is placed with the scene as before, so its hoist is
/// Info, not Approximated.
#[test]
fn bodies_hoisted_from_the_scene_root_are_info() {
    let mut d = doc();
    d.scenes.push(scene(
        "godot:level",
        vec![
            node("Root", None),
            with(node("Crate", Some("Root")), body(IxBodyKind::Dynamic)),
        ],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let hoist = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "Crate" && e.feature == "hoisted_body")
        .expect("the hoist is reported");
    assert_eq!(hoist.severity, Severity::Info, "{hoist:#?}");
    assert!(hoist.message.contains("child of the scene's root"));
}

/// M21 21.95 (ADR-0528): static and kinematic bodies (areas) stay under their parent and follow
/// it in the engine, so they aren't lifted or reported; a node's collision bits become its
/// collider's groups and an unpickable node gets `NotPickable`.
#[test]
fn attached_bodies_keep_their_parent_with_groups_and_pickability() {
    let mut d = doc();
    let mut area = with(
        with(
            at(node("Vision", Some("Cart")), [1.0, 0.0, 0.0]),
            body(IxBodyKind::Kinematic),
        ),
        shaped(IxShape::Sphere { radius: 0.5 }),
    );
    area.collision = Some(concordia_interchange::IxCollisionBits {
        layers: 0,
        mask: 0b10,
    });
    area.pickable = false;
    d.scenes.push(scene(
        "godot:level",
        vec![
            node("World", None),
            at(node("Cart", Some("World")), [10.0, 0.0, 0.0]),
            area,
        ],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let vision = entity_named(&s, "Vision");
    assert_eq!(
        component(vision, "Parent"),
        json!(entity_named(&s, "Cart").id)
    );
    assert_eq!(component(vision, "Transform")["translation"][0], 1.0);
    assert_eq!(
        component(vision, "Collider")["groups"],
        json!({"member": 0, "mask": 2})
    );
    assert!(vision.components.contains_key("NotPickable"));
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.feature == "hoisted_body"),
        "{:?}",
        plan.report.entries
    );
}

/// M21 21.74: a type's leftover properties name their keys and leave out those another entry
/// on the node already reports; when every key has its own entry, the entry is Info.
#[test]
fn leftover_properties_name_their_keys_and_skip_reported_ones() {
    let lowered = |raw: serde_json::Value| {
        let mut d = level();
        d.scenes[0].nodes[0].components.push(IxComponent::Unknown {
            source_type: "Label:properties".into(),
            raw,
        });
        d.report.push(ReportEntry::new(
            Severity::Approximated,
            ReportCategory::Ui,
            SourceRef {
                file: "godot:level".into(),
                object: "root".into(),
                property_path: "theme_override_fonts/font".into(),
            },
            "theme_override_fonts/font",
            "the font is reported here",
        ));
        let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
        assert_no_silent_drop(&d, &plan);
        plan.report
            .entries
            .into_iter()
            .find(|e| e.feature == "Unknown:Label:properties")
            .expect("the leftovers are reported")
    };
    let e = lowered(json!({"theme_override_fonts/font": "x", "uppercase": true}));
    assert_eq!(e.severity, Severity::Dropped);
    assert_eq!(
        e.message,
        "Label's properties (uppercase) have no engine equivalent in interchange v1; kept in \
         provenance"
    );
    // Unreal's importer nests the leftovers under `properties`.
    let e =
        lowered(json!({"name": "Label", "class": "/Script/X", "properties": {"uppercase": true}}));
    assert!(
        e.message.starts_with("Label's properties (uppercase) have"),
        "{}",
        e.message
    );
    let e = lowered(json!({"theme_override_fonts/font": "x"}));
    assert_eq!(e.severity, Severity::Info);
    assert!(
        e.message
            .starts_with("Label's leftover properties (theme_override_fonts/font) each have"),
        "{}",
        e.message
    );
}

/// Triplanar projection (since 1.2) lowers to the slab's projection (M5 5.0); a scale that
/// differs per axis becomes their mean, reported.
#[test]
fn triplanar_materials_lower_to_the_slab_projection() {
    let mut d = doc();
    let mut model = pbr();
    model.triplanar = Some(IxTriplanar {
        world_space: false,
        scale: [0.5; 3],
        sharpness: 2.0,
    });
    d.materials.push(material("mat:rock", Some(model.clone())));
    model.triplanar = Some(IxTriplanar {
        world_space: true,
        scale: [1.0, 2.0, 3.0],
        sharpness: 4.0,
    });
    d.materials.push(material("mat:wall", Some(model.clone())));
    // 5.0's slab allows sharpness 0..=64; the limit is kept, past it is clamped and reported.
    for (name, sharpness) in [("mat:edge", 64.0), ("mat:past", 100.0)] {
        model.triplanar = Some(IxTriplanar {
            world_space: true,
            scale: [1.0; 3],
            sharpness,
        });
        d.materials.push(material(name, Some(model.clone())));
    }
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let slab = |name: &str| {
        let path = format!("{DEST}/materials/{name}.material.ron");
        let m = concordia_assets::read_material(text(&plan, &path))
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let concordia_assets::MaterialNode::Slab(s) = &m.nodes["base"] else {
            panic!("a slab")
        };
        s.triplanar.expect("projected")
    };
    let rock = slab("mat-rock");
    assert_eq!(rock.space, concordia_assets::ProjectionSpace::Object);
    assert_eq!((rock.scale, rock.sharpness), (0.5, 2.0));
    let wall = slab("mat-wall");
    assert_eq!(wall.space, concordia_assets::ProjectionSpace::World);
    assert_eq!(wall.scale, 2.0);
    let reported = |object: &str, feature: &str| {
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == object && e.feature == feature)
    };
    assert!(!reported("mat:rock", "triplanar") && !reported("mat:rock", "triplanar_scale"));
    assert!(reported("mat:wall", "triplanar_scale"));
    assert_eq!(slab("mat-edge").sharpness, 64.0);
    assert_eq!(slab("mat-past").sharpness, 64.0);
    assert!(!reported("mat:edge", "clamped"));
    assert!(reported("mat:past", "clamped"));
}

/// M21 21.66: an unlit material's base colour above 1 (an unshaded HDR albedo) draws whole: the
/// excess is emitted through the base texture; a lit one, or one that already emits, keeps the
/// clamp and says so.
#[test]
fn an_unlit_base_colour_above_one_emits_its_excess() {
    let mut d = doc();
    let mut model = pbr();
    model.base_color = [1.5, 0.5, 3.0, 0.8];
    model.unlit = true;
    d.materials.push(material("mat:glow", Some(model.clone())));
    let mut emitting = model.clone();
    emitting.emissive = [0.0, 1.0, 0.0];
    emitting.emissive_strength = 2.0;
    d.materials.push(material("mat:emits", Some(emitting)));
    model.unlit = false;
    d.materials.push(material("mat:lit", Some(model)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let slab = |name: &str| {
        let path = format!("{DEST}/materials/{name}.material.ron");
        let m = concordia_assets::read_material(text(&plan, &path))
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let concordia_assets::MaterialNode::Slab(s) = &m.nodes["base"] else {
            panic!("a slab")
        };
        s.clone()
    };
    let glow = slab("mat-glow");
    assert_eq!(glow.base_color, [1.0, 0.5, 1.0, 0.8]);
    assert_eq!(glow.emissive, [0.5, 0.0, 2.0]);
    assert_eq!(glow.emissive_strength, 1.0);
    assert_eq!(glow.emissive_texture, glow.base_color_texture);
    let reported = |object: &str, feature: &str| {
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == object && e.feature == feature)
    };
    assert!(reported("mat:glow", "unlit_overflow") && !reported("mat:glow", "clamped"));
    for name in ["mat:emits", "mat:lit"] {
        let s = slab(&name.replace(':', "-"));
        assert_eq!(s.base_color, [1.0, 0.5, 1.0, 0.8], "{name}");
        assert!(
            reported(name, "clamped") && !reported(name, "unlit_overflow"),
            "{name}"
        );
    }
    assert_eq!(slab("mat-lit").emissive, [0.0; 3]);
}

/// A 3 × 3 raw grid terrain (since 1.3) in a document of its own: heights 0..2 along +X.
fn grid_terrain(dir: &Path) -> IxDocument {
    let heights: Vec<u8> = (0..9u16)
        .flat_map(|i| ((i % 3) * 32767).to_le_bytes())
        .collect();
    std::fs::write(dir.join("h.r16"), heights).unwrap();
    std::fs::write(dir.join("a.r8"), [255u8; 9]).unwrap();
    std::fs::write(dir.join("b.r8"), [0, 255, 255, 0, 255, 255, 0, 255, 255]).unwrap();
    let mut d = doc();
    for (asset, path) in [("h", "h.r16"), ("a", "a.r8"), ("b", "b.r8")] {
        d.assets.push(IxAsset {
            id: id(asset),
            path: path.into(),
            kind: IxAssetKind::Other,
            generate_lods: None,
            generate_uv1: None,
            sample_rate: None,
        });
    }
    let layer = |w: &str| IxTerrainLayer {
        albedo: None,
        normal: None,
        weightmap: Some(id(w)),
        tile_size: [1.0, 1.0],
    };
    let terrain = IxComponent::Terrain(IxTerrain {
        heightmap: id("h"),
        size: [4.0, 4.0],
        height_scale: 2.0,
        layers: vec![layer("a"), layer("b")],
        holes: None,
        grid: Some(IxTerrainGrid {
            columns: 3,
            rows: 3,
        }),
        height_base: 0.0,
        axes: None,
    });
    d.scenes
        .push(scene("s", vec![with(node("land", None), terrain)]));
    d
}

#[test]
fn raw_grid_terrain_lowers_to_trimesh_chunks_and_splat() {
    let dir = tempfile::tempdir().unwrap();
    let d = grid_terrain(dir.path());
    let plan = lower(&d, &opts(DEST, dir.path())).unwrap();
    assert_no_silent_drop(&d, &plan);
    assert!(
        !plan
            .files
            .iter()
            .any(|f| f.path.ends_with(".r16") || f.path.ends_with(".r8")),
        "raw maps are read into the terrain, not copied"
    );
    let scene = read_scene(&plan, &format!("{DEST}/scenes/s.scene.ron"));
    let collider = component(entity_named(&scene, "land"), "Collider");
    let vertices = collider["shape"]["TriMesh"]["vertices"].as_array().unwrap();
    assert_eq!(vertices.len(), 9);
    // Column 2 of row 0 is at x 4, height 2 (a full 16-bit sample is the height scale).
    let v = vertices[2].as_array().unwrap();
    assert!(
        (v[0].as_f64().unwrap() - 4.0).abs() < 1e-4 && (v[1].as_f64().unwrap() - 2.0).abs() < 1e-3
    );
    let chunk = entity_named(&scene, "terrain_chunk_0_0");
    assert!(
        component(chunk, "MeshRenderer")["mesh"]
            .to_string()
            .contains("mesh/mesh/0")
    );
    let glb = plan
        .files
        .iter()
        .find(|f| f.path == format!("{DEST}/terrain/land/chunk_0_0.glb"))
        .expect("the chunk mesh");
    assert!(matches!(&glb.content, lower::PlannedContent::Bytes(b) if b.starts_with(b"glTF")));
    let splat = concordia_assets::read_material(text(
        &plan,
        &format!("{DEST}/terrain/land.terrain_splat4.material.ron"),
    ))
    .unwrap();
    let concordia_assets::MaterialNode::Horizontal { mix_texture, .. } = &splat.nodes[&splat.root]
    else {
        panic!("two layers blend: {splat:?}")
    };
    assert!(mix_texture.is_some());
    // Layer b's cumulative mix: b / (a + b) = 0.5 where it is painted.
    let mix = plan
        .files
        .iter()
        .find(|f| f.path == format!("{DEST}/terrain/land/mix_1.png"))
        .expect("the mix map");
    let lower::PlannedContent::Bytes(png) = &mix.content else {
        panic!()
    };
    let img = image::load_from_memory(png).unwrap().to_rgba8();
    assert_eq!((img.get_pixel(0, 0)[0], img.get_pixel(1, 0)[0]), (0, 128));
}

#[test]
fn builtin_meshes_and_model_materials_lower_to_asset_refs() {
    let mut d = doc();
    d.assets.push(IxAsset {
        id: id("model"),
        path: "m.glb".into(),
        kind: IxAssetKind::Model,
        generate_lods: None,
        generate_uv1: None,
        sample_rate: None,
    });
    d.materials.push(IxMaterial {
        from_model: Some(IxMeshRef {
            asset: id("model"),
            sub_path: "material/Baked".into(),
        }),
        ..material("baked", None)
    });
    let renderer = |mesh: &str, material: &str| IxComponent::MeshRenderer {
        mesh: IxMeshRef {
            asset: id(mesh),
            sub_path: String::new(),
        },
        materials: vec![id(material)],
        cast_shadows: true,
    };
    d.scenes.push(scene(
        "s",
        vec![
            with(node("cube", None), renderer("builtin:mesh/cube", "none")),
            with(node("orb", None), renderer("model", "baked")),
        ],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let scene = read_scene(&plan, &format!("{DEST}/scenes/s.scene.ron"));
    let cube = component(entity_named(&scene, "cube"), "MeshRenderer");
    // Asset references write in their string form.
    assert_eq!(cube["mesh"], json!("builtin:mesh/cube"));
    let orb = component(entity_named(&scene, "orb"), "MeshRenderer");
    let material = orb["material"].as_str().unwrap_or_default();
    assert!(material.ends_with("#material/Baked"), "{orb}");
    assert!(
        !plan.files.iter().any(|f| f.path.contains("materials/")),
        "a model's own material writes no file"
    );
}

/// A 40 × 35 grid (2 × 2 chunks) with Unreal's height encoding at unit scale (32768 is zero,
/// 128 steps a unit) and three textured layers.
fn encoded_terrain(dir: &Path) -> IxDocument {
    let (columns, rows) = (40u32, 35u32);
    let samples: Vec<u16> = (0..columns * rows)
        .map(|p| match p % 4 {
            0 => 0,
            1 => 32768,
            2 => 65535,
            _ => (p * 37 % 65536) as u16,
        })
        .collect();
    let heights: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(dir.join("h.r16"), heights).unwrap();
    let count = (columns * rows) as usize;
    for (name, w) in [("a", 255u8), ("b", 128), ("c", 64)] {
        std::fs::write(dir.join(format!("{name}.r8")), vec![w; count]).unwrap();
    }
    let mut d = doc();
    for (asset, path, kind) in [
        ("h", "h.r16", IxAssetKind::Other),
        ("a", "a.r8", IxAssetKind::Other),
        ("b", "b.r8", IxAssetKind::Other),
        ("c", "c.r8", IxAssetKind::Other),
        ("img", "grass.png", IxAssetKind::Image),
    ] {
        d.assets.push(IxAsset {
            id: id(asset),
            path: path.into(),
            kind,
            generate_lods: None,
            generate_uv1: None,
            sample_rate: None,
        });
    }
    d.textures.push(IxTexture {
        id: id("grass"),
        asset: id("img"),
    });
    let layer = |w: &str| IxTerrainLayer {
        albedo: Some(texture_ref("grass")),
        normal: None,
        weightmap: Some(id(w)),
        tile_size: [2.0, 17.0],
    };
    let terrain = IxComponent::Terrain(IxTerrain {
        heightmap: id("h"),
        size: [78.0, 34.0],
        height_scale: 32767.0 / 128.0,
        layers: vec![layer("a"), layer("b"), layer("c")],
        holes: None,
        grid: Some(IxTerrainGrid { columns, rows }),
        height_base: -256.0,
        axes: None,
    });
    d.scenes
        .push(scene("s", vec![with(node("land", None), terrain)]));
    d
}

#[test]
fn raw_grid_heights_and_splat_match_hand_values() {
    let dir = tempfile::tempdir().unwrap();
    let d = encoded_terrain(dir.path());
    let plan = lower(&d, &opts(DEST, dir.path())).unwrap();
    assert_no_silent_drop(&d, &plan);
    let scene = read_scene(&plan, &format!("{DEST}/scenes/s.scene.ron"));
    let collider = component(entity_named(&scene, "land"), "Collider");
    let vertices = collider["shape"]["TriMesh"]["vertices"].as_array().unwrap();
    assert_eq!(vertices.len(), 40 * 35);
    // Sample s is (s − 32768) / 128 units high.
    for (p, expected) in [
        (0, -256.0),
        (1, 0.0),
        (2, 32767.0 / 128.0),
        (7, (7 * 37 - 32768) as f64 / 128.0),
    ] {
        let y = vertices[p][1].as_f64().unwrap();
        assert!((y - expected).abs() < 1e-3, "vertex {p}: {y} vs {expected}");
    }
    let chunks = plan
        .files
        .iter()
        .filter(|f| f.path.contains("/terrain/land/chunk_"))
        .count();
    assert_eq!(chunks, 4, "39 × 34 quads in 32-quad chunks");

    let splat = concordia_assets::read_material(text(
        &plan,
        &format!("{DEST}/terrain/land.terrain_splat4.material.ron"),
    ))
    .unwrap();
    assert_eq!(splat.root, "blend_2");
    let horizontal = |name: &str| match &splat.nodes[name] {
        concordia_assets::MaterialNode::Horizontal { a, b, mix_uv, .. } => {
            (a.clone(), b.clone(), *mix_uv)
        }
        other => panic!("{name}: {other:?}"),
    };
    // Each layer goes over the blend of the ones below it.
    let (a, b, uv) = horizontal("blend_1");
    assert_eq!((a.as_str(), b.as_str()), ("layer_0", "layer_1"));
    // Texel centres on the vertices: scale (n − 1) / n, offset half a texel.
    assert_eq!(uv.offset, [0.5 / 40.0, 0.5 / 35.0]);
    assert_eq!(uv.scale, [39.0 / 40.0, 34.0 / 35.0]);
    let (a, b, _) = horizontal("blend_2");
    assert_eq!((a.as_str(), b.as_str()), ("blend_1", "layer_2"));
    // A layer's albedo repeats size / tile_size times.
    let concordia_assets::MaterialNode::Slab(slab) = &splat.nodes["layer_0"] else {
        panic!()
    };
    assert!(slab.base_color_texture.is_some());
    assert_eq!(slab.base_color_uv.scale, [39.0, 2.0]);
    // Mix maps are data, not colour.
    let mix = plan
        .files
        .iter()
        .find(|f| f.path == format!("{DEST}/terrain/land/mix_1.png"))
        .expect("the mix map");
    assert_eq!(
        mix.asset.as_ref().unwrap().settings,
        Some(serde_json::to_value(concordia_import_model::TextureUsage::Data.settings()).unwrap())
    );
}

/// An instanced mesh (M5 5.12): the engine has no instanced-mesh component (the renderer batches
/// equal meshes), so each instance becomes a child entity `<node>_instance_<k>` (source
/// `<node>#instance/<k>`, k from 0) drawing the mesh with the component's materials and shadows
/// at its own transform, and the expansion is reported `Approximated`. Without instances it is
/// `NeedsAgent` and adds nothing.
#[test]
fn instanced_mesh_lowers_to_the_instanced_mesh_component() {
    let mut d = doc();
    d.materials.push(material("stone", None));
    d.materials.push(material("moss", None));
    let half_turn = std::f64::consts::FRAC_1_SQRT_2;
    let transforms = [
        ([0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0]),
        (
            [2.0, 0.5, 1.0],
            [0.0, half_turn, 0.0, half_turn],
            [1.0, 2.0, 1.0],
        ),
        (
            [4.0, 0.0, -3.0],
            [half_turn, 0.0, 0.0, half_turn],
            [0.5, 0.5, 0.5],
        ),
    ];
    let cube = || IxMeshRef {
        asset: id("builtin:mesh/cube"),
        sub_path: String::new(),
    };
    let trs: Vec<IxTrs> = transforms
        .iter()
        .map(|&(translation, rotation, scale)| IxTrs {
            translation,
            rotation,
            scale,
        })
        .collect();
    let mut rocks =
        IxComponent::instanced_mesh(cube(), vec![id("moss"), id("stone")], trs.clone(), false);
    if let IxComponent::InstancedMesh {
        colors,
        custom,
        visible,
        ..
    } = &mut rocks
    {
        *colors = vec![
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
        ];
        *custom = vec![[7.0, 0.0, 0.0, 0.0]];
        *visible = Some(2);
    }
    let empty = IxComponent::instanced_mesh(cube(), vec![id("moss")], Vec::new(), true);
    d.scenes.push(scene(
        "s",
        vec![
            with(at(node("rocks", None), [5.0, 0.0, 0.0]), rocks),
            with(node("empty", None), empty),
        ],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let scene = read_scene(&plan, &format!("{DEST}/scenes/s.scene.ron"));
    let rocks = entity_named(&scene, "rocks");
    assert!(
        !rocks.components.contains_key("MeshRenderer"),
        "drawn by its instances alone"
    );
    let c = component(rocks, "InstancedMesh");
    assert_eq!(c["mesh"], json!("builtin:mesh/cube"));
    assert!(
        c["material"]
            .as_str()
            .is_some_and(|m| m.starts_with("asset:")),
        "the first material: {c}"
    );
    assert_eq!(c["cast_shadows"], json!(false));
    assert_eq!(c["visible"], json!(2));
    let instances = c["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 3, "{c}");
    for (k, (translation, rotation, scale)) in transforms.iter().enumerate() {
        let t = &instances[k]["transform"];
        let close = |key: &str, want: &[f64]| {
            let got: Vec<f64> = t[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6)
        };
        assert!(
            close("translation", translation)
                && close("rotation", rotation)
                && close("scale", scale),
            "instance {k}: {t}"
        );
    }
    assert_eq!(instances[1]["color"], json!([0.0, 1.0, 0.0, 1.0]));
    assert!(
        instances[2]
            .get("custom")
            .is_none_or(|c| c == &json!([0.0, 0.0, 0.0, 0.0])),
        "a wrong count draws the default: {c}"
    );
    assert!(
        scene.entities.iter().all(|e| {
            e.components
                .get("Name")
                .and_then(|c| c.to_json().ok())
                .is_none_or(|n| n != json!("rocks_instance_0"))
        }),
        "no child entities per instance"
    );
    let empty = component(entity_named(&scene, "empty"), "InstancedMesh");
    assert_eq!(
        empty["instances"],
        json!([]),
        "none yet: an empty component"
    );
    let reported: Vec<&ReportEntry> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "InstancedMesh")
        .collect();
    assert_eq!(reported.len(), 1, "{reported:#?}");
    assert_eq!(reported[0].severity, Severity::Approximated);
    assert!(
        reported[0].message.contains("1 custom for 3"),
        "{}",
        reported[0].message
    );
}

#[test]
fn generate_uv1_lowers_to_the_model_uv1_setting() {
    let mut d = doc();
    for (asset, path, kind, uv1) in [
        ("lit", "lit.glb", IxAssetKind::Model, Some(true)),
        ("plain", "plain.glb", IxAssetKind::Model, None),
        ("kept", "kept.glb", IxAssetKind::Model, Some(false)),
        ("img", "grass.png", IxAssetKind::Image, Some(true)),
    ] {
        d.assets.push(IxAsset {
            id: id(asset),
            path: path.into(),
            kind,
            generate_lods: None,
            generate_uv1: uv1,
            sample_rate: None,
        });
    }
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let settings = |name: &str| {
        plan.files
            .iter()
            .find(|f| f.path == format!("{DEST}/assets/{name}"))
            .unwrap_or_else(|| panic!("{name} is copied"))
            .asset
            .as_ref()
            .unwrap()
            .settings
            .clone()
    };
    assert_eq!(settings("lit.glb"), Some(json!({"uv1": "generate"})));
    assert_eq!(settings("plain.glb"), None, "unset keeps the defaults");
    assert_eq!(settings("kept.glb"), None, "false is the default, keep");
    assert_eq!(settings("grass.png"), None, "only models have UV sets");
    let dropped = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "img" && e.source_ref.property_path == "generate_uv1")
        .expect("generate_uv1 on an image is reported");
    assert_eq!(dropped.severity, Severity::Dropped);
}

/// M21 21.2: scenes `x`, `x` and `x-1` slug to `x-0`, `x-1` and `x-1`. The two that share a
/// path are a `Blocked` entry naming both, neither is planned, and the rest still lowers.
#[test]
fn two_sources_mapping_to_one_output_are_blocked_by_name() {
    let mut d = doc();
    for (scene_id, name) in [("godot:a", "x"), ("godot:b", "x"), ("godot:c", "x-1")] {
        let mut s = scene(scene_id, vec![node("root", None)]);
        s.name = name.into();
        d.scenes.push(s);
    }
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
    assert!(
        paths.contains(&"imported/level1/scenes/x-0.scene.ron"),
        "{paths:?}"
    );
    assert!(
        !paths.contains(&"imported/level1/scenes/x-1.scene.ron"),
        "{paths:?}"
    );
    let mut unique = paths.clone();
    unique.dedup();
    assert_eq!(unique, paths, "one file per output path");
    let blocked: Vec<&ReportEntry> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "output_path")
        .collect();
    let [entry] = blocked.as_slice() else {
        panic!("{blocked:?}")
    };
    assert_eq!(entry.severity, Severity::Blocked);
    assert_eq!(
        entry.source_ref.object,
        "imported/level1/scenes/x-1.scene.ron"
    );
    for source in ["godot:b", "godot:c"] {
        assert!(entry.message.contains(source), "{}", entry.message);
    }
    assert!(
        text(&plan, "imported/level1/import-report.ron").contains("output_path"),
        "the written report has it"
    );
    assert_eq!(plan.summary.files as usize, plan.files.len());
}

/// M21 cleanup of 21.2: the entities of scenes left out for sharing an output path are not
/// counted; the kept scene's are.
#[test]
fn entities_of_clashing_scenes_are_not_counted() {
    let mut d = doc();
    let nodes = |n: usize| {
        let mut nodes = vec![node("root", None)];
        nodes.extend((1..n).map(|i| node(&format!("child{i}"), Some("root"))));
        nodes
    };
    for (scene_id, name, count) in [
        ("godot:a", "x", 2),
        ("godot:b", "x", 3),
        ("godot:c", "x-1", 4),
    ] {
        let mut s = scene(scene_id, nodes(count));
        s.name = name.into();
        d.scenes.push(s);
    }
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_eq!(plan.summary.scenes, 1);
    assert_eq!(
        plan.summary.entities, 2,
        "only x-0's two entities are written"
    );
}

/// A sun with its angular size and cascades (interchange 1.34, M21 21.44): split fractions,
/// blending and softness reach `DirectionalLight.shadows`; splits the engine can't place fall
/// back to its own, reported.
#[test]
fn a_suns_angular_size_and_cascades_lower_onto_its_shadows() {
    let sun = |shadow: IxSunShadow| {
        let mut d = level();
        d.scenes[0].nodes[1].components[0] = IxComponent::Light(IxLight {
            kind: IxLightKind::Directional,
            color: [1.0; 3],
            intensity: IxLightIntensity {
                value: 1.0,
                unit: IxLightUnit::Lux,
            },
            shadows: true,
            angular_radius: 0.01,
            shadow: Some(shadow),
            falloff_exponent: None,
            angle_attenuation: None,
            indirect_scale: 1.0,
            specular_scale: 1.0,
            volumetric_scale: 1.0,
        });
        let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
        assert_no_silent_drop(&d, &plan);
        let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
        (
            component(entity_named(&s, "lamp"), "DirectionalLight"),
            plan,
        )
    };
    let split = IxSunShadow {
        cascades: Some(4),
        max_distance: Some(200.0),
        split_fractions: Some(vec![0.1, 0.2, 0.5]),
        distribution_exponent: None,
        transition: 0.1,
        softness: 2.0,
        depth_bias_scale: None,
        normal_bias_scale: None,
    };
    let (light, _) = sun(split.clone());
    assert!((light["angular_radius"].as_f64().unwrap() - 0.01).abs() < 1e-6);
    let shadows = &light["shadows"];
    assert_eq!(shadows["cascades"], json!(4));
    assert_eq!(shadows["max_distance"], json!(200.0));
    assert!((shadows["transition"].as_f64().unwrap() - 0.1).abs() < 1e-6);
    assert_eq!(shadows["softness"], json!(2.0));
    let fractions = shadows["distribution"]["Fractions"].as_array().unwrap();
    assert_eq!(fractions.len(), 3, "{shadows}");

    let (light, _) = sun(IxSunShadow {
        split_fractions: None,
        distribution_exponent: Some(3.0),
        ..split.clone()
    });
    assert_eq!(light["shadows"]["distribution"], json!({"Exponent": 3.0}));

    let (light, plan) = sun(IxSunShadow {
        split_fractions: Some(vec![0.5, 0.2, 0.1]),
        ..split
    });
    assert_eq!(
        light["shadows"]["distribution"],
        json!(null),
        "the default splits"
    );
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "shadow_splits"),
        "{:?}",
        plan.report.entries
    );
}

/// M21 21.76: a leftover `material` is covered by the node's `ui_material` entry, though that
/// one is filed under the component rather than the property.
#[test]
fn a_leftover_material_is_covered_by_the_ui_material_entry() {
    let mut d = level();
    d.scenes[0].nodes[0].components.push(IxComponent::Unknown {
        source_type: "Control:properties".into(),
        raw: json!({"material": "x"}),
    });
    d.report.push(ReportEntry::new(
        Severity::Approximated,
        ReportCategory::Component,
        SourceRef {
            file: "godot:level".into(),
            object: "root".into(),
            property_path: "components[0]".into(),
        },
        "ui_material",
        "the widget material is reported here",
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let e = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "Unknown:Control:properties")
        .expect("the leftovers are reported");
    assert_eq!(e.severity, Severity::Info, "{e:#?}");
    assert!(
        e.message
            .contains("(material) each have their own report entry"),
        "{}",
        e.message
    );
}

/// Interchange 1.54 (M21 21.78): a light's strengths and falloff, a body's locks and inertia
/// and a turned shape reach the engine's components.
#[test]
fn light_strengths_body_locks_and_turned_shapes_lower() {
    let mut d = level();
    d.scenes[0].nodes[1].components[0] = IxComponent::Light(IxLight {
        kind: IxLightKind::Point { range: 5.0 },
        color: [1.0; 3],
        intensity: IxLightIntensity {
            value: 100.0,
            unit: IxLightUnit::Lumen,
        },
        shadows: false,
        angular_radius: 0.0,
        shadow: None,
        falloff_exponent: Some(4.5),
        angle_attenuation: None,
        indirect_scale: 0.6,
        specular_scale: 0.0,
        volumetric_scale: 30.0,
    });
    let h = std::f64::consts::FRAC_1_SQRT_2;
    d.scenes[0].nodes[1]
        .components
        .push(IxComponent::RigidBody(IxBody {
            kind: IxBodyKind::Dynamic,
            mass: Some(2.0),
            linear_damping: 0.0,
            angular_damping: 0.0,
            gravity_scale: 1.0,
            ccd: false,
            lock_translation: [false, true, false],
            lock_rotation: [true; 3],
            inertia: Some([4.0, 0.0, 4.0]),
        }));
    d.scenes[0].nodes[1]
        .components
        .push(IxComponent::Collider(IxCollider {
            shape: IxShape::Box {
                half_extents: [0.5, 1.0, 0.5],
            },
            offset: [0.0, 0.5, 0.0],
            is_sensor: false,
            material: None,
            rotation: [0.0, 0.0, h, h],
        }));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let s = read_scene(&plan, "imported/level1/scenes/godot-level.scene.ron");
    let lamp = entity_named(&s, "lamp");
    let point = component(lamp, "PointLight");
    assert_eq!(point["falloff_exponent"], json!(4.5), "{point}");
    let scales = &point["scales"];
    assert!(
        (scales["indirect"].as_f64().unwrap() - 0.6).abs() < 1e-6,
        "{scales}"
    );
    assert_eq!(scales["specular"], json!(0.0));
    assert_eq!(scales["volumetric"], json!(16.0), "clamped to 16");
    let body = component(lamp, "RigidBody");
    assert_eq!(body["locks"]["rotation_x"], json!(true), "{body}");
    assert_eq!(body["locks"]["translation_y"], json!(true));
    assert_eq!(body["locks"]["translation_x"], json!(false));
    assert_eq!(body["inertia"], json!([4.0, 0.0, 4.0]));
    let rotation: Vec<f64> =
        serde_json::from_value(component(lamp, "Collider")["rotation"].clone()).unwrap();
    for (got, want) in rotation.iter().zip([0.0, 0.0, h, h]) {
        assert!((got - want).abs() < 1e-6, "{rotation:?}");
    }
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.property_path.contains("volumetric_scale")
                || e.message.contains("volumetric_scale")),
        "the clamp is reported"
    );
}
