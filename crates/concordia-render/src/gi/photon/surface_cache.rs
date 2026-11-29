//! The surface cache (M9 9.3b, ADR-0202): `concordia-photon`'s cards placed per mesh, an atlas of
//! rectangles per instance's card, and the three atlas textures capture writes (albedo and
//! opacity; octahedral normal, card depth and coverage; emission). Each frame it plans the cards
//! still to capture within its texel budget; the renderer draws them (`capture`).

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use concordia_assets::{AssetRef, MeshData};
use concordia_core::id::EntityId;
use concordia_core::math::camera::rh::{proj::directx, view::look_to_mat4};
use concordia_core::math::{Mat4, Vec3};
use concordia_photon::atlas::{Atlas, CaptureRequest, Rect, schedule};
use concordia_photon::cards::{Card, CardSettings, place_cards};
use concordia_rhi::{
    BufferDesc, BufferUsage, Command, CommandList, Device, Format, MemoryLocation, Texture,
    TextureDesc, TextureUsage, transfer,
};

use crate::{RenderError, RenderWorld};

/// The atlas's albedo and opacity format.
pub(crate) const ALBEDO: Format = Format::Rgba8Unorm;
/// Normal (octahedral xy), depth across the card (0 at its face) and coverage.
pub(crate) const NORMAL: Format = Format::Rgba16Float;
/// Emission in nits (unexposed).
pub(crate) const EMISSION: Format = Format::Rgba16Float;
/// The cards' lit radiance (M9 9.4a).
pub(crate) const RADIANCE: Format = Format::Rgba16Float;
/// Their indirect irradiance, accumulated over frames (M9 9.4b).
pub(crate) const INDIRECT: Format = Format::Rgba16Float;

/// One of the atlas's textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheTarget {
    Albedo,
    Normal,
    Emission,
    Radiance,
    Indirect,
}

impl CacheTarget {
    /// The targets capture writes.
    pub(crate) const CAPTURED: [Self; 3] = [Self::Albedo, Self::Normal, Self::Emission];
    pub(crate) const ALL: [Self; 5] = [
        Self::Albedo,
        Self::Normal,
        Self::Emission,
        Self::Radiance,
        Self::Indirect,
    ];

    pub(crate) fn format(self) -> Format {
        match self {
            Self::Albedo => ALBEDO,
            Self::Normal => NORMAL,
            Self::Emission => EMISSION,
            Self::Radiance => RADIANCE,
            Self::Indirect => INDIRECT,
        }
    }

    /// How its texture is made: drawn into by capture, or written by the lighting passes.
    pub(crate) fn usage(self) -> TextureUsage {
        match self {
            Self::Radiance | Self::Indirect => super::card_light::RADIANCE_USAGE,
            _ => super::capture::ATLAS_USAGE,
        }
    }
}

/// How large the cache is and how fast it fills.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SurfaceCacheSettings {
    /// Atlas side in texels (a power of two).
    pub atlas: u32,
    /// Card texels per metre at LOD 0.
    pub texels_per_metre: f32,
    /// Texels captured per frame (the first card is captured even over it).
    pub budget: u64,
    /// The largest card side in texels (the capture targets' size).
    pub max_card: u32,
    /// Card placement.
    pub cards: CardSettings,
}

impl Default for SurfaceCacheSettings {
    fn default() -> Self {
        Self {
            atlas: 1024,
            texels_per_metre: 32.0,
            budget: 64 * 1024,
            max_card: 128,
            cards: CardSettings::default(),
        }
    }
}

/// An instance's card in the atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CachedCard {
    pub entity: EntityId,
    pub card: Card,
    pub rect: Rect,
    pub captured: bool,
    /// Clip → world of its capture (identity until captured).
    pub inv_view_proj: Mat4,
    /// World → clip of its capture.
    pub view_proj: Mat4,
    /// The instance's world matrix at capture.
    pub world: Mat4,
    /// The capture's depth range in metres.
    pub depth_extent: f32,
    /// Frames the lighting passes have lit it.
    pub lit_frames: u32,
}

/// A card to capture this frame: the draw it belongs to, where it goes, and its view.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardJob {
    /// The draw's index in the frame's `RenderWorld::draws`.
    pub item: usize,
    pub rect: Rect,
    /// World to clip, looking at the card's face (reverse-Z).
    pub view_proj: Mat4,
    /// World to view.
    pub view: Mat4,
    /// Where the view looks from, in the world.
    pub eye: Vec3,
}

