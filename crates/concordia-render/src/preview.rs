//! `material.preview` (M18 18.23, ADR-0385): a material on a built-in shape under a lighting
//! preset, rendered in a little world of its own (the render thread's preview slot), so the
//! material editor can show a draft before it is saved without touching the open scene.
//!
//! The presets' sky maps are generated here: soft boxes on a grey studio sweep, a clear sky over
//! a ground, and a moonlit night (simple analytic gradients and lobes, no captured imagery).

use std::hash::{Hash, Hasher};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, EncodedImage, Engine, Method};
use concordia_assets::{
    AlphaMode, AssetRef, Material, MeshRenderer, Mobility, Slab, TextureData, TextureFormat,
    TextureUv, read_material_with_format, write_material,
};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::module::{api_error, encoded, put_scene_cache, render_thread, shipped_update};
use crate::thread::PREVIEW_SLOT;
use crate::{Camera, DirectionalLight, Environment, MemoryAssets, Projection, RenderRequest};

/// The largest preview side in pixels.
pub const MAX_PREVIEW_SIZE: u32 = 1024;

/// Render a material on a built-in shape under a lighting preset, as a PNG (the material editor's preview). Pass the saved file's `path`, or a draft `material` to see it before saving.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialPreview;

/// The shape a preview shows the material on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum PreviewShape {
    /// A sphere (radius 0.5).
    #[default]
    sphere,
    /// A cube (turned to show three faces).
    cube,
    /// A square, tilted towards the camera.
    plane,
}

/// The light a preview is lit by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum PreviewLighting {
    /// Soft boxes and a warm key light on a grey sweep.
    #[default]
    studio,
    /// Midday sun and a blue sky.
    outdoor,
    /// Moonlight under a dark blue sky.
    night,
}

/// What a preview shows behind the shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum PreviewBackground {
    /// The lighting preset's sky.
    #[default]
    sky,
    /// Plain dark grey.
    dark,
    /// A grey checkerboard (shows see-through materials).
    checker,
}

/// `material.preview` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct MaterialPreviewParams {
    /// The saved material, e.g. "materials/steel.material.ron" (used when `material` is absent).
    #[serde(default)]
    pub path: Option<String>,
    /// A draft to show instead of the saved file (as material.get returns it).
    #[serde(default)]
    pub material: Option<Material>,
    /// The shape (default sphere).
    #[serde(default)]
    pub shape: PreviewShape,
    /// The lighting (default studio).
    #[serde(default)]
    pub lighting: PreviewLighting,
    /// The background (default sky).
    #[serde(default)]
    pub background: PreviewBackground,
    /// Camera turn around the shape, in degrees (0 looks along -Z).
    #[serde(default = "default_yaw")]
    #[reflect(default = 20.0, range(min = -360.0, max = 360.0))]
    pub yaw: f32,
    /// Camera height angle, in degrees (-89..=89).
    #[serde(default = "default_pitch")]
    #[reflect(default = 15.0, range(min = -89.0, max = 89.0))]
    pub pitch: f32,
    /// Camera distance from the shape's centre in metres (0.8..=10).
    #[serde(default = "default_distance")]
    #[reflect(default = 2.8, range(min = 0.8, max = 10.0))]
    pub distance: f32,
    /// Width in pixels (1..=1024).
    #[serde(default = "default_size")]
    #[reflect(default = 512, range(min = 1.0, max = 1024.0))]
    pub width: u32,
    /// Height in pixels (1..=1024).
    #[serde(default = "default_size")]
    #[reflect(default = 512, range(min = 1.0, max = 1024.0))]
    pub height: u32,
    /// Frames to settle the temporal resolve (default: a whole cycle; 1 is fastest, for drags).
    #[serde(default)]
    #[reflect(range(min = 1.0, max = 64.0))]
    pub frames: Option<u32>,
}

fn default_yaw() -> f32 {
    20.0
}

fn default_pitch() -> f32 {
    15.0
}

fn default_distance() -> f32 {
    2.8
}

fn default_size() -> u32 {
    512
}

