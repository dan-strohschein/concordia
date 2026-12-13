//! Transient assets (M21 21.8, ADR-0440): validation, id spaces, release and the leak report,
//! range-update history, material instances, replay determinism, and the registry's speed.

use std::collections::BTreeMap;
use std::time::Instant;

use concordia_assets::transient::{
    MeshChanges, TransientAsset, TransientTarget, TransientUpdate, report_leaks,
};
use concordia_assets::{
    AssetRef, AssetSource, Builtin, MaterialInstance, MeshData, MeshRange, TextureData,
    TextureFormat, TextureRegion, TransientAssets, TransientError, TransientOp, TransientSession,
};
use concordia_command::{Actor, PlayLog, PlayStamp};
use concordia_core::transient::{TransientId, TransientKind};
use serde_json::json;

fn actor() -> Actor {
    "agent:test".parse().unwrap()
}

fn stamp(tick: u64) -> PlayStamp {
    PlayStamp {
        seq: 0,
        tick,
        actor: actor(),
    }
}

/// A quad of `n`×`n` vertices on the XY plane.
fn grid(n: u32) -> MeshData {
    let mut positions = Vec::new();
    for y in 0..n {
        for x in 0..n {
            positions.push([x as f32, y as f32, 0.0]);
        }
    }
    let mut indices = Vec::new();
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let i = y * n + x;
            indices.extend([i, i + 1, i + n, i + 1, i + n + 1, i + n]);
        }
    }
    let count = positions.len();
    MeshData {
        aabb: MeshData::compute_aabb(&positions),
        positions,
        normals: vec![[0.0, 0.0, 1.0]; count],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; count],
        uv0: vec![[0.0; 2]; count],
        indices,
        ..MeshData::default()
    }
}

fn rgba(width: u32, height: u32, texel: [u8; 4]) -> TextureData {
    TextureData {
        width,
        height,
        format: TextureFormat::Rgba8Srgb,
        mips: vec![texel.repeat((width * height) as usize)],
    }
}

fn red_instance() -> MaterialInstance {
    MaterialInstance {
        parent: "builtin:material/default".parse().unwrap(),
        parameters: BTreeMap::from([
            ("surface.base_color".to_owned(), json!([1.0, 0.0, 0.0, 1.0])),
            ("unlit".to_owned(), json!(true)),
        ]),
    }
}

fn field(e: TransientError) -> String {
    match e {
        TransientError::Mesh { field, .. }
        | TransientError::Texture { field, .. }
        | TransientError::Material { field, .. } => field,
        other => panic!("expected a field error, got {other}"),
    }
}

#[test]
fn invalid_meshes_are_refused_with_the_field() {
    let mut assets = TransientAssets::default();
    let mut nan = grid(2);
    nan.positions[3][1] = f32::NAN;
    assert_eq!(
        field(assets.create_mesh(nan, &stamp(0)).unwrap_err()),
        "positions[3]"
    );
    let mut out_of_range = grid(2);
    out_of_range.indices[0] = 99;
    assert_eq!(
        field(assets.create_mesh(out_of_range, &stamp(0)).unwrap_err()),
        "streams"
    );
    let mut short = grid(2);
    short.normals.pop();
    assert_eq!(
        field(assets.create_mesh(short, &stamp(0)).unwrap_err()),
        "streams"
    );
    assert!(assets.is_empty(), "nothing refused is kept");

    let id = assets.create_mesh(grid(3), &stamp(0)).unwrap();
    let refusals = [
        (
            MeshRange {
                first_vertex: 8,
                positions: vec![[0.0; 3]; 2],
                ..MeshRange::default()
            },
            "first_vertex",
        ),
        (
            MeshRange {
                positions: vec![[0.0; 3]; 2],
                normals: vec![[0.0; 3]; 3],
                ..MeshRange::default()
            },
            "normals",
        ),
        (
            MeshRange {
                uv1: vec![[0.0; 2]],
                ..MeshRange::default()
            },
            "uv1",
        ),
        (
            MeshRange {
                positions: vec![[f32::INFINITY, 0.0, 0.0]],
                first_vertex: 4,
                ..MeshRange::default()
            },
            "positions[4]",
        ),
        (
            MeshRange {
                indices: vec![9],
                ..MeshRange::default()
            },
            "indices[0]",
        ),
        (
            MeshRange {
                first_index: 23,
                indices: vec![0, 1],
                ..MeshRange::default()
            },
            "first_index",
        ),
        (MeshRange::default(), "range"),
    ];
    let before = assets.content_hash();
    for (range, expected) in refusals {
        assert_eq!(
            field(assets.update_mesh(id, &range).unwrap_err()),
            expected,
            "{range:?}"
        );
    }
    assert_eq!(
        assets.content_hash(),
        before,
        "a refused update changes nothing"
    );
}

