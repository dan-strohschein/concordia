//! The CPU backend: a unidirectional path tracer with next-event estimation and multiple
//! importance sampling, one counter-based sample stream per pixel sample, rows in parallel.

use concordia_material_graph::{PIXEL_FOG, SceneSource, ShaderIn};
use std::borrow::Cow;
use std::cell::RefCell;
use std::f32::consts::PI;

use concordia_assets::AlphaMode;
use concordia_core::math::Vec3;
use concordia_material::sampling::importance_ggx;
use concordia_material::uv::UvPoint;
use concordia_material::{LightSample, MaterialProgram};
use concordia_render_types::{Fog, Projection, distance_window_pow};
use rayon::prelude::*;

use crate::PathTraceError;
use crate::accel::InstanceHit;
use crate::geometry::Ray;
use crate::rng::SampleStream;
use crate::scene::{CameraSetup, Light, Scene, SceneMaterial, lobes};

/// How to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Samples per pixel.
    pub spp: u32,
    /// Seed of every sample stream.
    pub seed: u32,
    /// Surface interactions after which a path ends (1: direct light only).
    pub max_bounces: u32,
    /// Worker threads (None: all cores); never changes the image.
    pub threads: Option<usize>,
    /// The brightest one sample of indirect light may be (None: unbiased).
    pub firefly_cap: Option<FireflyCap>,
    /// Which light reaches the image (M9 9.6c).
    pub light: LightPaths,
}

/// Which light a render keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LightPaths {
    /// All of it.
    #[default]
    All,
    /// Indirect light: all but the punctual lights' and the sun's light at the first surface and
    /// the emission seen there; camera rays that miss are black. Light from the sky and from
    /// emitting surfaces onto the first surface stays, as the renderer's GI and environment add it
    /// (its `gi_only` view).
    Indirect,
}

impl LightPaths {
    /// Whether the lights' direct light and the emission at bounce `bounce` are kept.
    fn keeps_direct(self, bounce: u32) -> bool {
        self == Self::All || bounce > 0
    }
}

/// A luminance limit on each sample of light that reached the camera over two or more surfaces, in
/// exposed units (1: the exposure's white), so it trims a sunlit and a lamplit scene alike. It
/// removes fireflies for slight darkening; direct light is exact.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FireflyCap(f32);

// The value is finite and positive, never NaN.
impl Eq for FireflyCap {}

impl FireflyCap {
    /// A cap of `exposed` times the exposure's white (finite and positive).
    pub fn new(exposed: f32) -> Result<Self, PathTraceError> {
        match exposed.is_finite() && exposed > 0.0 {
            true => Ok(Self(exposed)),
            false => Err(PathTraceError::Settings(format!(
                "a firefly cap must be finite and positive, not {exposed}"
            ))),
        }
    }

    /// The limit in exposed units.
    pub fn exposed(self) -> f32 {
        self.0
    }

    /// The limit in cd/m² at `exposure` (a camera's `Camera::exposure`).
    pub fn nits(self, exposure: f32) -> f32 {
        self.0 / exposure.max(f32::MIN_POSITIVE)
    }

    /// `term`, scaled down to `nits` of luminance when it reached the camera over `surfaces` ≥ 2.
    fn limit(nits: Option<f32>, term: Vec3, surfaces: u32) -> Vec3 {
        let Some(nits) = nits.filter(|_| surfaces >= 2) else {
            return term;
        };
        let l = luminance(term);
        if l > nits { term * (nits / l) } else { term }
    }
}

/// Rec. 709 luminance.
pub(crate) fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// An image of exposed radiance (radiance × exposure, before tone mapping), row-major from the
/// top-left.
#[derive(Debug, Clone, PartialEq)]
pub struct HdrImage {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Linear RGB per pixel.
    pub pixels: Vec<[f32; 3]>,
}

/// Largest width or height accepted.
pub const MAX_SIZE: u32 = 16_384;

/// Light passing through cut-out or blended surfaces at most this many times per path segment.
const MAX_PASSES: u32 = 64;

impl HdrImage {
    /// Tone-mapped sRGB RGBA8 pixels, as the renderer's `tonemap.slang` maps them.
    pub fn to_rgba8(&self, tonemap: concordia_render_types::Tonemap) -> Vec<u8> {
        use concordia_render_types::tonemap::{apply, srgb_encode};
        self.pixels
            .iter()
            .flat_map(|p| {
                let [r, g, b] = apply(tonemap, *p).map(|c| (srgb_encode(c) * 255.0).round() as u8);
                [r, g, b, 255]
            })
            .collect()
    }
}

/// Renders `scene` on the CPU.
pub fn render_cpu(scene: &Scene, settings: &Settings) -> Result<HdrImage, PathTraceError> {
    validate(settings)?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(settings.threads.unwrap_or(0))
        .build()
        .map_err(|e| PathTraceError::Settings(e.to_string()))?;
    let (w, h) = (settings.width, settings.height);
    let pixels = pool.install(|| {
        (0..h)
            .into_par_iter()
            .flat_map_iter(|y| (0..w).map(move |x| pixel(scene, settings, x, y)))
            .collect()
    });
    Ok(HdrImage {
        width: w,
        height: h,
        pixels,
    })
}

fn validate(s: &Settings) -> Result<(), PathTraceError> {
    let bad = |m: String| Err(PathTraceError::Settings(m));
    if !(1..=MAX_SIZE).contains(&s.width) || !(1..=MAX_SIZE).contains(&s.height) {
        return bad(format!(
            "size {}×{} must be 1..={MAX_SIZE}",
            s.width, s.height
        ));
    }
    if s.spp == 0 || s.max_bounces == 0 {
        return bad("spp and max_bounces must be at least 1".into());
    }
    if s.threads == Some(0) {
        return bad("threads must be at least 1".into());
    }
    Ok(())
}