/// `material.preview` result (MCP returns `image` as image content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialPreviewResult {
    /// The PNG.
    pub image: EncodedImage,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl Method for MaterialPreview {
    const NAME: &'static str = "material.preview";
    const MUTATES: bool = false;
    type Params = MaterialPreviewParams;
    type Result = MaterialPreviewResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: MaterialPreviewParams,
    ) -> Result<MaterialPreviewResult, ApiError> {
        check(&p)?;
        let material = previewed(engine, &p)?;
        let mut assets = MemoryAssets::default();
        let refs = Refs {
            material: assets.insert_material(&draft_name(&material)?, material),
            environment: assets.insert_texture(
                &format!("preview-env-{:?}", p.lighting),
                environment_map(p.lighting),
            ),
            checker: assets.insert_material("preview-checker", checker_material()),
        };
        assets.insert_texture("preview-checker-texture", checker_texture());
        // Smoother than builtin:mesh/sphere, whose facets show at preview size.
        assets.insert_mesh(
            "preview-sphere",
            concordia_assets::shapes::sphere(0.5, 128, 64),
        );
        let view = orbit_view(&p);
        let world = preview_world(&p, &refs, &view)?;
        let mut cache = crate::module::take_scene_cache(engine, PREVIEW_SLOT);
        let delta = cache.update_with(&world, None);
        put_scene_cache(engine, PREVIEW_SLOT, cache);
        let scene = shipped_update(
            engine,
            PREVIEW_SLOT,
            delta,
            None,
            (Vec::new(), 0),
            &mut assets,
        )?;
        let request = RenderRequest {
            camera: None,
            view: Some(view),
            width: p.width,
            height: p.height,
            overlays: None,
            view_mode: crate::ViewMode::default(),
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: concordia_api::UiDrawList::default(),
        };
        let captured = render_thread(engine).and_then(|t| {
            t.capture(scene, request, (p.frames, None))
                .map_err(api_error)
        });
        let (image, _) =
            captured.inspect_err(|_| crate::module::forget_scene(engine, PREVIEW_SLOT))?;
        Ok(MaterialPreviewResult {
            image: encoded(&image)?,
            width: image.width,
            height: image.height,
        })
    }
}

/// Refuses sizes and camera numbers the preview can't use.
fn check(p: &MaterialPreviewParams) -> Result<(), ApiError> {
    let bad =
        |at: &str, message: String| Err(ApiError::new(ApiErrorKind::InvalidParams, message).at(at));
    for (at, size) in [("/width", p.width), ("/height", p.height)] {
        if !(1..=MAX_PREVIEW_SIZE).contains(&size) {
            return bad(at, format!("{size} must be in 1..={MAX_PREVIEW_SIZE}"));
        }
    }
    if !(p.yaw.is_finite() && (-360.0..=360.0).contains(&p.yaw)) {
        return bad("/yaw", format!("yaw {} must be in -360..=360", p.yaw));
    }
    if !(p.pitch.is_finite() && (-89.0..=89.0).contains(&p.pitch)) {
        return bad("/pitch", format!("pitch {} must be in -89..=89", p.pitch));
    }
    if !(p.distance.is_finite() && (0.8..=10.0).contains(&p.distance)) {
        return bad(
            "/distance",
            format!("distance {} must be in 0.8..=10", p.distance),
        );
    }
    if p.frames.is_some_and(|f| !(1..=64).contains(&f)) {
        return bad("/frames", "frames must be in 1..=64".to_owned());
    }
    Ok(())
}

/// The draft, or the saved file's material; either way validated.
fn previewed(engine: &Engine, p: &MaterialPreviewParams) -> Result<Material, ApiError> {
    let material = match (&p.material, &p.path) {
        (Some(material), _) => material.clone(),
        (None, Some(path)) => {
            let text = engine.read_text(path, ".material.ron")?.ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::InvalidParams,
                    format!("{path}: no such material"),
                )
                .at("/path")
            })?;
            read_material_with_format(&text)
                .map_err(|e| ApiError::new(ApiErrorKind::SceneParse, format!("{path}: {e}")))?
                .0
        }
        (None, None) => {
            return Err(ApiError::new(
                ApiErrorKind::InvalidParams,
                "pass a material path or a draft material",
            ));
        }
    };
    material.validate().map_err(|e| {
        let mut err = ApiError::new(ApiErrorKind::InvalidParams, format!("material: {e}"));
        if let Some(field) = e.field() {
            err = err.with("field", serde_json::json!(field));
        }
        err
    })?;
    Ok(material)
}

/// A name per draft content, so the render thread never draws an older draft from its cache.
fn draft_name(material: &Material) -> Result<String, ApiError> {
    let text = write_material(material)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, format!("material: {e}")))?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    Ok(format!("preview-{:016x}", hasher.finish()))
}

/// The assets the preview world refers to.
struct Refs {
    material: AssetRef,
    environment: AssetRef,
    checker: AssetRef,
}

/// The camera orbiting the shape's centre.
fn orbit_view(p: &MaterialPreviewParams) -> crate::View {
    let (yaw, pitch) = (p.yaw.to_radians(), p.pitch.to_radians());
    let eye = Vec3::new(
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    ) * p.distance;
    crate::View {
        eye,
        target: Vec3::ZERO,
        projection: Projection::Perspective {
            fov_y: 30f32.to_radians(),
            near: 0.05,
            far: 100.0,
        },
    }
}

