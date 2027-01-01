//! Virtual shadow maps on the GPU (M4 4.7a, ADR-0091): the camera depth prepass, page marking and
//! allocation, page rendering on both draw paths, sampling, and the CSM fallback.

mod common;
use common::{M1, Scene, meshlet_renderers, with_meshlets};
use concordia_core::math::{Quat, Vec3};
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{Camera, DirectionalLight, Image, Msaa, Renderer, ViewMode};

const SIZE: (u32, u32) = (320, 180);

fn lit(base: [f32; 3]) -> M1 {
    M1 {
        base_color: [base[0], base[1], base[2], 1.0],
        metallic: 0.0,
        roughness: 0.6,
        ..M1::default()
    }
}

/// The yard's camera, sun, box and balls.
struct Yard {
    camera: concordia_core::id::EntityId,
    sun: concordia_core::id::EntityId,
    cube: concordia_core::id::EntityId,
    ground: concordia_core::id::EntityId,
    balls: Vec<concordia_core::id::EntityId>,
}

/// A ground (M1 path), a row of meshlet balls with a box among them (M1), a shadowed sun, and a
/// camera looking down the row with `msaa`; with `casts` false nothing casts a shadow.
fn yard(msaa: Msaa, casts: bool) -> Scene {
    yard_with_ids(msaa, casts).0
}

fn yard_with_ids(msaa: Msaa, casts: bool) -> (Scene, Yard) {
    let mut scene = Scene::new();
    let ball = scene.assets.insert_mesh(
        "ball",
        with_meshlets(concordia_assets::shapes::sphere(1.0, 64, 32)),
    );
    let stone = scene.material("stone", lit([0.6, 0.55, 0.5]));
    let grass = scene.material("grass", lit([0.3, 0.5, 0.25]));
    let ground = scene.mesh(
        "plane",
        grass,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::new(40.0, 1.0, 40.0),
    );
    let mut balls = Vec::new();
    for i in 0..6 {
        let id = scene.entity(
            Vec3::new(-5.0 + 2.0 * i as f32, 1.0, -4.0 - 3.0 * i as f32),
            Quat::IDENTITY,
            Vec3::ONE,
        );
        scene
            .world
            .insert(
                id,
                concordia_assets::MeshRenderer {
                    mesh: ball.clone(),
                    material: stone.clone(),
                    cast_shadows: casts,
                    ..Default::default()
                },
            )
            .unwrap();
        balls.push(id);
    }
    let cube = scene.mesh(
        "cube",
        stone,
        Vec3::new(1.0, 0.5, -2.0),
        Quat::IDENTITY,
        Vec3::ONE,
    );
    for id in [ground, cube] {
        let mut r = scene
            .world
            .get::<concordia_assets::MeshRenderer>(id)
            .unwrap()
            .clone();
        r.cast_shadows = casts;
        scene.world.insert(id, r).unwrap();
    }
    let sun = scene.sun(Vec3::new(-0.4, -1.0, -0.3), 50_000.0);
    let mut light = scene.world.get::<DirectionalLight>(sun).unwrap().clone();
    light.shadows = Some(Default::default());
    scene.world.insert(sun, light).unwrap();
    let camera = scene.camera(
        Vec3::new(0.0, 3.0, 6.0),
        Vec3::new(0.0, 0.5, -10.0),
        Camera {
            exposure_ev100: 14.0,
            msaa,
            ..Camera::reference()
        },
    );
    (
        scene,
        Yard {
            camera,
            sun,
            cube,
            ground,
            balls,
        },
    )
}

fn render(r: &mut Renderer, scene: &mut Scene, shadows: ShadowTechnique, mode: ViewMode) -> Image {
    r.set_shadows(shadows);
    // Twice: the first frame has no HZB history, the second runs both culling passes.
    scene.render_mode(r, SIZE.0, SIZE.1, mode);
    scene.render_mode(r, SIZE.0, SIZE.1, mode)
}

/// Under `vsm` the frame draws the camera's depth first (`forward.prepass`, and
/// `forward.prepass_late` for pass 2's survivors when the HZB splits the frame), builds the HZB from
/// it and shades in one `forward` pass; under `csm` the frame is M1's and 4.4b's.
#[test]
fn vsm_frames_run_a_depth_prepass_before_forward() {
    for mut r in meshlet_renderers() {
        r.set_perf_mode(true);
        let mut scene = yard(Msaa::Off, false);
        render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        let passes = r.stats().timed_passes;
        let at = |name: &str| passes.iter().position(|p| p == name);
        let (prepass, late, hzb, forward) = (
            at("forward.prepass").expect("a prepass"),
            at("forward.prepass_late").expect("pass 2's prepass"),
            at("meshlet.hzb").expect("an HZB"),
            at("forward").expect("forward"),
        );
        assert!(prepass < hzb && hzb < late && late < forward, "{passes:?}");
        assert_eq!(at("forward_late"), None, "one shading pass: {passes:?}");

        render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::lit);
        let passes = r.stats().timed_passes;
        assert!(
            !passes.iter().any(|p| p.starts_with("forward.prepass")),
            "{passes:?}"
        );
        assert!(passes.iter().any(|p| p == "forward_late"), "{passes:?}");
    }
}

/// With nothing casting shadows (the sun asks for them), `vsm` and `csm` frames are the same picture on every draw path, with
/// and without MSAA: the prepass and the single shading pass draw exactly what the split frame did.
#[test]
fn prepass_leaves_unshadowed_images_unchanged() {
    for mut r in meshlet_renderers() {
        for msaa in [Msaa::Off, Msaa::X4] {
            let mut scene = yard(msaa, false);
            let csm = render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::lit);
            let vsm = render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
            let flip = common::flip(&csm, &vsm).mean;
            assert!(
                flip <= 0.001,
                "{msaa:?} on {:?}: FLIP {flip}",
                r.stats().raster_path
            );
        }
    }
}

/// The HZB under `vsm` is built from the prepass's depth and matches the one `csm` builds from pass
/// 1's (the `hzb` view, single-sample).
#[test]
fn vsm_hzb_comes_from_the_prepass() {
    for mut r in meshlet_renderers() {
        let mut scene = yard(Msaa::Off, false);
        let csm = render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::hzb);
        let vsm = render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::hzb);
        let flip = common::flip(&csm, &vsm).mean;
        assert!(flip <= 0.001, "{:?}: FLIP {flip}", r.stats().raster_path);
        assert!(
            common::pixel(&vsm, SIZE.0 / 2, SIZE.1 - 10)[0] > 0,
            "the HZB isn't empty"
        );
    }
}

/// A `vsm` frame marks pages from the prepass's depth, allocates them and clears them before it
/// shades (`vsm.mark`, `vsm.allocate`, `vsm.clear` between the prepass and `forward`).
#[test]
fn vsm_frames_mark_allocate_and_clear_pages() {
    for mut r in meshlet_renderers() {
        r.set_perf_mode(true);
        let mut scene = yard(Msaa::Off, true);
        render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        let passes = r.stats().timed_passes;
        let at = |name: &str| passes.iter().position(|p| p == name);
        let order: Vec<usize> = [
            "forward.prepass_late",
            "vsm.mark",
            "vsm.allocate",
            "vsm.clear",
            "forward",
        ]
        .iter()
        .map(|n| at(n).unwrap_or_else(|| panic!("{n} missing: {passes:?}")))
        .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{passes:?}");
    }
}

/// The fraction of `image`'s pixels in its lower half that are darker than `threshold` (luma).
fn dark_fraction(image: &Image, threshold: f32) -> f32 {
    let mut dark = 0;
    let mut total = 0;
    for y in image.height / 2..image.height {
        for x in 0..image.width {
            let [r, g, b, _] = common::pixel(image, x, y);
            let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
            dark += u32::from(luma < threshold);
            total += 1;
        }
    }
    dark as f32 / total as f32
}

/// Virtual shadow maps shadow the ground where cascades do: the balls' and the box's shadows cover
/// about the same share of the ground (within 15 % of each other), and the pictures are close.
#[test]
fn vsm_shadows_land_where_csm_shadows_do() {
    for mut r in meshlet_renderers() {
        let mut scene = yard(Msaa::Off, true);
        let csm = render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::lit);
        let vsm = render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        let (c, v) = (dark_fraction(&csm, 60.0), dark_fraction(&vsm, 60.0));
        assert!(c > 0.02, "the scene has shadows: {c}");
        assert!(
            (v - c).abs() <= 0.15 * c,
            "{:?}: csm {c}, vsm {v}",
            r.stats().raster_path
        );
        let flip = common::flip(&csm, &vsm).mean;
        assert!(flip <= 0.05, "{:?}: FLIP {flip}", r.stats().raster_path);
    }
}

/// Both meshlet draw paths write the same pages: mesh shaders against compute + indirect.
#[test]
fn vsm_matches_on_both_routes() {
    let renderers = meshlet_renderers();
    if renderers.len() < 2 {
        return;
    }
    let images: Vec<Image> = renderers
        .into_iter()
        .map(|mut r| {
            render(
                &mut r,
                &mut yard(Msaa::Off, true),
                ShadowTechnique::vsm,
                ViewMode::lit,
            )
        })
        .collect();
    let flip = common::flip(&images[0], &images[1]).mean;
    assert!(flip <= 0.001, "FLIP {flip}");
}

/// Asked for `vsm` on a device without fragment atomics or attachment-less passes (masked), the
/// renderer draws CSM: the same picture as asking for `csm`.
#[test]
fn vsm_falls_back_to_csm_without_caps() {
    for mask in [
        concordia_rhi::CapsMask {
            fragment_atomics: true,
            ..Default::default()
        },
        concordia_rhi::CapsMask {
            attachmentless_passes: true,
            ..Default::default()
        },
    ] {
        let Some(mut r) = common::renderer_masked(&mask) else {
            return;
        };
        let mut scene = yard(Msaa::Off, true);
        let csm = render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::lit);
        let fallback = render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        assert_eq!(csm.rgba, fallback.rgba, "{mask:?}");
    }
}

