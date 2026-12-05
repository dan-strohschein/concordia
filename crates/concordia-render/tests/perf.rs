//! Per-pass GPU timing (M4 phase 4.1a): `PassTimer`, perf mode and masked caps. GPU cases skip
//! without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::mpsc;
use std::time::Duration;

use common::{M1, Scene};
use concordia_core::math::{Quat, Vec3};
use concordia_render::graph::{RenderGraph, Use};
use concordia_render::perf::{PassTimer, PassTiming, pass_times};
use concordia_render::{Camera, PointLight, Renderer};
use concordia_rhi::{
    CapsMask, ClearValue, ColorAttachment, Command, CommandList, Format, GpuTiming, Layout, LoadOp,
    MeshPipelineDesc, QueueKind, RenderPassDesc, RhiError, SampleCount, ScopeTime, ShaderSource,
    StoreOp, Submit, Texture, TextureDesc, TextureUsage, TimerScope,
};

fn target_desc(label: &str, size: u32) -> TextureDesc {
    TextureDesc {
        width: NonZeroU32::new(size).unwrap(),
        height: NonZeroU32::new(size).unwrap(),
        mip_levels: NonZeroU32::MIN,
        samples: SampleCount::X1,
        format: Format::Rgba16Float,
        usage: TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
        label: label.into(),
        ..Default::default()
    }
}

/// A pass that clears `texture` (a graph record).
fn clear_pass(texture: concordia_render::graph::GraphTexture) -> concordia_render::graph::Record {
    Box::new(move |ctx| {
        let t = ctx.texture(texture);
        ctx.commands
            .push(Command::BeginRenderPass(RenderPassDesc {
                colors: vec![ColorAttachment {
                    texture: t,
                    resolve: None,
                    load: LoadOp::Clear(ClearValue::Color([0.1, 0.2, 0.3, 1.0])),
                    store: StoreOp::Store,
                }],
                depth: None,
                extent: None,
            }))
            .push(Command::EndRenderPass);
        Ok(())
    })
}

/// A graph of passes named `names`, each clearing its own imported texture.
fn clearing_graph(names: &[&str], textures: &[Texture], size: u32) -> RenderGraph {
    let mut g = RenderGraph::new();
    for (name, texture) in names.iter().zip(textures) {
        let t = g.import_texture(
            name,
            *texture,
            target_desc(name, size),
            Layout::Undefined,
            None,
        );
        g.add_pass_recorded(
            name,
            |p| {
                p.uses(t, Use::ColorWrite);
                p.side_effect();
            },
            Some(clear_pass(t)),
        );
    }
    g
}

