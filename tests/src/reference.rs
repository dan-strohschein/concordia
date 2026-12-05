//! Blessing path-traced references (M4 4.1b4, ADR-0090): trace a reference at full quality and a
//! second seed for its noise, render the same view with the renderer for the baseline, and write
//! the image and its `.reference.ron`. Test-only (it compares with testkit's FLIP); run through
//! `just bless-reference <name>`, never in CI.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use concordia_api::Engine;
use concordia_app::Project;
use concordia_core::id::SessionId;
use concordia_pathtrace::Traced;
use concordia_testkit::golden::{Golden, GoldenError, RgbaImage, flip_score};
use concordia_testkit::reference::{Blessed, ReferenceFile, SUITE};
use serde_json::{Value, json};

/// Seed offset for the second trace (the noise measurement).
const NOISE_SEED_OFFSET: u32 = 0x9e37;
/// Near and far planes of a reference's free view.
const NEAR: f32 = 0.1;
const FAR: f32 = 1000.0;

/// What blessing measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Blessing {
    /// The written reference image.
    pub image: PathBuf,
    /// Where the reference, the renderer's image and their FLIP map were written for review.
    pub review: String,
    /// The measurements recorded in the reference file.
    pub blessed: Blessed,
    /// Tracing time of the first seed (ms).
    pub elapsed_ms: f64,
}

/// Blesses reference `name` in the golden store at `golden` (`<golden>/m4_reference/`), writing
/// review images under `review_dir`; `ci` refuses before tracing.
pub fn bless(name: &str, golden: &Path, review_dir: &Path, ci: bool) -> Result<Blessing, String> {
    let store = Golden::new(golden.to_path_buf(), review_dir.to_path_buf(), false, ci);
    if store.is_ci() {
        return Err(fail(GoldenError::BlessInCi));
    }
    let mut file = store.reference(name).map_err(fail)?;
    let mut session = Session::open(&file)?;
    let first = session.trace(&file, file.seed)?;
    let second = session.trace(&file, file.seed.wrapping_add(NOISE_SEED_OFFSET))?;
    let rendered = session.screenshot(&file)?;
    let reference = image(&first)?;
    let blessed = Blessed {
        backend: format!("{:?}", first.backend),
        git: git_hash(Path::new(&file.project))?,
        baseline: flip_score(&reference, &rendered).map_err(fail)?,
        noise: flip_score(&reference, &image(&second)?).map_err(fail)?,
    };
    let review = store
        .write_comparison(SUITE, name, &reference, &rendered)
        .map_err(fail)?;
    file.blessed = Some(blessed.clone());
    store
        .bless_reference(name, &file, &reference)
        .map_err(fail)?;
    Ok(Blessing {
        image: golden.join(SUITE).join(format!("{name}.png")),
        review,
        blessed,
        elapsed_ms: first.elapsed_ms,
    })
}

fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn image(traced: &Traced) -> Result<RgbaImage, String> {
    RgbaImage::new(traced.width, traced.height, traced.rgba.clone()).map_err(fail)
}