/// `render.stats.shadows` says which technique ran and counts the pages: every requested page gets
/// one with the default pool, and meshlets were drawn into the levels.
#[test]
fn vsm_stats_report_the_technique_and_pages() {
    for mut r in meshlet_renderers() {
        let mut scene = yard(Msaa::Off, true);
        render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        let s = r.stats().shadows;
        assert_eq!(
            (s.requested, s.technique),
            (ShadowTechnique::vsm, ShadowTechnique::vsm)
        );
        assert_eq!(
            (s.pool_pages, s.levels, s.reason.as_deref()),
            (4096, 16, None)
        );
        assert!(s.pages_requested > 0, "{s:?}");
        assert_eq!(s.pages_allocated, s.pages_requested, "{s:?}");
        assert_eq!(s.pages_starved, 0);
        assert!(s.shadow_meshlets > 0, "{s:?}");
        render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::lit);
        let s = r.stats().shadows;
        assert_eq!(
            (s.technique, s.pool_pages, s.pages_requested),
            (ShadowTechnique::csm, 0, 0)
        );
    }
}

/// Where `vsm` can't run, the stats say so and why.
#[test]
fn vsm_reports_why_it_fell_back() {
    let mask = concordia_rhi::CapsMask {
        fragment_atomics: true,
        ..Default::default()
    };
    let Some(mut r) = common::renderer_masked(&mask) else {
        return;
    };
    render(
        &mut r,
        &mut yard(Msaa::Off, true),
        ShadowTechnique::vsm,
        ViewMode::lit,
    );
    let s = r.stats().shadows;
    assert_eq!(
        (s.requested, s.technique),
        (ShadowTechnique::vsm, ShadowTechnique::csm)
    );
    assert!(
        s.reason.as_deref().is_some_and(|r| r.contains("atomics")),
        "{s:?}"
    );
}

/// Meshlets over no page due to be drawn are culled: twenty balls far behind the camera (inside
/// the coarse levels, under no visible pixel's page) add no shadow meshlets.
#[test]
fn page_rect_culling_skips_meshlets_over_clean_pages() {
    // Uncached (4.7b): the counts compare two scenes' full redraws, not what a cache kept.
    for r in meshlet_renderers() {
        let mut r = cached(r, false);
        let mut near = yard(Msaa::Off, true);
        render(&mut r, &mut near, ShadowTechnique::vsm, ViewMode::lit);
        let without = r.stats().shadows.shadow_meshlets;
        let mut far = yard(Msaa::Off, true);
        let ball = far.assets.insert_mesh(
            "far ball",
            with_meshlets(concordia_assets::shapes::sphere(1.0, 64, 32)),
        );
        let stone = far.material("far stone", lit([0.5, 0.5, 0.5]));
        for i in 0..20 {
            let id = far.entity(
                Vec3::new(-20.0 + 2.0 * i as f32, 1.0, 300.0),
                Quat::IDENTITY,
                Vec3::ONE,
            );
            far.world
                .insert(
                    id,
                    concordia_assets::MeshRenderer {
                        mesh: ball.clone(),
                        material: stone.clone(),
                        cast_shadows: true,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        render(&mut r, &mut far, ShadowTechnique::vsm, ViewMode::lit);
        let with = r.stats().shadows.shadow_meshlets;
        assert!(without > 0);
        assert_eq!(with, without, "{:?}", r.stats().raster_path);
        // Per-page drawing (4.7a2): the far balls add no caster-page pairs either.
        let pairs_far = r.stats().shadows;
        render(&mut r, &mut near, ShadowTechnique::vsm, ViewMode::lit);
        let pairs_near = r.stats().shadows;
        assert!(
            pairs_near.page_draws > 0 && pairs_near.page_draws_dropped == 0,
            "{pairs_near:?}"
        );
        assert_eq!(
            pairs_far.page_draws, pairs_near.page_draws,
            "page_draws_follow_the_pages_drawn"
        );
    }
}

/// The debug views: `shadow_mask` is the sun's visibility (grey, both lit and shadowed pixels);
/// `vsm_pages` and `vsm_levels` tint the ground with several colours; `vsm_cache` shows the still
/// yard's pages kept (green; 4.7b).
#[test]
fn vsm_debug_views_show_pages_levels_cache_and_the_mask() {
    for mut r in meshlet_renderers() {
        let mut scene = yard(Msaa::Off, true);
        let mask = render(
            &mut r,
            &mut scene,
            ShadowTechnique::vsm,
            ViewMode::shadow_mask,
        );
        let ground: Vec<[u8; 4]> = (SIZE.1 / 2..SIZE.1)
            .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
            .map(|(x, y)| common::pixel(&mask, x, y))
            .collect();
        assert!(ground.iter().all(|[r, g, b, _]| r == g && g == b), "grey");
        assert!(ground.iter().any(|p| p[0] < 20) && ground.iter().any(|p| p[0] > 235));
        let distinct = |image: &Image| {
            (SIZE.1 / 2..SIZE.1)
                .step_by(4)
                .flat_map(|y| (0..SIZE.0).step_by(4).map(move |x| (x, y)))
                .map(|(x, y)| common::pixel(image, x, y))
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        };
        let lit = render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        for mode in [ViewMode::vsm_pages, ViewMode::vsm_levels] {
            let image = render(&mut r, &mut scene, ShadowTechnique::vsm, mode);
            assert_ne!(image.rgba, lit.rgba, "{mode:?}");
            assert!(distinct(&image) > distinct(&lit), "{mode:?}");
        }
        let cache = render(
            &mut r,
            &mut scene,
            ShadowTechnique::vsm,
            ViewMode::vsm_cache,
        );
        let [cr, cg, cb, _] = common::pixel(&cache, SIZE.0 / 2, SIZE.1 - 10);
        let [lr, lg, lb, _] = common::pixel(&lit, SIZE.0 / 2, SIZE.1 - 10);
        // The second frame of a still yard: kept pages, tinted green (4.7b).
        let tint = |c: u8, l: u8| f32::from(c) / f32::from(l.max(1));
        assert!(
            tint(cg, lg) > 1.3 * tint(cr, lr) && tint(cg, lg) > 1.3 * tint(cb, lb),
            "green: {cr} {cg} {cb} over {lr} {lg} {lb}"
        );
    }
}

/// Regression goldens (`tests/golden/m4_vsm/`, tight): the yard lit with virtual shadow maps, its
/// sun visibility, and the page, level and cache views, at 640 × 360 on the device's own path.
#[test]
fn vsm_regression_goldens() {
    let Some(r) = meshlet_renderers().into_iter().next() else {
        return;
    };
    let mut scene = yard(Msaa::Off, true);
    // 4.7a's images: the uncached path (`vsm_cache` all yellow); 4.7b adds the cached ones.
    let mut r = cached(r, false);
    let mut shot = |mode| {
        scene.render_mode(&mut r, 640, 360, mode);
        scene.render_mode(&mut r, 640, 360, mode)
    };
    let images = [
        ("yard_lit", shot(ViewMode::lit)),
        ("yard_shadow_mask", shot(ViewMode::shadow_mask)),
        ("yard_vsm_pages", shot(ViewMode::vsm_pages)),
        ("yard_vsm_levels", shot(ViewMode::vsm_levels)),
        ("yard_vsm_cache", shot(ViewMode::vsm_cache)),
    ];
    let named: Vec<(&str, &Image)> = images.iter().map(|(n, i)| (*n, i)).collect();
    common::assert_goldens_in("m4_vsm", &named);
}

/// Review footage (not a check; runs only with CONCORDIA_REVIEW_FRAMES=<dir>): raw RGBA frames at
/// 640 × 360 of the camera dollying through the yard (lit, then the page view) and of a ball rolling
/// across the ground (lit, then the sun mask), for the review page's videos.
#[test]
fn vsm_review_frames() {
    let Ok(dir) = std::env::var("CONCORDIA_REVIEW_FRAMES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let Some(mut r) = meshlet_renderers().into_iter().next() else {
        return;
    };
    r.set_shadows(ShadowTechnique::vsm);
    let frames = 48;
    let mut scene = yard(Msaa::Off, true);
    let camera = scene.camera(
        Vec3::new(0.0, 3.0, 6.0),
        Vec3::new(0.0, 0.5, -10.0),
        Camera {
            exposure_ev100: 14.0,
            msaa: Msaa::Off,
            priority: 1,
            ..Camera::reference()
        },
    );
    for mode in [ViewMode::lit, ViewMode::vsm_pages] {
        let mut raw = Vec::new();
        for i in 0..frames {
            let t = i as f32 / frames as f32;
            let eye = Vec3::new(-3.0 + 6.0 * t, 3.0, 6.0 - 4.0 * t);
            scene.aim(camera, eye, eye + Vec3::new(0.0, -2.5, -16.0));
            raw.extend(scene.render_mode(&mut r, 640, 360, mode).rgba);
        }
        std::fs::write(dir.join(format!("dolly_{mode:?}.rgba")), raw).unwrap();
    }
    let mut scene = yard(Msaa::Off, true);
    let ball = scene.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(0.6));
    let red = scene.material("ball", lit([0.8, 0.3, 0.2]));
    scene
        .world
        .insert(
            ball,
            concordia_assets::MeshRenderer {
                mesh: "builtin:mesh/sphere".parse().unwrap(),
                material: red,
                cast_shadows: true,
                ..Default::default()
            },
        )
        .unwrap();
    for mode in [ViewMode::lit, ViewMode::shadow_mask] {
        let mut raw = Vec::new();
        for i in 0..frames {
            let t = i as f32 / frames as f32;
            let at = Vec3::new(
                -4.0 + 8.0 * t,
                0.3 + 0.8 * (t * std::f32::consts::PI).sin(),
                -1.0,
            );
            scene.aim(ball, at, at + Vec3::Z);
            let mut transform = *scene
                .world
                .get::<concordia_scene::builtin::Transform>(ball)
                .unwrap();
            transform.scale = Vec3::splat(0.6);
            scene.world.insert(ball, transform).unwrap();
            raw.extend(scene.render_mode(&mut r, 640, 360, mode).rgba);
        }
        std::fs::write(dir.join(format!("ball_{mode:?}.rgba")), raw).unwrap();
    }
}

/// A renderer on VSM with the cache `on` (M4 4.7b).
fn cached(mut r: Renderer, on: bool) -> Renderer {
    r.set_shadows(ShadowTechnique::vsm);
    let settings = concordia_render::vsm::VsmSettings {
        cache: on,
        ..Default::default()
    };
    r.set_vsm_settings(settings).unwrap();
    r
}

fn frame(r: &mut Renderer, scene: &mut Scene) -> (Image, concordia_render::vsm::ShadowStats) {
    let image = scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::lit);
    (image, r.stats().shadows)
}

/// After the first frame a still scene draws no pages: every resident page is kept.
#[test]
fn still_scene_renders_no_pages_after_warmup() {
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let mut scene = yard(Msaa::Off, true);
        let (_, first) = frame(&mut r, &mut scene);
        assert!(
            first.pages_new > 0 && first.pages_new == first.pages_rendered_static,
            "{first:?}"
        );
        for _ in 0..3 {
            let (_, s) = frame(&mut r, &mut scene);
            assert!(s.cache && s.pages_allocated > 0, "{s:?}");
            assert_eq!(
                (s.pages_new, s.pages_rendered_static, s.page_draws),
                (0, 0, 0),
                "{s:?}"
            );
            assert_eq!(s.pages_cached, s.pages_allocated, "{s:?}");
        }
    }
}

