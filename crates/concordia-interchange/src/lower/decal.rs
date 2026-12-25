//! Decals (since 1.24, M21 21.18): an `IxDecal` lowers to the engine's `Decal`; the materials
//! decals name lower in the Decal domain (one slab, no graph).

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{AssetRef, Material, MaterialDomain};
use concordia_render_types::{Decal, DecalDistanceFade, MAX_DECAL_SIZE};

use super::ctx::{Ctx, entry, source};
use super::entity::{Lowered, named};
use super::material::BASE_SLAB;
use crate::model::{IxComponent, IxDecal, IxDocument, IxNode};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The interchange ids of the materials some decal projects.
pub(crate) fn decal_materials(doc: &IxDocument) -> BTreeSet<String> {
    let scenes = doc.scenes.iter().flat_map(|s| &s.nodes);
    let prefabs = doc
        .prefabs
        .iter()
        .flat_map(|p| p.nodes.iter().chain(&p.added_nodes));
    let mut out = BTreeSet::new();
    for node in scenes.chain(prefabs) {
        collect(node, &mut out);
    }
    out
}

fn collect(node: &IxNode, out: &mut BTreeSet<String>) {
    for c in &node.components {
        if let IxComponent::Decal(IxDecal {
            material: Some(m), ..
        }) = c
        {
            out.insert(m.as_str().to_owned());
        }
    }
    for added in node.prefab_instance.iter().flat_map(|i| &i.added_nodes) {
        collect(added, out);
    }
}

/// Makes `material` a decal material: its base slab alone, without a shader graph or Slang,
/// reporting what that leaves out.
pub(crate) fn as_decal(id: &str, material: &mut Material, ctx: &mut Ctx<'_>) {
    let mut dropped = Vec::new();
    if material.shader.take().is_some() {
        dropped.push("its shader graph");
    }
    if material.slang.take().is_some() {
        dropped.push("its Slang code");
    }
    if base_slab_only(material) {
        dropped.push("its layers past the base slab");
    }
    material.domain = MaterialDomain::Decal;
    if !dropped.is_empty() {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Material,
            source("", id, ""),
            "decal_material",
            format!(
                "a decal projects this material, and decal materials are one plain slab: {} \
                 left out",
                dropped.join(" and ")
            ),
        ));
    }
}

/// Keeps `material`'s base slab alone when it has more nodes; returns whether it dropped any.
pub(crate) fn base_slab_only(material: &mut Material) -> bool {
    let trimmed = material.nodes.len() > 1 && material.nodes.contains_key(BASE_SLAB);
    if trimmed {
        material.nodes.retain(|k, _| k == BASE_SLAB);
        material.root = BASE_SLAB.to_owned();
    }
    trimmed
}

/// `d` as the engine's `Decal`.
pub(crate) fn decal(
    d: &IxDecal,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut out = Decal::default();
    if let Some(m) = &d.material {
        match materials.get(m.as_str()) {
            Some(r) => out.material = r.clone(),
            None => {
                ctx.report(
                    entry(
                        Severity::Approximated,
                        ReportCategory::Material,
                        at.clone(),
                        "material",
                        format!("decal material {m} is not in the document"),
                    )
                    .with_fallback("builtin:material/decal"),
                );
            }
        }
    }
    let size_max = f64::from(MAX_DECAL_SIZE);
    out.size = std::array::from_fn(|i| {
        let field = format!("size[{i}]");
        ctx.clamp(
            ReportCategory::Component,
            at,
            &field,
            d.size[i],
            (1e-4, size_max),
        )
    });
    let mut unit = |field: &str, v: f32| {
        ctx.clamp(
            ReportCategory::Component,
            at,
            field,
            f64::from(v),
            (0.0, 1.0),
        )
    };
    out.albedo_mix = unit("albedo_mix", d.albedo_mix);
    out.normal_fade = unit("normal_fade", d.normal_fade).min(0.999);
    out.upper_fade = unit("upper_fade", d.upper_fade);
    out.lower_fade = unit("lower_fade", d.lower_fade);
    out.modulate = std::array::from_fn(|i| {
        let field = format!("modulate[{i}]");
        let max = if i == 3 { 1.0 } else { 1e4 };
        ctx.clamp(
            ReportCategory::Component,
            at,
            &field,
            f64::from(d.modulate[i]),
            (0.0, max),
        )
    });
    out.emission_energy = ctx.clamp(
        ReportCategory::Component,
        at,
        "emission_energy",
        f64::from(d.emission_energy),
        (0.0, 1e6),
    );
    out.sort_order = d.sort_order;
    out.filtered_edges = d.filtered_edges;
    out.distance_fade = d.distance_fade.map(|[begin, length]| DecalDistanceFade {
        begin: ctx.clamp(
            ReportCategory::Component,
            at,
            "distance_fade.begin",
            begin,
            (0.0, 1e7),
        ),
        length: ctx.clamp(
            ReportCategory::Component,
            at,
            "distance_fade.length",
            length,
            (1e-3, 1e7),
        ),
    });
    if let Some(mask) = d.cull_mask {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Component,
            at.clone(),
            "cull_mask",
            format!("decals project onto every layer; the cull mask {mask:#x} is ignored"),
        ));
    }
    Lowered::Mapped(vec![named(out)])
}
