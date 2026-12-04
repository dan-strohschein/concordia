//! The bundle's GLBs: the declared glTF axes (`glb_from_unreal`), the half turn that maps them
//! back onto Unreal axes, and triangles for complex-as-simple collision.

use concordia_interchange::{Basis, IxCoordSys, IxTrs};
use glam::{DMat3, DMat4, DQuat, DVec3};

/// How the exporter's glTF coordinates relate to the document's: `glb = scale · axes · unreal`
/// (glTF lengths are metres, ADR-0124).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GlbAxes {
    /// A signed permutation.
    axes: DMat3,
    /// glTF units per document unit.
    scale: f64,
}

impl GlbAxes {
    /// Reads `glb_from_unreal` (rows, the axis map; glTF is in metres, the document in `sys`).
    pub fn from_rows(rows: &[[f64; 3]; 3], sys: &IxCoordSys) -> Result<Self, String> {
        let m = DMat3::from_cols_array_2d(rows).transpose();
        let length = m.x_axis.length();
        let axes = m * (1.0 / length);
        let scale = length * sys.meters_per_unit;
        let orthonormal = (axes.transpose() * axes).abs_diff_eq(DMat3::IDENTITY, 1e-9);
        let uniform = [m.y_axis, m.z_axis]
            .iter()
            .all(|c| (c.length() - length).abs() <= 1e-9 * length);
        match scale.is_finite() && scale > 0.0 && orthonormal && uniform {
            true => Ok(Self { axes, scale }),
            false => Err(format!(
                "glb_from_unreal {rows:?} is not a uniformly scaled rotation or mirror"
            )),
        }
    }

    /// The local transform of a node that draws a GLB in a node of the document (`sys`), so that
    /// after normalization the GLB's vertices land where the Unreal mesh's did.
    pub fn correction(&self, sys: &IxCoordSys) -> Result<IxTrs, String> {
        let engine = Basis::between(sys, &IxCoordSys::ENGINE).map_err(|e| e.to_string())?;
        let rotation = self.axes.transpose() * engine.axes;
        if rotation.determinant() < 0.0 {
            return Err("the GLB axes and the basis change differ by a mirror".into());
        }
        let k = sys.meters_per_unit / self.scale;
        Ok(IxTrs {
            translation: [0.0; 3],
            rotation: DQuat::from_mat3(&rotation).normalize().to_array(),
            scale: [k; 3],
        })
    }

    /// A GLB position in document units and axes.
    fn to_document(&self, p: DVec3) -> [f64; 3] {
        (self.axes.transpose() * p / self.scale).to_array()
    }

    /// Whether converting flips triangle winding.
    fn mirrors(&self) -> bool {
        self.axes.determinant() < 0.0
    }
}

/// Triangles of every mesh in a GLB's default scene, in document units and axes, wound so that
/// interchange's normalization keeps their facing.
pub(crate) fn triangles(
    bytes: &[u8],
    axes: &GlbAxes,
) -> Result<(Vec<[f64; 3]>, Vec<[u32; 3]>), String> {
    let glb = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let blob = glb.blob.as_deref();
    let scene = glb
        .default_scene()
        .or_else(|| glb.scenes().next())
        .ok_or("the GLB has no scene")?;
    let mut out = (Vec::new(), Vec::new());
    for node in scene.nodes() {
        collect(&node, DMat4::IDENTITY, blob, axes, &mut out)?;
    }
    if out.1.is_empty() {
        return Err("the GLB has no triangles".into());
    }
    Ok(out)
}

type Soup = (Vec<[f64; 3]>, Vec<[u32; 3]>);

fn collect(
    node: &gltf::Node<'_>,
    parent: DMat4,
    blob: Option<&[u8]>,
    axes: &GlbAxes,
    out: &mut Soup,
) -> Result<(), String> {
    let local = DMat4::from_cols_array_2d(&node.transform().matrix().map(|c| c.map(f64::from)));
    let world = parent * local;
    if let Some(mesh) = node.mesh() {
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = prim.reader(|b| match b.source() {
                gltf::buffer::Source::Bin => blob,
                gltf::buffer::Source::Uri(_) => None,
            });
            let base = out.0.len() as u32;
            let positions = reader
                .read_positions()
                .ok_or("a primitive has no positions")?;
            let count = positions.len() as u32;
            out.0.extend(positions.map(|p| {
                let v = world.transform_point3(DVec3::from(p.map(f64::from)));
                axes.to_document(v)
            }));
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..count).collect(),
            };
            if indices.iter().any(|&i| i >= count) {
                return Err("an index is out of range".into());
            }
            for t in indices.chunks_exact(3) {
                let mut tri = [base + t[0], base + t[1], base + t[2]];
                if axes.mirrors() {
                    tri.swap(1, 2);
                }
                out.1.push(tri);
            }
        }
    }
    for child in node.children() {
        collect(&child, world, blob, axes, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_axes_need_a_half_turn_about_up() {
        let rows = [[0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
        let axes = GlbAxes::from_rows(&rows, &IxCoordSys::UNREAL).unwrap();
        let c = axes.correction(&IxCoordSys::UNREAL).unwrap();
        let q = DQuat::from_array(c.rotation);
        assert!((q * DVec3::X + DVec3::X).length() < 1e-9);
        assert!((q * DVec3::Z - DVec3::Z).length() < 1e-9);
        assert!(c.scale.iter().all(|s| (s - 1.0).abs() < 1e-12));
        assert!(
            GlbAxes::from_rows(
                &[[1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                &IxCoordSys::UNREAL
            )
            .is_err()
        );
    }
}