/// The cache.
pub(crate) struct SurfaceCache {
    settings: SurfaceCacheSettings,
    atlas: Atlas,
    /// Albedo, normal, emission, radiance, and the two indirect textures (a pair: one is read
    /// while the other is written; `latest` is the one written last).
    textures: [Texture; 6],
    /// Their bindless indices.
    indices: [u32; 6],
    latest: usize,
    /// Whether the captured textures hold anything yet (their first use discards them).
    written: bool,
    /// Whether the radiance and indirect textures do.
    lit: bool,
    gathered: [bool; 2],
    /// This frame's lighting work, set by the technique.
    lighting: Option<CardWork>,
    tables: super::card_tables::CardTables,
    cards: BTreeMap<AssetRef, Vec<Card>>,
    entries: BTreeMap<(EntityId, usize), CachedCard>,
    captured_last: usize,
}

impl SurfaceCache {
    /// An empty cache with its atlas textures.
    pub(crate) fn new(
        device: &dyn Device,
        settings: SurfaceCacheSettings,
    ) -> Result<Self, RenderError> {
        let bad = |why: &str| {
            Err(RenderError::InvalidSettings(format!(
                "surface cache: {why}"
            )))
        };
        if !(settings.texels_per_metre.is_finite() && settings.texels_per_metre > 0.0) {
            return bad("texels_per_metre must be positive");
        }
        if settings.max_card == 0 || settings.max_card > settings.atlas {
            return bad("max_card must be within the atlas");
        }
        let atlas =
            Atlas::new(settings.atlas).map_err(|e| RenderError::InvalidSettings(e.to_string()))?;
        let side = NonZeroU32::new(settings.atlas).unwrap_or(NonZeroU32::MIN);
        let make = |target: CacheTarget| {
            device.create_texture(&TextureDesc {
                width: side,
                height: side,
                format: target.format(),
                usage: target.usage(),
                label: format!("surface cache {target:?}"),
                ..TextureDesc::default()
            })
        };
        let textures = [
            make(CacheTarget::Albedo)?,
            make(CacheTarget::Normal)?,
            make(CacheTarget::Emission)?,
            make(CacheTarget::Radiance)?,
            make(CacheTarget::Indirect)?,
            make(CacheTarget::Indirect)?,
        ];
        let mut indices = [0; 6];
        for (i, t) in textures.iter().enumerate() {
            indices[i] = device.texture_index(*t)?.0;
        }
        Ok(Self {
            settings,
            atlas,
            textures,
            indices,
            written: false,
            lit: false,
            gathered: [false; 2],
            latest: 0,
            lighting: None,
            tables: Default::default(),
            cards: BTreeMap::new(),
            entries: BTreeMap::new(),
            captured_last: 0,
        })
    }

    /// Whether mesh `reference` has its cards.
    pub(crate) fn holds(&self, reference: &AssetRef) -> bool {
        self.cards.contains_key(reference)
    }