/// With the cache off every frame starts empty and draws every resident page (4.7a's frame).
#[test]
fn cache_off_redraws_every_page_every_frame() {
    for r in meshlet_renderers() {
        let mut r = cached(r, false);
        let mut scene = yard(Msaa::Off, true);
        for _ in 0..3 {
            let (_, s) = frame(&mut r, &mut scene);
            assert!(!s.cache, "{s:?}");
            assert_eq!(s.cache_reset, Some(concordia_render::vsm::CacheReset::Off));
            assert_eq!(s.pages_new, s.pages_allocated, "{s:?}");
            assert_eq!(s.pages_cached, 0, "{s:?}");
        }
    }
}

/// A 1 m camera move keeps every page still in range: only pages scrolled in or newly seen are
/// drawn, and the picture equals an uncached render of the same frames.
#[test]
fn clipmap_snapping_keeps_cached_pages_valid_under_camera_translation() {
    let fresh = || meshlet_renderers().into_iter().next();
    let (Some(on), Some(off)) = (fresh(), fresh()) else {
        return;
    };
    let (mut on, mut off) = (cached(on, true), cached(off, false));
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    frame(&mut on, &mut scene);
    frame(&mut on, &mut scene);
    scene.aim(
        ids.camera,
        Vec3::new(1.0, 3.0, 6.0),
        Vec3::new(1.0, 0.5, -10.0),
    );
    let (cached_image, s) = frame(&mut on, &mut scene);
    assert_eq!(
        s.cache_reset,
        Some(concordia_render::vsm::CacheReset::First),
        "no reset"
    );
    assert!(s.pages_cached > 0, "most pages kept: {s:?}");
    assert_eq!(
        s.pages_rendered_static, s.pages_new,
        "only new pages drawn: {s:?}"
    );
    assert!(s.pages_new < s.pages_allocated / 2, "{s:?}");
    frame(&mut off, &mut scene);
    let (uncached_image, _) = frame(&mut off, &mut scene);
    assert!(
        cached_image.rgba == uncached_image.rgba,
        "cached equals uncached"
    );
}

/// A turning sun clears the cache; its colour and brightness don't.
#[test]
fn sun_change_clears_the_cache_and_colour_change_does_not() {
    use concordia_render::vsm::CacheReset;
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        frame(&mut r, &mut scene);
        frame(&mut r, &mut scene);
        let mut light = scene
            .world
            .get::<DirectionalLight>(ids.sun)
            .unwrap()
            .clone();
        light.color = [1.0, 0.8, 0.6];
        light.illuminance_lux *= 0.5;
        scene.world.insert(ids.sun, light).unwrap();
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(s.pages_rendered_static, 0, "colour: {s:?}");
        let mut t = scene
            .world
            .get::<concordia_scene::builtin::Transform>(ids.sun)
            .copied()
            .unwrap();
        t.rotation = Quat::from_rotation_y(0.05) * t.rotation;
        scene.world.insert(ids.sun, t).unwrap();
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(s.cache_reset, Some(CacheReset::Light), "{s:?}");
        assert_eq!(s.pages_new, s.pages_allocated, "everything redrawn: {s:?}");
    }
}

/// A camera cut (motion history forgotten) keeps the kept pages; another view starts a page table
/// of its own (M10 10.6: it no longer clears the first view's); a scene reset clears them.
#[test]
fn camera_cut_keeps_the_cache_and_a_new_view_starts_its_own() {
    use concordia_render::vsm::CacheReset;
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let mut scene = yard(Msaa::Off, true);
        frame(&mut r, &mut scene);
        frame(&mut r, &mut scene);
        r.reset_motion_history();
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(
            (s.pages_rendered_static, s.cache_reset),
            (0, Some(CacheReset::First)),
            "{s:?}"
        );
        r.select_history(9);
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(s.cache_reset, Some(CacheReset::First), "{s:?}");
        assert_eq!(s.pages_new, s.pages_allocated, "{s:?}");
        r.select_history(0);
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(
            s.pages_rendered_static, 0,
            "the first view's pages kept: {s:?}"
        );
        r.reset_shadow_cache();
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(s.cache_reset, Some(CacheReset::Scene), "{s:?}");
        assert_eq!(s.pages_new, s.pages_allocated, "{s:?}");
    }
}

/// Renders view `view` from `eye` (looking down the yard) and returns its shadow stats.
fn view_frame(
    r: &mut Renderer,
    (scene, camera): (&mut Scene, concordia_core::id::EntityId),
    view: u64,
    eye: Vec3,
) -> concordia_render::vsm::ShadowStats {
    r.select_history(view);
    scene.aim(camera, eye, eye + Vec3::new(0.0, -2.5, -16.0));
    frame(r, scene).1
}

/// Eyes of the views in the per-view tests: the main view, a second viewport across the yard and
/// a capture from further back.
const EYES: [Vec3; 3] = [
    Vec3::new(0.0, 3.0, 6.0),
    Vec3::new(9.0, 5.0, 2.0),
    Vec3::new(-8.0, 4.0, 14.0),
];

/// Two views alternating (an editor's second viewport, M10 10.6 S8) each keep their own page
/// table over the shared pool: after each view's first frame a still scene draws no pages, as it
/// does with one view, and neither view's cache is cleared.
#[test]
fn second_view_keeps_the_first_views_cache() {
    use concordia_render::vsm::CacheReset;
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        let mut at = |r: &mut Renderer, view: u64| {
            view_frame(r, (&mut scene, ids.camera), view, EYES[view as usize])
        };
        let first = at(&mut r, 0);
        let second = at(&mut r, 1);
        assert!(
            second.pages_new > 0,
            "the second view draws its own: {second:?}"
        );
        assert_eq!(second.cache_reset, Some(CacheReset::First), "{second:?}");
        for round in 0..4 {
            for view in [0, 1] {
                let s = at(&mut r, view);
                assert_eq!(
                    (s.pages_new, s.pages_rendered_static, s.page_draws),
                    (0, 0, 0),
                    "round {round}, view {view}: {s:?}"
                );
                assert_eq!(s.pages_cached, s.pages_allocated, "{s:?}");
                assert_ne!(s.cache_reset, Some(CacheReset::View), "{s:?}");
                assert_eq!(s.view_tables, 2, "{s:?}");
            }
        }
        assert!(first.pages_allocated > 0, "{first:?}");
    }
}

/// A scene reset (`reset_shadow_cache`) clears every view's kept pages, not only one view's: each
/// view reports `CacheReset::Scene` at its next frame and redraws all its pages (M10 10.6).
#[test]
fn scene_reset_clears_every_views_cache() {
    use concordia_render::vsm::CacheReset;
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        let mut at = |r: &mut Renderer, view: u64| {
            view_frame(r, (&mut scene, ids.camera), view, EYES[view as usize])
        };
        for view in [0, 1, 0, 1] {
            at(&mut r, view);
        }
        r.reset_shadow_cache();
        for view in [0, 1] {
            let s = at(&mut r, view);
            assert_eq!(s.cache_reset, Some(CacheReset::Scene), "view {view}: {s:?}");
            assert_eq!(s.pages_new, s.pages_allocated, "view {view}: {s:?}");
        }
    }
}

/// A view taking another's table clears only that table's pages (`StoreReset::View`): the third
/// view takes view 0's table (drawn longest ago) and leaves view 1's pages in the pool (counted in
/// `pool_used`), and view 1, drawn again from its kept pages, equals an uncached render (M10 10.6).
#[test]
fn view_count_bounds_keep_the_other_views_pages() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let at = |o: &mut Oracle, scene: &mut Scene, view: u64| {
        for r in [&mut o.on, &mut o.off] {
            r.select_history(view);
        }
        let eye = EYES[view as usize];
        scene.aim(ids.camera, eye, eye + Vec3::new(0.0, -2.5, -16.0));
        o.frame(scene, &format!("view {view}"))
    };
    at(&mut o, &mut scene, 0);
    let second = at(&mut o, &mut scene, 1);
    let third = at(&mut o, &mut scene, 2);
    assert_eq!(
        third.pool_used,
        second.pages_allocated + third.pages_allocated,
        "view 0's pages freed, view 1's kept: {third:?}"
    );
    let back = at(&mut o, &mut scene, 1);
    assert_eq!(
        back.pages_rendered_static, 0,
        "view 1 kept its pages: {back:?}"
    );
}

/// A caster that moves while another view is drawn invalidates the first view's pages too (its
/// stale spheres wait for that view's next frame): with two views alternating, every frame equals
/// an uncached render of the same frames (M10 10.6).
#[test]
fn casters_moved_under_another_view_invalidate_its_pages() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let at = |o: &mut Oracle, scene: &mut Scene, view: u64, step: &str| {
        for r in [&mut o.on, &mut o.off] {
            r.select_history(view);
        }
        let eye = EYES[view as usize];
        scene.aim(ids.camera, eye, eye + Vec3::new(0.0, -2.5, -16.0));
        o.frame(scene, &format!("{step}, view {view}"))
    };
    for view in [0, 1, 0, 1] {
        at(&mut o, &mut scene, view, "warm-up");
    }
    // The box and a meshlet ball move while view 1 is drawn, then rest for the dynamic window.
    move_to(&mut scene, ids.cube, Vec3::new(3.0, 0.5, -1.0));
    move_to(&mut scene, ids.balls[1], Vec3::new(-2.0, 1.0, -6.0));
    at(&mut o, &mut scene, 1, "moved");
    let s = at(&mut o, &mut scene, 0, "moved");
    assert!(s.pages_invalidated > 0, "view 0 redraws what moved: {s:?}");
    for k in 0..concordia_render::vsm::DYNAMIC_FRAMES / 2 + 2 {
        for view in [0, 1] {
            at(&mut o, &mut scene, view, &format!("rest {k}"));
        }
    }
    for view in [0, 1] {
        let s = at(&mut o, &mut scene, view, "settled");
        assert_eq!(s.pages_rendered_static, 0, "settled, view {view}: {s:?}");
    }
}