/// A preset's light: the camera's exposure, the sky's intensity and the directional lights.
struct Preset {
    ev100: f32,
    sky: f32,
    lights: Vec<(Vec3, [f32; 3], f32)>,
}

fn preset(lighting: PreviewLighting) -> Preset {
    match lighting {
        PreviewLighting::studio => Preset {
            ev100: 9.0,
            sky: 120.0,
            lights: vec![
                (Vec3::new(-0.55, 0.6, 0.6), [1.0, 0.94, 0.86], 3000.0),
                (Vec3::new(0.7, 0.35, -0.6), [0.8, 0.88, 1.0], 1600.0),
            ],
        },
        PreviewLighting::outdoor => Preset {
            ev100: 14.0,
            sky: 3000.0,
            lights: vec![(Vec3::new(0.45, 0.75, 0.5), [1.0, 0.96, 0.9], 60_000.0)],
        },
        PreviewLighting::night => Preset {
            ev100: 3.0,
            sky: 3.0,
            lights: vec![(Vec3::new(-0.4, 0.5, -0.75), [0.7, 0.8, 1.0], 25.0)],
        },
    }
}

/// The preview world: a camera (for exposure and the clear colour), the shape, the lights, the
/// sky and, for the checker background, a backdrop square behind the shape facing the camera.
fn preview_world(
    p: &MaterialPreviewParams,
    refs: &Refs,
    view: &crate::View,
) -> Result<World, ApiError> {
    let fail = |e: concordia_terra::EcsError| ApiError::new(ApiErrorKind::Internal, e.to_string());
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(0x9e3c);
    let light = preset(p.lighting);
    let mut place = |world: &mut World, translation: Vec3, rotation: Quat, scale: Vec3| {
        let id = world.spawn(&mut ids).map_err(fail)?;
        world
            .insert(
                id,
                Transform {
                    translation,
                    rotation,
                    scale,
                },
            )
            .map_err(fail)?;
        Ok::<_, ApiError>(id)
    };
    let camera = place(&mut world, view.eye, Quat::IDENTITY, Vec3::ONE)?;
    world
        .insert(
            camera,
            Camera {
                projection: view.projection,
                clear: [0.012, 0.013, 0.016, 1.0],
                exposure_ev100: light.ev100,
                exposure: crate::Exposure {
                    mode: crate::ExposureMode::Manual,
                    compensation: 0.0,
                },
                ..Camera::default()
            },
        )
        .map_err(fail)?;
    let (mesh, rotation, scale) = match p.shape {
        PreviewShape::sphere => ("", Quat::IDENTITY, Vec3::splat(1.0)),
        PreviewShape::cube => (
            "cube",
            Quat::from_rotation_y(35f32.to_radians()) * Quat::from_rotation_x(20f32.to_radians()),
            Vec3::splat(0.7),
        ),
        PreviewShape::plane => (
            "plane",
            Quat::from_rotation_x(60f32.to_radians()),
            Vec3::splat(1.1),
        ),
    };
    let shape = place(&mut world, Vec3::ZERO, rotation, scale)?;
    let mesh = match mesh {
        "" => MemoryAssets::reference("mesh", "preview-sphere"),
        name => builtin_mesh(name),
    };
    world
        .insert(shape, renderer(mesh, refs.material.clone()))
        .map_err(fail)?;
    for &(from, color, lux) in &light.lights {
        let id = place(
            &mut world,
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::Z, from.normalize()),
            Vec3::ONE,
        )?;
        world
            .insert(
                id,
                DirectionalLight {
                    color,
                    illuminance_lux: lux,
                    ..DirectionalLight::default()
                },
            )
            .map_err(fail)?;
    }
    let sky = place(&mut world, Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)?;
    world
        .insert(
            sky,
            Environment {
                map: refs.environment.clone(),
                intensity: light.sky,
                skybox: p.background == PreviewBackground::sky,
            },
        )
        .map_err(fail)?;
    if p.background == PreviewBackground::checker {
        let towards = view.eye.normalize();
        let backdrop = place(
            &mut world,
            -towards * 3.0,
            Quat::from_rotation_arc(Vec3::Y, towards),
            Vec3::splat(12.0),
        )?;
        world
            .insert(
                backdrop,
                renderer(builtin_mesh("plane"), refs.checker.clone()),
            )
            .map_err(fail)?;
    }
    Ok(world)
}

fn builtin_mesh(name: &str) -> AssetRef {
    AssetRef::Builtin {
        kind: "mesh".to_owned(),
        name: name.to_owned(),
    }
}

fn renderer(mesh: AssetRef, material: AssetRef) -> MeshRenderer {
    MeshRenderer {
        mesh,
        material,
        cast_shadows: false,
        mobility: Mobility::default(),
    }
}

