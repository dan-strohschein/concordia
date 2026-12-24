use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use proptest::prelude::*;

use super::*;
use crate::{AssetCommand, Column, Command, SignalColumn, Target, Value};

fn ids(n: usize) -> Vec<EntityId> {
    let mut source = DeterministicIdGen::new(5);
    (0..n).map(|_| source.next_id().unwrap()).collect()
}

fn value(name: &str, data: &[u8]) -> Value {
    Value {
        name: name.into(),
        data: data.to_vec(),
    }
}

fn sample_call() -> (String, TickContext, Batch) {
    let ids = ids(3);
    let tick = TickContext {
        tick: 7,
        dt: 1.0 / 60.0,
        time: 0.125,
        seed: u64::MAX - 3,
    };
    let batch = Batch {
        ids: ids.clone(),
        columns: vec![
            Column {
                name: "m.Pos".into(),
                data: (0..24).collect(),
            },
            Column {
                name: "m.Empty".into(),
                data: Vec::new(),
            },
        ],
        signals: vec![SignalColumn {
            name: "m.Ping".into(),
            targets: ids[..2].to_vec(),
            data: vec![1, 2, 3, 4, 5, 6, 7, 8],
        }],
    };
    ("m.move".into(), tick, batch)
}

fn every_command() -> Vec<Command> {
    let id = ids(1)[0];
    vec![
        Command::Spawn(vec![value("m.Pos", &[1, 2]), value("m.Tag", &[])]),
        Command::SpawnTemplate("crate".into()),
        Command::Insert(Target::Pending(1), value("m.Pos", &[9])),
        Command::Remove(Target::Entity(id), "m.Pos".into()),
        Command::Despawn(Target::Entity(id)),
        Command::Signal(Target::Pending(0), value("m.Ping", &[0; 4])),
        Command::SetPaused(true),
        Command::SetPaused(false),
        Command::SetTimeDilation(0.25),
        Command::Save(crate::save::SaveOp::Report(
            crate::report::ReportOp::MakeDir {
                path: "reports/a".into(),
            },
        )),
        Command::Save(crate::save::SaveOp::Report(
            crate::report::ReportOp::Write {
                path: "reports/a/info.txt".into(),
                bytes: b"cpu".to_vec(),
            },
        )),
        Command::Save(crate::save::SaveOp::Report(crate::report::ReportOp::Copy {
            from: "saves/0/s.sav.ron".into(),
            to: "reports/a/s.sav.ron".into(),
        })),
        Command::Save(crate::save::SaveOp::Report(
            crate::report::ReportOp::Capture {
                path: "reports/a/shot.png".into(),
            },
        )),
        Command::ApplySettings(Box::new(crate::save::UserSettings {
            frame_rate_limit: 30.0,
            resolution_scale: 0.5,
            input_mappings: [("jump".to_owned(), vec![serde_json::json!({"Key": "Space"})])].into(),
            ..crate::save::UserSettings::default()
        })),
        Command::OpenLevel {
            scene: "scenes/b.scene.ron".into(),
            options: "?difficulty=hard".into(),
        },
        Command::OpenLevel {
            scene: String::new(),
            options: String::new(),
        },
        Command::StreamLevel {
            scene: "scenes/c.scene.ron".into(),
            load: true,
        },
        Command::StreamLevel {
            scene: "scenes/c.scene.ron".into(),
            load: false,
        },
        Command::Body(crate::BodyOp::Impulse {
            entity: id,
            linear: concordia_core::math::Vec3::new(1.0, -2.5, 0.0),
            angular: concordia_core::math::Vec3::Y,
        }),
        Command::Body(crate::BodyOp::Force {
            entity: id,
            force: concordia_core::math::Vec3::X,
            torque: concordia_core::math::Vec3::ZERO,
        }),
        Command::Body(crate::BodyOp::Ignore {
            entity: id,
            other: ids(2)[1],
            ignore: true,
        }),
        Command::SetParent {
            child: Target::Pending(1),
            parent: Some(Target::Pending(0)),
        },
        Command::SetParent {
            child: Target::Entity(id),
            parent: None,
        },
        Command::DespawnTree(Target::Entity(id)),
        Command::MoveChild {
            child: Target::Pending(1),
            index: -1,
        },
        Command::SetCursorMode(crate::input::CursorMode::ConfinedHidden),
        Command::Patch {
            target: Target::Pending(2),
            component: "Camera".into(),
            patch: r#"{"priority": 3}"#.into(),
        },
        Command::ReserveId {
            spawn: 0,
            id: crate::spawn_id(9, 0),
        },
        Command::SpawnPrefab(Box::new(crate::PrefabSpawn {
            root: Target::Pending(0),
            prefab: "res://enemies/bat.tscn".into(),
            transform: Some(crate::SpawnTransform {
                translation: concordia_core::math::Vec3::new(1.0, 2.0, 3.0),
                rotation: concordia_core::math::Quat::from_rotation_y(0.5),
                scale: concordia_core::math::Vec3::splat(2.0),
            }),
            parent: Some(Target::Entity(id)),
            overrides: vec![crate::PrefabOverride {
                node: "Body/Mesh".into(),
                value: value("Name", b"bat"),
            }],
        })),
        Command::SpawnPrefab(Box::new(crate::PrefabSpawn::new(
            Target::Entity(id),
            "port/prefabs/x.prefab.ron",
        ))),
    ]
    .into_iter()
    .chain(
        asset_commands()
            .into_iter()
            .map(|a| Command::Asset(Box::new(a))),
    )
    .collect()
}