/// `[render.vsm] views` bounds the page tables: a third view takes the least recently drawn view's
/// table (`CacheReset::View`), not the pool, so the other view keeps its pages.
#[test]
fn view_count_bounds_the_page_tables() {
    use concordia_render::vsm::CacheReset;
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        let mut at = |r: &mut Renderer, view: u64| {
            view_frame(r, (&mut scene, ids.camera), view, EYES[view as usize])
        };
        at(&mut r, 0);
        at(&mut r, 1);
        let third = at(&mut r, 2);
        assert_eq!(third.cache_reset, Some(CacheReset::View), "{third:?}");
        assert_eq!(third.pages_new, third.pages_allocated, "{third:?}");
        assert_eq!(third.view_tables, 2, "{third:?}");
        let kept = at(&mut r, 1);
        assert_eq!(
            (kept.pages_new, kept.pages_rendered_static),
            (0, 0),
            "view 1's table and pages survive: {kept:?}"
        );
        let back = at(&mut r, 0);
        assert_eq!(
            back.cache_reset,
            Some(CacheReset::View),
            "view 0 was evicted: {back:?}"
        );
        assert_eq!(back.pages_new, back.pages_allocated, "{back:?}");
        let kept = at(&mut r, 1);
        assert_eq!(
            (kept.pages_new, kept.pages_rendered_static),
            (0, 0),
            "{kept:?}"
        );
    }
}

/// Two renderers on VSM, cached and uncached, drawing the same frames (the 4.7b oracle).
struct Oracle {
    on: Renderer,
    off: Renderer,
}

impl Oracle {
    fn new() -> Option<Self> {
        let fresh = || meshlet_renderers().into_iter().next();
        Some(Self {
            on: cached(fresh()?, true),
            off: cached(fresh()?, false),
        })
    }

    /// One frame on both; the images must be identical. Returns the cached renderer's stats.
    fn frame(&mut self, scene: &mut Scene, step: &str) -> concordia_render::vsm::ShadowStats {
        let (a, s) = frame(&mut self.on, scene);
        let (b, _) = frame(&mut self.off, scene);
        if a.rgba != b.rgba {
            let diff = a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x != y).count();
            panic!("{step}: cached and uncached differ in {diff} bytes; {s:?}");
        }
        s
    }
}

fn move_to(scene: &mut Scene, id: concordia_core::id::EntityId, at: Vec3) {
    let mut t = *scene
        .world
        .get::<concordia_scene::builtin::Transform>(id)
        .unwrap();
    t.translation = at;
    scene.world.insert(id, t).unwrap();
}

/// A moved caster redraws only the pages under it: the box redraws fewer than the ground, which
/// lies under every page; once they stop, nothing is redrawn.
#[test]
fn moving_caster_invalidates_only_overlapping_pages() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    o.frame(&mut scene, "warm-up");
    o.frame(&mut scene, "warm-up");
    move_to(&mut scene, ids.cube, Vec3::new(1.3, 0.5, -2.0));
    let s = o.frame(&mut scene, "moved");
    let boxed = s.pages_invalidated;
    assert!(boxed > 0, "{s:?}");
    move_to(&mut scene, ids.ground, Vec3::new(0.0, -0.001, 0.0));
    let s = o.frame(&mut scene, "ground moved");
    assert_eq!(
        s.pages_invalidated, s.pages_allocated,
        "the ground is under every page: {s:?}"
    );
    assert!(
        boxed < s.pages_invalidated,
        "only overlapping pages: {boxed} {s:?}"
    );
    let s = o.frame(&mut scene, "still");
    assert_eq!(
        (s.pages_invalidated, s.pages_rendered_static),
        (0, 0),
        "{s:?}"
    );
}

/// An added caster and a removed one redraw the pages under them.
#[test]
fn added_and_removed_instances_invalidate_their_bounds() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    o.frame(&mut scene, "warm-up");
    o.frame(&mut scene, "warm-up");
    let stone = scene.material("stone2", lit([0.5, 0.5, 0.5]));
    let added = scene.mesh(
        "cube",
        stone,
        Vec3::new(-2.0, 0.5, -3.0),
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let s = o.frame(&mut scene, "added");
    assert!(s.pages_invalidated > 0, "{s:?}");
    scene.world.despawn(added).unwrap();
    let s = o.frame(&mut scene, "removed");
    assert!(s.pages_invalidated > 0, "{s:?}");
    scene.world.despawn(ids.balls[0]).unwrap();
    let s = o.frame(&mut scene, "removed a meshlet ball");
    assert!(s.pages_invalidated > 0, "{s:?}");
}

/// The oracle (Q9): a scripted sequence rendered cached and uncached gives identical images every
/// frame, and the cached run redraws only what each step should.
#[test]
fn cached_frames_equal_uncached() {
    use concordia_render::vsm::CacheReset;
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    o.frame(&mut scene, "warm-up");
    let s = o.frame(&mut scene, "still");
    assert_eq!(s.pages_rendered_static, 0, "still: {s:?}");
    for k in 1..=4 {
        move_to(
            &mut scene,
            ids.cube,
            Vec3::new(1.0 + 0.25 * k as f32, 0.5, -2.0),
        );
        let s = o.frame(&mut scene, &format!("slide {k}"));
        // The first move invalidates the static pages it was drawn into; then it is dynamic (4.7b).
        match k {
            1 => assert!(s.pages_invalidated > 0, "slide {k}: {s:?}"),
            _ => assert!(
                s.pages_rendered_static == 0 && s.pages_dynamic > 0,
                "slide {k}: {s:?}"
            ),
        }
    }
    move_to(&mut scene, ids.balls[1], Vec3::new(-2.0, 1.0, -6.0));
    o.frame(&mut scene, "a meshlet ball moved");
    let stone = scene.material("stone2", lit([0.5, 0.5, 0.5]));
    let added = scene.mesh(
        "cube",
        stone,
        Vec3::new(-2.0, 0.5, -3.0),
        Quat::IDENTITY,
        Vec3::ONE,
    );
    o.frame(&mut scene, "added");
    let mut r = scene
        .world
        .get::<concordia_assets::MeshRenderer>(added)
        .unwrap()
        .clone();
    r.mesh = "builtin:mesh/sphere".parse().unwrap();
    scene.world.insert(added, r.clone()).unwrap();
    let s = o.frame(&mut scene, "mesh swap");
    assert!(s.pages_invalidated > 0, "mesh swap: {s:?}");
    r.cast_shadows = false;
    scene.world.insert(added, r.clone()).unwrap();
    let s = o.frame(&mut scene, "stops casting");
    assert!(s.pages_invalidated > 0, "stops casting: {s:?}");
    r.cast_shadows = true;
    scene.world.insert(added, r).unwrap();
    o.frame(&mut scene, "casts again");
    scene.world.despawn(added).unwrap();
    o.frame(&mut scene, "removed");
    for (step, eye) in [("camera 1 m", 1.0), ("camera 20 m", 21.0)] {
        scene.aim(
            ids.camera,
            Vec3::new(eye, 3.0, 6.0),
            Vec3::new(eye, 0.5, -10.0),
        );
        let s = o.frame(&mut scene, step);
        assert_eq!(s.pages_invalidated, 0, "{step}: {s:?}");
    }
    o.on.reset_motion_history();
    o.off.reset_motion_history();
    let s = o.frame(&mut scene, "camera cut");
    assert_eq!(s.pages_rendered_static, 0, "cut: {s:?}");
    let mut t = *scene
        .world
        .get::<concordia_scene::builtin::Transform>(ids.sun)
        .unwrap();
    t.rotation = Quat::from_rotation_y(0.05) * t.rotation;
    scene.world.insert(ids.sun, t).unwrap();
    let s = o.frame(&mut scene, "sun step");
    assert_eq!(s.cache_reset, Some(CacheReset::Light), "{s:?}");
    move_to(&mut scene, ids.balls[2], Vec3::new(0.0, 400.0, -10.0));
    let s = o.frame(&mut scene, "leaves the depth range");
    assert_eq!(s.cache_reset, Some(CacheReset::DepthRange), "{s:?}");
    let s = o.frame(&mut scene, "still again");
    assert_eq!(s.pages_rendered_static, 0, "{s:?}");
}

/// Sets `id`'s mobility hint.
fn hint(scene: &mut Scene, id: concordia_core::id::EntityId, mobility: concordia_assets::Mobility) {
    let mut r = scene
        .world
        .get::<concordia_assets::MeshRenderer>(id)
        .unwrap()
        .clone();
    r.mobility = mobility;
    scene.world.insert(id, r).unwrap();
}

/// An `Auto` box that keeps moving: the first move redraws the static pages it was drawn into
/// (it becomes dynamic), later moves redraw no static page, only dynamic ones; it settles after
/// 60 still frames and its static pages are redrawn once. Every frame equals the uncached one.
#[test]
fn auto_mover_draws_only_into_dynamic_pages() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    o.frame(&mut scene, "warm-up");
    let s = o.frame(&mut scene, "still");
    assert_eq!((s.casters_dynamic, s.pages_dynamic), (0, 0), "{s:?}");
    move_to(&mut scene, ids.cube, Vec3::new(1.2, 0.5, -2.0));
    let s = o.frame(&mut scene, "starts moving");
    assert!(s.pages_invalidated > 0 && s.casters_dynamic == 1, "{s:?}");
    for k in 2..6 {
        move_to(
            &mut scene,
            ids.cube,
            Vec3::new(1.0 + 0.2 * k as f32, 0.5, -2.0),
        );
        let s = o.frame(&mut scene, &format!("moving {k}"));
        assert_eq!(s.pages_rendered_static, 0, "moving {k}: {s:?}");
        assert!(s.pages_dynamic > 0, "moving {k}: {s:?}");
    }
    // Dynamic until 60 frames after its last move (the 4th move above): 59 more frames.
    for k in 0..59 {
        let s = o.frame(&mut scene, &format!("still {k}"));
        assert_eq!(s.casters_dynamic, 1, "still {k}: {s:?}");
    }
    let s = o.frame(&mut scene, "settles");
    assert_eq!(s.casters_dynamic, 0, "{s:?}");
    assert!(
        s.pages_invalidated > 0,
        "its static pages redrawn once: {s:?}"
    );
    let s = o.frame(&mut scene, "static again");
    assert_eq!(s.pages_rendered_static, 0, "{s:?}");
}

