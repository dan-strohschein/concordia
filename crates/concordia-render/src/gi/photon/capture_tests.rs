//! Card capture (M9 9.3b): what the surface cache's atlas holds against `concordia-material`'s
//! CPU evaluation, through a test technique that owns a cache.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, Material, MaterialNode, MeshData, MeshRenderer, Slab};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_material::MaterialProgram;
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use super::surface_cache::{CacheTarget, SurfaceCache, SurfaceCacheSettings};
use crate::gi::technique::{GiFrame, Prepared, ScreenInputs, Technique};
use crate::{MemoryAssets, RenderError, RenderRequest, RenderWorld, Renderer, View};

/// A technique that only keeps a surface cache.
struct Capturing {
    cache: SurfaceCache,
}

impl Technique for Capturing {
    fn name(&self) -> &'static str {
        "capture-test"
    }
    fn configure(&mut self, _: &crate::gi::GiSettings) {}
    fn holds_mesh(&self, reference: &AssetRef) -> bool {
        self.cache.holds(reference)
    }
    fn forget_mesh(&mut self, _: &AssetRef) {}

    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError> {
        self.cache.add_mesh(reference, mesh)
    }
    fn add_material(&mut self, _: &AssetRef, _: &Material) {}
    fn prepare(&mut self, _: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        Ok(None)
    }
    fn ray_queries(&self) -> bool {
        false
    }
    fn needs(&self) -> ScreenInputs {
        ScreenInputs::default()
    }
    fn surface_cache(&mut self) -> Option<&mut SurfaceCache> {
        Some(&mut self.cache)
    }
}

fn slab(base: [f32; 3], emissive: [f32; 3], transmittance: [f32; 3]) -> Slab {
    Slab {
        base_color: [base[0], base[1], base[2], 1.0],
        emissive,
        transmittance,
        roughness: 0.4,
        ..Slab::default()
    }
}

fn material(root: &str, nodes: Vec<(&str, MaterialNode)>) -> Material {
    Material {
        nodes: nodes
            .into_iter()
            .map(|(n, node)| (n.to_owned(), node))
            .collect::<BTreeMap<_, _>>(),
        root: root.to_owned(),
        ..Material::default()
    }
}

/// Glowing paint (one slab) and a clear coat over it (a layered program, its own shape).
fn materials() -> [Material; 2] {
    let paint = slab([0.7, 0.25, 0.1], [0.3, 0.6, 1.2], [0.0; 3]);
    let coat = slab([0.0; 3], [0.0; 3], [0.9, 0.95, 1.0]);
    [
        material("paint", vec![("paint", MaterialNode::Slab(paint.clone()))]),
        material(
            "both",
            vec![
                ("coat", MaterialNode::Slab(coat)),
                ("paint", MaterialNode::Slab(paint)),
                (
                    "both",
                    MaterialNode::Vertical {
                        top: "coat".into(),
                        bottom: "paint".into(),
                    },
                ),
            ],
        ),
    ]
}

/// Two boxes (one rotated and stretched) wearing the two materials; a renderer whose GI is a
/// cache with `budget` texels per frame.
struct Fixture {
    renderer: Renderer,
    world: World,
    assets: MemoryAssets,
    materials: [Material; 2],
    rotations: [Quat; 2],
    entities: Vec<concordia_core::id::EntityId>,
}

