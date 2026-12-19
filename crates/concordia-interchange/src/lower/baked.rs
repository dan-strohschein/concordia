//! Baked textures (since 1.46, M21 21.59): each `IxBakedTexture` → `<dest>/textures/<name>.png`,
//! a linear grey PNG asset registered under its source (a volume without mips, so its slices
//! never bleed into each other). A colour one (since 1.50) is written as its RGBA, decoded for its
//! usage.

use base64::Engine as _;
use concordia_core::id::AssetId;
use concordia_import_model::TextureUsage;

use super::ctx::{Ctx, entry, source};
use super::names::unique_slugs;
use super::{PlannedAsset, PlannedContent, PlannedFile};
use crate::model::{IxBakedTexture, IxTextureUsage};
use crate::report::{ReportCategory, Severity};

/// Every baked texture's file (one that doesn't encode is reported and left out).
pub(crate) fn baked_files(textures: &[IxBakedTexture], ctx: &mut Ctx<'_>) -> Vec<PlannedFile> {
    let names = unique_slugs(textures.iter().map(|t| t.name.as_str()));
    let mut out = Vec::new();
    for (t, name) in textures.iter().zip(names) {
        match file(t, &name, ctx) {
            Ok(f) => out.push(f),
            Err(e) => {
                ctx.report(entry(
                    Severity::Dropped,
                    ReportCategory::Texture,
                    source("", t.id.as_str(), ""),
                    "baked_texture",
                    format!("the baked texture can't be written ({e}); it is left out"),
                ));
            }
        }
    }
    out
}

fn file(t: &IxBakedTexture, name: &str, ctx: &Ctx<'_>) -> Result<PlannedFile, String> {
    let levels = base64::engine::general_purpose::STANDARD
        .decode(&t.levels)
        .map_err(|e| format!("its levels aren't base64: {e}"))?;
    let per_texel = if t.rgba.is_some() { 4 } else { 1 };
    let texels = u64::from(t.width) * u64::from(t.height);
    if texels == 0 || levels.len() as u64 != texels * per_texel {
        return Err(format!(
            "{} bytes for {} × {} texels",
            levels.len(),
            t.width,
            t.height
        ));
    }
    let rgba: Vec<u8> = match t.rgba {
        Some(_) => levels,
        None => levels.iter().flat_map(|&l| [l, l, l, 255]).collect(),
    };
    let bytes = concordia_gen::texture::png(t.width, t.height, &rgba).map_err(|e| e.to_string())?;
    let id = ctx
        .id::<AssetId>("asset", t.id.as_str())
        .map_err(|e| e.to_string())?;
    let settings = concordia_assets::ImageSettings {
        generate_mips: t.slices.is_none(),
        ..t.rgba
            .map_or(TextureUsage::Data, IxTextureUsage::decode)
            .settings()
    };
    let settings = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    Ok(PlannedFile {
        path: format!("{}/textures/{name}.png", ctx.opts.dest),
        content: PlannedContent::Bytes(bytes),
        asset: Some(PlannedAsset {
            id,
            settings: Some(settings),
        }),
        origin: Some(t.id.as_str().to_owned()),
    })
}