/// One pixel: the mean of its samples, exposed.
fn pixel(scene: &Scene, s: &Settings, x: u32, y: u32) -> [f32; 3] {
    let index = y * s.width + x;
    let mut sum = Vec3::ZERO;
    let cap = s.firefly_cap.map(|c| c.nits(scene.camera.exposure));
    for sample in 0..s.spp {
        let mut rng = SampleStream::new(s.seed, index, sample);
        let (jx, jy) = (rng.next_f32(), rng.next_f32());
        let uv = screen_uv(s, [x as f32 + jx, y as f32 + jy]);
        let ray = screen_ray(&scene.camera, s, uv);
        sum += trace(scene, (ray, in_viewport(scene, uv)), &mut rng, s, cap);
    }
    (sum / s.spp as f32 * scene.camera.exposure).to_array()
}

/// Image point `pixel` (in pixels from the top left) as a screen UV.
fn screen_uv(s: &Settings, pixel: [f32; 2]) -> [f32; 2] {
    [pixel[0] / s.width as f32, pixel[1] / s.height as f32]
}

/// Screen point `uv` in the shader graphs' viewport's pixels (`ShaderIn::pixel`; the image may
/// differ from the viewport graphs see).
fn in_viewport(scene: &Scene, uv: [f32; 2]) -> [f32; 2] {
    [
        uv[0] * scene.view.viewport[0],
        uv[1] * scene.view.viewport[1],
    ]
}

/// The camera's ray through screen point `uv` (0..1 from the top left).
fn screen_ray(camera: &CameraSetup, s: &Settings, uv: [f32; 2]) -> Ray {
    let ndc_x = uv[0] * 2.0 - 1.0;
    let ndc_y = 1.0 - uv[1] * 2.0;
    let aspect = s.width as f32 / s.height as f32;
    let (origin, dir) = match camera.projection {
        Projection::Perspective { fov_y, .. } => {
            let t = (fov_y / 2.0).tan();
            (Vec3::ZERO, Vec3::new(ndc_x * t * aspect, ndc_y * t, -1.0))
        }
        Projection::Orthographic { height, .. } => (
            Vec3::new(ndc_x * height / 2.0 * aspect, ndc_y * height / 2.0, 0.0),
            Vec3::NEG_Z,
        ),
    };
    Ray {
        origin: camera.world.transform_point3(origin),
        dir: camera.world.transform_vector3(dir).normalize(),
        t_min: 0.0,
        t_max: f32::INFINITY,
    }
}

/// Where a path met a surface, oriented toward where it came from.
struct Surface {
    p: Vec3,
    /// Shading normal (on the side of `ng`).
    n: Vec3,
    /// Geometric normal (facing the incoming ray).
    ng: Vec3,
    material: u32,
    /// Area of the emitting triangle's world copy, for MIS (0 if the hit can't be sampled).
    t: f32,
    /// Where its textures are read (M5 5.0).
    at: UvPoint,
}

/// A material at one point: its program and lobes with the point's texels applied.
struct Shading<'a> {
    program: Cow<'a, MaterialProgram>,
    lobes: Cow<'a, [f32]>,
    /// Emission toward the viewer.
    emission: Vec3,
    /// The material (its shader graph's textures).
    material: &'a SceneMaterial,
    /// The shader graph's inputs at the point, when it has a graph (its light function's).
    input: Option<ShaderIn>,
    /// The material's own fog at the point (M21 21.81, `pixel.fog`): its unlit colour and amount.
    fog: Option<[f32; 4]>,
}

/// Where a camera segment's hit is on the screen and the scene behind it (M21 21.15); other hits
/// are at the first pixel's centre with nothing behind them, as in the renderer's other passes.
#[derive(Clone, Copy)]
struct OnScreen<'s> {
    pixel: [f32; 2],
    behind: &'s dyn SceneSource,
}

impl<'a> Shading<'a> {
    /// The material at `at` on instance `instance`, seen from direction `view` (toward the viewer).
    fn at(scene: &Scene, m: &'a SceneMaterial, at: &UvPoint, instance: u32, view: Vec3) -> Self {
        Self::on(scene, m, (at, instance, view), None)
    }

    /// [`Self::at`] on the screen (`None`: off it).
    fn on(
        scene: &Scene,
        m: &'a SceneMaterial,
        (at, instance, view): (&UvPoint, u32, Vec3),
        screen: Option<OnScreen<'_>>,
    ) -> Self {
        let decaled =
            !scene.decals.is_empty() && scene.instances[instance as usize].receives_decals;
        if !m.textured && !decaled {
            return Self {
                program: Cow::Borrowed(&m.program),
                lobes: Cow::Borrowed(&m.lobes),
                emission: m.emission,
                material: m,
                input: None,
                fog: None,
            };
        }
        let mut program = m.program.textured_with(&|slot| scene.slot_texel(slot, at));
        let mut graph_input = None;
        let mut fog = None;
        if let Some(shader) = m.program.shader() {
            let mut input = shader_in(scene, at, instance, view);
            let sample = |k: usize, uv: [f32; 2]| scene.shader_texel(m, k, uv);
            let behind: &dyn SceneSource = match screen {
                Some(on) => {
                    input.pixel = on.pixel;
                    on.behind
                }
                None => &concordia_material_graph::NoScene,
            };
            let drives = shader.eval_in(&input, &sample, behind);
            fog = drives
                .iter()
                .find(|d| d.target == PIXEL_FOG)
                .map(|d| d.value.c);
            program = program.with_drives(&drives).program;
            graph_input = Some(input);
        }
        if decaled && let Some(over) = scene.decaled(&program, at) {
            program = over;
        }
        Self {
            lobes: Cow::Owned(lobes(&program)),
            emission: program.unlit().emissive,
            program: Cow::Owned(program),
            material: m,
            input: graph_input,
            fog,
        }
    }
}

