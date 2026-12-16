//! Instanced meshes (M21 21.11, since 1.28): an `IxComponent::InstancedMesh` lowers to the
//! engine's `InstancedMesh` (Unreal's Instanced Static Mesh, Godot's `MultiMesh`): one mesh and
//! material, each copy's transform, colour and custom data, and how many are drawn. Its further
//! surfaces draw on `#surface/<k>` children with the same instances (`lower::meshes`).

use concordia_assets::{InstancedMesh, MeshInstance};

use super::ctx::{Ctx, entry};
use super::entity::{Lowered, Refs, drawn_refs, named, not_mapped, transform};
use crate::model::IxComponent;
use crate::report::{ReportCategory, Severity, SourceRef};

/// Lowers an `IxComponent::InstancedMesh` (any other component maps to nothing).
pub(crate) fn lower(
    c: &IxComponent,
    refs: &Refs<'_, '_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Lowered {
    let IxComponent::InstancedMesh {
        mesh,
        materials,
        instances,
        colors,
        custom,
        cast_shadows,
        visible,
    } = c
    else {
        return Lowered::Mapped(Vec::new());
    };
    let (mesh, material) = match drawn_refs(mesh, materials, refs, at, ctx) {
        Ok(pair) => pair,
        Err(unmapped) => return unmapped,
    };
    let colors = per_instance(colors, instances.len(), "colors", at, ctx);
    let custom = per_instance(custom, instances.len(), "custom", at, ctx);
    let mut out = Vec::with_capacity(instances.len());
    for (k, t) in instances.iter().enumerate() {
        let Some(transform) = transform(t) else {
            return not_mapped(entry(
                Severity::Dropped,
                ReportCategory::Component,
                at.clone(),
                "InstancedMesh",
                format!("instance {k} has a NaN or infinite transform; nothing is drawn"),
            ));
        };
        out.push(MeshInstance {
            transform,
            color: colors.map_or([1.0; 4], |c| c[k]),
            custom: custom.map_or([0.0; 4], |c| c[k]),
        });
    }
    let mut lowered = InstancedMesh::new(mesh, material, out);
    lowered.cast_shadows = *cast_shadows;
    lowered.visible = *visible;
    if let Err(e) = lowered.validate() {
        return not_mapped(entry(
            Severity::Dropped,
            ReportCategory::Component,
            at.clone(),
            "InstancedMesh",
            format!("{e}; nothing is drawn"),
        ));
    }
    Lowered::Mapped(vec![named(lowered)])
}

/// `values` when it gives one per instance; empty, or (reported) a wrong count, is `None`.
fn per_instance<'v>(
    values: &'v [[f32; 4]],
    count: usize,
    name: &str,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<&'v [[f32; 4]]> {
    if values.is_empty() {
        return None;
    }
    if values.len() == count {
        return Some(values);
    }
    ctx.report(entry(
        Severity::Approximated,
        ReportCategory::Component,
        at.clone(),
        "InstancedMesh",
        format!(
            "{} {name} for {count} instances; the defaults are drawn instead",
            values.len()
        ),
    ));
    None
}
