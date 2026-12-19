//! Meshes held in the scene or a `.tres` rather than a model file: `ArrayMesh` surfaces and the
//! `PrimitiveMesh` classes, as interchange meshes (lowering writes them as generated GLBs). Each
//! gives its surfaces' materials so the node can fill what it doesn't override.

use std::collections::BTreeSet;

use concordia_assets::{PlaneFacing, Primitive};
use concordia_interchange::{IxId, IxMesh, IxMeshGeometry, IxMeshRef, ReportCategory, Severity};

use crate::map::array_mesh::{SurfaceNote, decode_surfaces};
use crate::map::view::MappedNode;
use crate::map::world::res::Res;
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Asset;

/// The Godot classes mapped as primitives.
pub(crate) const PRIMITIVES: [&str; 8] = [
    "BoxMesh",
    "CapsuleMesh",
    "CylinderMesh",
    "PlaneMesh",
    "QuadMesh",
    "PrismMesh",
    "SphereMesh",
    "TorusMesh",
];

/// A mesh in the document and its surfaces' own materials (none: Godot's default material).
pub(crate) struct DataMesh {
    /// What the node draws.
    pub mesh: IxMeshRef,
    /// Each drawn surface's material.
    pub materials: Vec<Option<IxId>>,
    /// Whether a surface has bone weights (M21 21.5).
    pub weighted: bool,
}

/// The mesh `res` holds, if it is an `ArrayMesh` or a primitive; problems are noted on `out`.
pub(crate) fn data_mesh(res: &Res<'_>, out: &mut MappedNode) -> Option<DataMesh> {
    let (geometry, materials) = match res.type_name {
        "ArrayMesh" => array_mesh(res, out)?,
        t if PRIMITIVES.contains(&t) => {
            let shape = primitive(res, out)?;
            let flip_faces = res.boolean("flip_faces", false);
            let material = res.get("material").and_then(|m| material_id(res, m));
            (
                IxMeshGeometry::Primitive { shape, flip_faces },
                vec![material],
            )
        }
        _ => return None,
    };
    let id = res.id();
    let weighted =
        matches!(&geometry, IxMeshGeometry::Surfaces(s) if s.iter().any(|s| !s.joints.is_empty()));
    out.meshes.push(IxMesh {
        id: id.clone(),
        name: name(res),
        geometry,
    });
    Some(DataMesh {
        mesh: IxMeshRef {
            asset: id,
            sub_path: String::new(),
        },
        materials,
        weighted,
    })
}

/// The material an `ArrayMesh`'s first surface names (Godot draws particles with surface 0).
pub(crate) fn first_surface_material<'a>(res: &Res<'a>) -> Option<Res<'a>> {
    if res.type_name != "ArrayMesh" {
        return None;
    }
    let first = decode_surfaces(res.get("_surfaces")?)
        .into_iter()
        .next()?
        .ok()?;
    res.follow_value(first.material?)
}

/// The id of the material `value` (written in `res`'s file) names.
fn material_id(res: &Res<'_>, value: &GodotVariant) -> Option<IxId> {
    res.follow_value(value).map(|m| m.id())
}

/// `resource_name`, else the sub-resource id or file name.
fn name(res: &Res<'_>) -> String {
    match res.get("resource_name").and_then(GodotVariant::as_str) {
        Some(n) if !n.is_empty() => n.to_owned(),
        _ => {
            let id = res.id();
            let tail = id.as_str().rsplit([':', '/']).next().unwrap_or("mesh");
            tail.trim_end_matches(".tres")
                .trim_end_matches(".res")
                .to_owned()
        }
    }
}

/// An `ArrayMesh`'s surfaces; a surface that can't be read is a `Dropped` entry.
fn array_mesh(res: &Res<'_>, out: &mut MappedNode) -> Option<(IxMeshGeometry, Vec<Option<IxId>>)> {
    let Some(value) = res.get("_surfaces") else {
        out.reject(C, "mesh", format!("{} has no surfaces", res.id()));
        return None;
    };
    let mut surfaces = Vec::new();
    let mut materials = Vec::new();
    for (k, decoded) in decode_surfaces(value).into_iter().enumerate() {
        match decoded {
            Ok(d) => {
                d.notes.iter().for_each(|n| surface_note(out, k, n));
                materials.push(d.material.and_then(|m| material_id(res, m)));
                surfaces.push(d.surface);
            }
            Err(why) => out.note(
                Severity::Dropped,
                C,
                "mesh",
                "mesh/surface",
                format!("surface {k} of {} can't be read: {why}", res.id()),
            ),
        }
    }
    report_unread(
        res,
        &["_surfaces", "resource_name", "blend_shape_mode"],
        out,
    );
    if surfaces.is_empty() {
        out.reject(C, "mesh", format!("{} has no surface to draw", res.id()));
        return None;
    }
    Some((IxMeshGeometry::Surfaces(surfaces), materials))
}