/// One asset command per op (M21 21.9).
fn asset_commands() -> Vec<AssetCommand> {
    use crate::asset::*;
    use concordia_core::transient::{TransientId, TransientKind};
    let id = |kind| TransientId::scripted(kind, 3, 1);
    let mesh = MeshArrays {
        positions: vec![[0.0, 1.5, -2.0]; 3],
        uv0: vec![[0.25, 0.5]; 3],
        colors: vec![[1.0, 0.0, 0.5, 1.0]; 3],
        indices: vec![0, 1, 2],
        ..MeshArrays::default()
    };
    let patch = MeshPatch {
        first_vertex: 1,
        normals: vec![[0.0, 1.0, 0.0]],
        first_index: 2,
        indices: vec![0],
        ..MeshPatch::default()
    };
    let params = vec![
        Param {
            name: "surface.roughness".into(),
            value: ParamValue::Scalar(0.5),
        },
        Param {
            name: "surface.base_color".into(),
            value: ParamValue::Vector(vec![1.0, 0.2, 0.1, 1.0]),
        },
        Param {
            name: "surface.base_color_texture".into(),
            value: ParamValue::Texture("builtin:texture/white".into()),
        },
        Param {
            name: "alpha_mode".into(),
            value: ParamValue::Json("\"Blend\"".into()),
        },
        Param {
            name: "unlit".into(),
            value: ParamValue::Clear,
        },
    ];
    let ops = vec![
        AssetOp::CreateMesh(mesh.clone()),
        AssetOp::ReplaceMesh(
            id(TransientKind::Mesh),
            MeshArrays {
                custom0: vec![[0.5, -1.0, 2.0, 0.25]; 3],
                custom1: vec![[1.5, 0.0, -2.0, 8.0]; 3],
                custom3: vec![[0.0, 0.0, 0.0, -1.0]; 3],
                joints: vec![[0, 1, 300, 2]; 3],
                weights: vec![[0.5, 0.25, 0.25, 0.0]; 3],
                ..mesh
            },
        ),
        AssetOp::PatchMesh(id(TransientKind::Mesh), patch),
        AssetOp::CreateMaterial {
            parent: "builtin:material/default".into(),
            params: params.clone(),
        },
        AssetOp::SetParams(id(TransientKind::Material), params),
        AssetOp::CreateTexture(TextureImage {
            width: 1,
            height: 1,
            format: PixelFormat::Rgba16Float,
            bytes: vec![7; 8],
        }),
        AssetOp::PatchTexture(
            id(TransientKind::Texture),
            TexturePatch {
                x: 1,
                y: 2,
                width: 1,
                height: 1,
                bytes: vec![1, 2, 3, 4],
            },
        ),
        AssetOp::Release(id(TransientKind::Texture)),
        AssetOp::DrawMaterial {
            target: id(TransientKind::Texture),
            material: "transient:material/3".to_owned(),
        },
        AssetOp::StampMaterial {
            target: id(TransientKind::Texture),
            material: "asset:0193c1d4-0000-7000-8000-0000000049a2".to_owned(),
            at: crate::asset::StampRect {
                x: -3,
                y: 7,
                width: 16,
                height: 9,
            },
        },
        AssetOp::CreateEffect("(emitters: [])".into()),
    ];
    ops.into_iter()
        .enumerate()
        .map(|(i, op)| AssetCommand {
            op,
            record: i % 2 == 0,
        })
        .collect()
}

fn sample_replies() -> Vec<Reply> {
    let output = RunOutput {
        writes: vec![Column {
            name: "m.Pos".into(),
            data: vec![3; 12],
        }],
        commands: every_command(),
    };
    vec![
        Reply {
            logs: vec!["one".into(), "twó".into()],
            outcome: Ok(output),
        },
        Reply {
            logs: Vec::new(),
            outcome: Ok(RunOutput::default()),
        },
        Reply {
            logs: vec!["before".into()],
            outcome: Err(GuestError::Panicked("boom".into())),
        },
        Reply {
            logs: Vec::new(),
            outcome: Err(GuestError::Returned("no".into())),
        },
        Reply {
            logs: Vec::new(),
            outcome: Err(GuestError::BadCall("short".into())),
        },
    ]
}

