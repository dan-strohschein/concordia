//! Sparx hot reload and telemetry in the renderer (M11 11.11b): an edited effect or module is a
//! new definition that replaces the emitter's last one (keeping its particles when the layout
//! holds, freeing the old pool when it doesn't), a broken edit keeps the last good kernels, and
//! the counters reach the telemetry two frames late without a host wait. Replaced kernels'
//! pipelines are destroyed once the GPU is done with them, so reloads don't grow GPU memory.

mod common;

use std::sync::Arc;

use common::sparx::{Sprites, module, play, steps};
use common::{Scene, renderer, unlit};
use concordia_assets::AssetRef;
use concordia_core::math::Vec3;
use concordia_render::sparx::SparxTelemetry;
use concordia_render::{Camera, Msaa, Projection, Renderer, Tonemap};
use concordia_sparx::engine::VfxTelemetry;
use concordia_testkit::recording::RecordingDevice;

const SIZE: u32 = 64;

/// An Update module nudging velocity; `rotation` adds a written attribute (a layout change).
fn drift(rotation: bool) -> String {
    let writes = match rotation {
        true => r#"{ "velocity": Float3, "rotation": F32 }"#,
        false => r#"{ "velocity": Float3 }"#,
    };
    format!(
        r#"ModuleDescriptor(doc: "Nudges velocity.", interfaces: [],
            params: {{ "by": (default: F32(1.0), doc: "A factor.", range: None, ty: F32) }},
            reads: {{ "velocity": Float3 }}, stages: [Update], writes: {writes})"#
    )
}

fn drift_source(factor: &str, rotation: bool) -> String {
    let extra = match rotation {
        true => "\n    w.rotation = 0.5;",
        false => "",
    };
    format!(
        "void drift(in DriftReads r, inout DriftWrites w, DriftParams p, SparxCtx ctx)\n{{\n    w.velocity = r.velocity * p.by * {factor};{extra}\n}}\n"
    )
}

const BROKEN: &str = "void drift(in DriftReads r, inout DriftWrites w, DriftParams p, SparxCtx ctx)\n{\n    w.velocity = r.velocity * missing_wind;\n}\n";

struct Fx {
    r: Renderer,
    scene: Scene,
    effect: AssetRef,
    telemetry: Arc<SparxTelemetry>,
    step: u64,
}

impl Fx {
    /// One entity playing an effect that spawns one particle a step (64 slots), with `drift`.
    fn new() -> Option<Self> {
        renderer().map(Self::with)
    }

