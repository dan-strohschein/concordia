//! A garment panel (M8 8.11b): a cape or a skirt of quads, skinned to the joints it hangs from on
//! a wearer's skin, for `cloth.create`. No randomness: the seed is unused.

use concordia_assets::MeshData;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use glam::{DMat3, DMat4, DVec3};
use serde::{Deserialize, Serialize};

use crate::error::GenError;
use crate::skin::WearerSkin;

/// The most joints a panel hangs from (a vertex holds four weights).
pub const MAX_PANEL_JOINTS: usize = 4;
/// The most quads along either side of a panel.
pub const MAX_PANEL_SEGMENTS: u32 = 256;

/// A cloth panel hung from a wearer's joints, in the bind mesh's space of their skin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClothPanel {
    /// The wearer's skin (`asset:<id>#skin/<n>`); vertex joints are its joint indices.
    pub skin: String,
    /// The joints it hangs from, by bone name (1–4, distinct); each vertex weighs them by
    /// inverse squared distance.
    pub joints: Vec<String>,
    /// Its shape.
    pub form: PanelForm,
    /// Quads across (around, for a skirt) and down (each 1–256; a skirt needs 3 around).
    pub segments: [u32; 2],
    /// The top edge's centre, from the joints' mean place at bind time, in the wearer's model
    /// space (metres, +Y up, the wearer facing +Z).
    pub offset: [f32; 3],
}

/// A panel's shape, in the wearer's model space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum PanelForm {
    /// A sheet down the wearer's back (−Z), its face away from them.
    Cape {
        /// Across (x).
        width: f32,
        /// Down (y).
        length: f32,
        /// How far behind its top the hem stands (−z; 0 hangs straight).
        flare: f32,
    },
    /// An open cone around the wearer (about +Y), its face outward.
    Skirt {
        /// The waist's radius.
        top: f32,
        /// The hem's radius.
        hem: f32,
        /// Down (y).
        length: f32,
    },
}

/// The panel `request` describes on `skin`: its vertices in the bind mesh's space, each weighted
/// to the named joints by inverse squared distance at bind time.
pub fn cloth_panel(request: &ClothPanel, skin: &WearerSkin) -> Result<MeshData, GenError> {
    let joints = joint_indices(request, skin)?;
    check_offset(request.offset)?;
    let grid = grid(request)?;
    let places: Vec<Vec3> = joints
        .iter()
        .map(|&j| skin.bind_position(j).map(Vec3::from))
        .collect::<Option<_>>()
        .ok_or_else(|| GenError::invalid("skin", "a joint index is out of range"))?;
    let top =
        places.iter().copied().sum::<Vec3>() / places.len() as f32 + Vec3::from(request.offset);
    let surface = surface(&request.form, top, grid);
    let to_model = DMat4::from_cols_array(&skin.mesh.map(f64::from));
    if !to_model.is_finite() || to_model.determinant().abs() < 1e-12 {
        return Err(GenError::invalid(
            "skin",
            "its bind mesh matrix isn't invertible",
        ));
    }
    let mut mesh = into_mesh_space(&surface, to_model, grid);
    let (index, weight): (Vec<_>, Vec<_>) = surface
        .positions
        .iter()
        .map(|p| skin_weights(*p, &places, &joints))
        .unzip();
    mesh.joints = index;
    mesh.weights = weight;
    Ok(mesh)
}

/// Quads across and down, checked against the form.
fn grid(request: &ClothPanel) -> Result<[u32; 2], GenError> {
    let least = match request.form {
        PanelForm::Cape { .. } => 1,
        PanelForm::Skirt { .. } => 3,
    };
    let [across, down] = request.segments;
    if across < least || down < 1 || across.max(down) > MAX_PANEL_SEGMENTS {
        return Err(GenError::invalid(
            "segments",
            format!(
                "{:?}: {least}–{MAX_PANEL_SEGMENTS} across and 1–{MAX_PANEL_SEGMENTS} down",
                request.segments
            ),
        ));
    }
    check_form(&request.form)?;
    Ok(request.segments)
}

