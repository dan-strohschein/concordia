//! M10's gate scenes (`examples/m10-shadows`) through the Engine API, shared by
//! `tests/gates/m10_*.rs`: open one headless with the gate's settings, find its entities by name,
//! move its movers along the gate's scripted sequence, render frames and read `render.stats`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_testkit::golden::RgbaImage;
use serde_json::{Value, json};

use crate::scene_build::{Result, SceneBuilder};

/// The project, from the repository root.
pub const PROJECT: &str = "examples/m10-shadows";
/// The gate's actor.
pub const ACTOR: &str = "tool:m10-gate";

/// One of M10's gate scenes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateScene {
    /// 20 shadowed lanterns over about 2,000 crates, 32 walkers in the aisles.
    LanternHall,
    /// M4's arena under 48 shadowed lights (16 moving) with 64 characters, isometric.
    SpellArena,
    /// Stained glass in the sun, a translucent screen in fog, alpha-cutout foliage.
    GlassHall,
    /// M4's arena under its eight 0.4 m lights, close on the rubble (sized lights).
    Rubble,
}

impl GateScene {
    /// Every gate scene.
    pub const ALL: [Self; 4] = [
        Self::LanternHall,
        Self::SpellArena,
        Self::GlassHall,
        Self::Rubble,
    ];

    /// Its file, project-relative.
    pub fn path(self) -> &'static str {
        match self {
            Self::LanternHall => "scenes/lantern_hall.scene.ron",
            Self::SpellArena => "scenes/spell_arena.scene.ron",
            Self::GlassHall => "scenes/glass_hall.scene.ron",
            Self::Rubble => "scenes/rubble.scene.ron",
        }
    }

    /// Its short name (references are `m10_<name>_<view>`).
    pub fn name(self) -> &'static str {
        match self {
            Self::LanternHall => "lantern_hall",
            Self::SpellArena => "spell_arena",
            Self::GlassHall => "glass_hall",
            Self::Rubble => "rubble",
        }
    }
}

/// How a gate scene is opened.
#[derive(Debug, Clone)]
pub struct Settings {
    /// `render.set_shadows` technique (`vsm` or `csm`).
    pub shadows: &'static str,
    /// `render.set_temporal` backend (`off` or `own`).
    pub temporal: &'static str,
    /// `[render.vsm] cache` (off: the oracle).
    pub cache: bool,
    /// Device features hidden (None: `CONCORDIA_CAPS_MASK`'s).
    pub mask: Option<concordia_rhi::CapsMask>,
    /// `[render.vsm] max_local_lights` (None: the default, 64).
    pub max_local_lights: Option<u8>,
}

impl Default for Settings {
    /// VSM with its cache, no temporal resolve (still frames), GI off (set on open).
    fn default() -> Self {
        Self {
            shadows: "vsm",
            temporal: "off",
            cache: true,
            mask: None,
            max_local_lights: None,
        }
    }
}

/// The glass hall's windows in its south wall (z = 5, 1.6–4.0 m up, 2.4 m wide): name, material
/// (None: an open window), centre x.
pub const WINDOWS: [(&str, Option<&str>, f32); 4] = [
    ("Glass red", Some("glass_red"), -6.0),
    ("Glass amber", Some("glass_amber"), -2.0),
    ("Window open", None, 2.0),
    ("Glass blue", Some("glass_blue"), 6.0),
];

/// The direction the glass hall's sun shines along (not normalised).
pub const GLASS_HALL_SUN: [f32; 3] = [0.0, -0.6, -0.8];

/// The middle of the patch window `x`'s sunbeam lights on the glass hall's floor.
pub fn sun_patch(x: f32) -> [f32; 3] {
    let [_, dy, dz] = GLASS_HALL_SUN;
    let t = 2.8 / -dy;
    [x, 0.0, 5.0 + dz * t]
}

