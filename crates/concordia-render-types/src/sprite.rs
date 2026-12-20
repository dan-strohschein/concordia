//! Billboards and 3D text as draws (M21 21.19, ADR-0444): each becomes an ordinary mesh draw whose
//! world matrix faces the frame's camera, with a derived material. The GPU renderer and the path
//! tracer both build their draws here, so they see the same oriented quads.

use std::sync::Arc;

use concordia_assets::{AssetRef, MeshData, TextureData, TextureFilter, TextureUv, shapes};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat3, Mat4, Quat, Vec3};

use crate::billboard::{Billboard, Facing, HorizontalAlign, TextRender};
use crate::generated::{GeneratedAssets, SpriteLook, SpriteMaterial, content_key, generated_ref};

/// The unit quad billboards draw: 1 × 1 on XY facing +Z, centred, v down.
pub const QUAD_MESH: &str = "builtin:mesh/quad";
/// The nearest a fixed-size sprite is scaled for (keeps it finite at the eye).
const MIN_DEPTH: f32 = 1.0e-3;
/// Below this horizontal length the camera looks straight up or down: `AxisY` has no heading.
const MIN_HEADING: f32 = 1.0e-4;

/// The camera a frame's sprites face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpriteView {
    /// Camera → world.
    pub camera: Mat4,
    /// Perspective (fixed-size sprites scale with depth) or orthographic.
    pub perspective: bool,
}

/// How a quad sits on its entity: facing, screen sizing, pivot and offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// How it turns toward the camera.
    pub facing: Facing,
    /// Scaled by view depth (constant on screen).
    pub fixed_size: bool,
    /// The quad point on the origin: (0, 0) bottom left, (1, 1) top right.
    pub pivot: [f32; 2],
    /// Moved in its own plane, world units.
    pub offset: [f32; 2],
}

/// The world matrix of a centred quad `size` wide and high, placed by `p` on an entity at
/// `world`, seen from `view`: the entity's scale and position, the facing's rotation.
pub fn sprite_matrix(world: &Mat4, size: [f32; 2], p: &Placement, view: &SpriteView) -> Mat4 {
    let (scale, rotation, position) = world.to_scale_rotation_translation();
    let turn = facing_rotation(p.facing, rotation, &view.camera);
    let k = match p.fixed_size {
        true => screen_scale(position, view),
        false => 1.0,
    };
    let (sx, sy) = (scale.x * k, scale.y * k);
    let (w, h) = (size[0] * sx, size[1] * sy);
    let centre = Vec3::new(
        (0.5 - p.pivot[0]) * w + p.offset[0] * sx,
        (0.5 - p.pivot[1]) * h + p.offset[1] * sy,
        0.0,
    );
    Mat4::from_scale_rotation_translation(Vec3::new(w, h, 1.0), turn, position + turn * centre)
}

/// The rotation a quad of `facing` takes: the camera's, upright toward it, or the entity's own.
pub fn facing_rotation(facing: Facing, own: Quat, camera: &Mat4) -> Quat {
    let (_, turn, _) = camera.to_scale_rotation_translation();
    match facing {
        Facing::Fixed => own,
        Facing::Camera => turn,
        Facing::AxisY => {
            let back = turn * Vec3::Z;
            let flat = Vec3::new(back.x, 0.0, back.z);
            if flat.length() < MIN_HEADING {
                return own;
            }
            let flat = flat.normalize();
            Quat::from_mat3(&Mat3::from_cols(Vec3::Y.cross(flat), Vec3::Y, flat))
        }
    }
}

/// A fixed-size sprite's scale at `position`: its depth before a perspective camera, else 1.
fn screen_scale(position: Vec3, view: &SpriteView) -> f32 {
    if !view.perspective {
        return 1.0;
    }
    let eye = view.camera.transform_point3(Vec3::ZERO);
    let forward = view
        .camera
        .transform_vector3(Vec3::NEG_Z)
        .normalize_or(Vec3::NEG_Z);
    (position - eye).dot(forward).max(MIN_DEPTH)
}

/// One glyph of laid-out text: its rectangle in raster pixels (x right, y down from the block's
/// top left) and its atlas UVs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphQuad {
    /// Left, top, width, height in pixels.
    pub rect: [f32; 4],
    /// u0, v0, u1, v1 on its page.
    pub uv: [f32; 4],
    /// The atlas page.
    pub page: u32,
}

/// An atlas page as a texture: white, with the glyphs' coverage as alpha.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphPage {
    /// The atlas page index.
    pub page: u32,
    /// Bumped whenever its pixels change.
    pub generation: u64,
    /// The pixels (linear RGBA8).
    pub texture: Arc<TextureData>,
}

/// Laid-out text: glyphs and the pages they read, in raster pixels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextGlyphs {
    /// The glyphs, in reading order.
    pub glyphs: Vec<GlyphQuad>,
    /// The pages the glyphs read.
    pub pages: Vec<GlyphPage>,
    /// The block's width in pixels.
    pub width: f32,
    /// The block's height in pixels.
    pub height: f32,
}

