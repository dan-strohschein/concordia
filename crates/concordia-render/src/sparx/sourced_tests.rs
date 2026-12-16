//! M21 21.51's GPU simulation against the CPU reference: emitters spawning at another emitter's
//! particles (Niagara's location events feeding ribbon trails; M21 21.52: death events),
//! per-emitter time scales and random burst counts (ADR-0386 parity).

use std::collections::BTreeMap;

use concordia_sparx::codegen::KernelInputs;
use concordia_sparx::engine::fixed_seed;

use super::sim::{FrameInput, SimInstance};
use super::tests::{
    Error, SEED, compare_emitter, effect, emitter, instance, module, reference, rig,
    run_against_reference, steps,
};

/// A source of moving, dying particles and a trail emitter spawning two points at each.
fn trail_effect() -> concordia_sparx::Effect {
    sourced_effect("")
}

/// [`trail_effect`] with `on` after the trail's `FromParticles` count (`""`: location events).
fn sourced_effect(on: &str) -> concordia_sparx::Effect {
    sourced_effect_with(on, "0.2", &module("kill_by_age", ""))
}

/// [`sourced_effect`] whose sources live at least `shortest` seconds and run `update`.
fn sourced_effect_with(on: &str, shortest: &str, update: &str) -> concordia_sparx::Effect {
    let src_spawn = [
        module("spawn_sphere", "\"radius\": Lit(F32(0.5))"),
        module(
            "init_velocity_box",
            "\"low\": Lit(Float3((-1.0, 0.5, -1.0))), \"high\": Lit(Float3((1.0, 1.5, 1.0)))",
        ),
        module(
            "init_lifetime",
            &format!("\"shortest\": Lit(F32({shortest})), \"longest\": Lit(F32(0.4))"),
        ),
    ]
    .join(", ");
    let trail_spawn = module(
        "init_lifetime",
        "\"shortest\": Lit(F32(0.1)), \"longest\": Lit(F32(0.15))",
    );
    let kill = module("kill_by_age", "");
    effect(&format!(
        r#"Effect(version: 1, emitters: {{
            "src": (capacity: 64, bounds: (min: (-4.0, -4.0, -4.0), max: (4.0, 4.0, 4.0)),
                spawn: [Rate(per_second: Lit(F32(40.0)))],
                spawn_stack: [{src_spawn}], update_stack: [{update}]),
            "trail": (capacity: 1024, bounds: (min: (-4.0, -4.0, -4.0), max: (4.0, 4.0, 4.0)),
                spawn: [FromParticles(emitter: "src", count: 2{on})],
                spawn_stack: [{trail_spawn}], update_stack: [{kill}],
                renderers: [Ribbon(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                    blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera,
                    max_segments: 64, max_gap: 10.0)]),
        }})"#
    ))
}

#[test]
fn gpu_matches_cpu_reference_for_emitters_spawning_at_another_emitters_particles() {
    sourced_parity(&trail_effect(), 100);
}

/// M21 21.52: an emitter spawning at each particle its source killed in the last step (Niagara's
/// death events, Godot's `SUB_EMITTER_AT_END`) matches the reference on the GPU.
#[test]
fn gpu_matches_cpu_reference_for_death_events() {
    sourced_parity(&sourced_effect(", on: Death"), 30);
}

/// M21 21.56: an emitter spawning at each particle that touched a collider in its source's last
/// step (Niagara's collision events, Godot's `SUB_EMITTER_AT_COLLISION`) matches the reference on
/// the GPU, for bounces and for kills on contact.
#[test]
fn gpu_matches_cpu_reference_for_collision_events() {
    for kill in [0, 1] {
        let update = [
            module("gravity", "\"acceleration\": Lit(Float3((0.0, -9.8, 0.0)))"),
            module(
                "collide_plane",
                &format!("\"origin\": Lit(Float3((0.0, -0.3, 0.0))), \"kill\": Lit(U32({kill}))"),
            ),
            module("kill_by_age", ""),
        ]
        .join(", ");
        sourced_parity(&sourced_effect_with(", on: Collision", "0.4", &update), 20);
    }
}

/// Runs `effect`'s `src` and its sourced `trail` 60 one-step frames on the GPU and the reference,
/// comparing both every 10, and checks the trail spawned more than `least`.
fn sourced_parity(effect: &concordia_sparx::Effect, least: u32) {
    let Some(mut rig) = rig() else {
        return;
    };
    let effect = effect.clone();
    let inputs = KernelInputs::builtins();
    let src = rig.define_emitter(&effect, "src", &inputs);
    let trail = rig.define_emitter(&effect, "trail", &inputs);
    let params = BTreeMap::new();
    let mut cpu = reference(&effect, 0);
    let mut worst = Error::default();
    // One step a frame: the trail reads its source after the source's frame, and the reference
    // after its step, which agree when a frame is one step.
    for tick in 1..=60u64 {
        let instances = [
            SimInstance {
                seed: fixed_seed(SEED, "src"),
                ..instance(1, src, &params)
            },
            SimInstance {
                seed: fixed_seed(SEED, "trail"),
                source: Some(1),
                ..instance(2, trail, &params)
            },
        ];
        rig.run(&FrameInput {
            steps: &steps(tick, 1),
            instances: &instances,
            view_proj: None,
            interfaces: None,
        });
        cpu.step(&BTreeMap::new()).unwrap();
        if tick % 10 == 0 {
            for (def, name) in [(src, "src"), (trail, "trail")] {
                let e = compare_emitter(&rig.read(def)[0], &cpu, name, 1.0);
                worst.relative = worst.relative.max(e.relative);
            }
        }
    }
    let spawned = cpu.particles().emitters["trail"].counters.spawned;
    assert!(spawned > least, "the trail spawned {spawned}");
    assert!(worst.relative <= 1e-4, "{worst:?}");
}

#[test]
fn gpu_matches_cpu_reference_for_time_scales_and_random_bursts() {
    let e = emitter(
        512,
        "Rate(per_second: Lit(F32(60.0))), Burst(at: 0.0, count: 3, every: Some(0.25), most: Some(17))",
        &[
            module("spawn_sphere", "\"radius\": Lit(F32(0.5))"),
            module(
                "init_lifetime",
                "\"shortest\": Lit(F32(0.3)), \"longest\": Lit(F32(0.6))",
            ),
        ]
        .join(", "),
        &[
            module("gravity", "\"acceleration\": Lit(Float3((0.0, -9.8, 0.0)))"),
            module("kill_by_age", ""),
        ]
        .join(", "),
    );
    for scale in [0.5f32, 2.5] {
        let mut scaled = e.clone();
        scaled.emitters.get_mut("e").unwrap().time_scale = Some(scale);
        let Some(err) = run_against_reference(&scaled, 120, 1.0) else {
            return;
        };
        assert!(err.relative <= 1e-4, "time scale {scale}: {err:?}");
    }
}