fn surface_note(out: &mut MappedNode, k: usize, n: &SurfaceNote) {
    let severity = match n.dropped {
        true => Severity::Dropped,
        false => Severity::Approximated,
    };
    let feature = format!("mesh/{}", n.feature);
    out.note(
        severity,
        C,
        "mesh",
        &feature,
        format!("surface {k}: {}", n.message),
    );
}

/// What the mesh resource holds that nothing reads, each a report entry (kept in provenance).
fn report_unread(res: &Res<'_>, read: &[&str], out: &mut MappedNode) {
    let read: BTreeSet<&str> = read.iter().copied().collect();
    let judge = |key: &str| match key {
        "custom_aabb" => (
            Severity::Info,
            "the bounds are computed from the vertices".to_owned(),
        ),
        "shadow_mesh" => (
            Severity::Info,
            "shadow_mesh is a cheaper stand-in Godot draws into shadow maps; the engine casts \
             shadows with the mesh itself"
                .to_owned(),
        ),
        "add_uv2" | "uv2_padding" => (
            Severity::Dropped,
            "no second UV set is generated; set `uv1: generate` on the mesh to make one".to_owned(),
        ),
        _ => (Severity::Dropped, format!("{key} is not imported")),
    };
    res.keep_unread(&read, "mesh", C, &judge, out);
}

/// Godot's parameters for a primitive, clamped as its setters clamp them.
fn primitive(res: &Res<'_>, out: &mut MappedNode) -> Option<Primitive> {
    let mut p = Params { res, out };
    let shape = match res.type_name {
        "BoxMesh" => Primitive::Box {
            size: p.vec3("size", [1.0; 3]),
            subdivide: p.cuts(["subdivide_width", "subdivide_height", "subdivide_depth"]),
        },
        "SphereMesh" => Primitive::Sphere {
            radius: p.float("radius", 0.5),
            height: p.float("height", 1.0),
            radial_segments: p.count("radial_segments", 64, 3),
            rings: p.count("rings", 32, 1),
            hemisphere: res.boolean("is_hemisphere", false),
        },
        "CapsuleMesh" => p.capsule(),
        "CylinderMesh" => Primitive::Cylinder {
            top_radius: p.float("top_radius", 0.5),
            bottom_radius: p.float("bottom_radius", 0.5),
            height: p.float("height", 2.0),
            radial_segments: p.count("radial_segments", 64, 3),
            rings: p.count("rings", 4, 0),
            cap_top: res.boolean("cap_top", true),
            cap_bottom: res.boolean("cap_bottom", true),
        },
        "PlaneMesh" | "QuadMesh" => p.plane(),
        "PrismMesh" => p.prism(),
        _ => Primitive::Torus {
            inner_radius: p.float("inner_radius", 0.5),
            outer_radius: p.float("outer_radius", 1.0),
            rings: p.count("rings", 64, 3),
            ring_segments: p.count("ring_segments", 32, 3),
        },
    };
    report_unread(res, &primitive_keys(res.type_name), p.out);
    match shape.check() {
        Ok(()) => Some(shape),
        Err(why) => {
            p.out
                .reject(C, "mesh", format!("{} {}: {why}", res.type_name, res.id()));
            None
        }
    }
}

