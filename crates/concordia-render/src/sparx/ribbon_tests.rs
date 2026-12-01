//! 11.9: the ribbon strip pass on the GPU (sorted by `(ribbon_id, spawn_index)`, strip
//! vertices, gaps, widths and u), read back after real simulation passes.

use std::collections::BTreeMap;

use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::Buffer;
use concordia_sparx::codegen::{KernelInputs, ModuleCode};
use concordia_sparx::format::RendererDesc;
use concordia_sparx::module::read_module;

use super::ribbon::{RibbonInput, RibbonPasses, STRIP_WORDS, Strip};
use super::sim::{DefinitionId, FrameInput};
use super::tests::{Rig, effect, instance, module, rig, steps};
use crate::gpu::Uploads;
use crate::test_gpu;

/// Places particle `id` at `start + id * step` (`step_y` added for odd ids), on ribbon
/// `id % ribbons`, with width `0.1 + 0.01 * id`.
const LAY: &str = r#"ModuleDescriptor(
    doc: "Lays particles out by id on interleaved ribbons.",
    interfaces: [],
    params: {
        "start": (default: Float3((0.0, 0.0, 0.0)), doc: "Particle 0.", range: None, ty: Float3),
        "step": (default: Float3((0.1, 0.0, 0.0)), doc: "From one id to the next.", range: None, ty: Float3),
        "ribbons": (default: U32(1), doc: "Ribbons the ids alternate over.", range: None, ty: U32),
    },
    reads: { "id": U32 },
    stages: [Spawn],
    writes: { "position": Float3, "ribbon_id": U32, "w": F32 },
)"#;

const LAY_SLANG: &str = "void lay(in LayReads r, inout LayWrites w, LayParams p, SparxCtx ctx)
{
    w.position = p.start + p.step * float(r.id);
    w.ribbon_id = r.id % max(p.ribbons, 1u);
    w.w = 0.1 + 0.01 * float(r.id);
}
";

fn lay() -> KernelInputs {
    let code = ModuleCode {
        name: "lay".to_owned(),
        file: "assets/vfx/modules/lay.slang".to_owned(),
        descriptor: read_module(LAY).unwrap(),
        source: LAY_SLANG.to_owned(),
    };
    KernelInputs::builtins().with_module("asset:lay", code)
}

/// An emitter bursting `count` particles laid out by `lay` (`lay_args`), drawn by a ribbon
/// (`ribbon`: its fields after `material`), with `update` modules.
fn laid(count: u32, lay_args: &str, update: &str, ribbon: &str) -> concordia_sparx::Effect {
    effect(&format!(
        r#"Effect(version: 1, emitters: {{ "e": (capacity: 32, sim_space: World,
           bounds: (min: (-5.0, -5.0, -5.0), max: (5.0, 5.0, 5.0)), spawn: [Burst(at: 0.0, count: {count})],
           attributes: {{ "w": F32 }},
           spawn_stack: [{}, (module: "asset:lay", args: {{ {lay_args} }})],
           update_stack: [{update}],
           renderers: [Ribbon(material: "asset:white", {ribbon})]) }})"#,
        module(
            "init_lifetime",
            "\"shortest\": Lit(F32(100.0)), \"longest\": Lit(F32(100.0))"
        ),
    ))
}

