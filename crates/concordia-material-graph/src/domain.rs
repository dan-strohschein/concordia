//! Material domains (M21 21.17, ADR-0441 7; Unreal's Material Domain): what a graph shades decides
//! which inputs it may read. A surface reads its mesh; a sky reads only the view direction, the
//! sun and the time; a fog volume reads a point of the air inside its volume. Each domain refuses
//! the others' inputs, in graphs and in hand-written Slang alike.

use crate::ShaderError;
use crate::eval::ShaderIn;
use crate::program::{ArgKind, ShaderProgram};
use crate::spec::{Fallback, OpSpec};
use crate::stage::{Home, PixelNeed, find_token, home, pixel_need_in};

/// Rows of [`ShaderIn::domain`]: the sky's or the fog volume's own inputs.
pub const DOMAIN_ROWS: usize = 3;

/// The fog domain's density drive (extinction per metre before the volume's multiplier), 1 wide.
pub const FOG_DENSITY: &str = "fog.density";

/// The op family reading the sky's inputs.
pub const SKY_FAMILY: &str = "sky";

/// The op family reading the fog volume's inputs.
pub const FOG_FAMILY: &str = "fog";

/// The op family reading a UI widget's inputs (M21 21.40).
pub const UI_FAMILY: &str = "ui";

/// What a material's graph shades.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShaderDomain {
    /// A mesh's surface (and a decal's, which runs no graph).
    #[default]
    Surface,
    /// The sky's radiance toward a view direction (Unreal's IsSky, Godot's `shader_type sky`).
    Sky,
    /// Participating media inside a fog volume (Unreal's Volume domain, Godot's `shader_type fog`).
    Fog,
    /// A UI widget's box (M21 21.40: Unreal's User Interface domain, Godot's
    /// `shader_type canvas_item`).
    Ui,
}

impl ShaderDomain {
    /// The domain's name, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Surface => "surface",
            Self::Sky => "sky",
            Self::Fog => "fog",
            Self::Ui => "ui",
        }
    }

    /// What the domain reads instead of a surface, for messages.
    fn has(self) -> &'static str {
        match self {
            Self::Surface => "a mesh's surface",
            Self::Sky => "only the view direction, the sun, the camera and the time",
            Self::Fog => "only a point in the volume, the volume and the camera, and the time",
            Self::Ui => {
                "only the widget's UV, its size in pixels, its tint, the screen position and the \
                 time"
            }
        }
    }

    /// The Slang inputs the domain lacks (whole tokens), with what each is.
    fn lacks(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Surface => &[("cx.i.domain", "a sky or fog input")],
            Self::Sky => &[
                ("cx.i.uv0", "UVs"),
                ("cx.i.uv1", "UVs"),
                ("cx.i.world", "a world position"),
                ("cx.i.object", "an object position"),
                ("cx.i.normal", "a normal"),
                ("cx.i.object_normal", "a normal"),
                ("cx.i.view", "a surface's view vector"),
                ("cx.i.color", "a vertex colour"),
                ("cx.i.random", "an object's random number"),
                ("cx.i.model", "an object's matrix"),
                ("cx.i.model_normal", "an object's matrix"),
                ("cx.d.instance", "per-instance data"),
            ],
            Self::Fog => &[
                ("cx.i.uv0", "UVs"),
                ("cx.i.uv1", "UVs"),
                ("cx.i.normal", "a normal"),
                ("cx.i.object_normal", "a normal"),
                ("cx.i.color", "a vertex colour"),
                ("cx.i.random", "an object's random number"),
                ("cx.i.model_normal", "an object's normal matrix"),
                ("cx.d.instance", "per-instance data"),
            ],
            Self::Ui => &[
                ("cx.i.uv1", "a second UV set"),
                ("cx.i.world", "a world position"),
                ("cx.i.object", "an object position"),
                ("cx.i.normal", "a normal"),
                ("cx.i.object_normal", "a normal"),
                ("cx.i.view", "a surface's view vector"),
                ("cx.i.random", "an object's random number"),
                ("cx.i.model", "an object's matrix"),
                ("cx.i.model_normal", "an object's matrix"),
                ("cx.d.instance", "per-instance data"),
            ],
        }
    }

    /// What the domain lacks of the pixel stage: sky captures and fog froxels have no
    /// neighbouring pixels and no scene behind them (they sample textures at a level).
    fn pixel_lacks(self) -> &'static [PixelNeed] {
        match self {
            Self::Surface => &[],
            Self::Sky | Self::Fog => &[PixelNeed::Derivatives, PixelNeed::Scene],
            Self::Ui => &[PixelNeed::Scene],
        }
    }

    /// `why` an input is refused, followed by what the domain has instead.
    fn refusal(self, why: &str) -> String {
        format!("{why}; a {} material has {}", self.name(), self.has())
    }

    /// Whether an unconnected pin falling back to `fallback` has a value here.
    fn has_fallback(self, fallback: Fallback) -> bool {
        match (self, fallback) {
            (Self::Surface, _) => true,
            (Self::Ui, Fallback::Uv0 | Fallback::ScreenUv) => true,
            (Self::Ui, Fallback::World | Fallback::Normal) => false,
            (_, Fallback::Uv0 | Fallback::Normal | Fallback::ScreenUv) => false,
            (Self::Sky, Fallback::World) => false,
            _ => true,
        }
    }
}

