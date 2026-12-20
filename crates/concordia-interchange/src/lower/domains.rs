//! Sky and fog materials (since 1.26, M21 21.17): the material a sky names lowers in the Sky
//! domain, the one a fog volume names in the Fog domain (one root slab each; their graphs and
//! Slang kept), and an `IxFogVolume` lowers to the engine's `FogVolume`.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, Material, MaterialDomain};
use concordia_render_types::{FogShape, FogVolume, MAX_FOG_VOLUME_SIZE};

use super::ctx::{Ctx, entry, source};
use super::entity::{Lowered, named};
use crate::model::{IxComponent, IxDocument, IxFogShape, IxFogVolume, IxNode, IxSky};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The interchange ids of the materials a sky or a fog volume names, with their domain.
pub(crate) fn domain_materials(doc: &IxDocument) -> BTreeMap<String, MaterialDomain> {
    let scenes = doc.scenes.iter().flat_map(|s| &s.nodes);
    let prefabs = doc
        .prefabs
        .iter()
        .flat_map(|p| p.nodes.iter().chain(&p.added_nodes));
    let mut out = BTreeMap::new();
    for node in scenes.chain(prefabs) {
        collect(node, &mut out);
    }
    out
}

fn collect(node: &IxNode, out: &mut BTreeMap<String, MaterialDomain>) {
    for c in &node.components {
        let named = match c {
            IxComponent::Environment(e) => e
                .sky
                .as_ref()
                .and_then(|s| s.material.as_ref())
                .map(|m| (m, MaterialDomain::Sky)),
            IxComponent::FogVolume(v) => v.material.as_ref().map(|m| (m, MaterialDomain::Fog)),
            _ => None,
        };
        if let Some((m, domain)) = named {
            out.insert(m.as_str().to_owned(), domain);
        }
    }
    for added in node.prefab_instance.iter().flat_map(|i| &i.added_nodes) {
        collect(added, out);
    }
}

/// The domain a material no sky or fog volume names must lower in: the first of Fog, Sky and Ui
/// its shader is valid in when it is invalid on a surface (a shader a script loads, M21 21.45);
/// `None` when it is valid on a surface or in none of them.
pub(crate) fn fitting_domain(material: &Material) -> Option<MaterialDomain> {
    if material.shader.is_none() || material.validate().is_ok() {
        return None;
    }
    [MaterialDomain::Fog, MaterialDomain::Sky, MaterialDomain::Ui]
        .into_iter()
        .find(|&domain| {
            let mut m = material.clone();
            super::decal::base_slab_only(&mut m);
            m.domain = domain;
            m.validate().is_ok()
        })
}

/// Makes `material` a `domain` material: its base slab alone (its graph or Slang kept),
/// reporting the layers that leaves out.
pub(crate) fn as_domain(
    id: &str,
    material: &mut Material,
    domain: MaterialDomain,
    ctx: &mut Ctx<'_>,
) {
    material.domain = domain;
    if super::decal::base_slab_only(material) {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Material,
            source("", id, ""),
            "domain_material",
            format!(
                "this material lowers in the {domain:?} domain, whose materials are one slab: its \
                 layers past the base slab are left out"
            ),
        ));
    }
}

/// The lowered material sky `s` names, if any (reported when it is not in the document).
pub(crate) fn sky_material(
    s: &IxSky,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<AssetRef> {
    let m = s.material.as_ref()?;
    let found = materials.get(m.as_str()).cloned();
    if found.is_none() {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Material,
            at.clone(),
            "sky_material",
            format!(
                "sky material {m} is not in the document; the sky keeps its panorama or colour"
            ),
        ));
    }
    found
}

/// `v` as the engine's `FogVolume`.
pub(crate) fn fog_volume(
    v: &IxFogVolume,
    materials: &BTreeMap<String, AssetRef>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let mut out = FogVolume::default();
    if let Some(m) = &v.material {
        match materials.get(m.as_str()) {
            Some(r) => out.material = r.clone(),
            None => {
                ctx.report(
                    entry(
                        Severity::Approximated,
                        ReportCategory::Material,
                        at.clone(),
                        "material",
                        format!("fog volume material {m} is not in the document"),
                    )
                    .with_fallback("builtin:material/fog"),
                );
            }
        }
    }
    out.shape = match v.shape {
        IxFogShape::Box => FogShape::Box,
        IxFogShape::Ellipsoid => FogShape::Ellipsoid,
    };
    let c = ReportCategory::Component;
    let size_max = f64::from(MAX_FOG_VOLUME_SIZE);
    out.size = std::array::from_fn(|i| {
        ctx.clamp(c, at, &format!("size[{i}]"), v.size[i], (1e-4, size_max))
    });
    out.density = ctx.clamp(c, at, "density", v.density, (-1000.0, 1000.0));
    out.edge_fade = ctx.clamp(c, at, "edge_fade", v.edge_fade, (0.0, 1.0));
    Lowered::Mapped(vec![named(out)])
}