#[test]
fn invalid_textures_are_refused_with_the_field() {
    let mut assets = TransientAssets::default();
    let cases = [
        (rgba(0, 4, [0; 4]), "width"),
        (rgba(4, 20_000, [0; 4]), "height"),
        (
            TextureData {
                mips: vec![vec![0; 63]],
                ..rgba(4, 4, [0; 4])
            },
            "mips[0]",
        ),
        (
            TextureData {
                mips: vec![vec![0; 64]; 4],
                ..rgba(4, 4, [0; 4])
            },
            "mips",
        ),
        (
            TextureData {
                format: TextureFormat::Rgba16Float,
                mips: vec![half::f16::NAN.to_le_bytes().repeat(4)],
                ..rgba(1, 1, [0; 4])
            },
            "mips[0]",
        ),
    ];
    for (texture, expected) in cases {
        assert_eq!(
            field(assets.create_texture(texture, &stamp(0)).unwrap_err()),
            expected
        );
    }
    let r8 = TextureData {
        format: TextureFormat::R8,
        mips: vec![vec![7; 16]],
        ..rgba(4, 4, [0; 4])
    };
    let half = TextureData {
        format: TextureFormat::Rgba16Float,
        mips: vec![half::f16::ONE.to_le_bytes().repeat(16)],
        ..rgba(2, 2, [0; 4])
    };
    for texture in [r8, half, rgba(4, 4, [9; 4])] {
        assets.create_texture(texture, &stamp(0)).unwrap();
    }
    let id = assets
        .create_texture(rgba(4, 4, [0; 4]), &stamp(0))
        .unwrap();
    let region = |x, y, w, h, n| TextureRegion {
        x,
        y,
        width: w,
        height: h,
        bytes: vec![1; n],
    };
    for bad in [
        region(3, 0, 2, 1, 8),
        region(0, 0, 0, 1, 0),
        region(0, 0, 2, 2, 15),
    ] {
        assert_eq!(
            field(assets.update_texture(id, &bad).unwrap_err()),
            match bad.bytes.len() {
                15 => "bytes",
                _ => "region",
            }
        );
    }
    let mipped = TextureData {
        mips: vec![vec![0; 64], vec![0; 16]],
        ..rgba(4, 4, [0; 4])
    };
    let mipped = assets.create_texture(mipped, &stamp(0)).unwrap();
    assert_eq!(
        field(
            assets
                .update_texture(mipped, &region(0, 0, 1, 1, 4))
                .unwrap_err()
        ),
        "region"
    );
}

#[test]
fn a_region_update_writes_only_its_texels() {
    let mut assets = TransientAssets::default();
    let id = assets
        .create_texture(rgba(4, 4, [0; 4]), &stamp(0))
        .unwrap();
    let region = TextureRegion {
        x: 1,
        y: 2,
        width: 2,
        height: 1,
        bytes: [255u8; 4].repeat(2),
    };
    assets.update_texture(id, &region).unwrap();
    let texels = &assets.texture_of(id).unwrap().mips[0];
    let lit: Vec<usize> = (0..16).filter(|i| texels[i * 4] == 255).collect();
    assert_eq!(lit, [9, 10]);
}

#[test]
fn id_spaces_never_mix() {
    let mesh: AssetRef = "transient:mesh/1".parse().unwrap();
    assert_eq!(
        mesh.transient().map(TransientId::kind),
        Some(TransientKind::Mesh)
    );
    assert_eq!(
        mesh.id(),
        None,
        "a transient reference names no imported asset"
    );
    assert!("transient:mesh/0".parse::<AssetRef>().is_err());
    let imported: AssetRef = "asset:0193a1c2-7e40-7000-8000-00006d656d6f"
        .parse()
        .unwrap();
    assert_eq!(imported.transient(), None);

    let mut assets = TransientAssets::default();
    let texture = assets
        .create_texture(rgba(1, 1, [0; 4]), &stamp(0))
        .unwrap();
    assert_eq!(texture.to_string(), "transient:texture/1");
    let as_mesh = TransientId::new(TransientKind::Mesh, texture.serial());
    assert_eq!(
        assets.mesh_of(as_mesh).unwrap_err(),
        TransientError::Unknown(as_mesh)
    );
    assert!(matches!(
        assets.update_mesh(texture, &MeshRange::default()),
        Err(TransientError::WrongKind { .. })
    ));
    // The registry serves only transient references; the built-ins and the database none.
    assert!(AssetSource::mesh(&mut assets, &"builtin:mesh/cube".parse().unwrap()).is_err());
    assert!(AssetSource::texture(&mut Builtin, &texture.into()).is_err());
    let dir = tempfile::tempdir().unwrap();
    let ids = Box::new(concordia_core::id::SystemIdGen);
    let mut db = concordia_assets::AssetDb::new(dir.path(), ids).unwrap();
    assert!(AssetSource::texture(&mut db, &texture.into()).is_err());
    // In front of another source, each reference goes to its own space.
    let mut rest = Builtin;
    let mut both = assets.over(&mut rest);
    assert!(both.texture(&texture.into()).is_ok());
    assert!(both.mesh(&"builtin:mesh/cube".parse().unwrap()).is_ok());
}

