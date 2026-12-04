//! `/Engine` content (never exported, ADR-0124) mapped to engine built-ins; every use is
//! reported.

use concordia_interchange::{IxShape, ReportCategory, Severity};

use crate::report::{At, Report};

/// The prefix the exporter writes before `/Engine` and `/Script` object paths.
pub(crate) const PREFIX: &str = "engine_ref:";

/// The object path of an engine reference.
pub(crate) fn engine_path(reference: &str) -> Option<&str> {
    reference.strip_prefix(PREFIX)
}

/// A built-in mesh for an engine mesh, with the simple collision Unreal gives it (document
/// units: the basic shapes are 100 cm, as the built-ins are 1 m).
pub(crate) fn mesh(path: &str) -> Option<(&'static str, Option<IxShape>)> {
    match path {
        "/Engine/BasicShapes/Cube.Cube" => Some((
            "builtin:mesh/cube",
            Some(IxShape::Box {
                half_extents: [50.0; 3],
            }),
        )),
        "/Engine/BasicShapes/Sphere.Sphere" => Some((
            "builtin:mesh/sphere",
            Some(IxShape::Sphere { radius: 50.0 }),
        )),
        "/Engine/BasicShapes/Plane.Plane" => Some(("builtin:mesh/plane", None)),
        _ => None,
    }
}

/// Reports an engine reference and what replaced it.
pub(crate) fn report(report: &mut Report, at: &At, path: &str, used: &str) {
    report.fallback(
        Severity::Approximated,
        ReportCategory::Asset,
        at,
        "engine_ref",
        format!("{path} is engine content (never exported); {used} is used"),
        used,
    );
}