/// The glass hall's casting smoke (M10 10.3b): `Smoke puff`, [`SMOKE_SPRITES`] coincident
/// sprites of alpha [`SMOKE_ALPHA`], [`SMOKE_SIZE`] m wide and grey (hue white), on the amber
/// window's sunbeam 2.2 m up, so their shadow falls on the middle of the beam's floor patch.
pub const SMOKE_SPRITES: u32 = 4;
/// Each smoke sprite's alpha.
pub const SMOKE_ALPHA: f32 = 0.25;
/// Each smoke sprite's width and height in metres.
pub const SMOKE_SIZE: f32 = 1.2;
/// The smoke's height above the floor.
const SMOKE_HEIGHT: f32 = 2.2;

/// Where the smoke puff stands: on the sun's line through the amber window's floor patch.
pub fn smoke_puff() -> [f32; 3] {
    let [x, _, z] = sun_patch(WINDOWS[1].2);
    let [_, dy, dz] = GLASS_HALL_SUN;
    let t = SMOKE_HEIGHT / -dy;
    [x, SMOKE_HEIGHT, z - dz * t]
}

/// The light the smoke lets through (analytic: the path tracer has no particles): its sprites
/// stack on the sun's line, each passing its hue (white) × (1 − alpha).
pub fn smoke_through() -> f32 {
    (1.0 - SMOKE_ALPHA).powi(SMOKE_SPRITES as i32)
}

/// The light the glass hall's smoke puff lets through to the floor under it, per channel and as
/// luminance (the amber beam leaves blue dim, so its ratio carries 8-bit noise): the
/// beam's floor patch in play after the smoke has spawned (a few ticks, drawn a frame a tick, as
/// particles simulate only in drawn frames) over the same patch in the edit world, which holds no
/// particles. The fog is cleared first (its in-scatter on the way to the camera would mix in), and
/// the camera maps tones linearly.
pub fn smoke_lets_through(o: &mut Opened) -> Result<([f32; 3], f32)> {
    // Linear tone mapping (AgX bends ratios) at an exposure that keeps the lit floor unclipped.
    for (component, patch) in [
        ("Fog", json!({"density": 0.0})),
        (
            "Camera",
            json!({"tonemap": "Linear", "exposure_ev100": 11.0}),
        ),
    ] {
        for row in o.builder().rows(&[component])? {
            o.call(
                "component.patch",
                json!({"entity": row["id"], "component": component, "actor": ACTOR,
                    "patch": patch}),
            )?;
        }
    }
    let floor = sun_patch(WINDOWS[1].2);
    let looking = ([floor[0], 1.2, floor[2] + 0.15], floor, 60.0);
    let size = (160, 160);
    let (eye, target, fov) = looking;
    let shot = |o: &mut Opened, world: &str| {
        let mut params = json!({"width": size.0, "height": size.1, "world": world});
        params["view"] = view(eye, target, fov);
        o.builder().screenshot(params)
    };
    let open = shot(o, "edit")?;
    for _ in 0..3 {
        o.call("sim.step", json!({"ticks": 1}))?;
        shot(o, "play")?;
    }
    let shaded = shot(o, "play")?;
    let pixels = floor_pixels(looking, size, floor, [0.25, 0.25], 9);
    let (Some(a), Some(b)) = (mean_rgb(&shaded, &pixels), mean_rgb(&open, &pixels)) else {
        return Err("the floor patch is out of view".into());
    };
    if b.iter().any(|c| *c > 0.9) || b.iter().all(|c| *c < 0.02) {
        return Err(format!("the lit patch {b:?} is clipped or too dark to measure").into());
    }
    let rgb = [0, 1, 2].map(|c| a[c] / b[c].max(1e-6));
    Ok((rgb, luminance(a) / luminance(b)))
}

/// A free view: eye, target and vertical field of view in degrees.
pub type Looking = ([f32; 3], [f32; 3], f32);

/// The repository's absolute path to the project.
pub fn project() -> PathBuf {
    crate::repo_root().join(PROJECT)
}

/// Whether a device runs here (the environment's backend probes).
pub fn gpu() -> bool {
    use concordia_rhi_select::{choose_from_env, probe};
    choose_from_env(Default::default()).is_ok_and(|b| probe(b).is_ok())
}