#[test]
fn release_frees_and_the_leak_report_names_what_is_left() {
    let mut assets = TransientAssets::default();
    let kept = assets.create_mesh(grid(2), &stamp(5)).unwrap();
    let freed = assets
        .create_texture(rgba(2, 2, [0; 4]), &stamp(6))
        .unwrap();
    assets.release(freed).unwrap();
    assert_eq!(assets.release(freed), Err(TransientError::Unknown(freed)));
    assert!(!assets.contains(freed));
    let leaks = report_leaks(&assets);
    assert_eq!(leaks.len(), 1);
    assert_eq!(leaks[0].reference, concordia_assets::TransientRef(kept));
    assert_eq!(leaks[0].created_by, actor());
    assert_eq!(leaks[0].created_tick, 5);
    assert_eq!(leaks[0].bytes, 4 * (12 + 12 + 16 + 8) + 6 * 4);
}

#[test]
fn range_history_says_what_a_reader_must_resend() {
    let mut assets = TransientAssets::default();
    let id = assets.create_mesh(grid(4), &stamp(0)).unwrap();
    let sent = assets.generation(id).unwrap();
    let move_to = |first: u32, n: usize| MeshRange {
        first_vertex: first,
        positions: vec![[0.5; 3]; n],
        ..MeshRange::default()
    };
    assets.update_mesh(id, &move_to(2, 3)).unwrap();
    assets
        .update_mesh(
            id,
            &MeshRange {
                first_index: 6,
                indices: vec![0, 1, 2],
                ..MeshRange::default()
            },
        )
        .unwrap();
    assets.update_mesh(id, &move_to(10, 2)).unwrap();
    assert_eq!(
        assets.mesh_changes_since(id, sent),
        Some(MeshChanges {
            vertices: 2..12,
            indices: 6..9
        })
    );
    assert_eq!(
        assets.mesh_of(id).unwrap().aabb,
        ([0.0, 0.0, 0.0], [3.0, 3.0, 0.5])
    );
    let latest = assets.generation(id).unwrap();
    assert_eq!(
        assets.mesh_changes_since(id, latest),
        Some(MeshChanges::default())
    );
    assets.replace_mesh(id, grid(4)).unwrap();
    assert_eq!(
        assets.mesh_changes_since(id, latest),
        None,
        "a whole update is re-sent whole"
    );
    let replaced = assets.generation(id).unwrap();
    for _ in 0..100 {
        assets.update_mesh(id, &move_to(0, 1)).unwrap();
    }
    assert_eq!(
        assets.mesh_changes_since(id, replaced),
        None,
        "beyond the remembered history"
    );
    let recent = assets.generation(id).unwrap() - 10;
    assert_eq!(
        assets.mesh_changes_since(id, recent),
        Some(MeshChanges {
            vertices: 0..1,
            indices: 0..0
        })
    );
}

