//! Copied assets and texture variants: an image used with different decode settings (color,
//! data, normal map, channel map) is copied once per settings, each with its own sidecar.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, ImageSettings, TextureFilter, TextureUv, UvSet};
use concordia_core::id::AssetId;
use concordia_import_model::{TextureUsage, Uv1Mode, check_sample_rate};

use super::ctx::{Ctx, entry, source};
use super::names::safe_relative;
use super::{PlannedAsset, PlannedContent, PlannedFile};
use crate::model::{IxAsset, IxAssetKind, IxDocument, IxTexture, IxTextureRef, IxUvTransform};
use crate::report::{ReportCategory, Severity, SourceRef};

/// One copy of an asset with its settings.
struct Variant {
    path: String,
    id: AssetId,
    settings: Option<serde_json::Value>,
}

/// The document's assets and textures, and the copies materials asked for.
pub(crate) struct Assets<'d> {
    assets: Vec<&'d IxAsset>,
    textures: BTreeMap<&'d str, &'d IxTexture>,
    variants: BTreeMap<&'d str, Vec<Variant>>,
    /// Assets lowering generates (terrain chunks), by source id; they plan their own files.
    generated: std::collections::BTreeSet<String>,
    /// Source assets lowering read into generated files (raw terrain maps): not copied.
    consumed: std::collections::BTreeSet<String>,
    /// The baked textures' ids (their PNGs are written by `baked::baked_files`).
    baked: std::collections::BTreeSet<&'d str>,
}

impl<'d> Assets<'d> {
    /// Indexes the document's assets; unsafe paths are blocked.
    pub fn new(doc: &'d IxDocument, ctx: &mut Ctx<'_>) -> Self {
        let mut assets = Vec::new();
        for asset in &doc.assets {
            match safe_relative(&asset.path) {
                true => {
                    report_uv1_off_models(asset, ctx);
                    report_bad_sample_rate(asset, ctx);
                    assets.push(asset);
                }
                false => {
                    ctx.report(entry(
                        Severity::Blocked,
                        ReportCategory::Asset,
                        source("", asset.id.as_str(), "path"),
                        "path",
                        format!(
                            "asset path {:?} must be relative and stay inside the source",
                            asset.path
                        ),
                    ));
                }
            }
        }
        let textures = doc.textures.iter().map(|t| (t.id.as_str(), t)).collect();
        Self {
            assets,
            textures,
            baked: doc.baked_textures.iter().map(|t| t.id.as_str()).collect(),
            variants: BTreeMap::new(),
            generated: Default::default(),
            consumed: Default::default(),
        }
    }

