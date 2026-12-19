//! How an emitter draws: its sprite or mesh renderer, material, blend and shading.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_sparx::format::{
    Blend, CENTRE, Facing, Flipbook, Lighting, Orient, PARAM_ATTR, RendererDesc, RibbonFacing,
    RibbonUv, SortMode,
};

use super::super::super::ctx::{Ctx, entry};
use super::super::super::entity::{Refs, builtin};
use super::C;
use crate::model::{IxAlphaMode, IxMeshRef, IxParticles, IxPbr, IxTrail};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The sprite material when the particles name none the document lowers.
const DEFAULT_MATERIAL: &str = "builtin:material/default";

/// The emitter's renderer: its mesh when it draws one that lowers, else sprites.
pub(super) fn renderer(
    p: &IxParticles,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> RendererDesc {
    let pbr = p
        .material
        .as_ref()
        .and_then(|m| refs.source_materials.get(m.as_str()))
        .and_then(|m| m.model.as_ref());
    let look = Look::of(p, pbr, at, ctx);
    if let Some(mesh) = &p.mesh
        && let Some(drawn) = mesh_renderer(p, mesh, &look, refs, at, ctx)
    {
        return drawn;
    }
    let material = sprite_material(p, refs.materials, at, ctx);
    match &p.trail {
        Some(trail) => ribbon(p, trail, material, look),
        None => sprite(p, material, look),
    }
}

/// A trail: a ribbon through the particles of each `ribbon_id` (a sourced emitter's are its
/// source particle's), as wide as the sprites would be.
fn ribbon(p: &IxParticles, trail: &IxTrail, material: String, look: Look) -> RendererDesc {
    let facing = match trail.axis {
        Some(axis) if axis.iter().any(|c| *c != 0.0) => RibbonFacing::Axis(axis.map(|c| c as f32)),
        _ => RibbonFacing::Camera,
    };
    RendererDesc::Ribbon {
        material,
        blend: look.blend,
        lighting: look.lighting,
        width_attr: "size".to_owned(),
        color_attr: "color".to_owned(),
        uv: RibbonUv::Stretch,
        facing,
        max_segments: trail.segments.clamp(1, 65536),
        max_gap: 100_000.0,
        sort_order: p.sort_order,
    }
}

fn sprite(p: &IxParticles, material: String, look: Look) -> RendererDesc {
    let nonzero = |v: &[f64; 3]| v.iter().any(|c| *c != 0.0);
    let facing = match (p.facing_custom, p.facing_axis, p.align_velocity) {
        (Some([up, normal]), _, _) if nonzero(&up) && nonzero(&normal) => Facing::Custom {
            up: up.map(|c| c as f32),
            normal: normal.map(|c| c as f32),
        },
        (_, Some(axis), _) if nonzero(&axis) => Facing::Axis(axis.map(|c| c as f32)),
        (_, _, true) => Facing::Velocity,
        _ => Facing::Camera,
    };
    RendererDesc::Sprite {
        material,
        blend: look.blend,
        lighting: look.lighting,
        facing,
        sort: SortMode::None,
        size_attr: "size".to_owned(),
        color_attr: "color".to_owned(),
        flipbook: p.flipbook.as_ref().map(|f| Flipbook {
            columns: f.columns.clamp(1, 256),
            rows: f.rows.clamp(1, 256),
        }),
        soft_fade: (p.soft_fade > 0.0).then(|| p.soft_fade.min(1000.0) as f32),
        cast_shadows: look.cast_shadows,
        pivot: p
            .pivot
            .map_or(CENTRE, |v| v.map(|c| c.clamp(-100.0, 100.0) as f32)),
        sort_order: p.sort_order,
        param_attr: PARAM_ATTR.to_owned(),
    }
}

/// A mesh renderer, if the mesh lowers (else the emitter draws sprites, reported): opaque
/// (`AlphaClip`) when the source draws it opaque, else blended as sprites would be, soft-faded
/// as they would be (M21 21.75).
fn mesh_renderer(
    p: &IxParticles,
    mesh: &IxMeshRef,
    look: &Look,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<RendererDesc> {
    let lowered = builtin(mesh.asset.as_str()).or_else(|| {
        refs.assets
            .plain(ctx, mesh.asset.as_str())
            .map(|id| AssetRef::Asset {
                id,
                sub: (!mesh.sub_path.is_empty()).then(|| mesh.sub_path.clone()),
            })
    });
    let Some(lowered) = lowered else {
        ctx.report(
            entry(
                Severity::Approximated,
                C,
                at.clone(),
                "mesh",
                format!(
                    "particle mesh {} is not in the document; particles draw as sprites",
                    mesh.asset
                ),
            )
            .with_fallback("sprites"),
        );
        return None;
    };
    let blend = match look.opaque {
        true => Blend::AlphaClip,
        false => look.blend,
    };
    let material = p
        .material
        .as_ref()
        .and_then(|m| refs.materials.get(m.as_str()))
        .map(ToString::to_string);
    let pose = p.mesh_pose.as_ref();
    let orient = match (
        pose.is_some_and(|m| m.face_camera),
        p.align_velocity,
        p.angle_deg != [0.0; 2] || p.spin_deg != [0.0; 2],
    ) {
        (true, _, _) => Orient::Camera,
        (false, true, _) => Orient::Velocity,
        (false, false, true) => Orient::Rotation,
        (false, false, false) => Orient::None,
    };
    let unit = |q: [f64; 4]| {
        let n = q.iter().map(|c| c * c).sum::<f64>().sqrt();
        match n > 1e-9 && n.is_finite() {
            true => q.map(|c| (c / n) as f32),
            false => [0.0, 0.0, 0.0, 1.0],
        }
    };
    let axis = |a: [f64; 3]| match a.iter().any(|c| *c != 0.0) {
        true => a.map(|c| c as f32),
        false => [0.0, 1.0, 0.0],
    };
    Some(RendererDesc::Mesh {
        mesh: lowered.to_string(),
        material,
        lighting: look.lighting,
        orient,
        sort: SortMode::None,
        blend,
        soft_fade: (blend != Blend::AlphaClip && p.soft_fade > 0.0)
            .then(|| p.soft_fade.min(1000.0) as f32),
        rotation: pose.map_or([0.0, 0.0, 0.0, 1.0], |m| unit(m.rotation)),
        scale: pose.map_or([1.0; 3], |m| {
            m.scale.map(|c| c.clamp(-1000.0, 1000.0) as f32)
        }),
        spin_axis: pose.map_or([0.0, 1.0, 0.0], |m| axis(m.spin_axis)),
    })
}

/// The lowered material sprites draw with (`asset:<id>`), else the default, reported.
fn sprite_material(
    p: &IxParticles,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> String {
    let found = p.material.as_ref().map(|m| (m, materials.get(m.as_str())));
    if let Some((_, Some(AssetRef::Asset { id, sub: None }))) = found {
        return format!("{}{id}", concordia_sparx::validate::ASSET_PREFIX);
    }
    let why = match found {
        Some((m, Some(_))) => format!("material {m} is a model's own material"),
        Some((m, None)) => format!("material {m} is not in the document"),
        None => "the particles name no material".to_owned(),
    };
    ctx.report(
        entry(
            Severity::Approximated,
            ReportCategory::Material,
            at.clone(),
            "sprite_material",
            format!("{why}; sprites use the default material"),
        )
        .with_fallback(DEFAULT_MATERIAL),
    );
    DEFAULT_MATERIAL.to_owned()
}

/// How sprites blend and shade.
struct Look {
    blend: Blend,
    /// The source draws it opaque (or alpha-clipped).
    opaque: bool,
    lighting: Lighting,
    cast_shadows: bool,
}

impl Look {
    /// The particles' own blend and shading, else their material's (none: premultiplied and
    /// unlit); additive sprites cast no shadow in Sparx, reported.
    fn of(p: &IxParticles, pbr: Option<&IxPbr>, at: &SourceRef, ctx: &mut Ctx<'_>) -> Self {
        let mode = p.blend.as_ref().or(pbr.map(|m| &m.alpha_mode));
        let blend = mode.map_or(Blend::PremultipliedAlpha, |m| sprite_blend(m, at, ctx));
        let opaque = matches!(
            mode,
            None | Some(IxAlphaMode::Opaque | IxAlphaMode::Mask { .. })
        );
        let cast_shadows = p.cast_shadows && blend != Blend::Additive;
        if p.cast_shadows && !cast_shadows {
            ctx.report(entry(
                Severity::Approximated,
                C,
                at.clone(),
                "cast_shadows",
                "additive sprites cast no shadow in Sparx",
            ));
        }
        let unlit = p.unlit.unwrap_or_else(|| pbr.is_none_or(|m| m.unlit));
        let lighting = match unlit {
            true => Lighting::Unlit,
            false => Lighting::Lit,
        };
        Self {
            blend,
            opaque,
            lighting,
            cast_shadows,
        }
    }
}

/// Sparx's sprite blend for an alpha mode (Modulate has none: premultiplied, reported).
fn sprite_blend(mode: &IxAlphaMode, at: &SourceRef, ctx: &mut Ctx<'_>) -> Blend {
    match mode {
        IxAlphaMode::Additive => Blend::Additive,
        IxAlphaMode::Mask { .. } => Blend::AlphaClip,
        IxAlphaMode::Modulate => {
            ctx.report(entry(
                Severity::Approximated,
                C,
                at.clone(),
                "sprite_blend",
                "Sparx sprites don't multiply what is behind; they blend premultiplied",
            ));
            Blend::PremultipliedAlpha
        }
        IxAlphaMode::Opaque | IxAlphaMode::Blend | IxAlphaMode::Premultiplied => {
            Blend::PremultipliedAlpha
        }
    }
}