/// The short hash of HEAD in the repository holding `project`.
fn git_hash(project: &Path) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(project)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .map_err(|e| fail(format!("git: {e}")))?;
    if !out.status.success() {
        return Err(fail("git rev-parse failed; bless inside the repository"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Reference `name`'s view rendered by the renderer with the sun's shadows as `technique` (`csm` or
/// `vsm`; M4 4.7), and the blessed reference image, from the golden store at `golden`.
pub fn render_against(
    name: &str,
    golden: &Path,
    technique: &str,
) -> Result<(RgbaImage, RgbaImage), String> {
    render_scene_against(name, None, golden, technique)
}

/// As [`render_against`], rendering `scene` (a path in the reference's project) instead of the
/// reference's own scene when given: the same view of another version of it (M4 4.7d compares
/// hard lights against a soft reference).
pub fn render_scene_against(
    name: &str,
    scene: Option<&str>,
    golden: &Path,
    technique: &str,
) -> Result<(RgbaImage, RgbaImage), String> {
    render_with(name, scene, golden, technique, None)
}

/// As [`render_scene_against`], with the shadows set by `render.set_shadows` params `shadows`
/// (e.g. `{"technique": "vsm", "soft_shadows": "smrt"}`; M10 10.4).
pub fn render_scene_with_shadows(
    name: &str,
    scene: Option<&str>,
    golden: &Path,
    shadows: Value,
) -> Result<(RgbaImage, RgbaImage), String> {
    let (image, reference, _, _) =
        render_settled_views(name, scene, golden, (shadows, None), 1, &[], None)?;
    Ok((image, reference))
}

/// As [`render_scene_against`], with probe GI set by `render.set_gi` params `gi` when given
/// (M4 4.8; e.g. `{"technique": "probes"}`).
pub fn render_with(
    name: &str,
    scene: Option<&str>,
    golden: &Path,
    technique: &str,
    gi: Option<Value>,
) -> Result<(RgbaImage, RgbaImage), String> {
    render_with_frames(name, scene, golden, (technique, gi), 1)
}

/// As [`render_with`] (`(shadows, gi)`), the last of `frames` frames at the same view: GI that
/// accumulates over frames (Photon, M9 9.6c) settles before it is compared.
pub fn render_with_frames(
    name: &str,
    scene: Option<&str>,
    golden: &Path,
    (technique, gi): (&str, Option<Value>),
    frames: u32,
) -> Result<(RgbaImage, RgbaImage), String> {
    let (image, reference, _) =
        render_with_views(name, scene, golden, (technique, gi), frames, &[])?;
    Ok((image, reference))
}

/// As [`render_with_frames`], also capturing the settled view in each of view modes `modes`
/// (e.g. `roughness_metallic`, to find an object's pixels; M9 9.7d), in that order.
pub fn render_with_views(
    name: &str,
    scene: Option<&str>,
    golden: &Path,
    settings: (&str, Option<Value>),
    frames: u32,
    modes: &[&str],
) -> Result<(RgbaImage, RgbaImage, Vec<RgbaImage>), String> {
    let (technique, gi) = settings;
    let shadows = json!({"technique": technique});
    let (image, reference, views, _) =
        render_settled_views(name, scene, golden, (shadows, gi), frames, modes, None)?;
    Ok((image, reference, views))
}

/// As [`render_with_frames`] (no other scene) on devices with `mask`'s features hidden, whatever
/// `CONCORDIA_CAPS_MASK` says, with `render.stats` after the last frame: each fallback path in one
/// run, and what GI ran there (M9 9.10a2).
pub fn render_masked(
    name: &str,
    golden: &Path,
    settings: (&str, Option<Value>),
    frames: u32,
    mask: &concordia_rhi::CapsMask,
) -> Result<(RgbaImage, RgbaImage, Value), String> {
    let (technique, gi) = settings;
    let shadows = json!({"technique": technique});
    let (image, reference, _, mut session) =
        render_settled_views(name, None, golden, (shadows, gi), frames, &[], Some(mask))?;
    let stats = session.call("render.stats", json!({}))?;
    Ok((image, reference, stats))
}

/// Renders reference `name`'s view after `frames` frames and each of `modes`, with
/// `render.set_shadows` params `shadows` and GI `gi`, on devices with `mask` (None: the
/// environment's) hidden; the session stays open for more calls.
fn render_settled_views(
    name: &str,
    scene: Option<&str>,
    golden: &Path,
    (shadows, gi): (Value, Option<Value>),
    frames: u32,
    modes: &[&str],
    mask: Option<&concordia_rhi::CapsMask>,
) -> Result<(RgbaImage, RgbaImage, Vec<RgbaImage>, Session), String> {
    let store = Golden::new(golden.to_path_buf(), golden.join("../review"), false, false);
    let file = store.reference(name).map_err(fail)?;
    let reference = std::fs::read(golden.join(SUITE).join(format!("{name}.png"))).map_err(|e| {
        fail(format!(
            "{name}.png: {e} (bless it with `just bless-reference {name}`)"
        ))
    })?;
    let reference = RgbaImage::from_png(&reference).map_err(fail)?;
    let mut file = file;
    if let Some(scene) = scene {
        file.scene = Some(scene.to_owned());
    }
    // GI is set explicitly (off unless asked), so direct-only references measure direct light
    // whatever the project's default; so is the temporal resolve (off: one still frame, as the
    // references are; TAA is on by default since M9 9.0b6).
    let calls = [
        ("render.set_temporal", json!({"backend": "off"})),
        ("render.set_shadows", shadows),
        (
            "render.set_gi",
            gi.unwrap_or_else(|| json!({"technique": "off"})),
        ),
    ];
    if frames == 0 {
        return Err(fail("render at least one frame"));
    }
    let mut session = Session::open_masked(&file, mask)?;
    for (method, params) in &calls {
        session.call(method, params.clone())?;
    }
    for _ in 1..frames {
        session.screenshot(&file)?;
    }
    let image = session.screenshot(&file)?;
    let views = modes
        .iter()
        .map(|mode| session.screenshot_mode(&file, Some(mode)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((image, reference, views, session))
}

/// Reference `name` traced again as blessing traced it, with the seed its noise was measured
/// with: compared with the blessed image over part of the frame, it is that part's noise (M9
/// 9.7d scores reflections over an object's pixels).
pub fn trace_noise_seed(name: &str, golden: &Path) -> Result<RgbaImage, String> {
    let (file, _) = reference_of(name, golden)?;
    let mut session = Session::open(&file)?;
    image(&session.trace(&file, file.seed.wrapping_add(NOISE_SEED_OFFSET))?)
}

/// `file`'s view rendered after the setting `calls` (method, params), and each call's result
/// (M4 4.13c: the showcase turns VSM, GI and TAA on together).
pub fn render_configured(
    file: &ReferenceFile,
    calls: &[(&str, Value)],
) -> Result<(RgbaImage, Vec<Value>), String> {
    render_settled(file, calls, 1)
}

/// As [`render_configured`], the last of `frames` frames (≥ 1) at the same view: GI that
/// accumulates over frames (Photon, M9 9.6c) settles before it is compared.
pub fn render_settled(
    file: &ReferenceFile,
    calls: &[(&str, Value)],
    frames: u32,
) -> Result<(RgbaImage, Vec<Value>), String> {
    if frames == 0 {
        return Err(fail("render at least one frame"));
    }
    let mut session = Session::open(file)?;
    let results = calls
        .iter()
        .map(|(method, params)| session.call(method, params.clone()))
        .collect::<Result<Vec<_>, _>>()?;
    for _ in 1..frames {
        session.screenshot(file)?;
    }
    Ok((session.screenshot(file)?, results))
}

/// Reference `name`'s file and blessed image from the golden store at `golden`.
pub fn reference_of(name: &str, golden: &Path) -> Result<(ReferenceFile, RgbaImage), String> {
    let store = Golden::new(golden.to_path_buf(), golden.join("../review"), false, false);
    let file = store.reference(name).map_err(fail)?;
    let png = std::fs::read(golden.join(SUITE).join(format!("{name}.png")))
        .map_err(|e| fail(format!("{name}.png: {e}")))?;
    Ok((file, RgbaImage::from_png(&png).map_err(fail)?))
}

/// The view as `capture.screenshot` and `capture.reference` take it (None: the scene camera).
fn view(file: &ReferenceFile) -> Option<Value> {
    file.view.as_ref().map(|v| {
        json!({"eye": v.eye, "target": v.target, "projection": {"Perspective": {
            "fov_y": v.fov_y_degrees.to_radians(), "near": NEAR, "far": FAR}}})
    })
}

/// An engine on the reference's project with its scene open.
struct Session {
    engine: Engine,
    session: SessionId,
}

impl Session {
    fn open(file: &ReferenceFile) -> Result<Self, String> {
        Self::open_masked(file, None)
    }

    /// [`Session::open`] on devices with `mask` hidden (None: `CONCORDIA_CAPS_MASK`'s).
    fn open_masked(
        file: &ReferenceFile,
        mask: Option<&concordia_rhi::CapsMask>,
    ) -> Result<Self, String> {
        let project = Path::new(&file.project);
        let mut loaded = Project::load(project).map_err(fail)?;
        if let Some(mask) = mask {
            loaded = loaded.with_caps_mask(*mask);
        }
        let scene = file
            .scene
            .clone()
            .or_else(|| loaded.manifest.scene.main.clone())
            .ok_or_else(|| {
                fail(format!(
                    "{}: no scene given and no main scene",
                    project.display()
                ))
            })?;
        let generated = loaded.manifest.generators.is_some();
        let mut engine = Engine::new(loaded.engine_config().map_err(fail)?)
            .map_err(|e| fail(format!("{e:?}")))?;
        let session = engine.open_session();
        let mut opened = Self { engine, session };
        opened.call(
            "session.open",
            json!({"client": "bless-reference", "actor": "tool:bless-reference"}),
        )?;
        // Generated meshes aren't in git: remake missing ones from their sidecars' recipes.
        if generated {
            opened.call("gen.restore", json!({"actor": "tool:bless-reference"}))?;
        }
        opened.call("scene.open", json!({"path": scene}))?;
        // References compare radiometry: showcase scenes render pinned post-off (ADR-0345).
        crate::post_pin::pin_cameras(|method, params| opened.call(method, params))?;
        Ok(opened)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.engine
            .call(self.session, method, params)
            .map_err(|e| fail(format!("{method}: {}", e.message)))
    }

    fn trace(&mut self, file: &ReferenceFile, seed: u32) -> Result<Traced, String> {
        let mut params = json!({"width": file.width, "height": file.height, "spp": file.spp,
            "seed": seed, "max_bounces": file.max_bounces});
        if let Some(view) = view(file) {
            params["view"] = view;
        }
        if let Some(cap) = file.firefly_cap {
            params["firefly_cap"] = json!(cap);
        }
        if file.indirect {
            params["light"] = json!("indirect");
        }
        let params = serde_json::from_value(params).map_err(fail)?;
        concordia_pathtrace::trace(&mut self.engine, &params).map_err(|e| fail(e.message))
    }

    fn screenshot(&mut self, file: &ReferenceFile) -> Result<RgbaImage, String> {
        self.screenshot_mode(file, None)
    }

    /// The view in view mode `mode` (None: the one the reference is compared with).
    fn screenshot_mode(
        &mut self,
        file: &ReferenceFile,
        mode: Option<&str>,
    ) -> Result<RgbaImage, String> {
        let mut params = json!({"width": file.width, "height": file.height, "ui": false});
        // An indirect-only reference is compared with the `gi_only` view (M9 9.6c).
        if let Some(mode) = mode {
            params["view_mode"] = json!(mode);
        } else if file.indirect {
            params["view_mode"] = json!("gi_only");
        }
        if let Some(view) = view(file) {
            params["view"] = view;
        }
        let shot = self.call("capture.screenshot", params)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(shot["image"]["data_base64"].as_str().unwrap_or_default())
            .map_err(fail)?;
        RgbaImage::from_png(&bytes).map_err(fail)
    }
}

/// Writes reference, image and FLIP map under `target/golden-review/<suite>/<name>.*` when
/// `CONCORDIA_GOLDEN_KEEP=1` (for review pages).
pub fn keep(suite: &str, name: &str, reference: &RgbaImage, image: &RgbaImage) {
    if std::env::var("CONCORDIA_GOLDEN_KEEP").as_deref() != Ok("1") {
        return;
    }
    let root = crate::repo_root();
    let store = Golden::new(
        root.join("tests/golden"),
        root.join("target/golden-review"),
        false,
        false,
    );
    if let Err(e) = store.write_comparison(suite, name, reference, image) {
        eprintln!("keeping {suite}/{name}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::{Session, reference_of};
    use concordia_render::{Camera, ExposureMode};
    use serde_json::json;

    /// A reference session pins the showcase scene's cameras (which take the bloom and
    /// auto-exposure defaults in the file) post-off, so references compare as before the flip.
    #[test]
    fn a_reference_session_opens_its_scene_pinned_post_off() {
        let root = crate::repo_root();
        let (mut file, _) = reference_of("lamplight_town", &root.join("tests/golden")).unwrap();
        file.project = root.join(&file.project).display().to_string();
        let mut session = Session::open(&file).unwrap();
        let rows = session
            .call("query.run", json!({"with": ["Camera"], "limit": 1000}))
            .unwrap();
        let rows = rows["rows"].as_array().expect("rows");
        assert!(!rows.is_empty(), "the scene has a camera");
        for row in rows {
            let got = session
                .call(
                    "component.get",
                    json!({"entity": row["id"], "component": "Camera"}),
                )
                .unwrap();
            let camera: Camera = serde_json::from_value(got["value"].clone()).unwrap();
            assert_eq!(camera.bloom.intensity, 0.0, "{camera:?}");
            assert_eq!(camera.exposure.mode, ExposureMode::Manual, "{camera:?}");
        }
    }
}
