//! World query, character state, bone and pause map entries (M21 21.27): the entries are mapped
//! onto `queries.*` WIT functions and the physics/anim components, and a script using
//! `intersect_ray`, `is_on_floor` and bone poses translates with those calls mapped.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::{EngineTarget, Maps};

fn fixture() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/queries/runner.gd"),
    )
    .unwrap()
}

#[test]
fn query_entries_are_mapped_onto_the_wit_queries_and_components() {
    let maps = Maps::builtin().unwrap();
    for (key, target) in [
        (
            "PhysicsDirectSpaceState3D.intersect_ray",
            EngineTarget::Wit("queries.trace".into()),
        ),
        (
            "PhysicsDirectSpaceState3D.intersect_shape",
            EngineTarget::Wit("queries.overlap".into()),
        ),
        (
            "PhysicsDirectSpaceState3D.cast_motion",
            EngineTarget::Wit("queries.trace".into()),
        ),
        (
            "PhysicsRayQueryParameters3D.create",
            EngineTarget::Wit("trace-query.start".into()),
        ),
        (
            "PhysicsRayQueryParameters3D.exclude",
            EngineTarget::Wit("query-filter.ignore".into()),
        ),
        (
            "RayCast3D.is_colliding",
            EngineTarget::Wit("queries.trace".into()),
        ),
        (
            "ShapeCast3D.is_colliding",
            EngineTarget::Wit("queries.trace".into()),
        ),
        (
            "Area3D.get_overlapping_bodies",
            EngineTarget::Wit("queries.overlap".into()),
        ),
        (
            "CharacterBody3D.is_on_floor",
            EngineTarget::Component("CharacterState.on_floor".into()),
        ),
        (
            "CharacterBody3D.get_floor_normal",
            EngineTarget::Component("CharacterState.floor_normal".into()),
        ),
        (
            "CharacterBody3D.is_on_wall",
            EngineTarget::Component("CharacterState.on_wall".into()),
        ),
        (
            "CharacterBody3D.is_on_ceiling",
            EngineTarget::Component("CharacterState.on_ceiling".into()),
        ),
        (
            "Skeleton3D.get_bone_global_pose",
            EngineTarget::Wit("queries.bone-transform".into()),
        ),
        (
            "BoneAttachment3D.bone_name",
            EngineTarget::Component("BoneAttachment.bone".into()),
        ),
        (
            "SceneTree.paused",
            EngineTarget::Wit("queries.set-paused".into()),
        ),
        (
            "Node.process_mode",
            EngineTarget::Component("PauseMode.mode".into()),
        ),
    ] {
        let (class, member) = key.rsplit_once('.').unwrap();
        let e = maps
            .api
            .resolve_member(class, member)
            .unwrap_or_else(|| panic!("no entry for {key}"));
        assert_eq!(e.godot, key);
        assert_eq!(e.status, ApiStatus::Mapped, "{key}");
        assert!(e.engine.contains(&target), "{key}: {:?}", e.engine);
    }
}

#[test]
fn a_script_using_traces_floor_and_bones_translates_as_mapped() {
    let maps = Maps::builtin().unwrap();
    let s = structure(&fixture(), &maps.api).unwrap_or_else(|e| panic!("{e}"));
    for key in [
        "CharacterBody3D.is_on_floor",
        "CharacterBody3D.is_on_wall",
        "CharacterBody3D.get_wall_normal",
        "CharacterBody3D.move_and_slide",
        "PhysicsRayQueryParameters3D.create",
        "PhysicsDirectSpaceState3D.intersect_ray",
        "Skeleton3D.get_bone_global_pose",
        "RayCast3D.force_raycast_update",
        "RayCast3D.is_colliding",
    ] {
        let call = s
            .api_calls
            .iter()
            .find(|c| c.godot == key)
            .unwrap_or_else(|| panic!("no call to {key}: {:#?}", s.api_calls));
        assert_eq!(call.status, ApiStatus::Mapped, "{key}");
    }
    let skeleton = s
        .api_calls
        .iter()
        .find(|c| c.godot == "Skeleton3D.find_bone")
        .expect("find_bone");
    assert_eq!(
        skeleton.status,
        ApiStatus::Partial,
        "bone queries take names"
    );
}