/// Shapes and rasterizes 3D text (the UI's fonts and glyph atlas, `concordia-ui`).
pub trait TextLayout: Send + Sync {
    /// `text` at `resolution` pixels per em, lines aligned by `align`; with an `outline` above
    /// zero, each glyph's mask dilated by that many pixels (M21 21.40), the block's size and
    /// the glyphs' pens unchanged.
    fn layout(
        &self,
        text: &str,
        resolution: f32,
        align: HorizontalAlign,
        outline: f32,
    ) -> Result<TextGlyphs, String>;
}

/// What an entity shows as a sprite: a billboard or 3D text.
#[derive(Debug, Clone, PartialEq)]
pub enum SpriteKind {
    /// A [`Billboard`].
    Billboard(Billboard),
    /// A [`TextRender`].
    Text(TextRender),
}

/// One entity's billboard or text, placed at its world matrix (before facing a camera).
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteItem {
    /// The entity.
    pub entity: EntityId,
    /// Its world matrix.
    pub world: Mat4,
    /// The component.
    pub kind: SpriteKind,
}

impl SpriteItem {
    /// `entity`'s billboard and text at `world` (each, if it has one).
    pub fn of(w: &concordia_terra::World, entity: EntityId, world: Mat4) -> Vec<SpriteItem> {
        let billboard = w
            .get::<Billboard>(entity)
            .cloned()
            .map(SpriteKind::Billboard);
        let text = w.get::<TextRender>(entity).cloned().map(SpriteKind::Text);
        billboard
            .into_iter()
            .chain(text)
            .map(|kind| SpriteItem {
                entity,
                world,
                kind,
            })
            .collect()
    }

    /// The meshes, materials and textures it draws with that come from an asset source.
    pub fn sourced_refs(&self) -> Vec<(concordia_assets::AssetKind, AssetRef)> {
        use concordia_assets::AssetKind;
        let SpriteKind::Billboard(b) = &self.kind else {
            return Vec::new();
        };
        let material = b.material.iter().map(|m| (AssetKind::Material, m.clone()));
        let texture = b.texture.iter().map(|t| (AssetKind::Texture, t.clone()));
        std::iter::once((AssetKind::Mesh, quad_mesh()))
            .chain(material)
            .chain(texture)
            .collect()
    }
}

/// A billboard or text draw: a mesh, a material and a world matrix facing the camera.
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteDraw {
    /// The entity.
    pub entity: EntityId,
    /// World matrix (already facing the camera).
    pub world: Mat4,
    /// The mesh (the unit quad, or a text's glyph mesh).
    pub mesh: AssetRef,
    /// The derived material.
    pub material: AssetRef,
    /// Rendered into shadow maps.
    pub cast_shadows: bool,
}

/// One view's sprite draws and the assets they generate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sprites {
    /// The draws, in the order added.
    pub draws: Vec<SpriteDraw>,
    /// Their materials, glyph meshes and pages.
    pub generated: GeneratedAssets,
}

impl Sprites {
    /// Adds `item` facing `view` (text through `layout`); an invalid component, or text without
    /// a layout, adds nothing and says why.
    pub fn add(
        &mut self,
        item: &SpriteItem,
        view: &SpriteView,
        layout: Option<&dyn TextLayout>,
    ) -> Result<(), String> {
        match &item.kind {
            SpriteKind::Billboard(b) => {
                b.validate()?;
                self.billboard(item.entity, &item.world, b, view);
                Ok(())
            }
            SpriteKind::Text(t) => {
                t.validate()?;
                let layout = layout.ok_or("no text layout: 3D text needs the UI's fonts")?;
                self.text(item.entity, &item.world, t, view, layout)
            }
        }
    }

    /// Adds `billboard` on `entity` at `world`, facing `view`.
    pub fn billboard(
        &mut self,
        entity: EntityId,
        world: &Mat4,
        billboard: &Billboard,
        view: &SpriteView,
    ) {
        let placement = Placement {
            facing: billboard.facing,
            fixed_size: billboard.fixed_size,
            pivot: billboard.pivot,
            offset: billboard.offset,
        };
        let material = self.generated.material(SpriteMaterial {
            base: billboard.material.clone(),
            look: SpriteLook {
                texture: billboard.texture.clone(),
                uv: region_uv(billboard.region, billboard.filter),
                tint: billboard.tint,
                alpha_mode: billboard.alpha_mode,
                unlit: !billboard.shaded,
                double_sided: billboard.double_sided,
                depth_test: billboard.depth_test,
            },
        });
        self.draws.push(SpriteDraw {
            entity,
            world: sprite_matrix(world, billboard.size, &placement, view),
            mesh: quad_mesh(),
            material,
            cast_shadows: billboard.cast_shadows,
        });
    }