/// Runs one step, then the ribbon passes of `def`'s renderer 0 seen from `eye`; returns slice
/// 0's strip records (in drawn order) and its draw arguments.
fn ribbon_of(
    rig: &mut Rig,
    file: &concordia_sparx::Effect,
    def: DefinitionId,
    eye: Vec3,
) -> (Vec<Strip>, [u32; 4]) {
    let params = BTreeMap::new();
    rig.run(&FrameInput {
        steps: &steps(1, 1),
        instances: &[instance(1, def, &params)],
        view_proj: None,
        interfaces: None,
    });
    let device = rig.device.clone();
    let passes = RibbonPasses::new(device.as_ref(), &test_gpu::compiler()).unwrap();
    let d = rig.sim.definition(def).unwrap();
    let pool = d.pool().unwrap();
    let mut up = Uploads::new();
    let matrices: Vec<u8> = (0..pool.slices)
        .flat_map(|_| Mat4::IDENTITY.to_cols_array())
        .flat_map(f32::to_le_bytes)
        .collect();
    let instances = up.buffer(device.as_ref(), &matrices, "matrices").unwrap();
    let RendererDesc::Ribbon { .. } = &file.emitters["e"].renderers[0] else {
        panic!("not a ribbon")
    };
    let mut commands = Vec::new();
    let mut keep: Vec<Buffer> = Vec::new();
    let out = passes
        .record(
            device.as_ref(),
            &mut up,
            &RibbonInput {
                pool,
                alive: d.alive_list().unwrap(),
                instances,
                layout: d.layout(),
                renderer: &file.emitters["e"].renderers[0],
                eye,
            },
            &mut commands,
            &mut keep,
        )
        .unwrap();
    let (mut all, staging) = up.into_commands();
    all.commands.extend(commands);
    test_gpu::run(device.as_ref(), &all);
    let words = test_gpu::download(
        device.as_ref(),
        out.strips,
        u64::from(out.padded) * u64::from(STRIP_WORDS) * 4,
    );
    let draws = test_gpu::download(device.as_ref(), out.draws, 16);
    for b in staging.into_iter().chain(keep).chain([instances]) {
        device.destroy_buffer(b);
    }
    let alive = draws[1] + u32::from(draws[1] > 0);
    let strips = (0..alive as usize)
        .map(|i| Strip::from_words(&words[i * STRIP_WORDS as usize..][..STRIP_WORDS as usize]))
        .collect();
    (strips, draws.try_into().unwrap())
}

fn centre(s: &Strip) -> Vec3 {
    (s.left + s.right) / 2.0
}

/// A ribbon joins its particles in spawn order, not in position order, and only within one
/// ribbon: ids alternate over two ribbons, each laid out right to left as ids grow.
#[test]
fn ribbon_follows_spawn_order() {
    let Some(mut rig) = rig() else { return };
    let file = laid(
        10,
        r#""start": Lit(Float3((1.0, 0.0, 0.0))), "step": Lit(Float3((-0.2, 0.05, 0.0))), "ribbons": Lit(U32(2))"#,
        "",
        "blend: PremultipliedAlpha, lighting: Unlit, width_attr: \"w\", uv: Stretch, facing: Camera, max_segments: 64, max_gap: 10.0",
    );
    let def = rig.define_with(&file, &lay());
    let (strips, draws) = ribbon_of(&mut rig, &file, def, Vec3::new(0.0, 0.0, 5.0));
    assert_eq!(
        draws,
        [6, 9, 0, 0],
        "six vertices, one instance per segment"
    );
    // Ribbon 0 holds ids 0, 2, 4, 6, 8, then ribbon 1 ids 1, 3, 5, 7, 9.
    let ids: Vec<u32> = [0, 2, 4, 6, 8, 1, 3, 5, 7, 9].into();
    for (k, (s, id)) in strips.iter().zip(&ids).enumerate() {
        let expected = Vec3::new(1.0 - 0.2 * *id as f32, 0.05 * *id as f32, 0.0);
        assert!(
            centre(s).distance(expected) < 1e-4,
            "entry {k}: at {}, id {id} is at {expected}",
            centre(s)
        );
        assert_eq!(s.ribbon, id % 2, "entry {k}");
        let last_of_ribbon = k == 4 || k == 9;
        assert_eq!(s.joined, !last_of_ribbon, "entry {k} joins its successor");
    }
}