/// `Movable` is dynamic from its first frame: its moves never redraw a static page.
#[test]
fn movable_hint_is_dynamic_from_the_first_frame() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    hint(&mut scene, ids.cube, concordia_assets::Mobility::Movable);
    o.frame(&mut scene, "warm-up");
    let s = o.frame(&mut scene, "still");
    assert_eq!(s.casters_dynamic, 1, "{s:?}");
    assert!(s.pages_dynamic > 0, "{s:?}");
    for k in 1..4 {
        move_to(
            &mut scene,
            ids.cube,
            Vec3::new(1.0 + 0.25 * k as f32, 0.5, -2.0),
        );
        let s = o.frame(&mut scene, &format!("moved {k}"));
        assert_eq!(s.pages_rendered_static, 0, "moved {k}: {s:?}");
    }
}

/// `Static` stays static when it moves: each move redraws its static pages, and it is reported.
#[test]
fn static_hint_that_moves_invalidates_and_is_reported() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    hint(&mut scene, ids.cube, concordia_assets::Mobility::Static);
    o.frame(&mut scene, "warm-up");
    o.frame(&mut scene, "still");
    for k in 1..4 {
        move_to(
            &mut scene,
            ids.cube,
            Vec3::new(1.0 + 0.25 * k as f32, 0.5, -2.0),
        );
        let s = o.frame(&mut scene, &format!("moved {k}"));
        assert!(s.pages_invalidated > 0, "moved {k}: {s:?}");
        assert_eq!(
            (s.casters_dynamic, s.static_hint_moved),
            (0, 1),
            "moved {k}: {s:?}"
        );
    }
    let s = o.frame(&mut scene, "still again");
    assert_eq!(s.static_hint_moved, 0, "{s:?}");
}

/// With a pool too small for dynamic pages, movers draw into the static pages, which are redrawn
/// clean the next frame: never a missing or stale shadow.
#[test]
fn dynamic_fallback_without_room_has_no_missing_shadows() {
    let fresh = |cache: bool| {
        let mut r = meshlet_renderers().into_iter().next()?;
        r.set_shadows(ShadowTechnique::vsm);
        let pool_pages = 64;
        r.set_vsm_settings(concordia_render::vsm::VsmSettings {
            cache,
            pool_pages,
            // Finer levels: more pages than the smallest pool holds.
            resolution_bias: -3.0,
            ..Default::default()
        })
        .unwrap();
        Some(r)
    };
    let (Some(on), Some(off)) = (fresh(true), fresh(false)) else {
        return;
    };
    let mut o = Oracle { on, off };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    hint(&mut scene, ids.cube, concordia_assets::Mobility::Movable);
    let mut fell_back = 0;
    for k in 0..4 {
        move_to(
            &mut scene,
            ids.cube,
            Vec3::new(1.0 + 0.25 * k as f32, 0.5, -2.0),
        );
        let s = o.frame(&mut scene, &format!("frame {k}"));
        fell_back += s.pages_dynamic_fallback;
    }
    assert!(fell_back > 0, "the pool really ran out of dynamic pages");
}

/// A page's state as the `vsm_cache` view tints it (4.7b): the view divided by the lit image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tint {
    /// Green: kept from an earlier frame.
    Kept,
    /// Yellow: new this frame.
    New,
    /// Red: redrawn because a caster under it changed.
    Invalidated,
    /// Blue: has a dynamic page this frame.
    Dynamic,
}

/// How many pixels of `cache` (the `vsm_cache` view) show each tint, against `lit` (the same frame
/// lit); pixels too dark to tell are skipped.
fn tints(cache: &Image, lit: &Image) -> std::collections::BTreeMap<Tint, usize> {
    let mut out = std::collections::BTreeMap::new();
    for (c, l) in cache.rgba.chunks(4).zip(lit.rgba.chunks(4)) {
        if l[..3].iter().any(|v| *v < 40) {
            continue;
        }
        let t: Vec<f32> = (0..3).map(|i| f32::from(c[i]) / f32::from(l[i])).collect();
        let m = t.iter().copied().fold(0.0f32, f32::max);
        let [r, g, b] = [t[0] / m, t[1] / m, t[2] / m];
        let tint = match (r > 0.75, g > 0.75, b > 0.75) {
            (false, true, false) => Tint::Kept,
            (true, true, false) if b < 0.4 => Tint::New,
            (true, false, false) => Tint::Invalidated,
            (false, false, true) => Tint::Dynamic,
            _ => continue,
        };
        *out.entry(tint).or_default() += 1;
    }
    out
}

/// The `vsm_cache` view (4.7b, Q8): yellow for pages new this frame, green for kept ones, red for
/// pages redrawn because a caster under them changed, blue for pages with a dynamic page.
#[test]
fn vsm_cache_view_shows_new_kept_invalidated_and_dynamic_pages() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let shot = |o: &mut Oracle, scene: &mut Scene| {
        let cache = scene.render_mode(&mut o.on, SIZE.0, SIZE.1, ViewMode::vsm_cache);
        let lit = scene.render_mode(&mut o.off, SIZE.0, SIZE.1, ViewMode::lit);
        tints(&cache, &lit)
    };
    let first = shot(&mut o, &mut scene);
    let share = |t: &std::collections::BTreeMap<Tint, usize>, k| {
        t.get(&k).copied().unwrap_or(0) as f32 / t.values().sum::<usize>().max(1) as f32
    };
    assert!(
        share(&first, Tint::New) > 0.9,
        "first frame, all new: {first:?}"
    );
    let still = shot(&mut o, &mut scene);
    assert!(
        share(&still, Tint::Kept) > 0.9,
        "still, all kept: {still:?}"
    );
    move_to(&mut scene, ids.cube, Vec3::new(1.3, 0.5, -2.0));
    let moved = shot(&mut o, &mut scene);
    assert!(
        share(&moved, Tint::Invalidated) > 0.02,
        "it starts moving: {moved:?}"
    );
    move_to(&mut scene, ids.cube, Vec3::new(1.6, 0.5, -2.0));
    let moving = shot(&mut o, &mut scene);
    assert!(
        share(&moving, Tint::Dynamic) > 0.02,
        "it keeps moving: {moving:?}"
    );
    assert_eq!(share(&moving, Tint::Invalidated), 0.0, "{moving:?}");
}

/// A renderer on VSM with the cache `on`, `pool_pages` and finer levels (bias −4), so the yard asks
/// for thousands of pages.
fn fine(pool_pages: u32, cache: bool) -> Option<Renderer> {
    let mut r = meshlet_renderers().into_iter().next()?;
    r.set_shadows(ShadowTechnique::vsm);
    let settings = concordia_render::vsm::VsmSettings {
        cache,
        pool_pages,
        resolution_bias: -4.0,
        ..Default::default()
    };
    r.set_vsm_settings(settings).unwrap();
    Some(r)
}

/// Whether `mask` (the `shadow_mask` view) is shadowed at (`x`, `y`).
fn shadowed(mask: &Image, x: u32, y: u32) -> bool {
    common::pixel(mask, x, y)[0] < 128
}

/// The pool shrunk 8× (Q10): requests beyond it fall back to coarser levels, never to "lit". Every
/// pixel shadowed in the full pool's mask, eroded by 2 pixels, is shadowed in the starved one, while
/// the camera moves; and the starved run's cached and uncached frames are equal.
#[test]
fn physical_pool_exhaustion_degrades_to_coarser_level_not_artifacts() {
    let (Some(mut full), Some(mut starved), Some(mut reference)) =
        (fine(4096, true), fine(512, true), fine(512, false))
    else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let mut starved_pages = 0;
    for (k, x) in [0.0f32, 0.0, 0.5, 1.0].into_iter().enumerate() {
        scene.aim(ids.camera, Vec3::new(x, 3.0, 6.0), Vec3::new(x, 0.5, -10.0));
        let shot = |r: &mut Renderer, scene: &mut Scene| {
            scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::shadow_mask)
        };
        let want = shot(&mut full, &mut scene);
        let got = shot(&mut starved, &mut scene);
        let s = starved.stats().shadows;
        starved_pages += s.pages_starved;
        let uncached = shot(&mut reference, &mut scene);
        assert!(
            got.rgba == uncached.rgba,
            "frame {k}: starved cached equals uncached"
        );
        let mut leaks = 0;
        for y in 2..SIZE.1 - 2 {
            for x in 2..SIZE.0 - 2 {
                let core =
                    (y - 2..=y + 2).all(|yy| (x - 2..=x + 2).all(|xx| shadowed(&want, xx, yy)));
                if core && !shadowed(&got, x, y) {
                    leaks += 1;
                }
            }
        }
        assert_eq!(
            leaks, 0,
            "frame {k}: lit pixels inside the full pool's shadows; {s:?}"
        );
    }
    assert!(starved_pages > 0, "the pool really starved");
}

/// Errors of a moving shadow under TAA: a run's mean error per pixel (summed over RGB, 0–765)
/// against the converged image, along the shadow's whole swept path and along its trail.
#[derive(Debug, Clone, Copy)]
struct Trail {
    /// The whole path, 4 frames after the box stops, and a control run's (the box at its end all
    /// along).
    path: (f32, f32),
    /// The path away from where the box stopped (the trail proper), and the control's.
    trail: (f32, f32),
}

/// How far (pixels) from the box's final silhouette and shadow the trail starts: about two frames
/// of its motion, the floor it uncovered last, whose history restarts.
const NEAR_END: i32 = 8;