#[test]
fn calls_roundtrip_with_columns_copied_whole() {
    let (processor, tick, batch) = sample_call();
    let bytes = encode_call(&processor, &tick, &batch);
    let call = decode_call(&bytes).unwrap();
    assert_eq!(
        call,
        Call {
            processor,
            tick,
            batch
        }
    );
    let column = &call.batch.columns[0].data;
    let at = bytes
        .windows(column.len())
        .position(|w| w == column.as_slice());
    assert!(at.is_some(), "column bytes appear verbatim in the envelope");
}

#[test]
fn replies_roundtrip_for_every_command_and_error() {
    for reply in sample_replies() {
        assert_eq!(decode_reply(&encode_reply(&reply)).unwrap(), reply);
    }
}

#[test]
fn a_pause_flag_other_than_0_or_1_is_an_error() {
    let reply = Reply {
        logs: Vec::new(),
        outcome: Ok(RunOutput {
            commands: vec![Command::SetPaused(true)],
            ..RunOutput::default()
        }),
    };
    let good = encode_reply(&reply);
    assert_eq!(decode_reply(&good).unwrap(), reply);
    let tag = good.windows(2).rposition(|w| w == [8, 1]).unwrap();
    let mut bad = good.clone();
    bad[tag + 1] = 2;
    let err = decode_reply(&bad).unwrap_err().to_string();
    assert!(err.contains("pause flag 2"), "{err}");
}

#[test]
fn truncated_or_padded_envelopes_are_errors() {
    let (processor, tick, batch) = sample_call();
    let call = encode_call(&processor, &tick, &batch);
    let reply = encode_reply(&sample_replies()[0]);
    for bytes in [&call, &reply] {
        for cut in [0, 1, bytes.len() / 2, bytes.len() - 1] {
            assert!(decode_call(&bytes[..cut]).is_err() && decode_reply(&bytes[..cut]).is_err());
        }
    }
    let mut padded = call.clone();
    padded.push(0);
    assert!(decode_call(&padded).is_err(), "trailing bytes");
}

proptest! {
    #[test]
    fn decoding_never_panics_on_arbitrary_or_mutated_bytes(
        noise in proptest::collection::vec(any::<u8>(), 0..256),
        flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..8),
    ) {
        let _ = decode_call(&noise);
        let _ = decode_reply(&noise);
        let (processor, tick, batch) = sample_call();
        let mut call = encode_call(&processor, &tick, &batch);
        let mut reply = encode_reply(&sample_replies()[0]);
        prop_assert!(decode_call(&call).is_ok() && decode_reply(&reply).is_ok());
        for (at, byte) in flips {
            let i = at % call.len();
            call[i] ^= byte;
            let j = at % reply.len();
            reply[j] ^= byte;
        }
        let _ = decode_call(&call);
        let _ = decode_reply(&reply);
    }
}

/// Instance edits (M21 21.11) cross the native envelope unchanged, and checks refuse bad ones.
#[test]
fn instance_edits_roundtrip_and_check() {
    use crate::asset::{InstanceData, InstanceEdit};
    let entity = DeterministicIdGen::new(4).next_id().unwrap();
    let item = InstanceData {
        translation: [1.0, 2.0, 3.0],
        rotation: [0.0, 0.6, 0.0, 0.8],
        scale: [2.0, 2.0, 2.0],
        color: [0.5, 0.25, 1.0, 1.0],
        custom: [9.0, 8.0, 7.0, 6.0],
    };
    let edits = [
        InstanceEdit::Add(vec![item, InstanceData::default()]),
        InstanceEdit::Set {
            first: 7,
            instances: vec![item],
        },
        InstanceEdit::Remove { first: 1, count: 3 },
        InstanceEdit::Clear,
        InstanceEdit::Visible(Some(12)),
        InstanceEdit::Visible(None),
    ];
    let commands: Vec<Command> = edits
        .iter()
        .map(|edit| {
            Command::Asset(Box::new(AssetCommand {
                op: crate::AssetOp::Instances {
                    entity,
                    edit: edit.clone(),
                },
                record: true,
            }))
        })
        .collect();
    let reply = Reply {
        logs: Vec::new(),
        outcome: Ok(RunOutput {
            writes: Vec::new(),
            commands,
        }),
    };
    assert_eq!(decode_reply(&encode_reply(&reply)).unwrap(), reply);
    assert!(edits.iter().all(|e| e.check().is_ok()));
    let mut nan = item;
    nan.scale[1] = f32::INFINITY;
    assert!(InstanceEdit::Add(vec![nan]).check().is_err());
    let zero = InstanceData {
        rotation: [0.0; 4],
        ..item
    };
    assert!(InstanceEdit::Add(vec![zero]).check().is_err());
    assert!(InstanceEdit::Add(Vec::new()).check().is_err());
    assert!(InstanceEdit::Remove { first: 0, count: 0 }.check().is_err());
    assert_eq!(
        InstanceData::from_flat(&InstanceData::flatten(&[item])),
        Ok(vec![item])
    );
    assert!(InstanceData::from_flat(&[0.0; 17]).is_err());
}