    /// [`Fx::new`] on renderer `r`.
    fn with(mut r: Renderer) -> Self {
        let telemetry = SparxTelemetry::new();
        r.set_vfx_telemetry(Arc::clone(&telemetry));
        let mut scene = Scene::new();
        scene.camera(
            Vec3::new(0.0, 0.0, 6.0),
            Vec3::ZERO,
            Camera {
                projection: Projection::Perspective {
                    fov_y: 0.8,
                    near: 0.1,
                    far: 100.0,
                },
                msaa: Msaa::Off,
                tonemap: Tonemap::Linear,
                clear: [0.0, 0.0, 0.0, 1.0],
                ..Camera::reference()
            },
        );
        let material = scene.material("white", unlit([1.0; 4]));
        let drift_ref = module(
            &mut scene.assets,
            "drift",
            &drift(false),
            &drift_source("1.0", false),
        );
        let sprites = Sprites {
            count: 64,
            update_more: format!(r#", (module: "{drift_ref}", args: {{}})"#),
            ..Sprites::default()
        };
        // One particle a step instead of the helper's burst.
        let effect = sprites.add_edited(&mut scene, &material, "drifting", |t| {
            t.replace(
                "spawn: [Burst(at: 0.0, count: 64)]",
                "spawn: [Rate(per_second: Lit(F32(60.0)))]",
            )
        });
        play(&mut scene, &effect, Vec3::ZERO, 0);
        Self {
            r,
            scene,
            effect,
            telemetry,
            step: 1,
        }
    }

    /// Renders one frame of one particle step.
    fn frame(&mut self) {
        steps(&mut self.r, self.step, 1);
        self.step += 1;
        self.scene.render(&mut self.r, SIZE, SIZE);
    }

    /// The `drift` emitter's one slice counters, read back now.
    fn counters(&self) -> [u32; 8] {
        let all = self.r.read_sparx_counters().unwrap();
        let mine: Vec<_> = all.iter().filter(|c| c.0 == self.effect).collect();
        assert_eq!(mine.len(), 1, "one slice: {all:?}");
        mine[0].3
    }

    fn definition(&self) -> usize {
        self.r
            .sparx_definitions()
            .iter()
            .find(|d| d.0 == self.effect)
            .map(|d| d.2)
            .expect("a definition")
    }

    fn edit_drift(&mut self, descriptor: &str, source: &str) {
        module(&mut self.scene.assets, "drift", descriptor, source);
    }
}

#[test]
fn stats_counts_match_a_readback_two_frames_later() {
    let Some(mut fx) = Fx::new() else { return };
    let mut read = Vec::new();
    for _ in 0..8 {
        // Frames as `render.stats` numbers them (from 1).
        let number = fx.r.frames() + 1;
        fx.frame();
        read.push((number, fx.counters()));
        let latest = fx.telemetry.latest();
        match number
            .checked_sub(2)
            .and_then(|n| read.iter().find(|r| r.0 == n))
        {
            None => {
                assert!(latest.is_none() || latest.as_ref().unwrap().counts_frame + 2 <= number)
            }
            Some((n, c)) => {
                let t = latest.unwrap_or_else(|| panic!("frame {number}: no counts"));
                assert_eq!(t.counts_frame, *n, "two frames late");
                let e = &t.emitters[0];
                assert_eq!(
                    [e.alive, e.spawned, e.killed, e.dropped],
                    [c[0], c[2], c[3], c[4]],
                    "frame {number}'s telemetry is frame {n}'s readback"
                );
                assert_eq!(e.capacity, 64);
                assert_eq!(e.emitter, "e");
            }
        }
    }
    assert!(
        read.last().unwrap().1[0] >= 6,
        "particles accumulate: {read:?}"
    );
}

#[test]
fn editing_a_module_swaps_kernels_and_keeps_the_particles() {
    let Some(mut fx) = Fx::new() else { return };
    for _ in 0..5 {
        fx.frame();
    }
    let before = (fx.definition(), fx.counters());
    // Only the module's source changes (same descriptor, so the same layout).
    fx.edit_drift(&drift(false), &drift_source("0.5", false));
    fx.frame();
    let after = (fx.definition(), fx.counters());
    assert_ne!(
        after.0, before.0,
        "a new definition runs the edited kernels"
    );
    assert_eq!(
        after.1[2],
        before.1[2] + 1,
        "the spawn counter carries on: the pool was adopted, not restarted"
    );
    assert_eq!(
        fx.r.sparx_pools(),
        1,
        "the replaced definition holds no pool"
    );
}

#[test]
fn a_layout_change_resets_the_pool_and_frees_the_old_one() {
    let Some(mut fx) = Fx::new() else { return };
    for _ in 0..5 {
        fx.frame();
    }
    let before = fx.counters();
    assert!(before[2] >= 5);
    fx.edit_drift(&drift(true), &drift_source("1.0", true));
    fx.frame();
    let after = fx.counters();
    assert_eq!(after[2], 1, "the emitter restarted empty: {after:?}");
    assert_eq!(fx.r.sparx_pools(), 1, "the old pool was freed");
    // Edits back and forth never pile pools up.
    for (rotation, factor) in [(false, "2.0"), (true, "3.0"), (false, "1.0")] {
        fx.edit_drift(&drift(rotation), &drift_source(factor, rotation));
        fx.frame();
        assert_eq!(fx.r.sparx_pools(), 1);
    }
}

#[test]
fn a_broken_edit_keeps_the_last_good_kernels_running() {
    let Some(mut fx) = Fx::new() else { return };
    for _ in 0..3 {
        fx.frame();
    }
    let good = (fx.definition(), fx.counters());
    fx.edit_drift(&drift(false), BROKEN);
    for _ in 0..3 {
        fx.frame();
    }
    let still = (fx.definition(), fx.counters());
    assert_eq!(still.0, good.0, "the last good definition still runs");
    assert_eq!(still.1[2], good.1[2] + 3, "and keeps spawning");
    assert_eq!(fx.r.sparx_pools(), 1);
    // Fixed: the fix takes over, keeping the particles.
    fx.edit_drift(&drift(false), &drift_source("0.25", false));
    fx.frame();
    let fixed = (fx.definition(), fx.counters());
    assert_ne!(fixed.0, good.0);
    assert_eq!(fixed.1[2], still.1[2] + 1);
}

#[test]
fn reloading_an_effect_destroys_the_replaced_pipelines() {
    let Some(device) = common::device() else {
        return;
    };
    let recording = Arc::new(RecordingDevice::new(device));
    let shared: Arc<dyn concordia_rhi::Device> = recording.clone();
    let compiler = concordia_testkit::shaders::shader_compiler();
    let mut fx = Fx::with(Renderer::new(shared, Box::new(compiler)).expect("renderer"));
    for _ in 0..5 {
        fx.frame();
    }
    let baseline = recording.live_pipelines();
    // Kernel-only edits, layout changes, a broken edit and its fix, and a return to the first
    // content (which must be defined anew, its old kernels being gone).
    let edits: [(bool, Option<&str>); 8] = [
        (false, Some("0.5")),
        (false, Some("0.25")),
        (true, Some("2.0")),
        (false, Some("3.0")),
        (false, None),
        (false, Some("4.0")),
        (true, Some("1.0")),
        (false, Some("1.0")),
    ];
    for (n, (rotation, factor)) in edits.into_iter().enumerate() {
        let source = factor.map_or_else(|| BROKEN.to_owned(), |f| drift_source(f, rotation));
        let before = fx.definition();
        fx.edit_drift(&drift(rotation), &source);
        // The edit's frame, then enough for it to retire (at most three frames in flight).
        for _ in 0..4 {
            fx.frame();
        }
        assert_eq!(
            fx.definition() != before,
            factor.is_some(),
            "edit {n} swaps kernels unless broken"
        );
        assert_eq!(
            recording.live_pipelines(),
            baseline,
            "edit {n}: replaced kernels' pipelines are destroyed"
        );
    }
    assert!(fx.counters()[2] > 0, "the last kernels still spawn");
    assert_eq!(fx.r.sparx_pools(), 1);
}

/// With two emitters, each telemetry row is its own emitter's counters: the copies land one
/// after another in the ring slot, not on top of each other.
#[test]
fn telemetry_rows_land_in_their_own_slots() {
    let Some(mut fx) = Fx::new() else { return };
    let material = fx.scene.material("white", unlit([1.0; 4]));
    let burst = Sprites {
        count: 16,
        ..Sprites::default()
    }
    .add(&mut fx.scene, &material, "burst");
    play(&mut fx.scene, &burst, Vec3::new(1.0, 0.0, 0.0), 0);
    let mut read = Vec::new();
    for _ in 0..6 {
        let number = fx.r.frames() + 1;
        fx.frame();
        read.push((number, fx.r.read_sparx_counters().unwrap()));
    }
    let latest = fx.telemetry.latest().expect("counts arrived");
    assert_eq!(latest.emitters.len(), 2, "{latest:?}");
    let (_, counters) = read
        .iter()
        .find(|r| r.0 == latest.counts_frame)
        .expect("the frame read back");
    for row in &latest.emitters {
        let c = counters
            .iter()
            .find(|c| c.0 == row.effect)
            .unwrap_or_else(|| panic!("{row:?}"))
            .3;
        assert_eq!(
            [row.alive, row.spawned, row.killed, row.dropped],
            [c[0], c[2], c[3], c[4]],
            "{}'s row",
            row.effect
        );
    }
    let alive: Vec<u32> = latest.emitters.iter().map(|e| e.alive).collect();
    assert!(alive.contains(&16), "the burst's 16 alive: {alive:?}");
}