/// Sizes positive and finite; a cape's flare finite.
fn check_form(form: &PanelForm) -> Result<(), GenError> {
    let (sizes, flare) = match *form {
        PanelForm::Cape {
            width,
            length,
            flare,
        } => (vec![width, length], flare),
        PanelForm::Skirt { top, hem, length } => (vec![top, hem, length], 0.0),
    };
    if sizes.iter().all(|s| s.is_finite() && *s > 0.0) && flare.is_finite() {
        Ok(())
    } else {
        Err(GenError::invalid(
            "form",
            format!("{form:?}: sizes must be positive and finite, the flare finite"),
        ))
    }
}

fn check_offset(offset: [f32; 3]) -> Result<(), GenError> {
    if offset.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(GenError::invalid(
            "offset",
            format!("{offset:?} must be finite"),
        ))
    }
}

/// The skin indices of the named joints (1–4, distinct, each in the skin).
fn joint_indices(request: &ClothPanel, skin: &WearerSkin) -> Result<Vec<usize>, GenError> {
    let names = &request.joints;
    if names.is_empty() || names.len() > MAX_PANEL_JOINTS {
        return Err(GenError::invalid(
            "joints",
            format!(
                "{} joints; a panel hangs from 1–{MAX_PANEL_JOINTS}",
                names.len()
            ),
        ));
    }
    let mut indices = Vec::with_capacity(names.len());
    for name in names {
        let index = skin.index_of(name).ok_or_else(|| {
            let known: Vec<&str> = skin.joints.iter().map(|j| j.name.as_str()).collect();
            GenError::invalid(
                "joints",
                format!(
                    "no joint {name:?} in {}; it has {}",
                    request.skin,
                    known.join(", ")
                ),
            )
        })?;
        if indices.contains(&index) {
            return Err(GenError::invalid(
                "joints",
                format!("{name:?} is named twice"),
            ));
        }
        indices.push(index);
    }
    Ok(indices)
}

/// A panel's vertices in model space, row by row (top first), `across + 1` to a row.
struct Surface {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    tangents: Vec<Vec3>,
    uvs: Vec<[f32; 2]>,
}

/// The form's vertices with `top` as its top edge's centre.
fn surface(form: &PanelForm, top: Vec3, [across, down]: [u32; 2]) -> Surface {
    let mut s = Surface {
        positions: Vec::new(),
        normals: Vec::new(),
        tangents: Vec::new(),
        uvs: Vec::new(),
    };
    for row in 0..=down {
        let v = row as f32 / down as f32;
        for col in 0..=across {
            let u = col as f32 / across as f32;
            let (p, n, t) = match *form {
                PanelForm::Cape {
                    width,
                    length,
                    flare,
                } => cape_vertex(top, (width, length, flare), u, v),
                PanelForm::Skirt {
                    top: r0,
                    hem,
                    length,
                } => skirt_vertex(top, (r0, hem, length), turn(col % across, across), v),
            };
            s.positions.push(p);
            s.normals.push(n);
            s.tangents.push(t);
            s.uvs.push([u, v]);
        }
    }
    s
}

/// A cape vertex at (u, v): position, normal (away from the wearer), tangent (+x).
fn cape_vertex(
    top: Vec3,
    (width, length, flare): (f32, f32, f32),
    u: f32,
    v: f32,
) -> (Vec3, Vec3, Vec3) {
    let p = top + Vec3::new((u - 0.5) * width, -v * length, -v * flare);
    let n = Vec3::new(0.0, flare, -length).normalize();
    (p, n, Vec3::X)
}

/// A skirt vertex at the angle (cos, sin) and v: position, normal (outward), tangent (around).
fn skirt_vertex(
    top: Vec3,
    (r0, hem, length): (f32, f32, f32),
    (c, s): (f32, f32),
    v: f32,
) -> (Vec3, Vec3, Vec3) {
    let r = r0 + (hem - r0) * v;
    let p = top + Vec3::new(c * r, -v * length, s * r);
    let n = Vec3::new(c * length, hem - r0, s * length).normalize();
    (p, n, Vec3::new(-s, 0.0, c))
}

