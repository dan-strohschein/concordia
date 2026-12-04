//! Landscapes → `IxTerrain`: the raw 16-bit heightmap and 8-bit weightmaps (Unreal's own export
//! formats), the actor's scale baked into the terrain's sizes (colliders don't scale with their
//! entity), and each paint layer's albedo traced from the landscape material's layer blend.

use concordia_interchange::{
    Axis, IxComponent, IxId, IxNode, IxTerrain, IxTerrainGrid, IxTerrainLayer, ReportCategory,
    Severity,
};
use glam::DVec3;
use serde::Deserialize;
use serde_json::Value;

use crate::level::Cx;
use crate::material::{self, MaterialCx, Traced, Tracer};
use crate::report::At;

/// The landscape record the exporter adds to a landscape actor.
#[derive(Debug, Deserialize)]
struct Record {
    height_format: String,
    height_per_unit: f64,
    height_zero: f64,
    layers: Vec<LayerRecord>,
    #[serde(default)]
    material: Option<String>,
    quads: [u32; 2],
    resolution: [u32; 2],
}

#[derive(Debug, Deserialize)]
struct LayerRecord {
    format: String,
    name: String,
}

const C: ReportCategory = ReportCategory::Terrain;

/// Adds the terrain of a landscape actor (`actor` is its record) and bakes its scale.
pub(crate) fn map_landscape(
    actor: &Value,
    node: &mut IxNode,
    scale: DVec3,
    at: &At,
    cx: &mut Cx<'_>,
) {
    let Some(raw) = actor.get("landscape") else {
        return;
    };
    let at = at.with("landscape");
    let record: Record = match serde_json::from_value(raw.clone()) {
        Ok(r) => r,
        Err(e) => {
            cx.report.add(
                Severity::Dropped,
                C,
                &at,
                "landscape",
                format!("the landscape record can't be read: {e}"),
            );
            return;
        }
    };
    if record.height_format != "r16le" || record.layers.iter().any(|l| l.format != "r8") {
        cx.report.add(
            Severity::Dropped,
            C,
            &at,
            "landscape",
            "only r16le heightmaps and r8 weightmaps are read",
        );
        return;
    }
    let expected = [record.quads[0] + 1, record.quads[1] + 1];
    if record.resolution != expected || record.height_per_unit <= 0.0 {
        cx.report.add(
            Severity::Dropped,
            C,
            &at,
            "landscape",
            format!(
                "resolution {:?} doesn't fit {:?} quads (or heights per unit ≤ 0)",
                record.resolution, record.quads
            ),
        );
        return;
    }
    let s = DVec3::from(node.transform.scale);
    if s.min_element() <= 0.0 {
        cx.report.add(
            Severity::Approximated,
            C,
            &at,
            "landscape_scale",
            format!("the landscape's scale {s} is mirrored; its size is used"),
        );
    }
    let s = s.abs();
    let _ = scale;
    let id = node.id.as_str().to_owned();
    let albedo = layer_albedo(record.material.as_deref(), &at, cx);
    let layers = record
        .layers
        .iter()
        .map(|l| IxTerrainLayer {
            albedo: albedo
                .iter()
                .find(|(n, _)| *n == l.name)
                .and_then(|(_, a)| a.clone()),
            normal: None,
            weightmap: Some(IxId::new(format!("{id}:weightmap:{}", l.name))),
            tile_size: [s.x, s.y],
        })
        .collect();
    node.transform.scale = [1.0; 3];
    node.components.push(IxComponent::Terrain(IxTerrain {
        heightmap: IxId::new(format!("{id}:heightmap")),
        size: [
            f64::from(record.quads[0]) * s.x,
            f64::from(record.quads[1]) * s.y,
        ],
        height_scale: (65535.0 - record.height_zero) / record.height_per_unit * s.z,
        layers,
        holes: None,
        grid: Some(IxTerrainGrid {
            columns: record.resolution[0],
            rows: record.resolution[1],
        }),
        height_base: -record.height_zero / record.height_per_unit * s.z,
        axes: Some([Axis::PosX, Axis::PosY]),
    }));
}

/// Each layer's albedo, traced from the material's `LandscapeLayerBlend` on `BaseColor`.
fn layer_albedo(
    material: Option<&str>,
    at: &At,
    cx: &mut Cx<'_>,
) -> Vec<(String, Option<concordia_interchange::IxTextureRef>)> {
    let Some(path) = material else {
        return Vec::new();
    };
    if crate::engine_ref::engine_path(path).is_some() {
        crate::engine_ref::report(&mut cx.report, at, path, "untextured layers");
        return Vec::new();
    }
    let resolved = match material::resolve(cx.bundle, path) {
        Ok(r) => r,
        Err(why) => {
            cx.report.add(
                Severity::Approximated,
                C,
                at,
                "landscape_material",
                format!("{why}; the layers are untextured"),
            );
            return Vec::new();
        }
    };
    let tracer = Tracer::new(resolved.graph, &resolved.params);
    let blend = resolved
        .graph
        .root
        .get("BaseColor")
        .and_then(|l| tracer.expression(&l.expression))
        .filter(|e| e.class == "MaterialExpressionLandscapeLayerBlend");
    let others: Vec<&str> = resolved
        .graph
        .root
        .keys()
        .filter(|k| *k != "BaseColor")
        .map(String::as_str)
        .collect();
    if !others.is_empty() {
        cx.report.add(
            Severity::Approximated,
            C,
            at,
            "landscape_material",
            format!(
                "{path}: only the layer blend's base colours are used; {} are not",
                others.join(", ")
            ),
        );
    }
    let Some(blend) = blend else {
        cx.report.add(
            Severity::Approximated,
            C,
            at,
            "landscape_material",
            format!("{path}'s base colour is not a LandscapeLayerBlend; the layers are untextured"),
        );
        return Vec::new();
    };
    let mut mcx = MaterialCx {
        bundle: cx.bundle,
        report: &mut cx.report,
        textures: &mut cx.textures,
        at: at.with("material"),
    };
    blend
        .inputs
        .iter()
        .filter_map(|(input, link)| {
            let name = input.strip_prefix("Layer ")?.to_owned();
            let slot = match tracer.trace(link) {
                Ok(Traced::Tex(t)) => mcx.slot(&t, false),
                Ok(Traced::Const(_)) | Err(_) => {
                    mcx.report.add(
                        Severity::Approximated,
                        C,
                        &mcx.at,
                        "layer_albedo",
                        format!("layer {name}'s colour is not a texture; it is untextured"),
                    );
                    None
                }
            };
            Some((name, slot))
        })
        .collect()
}