    fn asset(&self, id: &str) -> Option<&'d IxAsset> {
        self.assets.iter().copied().find(|a| a.id.as_str() == id)
    }

    /// The asset id of `asset`'s plain copy (meshes, sounds), if it is in the document or
    /// generated.
    pub fn plain(&self, ctx: &Ctx<'_>, asset: &str) -> Option<AssetId> {
        if !self.generated.contains(asset) {
            self.asset(asset)?;
        }
        ctx.id("asset", asset).ok()
    }

    /// Marks a source asset as read into generated files, so it isn't copied.
    pub fn consume(&mut self, asset: &str) {
        self.consumed.insert(asset.to_owned());
    }

    /// Registers an asset lowering generates under source id `asset`.
    pub fn add_generated(&mut self, asset: &str) {
        self.generated.insert(asset.to_owned());
    }

    /// The asset a texture slot reads, decoded for `usage`; problems are reported at `at`.
    pub fn texture(
        &mut self,
        ctx: &mut Ctx<'_>,
        at: &SourceRef,
        slot: &IxTextureRef,
        usage: TextureUsage,
    ) -> Option<AssetRef> {
        if let Some(id) = self.baked_of(ctx, slot) {
            return Some(AssetRef::Asset { id, sub: None });
        }
        let Some(image) = self.image_of(slot) else {
            ctx.report(entry(
                Severity::Dropped,
                ReportCategory::Texture,
                at.clone(),
                "texture",
                format!(
                    "texture {} is not an image asset in the document; the slot is empty",
                    slot.texture
                ),
            ));
            return None;
        };
        let settings = ImageSettings {
            channels: slot.channels,
            ..usage.settings()
        };
        let id = self.variant(ctx, image, settings)?;
        Some(AssetRef::Asset { id, sub: None })
    }

    /// The baked texture a slot reads (since 1.50): its own PNG, decoded as it was baked.
    fn baked_of(&self, ctx: &Ctx<'_>, slot: &IxTextureRef) -> Option<AssetId> {
        let texture = self.textures.get(slot.texture.as_str())?;
        self.baked
            .contains(texture.asset.as_str())
            .then(|| ctx.id("asset", texture.asset.as_str()).ok())
            .flatten()
    }

    fn image_of(&self, slot: &IxTextureRef) -> Option<&'d IxAsset> {
        let texture = self.textures.get(slot.texture.as_str())?;
        self.asset(texture.asset.as_str())
            .filter(|a| a.kind == IxAssetKind::Image)
    }

    /// The copy of `image` with `settings`, created if new (the first keeps the plain path).
    fn variant(
        &mut self,
        ctx: &Ctx<'_>,
        image: &'d IxAsset,
        settings: ImageSettings,
    ) -> Option<AssetId> {
        let settings = serde_json::to_value(settings).ok()?;
        let variants = self.variants.entry(image.id.as_str()).or_default();
        if let Some(v) = variants
            .iter()
            .find(|v| v.settings.as_ref() == Some(&settings))
        {
            return Some(v.id);
        }
        let first = variants.is_empty();
        let (path, id) = match first {
            true => (
                asset_path(ctx, &image.path, None),
                ctx.id("asset", image.id.as_str()).ok()?,
            ),
            false => {
                let tag = blake3::hash(settings.to_string().as_bytes()).to_hex()[..8].to_owned();
                (
                    asset_path(ctx, &image.path, Some(&tag)),
                    ctx.id("asset", &format!("{}#{settings}", image.id)).ok()?,
                )
            }
        };
        variants.push(Variant {
            path,
            id,
            settings: Some(settings),
        });
        Some(id)
    }

    /// Every kept asset with the project path of its plain copy, for the asset registry.
    pub fn registered(&self, ctx: &Ctx<'_>) -> Vec<(&'d IxAsset, String)> {
        self.assets
            .iter()
            .filter(|a| !self.consumed.contains(a.id.as_str()))
            .map(|a| (*a, asset_path(ctx, &a.path, None)))
            .collect()
    }

    /// Every copy, in document order.
    pub fn files(&self, ctx: &Ctx<'_>) -> Vec<PlannedFile> {
        let mut out = Vec::new();
        for asset in &self.assets {
            if self.consumed.contains(asset.id.as_str()) {
                continue;
            }
            let from = ctx.opts.source_root.join(&asset.path);
            match self.variants.get(asset.id.as_str()) {
                Some(variants) => out.extend(variants.iter().map(|v| PlannedFile {
                    path: v.path.clone(),
                    content: PlannedContent::Copy(from.clone()),
                    asset: Some(PlannedAsset {
                        id: v.id,
                        settings: v.settings.clone(),
                    }),
                    origin: Some(asset.path.clone()),
                })),
                None if asset.kind == IxAssetKind::Text => out.push(PlannedFile {
                    path: asset_path(ctx, &asset.path, None),
                    content: PlannedContent::Copy(from),
                    asset: None,
                    origin: Some(asset.path.clone()),
                }),
                None => {
                    if let Ok(id) = ctx.id("asset", asset.id.as_str()) {
                        out.push(PlannedFile {
                            path: asset_path(ctx, &asset.path, None),
                            content: PlannedContent::Copy(from),
                            asset: Some(PlannedAsset {
                                id,
                                settings: model_settings(asset),
                            }),
                            origin: Some(asset.path.clone()),
                        });
                    }
                }
            }
        }
        out
    }
}

/// A model's settings over its importer's defaults: `uv1: generate` (since 1.8), `lods: true`
/// (M21 21.89) and a usable `sample_rate` (since 1.71) when asked.
fn model_settings(asset: &IxAsset) -> Option<serde_json::Value> {
    if asset.kind != IxAssetKind::Model {
        return None;
    }
    let mut settings = serde_json::Map::new();
    if asset.generate_uv1 == Some(true) {
        settings.insert("uv1".into(), serde_json::json!(Uv1Mode::Generate));
    }
    if asset.generate_lods == Some(true) {
        settings.insert("lods".into(), serde_json::Value::Bool(true));
    }
    if let Some(rate) = asset.sample_rate.filter(|r| check_sample_rate(*r).is_ok()) {
        settings.insert("sample_rate".into(), serde_json::json!(rate));
    }
    (!settings.is_empty()).then_some(serde_json::Value::Object(settings))
}