/// Why this device can't run VSM with `CONCORDIA_CAPS_MASK`'s features hidden, by the renderer's
/// own test (None: it can, or no device runs here).
pub fn vsm_unavailable() -> Option<&'static str> {
    use concordia_rhi_select::{CAPS_MASK_ENV, choose_from_env, mask_from, probe};
    let backend = choose_from_env(Default::default()).ok()?;
    let mask = mask_from(std::env::var(CAPS_MASK_ENV).ok().as_deref())
        .expect("a valid CONCORDIA_CAPS_MASK");
    let caps = probe(backend).ok()?.masked(&mask);
    concordia_render::vsm::supported(&caps).err()
}

/// Prints that gate check `what` is skipped on the CSM fallback (VSM off for `reason`).
pub fn skip_on_csm(what: &str, reason: &str) {
    println!("m10 gate: skipped on the CSM fallback ({reason}): {what}");
}

/// The message of a gate item that needs a later M10 step.
pub fn needs(step: &str, what: &str) -> String {
    format!("needs M10 {step}: {what}")
}

/// An open gate scene (on a copy of the project): the engine, its entities by name and where
/// the movers started.
pub struct Opened {
    b: SceneBuilder,
    ids: BTreeMap<String, Value>,
    starts: BTreeMap<String, [f32; 3]>,
    /// The project copy the engine works on (removed when dropped).
    _copy: tempfile::TempDir,
}

/// Whether entity `name` moves in the scripted sequence (walkers, characters, moving lights and
/// the moving glass).
pub fn is_mover(name: &str) -> bool {
    ["Walker", "Character", "Moving"]
        .iter()
        .any(|p| name.starts_with(p))
}

impl Opened {
    /// Opens `scene` with `settings`: generated meshes restored, the technique, temporal resolve
    /// and GI (off: direct light, as the references) set for the session.
    pub fn open(scene: GateScene, settings: &Settings) -> Result<Self> {
        std::env::set_current_dir(crate::repo_root())?;
        // A copy: the gate moves entities, and engines on one project share its scenes' journals.
        let copy = tempfile::tempdir()?;
        crate::copy_example("m10-shadows", copy.path())?;
        let mut loaded = concordia_app::Project::load(copy.path())?;
        if let Some(mask) = settings.mask {
            loaded = loaded.with_caps_mask(mask);
        }
        loaded.manifest.journal.sync = false;
        let vsm = &mut loaded
            .manifest
            .render
            .get_or_insert_with(Default::default)
            .vsm;
        vsm.cache = settings.cache;
        if let Some(max) = settings.max_local_lights {
            vsm.max_local_lights = max;
        }
        let mut b = SceneBuilder::open_project(loaded, ACTOR, "m10-gate")?;
        b.call("gen.restore", json!({"actor": ACTOR}))?;
        b.call("scene.open", json!({"path": scene.path(), "discard": true}))?;
        for (method, params) in [
            ("render.set_temporal", json!({"backend": settings.temporal})),
            ("render.set_shadows", json!({"technique": settings.shadows})),
            ("render.set_gi", json!({"technique": "off"})),
        ] {
            b.call(method, params)?;
        }
        let mut opened = Self {
            b,
            ids: BTreeMap::new(),
            starts: BTreeMap::new(),
            _copy: copy,
        };
        opened.index()?;
        Ok(opened)
    }

    /// Records every named entity's id and each mover's starting translation.
    /// Opens `scene` in the same engine instead (its entities indexed anew): one project copy and
    /// one restore of the generated meshes for several scenes.
    pub fn switch(&mut self, scene: GateScene) -> Result<()> {
        self.b
            .call("scene.open", json!({"path": scene.path(), "discard": true}))?;
        self.ids.clear();
        self.starts.clear();
        self.index()
    }