impl OpSpec {
    /// Why the op can't run in `domain` (`None`: it can).
    pub fn domain_problem(&self, domain: ShaderDomain) -> Option<String> {
        if let Some(Home::Domain(other)) = home(self.family)
            && other != domain
        {
            return Some(domain.refusal(&format!("reads the {} domain's inputs", other.name())));
        }
        if let Some(need) = self
            .pixel_need()
            .filter(|n| domain.pixel_lacks().contains(n))
        {
            return Some(domain.refusal(need.why()));
        }
        code_problem(self.slang, domain, false).map(|(_, why)| why)
    }
}

/// Where hand-written Slang `code` first reads what `domain` lacks, as a byte offset, and why
/// (`None`: it reads only the domain's inputs).
pub fn domain_code_problem(code: &str, domain: ShaderDomain) -> Option<(usize, String)> {
    code_problem(code, domain, false)
}

/// [`domain_code_problem`] for a pass with the scene behind it (M21 21.61: a post-process
/// material runs `domain`'s inputs over the scene colour, so scene reads are allowed).
pub fn scene_domain_code_problem(code: &str, domain: ShaderDomain) -> Option<(usize, String)> {
    code_problem(code, domain, true)
}

fn code_problem(code: &str, domain: ShaderDomain, scene: bool) -> Option<(usize, String)> {
    let lacked = domain.lacks().iter().filter_map(|(token, what)| {
        find_token(code, token).map(|at| (at, format!("reads {what}")))
    });
    let needs: Vec<PixelNeed> = domain
        .pixel_lacks()
        .iter()
        .copied()
        .filter(|n| !(scene && *n == PixelNeed::Scene))
        .collect();
    let pixel = pixel_need_in(code, &needs).map(|(at, n)| (at, n.why().to_owned()));
    let (at, why) = lacked.chain(pixel).min_by_key(|(at, _)| *at)?;
    Some((at, domain.refusal(&why)))
}

impl ShaderProgram {
    /// Refuses the steps (and unconnected pins) that read what `domain` lacks, at their nodes.
    pub fn check_domain(&self, domain: ShaderDomain) -> Result<(), Vec<ShaderError>> {
        let mut errors = Vec::new();
        for step in &self.steps {
            if let Some(why) = step.op.domain_problem(domain) {
                errors.push(ShaderError::at(
                    &step.node,
                    None,
                    format!("`{}` {why}", step.op.op),
                ));
                continue;
            }
            let fallback =
                step.args
                    .iter()
                    .zip(&step.op.inputs)
                    .find_map(|(a, pin)| match a.kind {
                        ArgKind::Input(f) if !domain.has_fallback(f) => Some(pin.name),
                        _ => None,
                    });
            if let Some(pin) = fallback {
                errors.push(ShaderError::at(
                    &step.node,
                    Some(pin),
                    format!(
                        "`{pin}` falls back to a surface input a {} material lacks; connect it",
                        domain.name()
                    ),
                ));
            }
        }
        match errors.is_empty() {
            true => Ok(()),
            false => Err(errors),
        }
    }
}

