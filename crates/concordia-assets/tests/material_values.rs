//! M21 21.49: gameplay scripts read a material's parameter values back (Unreal's
//! `UMaterialInstance::GetScalarParameterValue`, `GetVectorParameterValue`,
//! `GetTextureParameterValue`; Godot's `get_shader_parameter`, `albedo_color`,
//! `albedo_texture`). A material answers with its named parameters (a graph's `param.*` nodes)
//! and every node's numbers, colours and texture slots as `<node>.<field>`; the play world's
//! material service reads imported and built-in materials, and transient instances as the last
//! applied asset commands left them.

mod common;

use std::path::Path;

use common::Project;
use concordia_api::EngineModule;
use concordia_assets::{AssetDb, AssetsModule, NO_MESH, is_no_mesh, read_material};
use concordia_core::transient::{TransientId, TransientKind};
use concordia_script_protocol::asset::{AssetCommand, AssetOp, Param, ParamValue};
use concordia_script_protocol::{AssetQueue, HostWorld, QueryServices, QueuedAsset, WorldQuery};
use concordia_terra::World;

const GLOW: &str = r#"(
    nodes: { "surface": Slab((base_color: (0.5, 0.25, 1.0, 1.0), roughness: 0.75)) },
    root: "surface",
    shader: (
        nodes: {
            "glow": (op: "param.color"),
            "speed": (op: "param.float", inputs: { "value": Value(Float(1.5)) }),
            "tiles": (op: "param.texture"),
        },
        drives: { "surface.emissive": Link("glow", "rgb") },
    ),
)"#;

#[test]
fn a_material_reads_back_its_named_parameters_and_node_fields() {
    let values = read_material(GLOW).unwrap().values();
    assert_eq!(values.scalar("speed"), Some(1.5), "a param.float node");
    assert_eq!(
        values.vector("glow"),
        Some([1.0; 4]),
        "a param.color default"
    );
    assert_eq!(values.texture("tiles"), Some(""), "an unset texture param");
    assert_eq!(
        values.vector("surface.base_color"),
        Some([0.5, 0.25, 1.0, 1.0])
    );
    assert_eq!(values.scalar("surface.roughness"), Some(0.75));
    assert_eq!(values.texture("surface.base_color_texture"), Some(""));
    assert_eq!(
        values.vector("surface.emissive").map(|v| v[3]),
        Some(1.0),
        "a float3 reads with alpha 1"
    );
    let names: Vec<&str> = values.names().collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "sorted by name");
}

fn queued(created: Option<TransientId>, op: AssetOp) -> QueuedAsset {
    QueuedAsset {
        actor: "script:t".into(),
        tick: 0,
        created,
        command: AssetCommand { op, record: true },
    }
}

fn host(world: &World) -> HostWorld {
    HostWorld {
        services: world.resource::<QueryServices>().cloned().unwrap(),
        ..HostWorld::default()
    }
}

fn apply(world: &mut World, db: &mut AssetDb, queue: Vec<QueuedAsset>) {
    world.insert_resource(AssetQueue(queue));
    let refused = concordia_assets::transient::apply_script_assets(world, db);
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn scripts_read_imported_built_in_and_transient_materials_as_last_applied() {
    let mut p = Project::new();
    std::fs::create_dir_all(p.path("m")).unwrap();
    std::fs::write(p.path("m/glow.material.ron"), GLOW).unwrap();
    let glow = format!(
        "asset:{}",
        p.db.import(Path::new("m/glow.material.ron")).unwrap().id
    );
    let module = AssetsModule::new(p.dir.path());
    let mut world = World::new();
    module.start_play(&mut world).unwrap();

    let imported = host(&world)
        .material_values(&glow.parse().unwrap())
        .unwrap();
    assert_eq!(imported.scalar("speed"), Some(1.5));
    let builtin = host(&world)
        .material_values(&"builtin:material/default".parse().unwrap())
        .unwrap();
    assert_eq!(builtin.vector("surface.base_color"), Some([1.0; 4]));

    let red = TransientId::scripted(TransientKind::Material, 7, 0);
    let instance = red.into();
    assert!(
        host(&world).material_values(&instance).is_err(),
        "not made until its command applies"
    );
    apply(
        &mut world,
        &mut p.db,
        vec![queued(
            Some(red),
            AssetOp::CreateMaterial {
                parent: glow.clone(),
                params: vec![
                    Param::vector("surface.base_color", &[1.0, 0.0, 0.0, 1.0]),
                    Param::scalar("speed", 4.0),
                    Param::texture("tiles", "builtin:texture/white"),
                ],
            },
        )],
    );
    let made = host(&world).material_values(&instance).unwrap();
    assert_eq!(
        made.vector("surface.base_color"),
        Some([1.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(made.scalar("speed"), Some(4.0));
    assert_eq!(made.texture("tiles"), Some("builtin:texture/white"));

    apply(
        &mut world,
        &mut p.db,
        vec![queued(
            None,
            AssetOp::SetParams(red, vec![Param::new("speed", ParamValue::Scalar(9.0))]),
        )],
    );
    let changed = host(&world).material_values(&instance).unwrap();
    assert_eq!(changed.scalar("speed"), Some(9.0), "the next apply is seen");
    assert_eq!(
        changed.vector("surface.base_color"),
        Some([1.0, 0.0, 0.0, 1.0])
    );

    apply(
        &mut world,
        &mut p.db,
        vec![queued(None, AssetOp::Release(red))],
    );
    let gone = host(&world).material_values(&instance).unwrap_err();
    assert!(gone.contains("not a live"), "{gone}");
}

#[test]
fn the_empty_mesh_is_a_built_in_nothing_draws() {
    let none = NO_MESH.parse().unwrap();
    assert!(is_no_mesh(&none));
    assert!(!is_no_mesh(&"builtin:mesh/cube".parse().unwrap()));
    let Some(concordia_assets::BuiltinAsset::Mesh(mesh)) = concordia_assets::Builtin::of(&none)
    else {
        panic!("a built-in mesh")
    };
    assert!(mesh.positions.is_empty() && mesh.indices.is_empty());
}
