//! `GradientTexture1D` and `GradientTexture2D` resources (M21 21.70; Unreal: a texture rendered
//! from a gradient, or a curve atlas row) → baked colour textures: the resource's `Gradient` is
//! sampled at each texel centre along its fill (linear, radial or square from `fill_from` to
//! `fill_to`, with its repeat), interpolated linearly, constantly or cubically in sRGB, linear sRGB
//! or Oklab, as Godot's class reference describes. `use_hdr` colours are clamped to 8 bits.

use base64::Engine as _;
use concordia_interchange::{IxBakedTexture, IxTextureUsage};

use super::particles::stops;
use super::res::Res;
use super::theme::stem;
use crate::map::value::srgb_to_linear;
use crate::map::view::{MapContext, Resolved};

/// The largest side baked.
const MAX_SIDE: i64 = 2048;

/// Whether `type_name` is a gradient texture this module bakes.
pub(crate) fn is_gradient_texture(type_name: &str) -> bool {
    matches!(type_name, "GradientTexture1D" | "GradientTexture2D")
}

/// The gradient texture `r` names, baked for `usage` (`None`: not a gradient texture); shader
/// and standard materials' slots alike (M21 21.73).
pub(crate) fn bake_resolved(
    r: &Resolved<'_>,
    ctx: &MapContext<'_>,
    usage: IxTextureUsage,
) -> Option<IxBakedTexture> {
    let res = Res::from_resolved(r, ctx)?;
    is_gradient_texture(res.type_name)
        .then(|| bake(&res, usage))
        .flatten()
}

/// The gradient texture `res` baked as RGBA decoded for `usage` (`None`: not a gradient texture).
pub(crate) fn bake(res: &Res<'_>, usage: IxTextureUsage) -> Option<IxBakedTexture> {
    let fill = Fill::of(res)?;
    let gradient = res
        .sub("gradient")
        .map(|g| Gradient::of(&g))
        .unwrap_or_default();
    let side = |key: &str, default: i64| res.int(key, default).clamp(1, MAX_SIDE) as u32;
    let (width, height) = match fill.two_d {
        true => (side("width", 64), side("height", 64)),
        false => (side("width", 256), 1),
    };
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let uv = [
                (f64::from(x) + 0.5) / f64::from(width),
                (f64::from(y) + 0.5) / f64::from(height),
            ];
            let c = gradient.sample(fill.offset(uv));
            bytes.extend(c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    let id = res.id();
    let name = match id.as_str().split_once("::") {
        Some((_, sub)) => format!("{}-{sub}", stem(res.file)),
        None => stem(res.file),
    };
    Some(IxBakedTexture {
        id,
        name,
        width,
        height,
        levels: base64::engine::general_purpose::STANDARD.encode(bytes),
        slices: None,
        rgba: Some(usage),
    })
}

/// How a texel's UV becomes a gradient offset.
struct Fill {
    two_d: bool,
    /// 0 linear, 1 radial, 2 square.
    kind: i64,
    from: [f64; 2],
    to: [f64; 2],
    /// 0 none (clamp), 1 repeat, 2 mirror.
    repeat: i64,
}

impl Fill {
    fn of(res: &Res<'_>) -> Option<Self> {
        Some(match res.type_name {
            "GradientTexture2D" => Self {
                two_d: true,
                kind: res.int("fill", 0),
                from: res.vec2("fill_from", [0.0, 0.0]),
                to: res.vec2("fill_to", [1.0, 0.0]),
                repeat: res.int("repeat", 0),
            },
            "GradientTexture1D" => Self {
                two_d: false,
                kind: 0,
                from: [0.0, 0.0],
                to: [1.0, 0.0],
                repeat: 0,
            },
            _ => return None,
        })
    }

    /// The gradient offset at `uv`.
    fn offset(&self, uv: [f64; 2]) -> f64 {
        let d = [self.to[0] - self.from[0], self.to[1] - self.from[1]];
        let p = [uv[0] - self.from[0], uv[1] - self.from[1]];
        let len = d[0].hypot(d[1]);
        if len <= f64::EPSILON {
            return 0.0;
        }
        let t = match self.kind {
            1 => p[0].hypot(p[1]) / len,
            2 => p[0].abs().max(p[1].abs()) / len,
            _ => (p[0] * d[0] + p[1] * d[1]) / (len * len),
        };
        match self.repeat {
            1 => t.rem_euclid(1.0),
            2 => 1.0 - ((t.rem_euclid(2.0)) - 1.0).abs(),
            _ => t.clamp(0.0, 1.0),
        }
    }
}

/// A `Gradient`: sorted stops, interpolation mode and colour space.
struct Gradient {
    stops: Vec<(f64, [f64; 4])>,
    /// 0 linear, 1 constant, 2 cubic.
    mode: i64,
    /// 0 sRGB, 1 linear sRGB, 2 Oklab.
    space: i64,
}

impl Default for Gradient {
    /// Godot's default: black to white.
    fn default() -> Self {
        Self {
            stops: vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0; 4])],
            mode: 0,
            space: 0,
        }
    }
}