/// The pixels where `a` and `b` differ (the shadow mask's red), grown by `grow` pixels.
fn differing(a: &Image, b: &Image, grow: i32) -> Vec<bool> {
    let (w, h) = (a.width as i32, a.height as i32);
    let at = |x: i32, y: i32| (y * w + x) as usize * 4;
    let mut out = vec![false; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            if a.rgba[at(x, y)] == b.rgba[at(x, y)] {
                continue;
            }
            for (dx, dy) in (-grow..=grow).flat_map(|dy| (-grow..=grow).map(move |dx| (dx, dy))) {
                let (u, v) = (x + dx, y + dy);
                if (0..w).contains(&u) && (0..h).contains(&v) {
                    out[(v * w + u) as usize] = true;
                }
            }
        }
    }
    out
}

/// A box slides over the floor for 12 frames and stops; the TAA frame 4 frames later against the
/// converged image (M4 4.7b's measurement), under `technique`, with the resolve's default switches
/// (`still_rejection` true) or with still rejection off.
fn trailing_error(technique: ShadowTechnique, still_rejection: bool) -> Option<Trail> {
    use concordia_render::temporal::{Temporal, TemporalBackend, TemporalSwitches};
    let fresh = |temporal: bool| {
        let mut r = meshlet_renderers().into_iter().next()?;
        r.set_shadows(technique);
        // On: the defaults as shipped (still rejection is on by default); off: only it switched off.
        r.set_temporal_switches(match still_rejection {
            true => TemporalSwitches::default(),
            false => TemporalSwitches {
                still_rejection: false,
                ..Default::default()
            },
        });
        if temporal {
            r.set_temporal(Temporal {
                backend: TemporalBackend::own,
                ..Temporal::default()
            });
        }
        Some(r)
    };
    let (mut taa, mut control, mut converged, mut plain) =
        (fresh(true)?, fresh(true)?, fresh(true)?, fresh(false)?);
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let start = Vec3::new(-1.0, 0.5, -2.0);
    let end = Vec3::new(2.0, 0.5, -2.0);
    let mut mask = |scene: &mut Scene, at| {
        move_to(scene, ids.cube, at);
        scene.render_mode(&mut plain, SIZE.0, SIZE.1, ViewMode::shadow_mask)
    };
    let away = mask(&mut scene, Vec3::new(0.0, 0.5, 100.0));
    let at_start = mask(&mut scene, start);
    let at_end = mask(&mut scene, end);
    let path: Vec<usize> = (0..(SIZE.0 * SIZE.1) as usize)
        .filter(|i| at_start.rgba[i * 4] != at_end.rgba[i * 4])
        .collect();
    assert!(path.len() > 50, "the shadow moves: {}", path.len());
    let near_end = differing(&at_end, &away, NEAR_END);
    let trail: Vec<usize> = path.iter().copied().filter(|&i| !near_end[i]).collect();
    assert!(
        trail.len() > 20,
        "the trail is away from the end: {}",
        trail.len()
    );
    for _ in 0..32 {
        scene.render(&mut converged, SIZE.0, SIZE.1);
    }
    let truth = scene.render(&mut converged, SIZE.0, SIZE.1);
    let frames = 12 + 4;
    let mut still = None;
    for _ in 0..=frames {
        still = Some(scene.render(&mut control, SIZE.0, SIZE.1));
    }
    let mut moved = None;
    for k in 0..=frames {
        let at = start + (end - start) * (k.min(12) as f32 / 12.0);
        move_to(&mut scene, ids.cube, at);
        moved = Some(scene.render(&mut taa, SIZE.0, SIZE.1));
    }
    let error = |image: &Image, pixels: &[usize]| -> f32 {
        pixels
            .iter()
            .map(|i| {
                (0..3)
                    .map(|c| f32::from(image.rgba[i * 4 + c].abs_diff(truth.rgba[i * 4 + c])))
                    .sum::<f32>()
            })
            .sum::<f32>()
            / pixels.len() as f32
    };
    let (moved, still) = (moved?, still?);
    Some(Trail {
        path: (error(&moved, &path), error(&still, &path)),
        trail: (error(&moved, &trail), error(&still, &trail)),
    })
}

/// `concordia_tests::known_gap` (the tests crate isn't a dependency): the swept path's known gap.
#[path = "../../../tests/src/known_gap.rs"]
#[allow(dead_code)]
mod known_gap;

/// The swept path's bar (S7: the error within 3 × the control's, judged as error − 3 × control
/// ≤ 0) and its known gaps (`tests/golden/m4_reference/m10_taa_trail_gaps.ron`), on `backend`:
/// `Ok` with a line for the log, or why it fails.
fn judge_path(
    backend: &str,
    technique: &str,
    (error, control): (f32, f32),
) -> Result<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/m4_reference/m10_taa_trail_gaps.ron"
    );
    let gaps = known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap())?;
    let bar = gaps.bar("swept_path")?;
    let gap = bar.on_backend(backend).get(technique);
    known_gap::judge(
        technique,
        error - 3.0 * control,
        bar.limit,
        gap,
        gaps.margin,
    )
}

/// A moving shadow leaves no trail under TAA (M10 S7, 10.5): a box slides over the floor and stops;
/// 4 frames later, with CSM and with virtual shadow maps:
/// - the trail (the swept path away from where the box stopped) is within 1 of the control run's
///   error (the box at its end all along; per pixel, RGB summed, 0–765), and with the resolve's
///   still rejection off it is back (over 5);
/// - the whole path is within 3 × the control's, or within its known gap: where the box stopped,
///   its own edges and the floor it uncovered last restart their history and have only 4 frames
///   of samples (M7 7.0g);
/// - VSM ghosts no more than CSM (Q14: at most 1.1 × CSM's, +1).
///
/// Before 10.5 the path measured about 21 (CSM 22.5, VSM 21.0) against a control's 0.5 (4.7b).
#[test]
fn moving_shadow_does_not_ghost_under_taa() {
    let Some(backend) = meshlet_renderers()
        .into_iter()
        .next()
        .map(|r| r.device().caps().backend)
    else {
        return;
    };
    let (Some(vsm), Some(csm), Some(off)) = (
        trailing_error(ShadowTechnique::vsm, true),
        trailing_error(ShadowTechnique::csm, true),
        trailing_error(ShadowTechnique::csm, false),
    ) else {
        return;
    };
    println!("vsm {vsm:?}\ncsm {csm:?}\ncsm without still rejection {off:?}");
    let mut failures = Vec::new();
    for (name, t) in [("csm", csm), ("vsm", vsm)] {
        let (error, control) = t.trail;
        if error > control + 1.0 {
            failures.push(format!(
                "{name}: the trail {error} against the control's {control}"
            ));
        }
        match judge_path(backend.as_str(), name, t.path) {
            Ok(note) => println!("swept path {note}"),
            Err(e) => failures.push(format!("swept path {e}")),
        }
    }
    if off.trail.0 <= 5.0 {
        failures.push(format!(
            "the companion: no trail without still rejection {off:?}"
        ));
    }
    if vsm.path.0 > csm.path.0 * 1.1 + 1.0 {
        failures.push(format!("vsm {vsm:?} vs csm {csm:?}"));
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Regression goldens of the cache (4.7b, `tests/golden/m4_vsm/`): the still yard's kept pages
/// (green), the yard while the box moves (blue around it, red where it left on the first move),
/// and the page levels with the pool starved (magenta where pixels fell back to a coarser level).
#[test]
fn vsm_cache_goldens() {
    let Some(r) = meshlet_renderers().into_iter().next() else {
        return;
    };
    let mut r = cached(r, true);
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let shot = |r: &mut Renderer, scene: &mut Scene, mode| scene.render_mode(r, 640, 360, mode);
    shot(&mut r, &mut scene, ViewMode::vsm_cache);
    let still = shot(&mut r, &mut scene, ViewMode::vsm_cache);
    move_to(&mut scene, ids.cube, Vec3::new(1.3, 0.5, -2.0));
    let started = shot(&mut r, &mut scene, ViewMode::vsm_cache);
    move_to(&mut scene, ids.cube, Vec3::new(1.6, 0.5, -2.0));
    let moving = shot(&mut r, &mut scene, ViewMode::vsm_cache);
    let Some(mut starved) = fine(512, true) else {
        return;
    };
    shot(&mut starved, &mut scene, ViewMode::vsm_levels);
    let levels = shot(&mut starved, &mut scene, ViewMode::vsm_levels);
    common::assert_goldens_in(
        "m4_vsm",
        &[
            ("yard_cache_still", &still),
            ("yard_cache_starts_moving", &started),
            ("yard_cache_moving", &moving),
            ("yard_levels_starved", &levels),
        ],
    );
}

/// Review footage of the cache (4.7b; not a check; runs only with CONCORDIA_REVIEW_FRAMES=<dir>):
/// raw RGBA frames at 640 × 360 of a box crossing the yard (lit and the cache view), the camera
/// translating, the sun turning (the cache view), the pool starved while the camera moves (the
/// levels view), and the box crossing under TAA and without it.
#[test]
fn vsm_cache_review_frames() {
    let Ok(dir) = std::env::var("CONCORDIA_REVIEW_FRAMES") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let frames = 48;
    let write =
        |name: &str, raw: Vec<u8>| std::fs::write(dir.join(format!("{name}.rgba")), raw).unwrap();
    let box_at = |i: u32| Vec3::new(-3.0 + 6.0 * i as f32 / frames as f32, 0.5, -2.0);
    for mode in [ViewMode::lit, ViewMode::vsm_cache] {
        let Some(r) = meshlet_renderers().into_iter().next() else {
            return;
        };
        let mut r = cached(r, true);
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        let mut raw = Vec::new();
        for i in 0..frames + 12 {
            move_to(&mut scene, ids.cube, box_at(i.min(frames)));
            raw.extend(scene.render_mode(&mut r, 640, 360, mode).rgba);
        }
        write(&format!("cross_{mode:?}"), raw);
    }
    let Some(r) = meshlet_renderers().into_iter().next() else {
        return;
    };
    let mut r = cached(r, true);
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let mut raw = Vec::new();
    for i in 0..frames {
        let x = -2.0 + 4.0 * i as f32 / frames as f32;
        scene.aim(ids.camera, Vec3::new(x, 3.0, 6.0), Vec3::new(x, 0.5, -10.0));
        raw.extend(
            scene
                .render_mode(&mut r, 640, 360, ViewMode::vsm_cache)
                .rgba,
        );
    }
    write("camera_vsm_cache", raw);
    let mut raw = Vec::new();
    for _ in 0..frames {
        let mut t = *scene
            .world
            .get::<concordia_scene::builtin::Transform>(ids.sun)
            .unwrap();
        t.rotation = Quat::from_rotation_y(0.01) * t.rotation;
        scene.world.insert(ids.sun, t).unwrap();
        raw.extend(
            scene
                .render_mode(&mut r, 640, 360, ViewMode::vsm_cache)
                .rgba,
        );
    }
    write("sun_vsm_cache", raw);
    let Some(mut starved) = fine(512, true) else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    let mut raw = Vec::new();
    for i in 0..frames {
        let x = -2.0 + 4.0 * i as f32 / frames as f32;
        scene.aim(ids.camera, Vec3::new(x, 3.0, 6.0), Vec3::new(x, 0.5, -10.0));
        raw.extend(
            scene
                .render_mode(&mut starved, 640, 360, ViewMode::vsm_levels)
                .rgba,
        );
    }
    write("starved_vsm_levels", raw);
    for temporal in [true, false] {
        use concordia_render::temporal::{Temporal, TemporalBackend};
        let Some(r) = meshlet_renderers().into_iter().next() else {
            return;
        };
        let mut r = cached(r, true);
        if temporal {
            r.set_temporal(Temporal {
                backend: TemporalBackend::own,
                ..Temporal::default()
            });
        }
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        let mut raw = Vec::new();
        for i in 0..frames + 12 {
            move_to(&mut scene, ids.cube, box_at(i.min(frames)));
            raw.extend(scene.render(&mut r, 640, 360).rgba);
        }
        write(&format!("cross_taa_{temporal}"), raw);
    }
}

/// Adds a point light at `at` with `shadows`; its entity.
fn point(
    scene: &mut Scene,
    at: Vec3,
    shadows: Option<concordia_render_types::LocalShadowSettings>,
) -> concordia_core::id::EntityId {
    let id = scene.entity(at, Quat::IDENTITY, Vec3::ONE);
    // Bright enough to show at the yard's sunlit exposure (EV 14).
    let light = concordia_render_types::PointLight {
        intensity_lumens: 1_000_000.0,
        range: 12.0,
        shadows,
        ..Default::default()
    };
    scene.world.insert(id, light).unwrap();
    id
}

/// Unshadowed spot and point lights (the default; spell lights) cost no shadow pages (4.7c).
#[test]
fn unshadowed_lights_cost_no_pages() {
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let mut scene = yard(Msaa::Off, true);
        for k in 0..8 {
            point(
                &mut scene,
                Vec3::new(-6.0 + 2.0 * k as f32, 1.5, -3.0),
                None,
            );
        }
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(
            (s.local_lights_shadowed, s.local_pages_requested),
            (0, 0),
            "{s:?}"
        );
    }
}

/// A shadowed point light marks pages of its own, also with no sun at all; VSM runs for it.
#[test]
fn shadowed_local_lights_mark_their_pages() {
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
        point(
            &mut scene,
            Vec3::new(0.0, 2.5, -3.0),
            Some(Default::default()),
        );
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(s.local_lights_shadowed, 1, "{s:?}");
        assert!(s.local_pages_requested > 0, "{s:?}");
        assert_eq!(s.local_pages_allocated, s.local_pages_requested, "{s:?}");
        assert!(
            s.pages_requested > s.local_pages_requested,
            "the sun's pages too: {s:?}"
        );
        scene.world.despawn(ids.sun).unwrap();
        let (_, s) = frame(&mut r, &mut scene);
        assert_eq!(s.technique, ShadowTechnique::vsm, "{s:?}");
        assert!(s.local_pages_requested > 0, "{s:?}");
        assert_eq!(
            s.pages_requested, s.local_pages_requested,
            "no sun, no sun pages: {s:?}"
        );
    }
}