fn kinds(list: &CommandList) -> Vec<String> {
    list.commands
        .iter()
        .map(|c| match c {
            Command::BeginTimer(s) => format!("begin{}", s.0),
            Command::EndTimer => "end".into(),
            Command::Barrier { .. } => "barrier".into(),
            Command::BeginRenderPass(_) => "pass".into(),
            Command::EndRenderPass => "endpass".into(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn execute_timed_wraps_each_pass_after_its_barriers() {
    let textures = [Texture::from_raw(1, 0), Texture::from_raw(2, 0)];
    let g = clearing_graph(&["first", "second"], &textures, 64);
    let compiled = g.compile(&|_: &TextureDesc| (1024, 256)).unwrap();
    let mut list = CommandList::new("frame");
    let mut timer = PassTimer::new();
    compiled
        .execute_timed(&g, &BTreeMap::new(), &mut list, &mut timer)
        .unwrap();
    assert_eq!(
        kinds(&list),
        [
            "barrier", "begin0", "pass", "endpass", "end", "barrier", "begin1", "pass", "endpass",
            "end"
        ]
    );
    assert_eq!(timer.names(), ["first", "second"]);
    list.validate().expect("a valid list");
}

#[test]
fn pass_times_name_scopes_in_order() {
    let names = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
    let scope = |i, start_ms, end_ms| ScopeTime {
        scope: TimerScope(i),
        start_ms,
        end_ms,
    };
    let timing = GpuTiming {
        total_ms: Some(3.0),
        scopes: vec![scope(0, 0.0, 1.0), scope(2, 1.5, 2.5)],
    };
    let times = pass_times(&names, &timing);
    let got: Vec<(&str, f64, f64)> = times
        .iter()
        .map(|p| (p.name.as_str(), p.start_ms, p.gpu_ms))
        .collect();
    assert_eq!(got, [("a", 0.0, 1.0), ("c", 1.5, 1.0)], "b never ran");
}

#[test]
fn pass_times_sum_scopes_sharing_a_name() {
    let names = ["forward", "sparx.draw", "sparx.draw"].map(str::to_owned);
    let scope = |i, start_ms, end_ms| ScopeTime {
        scope: TimerScope(i),
        start_ms,
        end_ms,
    };
    let timing = GpuTiming {
        total_ms: Some(3.0),
        scopes: vec![scope(1, 0.5, 0.75), scope(2, 1.0, 1.5), scope(0, 0.0, 2.0)],
    };
    let got: Vec<(String, f64, f64)> = pass_times(&names, &timing)
        .into_iter()
        .map(|p| (p.name, p.start_ms, p.gpu_ms))
        .collect();
    assert_eq!(
        got,
        [
            ("sparx.draw".to_owned(), 0.5, 0.75),
            ("forward".to_owned(), 0.0, 2.0)
        ],
        "the draw spans are one entry, summed, starting at the first"
    );
}

/// Submits `list` timed and waits for its timing.
fn submit_timed(device: &dyn concordia_rhi::Device, list: &CommandList) -> GpuTiming {
    let (tx, rx) = mpsc::channel();
    device
        .submit_timed(
            Submit {
                queue: QueueKind::Graphics,
                commands: list,
                wait: &[],
                signal: &[],
            },
            Box::new(move |t| tx.send(t).unwrap()),
        )
        .unwrap();
    device.wait_idle().unwrap();
    rx.recv_timeout(Duration::from_secs(5)).expect("timing")
}

#[test]
fn pass_timer_reports_every_graph_pass_once() {
    let Some(device) = common::device() else {
        return;
    };
    let names = ["first", "second", "third"];
    let size = 2048;
    let textures: Vec<Texture> = names
        .iter()
        .map(|n| device.create_texture(&target_desc(n, size)).unwrap())
        .collect();
    let g = clearing_graph(&names, &textures, size);
    let compiled = g.compile(&|_: &TextureDesc| (1024, 256)).unwrap();
    let mut list = CommandList::new("three passes");
    let mut timer = PassTimer::new();
    compiled
        .execute_timed(&g, &BTreeMap::new(), &mut list, &mut timer)
        .unwrap();
    let times = pass_times(timer.names(), &submit_timed(device.as_ref(), &list));
    let got: Vec<&str> = times.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(got, names, "each pass once, in graph order: {times:?}");
    assert!(times.iter().all(|p| p.gpu_ms > 0.0), "non-zero: {times:?}");
    assert!(
        times.windows(2).all(|w| w[0].start_ms <= w[1].start_ms),
        "monotonic: {times:?}"
    );
}

/// A lit scene with a shadowing sun, many cubes and lights, at 1280×720: about an M1 gate frame.
fn busy_scene(lights: usize, cubes: i32) -> Scene {
    let mut s = Scene::new();
    let lit = s.material(
        "lit",
        M1 {
            base_color: [0.7, 0.6, 0.5, 1.0],
            ..M1::default()
        },
    );
    for x in -cubes..cubes {
        for z in -cubes..cubes {
            let p = Vec3::new(x as f32 * 1.5, 0.5, z as f32 * 1.5);
            s.mesh("cube", lit.clone(), p, Quat::IDENTITY, Vec3::ONE);
        }
    }
    s.mesh(
        "plane",
        lit,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(4.0 * cubes as f32),
    );
    let sun = s.sun(Vec3::new(-0.4, -1.0, -0.3), 20_000.0);
    s.world
        .get_mut::<concordia_render::DirectionalLight>(sun)
        .unwrap()
        .shadows = Some(Default::default());
    for i in 0..lights {
        let a = i as f32 * 2.399;
        let r = 2.0 + (i % 17) as f32;
        let id = s.entity(
            Vec3::new(a.cos() * r, 1.0, a.sin() * r),
            Quat::IDENTITY,
            Vec3::ONE,
        );
        s.world
            .insert(
                id,
                PointLight {
                    range: 4.0,
                    ..PointLight::default()
                },
            )
            .unwrap();
    }
    s.camera(
        Vec3::new(12.0, 10.0, 12.0),
        Vec3::ZERO,
        Camera {
            exposure_ev100: 10.0,
            ..Camera::reference()
        },
    );
    s
}

#[test]
fn perf_mode_times_every_frame_pass() {
    let Some(mut r) = common::renderer() else {
        return;
    };
    r.set_perf_mode(true);
    let mut scene = busy_scene(16, 4);
    let (_, timing) = common::render_timed(&mut r, &mut scene, (320, 180));
    let stats = r.stats();
    assert_eq!(stats.pass_timing, PassTiming::measured);
    assert_eq!(
        stats.timed_passes,
        [
            "lights.cluster",
            "shadow 0",
            "shadow 1",
            "shadow 2",
            "forward",
            "tonemap",
            "readback",
            // M8 8.13: the statistics' copies to the CPU, timed after the graph's passes.
            "stats.readback"
        ]
    );
    let times = pass_times(&stats.timed_passes, &timing);
    assert_eq!(times.len(), stats.timed_passes.len(), "{times:?}");
    let sum: f64 = times.iter().map(|p| p.gpu_ms).sum();
    let total = timing.total_ms.expect("Metal times command buffers");
    assert!(
        sum <= total * 1.05 + 0.01,
        "passes ({sum} ms) fit in the frame ({total} ms): {times:?}"
    );
}

#[test]
fn perf_mode_off_times_no_passes() {
    let Some(mut r) = common::renderer() else {
        return;
    };
    assert!(!r.perf_mode(), "off by default");
    let mut scene = busy_scene(4, 2);
    let (_, timing) = common::render_timed(&mut r, &mut scene, (160, 90));
    let stats = r.stats();
    assert_eq!(stats.pass_timing, PassTiming::off);
    assert!(stats.timed_passes.is_empty());
    assert!(timing.scopes.is_empty(), "{timing:?}");
    assert!(timing.total_ms.is_some(), "the whole frame is still timed");
}

/// What 4.1a can observe of masking: the device refuses the hidden features, the renderer's perf
/// mode reports timing as unsupported, and the image is unchanged (no render path depends on
/// them yet; 4.3's meshlet path will select its compute fallback the same way).
#[test]
fn masked_caps_hide_features_from_render_paths() {
    let mask = CapsMask {
        mesh_shaders: true,
        ray_tracing: true,
        metalfx_temporal: true,
        timestamps: true,
        ..CapsMask::default()
    };
    let (Some(mut masked), Some(mut full)) = (common::renderer_masked(&mask), common::renderer())
    else {
        return;
    };
    let caps = masked.device().caps().clone();
    assert!(!caps.mesh_shaders && !caps.object_shaders && !caps.ray_tracing);
    assert!(!caps.hw_ray_tracing && !caps.metalfx_temporal);
    assert!(!caps.timestamp_granularity.times_passes());
    let msl = |entry: &str| ShaderSource::Msl {
        source: String::new(),
        entry: entry.into(),
    };
    let mesh = masked.device().create_mesh_pipeline(&MeshPipelineDesc {
        object: None,
        mesh: concordia_rhi::MeshStage {
            shader: msl("mesh"),
            threads_per_group: [1, 1, 1],
            max_vertices: 3,
            max_primitives: 1,
        },
        fragment: Some(msl("fragment")),
        color_formats: vec![Format::Rgba8Unorm],
        depth: None,
        samples: concordia_rhi::SampleCount::X1,
        cull: concordia_rhi::CullMode::None,
        blend: concordia_rhi::BlendMode::Opaque,
        color_writes: concordia_rhi::ColorWrites::ALL,
        label: "masked".into(),
    });
    assert!(matches!(mesh, Err(RhiError::Unsupported(_))), "{mesh:?}");

    masked.set_perf_mode(true);
    full.set_perf_mode(true);
    let mut scene = busy_scene(8, 2);
    let (masked_image, timing) = common::render_timed(&mut masked, &mut scene, (160, 90));
    let (full_image, _) = common::render_timed(&mut full, &mut scene, (160, 90));
    let stats = masked.stats();
    assert_eq!(stats.pass_timing, PassTiming::unsupported);
    assert!(stats.timed_passes.is_empty() && timing.scopes.is_empty());
    assert_eq!(full.stats().pass_timing, PassTiming::measured);
    assert_eq!(
        masked_image.rgba, full_image.rgba,
        "masking changes no pixels"
    );
}

/// Perf mode's encoder splits and samples cost under 2% of the frame's GPU time. GPU clocks and
/// load drift by far more than 2% within seconds, so modes alternate every frame (order swapped
/// each pair) and the median of adjacent on/off ratios is compared, which cancels the drift.
#[test]
fn pass_timer_overhead_under_2_percent() {
    // A ratio on one device, so it holds wherever passes can be timed (M8 8.13, V8: it ran on
    // Metal only before).
    let Some(mut r) = common::renderer() else {
        return;
    };
    let mut scene = busy_scene(256, 12);
    let size = (1280, 720);
    for _ in 0..10 {
        common::render_timed(&mut r, &mut scene, size);
    }
    let mut frame = |r: &mut Renderer, perf: bool| {
        r.set_perf_mode(perf);
        common::render_timed(r, &mut scene, size)
            .1
            .total_ms
            .unwrap()
    };
    let mut ratios: Vec<f64> = (0..150)
        .map(|pair| {
            let first = pair % 2 == 0;
            let a = frame(&mut r, first);
            let b = frame(&mut r, !first);
            let (on, off) = if first { (a, b) } else { (b, a) };
            on / off
        })
        .collect();
    ratios.sort_by(f64::total_cmp);
    let median = ratios[ratios.len() / 2];
    eprintln!(
        "perf mode / off, median of {} adjacent pairs: {median:.4}",
        ratios.len()
    );
    assert!(
        median <= 1.02,
        "perf mode costs {:+.1}% of the frame's GPU time",
        (median - 1.0) * 100.0
    );
}

/// A request for the scene camera at `size`.
fn request_at(size: (u32, u32)) -> concordia_render::RenderRequest {
    concordia_render::RenderRequest {
        camera: None,
        view: None,
        width: size.0,
        height: size.1,
        overlays: None,
        view_mode: concordia_render::ViewMode::lit,
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    }
}

/// Offscreen frames (M8 8.13) pipeline like a window's: the renderer keeps up to
/// `frames_in_flight` unretired, never reads the image back, and every frame's GPU time arrives.
#[test]
fn offscreen_frames_keep_frames_in_flight_and_never_read_back() {
    let Some(mut r) = common::renderer() else {
        return;
    };
    r.set_perf_mode(true);
    let mut scene = busy_scene(8, 4);
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let request = request_at((320, 180));
    let (tx, rx) = mpsc::channel();
    for i in 0..8u32 {
        let tx = tx.clone();
        let callbacks = concordia_render::FrameCallbacks {
            presented: None,
            gpu_time: Some(Box::new(move |t| tx.send((i, t)).unwrap())),
        };
        r.render_offscreen(&rw, &mut scene.assets, &request, callbacks)
            .expect("an offscreen frame");
        assert!(
            r.unretired_frames() <= r.frames_in_flight(),
            "frame {i}: {} unretired, {} in flight",
            r.unretired_frames(),
            r.frames_in_flight()
        );
        let passes = r.stats().timed_passes;
        assert!(
            !passes.iter().any(|p| p == "readback"),
            "no image readback: {passes:?}"
        );
        assert!(passes.iter().any(|p| p == "forward"), "{passes:?}");
        // The statistics' copies to the CPU are GPU work too: timed, not a gap (M8 8.13).
        assert_eq!(
            passes.last().map(String::as_str),
            Some("stats.readback"),
            "{passes:?}"
        );
    }
    drop(tx);
    let mut seen: Vec<u32> = (0..8)
        .map(|_| {
            rx.recv_timeout(Duration::from_secs(10))
                .expect("a frame's GPU time")
                .0
        })
        .collect();
    seen.sort_unstable();
    assert_eq!(
        seen,
        (0..8).collect::<Vec<_>>(),
        "every frame reported once"
    );
}

/// An offscreen frame draws what a capture of the same view draws.
#[test]
fn offscreen_frame_draws_what_a_capture_of_the_same_view_draws() {
    let Some(mut r) = common::renderer() else {
        return;
    };
    let mut scene = busy_scene(8, 4);
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let request = request_at((320, 180));
    r.render(&rw, &mut scene.assets, &request)
        .expect("a capture");
    let captured = r.stats();
    r.render_offscreen(&rw, &mut scene.assets, &request, Default::default())
        .expect("an offscreen frame");
    let offscreen = r.stats();
    let drawn = |s: &concordia_render::RenderStats| (s.draws, s.culled, s.draw_calls, s.triangles);
    assert_eq!(drawn(&offscreen), drawn(&captured));
}

/// A room of boxes under the sun seen by a scene camera, with `far` small boxes behind the camera
/// (out of view) (M7 7.0d).
fn gi_scene(far: usize) -> Scene {
    let mut s = Scene::new();
    let lit = s.material(
        "lit",
        M1 {
            base_color: [0.7, 0.6, 0.5, 1.0],
            roughness: 0.4,
            ..M1::default()
        },
    );
    s.mesh(
        "plane",
        lit.clone(),
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(12.0),
    );
    for (at, size) in [
        (Vec3::new(0.0, 2.0, -6.0), Vec3::new(12.0, 4.0, 0.3)),
        (Vec3::new(-6.0, 2.0, 0.0), Vec3::new(0.3, 4.0, 12.0)),
        (Vec3::new(1.0, 0.75, -1.0), Vec3::splat(1.5)),
        (Vec3::new(-2.0, 0.5, 1.0), Vec3::splat(1.0)),
    ] {
        s.mesh("cube", lit.clone(), at, Quat::IDENTITY, size);
    }
    for i in 0..far {
        let at = Vec3::new(
            -20.0 + (i % 40) as f32,
            0.25 + (i / 40 % 5) as f32,
            30.0 + (i / 200) as f32 * 2.0,
        );
        s.mesh("cube", lit.clone(), at, Quat::IDENTITY, Vec3::splat(0.5));
    }
    s.sun(Vec3::new(-0.4, -1.0, -0.3), 20_000.0);
    s.camera(
        Vec3::new(4.0, 3.0, 6.0),
        Vec3::new(-1.0, 0.5, -2.0),
        Camera {
            msaa: concordia_render::Msaa::Off,
            ..Camera::reference()
        },
    );
    s
}

/// The median GPU time of Photon's screen gathers (`gi.gather`, `gi.reflect*`) over 40 frames of
/// `scene` at the high tier, 1280 × 720, after warm-up.
fn gather_ms(scene: &mut Scene) -> Option<f64> {
    let mut r = common::renderer()?;
    if !r.device().caps().timestamp_granularity.times_passes() {
        return None;
    }
    r.set_gi(concordia_render::gi::Gi {
        technique: concordia_render::gi::GiTechnique::photon,
        tier: Some(concordia_render::gi::GiTier::high),
        ..Default::default()
    })
    .unwrap();
    r.set_perf_mode(true);
    let times = common::median_pass_times(&mut r, scene, (1280, 720), 40);
    let gathers: Vec<(&String, &f64)> = times
        .iter()
        .filter(|(n, _)| n.starts_with("gi.gather") || n.starts_with("gi.reflect"))
        .collect();
    assert!(!gathers.is_empty(), "Photon's gathers are timed: {times:?}");
    Some(gathers.iter().map(|(_, ms)| **ms).sum())
}

/// M7 7.0d: Photon's gathers cost the same with 1,000 instances out of view as with 10 (hit
/// lighting's card lookup no longer loops over every instance for every hit). The few-instance
/// scene is measured before and after the many, and the many must stay within 25% (and 0.1 ms)
/// of the slower of the two.
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: just perf-smoke")]
fn perf_smoke_photon_gather_is_flat_in_off_screen_instances() {
    let Some(few_before) = gather_ms(&mut gi_scene(4)) else {
        return;
    };
    let many = gather_ms(&mut gi_scene(1000)).unwrap();
    let few_after = gather_ms(&mut gi_scene(4)).unwrap();
    let few = few_before.max(few_after);
    eprintln!(
        "Photon gathers: {few_before:.3} / {few_after:.3} ms with 10 instances, {many:.3} ms with 1,004"
    );
    assert!(
        many <= few * 1.25 + 0.1,
        "the gathers cost {many:.3} ms with 1,004 instances against {few:.3} ms with 10"
    );
}
