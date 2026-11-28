//! `[destruction]` through the Engine API (M8 8.3): a generated slab, fractured by
//! `fracture.generate` with weak bonds, falls in play and breaks on the ground. The edit world's
//! slab is never touched (ADR-0032).

mod rig;

use rig::{ACTOR, Rig};
use serde_json::json;

#[test]
fn a_breakable_breaks_in_play_and_edit_world_is_never_broken() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    rig.ok("sim.step", json!({"ticks": 10}));
    assert!(
        rig.component(&slab, "Fragment", "play").is_some(),
        "in play the slab became one fragment body"
    );
    rig.ok("sim.step", json!({"ticks": 110}));
    assert!(
        rig.component(&slab, "Fragment", "play").is_none(),
        "it hit the ground and split into its two halves"
    );
    // The edit world's slab is as authored: still a Breakable, never a fragment or a body.
    assert!(rig.component(&slab, "Breakable", "edit").is_some());
    assert!(rig.component(&slab, "Fragment", "edit").is_none());
    assert!(rig.component(&slab, "Collider", "edit").is_none());
}

#[test]
fn fields_are_ordinary_components_editable_and_undoable() {
    let mut rig = Rig::new();
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test", "actor": ACTOR}),
    );
    let field = json!({"shape": {"Sphere": {"radius": 2.0}}, "falloff": "Linear",
                       "effect": "Strain", "magnitude": 50.0, "duration": 0.0});
    let id = rig.ok(
        "entity.spawn",
        json!({"components": {"Field": field}, "actor": ACTOR}),
    )["id"]
        .clone();
    rig.ok(
        "component.patch",
        json!({"entity": id, "component": "Field", "patch": {"magnitude": 500.0}, "actor": ACTOR}),
    );
    let magnitude =
        |rig: &mut Rig| rig.component(&id, "Field", "edit").unwrap()["value"]["magnitude"].clone();
    assert_eq!(magnitude(&mut rig), json!(500.0));
    rig.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(
        magnitude(&mut rig),
        json!(50.0),
        "undo restores the authored field"
    );
}

#[test]
fn agents_crumble_and_strain_breakables_in_play() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    // Not yet playing: nothing to break.
    let err = rig
        .call("destruction.crumble", json!({"entity": slab}))
        .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );
    rig.ok("sim.step", json!({"ticks": 2}));
    let out = rig.ok("destruction.crumble", json!({"entity": slab}));
    assert_eq!(out["bonds"], 1, "the two halves share one bond");
    rig.ok("sim.step", json!({"ticks": 1}));
    assert!(
        rig.component(&slab, "Fragment", "play").is_none(),
        "crumbled"
    );
    // apply_strain reaches only bonds within its radius.
    let mut rig = Rig::new();
    let slab = rig.scene();
    rig.ok("sim.step", json!({"ticks": 2}));
    let far = rig.ok(
        "destruction.apply_strain",
        json!({"center": [50.0, 3.0, 0.0], "radius": 1.0, "amount": 1000.0}),
    );
    assert_eq!(far["bonds"], 0);
    let near = rig.ok(
        "destruction.apply_strain",
        json!({"center": [0.0, 3.0, 0.0], "radius": 1.0, "amount": 1000.0}),
    );
    assert_eq!(near["bonds"], 1);
    rig.ok("sim.step", json!({"ticks": 1}));
    assert!(
        rig.component(&slab, "Fragment", "play").is_none(),
        "strained apart"
    );
}

#[test]
fn in_play_breakables_draw_their_baked_pieces() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    let look = json!({"mesh": "builtin:mesh/cube", "material": "builtin:material/default"});
    rig.ok(
        "component.set",
        json!({"entity": slab, "component": "MeshRenderer", "value": look, "actor": ACTOR}),
    );
    rig.ok("sim.step", json!({"ticks": 2}));
    let drawn = rig.component(&slab, "PieceRenderer", "play").unwrap()["value"].clone();
    assert_eq!(drawn["pieces"], 2);
    assert_eq!(drawn["shown"], json!([0, 1]));
    assert!(rig.component(&slab, "MeshRenderer", "play").is_none());
    assert!(
        rig.component(&slab, "MeshRenderer", "edit").is_some(),
        "the edit world keeps its mesh"
    );
    let meshes = drawn["meshes"].as_array().unwrap().clone();
    assert_eq!(meshes.len(), 2, "surface and interior: {drawn}");
    let db = rig.engine.state_mut::<concordia_assets::AssetDb>().unwrap();
    for m in meshes {
        assert_eq!(m["material"], "builtin:material/default");
        let reference = m["mesh"].as_str().unwrap().parse().unwrap();
        let mesh = db.load_mesh(&reference).unwrap();
        assert!(
            mesh.joints.iter().all(|j| j[0] < 2),
            "on the pieces' joints"
        );
    }
}