/// Luma of `image` at (`x`, `y`).
fn luma(image: &Image, x: u32, y: u32) -> f32 {
    let [r, g, b, _] = common::pixel(image, x, y);
    0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)
}

/// A shadowed point light (4.7c), with no sun: the ground behind the box (from the light) is darker
/// than with an unshadowed light, and the ground beside it is not.
#[test]
fn local_lights_cast_shadows_under_vsm() {
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let shot = |r: &mut Renderer, shadows| {
            let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
            scene.world.despawn(ids.sun).unwrap();
            point(&mut scene, Vec3::new(1.0, 3.0, -2.0), shadows);
            scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::lit)
        };
        let lit = shot(&mut r, None);
        let shadowed = shot(&mut r, Some(Default::default()));
        let s = r.stats().shadows;
        assert!(s.local_pages_allocated > 0, "{s:?}");
        let darker = lit
            .rgba
            .chunks(4)
            .zip(shadowed.rgba.chunks(4))
            .filter(|(a, b)| u32::from(a[1]) > u32::from(b[1]) + 20)
            .count();
        let total = (SIZE.0 * SIZE.1) as usize;
        assert!(
            darker > 50 && darker < total / 4,
            "shadowed pixels: {darker} of {total}; {s:?}"
        );
        let _ = luma(&lit, 0, 0);
    }
}

/// The oracle with local lights (4.7c): a box moving under a shadowed point light, the light
/// moving, a spot light arriving and a light leaving; cached frames equal uncached ones.
#[test]
fn local_cached_frames_equal_uncached() {
    let Some(mut o) = Oracle::new() else {
        return;
    };
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    point(
        &mut scene,
        Vec3::new(1.0, 3.0, -2.0),
        Some(Default::default()),
    );
    o.frame(&mut scene, "warm-up");
    let s = o.frame(&mut scene, "still");
    assert_eq!(s.pages_rendered_static, 0, "{s:?}");
    move_to(&mut scene, ids.cube, Vec3::new(1.5, 0.5, -2.0));
    o.frame(&mut scene, "box moved");
    move_to(&mut scene, ids.cube, Vec3::new(2.0, 0.5, -2.0));
    o.frame(&mut scene, "box moving");
    let spot = scene.entity(
        Vec3::new(-2.0, 4.0, -4.0),
        Quat::from_rotation_x(-1.2),
        Vec3::ONE,
    );
    let light = concordia_render_types::SpotLight {
        intensity_lumens: 1_000_000.0,
        range: 12.0,
        outer_angle: 0.6,
        inner_angle: 0.4,
        shadows: Some(Default::default()),
        ..Default::default()
    };
    scene.world.insert(spot, light).unwrap();
    let s = o.frame(&mut scene, "a spot light arrives");
    assert_eq!(s.local_lights_shadowed, 2, "{s:?}");
    move_to(&mut scene, spot, Vec3::new(-1.5, 4.0, -4.0));
    o.frame(&mut scene, "the spot moves");
    scene.world.despawn(spot).unwrap();
    let s = o.frame(&mut scene, "the spot leaves");
    assert_eq!(s.local_lights_shadowed, 1, "{s:?}");
    let s = o.frame(&mut scene, "still again");
    assert_eq!(s.pages_rendered_static, 0, "{s:?}");
}

/// Pixels of `mask` (the `shadow_mask` view) in the penumbra (neither lit nor shadowed), in
/// column `x` between rows `y0` and `y1`.
fn penumbra_in_column(mask: &Image, x: u32, (y0, y1): (u32, u32)) -> usize {
    (y0..y1)
        .filter(|y| {
            let v = common::pixel(mask, x, *y)[0];
            v > 25 && v < 230
        })
        .count()
}

/// A tall thin pole on the ground and a sun of `angular_radius` from the side, seen straight down
/// (orthographic): its shadow runs along +x from the pole's foot.
fn pole_scene(angular_radius: f32) -> Scene {
    let mut scene = Scene::new();
    let grey = scene.material("grey", lit([0.6, 0.6, 0.6]));
    scene.mesh(
        "plane",
        grey.clone(),
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::new(40.0, 1.0, 40.0),
    );
    scene.mesh(
        "cube",
        grey,
        Vec3::new(0.0, 3.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(0.1, 6.0, 0.1),
    );
    let sun = scene.sun(Vec3::new(1.0, -1.0, 0.0), 50_000.0);
    let mut light = scene.world.get::<DirectionalLight>(sun).unwrap().clone();
    light.shadows = Some(Default::default());
    light.angular_radius = angular_radius;
    scene.world.insert(sun, light).unwrap();
    scene.camera(
        Vec3::new(3.0, 20.0, 0.001),
        Vec3::new(3.0, 0.0, 0.0),
        Camera {
            exposure_ev100: 14.0,
            msaa: Msaa::Off,
            projection: concordia_render::Projection::Orthographic {
                height: 4.5,
                near: 0.1,
                far: 100.0,
            },
            ..Camera::reference()
        },
    );
    scene
}

/// A sized sun (M4 4.7d) gives the pole's shadow a penumbra that widens away from its foot
/// (contact hardening); a hard sun's shadow has almost none anywhere.
#[test]
fn soft_shadows_contact_harden() {
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let shot = |r: &mut Renderer, radius| {
            let mut scene = pole_scene(radius);
            scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::shadow_mask);
            scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::shadow_mask)
        };
        let column = |x_m: f32| ((x_m - 3.0) / 8.0 * SIZE.0 as f32 + SIZE.0 as f32 / 2.0) as u32;
        let rows = (SIZE.1 / 2 - 40, SIZE.1 / 2 + 40);
        let hard = shot(&mut r, 0.0);
        let soft = shot(&mut r, 0.06);
        let (near, far) = (column(0.6), column(5.5));
        let hard_far = penumbra_in_column(&hard, far, rows);
        let (soft_near, soft_far) = (
            penumbra_in_column(&soft, near, rows),
            penumbra_in_column(&soft, far, rows),
        );
        println!("penumbra: hard far {hard_far}; soft near {soft_near}, far {soft_far}");
        assert!(hard_far <= 3, "a hard sun: {hard_far}");
        assert!(
            soft_far > soft_near + 3,
            "contact hardening: near {soft_near}, far {soft_far}"
        );
        assert!(
            soft_far > hard_far + 4,
            "softer than the hard sun: {soft_far} vs {hard_far}"
        );
    }
}