    /// Places mesh `reference`'s cards.
    pub(crate) fn add_mesh(
        &mut self,
        reference: &AssetRef,
        mesh: &MeshData,
    ) -> Result<(), RenderError> {
        let triangles = concordia_sdf::triangles(&mesh.positions, &mesh.indices)
            .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))?;
        let cards = place_cards(&triangles, &self.settings.cards)
            .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))?;
        self.cards.insert(reference.clone(), cards);
        Ok(())
    }

    /// This frame's cards to capture: every drawn instance's cards get atlas space (freed when
    /// the instance goes), and those not yet captured are scheduled within the budget, largest
    /// on screen (seen from `eye`) first.
    pub(crate) fn plan(&mut self, world: &RenderWorld, eye: Vec3) -> Vec<CardJob> {
        let mut seen = BTreeMap::new();
        for (item, draw) in world.draws.iter().enumerate() {
            let Some(cards) = self.cards.get(&draw.mesh) else {
                continue;
            };
            for (c, card) in cards.iter().enumerate() {
                seen.insert((draw.entity, c), (item, *card, draw.world));
            }
        }
        self.release_unseen(&seen);
        let mut requests = Vec::new();
        let mut pending = Vec::new();
        for (key, (item, card, world_m)) in &seen {
            if !self.entries.contains_key(key) {
                let [w, h] = self.texels(card, world_m);
                let Some(rect) = self.atlas.alloc(w, h) else {
                    continue;
                };
                let entry = CachedCard {
                    entity: key.0,
                    card: *card,
                    rect,
                    captured: false,
                    inv_view_proj: Mat4::IDENTITY,
                    view_proj: Mat4::IDENTITY,
                    world: *world_m,
                    depth_extent: 0.0,
                    lit_frames: 0,
                };
                self.entries.insert(*key, entry);
            }
            let entry = &self.entries[key];
            if entry.captured {
                continue;
            }
            let centre = world_m.transform_point3((card.min + card.max) / 2.0);
            let across = u64::from(entry.rect.width) * u64::from(entry.rect.height);
            requests.push(CaptureRequest {
                card: pending.len() as u32,
                texels: across,
                screen: entry.rect.width.max(entry.rect.height) as f32
                    / centre.distance(eye).max(0.01),
            });
            pending.push((*key, *item, *world_m));
        }
        let picked = schedule(&requests, self.settings.budget);
        self.captured_last = picked.len();
        picked
            .into_iter()
            .map(|i| {
                let (key, item, world_m) = pending[i as usize];
                let entry = self.entries.get_mut(&key).expect("planned above");
                entry.captured = true;
                let CardView {
                    view_proj,
                    view,
                    eye,
                    depth_extent,
                } = card_view(&entry.card, &world_m);
                entry.inv_view_proj = view_proj.inverse();
                entry.view_proj = view_proj;
                entry.world = world_m;
                entry.depth_extent = depth_extent;
                entry.lit_frames = 0;
                CardJob {
                    item,
                    rect: entry.rect,
                    view_proj,
                    view,
                    eye,
                }
            })
            .collect()
    }

    /// Frees the cards of instances not drawn this frame.
    fn release_unseen(&mut self, seen: &BTreeMap<(EntityId, usize), (usize, Card, Mat4)>) {
        let gone: Vec<_> = self
            .entries
            .keys()
            .filter(|k| !seen.contains_key(k))
            .copied()
            .collect();
        for key in gone {
            if let Some(entry) = self.entries.remove(&key) {
                self.atlas.free(entry.rect);
            }
        }
    }

    /// A card's texels across at LOD 0 on an instance placed by `world`, within `max_card`.
    fn texels(&self, card: &Card, world: &Mat4) -> [u32; 2] {
        let scaled = Card {
            min: card.min * axis_scales(world),
            max: card.max * axis_scales(world),
            ..*card
        };
        scaled
            .resolution(self.settings.texels_per_metre, 0)
            .map(|t| t.min(self.settings.max_card))
    }

    /// Cards captured by the last plan.
    pub(crate) fn captured_last_frame(&self) -> usize {
        self.captured_last
    }

    /// Every instance's card, in (entity, card) order.
    pub(crate) fn cards(&self) -> Vec<CachedCard> {
        self.entries.values().copied().collect()
    }

    /// The atlas texture of `target`.
    pub(crate) fn texture(&self, target: CacheTarget) -> Texture {
        self.textures[self.slot(target)]
    }

    /// The atlas side in texels.
    pub(crate) fn side(&self) -> u32 {
        self.settings.atlas
    }

    /// Whether the atlas has been written (else its first use may discard it); marks it written.
    pub(crate) fn take_first_use(&mut self) -> bool {
        !std::mem::replace(&mut self.written, true)
    }

    /// The same for the radiance texture.
    pub(crate) fn take_first_light(&mut self) -> bool {
        !std::mem::replace(&mut self.lit, true)
    }

    /// Where `target`'s texture is (the indirect pair's latest for `Indirect`).
    fn slot(&self, target: CacheTarget) -> usize {
        match target {
            CacheTarget::Indirect => 4 + self.latest,
            t => t as usize,
        }
    }

    /// This frame's indirect pair: the texture to read (the latest) and the one to write, each
    /// with its bindless index and whether this is its first use; the written one becomes the
    /// latest.
    pub(crate) fn swap_indirect(&mut self) -> IndirectPair {
        let (read, write) = (4 + self.latest, 5 - self.latest);
        let pair = IndirectPair {
            read: (
                self.textures[read],
                self.indices[read],
                !self.gathered[read - 4],
            ),
            write: (
                self.textures[write],
                self.indices[write],
                !self.gathered[write - 4],
            ),
        };
        self.gathered[write - 4] = true;
        self.latest = write - 4;
        pair
    }

    /// `target`'s bindless index.
    pub(crate) fn texture_index(&self, target: CacheTarget) -> u32 {
        self.indices[self.slot(target)]
    }

    /// Hands the frame the work lighting the cards (the technique's, from `prepare`).
    pub(crate) fn set_lighting(&mut self, work: Option<CardWork>) {
        self.lighting = work;
    }

    /// This frame's lighting work, taken.
    pub(crate) fn take_lighting(&mut self) -> Option<CardWork> {
        self.lighting.take()
    }

    /// Uploads the captured cards and their instances for this frame's lighting and lookups,
    /// then counts the frame as lit for each (a card's frames lit weight its accumulation).
    pub(crate) fn upload_tables(
        &mut self,
        device: &dyn Device,
    ) -> Result<super::card_tables::TableRefs, RenderError> {
        let captured: Vec<CachedCard> = self.cards().into_iter().filter(|c| c.captured).collect();
        let refs = self.tables.upload(device, &captured)?;
        for entry in self.entries.values_mut().filter(|e| e.captured) {
            entry.lit_frames = entry.lit_frames.saturating_add(1);
        }
        Ok(refs)
    }

    /// `target`'s texels in `rect`, row by row, as floats (tests and tools).
    pub(crate) fn read(
        &self,
        device: &dyn Device,
        target: CacheTarget,
        rect: Rect,
    ) -> Result<Vec<[f32; 4]>, RenderError> {
        let bpp: u32 = match target.format() {
            Format::Rgba8Unorm => 4,
            _ => 8,
        };
        let side = self.settings.atlas;
        let bytes = u64::from(side) * u64::from(side) * u64::from(bpp);
        let readback = device.create_buffer(&BufferDesc {
            size: NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN),
            usage: BufferUsage::COPY_DST,
            memory: MemoryLocation::Readback,
            label: "surface cache readback".into(),
        })?;
        let mut list = CommandList::new("surface cache readback");
        list.push(Command::CopyTextureToBuffer {
            src: self.texture(target),
            mip: 0,
            dst: readback,
            offset: 0,
            bytes_per_row: side * bpp,
        });
        let read = transfer::submit_and_wait(device, &list)
            .and_then(|()| device.read_buffer(readback, 0, bytes));
        device.destroy_buffer(readback);
        let raw = read?;
        let mut out = Vec::with_capacity((rect.width * rect.height) as usize);
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                let at = ((y * side + x) * bpp) as usize;
                out.push(texel(&raw[at..at + bpp as usize]));
            }
        }
        Ok(out)
    }
}

