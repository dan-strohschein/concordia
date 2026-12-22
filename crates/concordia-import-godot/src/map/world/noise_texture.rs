//! `NoiseTexture2D` and `NoiseTexture3D` resources (M21 21.59; Unreal: a texture or a volume
//! texture baked from a noise material) → baked textures: the resource's `FastNoiseLite` is
//! sampled with the engine's Godot-parity noise (21.29) at the resource's size, inverted,
//! normalized and made seamless as it asks, and kept as grey levels. A volume's slices are
//! packed square with one-row gutters (`TextureArray::pack_volume`), so a script binds it with
//! `set_volume_texture_parameter` and translated `sampler3D` uniforms sample it.

use base64::Engine as _;
use concordia_interchange::{
    IxBakedTexture, IxDocument, ReportCategory, ReportEntry, Severity, SourceRef,
};
use concordia_script_guest::noise::{
    CellularDistance, CellularReturn, DomainWarpFractal, DomainWarpType, FastNoiseLite,
    FractalType, NoiseSettings, NoiseType,
};
use concordia_script_protocol::asset::array::TextureArray;
use concordia_script_protocol::asset::{PixelFormat, TextureImage};

use super::res::Res;
use super::theme::stem;
use crate::map::project_mapper::{ProjectMapper, ProjectView};
use crate::map::value::file_id;
use crate::res_path::ResPath;

/// The largest side baked (a volume's slices stack, so its packed height is side × (side + 2)).
const MAX_SIDE: i64 = 2048;
/// The deepest volume baked.
const MAX_DEPTH: i64 = 256;

/// Bakes every noise texture `.tres` in the project.
pub(crate) struct NoiseTextures;

impl ProjectMapper for NoiseTextures {
    fn name(&self) -> &'static str {
        "noise_textures"
    }

    fn map(&self, project: &ProjectView<'_>, doc: &mut IxDocument) {
        for (path, file) in project.ctx.resources {
            let volume = match file.header.resource_type.as_deref() {
                Some("NoiseTexture3D") => true,
                Some("NoiseTexture2D") => false,
                _ => continue,
            };
            let Some(res) = Res::of_file(project.ctx, path) else {
                continue;
            };
            let mut notes = Notes {
                path,
                entries: Vec::new(),
            };
            if let Some(t) = bake(&res, volume, &mut notes) {
                doc.baked_textures.push(t);
            }
            doc.report.entries.append(&mut notes.entries);
        }
    }
}

/// The report entries of one resource.
struct Notes<'p> {
    path: &'p ResPath,
    entries: Vec<ReportEntry>,
}

impl Notes<'_> {
    fn add(&mut self, severity: Severity, key: &str, message: String) {
        self.entries.push(ReportEntry::new(
            severity,
            ReportCategory::Texture,
            SourceRef {
                file: self.path.to_string(),
                object: file_id(self.path).to_string(),
                property_path: key.to_owned(),
            },
            "noise_texture",
            message,
        ));
    }
}

/// The resource baked (`None`: reported).
fn bake(res: &Res<'_>, volume: bool, notes: &mut Notes<'_>) -> Option<IxBakedTexture> {
    let Some(noise) = res.sub("noise").filter(|n| n.type_name == "FastNoiseLite") else {
        notes.add(
            Severity::Dropped,
            "noise",
            "the noise texture has no FastNoiseLite noise (Godot makes no image without one); \
             nothing is baked"
                .to_owned(),
        );
        return None;
    };
    unread_notes(res, notes);
    let noise = FastNoiseLite::new(settings(&noise));
    let side = |key: &str, default: i64| res.int(key, default).clamp(1, MAX_SIDE) as u32;
    let invert = res.boolean("invert", false);
    let normalize = res.boolean("normalize", true);
    let seamless = res
        .boolean("seamless", false)
        .then(|| res.float("seamless_blend_skirt", 0.1) as f32);
    let id = file_id(notes.path);
    let name = stem(notes.path);
    let encode = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    if !volume {
        let size = [side("width", 512), side("height", 512)];
        let in_3d = res.boolean("in_3d_space", false);
        let image = match seamless {
            Some(skirt) => noise.get_seamless_image(size, invert, in_3d, skirt, normalize),
            None => noise.get_image(size[0], size[1], invert, in_3d, normalize),
        };
        return match image {
            Ok(i) => Some(IxBakedTexture {
                id,
                name,
                width: i.width(),
                height: i.height(),
                levels: encode(i.data()),
                slices: None,
                rgba: None,
            }),
            Err(e) => {
                notes.add(
                    Severity::Dropped,
                    "",
                    format!("the noise can't be baked: {e}"),
                );
                None
            }
        };
    }
    let (w, h) = (side("width", 64), side("height", 64));
    if w != h {
        notes.add(
            Severity::Approximated,
            "height",
            format!(
                "a {w}×{h} volume's slices are baked {s}×{s}: volumes are packed as square slices",
                s = w.max(h)
            ),
        );
    }
    let s = w.max(h);
    let depth = res.int("depth", 64).clamp(1, MAX_DEPTH) as u32;
    let slices = match seamless {
        Some(skirt) => noise.get_seamless_image_3d([s, s, depth], invert, skirt, normalize),
        None => noise.get_image_3d([s, s, depth], invert, normalize),
    };
    let packed = slices.map_err(|e| e.to_string()).and_then(|slices| {
        let images: Vec<TextureImage> = slices
            .iter()
            .map(|i| TextureImage {
                width: i.width(),
                height: i.height(),
                format: PixelFormat::R8,
                bytes: i.data().to_vec(),
            })
            .collect();
        TextureArray::pack_volume(&images)
    });
    match packed {
        Ok(p) => Some(IxBakedTexture {
            id,
            name,
            width: p.image.width,
            height: p.image.height,
            levels: encode(&p.image.bytes),
            slices: Some(p.layout.layers),
            rgba: None,
        }),
        Err(e) => {
            notes.add(
                Severity::Dropped,
                "",
                format!("the volume can't be baked: {e}"),
            );
            None
        }
    }
}