/// A sized point light softens its shadow too (4.7d): the box's shadow from a 0.3 m sphere has
/// more penumbra than from a point.
#[test]
fn sized_local_lights_soften_their_shadows() {
    for r in meshlet_renderers() {
        let mut r = cached(r, true);
        let shot = |r: &mut Renderer, radius: f32| {
            let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
            scene.world.despawn(ids.sun).unwrap();
            let id = scene.entity(Vec3::new(1.0, 3.0, -2.0), Quat::IDENTITY, Vec3::ONE);
            let light = concordia_render_types::PointLight {
                intensity_lumens: 1_000_000.0,
                range: 12.0,
                shadows: Some(Default::default()),
                source_radius: radius,
                ..Default::default()
            };
            scene.world.insert(id, light).unwrap();
            scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::lit);
            scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::lit)
        };
        let (hard, soft) = (shot(&mut r, 0.0), shot(&mut r, 0.3));
        let differ = hard
            .rgba
            .chunks(4)
            .zip(soft.rgba.chunks(4))
            .filter(|(a, b)| a[1].abs_diff(b[1]) > 8)
            .count();
        assert!(
            differ > 30,
            "the sphere softens the shadow: {differ} pixels changed"
        );
    }
}

/// The log records `ring` holds with `message`.
fn logged(
    ring: &concordia_core::log::LogRing,
    message: &str,
) -> Vec<concordia_core::log::LogRecord> {
    ring.tail(None)
        .into_iter()
        .filter(|r| r.message.contains(message))
        .collect()
}

/// A ring of this thread's log records (the renderer logs on the calling thread).
fn log_ring() -> (
    std::sync::Arc<concordia_core::log::LogRing>,
    tracing::subscriber::DefaultGuard,
) {
    let ring = std::sync::Arc::new(concordia_core::log::LogRing::new(
        std::num::NonZeroUsize::new(256).unwrap(),
    ));
    let subscriber = tracing_subscriber::layer::SubscriberExt::with(
        tracing_subscriber::registry(),
        ring.layer(),
    );
    (ring, tracing::subscriber::set_default(subscriber))
}

/// S2 (M10 10.0): where `vsm` falls back to CSM, which shadows only the sun, the shadowed spot and
/// point lights left unshadowed are counted in `render.stats.shadows` and logged once, with the
/// reason and the lights; asking for `csm` is no fallback and counts none.
#[test]
fn csm_fallback_reports_unshadowed_local_lights() {
    let (ring, _guard) = log_ring();
    let mask = concordia_rhi::CapsMask {
        fragment_atomics: true,
        ..Default::default()
    };
    let Some(mut r) = common::renderer_masked(&mask) else {
        return;
    };
    let mut scene = yard(Msaa::Off, true);
    let shadowed = [
        point(
            &mut scene,
            Vec3::new(-2.0, 2.5, -3.0),
            Some(Default::default()),
        ),
        point(
            &mut scene,
            Vec3::new(2.0, 2.5, -3.0),
            Some(Default::default()),
        ),
    ];
    point(&mut scene, Vec3::new(0.0, 2.5, -6.0), None);
    render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
    let s = r.stats().shadows;
    assert_eq!(s.technique, ShadowTechnique::csm, "{s:?}");
    assert_eq!(s.local_lights_unshadowed_by_fallback, 2, "{s:?}");
    let records = logged(&ring, "render unshadowed under the CSM fallback");
    assert_eq!(records.len(), 1, "logged once over two frames: {records:?}");
    let fields = &records[0].fields;
    assert!(fields["reason"].contains("atomics"), "{fields:?}");
    for id in shadowed {
        assert!(
            fields["lights"].contains(&id.to_string()),
            "{id}: {fields:?}"
        );
    }
    render(&mut r, &mut scene, ShadowTechnique::csm, ViewMode::lit);
    let s = r.stats().shadows;
    assert_eq!(s.local_lights_unshadowed_by_fallback, 0, "{s:?}");
}

/// More page draws than the first lists hold: the lists grow and the cached pages are redrawn, so
/// no caster's shadow stays missing.
#[test]
fn page_draws_beyond_their_room_are_redrawn() {
    for mut r in meshlet_renderers() {
        r.set_shadows(ShadowTechnique::vsm);
        let settings = concordia_render::vsm::VsmSettings {
            pool_pages: 64,
            ..Default::default()
        };
        r.set_vsm_settings(settings).unwrap();
        let mut scene = yard(Msaa::Off, true);
        let stone = scene.material("pebble", lit([0.5, 0.5, 0.5]));
        let pebble = scene
            .assets
            .insert_mesh("pebble", concordia_assets::shapes::cube([0.1; 3]));
        for i in 0..4000 {
            let at = Vec3::new((i % 20) as f32 * 0.01, 0.5, (i / 20) as f32 * 0.001);
            let id = scene.entity(at, Quat::IDENTITY, Vec3::ONE);
            let renderer = concordia_assets::MeshRenderer {
                mesh: pebble.clone(),
                material: stone.clone(),
                cast_shadows: true,
                ..Default::default()
            };
            scene.world.insert(id, renderer).unwrap();
        }
        for _ in 0..2 {
            render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
        }
        let s = r.stats().shadows;
        assert_eq!(s.page_draws_dropped, 0, "{s:?}");
        assert_eq!(
            s.cache_reset,
            Some(concordia_render::vsm::CacheReset::Overflow),
            "{s:?}"
        );
    }
}

/// Shadowed lights beyond `[render.vsm] max_local_lights` are counted (4.7c) and logged once
/// (M10 10.0, gate item 6: no silent loss).
#[test]
fn lights_beyond_max_local_lights_are_logged_once() {
    let (ring, _guard) = log_ring();
    let Some(mut r) = meshlet_renderers().into_iter().next() else {
        return;
    };
    r.set_shadows(ShadowTechnique::vsm);
    let settings = concordia_render::vsm::VsmSettings {
        max_local_lights: 1,
        ..Default::default()
    };
    r.set_vsm_settings(settings).unwrap();
    let mut scene = yard(Msaa::Off, true);
    for x in [-2.0, 0.0, 2.0] {
        point(
            &mut scene,
            Vec3::new(x, 2.5, -3.0),
            Some(Default::default()),
        );
    }
    render(&mut r, &mut scene, ShadowTechnique::vsm, ViewMode::lit);
    let s = r.stats().shadows;
    assert_eq!(
        (s.local_lights_shadowed, s.local_lights_dropped),
        (1, 2),
        "{s:?}"
    );
    let records = logged(&ring, "beyond max_local_lights");
    assert_eq!(records.len(), 1, "logged once over two frames: {records:?}");
    assert_eq!(records[0].fields["dropped"], "2", "{records:?}");
}

/// The yard held still for `frames` frames under the own TAA from a fresh history (as a settled
/// capture is), with `technique` and still rejection on (the default) or off.
fn settled_yard(technique: ShadowTechnique, still_rejection: bool, frames: u32) -> Option<Image> {
    use concordia_render::temporal::{Temporal, TemporalBackend, TemporalSwitches};
    let mut r = meshlet_renderers().into_iter().next()?;
    r.set_shadows(technique);
    r.set_temporal_switches(TemporalSwitches {
        still_rejection,
        ..Default::default()
    });
    r.set_temporal(Temporal {
        backend: TemporalBackend::own,
        ..Temporal::default()
    });
    let (mut scene, _) = yard_with_ids(Msaa::Off, true);
    let mut last = None;
    for _ in 0..frames {
        last = Some(scene.render(&mut r, SIZE.0, SIZE.1));
    }
    last
}

/// Still rejection (M10 10.5) leaves a still scene whose lighting doesn't change as it is: the
/// yard settled over 8 frames (a capture's settle) and 32, on CSM and VSM, is the same image, bit
/// for bit, with it on and off. (Before the fix it clipped every still pixel of a continuous
/// surface, about 900 pixels differed; M1's gate frame lost its convergence the same way.)
#[test]
fn still_rejection_leaves_unchanged_lighting_converged() {
    use concordia_testkit::golden::{RgbaImage, flip_score};
    let img = |i: &Image| RgbaImage::new(i.width, i.height, i.rgba.clone()).unwrap();
    let mut failures = Vec::new();
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        for frames in [8, 32] {
            let (Some(on), Some(off)) = (
                settled_yard(technique, true, frames),
                settled_yard(technique, false, frames),
            ) else {
                return;
            };
            let differ = on
                .rgba
                .chunks(4)
                .zip(off.rgba.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            let score = flip_score(&img(&off), &img(&on)).unwrap();
            println!("{technique:?} {frames} frames: {differ} pixels differ, FLIP {score:?}");
            if differ != 0 {
                failures.push(format!(
                    "{technique:?} {frames} frames: {differ} pixels differ, FLIP {score:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The yard's box slides for 6 frames, then a camera cut (`reset_motion_history`) and 8 still
/// frames: the last, with still rejection on (the default) or off.
fn after_a_cut(still_rejection: bool) -> Option<Image> {
    use concordia_render::temporal::{Temporal, TemporalBackend, TemporalSwitches};
    let mut r = meshlet_renderers().into_iter().next()?;
    r.set_temporal_switches(TemporalSwitches {
        still_rejection,
        ..Default::default()
    });
    r.set_temporal(Temporal {
        backend: TemporalBackend::own,
        ..Temporal::default()
    });
    let (mut scene, ids) = yard_with_ids(Msaa::Off, true);
    for k in 0..6 {
        move_to(
            &mut scene,
            ids.cube,
            Vec3::new(-1.0 + 0.25 * k as f32, 0.5, -2.0),
        );
        scene.render(&mut r, SIZE.0, SIZE.1);
    }
    r.reset_motion_history();
    (0..8).map(|_| scene.render(&mut r, SIZE.0, SIZE.1)).last()
}

/// A camera cut forgets that anything changed (M10 10.5 follow-up): after it the still yard
/// settles as with still rejection off, bit for bit, though the box moved just before the cut.
#[test]
fn a_camera_cut_restarts_stillness() {
    let (Some(on), Some(off)) = (after_a_cut(true), after_a_cut(false)) else {
        return;
    };
    let differ = on
        .rgba
        .chunks(4)
        .zip(off.rgba.chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        differ, 0,
        "pixels differing from still rejection off after the cut"
    );
}