impl Fixture {
    fn new(budget: u64) -> Option<Self> {
        let device = crate::test_gpu::device()?;
        let compiler = crate::test_gpu::compiler();
        let cache = SurfaceCache::new(
            device.as_ref(),
            SurfaceCacheSettings {
                budget,
                ..SurfaceCacheSettings::default()
            },
        )
        .unwrap();
        let mut renderer = Renderer::new(device, Box::new(compiler)).unwrap();
        renderer.plug_gi_technique(Box::new(Capturing { cache }));
        let (mut world, mut ids, mut assets) = (
            World::new(),
            DeterministicIdGen::new(7),
            MemoryAssets::default(),
        );
        let materials = materials();
        let rotations = [Quat::from_rotation_y(0.4), Quat::from_rotation_x(-0.3)];
        let mut entities = Vec::new();
        let places = [
            (Vec3::new(-1.0, 0.5, 0.0), Vec3::ONE),
            (Vec3::new(1.2, 0.6, 0.2), Vec3::new(1.0, 0.6, 1.4)),
        ];
        for (k, ((at, scale), m)) in places.iter().zip(&materials).enumerate() {
            let id = world.spawn(&mut ids).unwrap();
            entities.push(id);
            let material = assets.insert_material(&format!("m{k}"), m.clone());
            world
                .insert(
                    id,
                    Transform {
                        translation: *at,
                        rotation: rotations[k],
                        scale: *scale,
                    },
                )
                .unwrap();
            world
                .insert(
                    id,
                    MeshRenderer {
                        mesh: "builtin:mesh/cube".parse().unwrap(),
                        material,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        // Free views take the scene camera's post settings: pinned post-off (ADR-0345).
        let camera = world.spawn(&mut ids).unwrap();
        world.insert(camera, Transform::default()).unwrap();
        world.insert(camera, crate::Camera::reference()).unwrap();
        Some(Self {
            renderer,
            world,
            assets,
            materials,
            rotations,
            entities,
        })
    }

    fn frame(&mut self) {
        let request = RenderRequest {
            camera: None,
            view: Some(View {
                eye: Vec3::new(0.0, 2.5, 5.0),
                target: Vec3::new(0.0, 0.5, 0.0),
                projection: Default::default(),
            }),
            width: 64,
            height: 64,
            overlays: None,
            view_mode: crate::ViewMode::default(),
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        let world = RenderWorld::extract(&self.world);
        self.renderer
            .render(&world, &mut self.assets, &request)
            .unwrap();
    }

    fn cache(&mut self) -> &mut SurfaceCache {
        self.renderer
            .surface_cache()
            .expect("the technique's cache")
    }
}

#[test]
fn card_capture_matches_material_eval() {
    let Some(mut f) = Fixture::new(u64::MAX) else {
        return;
    };
    f.frame();
    let device = f.renderer.device().clone();
    let expected: Vec<_> = f
        .materials
        .iter()
        .map(|m| MaterialProgram::compile(m).unwrap().unlit())
        .collect();
    let (rotations, entities) = (f.rotations, f.entities.clone());
    let cache = f.cache();
    let cards = cache.cards();
    assert_eq!(
        cards.len(),
        12,
        "six cards per box, all captured: {cards:?}"
    );
    for card in &cards {
        assert!(card.captured, "{card:?}");
        let k = entities.iter().position(|e| *e == card.entity).unwrap();
        let centre = |target| {
            let texels = cache.read(device.as_ref(), target, card.rect).unwrap();
            texels[(card.rect.height / 2 * card.rect.width + card.rect.width / 2) as usize]
        };
        let [r, g, b, opacity] = centre(CacheTarget::Albedo);
        let want = expected[k].color;
        let albedo = Vec3::new(r, g, b);
        assert!(
            (albedo - want).abs().max_element() <= 0.02,
            "box {k} card {:?}: albedo {albedo}, CPU {want}",
            card.card.facing
        );
        assert!((opacity - 1.0).abs() < 0.01, "opaque: {opacity}");
        let [r, g, b, _] = centre(CacheTarget::Emission);
        let (emission, want) = (Vec3::new(r, g, b), expected[k].emissive);
        assert!(
            (emission - want).abs().max_element() <= 0.01 * want.max_element().max(1.0),
            "box {k}: emission {emission}, CPU {want}"
        );
        let [x, y, depth, covered] = centre(CacheTarget::Normal);
        let normal = crate::gi::octa::decode(concordia_core::math::Vec2::new(x, y));
        let facing = (rotations[k] * card.card.normal()).normalize();
        assert!(
            normal.dot(facing) > 0.99,
            "box {k}: normal {normal}, face {facing}"
        );
        assert!(
            (0.0..=1.0).contains(&depth) && covered > 0.5,
            "{depth} {covered}"
        );
    }
}

#[test]
fn capture_spreads_over_frames_within_the_budget_and_then_stops() {
    let Some(mut f) = Fixture::new(1) else {
        return;
    };
    let mut frames = 0;
    loop {
        f.frame();
        frames += 1;
        let cache = f.cache();
        assert_eq!(
            cache.captured_last_frame(),
            1,
            "one card a frame under a one-texel budget"
        );
        if cache.cards().iter().all(|c| c.captured) {
            break;
        }
        assert!(frames < 12, "every card captured within twelve frames");
    }
    assert_eq!(frames, 12);
    f.frame();
    assert_eq!(
        f.cache().captured_last_frame(),
        0,
        "nothing left to capture"
    );
}
