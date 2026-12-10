use concordia_core::id::{DeterministicIdGen, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::ColumnWriter;
use concordia_script_protocol::{Column, Command, SignalColumn};
use serde::{Deserialize, Serialize};

use super::*;

/// A test position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "sdk.Pos")]
struct Pos {
    /// X.
    x: f32,
    /// Name.
    tag: String,
}

fn ids(n: usize) -> Vec<EntityId> {
    let mut ids_gen = DeterministicIdGen::new(3);
    (0..n).map(|_| ids_gen.next_id().unwrap()).collect()
}

fn column(values: &[Pos]) -> Vec<u8> {
    let mut w = ColumnWriter::new(Pos::type_info(), values.len()).unwrap();
    for (row, v) in values.iter().enumerate() {
        w.write(row, v).unwrap();
    }
    w.finish().unwrap().into_bytes()
}

fn pos(x: f32) -> Pos {
    Pos {
        x,
        tag: format!("p{x}"),
    }
}

fn batch(values: &[Pos]) -> Batch {
    Batch {
        ids: ids(values.len()),
        columns: vec![Column {
            name: "sdk.Pos".into(),
            data: column(values),
        }],
        signals: Vec::new(),
    }
}

#[test]
fn reads_and_writes_whole_columns_on_the_wire() {
    let values = [pos(1.0), pos(2.0)];
    let batch = batch(&values);
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let read: Vec<Pos> = ctx.read().unwrap();
    assert_eq!(read, values);
    let moved: Vec<Pos> = read.iter().map(|p| pos(p.x + 1.0)).collect();
    ctx.write(&moved).unwrap();
    let out = ctx.finish();
    assert_eq!(out.writes.len(), 1);
    assert_eq!(out.writes[0].name, "sdk.Pos");
    assert_eq!(out.writes[0].data, column(&moved));
}

#[test]
fn writing_the_wrong_row_count_or_an_undelivered_column_is_an_error() {
    let batch = batch(&[pos(1.0)]);
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    assert!(
        ctx.write(&[pos(1.0), pos(2.0)])
            .unwrap_err()
            .contains("rows")
    );
    let empty = Batch::default();
    let ctx = RunCtx::new(TickContext::default(), &empty, &mut sink);
    assert!(ctx.read::<Pos>().unwrap_err().contains("sdk.Pos"));
}

#[test]
fn commands_number_spawns_in_recording_order() {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let a = ctx.spawn(vec![value(&pos(0.0)).unwrap()]);
    let b = ctx.spawn_template("t");
    ctx.insert(b, &pos(5.0)).unwrap();
    ctx.remove::<Pos>(a);
    ctx.despawn(a);
    assert_eq!((a, b), (Target::Pending(0), Target::Pending(1)));
    let out = ctx.finish();
    let expected = vec![
        Command::Spawn(vec![value(&pos(0.0)).unwrap()]),
        Command::SpawnTemplate("t".into()),
        Command::Insert(b, value(&pos(5.0)).unwrap()),
        Command::Remove(a, "sdk.Pos".into()),
        Command::Despawn(a),
    ];
    assert_eq!(out.commands, expected);
}

#[test]
fn a_value_is_a_one_row_column() {
    let v = value(&pos(3.0)).unwrap();
    assert_eq!(v.name, "sdk.Pos");
    assert_eq!(v.data, column(&[pos(3.0)]));
}

#[test]
fn signals_decode_with_their_targets() {
    let targets = ids(2);
    let batch = Batch {
        signals: vec![SignalColumn {
            name: "sdk.Pos".into(),
            targets: targets.clone(),
            data: column(&[pos(1.0), pos(2.0)]),
        }],
        ..Batch::default()
    };
    let mut sink = |_: &str| {};
    let ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let got: Vec<(EntityId, Pos)> = ctx.signals().unwrap();
    assert_eq!(got, vec![(targets[0], pos(1.0)), (targets[1], pos(2.0))]);
}

#[test]
fn the_rng_is_the_engine_seeded_stream() {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let tick = TickContext {
        seed: 99,
        ..TickContext::default()
    };
    let mut ctx = RunCtx::new(tick, &batch, &mut sink);
    assert_eq!(ctx.rng().next_u64(), SimRng::new(99).next_u64());
}

#[test]
fn log_lines_go_to_the_sink() {
    let batch = Batch::default();
    let mut lines = Vec::new();
    let mut sink = |l: &str| lines.push(l.to_owned());
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    ctx.log("hello");
    drop(ctx);
    assert_eq!(lines, ["hello"]);
}

mod assets {
    use concordia_core::transient::{TransientId, TransientKind};
    use concordia_script_protocol::asset::{AssetCommand, AssetOp, MeshPatch, Param};

    use super::*;
    use crate::{MeshBuilder, material};

    fn tri() -> MeshBuilder {
        let mut b = MeshBuilder::new();
        b.add_vertex([0.0; 3]);
        b.add_vertex([1.0, 0.0, 0.0]);
        b.add_vertex([0.0, 1.0, 0.0]);
        b
    }

    #[test]
    fn creates_are_named_from_the_seed_in_order_and_recorded_as_asked() {
        let batch = Batch::default();
        let mut sink = |_: &str| {};
        let tick = TickContext {
            seed: 41,
            ..TickContext::default()
        };
        let mut ctx = RunCtx::new(tick, &batch, &mut sink);
        let mesh = tri().commit(&mut ctx).unwrap();
        let params = vec![material::albedo([1.0, 0.0, 0.0, 1.0])];
        let mat = ctx
            .create_material(material::DEFAULT_MATERIAL, params)
            .unwrap();
        assert_eq!(mesh, TransientId::scripted(TransientKind::Mesh, 41, 0));
        assert_eq!(mat, TransientId::scripted(TransientKind::Material, 41, 1));
        ctx.set_recording(false);
        let patch = MeshPatch {
            positions: vec![[0.0, 0.0, 1.0]],
            ..MeshPatch::default()
        };
        ctx.patch_mesh(mesh, patch).unwrap();
        let records: Vec<bool> = ctx
            .finish()
            .commands
            .iter()
            .map(|c| match c {
                Command::Asset(AssetCommand { record, .. }) => *record,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(records, [true, true, false]);
    }

    #[test]
    fn bad_arguments_are_errors_the_module_sees_and_nothing_is_recorded() {
        let batch = Batch::default();
        let mut sink = |_: &str| {};
        let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
        let mut bad = tri();
        bad.add_index(0);
        bad.add_index(1);
        bad.add_index(7);
        assert!(bad.commit(&mut ctx).unwrap_err().contains("indices[2]: 7"));
        let mesh = tri().commit(&mut ctx).unwrap();
        let material = TransientId::scripted(TransientKind::Material, 0, 9);
        let wrong = ctx.patch_mesh(material, MeshPatch::default());
        assert!(wrong.unwrap_err().contains("not a mesh"));
        let nan = vec![Param::scalar("surface.roughness", f32::NAN)];
        assert!(ctx.set_params(material, nan).is_err());
        assert!(ctx.create_material("", Vec::new()).is_err());
        let out = ctx.finish();
        assert_eq!(out.commands.len(), 1, "only the good mesh: {out:?}");
        // The failed create took no name: the good one is the run's first.
        assert_eq!(mesh, TransientId::scripted(TransientKind::Mesh, 0, 0));
    }

    #[test]
    fn index_merges_a_triangle_soup_so_generated_normals_are_shared() {
        let mut b = MeshBuilder::new();
        for p in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]] {
            b.add_vertex(p);
        }
        for p in [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]] {
            b.add_vertex(p);
        }
        let soup = b.clone().build();
        assert_eq!(soup.positions.len(), 6);
        b.generate_normals();
        b.index();
        let indexed = b.build();
        assert_eq!(indexed.positions.len(), 4);
        assert_eq!(indexed.indices, [0, 1, 2, 0, 2, 3]);
        assert!(indexed.normals.is_empty(), "the host computes them");
    }

    #[test]
    fn generate_tangents_leaves_tangents_to_the_host() {
        let mut b = tri();
        b.set_tangent([0.0, 0.0, 1.0, 1.0]);
        b.add_vertex([1.0, 1.0, 0.0]);
        assert_eq!(b.clone().build().tangents.len(), 4);
        b.generate_tangents();
        assert!(b.build().tangents.is_empty());
    }

    #[test]
    fn every_blend_names_its_alpha_mode() {
        use concordia_script_protocol::asset::ParamValue;
        let json = |blend| match material::alpha_mode(blend).value {
            ParamValue::Json(text) => text,
            other => panic!("{other:?}"),
        };
        assert_eq!(json(material::Blend::Modulate), "\"Modulate\"");
        assert_eq!(
            json(material::Blend::Mask(0.25)),
            "{\"Mask\":{\"cutoff\":0.25}}"
        );
    }

    #[test]
    fn the_builder_fills_streams_flips_winding_and_defers_normals() {
        let mut b = MeshBuilder::new().clockwise();
        b.add_vertex([0.0; 3]);
        b.set_color([1.0, 0.0, 0.0, 1.0]);
        b.set_normal([0.0, 1.0, 0.0]);
        b.add_vertex([1.0, 0.0, 0.0]);
        b.add_vertex([0.0, 0.0, 1.0]);
        assert_eq!(b.vertex_count(), 3);
        let arrays = b.clone().build();
        assert_eq!(
            arrays.indices,
            [0, 2, 1],
            "clockwise in, counter-clockwise out"
        );
        assert_eq!(arrays.colors, vec![[1.0, 0.0, 0.0, 1.0]; 3]);
        assert_eq!(arrays.normals.len(), 3);
        assert!(arrays.uv0.is_empty());
        b.generate_normals();
        assert!(b.build().normals.is_empty(), "computed by the host");
        let op = AssetOp::CreateMesh(tri().build());
        assert_eq!(op.check(), Ok(()));
    }
}