#[test]
fn material_instances_override_their_parent() {
    let mut assets = TransientAssets::default();
    let texture = assets
        .create_texture(rgba(1, 1, [0; 4]), &stamp(0))
        .unwrap();
    let mut instance = red_instance();
    instance.parameters.insert(
        "surface.base_color_texture".into(),
        json!(texture.to_string()),
    );
    let id = assets
        .create_material(instance, &mut Builtin, &stamp(0))
        .unwrap();
    let material = assets.material_of(id).unwrap();
    assert!(material.unlit);
    let slab = match &material.nodes["surface"] {
        concordia_assets::MaterialNode::Slab(s) => s.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(slab.base_color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(slab.base_color_texture, Some(texture.into()));

    let changes = BTreeMap::from([("unlit".to_owned(), serde_json::Value::Null)]);
    assets.update_material(id, &changes, &mut Builtin).unwrap();
    assert!(
        !assets.material_of(id).unwrap().unlit,
        "null drops the override"
    );
    assert_eq!(assets.instance_of(id).unwrap().parameters.len(), 2);

    // A transient parent is read from the registry.
    let child = MaterialInstance {
        parent: id.into(),
        parameters: BTreeMap::new(),
    };
    assert!(
        assets
            .create_material(child, &mut Builtin, &stamp(0))
            .is_ok()
    );

    let bad = |name: &str, value| MaterialInstance {
        parameters: BTreeMap::from([(name.to_owned(), value)]),
        ..red_instance()
    };
    for (name, value) in [
        ("coat.base_color", json!([1.0, 1.0, 1.0, 1.0])),
        ("surface.shine", json!(1.0)),
        ("nodes", json!({})),
        ("surface.roughness", json!(7.0)),
        ("surface.base_color", json!("red")),
        ("surface.base_color_texture", json!("transient:texture/99")),
    ] {
        let refused = assets.create_material(bad(name, value), &mut Builtin, &stamp(0));
        assert!(
            matches!(refused, Err(TransientError::Material { .. })),
            "{name}: {refused:?}"
        );
    }
    let orphan = MaterialInstance {
        parent: "builtin:material/nope".parse().unwrap(),
        ..red_instance()
    };
    assert_eq!(
        field(
            assets
                .create_material(orphan, &mut Builtin, &stamp(0))
                .unwrap_err()
        ),
        "parent"
    );
}

/// M21 21.37: every texture slot of the slab takes a texture parameter, as Unreal's
/// `SetTextureParameterValue` does on a Dynamic Material Instance: normal, metallic-roughness,
/// occlusion and emission, set at creation or changed later.
#[test]
fn material_instances_take_every_texture_slot() {
    let mut assets = TransientAssets::default();
    let textures: Vec<_> = (0..4)
        .map(|_| {
            assets
                .create_texture(rgba(1, 1, [0; 4]), &stamp(0))
                .unwrap()
        })
        .collect();
    let slots = [
        "surface.normal_texture",
        "surface.metallic_roughness_texture",
        "surface.occlusion_texture",
        "surface.emissive_texture",
    ];
    let mut instance = red_instance();
    for (slot, texture) in slots.iter().zip(&textures).take(2) {
        instance
            .parameters
            .insert((*slot).into(), json!(texture.to_string()));
    }
    let id = assets
        .create_material(instance, &mut Builtin, &stamp(0))
        .unwrap();
    let later: BTreeMap<String, serde_json::Value> = slots[2..]
        .iter()
        .zip(&textures[2..])
        .map(|(slot, t)| ((*slot).to_owned(), json!(t.to_string())))
        .chain([("surface.normal_scale".to_owned(), json!(0.5))])
        .collect();
    assets.update_material(id, &later, &mut Builtin).unwrap();
    let slab = match &assets.material_of(id).unwrap().nodes["surface"] {
        concordia_assets::MaterialNode::Slab(s) => s.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(slab.normal_texture, Some(textures[0].into()));
    assert_eq!(slab.metallic_roughness_texture, Some(textures[1].into()));
    assert_eq!(slab.occlusion_texture, Some(textures[2].into()));
    assert_eq!(slab.emissive_texture, Some(textures[3].into()));
    assert_eq!(slab.normal_scale, 0.5);
}

/// The commands a play session might apply, mixing kinds, updates, a release and a refusal.
fn session_ops() -> Vec<TransientOp> {
    let id = |kind, n| TransientId::new(kind, std::num::NonZeroU64::new(n).unwrap());
    vec![
        TransientOp::Create(TransientAsset::Texture(rgba(2, 2, [10, 20, 30, 255]))),
        TransientOp::Create(TransientAsset::Mesh(grid(3))),
        TransientOp::Create(TransientAsset::Material(red_instance())),
        TransientOp::Update {
            id: id(TransientKind::Mesh, 2),
            update: TransientUpdate::MeshRange(MeshRange {
                first_vertex: 1,
                positions: vec![[2.0, 2.0, 2.0]],
                ..MeshRange::default()
            }),
        },
        TransientOp::Release {
            id: id(TransientKind::Texture, 1),
        },
        TransientOp::Release {
            id: id(TransientKind::Texture, 1),
        },
        TransientOp::Create(TransientAsset::Mesh(grid(2))),
    ]
}

#[test]
fn recorded_commands_replay_to_the_same_assets_and_ids() {
    let mut session = TransientSession::default();
    let mut made = Vec::new();
    for (tick, op) in session_ops().into_iter().enumerate() {
        made.push(
            session
                .apply(op, &actor(), tick as u64, &mut Builtin)
                .map(|id| id.to_string()),
        );
    }
    assert!(made[5].is_err(), "the second release is refused");
    assert_eq!(
        made[6].as_deref(),
        Ok("transient:mesh/4"),
        "serials follow command order"
    );
    assert_eq!(session.log.entries().len(), 6, "refusals aren't recorded");

    // The record is plain data: through JSON and back, it replays to the same registry.
    let text = serde_json::to_string(session.log.entries()).unwrap();
    let entries: Vec<concordia_command::PlayEntry<TransientOp>> =
        serde_json::from_str(&text).unwrap();
    let mut again = TransientAssets::default();
    let mut target = TransientTarget {
        assets: &mut again,
        parents: &mut Builtin,
    };
    PlayLog::replay(&entries, &mut target).unwrap();
    assert_eq!(again.content_hash(), session.assets.content_hash());
    assert_eq!(
        again.list(),
        session.assets.list(),
        "same ids, generations, actors and ticks"
    );
}

/// Performance (M21 21.8): making 1,000 small meshes, and updating 10,000 vertices of one mesh
/// per frame, through the play session's command path. Budgets are generous for debug builds.
#[test]
fn perf_smoke_transient_meshes() {
    let mut session = TransientSession::default();
    session.log.set_recording(false);
    let small = grid(5);
    let start = Instant::now();
    for _ in 0..1000 {
        session
            .apply(
                TransientOp::Create(TransientAsset::Mesh(small.clone())),
                &actor(),
                0,
                &mut Builtin,
            )
            .unwrap();
    }
    let create = start.elapsed();

    let big = session
        .apply(
            TransientOp::Create(TransientAsset::Mesh(grid(100))),
            &actor(),
            0,
            &mut Builtin,
        )
        .unwrap();
    let frames = 60u32;
    let start = Instant::now();
    for frame in 0..frames {
        let z = frame as f32 * 0.01;
        let range = MeshRange {
            positions: (0..10_000)
                .map(|i| [(i % 100) as f32, (i / 100) as f32, z])
                .collect(),
            normals: vec![[0.0, 0.0, 1.0]; 10_000],
            ..MeshRange::default()
        };
        let op = TransientOp::Update {
            id: big,
            update: TransientUpdate::MeshRange(range),
        };
        session
            .apply(op, &actor(), u64::from(frame), &mut Builtin)
            .unwrap();
    }
    let per_frame = start.elapsed() / frames;
    eprintln!(
        "transient perf: 1,000 meshes (25 vertices) made in {create:?}; 10,000 vertices updated in {per_frame:?} per frame"
    );
    let (create_ms, frame_us) = if cfg!(debug_assertions) {
        (3_000, 60_000)
    } else {
        (100, 3_000)
    };
    assert!(
        create.as_millis() < create_ms,
        "1,000 meshes took {create:?}"
    );
    assert!(
        per_frame.as_micros() < frame_us,
        "10k-vertex update took {per_frame:?}"
    );
}

#[test]
fn saving_refuses_a_transient_reference_and_names_it() {
    use concordia_core::id::{DeterministicIdGen, IdSource};
    use concordia_scene::{SceneError, SceneMeta, snapshot_world, write_scene};
    let mut ids = DeterministicIdGen::new(7);
    let mut world = concordia_terra::World::new();
    let id = world.spawn(&mut ids).unwrap();
    let renderer = concordia_assets::MeshRenderer {
        mesh: "builtin:mesh/cube".parse().unwrap(),
        material: "transient:material/2".parse().unwrap(),
        ..concordia_assets::MeshRenderer::default()
    };
    world.insert(id, renderer).unwrap();
    let meta = SceneMeta {
        id: ids.next_id().unwrap(),
        name: "S".into(),
    };
    let err = write_scene(&snapshot_world(&meta, &world).unwrap()).unwrap_err();
    assert_eq!(
        err,
        SceneError::TransientReference {
            document: format!("MeshRenderer on {id}"),
            pointer: "/material".into(),
            reference: "transient:material/2".into(),
        }
    );
    assert!(err.to_string().contains("never saved"), "{err}");

    // Documents (a material file) refuse them too.
    let mut material = concordia_assets::Material::from_slab(concordia_assets::Slab::default());
    if let Some(concordia_assets::MaterialNode::Slab(slab)) = material.nodes.get_mut("surface") {
        slab.base_color_texture = Some("transient:texture/1".parse().unwrap());
    }
    let refused = concordia_assets::write_material(&material).unwrap_err();
    assert!(
        refused.to_string().contains("transient:texture/1"),
        "{refused}"
    );
}
