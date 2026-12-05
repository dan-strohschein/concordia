//! The unwrapper: charts, parallel LSCM flattening per chart, chart merging, packing, and the re-indexed output mesh.

use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use concordia_core::jobs::JobSystem;

use crate::chart::{GrowLimits, face_geometry, segment};
use crate::flatten::{FlatPiece, PieceLimits, flatten_chart};
use crate::geom::V2;
use crate::input::{
    TUNING, Tuning, UnwrapError, UnwrapInput, UnwrapSettings, validate_input, validate_settings,
};
use crate::lscm::SolverLimits;
use crate::merge::{MergeHistory, MergeLimits, merge_pieces};
use crate::metrics::{MAX_RESOLUTION, MetricSettings, UvMesh, utilisation_of};
use crate::pack::{PackSettings, pack};
use crate::topology::{Topology, build};

/// An unwrapped mesh: new vertices (each a copy of a source vertex), new indices and their UVs.
#[derive(Debug, Clone, PartialEq)]
pub struct Unwrapped {
    /// Source vertex of each new vertex.
    pub xref: Vec<u32>,
    /// Triangle list over the new vertices, in the source's triangle order.
    pub indices: Vec<u32>,
    /// UV of each new vertex, in `[0, 1]²`.
    pub uvs: Vec<[f32; 2]>,
    /// Number of charts.
    pub charts: u32,
}

/// Version of the unwrap's output; bump on any change to it (it goes into derived-cache keys).
pub const ALGORITHM_VERSION: u32 = 4;

/// Wall time of an unwrap's stages, for reports (never part of the output).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StageTimes {
    /// Weld, charts, flattening and merging.
    pub charts: Duration,
    /// Packing into the atlas (with any repacks of the utilisation floor).
    pub pack: Duration,
}

/// Unwraps `input` into non-overlapping, padded charts, flattening charts in parallel on `jobs`.
pub fn unwrap(
    input: &UnwrapInput<'_>,
    settings: &UnwrapSettings,
    jobs: &JobSystem,
) -> Result<Unwrapped, UnwrapError> {
    unwrap_timed(input, settings, jobs).map(|(out, _)| out)
}

/// [`unwrap`], also returning how long its stages took.
pub fn unwrap_timed(
    input: &UnwrapInput<'_>,
    settings: &UnwrapSettings,
    jobs: &JobSystem,
) -> Result<(Unwrapped, StageTimes), UnwrapError> {
    unwrap_tuned(input, settings, jobs, &TUNING)
}

/// [`unwrap_timed`] with the internal `tuning` (tests use it to turn merging off).
pub(crate) fn unwrap_tuned(
    input: &UnwrapInput<'_>,
    settings: &UnwrapSettings,
    jobs: &JobSystem,
    tuning: &Tuning,
) -> Result<(Unwrapped, StageTimes), UnwrapError> {
    let start = Instant::now();
    validate_input(input)?;
    validate_settings(settings)?;
    let topo = build(input.positions, input.indices);
    let grow = GrowLimits {
        max_angle_degrees: tuning.max_chart_angle_degrees,
        compactness: tuning.chart_compactness,
    };
    let geometry = face_geometry(&topo);
    let charts = segment(&topo, &geometry, grow);
    let limits = SolverLimits {
        tolerance: tuning.solver_tolerance,
        max_iterations: tuning.solver_max_iterations,
    };
    let total_area: f64 = geometry.areas.iter().sum();
    let keep = PieceLimits {
        max_stretch: tuning.max_stretch,
        min_hull_fill: tuning.min_hull_fill,
        hull_fill_min_area: total_area * tuning.hull_fill_min_share,
        max_split_depth: tuning.max_split_depth,
    };
    let pieces = flatten_all(&topo, &charts, limits, keep, jobs);
    let merge = MergeLimits::from_tuning(tuning, keep);
    let history = merge_pieces(&topo, pieces, limits, merge, jobs);
    let packing = Instant::now();
    let out = choose_layout(
        input,
        &topo,
        &history,
        settings,
        tuning.min_utilisation,
        jobs,
    )?;
    let times = StageTimes {
        charts: packing - start,
        pack: packing.elapsed(),
    };
    Ok((out, times))
}

