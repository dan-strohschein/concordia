//! `material.preview` (M18 18.23, ADR-0385): a material on a built-in shape under a lighting
//! preset, rendered in a little world of its own (the render thread's preview slot), so the
//! material editor can show a draft before it is saved without touching the open scene.

use std::hash::{Hash, Hasher};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, EncodedImage, Engine, Method};
use concordia_assets::{AssetRef, Material, read_material_with_format, write_material};
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::stage::{
    Orbit, PreviewBackground, PreviewLighting, Shot, Stage, builtin_mesh, capture, check_frames,
    check_orbit, check_size, checker_material, checker_texture, environment_map, renderer,
};
use crate::MemoryAssets;
use crate::module::encoded;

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
        check_size(p.width, p.height)?;
        check_orbit(p.yaw, p.pitch, p.distance, 0.8..=10.0)?;
        check_frames(p.frames)?;
        let material = previewed(engine, &p)?;
        let mut assets = MemoryAssets::default();
        let material = assets.insert_material(&draft_name(&material)?, material);
        let environment = assets.insert_texture(
            &format!("preview-env-{:?}", p.lighting),
            environment_map(p.lighting),
        );
        let checker = assets.insert_material("preview-checker", checker_material());
        assets.insert_texture("preview-checker-texture", checker_texture());
        // Smoother than builtin:mesh/sphere, whose facets show at preview size.
        assets.insert_mesh(
            "preview-sphere",
            concordia_assets::shapes::sphere(0.5, 128, 64),
        );
        let view = Orbit {
            yaw: p.yaw,
            pitch: p.pitch,
            distance: p.distance,
            target: Vec3::ZERO,
        }
        .view();
        let mut stage = Stage::lit(
            p.lighting,
            &view,
            environment,
            p.background == PreviewBackground::sky,
        )?;
        place_shape(&mut stage, p.shape, material)?;
        if p.background == PreviewBackground::checker {
            stage.backdrop(view.eye, view.target, checker)?;
        }
        let shot = Shot {
            view,
            width: p.width,
            height: p.height,
            frames: p.frames,
            overlays: None,
        };
        let image = capture(engine, &stage.world, None, &mut assets, shot)?;
        Ok(MaterialPreviewResult {
            image: encoded(&image)?,
            width: image.width,
            height: image.height,
        })
    }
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

/// The shape at the centre, wearing `material`.
fn place_shape(stage: &mut Stage, shape: PreviewShape, material: AssetRef) -> Result<(), ApiError> {
    let (mesh, rotation, scale) = match shape {
        PreviewShape::sphere => (
            MemoryAssets::reference("mesh", "preview-sphere"),
            Quat::IDENTITY,
            Vec3::splat(1.0),
        ),
        PreviewShape::cube => (
            builtin_mesh("cube"),
            Quat::from_rotation_y(35f32.to_radians()) * Quat::from_rotation_x(20f32.to_radians()),
            Vec3::splat(0.7),
        ),
        PreviewShape::plane => (
            builtin_mesh("plane"),
            Quat::from_rotation_x(60f32.to_radians()),
            Vec3::splat(1.1),
        ),
    };
    let id = stage.place(Vec3::ZERO, rotation, scale)?;
    stage.insert(id, renderer(mesh, material))
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_assets::Slab;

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