impl Gradient {
    fn of(g: &Res<'_>) -> Self {
        let mut stops = stops(g);
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            stops,
            mode: g.int("interpolation_mode", 0),
            space: g.int("interpolation_color_space", 0),
        }
    }

    /// The colour at offset `t` (sRGB-encoded, as Godot stores it).
    fn sample(&self, t: f64) -> [f64; 4] {
        let s = &self.stops;
        let (Some(first), Some(last)) = (s.first(), s.last()) else {
            return [0.0, 0.0, 0.0, 1.0];
        };
        if t <= first.0 {
            return first.1;
        }
        if t >= last.0 {
            return last.1;
        }
        let i = s.iter().rposition(|(o, _)| *o <= t).unwrap_or(0);
        let (a, b) = (s[i], s[(i + 1).min(s.len() - 1)]);
        let span = b.0 - a.0;
        let f = if span > 0.0 { (t - a.0) / span } else { 0.0 };
        let at = |k: usize| self.in_space(s[k].1);
        let c = match self.mode {
            1 => return a.1,
            2 => {
                let p0 = at(i.saturating_sub(1));
                let p3 = at((i + 2).min(s.len() - 1));
                let (p1, p2) = (at(i), at(i + 1));
                std::array::from_fn(|k| cubic(p0[k], p1[k], p2[k], p3[k], f))
            }
            _ => {
                let (p1, p2) = (at(i), at(i + 1));
                std::array::from_fn(|k| p1[k] + (p2[k] - p1[k]) * f)
            }
        };
        self.back_to_srgb(c)
    }

    /// A stop's sRGB colour in the interpolation space.
    fn in_space(&self, c: [f64; 4]) -> [f64; 4] {
        match self.space {
            1 => decode(c),
            2 => oklab(decode(c)),
            _ => c,
        }
    }

    /// An interpolated colour back to sRGB.
    fn back_to_srgb(&self, c: [f64; 4]) -> [f64; 4] {
        match self.space {
            1 => encode(c),
            2 => encode(from_oklab(c)),
            _ => c,
        }
    }
}

/// Catmull-Rom between `p1` and `p2` at `t`.
fn cubic(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let (t2, t3) = (t * t, t * t * t);
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

fn decode(c: [f64; 4]) -> [f64; 4] {
    [
        srgb_to_linear(c[0]),
        srgb_to_linear(c[1]),
        srgb_to_linear(c[2]),
        c[3],
    ]
}

fn encode(c: [f64; 4]) -> [f64; 4] {
    let e = |v: f64| f64::from(concordia_render_types::tonemap::srgb_encode(v as f32));
    [e(c[0]), e(c[1]), e(c[2]), c[3]]
}

/// Linear sRGB → Oklab (Björn Ottosson, "A perceptual color space for image processing", 2020).
fn oklab(c: [f64; 4]) -> [f64; 4] {
    let l = 0.412_221_470_8 * c[0] + 0.536_332_536_3 * c[1] + 0.051_445_992_9 * c[2];
    let m = 0.211_903_498_2 * c[0] + 0.680_699_545_1 * c[1] + 0.107_396_956_6 * c[2];
    let s = 0.088_302_461_9 * c[0] + 0.281_718_837_6 * c[1] + 0.629_978_700_5 * c[2];
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
        c[3],
    ]
}

/// Oklab → linear sRGB.
fn from_oklab(c: [f64; 4]) -> [f64; 4] {
    let l = c[0] + 0.396_337_777_4 * c[1] + 0.215_803_757_3 * c[2];
    let m = c[0] - 0.105_561_345_8 * c[1] - 0.063_854_172_8 * c[2];
    let s = c[0] - 0.089_484_177_5 * c[1] - 1.291_485_548_0 * c[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
        c[3],
    ]
}