/// The properties a primitive class reads.
fn primitive_keys(type_name: &str) -> Vec<&'static str> {
    let own: &[&str] = match type_name {
        "BoxMesh" => &[
            "size",
            "subdivide_width",
            "subdivide_height",
            "subdivide_depth",
        ],
        "SphereMesh" => &[
            "radius",
            "height",
            "radial_segments",
            "rings",
            "is_hemisphere",
        ],
        "CapsuleMesh" => &["radius", "height", "radial_segments", "rings"],
        "CylinderMesh" => &[
            "top_radius",
            "bottom_radius",
            "height",
            "radial_segments",
            "rings",
            "cap_top",
            "cap_bottom",
        ],
        "PlaneMesh" | "QuadMesh" => &[
            "size",
            "subdivide_width",
            "subdivide_depth",
            "center_offset",
            "orientation",
        ],
        "PrismMesh" => &[
            "left_to_right",
            "size",
            "subdivide_width",
            "subdivide_height",
            "subdivide_depth",
        ],
        _ => &["inner_radius", "outer_radius", "rings", "ring_segments"],
    };
    let common = ["material", "flip_faces", "resource_name"];
    own.iter().copied().chain(common).collect()
}

/// Reads a primitive's parameters, noting each it clamps.
struct Params<'r, 'a, 'o> {
    res: &'r Res<'a>,
    out: &'o mut MappedNode,
}

impl Params<'_, '_, '_> {
    fn float(&self, key: &str, default: f32) -> f32 {
        self.res.float(key, f64::from(default)) as f32
    }

    fn vec3(&self, key: &str, default: [f32; 3]) -> [f32; 3] {
        match self.res.get(key) {
            Some(GodotVariant::Vector3(v)) => v.map(|c| c as f32),
            _ => default,
        }
    }

    fn vec2(&self, key: &str, default: [f32; 2]) -> [f32; 2] {
        match self.res.get(key) {
            Some(GodotVariant::Vector2(v)) => v.map(|c| c as f32),
            _ => default,
        }
    }

    /// A segment count, raised to `least` (with a note) when below it.
    fn count(&mut self, key: &str, default: i64, least: u32) -> u32 {
        let n = self.res.int(key, default);
        if n >= i64::from(least) {
            return u32::try_from(n).unwrap_or(u32::MAX);
        }
        self.clamped(key, format!("{key} {n} is raised to {least}"));
        least
    }

    fn cuts<const N: usize>(&mut self, keys: [&str; N]) -> [u32; N] {
        keys.map(|k| self.count(k, 0, 0))
    }

    fn clamped(&mut self, key: &str, message: String) {
        let at = format!("mesh/{key}");
        self.out
            .note(Severity::Approximated, C, "mesh", &at, message);
    }

    /// Godot keeps the radius at most half the height.
    fn capsule(&mut self) -> Primitive {
        let height = self.float("height", 2.0);
        let mut radius = self.float("radius", 0.5);
        if radius > 0.5 * height {
            self.clamped(
                "radius",
                format!(
                    "radius {radius} is cut to half the height, {}",
                    0.5 * height
                ),
            );
            radius = 0.5 * height;
        }
        Primitive::Capsule {
            radius,
            height,
            radial_segments: self.count("radial_segments", 64, 3),
            rings: self.count("rings", 8, 0),
        }
    }

    /// `QuadMesh` is a `PlaneMesh` facing +Z, 1 m square by default.
    fn plane(&mut self) -> Primitive {
        let quad = self.res.type_name == "QuadMesh";
        let size = self.vec2("size", if quad { [1.0; 2] } else { [2.0; 2] });
        let facing = match self.res.int("orientation", if quad { 2 } else { 1 }) {
            0 => PlaneFacing::X,
            2 => PlaneFacing::Z,
            1 => PlaneFacing::Y,
            other => {
                self.clamped(
                    "orientation",
                    format!("orientation {other} is read as Face Y"),
                );
                PlaneFacing::Y
            }
        };
        Primitive::Plane {
            size,
            subdivide: self.cuts(["subdivide_width", "subdivide_depth"]),
            center_offset: self.vec3("center_offset", [0.0; 3]),
            facing,
        }
    }

    /// A prism's subdivisions only add vertices on its flat faces; they are left out.
    fn prism(&mut self) -> Primitive {
        let cuts = self.cuts(["subdivide_width", "subdivide_height", "subdivide_depth"]);
        if cuts != [0; 3] {
            self.clamped(
                "subdivide",
                "a prism's subdivisions are left out (flat faces)".into(),
            );
        }
        Primitive::Prism {
            left_to_right: self.float("left_to_right", 0.5),
            size: self.vec3("size", [1.0; 3]),
        }
    }
}