    fn index(&mut self) -> Result<()> {
        for row in self.b.rows(&["Name", "Transform"])? {
            let name = row["components"]["Name"]
                .as_str()
                .ok_or("a name")?
                .to_owned();
            if is_mover(&name) {
                let t = &row["components"]["Transform"]["translation"];
                let at: [f32; 3] = serde_json::from_value(t.clone())?;
                self.starts.insert(name.clone(), at);
            }
            self.ids.insert(name, row["id"].clone());
        }
        Ok(())
    }

    /// The engine on the scene.
    pub fn builder(&mut self) -> &mut SceneBuilder {
        &mut self.b
    }

    /// Calls `method` with `params`.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.b.call(method, params)
    }

    /// Entity `name`'s id.
    pub fn id(&self, name: &str) -> Result<Value> {
        self.ids
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no entity named {name:?}").into())
    }

    /// The movers' names, in order.
    pub fn movers(&self) -> Vec<String> {
        self.starts.keys().cloned().collect()
    }

    /// Where mover `name` started.
    pub fn start(&self, name: &str) -> Result<[f32; 3]> {
        self.starts
            .get(name)
            .copied()
            .ok_or_else(|| format!("{name:?} is no mover").into())
    }

    /// Moves entity `name` to `at` (its rotation and scale kept).
    pub fn place(&mut self, name: &str, at: [f32; 3]) -> Result<()> {
        let id = self.id(name)?;
        self.b.call(
            "component.patch",
            json!({"entity": id, "component": "Transform", "actor": ACTOR,
                "patch": {"translation": at}}),
        )?;
        Ok(())
    }

    /// Patches component `component` of entity `name` with `patch`.
    pub fn patch(&mut self, name: &str, component: &str, patch: Value) -> Result<()> {
        let id = self.id(name)?;
        self.b.call(
            "component.patch",
            json!({"entity": id, "component": component, "actor": ACTOR, "patch": patch}),
        )?;
        Ok(())
    }

    /// Puts every mover where the scripted sequence has it at frame `k`.
    pub fn script(&mut self, k: u32) -> Result<()> {
        for (i, name) in self.movers().into_iter().enumerate() {
            let at = scripted(self.start(&name)?, i, k);
            self.place(&name, at)?;
        }
        Ok(())
    }

    /// One frame of `width` × `height` from the scene camera, or `view` when given, in view mode
    /// `mode` (None: lit).
    pub fn frame(
        &mut self,
        size: (u32, u32),
        view: Option<&Value>,
        mode: Option<&str>,
    ) -> Result<RgbaImage> {
        let mut params = json!({"width": size.0, "height": size.1});
        if let Some(view) = view {
            params["view"] = view.clone();
        }
        if let Some(mode) = mode {
            params["view_mode"] = json!(mode);
        }
        self.b.screenshot(params)
    }

    /// One frame continuing offscreen view `history`'s temporal history and shadow cache (the
    /// scene camera, or `view` when given), as a viewport's next frame: no fresh settle.
    pub fn next_frame(
        &mut self,
        size: (u32, u32),
        view: Option<&Value>,
        history: u64,
    ) -> Result<RgbaImage> {
        let mut params = json!({"width": size.0, "height": size.1, "history": history});
        if let Some(view) = view {
            params["view"] = view.clone();
        }
        self.b.screenshot(params)
    }

    /// `render.stats`'s `frame.shadows` after the last frame.
    pub fn shadows(&mut self) -> Result<Value> {
        Ok(self.b.call("render.stats", json!({}))?["frame"]["shadows"].clone())
    }

    /// The rows of the lights of kind `component` (`PointLight`, `SpotLight`) with shadows on.
    pub fn shadowed(&mut self, component: &str) -> Result<Vec<Value>> {
        Ok(self
            .b
            .rows(&[component, "Name"])?
            .into_iter()
            .filter(|r| !r["components"][component]["shadows"].is_null())
            .collect())
    }

    /// Asserts the last frame ran the CSM fallback for `reason`, counting every shadowed local
    /// light as left unshadowed (S2: no silent loss).
    pub fn assert_csm_fallback(&mut self, reason: &str) {
        let lights =
            self.shadowed("PointLight").unwrap().len() + self.shadowed("SpotLight").unwrap().len();
        let s = self.shadows().unwrap();
        println!(
            "m10 gate: the CSM fallback ({reason}) leaves {lights} shadowed local lights unshadowed: {s}"
        );
        assert_eq!(s["technique"], "csm", "{s}");
        assert_eq!(s["reason"], reason, "{s}");
        assert_eq!(
            s["local_lights_unshadowed_by_fallback"], lights as u64,
            "{s}"
        );
    }
}