/// A shader graph's inputs at `at` (ADR-0386); the tracer leaves driven normals and occlusion out,
/// as it does normal and occlusion maps.
fn shader_in(scene: &Scene, at: &UvPoint, instance: u32, view: Vec3) -> ShaderIn {
    let unit = |v: Vec3| v.normalize_or_zero().to_array();
    let placed = scene.accel.instances()[instance as usize].world;
    let normals = scene.instances[instance as usize].normals;
    let input = ShaderIn {
        uv0: at.uv0.to_array(),
        uv1: at.uv1.to_array(),
        world: at.world.to_array(),
        object: at.object.to_array(),
        normal: unit(at.world_normal),
        object_normal: unit(at.object_normal),
        view: unit(view),
        camera: scene.camera.world.transform_point3(Vec3::ZERO).to_array(),
        time: scene.time,
        random: scene.instances[instance as usize].random,
        instance: scene.instances[instance as usize].instance,
        color: at.color.to_array(),
        ..ShaderIn::default()
    };
    scene.view.fill(input, placed, normals)
}

fn surface(scene: &Scene, ray: &Ray, hit: &InstanceHit) -> Surface {
    let inst = &scene.instances[hit.instance as usize];
    let placed = &scene.accel.instances()[hit.instance as usize];
    let mesh = &scene.accel.meshes()[placed.mesh as usize];
    let tri = mesh.triangles()[hit.prim as usize];
    let corners = scene.normals[placed.mesh as usize][hit.prim as usize];
    let b0 = 1.0 - hit.u - hit.w;
    let n_obj = corners[0] * b0 + corners[1] * hit.u + corners[2] * hit.w;
    let g_obj = (tri.v[1] - tri.v[0]).cross(tri.v[2] - tri.v[0]);
    let mut ng = (inst.normals * g_obj).normalize_or(Vec3::Y);
    let mut n = (inst.normals * n_obj).normalize_or(ng);
    if ng.dot(ray.dir) > 0.0 {
        ng = -ng;
    }
    if n.dot(ng) < 0.0 {
        n = -n;
    }
    Surface {
        p: ray.origin + ray.dir * hit.t,
        n,
        ng,
        material: inst.material,
        t: hit.t,
        at: scene.uv_point(hit.instance, hit.prim, hit.u, hit.w),
    }
}

/// The radiance arriving along `ray` (not yet exposed). A light hit after `bounce` bounces came
/// over `bounce` surfaces, a light sample at that bounce over one more; `cap` (cd/m²) limits
/// those of two or more. `s.light` may leave out the first surface's direct light. The camera's
/// path, then the path the fog's light continues on from one of its scattering points (M9 9.8b1).
fn trace(
    scene: &Scene,
    (ray, pixel): (Ray, [f32; 2]),
    rng: &mut SampleStream,
    s: &Settings,
    cap: Option<f32>,
) -> Vec3 {
    let mut fog = FogPath::default();
    let camera = Camera {
        pixel: Some(pixel),
        fog: Some(&mut fog),
    };
    let mut radiance = walk(scene, (ray, Vec3::ONE, 0), rng, (s, cap), camera);
    if let Some((ray, beta)) = fog.chosen() {
        radiance += walk(scene, (ray, beta, 1), rng, (s, cap), Camera::default());
    }
    height_fogged(scene, &ray, radiance)
}

/// `radiance` along camera ray `ray` seen through the scene's height fog (M21 21.44), composited
/// as the renderer does: to the first surface, or at infinity over the sky scaled by its sky
/// affect (none over the clear colour).
fn height_fogged(scene: &Scene, ray: &Ray, radiance: Vec3) -> Vec3 {
    let Some(fog) = &scene.height_fog else {
        return radiance;
    };
    let distance = match scene.accel.intersect(ray) {
        Some(hit) if !fogged(scene, &hit) => return radiance,
        Some(hit) => hit.t,
        None if scene.sky_visible => f32::INFINITY,
        None => return radiance,
    };
    let to_sun = scene.lights.iter().find_map(|l| match l {
        crate::scene::Light::Sun { travel, .. } => Some(-*travel),
        _ => None,
    });
    let sky = scene
        .environment
        .as_ref()
        .map_or(Vec3::ZERO, |env| scene.sky_radiance(env, ray.dir));
    fog.sample(ray.origin, ray.dir, distance, (0.0, to_sun, sky))
        .apply(radiance)
}

/// Whether the material `hit` meets is seen through the fog (M21 21.48: `Material::fog`).
fn fogged(scene: &Scene, hit: &InstanceHit) -> bool {
    let material = &scene.materials[scene.instances[hit.instance as usize].material as usize];
    let own = material.program.shader().and_then(|s| s.fog_drive());
    material.source.fog && own.is_none()
}

/// What a path's camera segments are (M21 21.15): the pixel they go through (None: not the
/// camera's) and where the fog's continuations go (None: the path doesn't meet the fog). Only
/// the camera's own path, with both, traces what is behind the surfaces it meets.
#[derive(Default)]
struct Camera<'f> {
    pixel: Option<[f32; 2]>,
    fog: Option<&'f mut FogPath>,
}

/// The scene behind a camera segment's hit (M21 21.15), the CPU oracle of the renderer's scene
/// reads: SceneColor is the radiance along the camera's ray through the read point, continued
/// from the surface's view depth on (exposed); SceneDepth the device depth of the first opaque
/// surface along that ray. What is behind is traced once, without scene reads of its own.
struct Behind<'r, 'a> {
    scene: &'a Scene,
    settings: (&'a Settings, Option<f32>),
    rng: RefCell<&'r mut SampleStream>,
    /// The surface's view depth (metres ahead of the camera).
    depth: f32,
}

/// The camera's forward axis and position.
fn camera_frame(scene: &Scene) -> (Vec3, Vec3) {
    let world = &scene.camera.world;
    (
        world.transform_vector3(Vec3::NEG_Z).normalize_or_zero(),
        world.transform_point3(Vec3::ZERO),
    )
}

impl SceneSource for Behind<'_, '_> {
    fn color(&self, uv: [f32; 2]) -> [f32; 3] {
        let (s, cap) = self.settings;
        let mut ray = screen_ray(&self.scene.camera, s, uv);
        let (forward, eye) = camera_frame(self.scene);
        let along = ray.dir.dot(forward);
        if along <= 0.0 {
            return [0.0; 3];
        }
        let t = (self.depth - (ray.origin - eye).dot(forward)) / along;
        ray.origin += ray.dir * (t.max(0.0) + offset(ray.origin));
        let camera = Camera {
            pixel: Some(in_viewport(self.scene, uv)),
            fog: None,
        };
        let mut rng = self.rng.borrow_mut();
        let radiance = walk(self.scene, (ray, Vec3::ONE, 0), &mut rng, (s, cap), camera);
        (radiance * self.scene.camera.exposure).to_array()
    }