/// Properties the bake doesn't follow.
fn unread_notes(res: &Res<'_>, notes: &mut Notes<'_>) {
    for (key, why) in [
        (
            "color_ramp",
            "the colour ramp isn't applied; the grey levels are baked (map them in the shader)",
        ),
        (
            "as_normal_map",
            "the noise isn't turned into a normal map; the grey levels are baked",
        ),
    ] {
        if res
            .get(key)
            .is_some_and(|v| !matches!(v, crate::text::GodotVariant::Bool(false)))
        {
            notes.add(Severity::Approximated, key, why.to_owned());
        }
    }
    if res.boolean("seamless", false) {
        notes.add(
            Severity::Info,
            "seamless",
            "seamless noise is baked as Godot makes it (sampled longer by the blend skirt, its \
             halves swapped so the old edges meet in the middle, the extra strip blended over \
             those seams along a smootherstep, fitted to Godot's images within one grey level); \
             a volume's depth axis is blended the same way"
                .to_owned(),
        );
    }
}

/// The `FastNoiseLite` resource's settings, Godot's defaults where absent.
fn settings(n: &Res<'_>) -> NoiseSettings {
    let d = NoiseSettings::default();
    let f = |key: &str, default: f32| n.float(key, f64::from(default)) as f32;
    let i = |key: &str, default: i32| n.int(key, i64::from(default)) as i32;
    let pick = |key: &str| usize::try_from(n.int(key, -1)).ok();
    let offset = n.vec3("offset", [0.0; 3]).map(|v| v as f32);
    NoiseSettings {
        noise_type: pick("noise_type")
            .and_then(|k| {
                [
                    NoiseType::Simplex,
                    NoiseType::SimplexSmooth,
                    NoiseType::Cellular,
                    NoiseType::Perlin,
                    NoiseType::ValueCubic,
                    NoiseType::Value,
                ]
                .get(k)
                .copied()
            })
            .unwrap_or(d.noise_type),
        seed: i("seed", d.seed),
        frequency: f("frequency", d.frequency),
        offset,
        fractal_type: pick("fractal_type")
            .and_then(|k| {
                [
                    FractalType::None,
                    FractalType::Fbm,
                    FractalType::Ridged,
                    FractalType::PingPong,
                ]
                .get(k)
                .copied()
            })
            .unwrap_or(d.fractal_type),
        fractal_octaves: i("fractal_octaves", d.fractal_octaves),
        fractal_lacunarity: f("fractal_lacunarity", d.fractal_lacunarity),
        fractal_gain: f("fractal_gain", d.fractal_gain),
        fractal_weighted_strength: f("fractal_weighted_strength", d.fractal_weighted_strength),
        fractal_ping_pong_strength: f("fractal_ping_pong_strength", d.fractal_ping_pong_strength),
        cellular_distance_function: pick("cellular_distance_function")
            .and_then(|k| {
                [
                    CellularDistance::Euclidean,
                    CellularDistance::EuclideanSquared,
                    CellularDistance::Manhattan,
                    CellularDistance::Hybrid,
                ]
                .get(k)
                .copied()
            })
            .unwrap_or(d.cellular_distance_function),
        cellular_return_type: pick("cellular_return_type")
            .and_then(|k| {
                [
                    CellularReturn::CellValue,
                    CellularReturn::Distance,
                    CellularReturn::Distance2,
                    CellularReturn::Distance2Add,
                    CellularReturn::Distance2Sub,
                    CellularReturn::Distance2Mul,
                    CellularReturn::Distance2Div,
                ]
                .get(k)
                .copied()
            })
            .unwrap_or(d.cellular_return_type),
        cellular_jitter: f("cellular_jitter", d.cellular_jitter),
        domain_warp_enabled: n.boolean("domain_warp_enabled", d.domain_warp_enabled),
        domain_warp_type: pick("domain_warp_type")
            .and_then(|k| {
                [
                    DomainWarpType::Simplex,
                    DomainWarpType::SimplexReduced,
                    DomainWarpType::BasicGrid,
                ]
                .get(k)
                .copied()
            })
            .unwrap_or(d.domain_warp_type),
        domain_warp_amplitude: f("domain_warp_amplitude", d.domain_warp_amplitude),
        domain_warp_frequency: f("domain_warp_frequency", d.domain_warp_frequency),
        domain_warp_fractal_type: pick("domain_warp_fractal_type")
            .and_then(|k| {
                [
                    DomainWarpFractal::None,
                    DomainWarpFractal::Progressive,
                    DomainWarpFractal::Independent,
                ]
                .get(k)
                .copied()
            })
            .unwrap_or(d.domain_warp_fractal_type),
        domain_warp_fractal_octaves: i(
            "domain_warp_fractal_octaves",
            d.domain_warp_fractal_octaves,
        ),
        domain_warp_fractal_lacunarity: f(
            "domain_warp_fractal_lacunarity",
            d.domain_warp_fractal_lacunarity,
        ),
        domain_warp_fractal_gain: f("domain_warp_fractal_gain", d.domain_warp_fractal_gain),
    }
}