/// Where a mover that started at `start` is at frame `k` of the scripted sequence: a slow
/// back-and-forth along x of 1.2 m, phased by its index `i`, so movers keep their aisles.
pub fn scripted(start: [f32; 3], i: usize, k: u32) -> [f32; 3] {
    let phase = i as f32 * 0.7;
    let t = std::f32::consts::TAU * k as f32 / 150.0 + phase;
    [start[0] + 1.2 * (t.sin() - phase.sin()), start[1], start[2]]
}

/// A free view as `capture.screenshot` takes it: from `eye` to `target`, `fov_y_degrees` high.
pub fn view(eye: [f32; 3], target: [f32; 3], fov_y_degrees: f32) -> Value {
    json!({"eye": eye, "target": target, "projection": {"Perspective": {
        "fov_y": fov_y_degrees.to_radians(), "near": 0.1, "far": 1000.0}}})
}

/// Where world point `point` lands in a `size` image seen from `eye` towards `target` with a
/// vertical field of view of `fov_y_degrees` (None: behind the eye or outside the image).
pub fn pixel_of(
    (eye, target, fov_y_degrees): Looking,
    size: (u32, u32),
    point: [f32; 3],
) -> Option<(u32, u32)> {
    let view = concordia_render::View {
        eye: eye.into(),
        target: target.into(),
        projection: concordia_render::Projection::Perspective {
            fov_y: fov_y_degrees.to_radians(),
            near: 0.1,
            far: 1000.0,
        },
    };
    let [px, py] = view.project(point.into(), size.0 as f32, size.1 as f32)?;
    let inside = (0.0..size.0 as f32).contains(&px) && (0.0..size.1 as f32).contains(&py);
    inside.then_some((px as u32, py as u32))
}

/// The mean linear RGB of `image` at `pixels` (None: no pixels).
pub fn mean_rgb(image: &RgbaImage, pixels: &[(u32, u32)]) -> Option<[f32; 3]> {
    if pixels.is_empty() {
        return None;
    }
    let mut sum = [0.0f32; 3];
    for &(x, y) in pixels {
        let i = ((y * image.width() + x) * 4) as usize;
        for (c, s) in sum.iter_mut().enumerate() {
            *s += srgb_to_linear(image.pixels()[i + c]);
        }
    }
    Some(sum.map(|s| s / pixels.len() as f32))
}

/// Relative luminance of linear `rgb`.
pub fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// An 8-bit sRGB value as linear.
fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The pixels a `size` image from `view` shows of a world grid `n` × `n` over the rectangle
/// centred at `centre` spanning `half` either way along x and z (y fixed).
pub fn floor_pixels(
    view: Looking,
    size: (u32, u32),
    centre: [f32; 3],
    half: [f32; 2],
    n: u32,
) -> Vec<(u32, u32)> {
    let step = |i: u32, h: f32| -h + 2.0 * h * i as f32 / (n - 1).max(1) as f32;
    (0..n)
        .flat_map(|i| (0..n).map(move |j| (i, j)))
        .filter_map(|(i, j)| {
            let p = [
                centre[0] + step(i, half[0]),
                centre[1],
                centre[2] + step(j, half[1]),
            ];
            pixel_of(view, size, p)
        })
        .collect()
}