    fn depth(&self, uv: [f32; 2]) -> f32 {
        let (s, _) = self.settings;
        let mut ray = screen_ray(&self.scene.camera, s, uv);
        let (forward, eye) = camera_frame(self.scene);
        for _ in 0..MAX_PASSES {
            let Some(hit) = self.scene.accel.intersect(&ray) else {
                return 0.0;
            };
            if opaque_at(self.scene, &ray, &hit) {
                let view_depth = (ray.origin + ray.dir * hit.t - eye).dot(forward);
                return device_depth(self.scene, view_depth);
            }
            ray.t_min = hit.t + offset(ray.origin + ray.dir * hit.t);
        }
        0.0
    }
}

/// Whether a camera ray's `hit` is in the depth prepass: opaque, or a cut-out at or above its
/// cutoff (translucent surfaces write no depth there).
fn opaque_at(scene: &Scene, ray: &Ray, hit: &InstanceHit) -> bool {
    let inst = &scene.instances[hit.instance as usize];
    let m = &scene.materials[inst.material as usize];
    match m.alpha {
        AlphaMode::Opaque => true,
        AlphaMode::Mask { cutoff } => {
            let at = scene.uv_point(hit.instance, hit.prim, hit.u, hit.w);
            let shading = Shading::at(scene, m, &at, hit.instance, -ray.dir);
            shading.program.unlit().alpha >= cutoff
        }
        _ => false,
    }
}

/// The reverse-Z device depth of a point `view_depth` metres ahead of the camera (0, the far
/// plane, past it).
fn device_depth(scene: &Scene, view_depth: f32) -> f32 {
    let clip = scene.view.projection * concordia_core::math::Vec4::new(0.0, 0.0, -view_depth, 1.0);
    match clip.w == 0.0 {
        true => 0.0,
        false => (clip.z / clip.w).clamp(0.0, 1.0),
    }
}

/// Where the fog's scattered light continues (M9 9.8b1): one of the camera's fog segments' scattering
/// points (each kept with probability 1 / the segments so far, so the one kept weighs their count),
/// a direction drawn by the phase function toward the camera, and the throughput to it.
#[derive(Default)]
struct FogPath {
    kept: Option<(Ray, Vec3)>,
    seen: u32,
}

impl FogPath {
    /// Offers a continuation; draws a number only from the second on.
    fn offer(&mut self, ray: Ray, beta: Vec3, rng: &mut SampleStream) {
        self.seen += 1;
        if self.seen == 1 || rng.next_f32() * (self.seen as f32) < 1.0 {
            self.kept = Some((ray, beta));
        }
    }