/// One RGBA texel as floats: 8-bit unorm (4 bytes) or half floats (8).
fn texel(bytes: &[u8]) -> [f32; 4] {
    match bytes.len() {
        4 => [0, 1, 2, 3].map(|i| f32::from(bytes[i]) / 255.0),
        _ => [0, 1, 2, 3].map(|i| {
            crate::motion::half_to_f32(u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]))
        }),
    }
}

/// The lengths of `world`'s basis vectors.
fn axis_scales(world: &Mat4) -> Vec3 {
    Vec3::new(
        world.x_axis.truncate().length(),
        world.y_axis.truncate().length(),
        world.z_axis.truncate().length(),
    )
}

/// The view of `card` on an instance placed by `world`: an orthographic projection of the card's
/// box seen from outside its face, looking against its facing, u along its first tangent axis
/// and v along its second; depth spans the box (and a margin either side). World to clip, world
/// to view, and the eye in the world.
pub(crate) fn card_view(card: &Card, world: &Mat4) -> CardView {
    let n = card.normal();
    let [t0, t1] = card.facing.tangents();
    let size = (card.max - card.min).max(Vec3::splat(1e-4));
    let margin = 0.01 * size.max_element() + 1e-3;
    let centre = (card.min + card.max) / 2.0;
    let eye = centre + n * (size[card.facing.axis] / 2.0 + margin);
    let mut up = Vec3::ZERO;
    up[t1] = 1.0;
    let view = look_to_mat4(eye, -n, up);
    let (w, h) = (size[t0] / 2.0, size[t1] / 2.0);
    let far = size[card.facing.axis] + 2.0 * margin;
    let proj = directx::orthographic(-w, w, -h, h, far, 0.0);
    let to_local = world.inverse();
    let view = view * to_local;
    CardView {
        view_proj: proj * view,
        view,
        eye: world.transform_point3(eye),
        depth_extent: far * axis_scales(world)[card.facing.axis],
    }
}

/// A card's capture view: world → clip and → view, the eye, and its depth range in metres.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardView {
    pub view_proj: Mat4,
    pub view: Mat4,
    pub eye: Vec3,
    pub depth_extent: f32,
}

/// The indirect textures a frame reads and writes: texture, bindless index, first use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct IndirectPair {
    pub read: (Texture, u32, bool),
    pub write: (Texture, u32, bool),
}

/// One frame's lighting of the cards: direct light first (adding last frame's indirect
/// irradiance, writing radiance), then radiosity (reading that radiance at its hits, writing
/// indirect irradiance for the next frame); and whether each pass writes its texture first.
pub(crate) struct CardWork {
    pub radiosity: Option<Vec<Command>>,
    pub light: Vec<Command>,
    pub first_radiance: bool,
    /// The indirect pair (with radiosity).
    pub indirect: Option<IndirectPair>,
}