/// Whether the open glass hall's stained glass tints the sunlit floor under it (red under red, blue
/// under blue, brighter than the floor in a wall's shadow): translucent casters reach the shadow
/// maps as transmittance (10.3); and what was measured.
pub fn stained_glass_tints_the_floor(o: &mut Opened) -> (bool, String) {
    let size = (640, 360);
    let looking = ([0.0, 5.6, -4.6], [0.0, 0.0, 1.0], 70.0);
    let (eye, target, fov) = looking;
    let image = o.frame(size, Some(&view(eye, target, fov)), None).unwrap();
    let patch = |x: f32| {
        let pixels = floor_pixels(looking, size, sun_patch(x), [0.5, 0.6], 9);
        mean_rgb(&image, &pixels).unwrap_or([0.0; 3])
    };
    let [red, blue] = [WINDOWS[0].2, WINDOWS[3].2].map(patch);
    let shade = mean_rgb(
        &image,
        &floor_pixels(looking, size, [0.0, 0.0, -2.0], [0.4, 0.3], 5),
    )
    .unwrap_or([0.0; 3]);
    let note = format!("red patch {red:?}, blue patch {blue:?}, shade {shade:?}");
    (tinted_and_lit(red, blue, shade), note)
}

/// How much a tinted patch's own channel must exceed the opposite one (red over blue under red
/// glass, blue over red under blue glass).
pub const TINT_RATIO: f32 = 1.5;
/// How much brighter than the floor in shade a lit patch must be.
pub const LIT_RATIO: f32 = 2.0;