    /// Adds `text` on `entity` at `world`, facing `view`: one draw per atlas page it reads.
    pub fn text(
        &mut self,
        entity: EntityId,
        world: &Mat4,
        text: &TextRender,
        view: &SpriteView,
        layout: &dyn TextLayout,
    ) -> Result<(), String> {
        if text.text.is_empty() {
            return Ok(());
        }
        let placement = Placement {
            facing: text.facing,
            fixed_size: text.fixed_size,
            pivot: [0.5, 0.5],
            offset: text.offset,
        };
        let matrix = sprite_matrix(world, [1.0, 1.0], &placement, view);
        if let Some(outline) = text.outline.filter(|o| o.width > 0.0) {
            let glyphs = layout.layout(&text.text, text.resolution, text.align, outline.width)?;
            let layer = TextLayer {
                color: outline.color,
                depth: -text.size * OUTLINE_DEPTH,
            };
            self.text_layer(entity, &matrix, text, &glyphs, &layer);
        }
        let glyphs = layout.layout(&text.text, text.resolution, text.align, 0.0)?;
        let layer = TextLayer {
            color: text.color,
            depth: 0.0,
        };
        self.text_layer(entity, &matrix, text, &glyphs, &layer);
        Ok(())
    }

    /// One layer of `text` (its outline or its fill): a draw per atlas page `glyphs` read.
    fn text_layer(
        &mut self,
        entity: EntityId,
        matrix: &Mat4,
        text: &TextRender,
        glyphs: &TextGlyphs,
        layer: &TextLayer,
    ) {
        for page in &glyphs.pages {
            let Some(mesh) = glyph_mesh(glyphs, page.page, text, layer.depth) else {
                continue;
            };
            let texture = generated_ref("page", &format!("{}/{}", page.page, page.generation));
            self.generated
                .texture(texture.clone(), page.texture.clone());
            let mesh_ref = generated_ref("text", &content_key(&mesh));
            self.generated.mesh(mesh_ref.clone(), Arc::new(mesh));
            let material = self
                .generated
                .material(text_material(text, texture, layer.color));
            self.draws.push(SpriteDraw {
                entity,
                world: *matrix,
                mesh: mesh_ref,
                material,
                cast_shadows: text.cast_shadows,
            });
        }
    }
}

/// The unit quad's reference.
pub fn quad_mesh() -> AssetRef {
    QUAD_MESH
        .parse()
        .unwrap_or_else(|_| unreachable!("a valid built-in reference"))
}

/// A region (u, v, width, height) as a UV transform of the quad's 0..1 UVs, read with `filter`
/// (none: the whole image, filtered by default).
fn region_uv(region: Option<[f32; 4]>, filter: TextureFilter) -> Option<TextureUv> {
    if region.is_none() && filter.is_default() {
        return None;
    }
    let [u, v, w, h] = region.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    Some(TextureUv {
        offset: [u, v],
        scale: [w, h],
        filter,
        ..TextureUv::default()
    })
}

/// How far behind the text its outline lies, as a fraction of the em height (so the fill wins
/// the depth test and sorts after it).
const OUTLINE_DEPTH: f32 = 0.002;

/// One layer of 3D text: its colour and its depth along the text's normal (local z).
struct TextLayer {
    color: [f32; 4],
    depth: f32,
}

/// The sprite material a text's page draws with, tinted `tint`.
fn text_material(text: &TextRender, page: AssetRef, tint: [f32; 4]) -> SpriteMaterial {
    SpriteMaterial {
        base: None,
        look: SpriteLook {
            texture: Some(page),
            uv: None,
            tint,
            alpha_mode: text.alpha_mode,
            unlit: !text.shaded,
            double_sided: text.double_sided,
            depth_test: text.depth_test,
        },
    }
}

/// The glyphs of `page` as quads in world units on XY at local z `depth`, facing +Z, the block
/// centred vertically and anchored across by the alignment; `None` when no glyph reads the page.
fn glyph_mesh(glyphs: &TextGlyphs, page: u32, text: &TextRender, depth: f32) -> Option<MeshData> {
    let k = text.size / text.resolution;
    let anchor_x = match text.align {
        HorizontalAlign::Left => 0.0,
        HorizontalAlign::Center => glyphs.width / 2.0,
        HorizontalAlign::Right => glyphs.width,
    };
    let anchor_y = glyphs.height / 2.0;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for g in glyphs.glyphs.iter().filter(|g| g.page == page) {
        let [x, y, w, h] = g.rect;
        let [u0, v0, u1, v1] = g.uv;
        let (left, right) = ((x - anchor_x) * k, (x + w - anchor_x) * k);
        let (top, bottom) = ((anchor_y - y) * k, (anchor_y - y - h) * k);
        let base = vertices.len() as u32;
        for (px, py, u, v) in [
            (left, top, u0, v0),
            (right, top, u1, v0),
            (right, bottom, u1, v1),
            (left, bottom, u0, v1),
        ] {
            vertices.push((
                [px, py, depth],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0, 1.0],
                [u, v],
            ));
        }
        indices.extend([base, base + 3, base + 2, base, base + 2, base + 1]);
    }
    (!vertices.is_empty()).then(|| shapes::mesh(vertices, indices))
}