/// A `sample_rate` off a model, or one the model importers refuse: dropped (the file's keys play).
fn report_bad_sample_rate(asset: &IxAsset, ctx: &mut Ctx<'_>) {
    let Some(rate) = asset.sample_rate else {
        return;
    };
    let why = match (asset.kind, check_sample_rate(rate)) {
        (IxAssetKind::Model, Ok(())) => return,
        (IxAssetKind::Model, Err(e)) => e,
        (kind, _) => format!("sample_rate applies to models; {} is {kind:?}", asset.path),
    };
    ctx.report(entry(
        Severity::Dropped,
        ReportCategory::Asset,
        source("", asset.id.as_str(), "sample_rate"),
        "sample_rate",
        format!("{why}; the file's own keys play"),
    ));
}

/// `generate_uv1` on an asset that isn't a model has no UV sets to generate: dropped.
fn report_uv1_off_models(asset: &IxAsset, ctx: &mut Ctx<'_>) {
    if asset.kind != IxAssetKind::Model && asset.generate_uv1.is_some() {
        ctx.report(entry(
            Severity::Dropped,
            ReportCategory::Asset,
            source("", asset.id.as_str(), "generate_uv1"),
            "generate_uv1",
            format!(
                "generate_uv1 applies to models; {} is {:?}",
                asset.path, asset.kind
            ),
        ));
    }
}

/// `<dest>/assets/<path>`, with `.<tag>` before the extension for a variant.
fn asset_path(ctx: &Ctx<'_>, path: &str, tag: Option<&str>) -> String {
    let path = match (tag, path.rsplit_once('.')) {
        (Some(tag), Some((stem, ext))) if !stem.ends_with('/') => format!("{stem}.{tag}.{ext}"),
        (Some(tag), _) => format!("{path}.{tag}"),
        (None, _) => path.to_owned(),
    };
    format!("{}/assets/{path}", ctx.opts.dest)
}

/// A slot's UV set and transform as the material's slot reads them (M5 5.0): sets past 1 and
/// non-finite transforms fall back to set 0 and the identity, reported approximated at `at`.
pub(crate) fn slot_uv(ctx: &mut Ctx<'_>, at: &SourceRef, slot: &IxTextureRef) -> TextureUv {
    let set = match slot.uv_set {
        0 => UvSet::Uv0,
        1 => UvSet::Uv1,
        n => {
            ctx.report(
                entry(
                    Severity::Approximated,
                    ReportCategory::Texture,
                    at.clone(),
                    "uv_set",
                    format!("UV set {n} is past the engine's two; UV set 0 is used"),
                )
                .with_fallback("uv set 0"),
            );
            UvSet::Uv0
        }
    };
    let IxUvTransform {
        offset,
        rotation,
        scale,
    } = slot.transform;
    if !offset
        .iter()
        .chain(&scale)
        .chain([&rotation])
        .all(|v| v.is_finite())
    {
        ctx.report(
            entry(
                Severity::Approximated,
                ReportCategory::Texture,
                at.clone(),
                "uv_transform",
                format!(
                    "UV transform {:?} is not finite; the identity is used",
                    slot.transform
                ),
            )
            .with_fallback("identity transform"),
        );
        return TextureUv {
            set,
            filter: texture_filter(slot.filter),
            ..TextureUv::default()
        };
    }
    TextureUv {
        set,
        offset,
        rotation,
        scale,
        filter: texture_filter(slot.filter),
    }
}

/// The engine's filter for `filter` (M21 21.81).
pub(crate) fn texture_filter(filter: crate::model::IxTextureFilter) -> TextureFilter {
    match filter {
        crate::model::IxTextureFilter::Default => TextureFilter::Default,
        crate::model::IxTextureFilter::Nearest => TextureFilter::Nearest,
        crate::model::IxTextureFilter::Linear => TextureFilter::Linear,
    }
}