    /// The kept continuation, weighed by how many were offered.
    fn chosen(self) -> Option<(Ray, Vec3)> {
        self.kept.map(|(ray, beta)| (ray, beta * self.seen as f32))
    }
}

/// One path from `start` (ray, throughput, bounce); `camera` says what its camera segments are.
fn walk(
    scene: &Scene,
    start: (Ray, Vec3, u32),
    rng: &mut SampleStream,
    (s, cap): (&Settings, Option<f32>),
    camera: Camera<'_>,
) -> Vec3 {
    let Camera {
        pixel,
        fog: mut fog_path,
    } = camera;
    let exposure = scene.camera.exposure.max(f32::MIN_POSITIVE);
    let (mut ray, mut beta, mut bounce) = start;
    let mut radiance = Vec3::ZERO;
    // The density the last bounce drew `ray` with (None: camera ray or the fog's, no MIS).
    let mut last_pdf: Option<f32> = None;
    let mut passes = 0;
    loop {
        let direct_kept = s.light.keeps_direct(bounce);
        let found = scene.accel.intersect(&ray);
        if bounce == 0
            && let Some(fog) = scene.active_fog()
            && let Some(paths) = fog_path.as_deref_mut()
            && found.as_ref().is_none_or(|h| fogged(scene, h))
        {
            let reach = found.as_ref().map_or(f32::INFINITY, |h| h.t);
            // An indirect render leaves out the lights' single scattering too (drawn either way).
            let (scattered, onward) = through_fog(scene, fog, &ray, reach, rng);
            if direct_kept {
                radiance += beta * scattered;
            }
            if let Some((ray, weight)) = onward.filter(|(_, w)| w.max_element() > 0.0) {
                paths.offer(ray, beta * weight, rng);
            }
            beta *= fog.transmittance(ray.origin, ray.dir, reach);
        }
        let Some(hit) = found else {
            let camera_miss = bounce == 0 && last_pdf.is_none();
            if !direct_kept {
                // An indirect render's camera misses are black.
            } else if camera_miss && !scene.sky_visible {
                radiance += beta * scene.camera.clear / exposure;
            } else if let Some(background) = scene.background.filter(|_| camera_miss) {
                radiance += beta * background;
            } else if let Some(env) = &scene.environment {
                let w = last_pdf.map_or(1.0, |p| power(p, env.pdf(ray.dir)));
                let sky = scene.sky_radiance(env, ray.dir);
                radiance += FireflyCap::limit(cap, beta * sky * w, bounce);
            }
            break;
        };
        let surf = surface(scene, &ray, &hit);
        let m = &scene.materials[surf.material as usize];
        let on_camera = bounce == 0 && last_pdf.is_none();
        let point = (&surf, hit.instance, -ray.dir);
        let sh = match pixel.filter(|_| on_camera) {
            Some(pixel) => {
                let reads = fog_path.is_some() && m.scene_reads.any();
                let behind = reads.then_some((&mut *rng, (s, cap)));
                shade_on_screen(scene, m, point, pixel, behind)
            }
            None => Shading::at(scene, m, &surf.at, hit.instance, -ray.dir),
        };
        match meet(m, &sh, rng) {
            Meet::Through(weight) if passes < MAX_PASSES => {
                passes += 1;
                beta *= weight;
                ray.origin = surf.p + ray.dir * offset(surf.p);
                continue;
            }
            Meet::Through(_) => {}
            Meet::Surface(weight) => beta *= weight,
        }
        passes = 0;
        // The material's own fog replaces the scene's (M21 21.81, as the renderer's `fogged`): its
        // unlit colour over its amount of what the camera sees there.
        if bounce == 0
            && m.source.fog
            && let Some([r, g, b, a]) = sh.fog
        {
            let a = a.clamp(0.0, 1.0);
            radiance += beta * Vec3::new(r, g, b).max(Vec3::ZERO) * a / exposure;
            beta *= 1.0 - a;
        }
        if m.unlit {
            let shown = sh.program.unlit();
            if direct_kept {
                radiance += beta * (shown.color + shown.emissive) / exposure;
            }
            break;
        }
        if direct_kept && sh.emission.max_element() > 0.0 {
            let w = last_pdf.map_or(1.0, |p| power(p, emitter_pdf(scene, &surf, ray.dir)));
            radiance += FireflyCap::limit(cap, beta * sh.emission * w, bounce);
        }
        if bounce >= s.max_bounces {
            break;
        }
        let v = -ray.dir;
        let arriving = direct(scene, &surf, &sh, v, rng, (direct_kept, bounce > 0));
        radiance += FireflyCap::limit(cap, beta * arriving, bounce + 1);
        let Some((l, pdf)) = sample_bsdf(&sh, surf.n, v, rng) else {
            break;
        };
        if l.dot(surf.ng) <= 0.0 || pdf <= 0.0 {
            break;
        }
        let f = sh.program.eval(surf.n, v, l).color;
        if f.max_element() <= 0.0 {
            break;
        }
        beta *= f / pdf;
        last_pdf = Some(pdf);
        bounce += 1;
        if bounce >= 3 {
            let survive = beta.max_element().min(0.95);
            if rng.next_f32() >= survive {
                break;
            }
            beta /= survive;
        }
        ray = Ray {
            origin: surf.p + surf.ng * offset(surf.p),
            dir: l,
            t_min: 0.0,
            t_max: f32::INFINITY,
        };
    }
    radiance
}

/// A camera segment's hit shaded at `pixel`; with `behind` (its own path's sample stream and
/// settings) it reads what is behind it, else nothing.
fn shade_on_screen<'a>(
    scene: &'a Scene,
    m: &'a SceneMaterial,
    (surf, instance, view): (&Surface, u32, Vec3),
    pixel: [f32; 2],
    behind: Option<(&mut SampleStream, (&'a Settings, Option<f32>))>,
) -> Shading<'a> {
    let point = (&surf.at, instance, view);
    let Some((rng, settings)) = behind else {
        let screen = OnScreen {
            pixel,
            behind: &concordia_material_graph::NoScene,
        };
        return Shading::on(scene, m, point, Some(screen));
    };
    let (forward, eye) = camera_frame(scene);
    let source = Behind {
        scene,
        settings,
        rng: RefCell::new(rng),
        depth: (surf.p - eye).dot(forward),
    };
    let screen = OnScreen {
        pixel,
        behind: &source,
    };
    Shading::on(scene, m, point, Some(screen))
}

/// What a path does at a surface.
enum Meet {
    /// Passes through a cut-out (below its cutoff) or a translucent surface, its throughput
    /// scaled by this (per channel: a modulating surface tints it).
    Through(Vec3),
    /// Meets it, its throughput scaled by this.
    Surface(f32),
}

/// Whether the path passes `m` at a point shaded `sh`. A translucent surface shows its shading
/// over `behind` × what is behind it (as the rasterizer blends it), so the path meets it with
/// probability `q`, weighed 1 / q, and else passes, weighed `behind` / (1 − q). A blended surface
/// uses q = alpha (its shading is premultiplied, so on average it shows alpha × the surface, M9
/// 9.8a1); additive (behind 1) and premultiplied (behind 1 − alpha) ones, whose shading isn't
/// alpha × a surface, use q = 1/2 (M21 21.12). A modulating one is always passed, what is behind
/// it multiplied by `lerp(1, unlit colour, alpha)`.
fn meet(m: &SceneMaterial, sh: &Shading, rng: &mut SampleStream) -> Meet {
    if m.alpha == AlphaMode::Opaque {
        return Meet::Surface(1.0);
    }
    let alpha = sh.program.unlit().alpha;
    match m.alpha {
        AlphaMode::Opaque => Meet::Surface(1.0),
        AlphaMode::Mask { cutoff } if alpha < cutoff => Meet::Through(Vec3::ONE),
        AlphaMode::Mask { .. } => Meet::Surface(1.0),
        AlphaMode::Blend => match rng.next_f32() {
            u if u >= alpha => Meet::Through(Vec3::ONE),
            // u < alpha, so alpha > 0.
            _ => Meet::Surface(1.0 / alpha),
        },
        AlphaMode::Additive => split(1.0, rng),
        AlphaMode::Premultiplied => split(1.0 - alpha, rng),
        AlphaMode::Modulate => {
            let shown = sh.program.unlit();
            Meet::Through(Vec3::ONE.lerp(shown.color + shown.emissive, alpha))
        }
    }
}

/// An even split between meeting a translucent surface and passing it with `behind` of the light.
fn split(behind: f32, rng: &mut SampleStream) -> Meet {
    match rng.next_f32() < 0.5 {
        true => Meet::Surface(2.0),
        false => Meet::Through(Vec3::splat(2.0 * behind)),
    }
}

/// The light a shadow ray carries past a surface it meets, per channel: none past an opaque one or
/// a cut-out at or above its cutoff, all past one below it or an additive one, its hue ×
/// (1 − alpha) past a blended or premultiplied one (`blended_transmittance`, M10 10.3).
fn shadow_through(scene: &Scene, hit: &InstanceHit, view: Vec3) -> Vec3 {
    let inst = &scene.instances[hit.instance as usize];
    let m = &scene.materials[inst.material as usize];
    if m.alpha == AlphaMode::Opaque {
        return Vec3::ZERO;
    }
    let at = scene.uv_point(hit.instance, hit.prim, hit.u, hit.w);
    let shown = Shading::at(scene, m, &at, hit.instance, view)
        .program
        .unlit();
    match m.alpha {
        AlphaMode::Opaque => Vec3::ZERO,
        AlphaMode::Mask { cutoff } => Vec3::splat(f32::from(u8::from(shown.alpha < cutoff))),
        AlphaMode::Blend | AlphaMode::Premultiplied => {
            concordia_material::blended_transmittance(shown.color, shown.alpha)
        }
        AlphaMode::Additive | AlphaMode::Modulate => Vec3::ONE,
    }
}

/// Light arriving directly from the lights, the sky and one emitting triangle (MIS-weighted
/// against BSDF sampling for the last two); the lights' only when `lights` (their random numbers
/// are drawn either way, so the sample streams don't change). Each light's specular scale scales
/// its highlight and, when `bounced` (the path met a surface before), its indirect scale its light
/// (M21 21.81).
fn direct(
    scene: &Scene,
    surf: &Surface,
    sh: &Shading,
    v: Vec3,
    rng: &mut SampleStream,
    (lights, bounced): (bool, bool),
) -> Vec3 {
    // A material that receives no shadows (M21 21.48) sees every light unblocked.
    let receives = scene.materials[surf.material as usize]
        .source
        .receive_shadows;
    let transmittance = |scene: &Scene, surf: &Surface, l: Vec3, dist: f32| match receives {
        true => transmittance(scene, surf, l, dist),
        false => Vec3::ONE,
    };
    let mut sum = Vec3::ZERO;
    for light in &scene.lights {
        if let Some((l, dist, irradiance)) = arriving(light, surf.p)
            && l.dot(surf.ng) > 0.0
        {
            let (shadow_l, shadow_dist) = toward_size(light, surf.p, (l, dist), rng);
            if lights && shadow_l.dot(surf.ng) > 0.0 {
                let through = transmittance(scene, surf, shadow_l, shadow_dist);
                let scales = light.scales();
                let through = through * if bounced { scales.indirect } else { 1.0 };
                if through.max_element() > 0.0 {
                    sum += match sh.program.custom_lit() {
                        false => {
                            let f = sh.program.eval_scaled(surf.n, v, l, scales.specular);
                            f.color * irradiance * through
                        }
                        true => {
                            custom_lit(scene, sh, (surf.n, v), light, (l, irradiance * through))
                        }
                    };
                }
            }
        }
    }
    if let Some(env) = &scene.environment {
        let e = env.sample(rng.next_f32(), rng.next_f32());
        let through = match e.pdf > 0.0 && e.dir.dot(surf.ng) > 0.0 {
            true => transmittance(scene, surf, e.dir, f32::INFINITY),
            false => Vec3::ZERO,
        };
        if through.max_element() > 0.0 {
            let f = sh.program.eval(surf.n, v, e.dir).color;
            let w = power(e.pdf, bsdf_pdf(sh, surf.n, v, e.dir));
            sum += f * scene.sky_radiance(env, e.dir) / e.pdf * w * through;
        }
    }
    let (u0, u1, u2) = (rng.next_f32(), rng.next_f32(), rng.next_f32());
    if let Some((l, dist, le, pdf)) = sample_emitter(scene, surf.p, u0, u1, u2)
        && l.dot(surf.ng) > 0.0
    {
        let through = transmittance(scene, surf, l, dist);
        if through.max_element() > 0.0 {
            let f = sh.program.eval(surf.n, v, l).color;
            let w = power(pdf, bsdf_pdf(sh, surf.n, v, l));
            sum += f * le / pdf * w * through;
        }
    }
    sum
}

/// A custom-lit program lit by `light` from `l` (M21 21.16), arriving as `arriving` (its
/// irradiance × the shadow's transmittance): the light's colour, tinted by a coloured shadow, and
/// the rest as attenuation, as the rasterizer passes them to a light model.
fn custom_lit(
    scene: &Scene,
    sh: &Shading,
    (n, v): (Vec3, Vec3),
    light: &Light,
    (l, arriving): (Vec3, Vec3),
) -> Vec3 {
    let (color, directional) = light.color();
    let top = color.max_element();
    let atten = match top > 0.0 {
        true => arriving.max_element() / top,
        false => 0.0,
    };
    let hue = match arriving.max_element() > 0.0 {
        true => arriving / arriving.max_element() * top,
        false => color,
    };
    let sample = LightSample {
        direction: l,
        color: hue,
        attenuation: atten,
        directional,
    };
    let input = sh.input.unwrap_or_default();
    let texel = |k: usize, uv: [f32; 2]| scene.shader_texel(sh.material, k, uv);
    let ramp = |t: &concordia_assets::AssetRef, u: f32| scene.ramp_texel(t, u);
    let inputs = sh.program.light_inputs(&input, &texel, &ramp);
    sh.program.eval_light(n, v, &sample, &inputs).color
}

/// The light the fog scatters once toward the camera along `ray` before `reach` (not yet exposed):
/// one point drawn by optical depth over the segment, lit by every light it sees (M9 9.8a2), and
/// the ray the light the point gathers from the scene arrives along, drawn by the phase function,
/// with its weight (albedo × (1 − T) × the fog's ambient scale; M9 9.8b1, M21 21.111). Always draws one random number, then the lights'
/// as `direct` does, then two for the direction.
fn through_fog(
    scene: &Scene,
    fog: &Fog,
    ray: &Ray,
    reach: f32,
    rng: &mut SampleStream,
) -> (Vec3, Option<(Ray, Vec3)>) {
    let u = rng.next_f32();
    let scatter = 1.0 - fog.transmittance(ray.origin, ray.dir, reach);
    if scatter <= 0.0 {
        return (Vec3::ZERO, None);
    }
    let depth = -(1.0 - u * scatter).max(f32::MIN_POSITIVE).ln();
    let t = fog
        .distance_for_depth(ray.origin, ray.dir, depth)
        .unwrap_or(reach)
        .min(reach);
    let x = ray.origin + ray.dir * t;
    let mut sum = Vec3::ZERO;
    for light in &scene.lights {
        if let Some((l, dist, irradiance)) = arriving(light, x) {
            let (shadow_l, shadow_dist) = toward_size(light, x, (l, dist), rng);
            let through = transmittance_from(scene, x, x, shadow_l, shadow_dist);
            if through.max_element() > 0.0 {
                let volumetric = light.scales().volumetric;
                sum += irradiance * fog.phase(l.dot(ray.dir)) * through * volumetric;
            }
        }
    }
    let weight = Vec3::from_array(fog.albedo) * scatter;
    let (a, b) = (rng.next_f32(), rng.next_f32());
    let onward = Ray {
        origin: x,
        dir: fog.sample_phase(ray.dir, a, b),
        t_min: 0.0,
        t_max: f32::INFINITY,
    };
    (weight * sum, Some((onward, weight * fog.ambient_scale)))
}

/// The shadow ray for a light with a size (M4 4.7d): a direction uniform by solid angle in the cone
/// the sun's disc or the light's sphere subtends, and the distance to the sphere's near surface
/// along it; `centre` (direction, distance) unchanged for a hard light or from inside the sphere.
/// Draws random numbers only for a sized light, so hard lights keep their sample streams. The ray
/// stops where things near the light cast no shadow (`Light::near_reach`).
fn toward_size(light: &Light, p: Vec3, centre: (Vec3, f32), rng: &mut SampleStream) -> (Vec3, f32) {
    let (l, dist) = toward_surface(light, p, centre, rng);
    (l, (dist - light.near_reach(l)).max(0.0))
}

/// [`toward_size`] to the light's surface itself.
fn toward_surface(
    light: &Light,
    p: Vec3,
    centre: (Vec3, f32),
    rng: &mut SampleStream,
) -> (Vec3, f32) {
    let (l, dist) = centre;
    let (cos_max, radius) = match *light {
        Light::Sun { angular_radius, .. } if angular_radius > 0.0 => (angular_radius.cos(), 0.0),
        Light::Point {
            radius, position, ..
        }
        | Light::Spot {
            radius, position, ..
        } if radius > 0.0 && position.distance(p) > radius => {
            let s = radius / dist;
            ((1.0 - s * s).sqrt(), radius)
        }
        _ => return centre,
    };
    let (u, w) = (rng.next_f32(), rng.next_f32());
    let cos_t = 1.0 - u * (1.0 - cos_max);
    let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
    let phi = std::f32::consts::TAU * w;
    let (t, b) = orthonormal(l);
    let dir = (t * (phi.cos() * sin_t) + b * (phi.sin() * sin_t) + l * cos_t).normalize();
    let reach = match dist.is_finite() {
        true => {
            dist * cos_t
                - (radius * radius - dist * dist * sin_t * sin_t)
                    .max(0.0)
                    .sqrt()
        }
        false => f32::INFINITY,
    };
    (dir, reach)
}

/// Two unit vectors perpendicular to `n` and to each other.
fn orthonormal(n: Vec3) -> (Vec3, Vec3) {
    let t = n.any_orthonormal_vector();
    (t, n.cross(t))
}

/// Direction to the light, distance, and irradiance it delivers (perpendicular to `l`).
fn arriving(light: &Light, p: Vec3) -> Option<(Vec3, f32, Vec3)> {
    match *light {
        Light::Point {
            position,
            intensity,
            range,
            falloff,
            ..
        } => {
            let to = position - p;
            let d2 = to.length_squared();
            let d = d2.sqrt();
            let e = intensity * distance_window_pow(d2, range, falloff);
            (d > 0.0).then(|| (to / d, d, e))
        }
        Light::Spot {
            position,
            axis,
            intensity,
            range,
            cone,
            falloff,
            ..
        } => {
            let to = position - p;
            let d2 = to.length_squared();
            let d = d2.sqrt();
            let l = to / d.max(f32::MIN_POSITIVE);
            let a = cone.attenuation((-l).dot(axis));
            let e = intensity * distance_window_pow(d2, range, falloff) * a;
            (d > 0.0 && a > 0.0).then_some((l, d, e))
        }
        Light::Sun {
            travel,
            illuminance,
            ..
        } => Some((-travel, f32::INFINITY, illuminance)),
    }
}

/// The fraction of light reaching the surface from the point `dist` along `l` (or from anywhere
/// along `l` when `dist` is infinite). The shadow ray starts off the surface and is aimed at that
/// point itself, so the offset never eats into the margin before the target.
fn transmittance(scene: &Scene, surf: &Surface, l: Vec3, dist: f32) -> Vec3 {
    transmittance_from(scene, surf.p + surf.ng * offset(surf.p), surf.p, l, dist)
}

/// The fraction of light reaching `origin` from the point `dist` along `l` from `p`: 1 when
/// nothing lies between, else the product of what each surface between lets through
/// (`shadow_through`).
fn transmittance_from(scene: &Scene, origin: Vec3, p: Vec3, l: Vec3, dist: f32) -> Vec3 {
    if dist <= 0.0 {
        return Vec3::ONE;
    }
    let (dir, t_max) = if dist.is_finite() {
        (p + l * dist - origin, 1.0 - 1e-4)
    } else {
        (l, f32::INFINITY)
    };
    let mut ray = Ray {
        origin,
        dir,
        t_min: 0.0,
        t_max,
    };
    if !scene.accel.occluded(&ray) {
        return Vec3::ONE;
    }
    let length = dir.length();
    let mut through = Vec3::ONE;
    for _ in 0..MAX_PASSES {
        let Some(hit) = scene.accel.intersect(&ray) else {
            return through;
        };
        through *= shadow_through(scene, &hit, -ray.dir);
        if through.max_element() <= 0.0 {
            return Vec3::ZERO;
        }
        ray.t_min = hit.t + offset(origin + dir * hit.t) / length;
    }
    Vec3::ZERO
}

/// One point on an emitting triangle (picked by area): direction, distance, emission as authored,
/// and density per solid angle.
fn sample_emitter(
    scene: &Scene,
    p: Vec3,
    u0: f32,
    u1: f32,
    u2: f32,
) -> Option<(Vec3, f32, Vec3, f32)> {
    let cdf = &scene.emitter_cdf;
    if cdf.is_empty() {
        return None;
    }
    let k = cdf
        .partition_point(|c| *c <= u0)
        .saturating_sub(1)
        .min(scene.emitters.len() - 1);
    let e = &scene.emitters[k];
    let (su, sv) = (u1.sqrt(), u2);
    let q = e.v[0] * (1.0 - su) + e.v[1] * (su * (1.0 - sv)) + e.v[2] * (su * sv);
    let to = q - p;
    let d2 = to.length_squared();
    let d = d2.sqrt();
    if d <= 0.0 {
        return None;
    }
    let l = to / d;
    let normal = (e.v[1] - e.v[0]).cross(e.v[2] - e.v[0]).normalize_or_zero();
    let cos_l = normal.dot(l).abs();
    if cos_l <= 0.0 {
        return None;
    }
    let pdf = d2 / (cos_l * total_emitter_area(scene));
    let m = &scene.materials[scene.instances[e.instance as usize].material as usize];
    let at = scene.uv_point(e.instance, e.prim, su * (1.0 - sv), su * sv);
    Some((
        l,
        d,
        Shading::at(scene, m, &at, e.instance, -l).emission,
        pdf,
    ))
}

fn total_emitter_area(scene: &Scene) -> f32 {
    scene
        .emitters
        .iter()
        .map(|e| e.area)
        .sum::<f32>()
        .max(f32::MIN_POSITIVE)
}

/// The density, per solid angle, with which emitter sampling would have picked the point a BSDF
/// ray just hit (arriving along `dir`).
fn emitter_pdf(scene: &Scene, surf: &Surface, dir: Vec3) -> f32 {
    if scene.emitters.is_empty() {
        return 0.0;
    }
    let cos_l = surf.ng.dot(-dir).abs();
    if cos_l <= 0.0 {
        return 0.0;
    }
    surf.t * surf.t / (cos_l * total_emitter_area(scene))
}

/// A direction from the cosine/GGX mixture and its density.
fn sample_bsdf(sh: &Shading, n: Vec3, v: Vec3, rng: &mut SampleStream) -> Option<(Vec3, f32)> {
    let (choice, u, w) = (rng.next_f32(), rng.next_f32(), rng.next_f32());
    let lobes = &sh.lobes;
    let l = if lobes.is_empty() || choice < 0.5 {
        cosine(n, u, w)
    } else {
        let k = (((choice - 0.5) * 2.0 * lobes.len() as f32) as usize).min(lobes.len() - 1);
        let h = importance_ggx((u, w), n, lobes[k]);
        let l = 2.0 * v.dot(h) * h - v;
        l.normalize_or_zero()
    };
    (l != Vec3::ZERO).then(|| (l, bsdf_pdf(sh, n, v, l)))
}

/// The mixture's density for `l`: half cosine, half spread over the slabs' GGX lobes.
fn bsdf_pdf(sh: &Shading, n: Vec3, v: Vec3, l: Vec3) -> f32 {
    let cos = n.dot(l).max(0.0) / PI;
    let lobes = &sh.lobes;
    if lobes.is_empty() {
        return cos;
    }
    let h = (v + l).normalize_or_zero();
    let (noh, voh) = (n.dot(h).max(0.0), v.dot(h).abs().max(1e-6));
    let ggx: f32 = lobes
        .iter()
        .map(|&a| d_ggx(noh, a) * noh / (4.0 * voh))
        .sum::<f32>()
        / lobes.len() as f32;
    0.5 * cos + 0.5 * ggx
}

fn d_ggx(noh: f32, a: f32) -> f32 {
    let a2 = a * a;
    let f = noh * noh * (a2 - 1.0) + 1.0;
    a2 / (PI * f * f)
}

/// A cosine-distributed direction around `n`.
fn cosine(n: Vec3, u: f32, w: f32) -> Vec3 {
    let (r, phi) = (u.sqrt(), 2.0 * PI * w);
    let up = if n.z.abs() < 0.999 { Vec3::Z } else { Vec3::X };
    let tx = up.cross(n).normalize();
    let ty = n.cross(tx);
    (tx * (r * phi.cos()) + ty * (r * phi.sin()) + n * (1.0 - u).max(0.0).sqrt()).normalize()
}

/// Veach's power heuristic (β = 2) for a sample drawn with density `a` against one of `b`.
fn power(a: f32, b: f32) -> f32 {
    let (a2, b2) = (a * a, b * b);
    if a2 + b2 > 0.0 { a2 / (a2 + b2) } else { 0.0 }
}

/// How far to move off a surface at `p` so rays don't hit it again.
fn offset(p: Vec3) -> f32 {
    1e-4 * (1.0 + p.abs().max_element())
}