/// The most-merged layout whose utilisation stays at or above `floor` (or the unmerged layout's, when that is lower).
///
/// Merging lets the packer down on some meshes; earlier rounds are then tried, most merged first, for one that still packs well.
fn choose_layout(
    input: &UnwrapInput<'_>,
    topo: &Topology,
    history: &MergeHistory,
    settings: &UnwrapSettings,
    floor: f64,
    jobs: &JobSystem,
) -> Result<Unwrapped, UnwrapError> {
    let at = |rounds: u32| -> Result<(Unwrapped, Option<f64>), UnwrapError> {
        let out = lay_out(input, topo, &history.pieces_after(rounds), settings, jobs)?;
        let used = utilisation(input, &out, settings);
        Ok((out, used))
    };
    let last = lay_out(
        input,
        topo,
        &history.pieces_after(history.rounds()),
        settings,
        jobs,
    )?;
    if history.rounds() == 0 {
        return Ok(last);
    }
    // A layout the metrics can't judge (no solid triangles) is kept as it is.
    let Some(used_last) = utilisation(input, &last, settings) else {
        return Ok(last);
    };
    if used_last >= floor {
        return Ok(last);
    }
    let (first, used_first) = at(0)?;
    let floor = used_first.map_or(floor, |u| floor.min(u));
    if used_last >= floor {
        return Ok(last);
    }
    // Packed utilisation is not monotone in the rounds, so the rounds are tried from the most merged down.
    for rounds in (1..history.rounds()).rev() {
        let (out, used) = at(rounds)?;
        if used.is_some_and(|u| u >= floor) {
            return Ok(out);
        }
    }
    Ok(first)
}

/// Packs `pieces` into the unit square and builds the output mesh.
fn lay_out(
    input: &UnwrapInput<'_>,
    topo: &Topology,
    pieces: &[FlatPiece],
    settings: &UnwrapSettings,
    jobs: &JobSystem,
) -> Result<Unwrapped, UnwrapError> {
    let mut uvs: Vec<Vec<V2>> = pieces.iter().map(to_area_scale).collect();
    let triangles: Vec<&[[u32; 3]]> = pieces.iter().map(|p| p.triangles.as_slice()).collect();
    pack(
        &mut uvs,
        &triangles,
        PackSettings {
            resolution: settings.resolution,
            padding: settings.padding_texels,
        },
        jobs,
    )?;
    Ok(assemble(input, topo, pieces, &uvs))
}

/// The layout's utilisation as `measure` reports it, at the unwrap's resolution (capped at the metrics' maximum) and padding; `None` when it can't be measured.
fn utilisation(input: &UnwrapInput<'_>, out: &Unwrapped, settings: &UnwrapSettings) -> Option<f64> {
    let positions: Vec<[f32; 3]> = out
        .xref
        .iter()
        .map(|&s| input.positions[s as usize])
        .collect();
    let resolution = settings.resolution.min(MAX_RESOLUTION);
    let metric = MetricSettings {
        resolution,
        padding_texels: settings.padding_texels * resolution / settings.resolution,
    };
    utilisation_of(
        &UvMesh {
            positions: &positions,
            indices: &out.indices,
            uvs: &out.uvs,
        },
        &metric,
    )
    .ok()
}

/// Carries a per-vertex stream (normals, colours, joints, weights...) through an unwrap's vertex split.
pub fn remap<T: Copy>(xref: &[u32], stream: &[T]) -> Result<Vec<T>, UnwrapError> {
    xref.iter()
        .enumerate()
        .map(|(at, &source_vertex)| {
            stream
                .get(source_vertex as usize)
                .copied()
                .ok_or(UnwrapError::XrefOutOfRange {
                    at,
                    source_vertex,
                    len: stream.len(),
                })
        })
        .collect()
}

/// Flattens every chart on the job system (one chart per chunk) and concatenates the pieces in chart order.
fn flatten_all(
    topo: &Topology,
    charts: &[Vec<u32>],
    limits: SolverLimits,
    keep: PieceLimits,
    jobs: &JobSystem,
) -> Vec<FlatPiece> {
    let mut slots: Vec<(&[u32], Vec<FlatPiece>)> =
        charts.iter().map(|c| (c.as_slice(), Vec::new())).collect();
    jobs.par_chunks_mut(&mut slots, NonZeroUsize::MIN, |_, chunk| {
        for (faces, out) in chunk {
            *out = flatten_chart(topo, faces, limits, keep);
        }
    });
    slots.into_iter().flat_map(|(_, pieces)| pieces).collect()
}