/// The checker backdrop: unlit, so it shows its own greys whatever the exposure.
fn checker_material() -> Material {
    let mut material = Material::from_slab(Slab {
        base_color: [1.0; 4],
        base_color_texture: Some(MemoryAssets::reference(
            "texture",
            "preview-checker-texture",
        )),
        base_color_uv: TextureUv {
            scale: [24.0, 24.0],
            ..TextureUv::default()
        },
        ..Slab::default()
    });
    material.unlit = true;
    material.alpha_mode = AlphaMode::Opaque;
    material
}

/// 2×2 squares of two greys (tiled by the material's UV scale).
fn checker_texture() -> TextureData {
    const SIDE: u32 = 64;
    let mut pixels = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let light = ((x / (SIDE / 2)) + (y / (SIDE / 2))).is_multiple_of(2);
            let v = if light { 92 } else { 56 };
            pixels.extend_from_slice(&[v, v, v + 4, 255]);
        }
    }
    TextureData {
        width: SIDE,
        height: SIDE,
        format: TextureFormat::Rgba8Srgb,
        mips: vec![pixels],
    }
}

/// A preset's sky as a small equirectangular HDR map (rows from the top: +Y first).
pub(crate) fn environment_map(lighting: PreviewLighting) -> TextureData {
    const W: u32 = 128;
    const H: u32 = 64;
    let mut bytes = Vec::with_capacity((W * H * 8) as usize);
    for row in 0..H {
        let theta = (row as f32 + 0.5) / H as f32 * std::f32::consts::PI;
        for col in 0..W {
            let phi = (col as f32 + 0.5) / W as f32 * std::f32::consts::TAU;
            let dir = Vec3::new(
                theta.sin() * phi.sin(),
                theta.cos(),
                -theta.sin() * phi.cos(),
            );
            let [r, g, b] = radiance(lighting, dir);
            for c in [r, g, b, 1.0] {
                bytes.extend_from_slice(&half::f16::from_f32(c).to_le_bytes());
            }
        }
    }
    TextureData {
        width: W,
        height: H,
        format: TextureFormat::Rgba16Float,
        mips: vec![bytes],
    }
}

/// A soft lobe: 1 at `centre`, falling smoothly to 0 at `width` (cosine distance).
fn lobe(dir: Vec3, centre: Vec3, width: f32) -> f32 {
    let t = ((dir.dot(centre.normalize()) - (1.0 - width)) / width).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The sky's radiance towards `dir` (relative; the preset's intensity scales it).
fn radiance(lighting: PreviewLighting, dir: Vec3) -> [f32; 3] {
    let up = dir.y;
    match lighting {
        PreviewLighting::studio => {
            let sweep = mix(
                [0.05, 0.05, 0.055],
                [0.22, 0.22, 0.23],
                (up * 0.5 + 0.5).powf(1.5),
            );
            let boxes = 24.0 * lobe(dir, Vec3::new(-0.55, 0.6, 0.6), 0.06)
                + 14.0 * lobe(dir, Vec3::new(0.7, 0.35, -0.6), 0.05)
                + 8.0 * lobe(dir, Vec3::Y, 0.04);
            sweep.map(|c| c + boxes)
        }
        PreviewLighting::outdoor => {
            if up < 0.0 {
                mix([0.62, 0.64, 0.66], [0.34, 0.33, 0.3], (-up).sqrt())
            } else {
                let sky = mix([0.85, 0.9, 1.0], [0.22, 0.42, 0.95], up.sqrt());
                let sun = 40.0 * lobe(dir, Vec3::new(0.45, 0.75, 0.5), 0.01);
                sky.map(|c| c + sun)
            }
        }
        PreviewLighting::night => {
            let sky = if up < 0.0 {
                [0.01, 0.012, 0.02]
            } else {
                mix([0.06, 0.08, 0.16], [0.015, 0.02, 0.06], up.sqrt())
            };
            let moon = 30.0 * lobe(dir, Vec3::new(-0.4, 0.5, -0.75), 0.004);
            sky.map(|c| c + moon)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_preset_has_a_sky_map_of_the_right_size() {
        for lighting in [
            PreviewLighting::studio,
            PreviewLighting::outdoor,
            PreviewLighting::night,
        ] {
            let map = environment_map(lighting);
            assert_eq!(map.mips[0].len(), (map.width * map.height * 8) as usize);
        }
    }

    #[test]
    fn a_changed_draft_gets_another_name() {
        let a = Material::from_slab(Slab::default());
        let mut b = a.clone();
        if let Some(concordia_assets::MaterialNode::Slab(slab)) = b.nodes.values_mut().next() {
            slab.roughness = 0.1;
        }
        assert_ne!(draft_name(&a).unwrap(), draft_name(&b).unwrap());
        assert_eq!(draft_name(&a).unwrap(), draft_name(&a.clone()).unwrap());
    }
}
