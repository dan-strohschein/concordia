//! World queries from a script run (M21 21.27): traces, overlaps and bones reach the services in
//! the world's `QueryServices`; `is_paused` reads `GamePause`; `set_paused` applies at the end of
//! the phase; without services a query is an error the module sees, not a fault.

use std::sync::Arc;

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_core::math::{Quat, Vec3};
use concordia_script::conformance::Rig;
use concordia_script::protocol::QueryServices;
use concordia_script::protocol::asset::{PixelFormat, TextureImage};
use concordia_script::protocol::query::{
    BonePose, BoneService, BoneSpace, OverlapQuery, TextureService, TraceHit, TraceQuery,
    TraceService,
};
use concordia_script::{ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_guest::{Module, ModuleDesc, Phase, QueryFilter, RunCtx, processor};
use concordia_terra::GamePause;

/// The `n`th id of a fixed generator.
fn id(n: usize) -> EntityId {
    let mut ids = DeterministicIdGen::new(1);
    (0..n).map(|_| ids.next_id().unwrap()).last().unwrap()
}

/// Traces a line along -Z, overlaps a sphere, asks for a bone and logs the answers; pauses on
/// tick 1 and resumes on tick 3.
struct Asker;

impl Module for Asker {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "q".into(),
            version: 1,
            processors: vec![processor("q.ask", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let filter = QueryFilter {
            ignore: vec![id(9)],
            ..QueryFilter::default()
        };
        let hit = ctx.line_trace(Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0), &filter);
        let near = ctx.overlap(
            concordia_script_guest::QueryShape::Sphere(1.0),
            Vec3::ZERO,
            Quat::IDENTITY,
            &filter,
        );
        let bone = ctx.bone_transform(id(5), "hand", BoneSpace::World);
        let line = format!(
            "tick {} paused {} hit {:?} near {:?} bone {:?}",
            ctx.tick(),
            ctx.is_paused(),
            hit.map(|h| h.map(|h| h.distance)),
            near.map(|n| n.len()),
            bone.map(|b| b.translation.x),
        );
        ctx.log(&line);
        match ctx.tick() {
            1 => ctx.set_paused(true),
            3 => ctx.set_paused(false),
            _ => {}
        }
        Ok(())
    }
}

/// Answers every trace with one hit 4 m away; an overlap with one entity per layer.
struct FakePhysics;

impl TraceService for FakePhysics {
    fn trace(&self, query: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        assert_eq!(query.filter.ignore, vec![id(9)]);
        assert!(!query.multi);
        Ok(vec![TraceHit {
            entity: id(1),
            position: Vec3::new(0.0, 0.0, -4.0),
            normal: Vec3::Z,
            distance: 4.0,
        }])
    }

    fn overlap(&self, query: &OverlapQuery) -> Result<Vec<EntityId>, String> {
        Ok(vec![id(1); query.filter.layers.count_ones() as usize])
    }
}

struct FakeBones;

impl BoneService for FakeBones {
    fn bone(&self, _: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String> {
        assert_eq!((bone, space), ("hand", BoneSpace::World));
        Ok(BonePose {
            translation: Vec3::new(2.5, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        })
    }
}

fn load() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Asker>()
        .load(&ModuleSource::Linked("q".into()))
        .unwrap()
}

fn messages(rig: &Rig) -> Vec<String> {
    rig.host.logs().into_iter().map(|l| l.message).collect()
}

#[test]
fn a_script_queries_the_world_and_pauses_the_game() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.world.insert_resource(QueryServices {
        traces: Some(Arc::new(FakePhysics)),
        bones: Some(Arc::new(FakeBones)),
        textures: None,
        data: None,
        nav: None,
    });
    rig.step(5);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let logs = messages(&rig);
    assert_eq!(logs.len(), 5, "{logs:#?}");
    assert_eq!(
        logs[0],
        "tick 0 paused false hit Ok(Some(4.0)) near Ok(16) bone Ok(2.5)"
    );
    // Paused at the end of tick 1's phase, resumed at the end of tick 3's.
    let paused: Vec<bool> = logs.iter().map(|l| l.contains("paused true")).collect();
    assert_eq!(paused, [false, false, true, true, false], "{logs:#?}");
    assert_eq!(
        rig.world.resource::<GamePause>().map(|p| p.paused),
        Some(false)
    );
}

#[test]
fn without_services_queries_are_errors_the_module_sees() {
    let mut rig = Rig::with_host(load(), 1, &[], |_| {});
    rig.step(1);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let logs = messages(&rig);
    assert!(
        logs[0].contains("hit Err(\"traces need the physics module"),
        "{logs:?}"
    );
    assert!(logs[0].contains("bone Err("), "{logs:?}");
}

/// Reads an imported 2×1 mask as an image and logs texel (1, 0)'s red (M21 21.29).
struct Reader;

impl Module for Reader {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "r".into(),
            version: 1,
            processors: vec![processor("r.read", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let line = match ctx.texture_image("asset:mask") {
            Ok(image) => format!("red {:?}", image.pixel(1, 0).map(|c| c[0])),
            Err(e) => format!("error {e}"),
        };
        ctx.log(&line);
        Ok(())
    }
}

/// Serves one 2×1 linear RGBA8 texture.
struct FakeTextures;

impl TextureService for FakeTextures {
    fn texture(&self, reference: &str) -> Result<TextureImage, String> {
        assert_eq!(reference, "asset:mask");
        Ok(TextureImage {
            width: 2,
            height: 1,
            format: PixelFormat::Rgba8Linear,
            bytes: vec![0, 0, 0, 255, 51, 0, 0, 255],
        })
    }
}

fn reader() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<Reader>()
        .load(&ModuleSource::Linked("r".into()))
        .unwrap()
}

#[test]
fn a_script_reads_an_imported_texture_as_an_image() {
    let mut rig = Rig::with_host(reader(), 1, &[], |_| {});
    rig.world.insert_resource(QueryServices {
        textures: Some(Arc::new(FakeTextures)),
        ..QueryServices::default()
    });
    rig.step(1);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    assert_eq!(messages(&rig), ["red Ok(0.2)"]);

    let mut bare = Rig::with_host(reader(), 1, &[], |_| {});
    bare.step(1);
    let logs = messages(&bare);
    assert!(logs[0].contains("the assets module"), "{logs:?}");
}

/// Loads an item's data document by the Godot path it was imported from and logs its fields
/// (M21 21.34).
struct DataReader;

#[derive(serde::Deserialize)]
struct Item {
    damage: i64,
    name: String,
}

impl Module for DataReader {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "d".into(),
            version: 1,
            processors: vec![processor("d.read", Phase::PostPhysics).build()],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let line = match ctx.load_data_as::<Item>("res://items/sword.tres") {
            Ok(item) => format!("{} {}", item.name, item.damage),
            Err(e) => format!("error {e}"),
        };
        ctx.log(&line);
        let doc = ctx.load_data("tables/sword.data.ron");
        ctx.log(&format!("type {:?}", doc.map(|d| d.r#type)));
        Ok(())
    }
}

fn data_reader() -> Arc<dyn ScriptModule> {
    TestBackend::new()
        .link::<DataReader>()
        .load(&ModuleSource::Linked("d".into()))
        .unwrap()
}

#[test]
fn a_script_loads_a_data_document_synchronously() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("script_data_queries");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tables")).unwrap();
    let doc = concordia_assets::DataDoc {
        version: concordia_assets::DATA_DOC_VERSION,
        r#type: "ItemData".into(),
        source: Some("godot:res://items/sword.tres".into()),
        fields: [
            ("damage".to_owned(), concordia_assets::DataValue::Int(12)),
            (
                "name".to_owned(),
                concordia_assets::DataValue::Text("Sword".into()),
            ),
        ]
        .into(),
    };
    std::fs::write(
        root.join("tables/sword.data.ron"),
        concordia_assets::write_data_doc(&doc).unwrap(),
    )
    .unwrap();
    let mut rig = Rig::with_host(data_reader(), 1, &[], |_| {});
    rig.world.insert_resource(QueryServices {
        data: Some(Arc::new(concordia_assets::ScriptData::new(&root))),
        ..QueryServices::default()
    });
    rig.step(2);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    assert_eq!(
        messages(&rig),
        [
            "Sword 12",
            "type Ok(\"ItemData\")",
            "Sword 12",
            "type Ok(\"ItemData\")"
        ]
    );

    let mut bare = Rig::with_host(data_reader(), 1, &[], |_| {});
    bare.step(1);
    let logs = messages(&bare);
    assert!(logs[0].contains("the assets module"), "{logs:?}");
}