/// A piece's UVs scaled so its UV area equals its 3D area (uniform texel density across charts).
fn to_area_scale(piece: &FlatPiece) -> Vec<V2> {
    let ratio = piece_area_ratio(piece).unwrap_or(1.0);
    let s = 1.0 / ratio.sqrt();
    piece.uvs.iter().map(|uv| [uv[0] * s, uv[1] * s]).collect()
}

/// UV area over 3D area of a piece.
fn piece_area_ratio(piece: &FlatPiece) -> Option<f64> {
    let uv_area: f64 = piece
        .triangles
        .iter()
        .map(|t| {
            0.5 * crate::geom::signed_area2(
                piece.uvs[t[0] as usize],
                piece.uvs[t[1] as usize],
                piece.uvs[t[2] as usize],
            )
            .abs()
        })
        .sum();
    (piece.area > 0.0 && uv_area > 0.0).then(|| uv_area / piece.area)
}

/// Builds the output: one new vertex per (piece, source vertex) pair, in first-use order; triangles in source order.
fn assemble(
    input: &UnwrapInput<'_>,
    topo: &Topology,
    pieces: &[FlatPiece],
    uvs: &[Vec<V2>],
) -> Unwrapped {
    let face_count = input.indices.len() / 3;
    let mut indices = vec![0u32; input.indices.len()];
    let mut xref = Vec::new();
    let mut out_uvs = Vec::new();
    let mut stamp = vec![u32::MAX; input.positions.len()];
    let mut new_id = vec![0u32; input.positions.len()];
    for (p, piece) in pieces.iter().enumerate() {
        for (local_face, &f) in piece.faces.iter().enumerate() {
            debug_assert!((f as usize) < face_count);
            for k in 0..3 {
                let source = input.indices[f as usize * 3 + k];
                if stamp[source as usize] != p as u32 {
                    stamp[source as usize] = p as u32;
                    new_id[source as usize] = xref.len() as u32;
                    xref.push(source);
                    let local = piece.triangles[local_face][k] as usize;
                    debug_assert_eq!(piece.vertices[local], topo.weld[source as usize]);
                    out_uvs.push(uvs[p][local].map(|c| c as f32));
                }
                indices[f as usize * 3 + k] = new_id[source as usize];
            }
        }
    }
    Unwrapped {
        xref,
        indices,
        uvs: out_uvs,
        charts: pieces.len() as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-worker job system for the layout helpers.
    fn one_thread() -> JobSystem {
        JobSystem::new(NonZeroUsize::MIN).unwrap()
    }
    use crate::flatten::flatten_piece;
    use crate::flatten::tests::LIMITS;
    use crate::input::TUNING;

    /// A 1×`n` strip of unit squares along x, two triangles each.
    fn strip(n: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let p = (0..=n)
            .flat_map(|x| [[x as f32, 0.0, 0.0], [x as f32, 1.0, 0.0]])
            .collect();
        let i = (0..n)
            .flat_map(|x| {
                let v = 2 * x;
                [v, v + 2, v + 3, v, v + 3, v + 1]
            })
            .collect();
        (p, i)
    }

    #[test]
    fn the_utilisation_floor_backs_off_merges_that_pack_badly() {
        // Eight squares merge in three rounds (8 → 4 → 2 → 1 charts); utilisation per round is
        // about 0.89, 0.88, 0.51, 0.13, so the floor keeps round 1's four 1×2 strips.
        let (p, i) = strip(8);
        let topo = build(&p, &i);
        let pieces = (0..8)
            .map(|k| flatten_piece(&topo, vec![2 * k, 2 * k + 1], LIMITS))
            .collect();
        let keep = PieceLimits {
            max_stretch: TUNING.max_stretch,
            min_hull_fill: TUNING.min_hull_fill,
            hull_fill_min_area: 0.0,
            max_split_depth: TUNING.max_split_depth,
        };
        let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
        let merge = MergeLimits::from_tuning(&TUNING, keep);
        let history = merge_pieces(&topo, pieces, LIMITS, merge, &jobs);
        assert_eq!(history.rounds(), 3);
        let input = UnwrapInput {
            positions: &p,
            indices: &i,
        };
        let settings = UnwrapSettings::default();
        let out = choose_layout(
            &input,
            &topo,
            &history,
            &settings,
            TUNING.min_utilisation,
            &one_thread(),
        )
        .unwrap();
        assert_eq!(out.charts, 4);
        // Without a floor the fully merged strip wins; a floor above every round keeps the input.
        assert_eq!(
            choose_layout(&input, &topo, &history, &settings, 0.0, &one_thread())
                .unwrap()
                .charts,
            1
        );
        assert_eq!(
            choose_layout(&input, &topo, &history, &settings, 1.0, &one_thread())
                .unwrap()
                .charts,
            8
        );
    }

    /// The merge history of a 1×`n` strip cut into unit squares, with `TUNING`'s merge limits.
    fn strip_history(n: u32) -> (Vec<[f32; 3]>, Vec<u32>, Topology, MergeHistory) {
        let (p, i) = strip(n);
        let topo = build(&p, &i);
        let pieces = (0..n)
            .map(|k| flatten_piece(&topo, vec![2 * k, 2 * k + 1], LIMITS))
            .collect();
        let keep = PieceLimits {
            max_stretch: TUNING.max_stretch,
            min_hull_fill: TUNING.min_hull_fill,
            hull_fill_min_area: 0.0,
            max_split_depth: TUNING.max_split_depth,
        };
        let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
        let merge = MergeLimits::from_tuning(&TUNING, keep);
        let history = merge_pieces(&topo, pieces, LIMITS, merge, &jobs);
        (p, i, topo, history)
    }

    #[test]
    fn the_scan_takes_the_most_merged_round_that_passes() {
        // Twelve squares: 12 → 6 → 3 → 2 → 1 charts at utilisation about 0.750, 0.759, 0.762, 0.194, 0.088.
        let (p, i, topo, history) = strip_history(12);
        assert_eq!(history.rounds(), 4);
        let input = UnwrapInput {
            positions: &p,
            indices: &i,
        };
        let settings = UnwrapSettings::default();
        let charts = |floor| {
            choose_layout(&input, &topo, &history, &settings, floor, &one_thread())
                .unwrap()
                .charts
        };
        // Rounds 1 and 2 pass 0.60; the most merged of them wins.
        assert_eq!(charts(0.60), 3);
        // At 0.19 only round 4 fails, so the scan's first candidate (round 3) is kept.
        assert_eq!(charts(0.19), 2);
    }

    #[test]
    fn a_round_exactly_at_the_floor_passes() {
        let (p, i, topo, history) = strip_history(8);
        let input = UnwrapInput {
            positions: &p,
            indices: &i,
        };
        let settings = UnwrapSettings::default();
        let round_1 = lay_out(
            &input,
            &topo,
            &history.pieces_after(1),
            &settings,
            &one_thread(),
        )
        .unwrap();
        let floor = utilisation(&input, &round_1, &settings).unwrap();
        let out = choose_layout(&input, &topo, &history, &settings, floor, &one_thread()).unwrap();
        assert_eq!(out.charts, 4);
    }

    /// A staircase of `n` unit squares, alternately flat and upright (each its own chart; unions flatten to a strip).
    fn staircase(n: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let profile = (0..=n).map(|k| [k.div_ceil(2) as f32, (k / 2) as f32]);
        let p = profile
            .flat_map(|[x, z]| [[x, 0.0, z], [x, 1.0, z]])
            .collect();
        let i = (0..n)
            .flat_map(|k| {
                let v = 2 * k;
                [v, v + 2, v + 3, v, v + 3, v + 1]
            })
            .collect();
        (p, i)
    }

    /// Charts of `mesh`'s unwrap with `tuning`.
    fn charts_with(mesh: &(Vec<[f32; 3]>, Vec<u32>), tuning: &Tuning) -> u32 {
        let input = UnwrapInput {
            positions: &mesh.0,
            indices: &mesh.1,
        };
        let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
        unwrap_tuned(&input, &UnwrapSettings::default(), &jobs, tuning)
            .unwrap()
            .0
            .charts
    }

    #[test]
    fn unwrap_tuned_follows_the_merge_tuning() {
        let stairs = staircase(12);
        assert_eq!(charts_with(&stairs, &TUNING), 3);
        let off = Tuning {
            merge_max_faces: 0,
            ..TUNING
        };
        assert_eq!(charts_with(&stairs, &off), 12);
    }

    #[test]
    fn unwrap_tuned_follows_the_utilisation_floor() {
        // Twelve steps merge 12 -> 6 -> 3 -> 2 -> 1, packing 0.75, 0.76, 0.76, 0.19 and 0.09: the tuned floor of 0.6
        // stops at 3 charts, and a floor of 0.05 takes the single strip.
        let stairs = staircase(12);
        assert_eq!(charts_with(&stairs, &TUNING), 3);
        let lowered = Tuning {
            min_utilisation: 0.05,
            ..TUNING
        };
        assert_eq!(charts_with(&stairs, &lowered), 1);
    }

    /// A flat L of 11 unit squares (UV hull fill about 0.47) and, apart, one unit square: 12 in all.
    fn l_and_square() -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut p: Vec<[f32; 3]> = (0..7)
            .flat_map(|y| (0..7).map(move |x| [x as f32, y as f32, 0.0]))
            .collect();
        let mut i: Vec<u32> = Vec::new();
        for y in 0..6u32 {
            for x in 0..6u32 {
                if x == 0 || y == 0 {
                    let v = y * 7 + x;
                    i.extend([v, v + 1, v + 8, v, v + 8, v + 7]);
                }
            }
        }
        let base = p.len() as u32;
        p.extend([
            [20.0, 0.0, 0.0],
            [21.0, 0.0, 0.0],
            [21.0, 1.0, 0.0],
            [20.0, 1.0, 0.0],
        ]);
        i.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        (p, i)
    }

    #[test]
    fn unwrap_tuned_scales_the_hull_fill_share_by_the_mesh_area() {
        // The L (11 of 12 in area) is split for its hull fill when the share is 0.5, not when it is 1.
        let mesh = l_and_square();
        let half = Tuning {
            hull_fill_min_share: 0.5,
            merge_max_faces: 0,
            ..TUNING
        };
        assert!(charts_with(&mesh, &half) > 2);
        let whole = Tuning {
            hull_fill_min_share: 1.0,
            ..half
        };
        assert_eq!(charts_with(&mesh, &whole), 2);
    }

    #[test]
    fn utilisation_above_the_metrics_cap_is_measured_at_the_cap_with_scaled_padding() {
        // One small triangle: at 16384 texels with padding 64 it is measured at 8192 with padding 32.
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let input = UnwrapInput {
            positions: &positions,
            indices: &[0, 1, 2],
        };
        let out = Unwrapped {
            xref: vec![0, 1, 2],
            indices: vec![0, 1, 2],
            uvs: vec![[0.5, 0.5], [0.501, 0.5], [0.5, 0.501]],
            charts: 1,
        };
        let settings = UnwrapSettings {
            resolution: 16384,
            padding_texels: 64,
        };
        let at_cap = utilisation_of(
            &UvMesh {
                positions: &positions,
                indices: &out.indices,
                uvs: &out.uvs,
            },
            &MetricSettings {
                resolution: MAX_RESOLUTION,
                padding_texels: 32,
            },
        )
        .unwrap();
        assert_eq!(utilisation(&input, &out, &settings), Some(at_cap));
    }

    #[test]
    fn remap_refuses_an_xref_past_the_stream() {
        let stream = [10u8, 20, 30];
        assert_eq!(remap(&[2, 0, 2], &stream), Ok(vec![30, 10, 30]));
        assert_eq!(
            remap(&[0, 3], &stream),
            Err(UnwrapError::XrefOutOfRange {
                at: 1,
                source_vertex: 3,
                len: 3
            })
        );
        assert!(matches!(
            remap::<u8>(&[0], &[]),
            Err(UnwrapError::XrefOutOfRange { len: 0, .. })
        ));
    }
}