/// The cosine and sine of `k / n` of a turn, by Taylor series in `f64` (arithmetic only, so
/// every platform makes the same bits).
fn turn(k: u32, n: u32) -> (f32, f32) {
    let x = std::f64::consts::TAU * f64::from(k) / f64::from(n);
    let x = if x > std::f64::consts::PI {
        x - std::f64::consts::TAU
    } else {
        x
    };
    let (mut c, mut s) = (0.0f64, 0.0f64);
    let mut term = 1.0f64;
    for i in 0..40u32 {
        let power = f64::from(i);
        if i % 2 == 0 {
            c += if i % 4 == 0 { term } else { -term };
        } else {
            s += if i % 4 == 1 { term } else { -term };
        }
        term *= x / (power + 1.0);
    }
    (c as f32, s as f32)
}

/// The surface in the bind mesh's space, with its quads wound to face along the normals. The
/// mapping is in `f64` (glam's scalar types), so it never takes a platform's SIMD path.
fn into_mesh_space(s: &Surface, to_model: DMat4, [across, down]: [u32; 2]) -> MeshData {
    let to_mesh = to_model.inverse();
    let normals = DMat3::from_mat4(to_model).transpose();
    let f32s = |v: DVec3| v.as_vec3().to_array();
    let positions: Vec<[f32; 3]> = s
        .positions
        .iter()
        .map(|p| f32s(to_mesh.transform_point3(p.as_dvec3())))
        .collect();
    MeshData {
        aabb: MeshData::compute_aabb(&positions),
        positions,
        normals: s
            .normals
            .iter()
            .map(|n| f32s((normals * n.as_dvec3()).normalize()))
            .collect(),
        tangents: s
            .tangents
            .iter()
            .map(|t| {
                let [x, y, z] = f32s(to_mesh.transform_vector3(t.as_dvec3()).normalize());
                [x, y, z, 1.0]
            })
            .collect(),
        uv0: s.uvs.clone(),
        indices: quads(across, down, to_model.determinant() < 0.0),
        ..MeshData::default()
    }
}

/// Two triangles per quad, counter-clockwise seen from the normals' side (in model space; turned
/// over when the mesh's matrix mirrors).
fn quads(across: u32, down: u32, mirrored: bool) -> Vec<u32> {
    let id = |col: u32, row: u32| row * (across + 1) + col;
    let mut indices = Vec::with_capacity((6 * across * down) as usize);
    for row in 0..down {
        for col in 0..across {
            let (a, b, c, d) = (
                id(col, row),
                id(col + 1, row),
                id(col + 1, row + 1),
                id(col, row + 1),
            );
            match mirrored {
                false => indices.extend([a, b, c, a, c, d]),
                true => indices.extend([a, c, b, a, d, c]),
            }
        }
    }
    indices
}

/// `p`'s weights on the joints at `places` (skin indices `joints`): inverse squared distance,
/// summing to 1, unused slots zero.
fn skin_weights(p: Vec3, places: &[Vec3], joints: &[usize]) -> ([u16; 4], [f32; 4]) {
    debug_assert!(!joints.is_empty() && joints.len() <= MAX_PANEL_JOINTS);
    let raw: Vec<f64> = places
        .iter()
        .map(|q| 1.0 / (f64::from(p.distance_squared(*q)) + 1e-6))
        .collect();
    let total: f64 = raw.iter().sum();
    let (mut index, mut weight) = ([0u16; 4], [0f32; 4]);
    let last = joints.len() - 1;
    let mut given = 0.0f32;
    for (k, (&j, w)) in joints.iter().zip(&raw).enumerate() {
        index[k] = j as u16;
        weight[k] = if k == last {
            1.0 - given
        } else {
            (w / total) as f32
        };
        given += weight[k];
    }
    (index, weight)
}