/// The strip's width at each point is its width attribute, across the view; `Stretch` runs u
/// from 0 to 1 over the ribbon, `Tile` repeats every given metres along it.
#[test]
fn ribbon_width_and_uv_follow_their_attributes() {
    let Some(mut rig) = rig() else { return };
    let eye = Vec3::new(0.0, 0.0, 5.0);
    for (uv, expect_u) in [
        (
            "Stretch",
            Box::new(|k: usize| k as f32 / 7.0) as Box<dyn Fn(usize) -> f32>,
        ),
        ("Tile(0.25)", Box::new(|k: usize| k as f32 * 0.1 / 0.25)),
    ] {
        let file = laid(
            8,
            r#""start": Lit(Float3((-0.4, 0.0, 0.0))), "step": Lit(Float3((0.1, 0.0, 0.0)))"#,
            "",
            &format!(
                "blend: PremultipliedAlpha, lighting: Unlit, width_attr: \"w\", uv: {uv}, facing: Camera, max_segments: 64, max_gap: 10.0"
            ),
        );
        let def = rig.define_with(&file, &lay());
        let (strips, _) = ribbon_of(&mut rig, &file, def, eye);
        assert_eq!(strips.len(), 8, "{uv}");
        for (k, s) in strips.iter().enumerate() {
            let width = s.left.distance(s.right);
            let expected = 0.1 + 0.01 * k as f32;
            assert!(
                (width - expected).abs() < 1e-4,
                "{uv} entry {k}: width {width}, attribute {expected}"
            );
            // Across the view: perpendicular to the strip (along x) and to the eye direction.
            let across = (s.right - s.left).normalize();
            assert!(across.dot(Vec3::X).abs() < 1e-3, "{uv} entry {k}: {across}");
            assert!(
                across.dot((eye - centre(s)).normalize()).abs() < 1e-3,
                "{uv} entry {k}: {across} faces the eye"
            );
            assert!(
                (s.u - expect_u(k)).abs() < 1e-4,
                "{uv} entry {k}: u {} against {}",
                s.u,
                expect_u(k)
            );
        }
    }
}

/// Killed middle particles split the ribbon where neighbours are farther apart than `max_gap`,
/// so the strip doesn't bridge them; `max_segments` keeps only the newest segments.
#[test]
fn killed_middle_particles_split_the_ribbon() {
    let Some(mut rig) = rig() else { return };
    let kill = module(
        "kill_in_box",
        "\"center\": Lit(Float3((0.4, 0.0, 0.0))), \"extent\": Lit(Float3((0.15, 1.0, 1.0)))",
    );
    let file = laid(
        10,
        r#""start": Lit(Float3((0.0, 0.0, 0.0))), "step": Lit(Float3((0.1, 0.0, 0.0)))"#,
        &kill,
        "blend: PremultipliedAlpha, lighting: Unlit, width_attr: \"w\", uv: Stretch, facing: Camera, max_segments: 64, max_gap: 0.15",
    );
    let def = rig.define_with(&file, &lay());
    let (strips, draws) = ribbon_of(&mut rig, &file, def, Vec3::new(0.0, 0.0, 5.0));
    // Ids 3, 4 and 5 (x 0.3 to 0.5) die: 0 1 2 | 6 7 8 9.
    let xs: Vec<f32> = strips
        .iter()
        .map(|s| (centre(s).x * 10.0).round())
        .collect();
    assert_eq!(xs, [0.0, 1.0, 2.0, 6.0, 7.0, 8.0, 9.0]);
    assert_eq!(draws[1], 6);
    let joined: Vec<bool> = strips.iter().map(|s| s.joined).collect();
    assert_eq!(
        joined,
        [true, true, false, true, true, true, false],
        "the gap from x 0.2 to 0.6 is not bridged"
    );

    // Without the kills but at most 3 segments: only the newest four points join.
    let file = laid(
        10,
        r#""start": Lit(Float3((0.0, 0.0, 0.0))), "step": Lit(Float3((0.1, 0.0, 0.0)))"#,
        "",
        "blend: PremultipliedAlpha, lighting: Unlit, width_attr: \"w\", uv: Stretch, facing: Camera, max_segments: 3, max_gap: 0.15",
    );
    let def = rig.define_with(&file, &lay());
    let (strips, _) = ribbon_of(&mut rig, &file, def, Vec3::new(0.0, 0.0, 5.0));
    let joined: Vec<bool> = strips.iter().map(|s| s.joined).collect();
    assert_eq!(
        joined,
        [
            false, false, false, false, false, false, true, true, true, false
        ]
    );
    assert!(strips[6].u.abs() < 1e-5 && (strips[9].u - 1.0).abs() < 1e-5);
}