/// Whether the floor under the red glass (`red`) and the blue glass (`blue`) shows their colours
/// and is lit: brighter than the floor in shade (`shade`) by [`LIT_RATIO`], linear RGB.
pub fn tinted_and_lit(red: [f32; 3], blue: [f32; 3], shade: [f32; 3]) -> bool {
    let tinted = red[0] > TINT_RATIO * red[2] && blue[2] > TINT_RATIO * blue[0];
    let floor = LIT_RATIO * luminance(shade);
    tinted && luminance(red) > floor && luminance(blue) > floor
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::new(width, height, rgba.repeat((width * height) as usize)).unwrap()
    }

    #[test]
    fn pixel_of_leaves_out_points_beside_the_view() {
        let view = ([0.0, 2.0, 10.0], [0.0, 2.0, 0.0], 60.0);
        assert_eq!(
            pixel_of(view, (320, 180), [40.0, 2.0, 0.0]),
            None,
            "far right"
        );
        assert_eq!(pixel_of(view, (320, 180), [0.0, 30.0, 0.0]), None, "far up");
    }

    #[test]
    fn srgb_to_linear_follows_the_srgb_curve() {
        assert_eq!(srgb_to_linear(0), 0.0);
        assert!((srgb_to_linear(255) - 1.0).abs() < 1e-6);
        assert!(
            (srgb_to_linear(10) - 10.0 / 255.0 / 12.92).abs() < 1e-7,
            "linear toe"
        );
        assert!((srgb_to_linear(128) - 0.2158).abs() < 1e-3, "mid grey");
    }

    #[test]
    fn luminance_weights_green_most() {
        assert!((luminance([1.0, 1.0, 1.0]) - 1.0).abs() < 1e-6);
        assert!((luminance([0.0, 1.0, 0.0]) - 0.7152).abs() < 1e-6);
        assert!(luminance([1.0, 0.0, 0.0]) < luminance([0.0, 1.0, 0.0]));
        assert!(luminance([0.0, 0.0, 1.0]) < luminance([1.0, 0.0, 0.0]));
    }

    #[test]
    fn mean_rgb_averages_the_given_pixels_in_linear() {
        let mut img = image(4, 2, [0, 0, 0, 255]);
        img.pixels_mut()[4..8].copy_from_slice(&[255, 255, 255, 255]);
        let mean = mean_rgb(&img, &[(0, 0), (1, 0)]).unwrap();
        assert!(mean.iter().all(|c| (c - 0.5).abs() < 1e-6), "{mean:?}");
        let one = mean_rgb(&img, &[(1, 0)]).unwrap();
        assert!(one.iter().all(|c| (c - 1.0).abs() < 1e-6), "{one:?}");
        assert_eq!(mean_rgb(&img, &[]), None);
    }

    #[test]
    fn floor_pixels_cover_the_rectangle_and_drop_what_is_out_of_view() {
        let looking = ([0.0, 5.0, 5.0], [0.0, 0.0, 0.0], 60.0);
        let pixels = floor_pixels(looking, (320, 180), [0.0, 0.0, 0.0], [0.5, 0.5], 5);
        assert_eq!(pixels.len(), 25, "a 5 × 5 grid, all in view");
        let (xs, ys): (Vec<u32>, Vec<u32>) = pixels.iter().copied().unzip();
        let spread = |v: &[u32]| v.iter().max().unwrap() - v.iter().min().unwrap();
        assert!(
            spread(&xs) > 10 && spread(&ys) > 5,
            "it spans the rectangle: {pixels:?}"
        );
        let centre = pixel_of(looking, (320, 180), [0.0, 0.0, 0.0]).unwrap();
        assert!(pixels.contains(&centre), "the centre is sampled");
        let far = floor_pixels(looking, (320, 180), [500.0, 0.0, 0.0], [0.5, 0.5], 5);
        assert!(far.is_empty(), "out of view: {far:?}");
    }

    #[test]
    fn tint_check_wants_both_colours_and_light() {
        let shade = [0.01, 0.01, 0.01];
        let (red, blue) = ([0.4, 0.08, 0.06], [0.06, 0.1, 0.4]);
        assert!(tinted_and_lit(red, blue, shade));
        let grey = [0.3, 0.3, 0.3];
        assert!(
            !tinted_and_lit(grey, blue, shade),
            "grey under the red glass"
        );
        assert!(
            !tinted_and_lit(red, grey, shade),
            "grey under the blue glass"
        );
        assert!(!tinted_and_lit(blue, red, shade), "colours swapped");
        let dim = [0.015, 0.002, 0.001];
        assert!(
            !tinted_and_lit(dim, blue, shade),
            "red but not lit (shadowed)"
        );
        let ratio = [TINT_RATIO * 0.1 - 0.001, 0.0, 0.1];
        assert!(
            !tinted_and_lit(ratio, blue, shade),
            "just under the tint ratio"
        );
        let lit_edge = [LIT_RATIO * luminance(shade) / 0.2126 * 0.99, 0.0, 0.0];
        assert!(
            !tinted_and_lit(lit_edge, blue, shade),
            "just under the light ratio"
        );
    }

    #[test]
    fn the_script_starts_where_the_scene_does_and_keeps_movers_in_their_aisles() {
        let start = [1.0, 0.85, -3.0];
        for i in 0..4 {
            assert_eq!(scripted(start, i, 0), start);
            for k in 0..300 {
                let at = scripted(start, i, k);
                assert!((at[0] - start[0]).abs() <= 2.4 + 1e-4, "{at:?}");
                assert_eq!((at[1], at[2]), (start[1], start[2]));
            }
        }
        assert_ne!(scripted(start, 0, 10), start, "it moves");
    }

    #[test]
    fn pixel_of_puts_the_target_at_the_centre_and_behind_nowhere() {
        let view = ([0.0, 2.0, 10.0], [0.0, 2.0, 0.0], 60.0);
        assert_eq!(pixel_of(view, (320, 180), [0.0, 2.0, 0.0]), Some((160, 90)));
        assert_eq!(pixel_of(view, (320, 180), [0.0, 2.0, 20.0]), None);
        let (x, y) = pixel_of(view, (320, 180), [1.0, 3.0, 0.0]).unwrap();
        assert!(x > 160 && y < 90, "right and up: {x} {y}");
    }

    #[test]
    fn sun_patches_lie_under_their_windows_on_the_floor() {
        let [x, y, z] = sun_patch(2.0);
        assert_eq!((x, y), (2.0, 0.0));
        assert!((z - (5.0 - 2.8 * 0.8 / 0.6)).abs() < 1e-5, "{z}");
    }

    #[test]
    fn movers_are_named_walker_character_or_moving() {
        assert!(is_mover("Walker 3") && is_mover("Character 12") && is_mover("Moving spot 1"));
        assert!(!is_mover("Spot 9") && !is_mover("Crate 1-2-0"));
    }
}