/// What a sky material sees toward one direction (`sky.*` ops; `input.camera_position` and
/// `input.time`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyIn {
    /// Unit direction from the camera toward the sky.
    pub eye: [f32; 3],
    /// Unit direction toward the sun (the first directional light; straight up without one).
    pub sun_direction: [f32; 3],
    /// The sun's linear colour × illuminance in lux (black without one).
    pub sun_color: [f32; 3],
    /// The camera's world position.
    pub camera: [f32; 3],
    /// Seconds since the world started.
    pub time: f32,
}

impl SkyIn {
    /// The shader input for this direction (every other field its default).
    pub fn shader_in(&self) -> ShaderIn {
        ShaderIn {
            camera: self.camera,
            time: self.time,
            domain: [
                row(self.eye, 0.0),
                row(self.sun_direction, 0.0),
                row(self.sun_color, 0.0),
            ],
            ..ShaderIn::default()
        }
    }
}

/// What a fog-volume material sees at one point of its volume (`fog.*` ops; `input.position`,
/// `input.object_position`, `input.object_world_position`, the camera and the time).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogIn {
    /// The point in the world.
    pub world: [f32; 3],
    /// The point in the volume's own space (metres from its centre).
    pub object: [f32; 3],
    /// The volume's world matrix (as columns, its scale removed).
    pub model: [[f32; 4]; 4],
    /// The point in the volume's box, 0..1 on each axis.
    pub uvw: [f32; 3],
    /// The volume's size in metres.
    pub size: [f32; 3],
    /// Signed distance to the volume's surface in metres (negative inside).
    pub sdf: f32,
    /// The camera's world position.
    pub camera: [f32; 3],
    /// Seconds since the world started.
    pub time: f32,
}

impl FogIn {
    /// The shader input at this point (every other field its default).
    pub fn shader_in(&self) -> ShaderIn {
        let to_camera = [0, 1, 2].map(|i| self.camera[i] - self.world[i]);
        ShaderIn {
            world: self.world,
            object: self.object,
            model: self.model,
            camera: self.camera,
            view: crate::ops::snorm(to_camera),
            time: self.time,
            domain: [
                row(self.uvw, 0.0),
                row(self.size, 0.0),
                [self.sdf, 0.0, 0.0, 0.0],
            ],
            ..ShaderIn::default()
        }
    }
}

/// What a UI material sees at one pixel of its widget (`ui.*` ops; `input.uv`, the vertex
/// colour as the tint, the screen position and the time; M21 21.40).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiIn {
    /// The point in the widget's box, 0..1 from its top left.
    pub uv: [f32; 2],
    /// The box's size in pixels.
    pub size: [f32; 2],
    /// The widget's tint (linear RGBA; Godot's `COLOR` on entry, its `modulate`).
    pub tint: [f32; 4],
    /// The pixel's position on the screen, in pixels from its top left.
    pub pixel: [f32; 2],
    /// The screen's size in pixels.
    pub viewport: [f32; 2],
    /// Seconds since the world started.
    pub time: f32,
}

impl UiIn {
    /// The shader input at this pixel (every other field its default).
    pub fn shader_in(&self) -> ShaderIn {
        ShaderIn {
            uv0: self.uv,
            color: self.tint,
            pixel: self.pixel,
            viewport: self.viewport,
            time: self.time,
            domain: [[self.size[0], self.size[1], 0.0, 0.0], [0.0; 4], [0.0; 4]],
            ..ShaderIn::default()
        }
    }
}

fn row(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

/// The equirectangular UV of direction `d` (`sg_equirect_uv`): u = 0.5 toward −Z, increasing toward
/// +X; v = 0 straight up (the engine's panorama mapping).
pub fn equirect_uv(d: [f32; 3]) -> [f32; 2] {
    let n = crate::ops::snorm(d);
    let n = if n == [0.0; 3] { [0.0, 0.0, -1.0] } else { n };
    [
        0.5 + n[0].atan2(-n[2]) / std::f32::consts::TAU,
        n[1].clamp(-1.0, 1.0).acos() / std::f32::consts::PI,
    ]
}

/// The unit direction at equirectangular UV `uv` (inverse of [`equirect_uv`]).
pub fn equirect_dir([u, v]: [f32; 2]) -> [f32; 3] {
    let (phi, theta) = ((u - 0.5) * std::f32::consts::TAU, v * std::f32::consts::PI);
    [
        theta.sin() * phi.sin(),
        theta.cos(),
        -theta.sin() * phi.cos(),
    ]
}
