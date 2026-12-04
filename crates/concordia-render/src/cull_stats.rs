//! The meshlet path's culling statistics (M4 4.4): which entity, view and meshlet each entry slot
//! holds, the per-stage counts `render.stats` reports (tallied on the GPU since M8 8.14, with only
//! the counters read back), and the per-meshlet records `Renderer::read_culling` returns. Each code word is the code in bits 0–7 and the meshlet's
//! triangles in bits 8–15 (`meshlet.slang`).

use concordia_core::id::EntityId;

use concordia_rhi::{Command, Pipeline};

use crate::cull::CullCode;

/// A run of entry slots: one instance's meshlets in one bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) entity: EntityId,
    /// 0 the camera, 1 + c shadow cascade c.
    pub(crate) view: u32,
    pub(crate) first: u32,
    pub(crate) meshlets: u32,
}

/// Where each entry slot of a frame came from, in slot order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CullLayout {
    pub(crate) spans: Vec<Span>,
    /// Entry slots in all buckets (code words to read back).
    pub(crate) entries: u32,
}

/// What GPU culling decided for one candidate meshlet (`Renderer::read_culling`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CulledMeshlet {
    /// The instance's entity.
    pub entity: EntityId,
    /// The view: 0 the camera, 1 + c shadow cascade c.
    pub view: u32,
    /// The meshlet's index in its mesh.
    pub meshlet: u32,
    /// The decision; `None` if the GPU wrote no known code.
    pub code: Option<CullCode>,
}

/// The per-stage counts of one frame's cull codes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CullTally {
    /// Camera candidates.
    pub(crate) candidates: u64,
    pub(crate) after_instance_frustum: u64,
    pub(crate) after_frustum: u64,
    pub(crate) after_cone: u64,
    /// Not hidden by the HZB (two-pass occlusion; `after_cone` without it).
    pub(crate) after_occlusion: u64,
    /// Camera meshlets drawn (in either pass), and their triangles.
    pub(crate) drawn: u64,
    /// Those drawn in pass 2 of two-pass occlusion.
    pub(crate) drawn_late: u64,
    pub(crate) triangles: u64,
    /// Camera instances with at least one meshlet drawn, and with none.
    pub(crate) instances: u64,
    pub(crate) instances_culled: u64,
    /// Meshlets drawn into the shadow cascades.
    pub(crate) shadow_drawn: u64,
}

impl CullLayout {
    /// The layout of a plan's work `items` (instance, mesh row, first entry, bucket): `views`
    /// gives each bucket's view, `instances` each instance row's entity and meshlet count.
    pub(crate) fn new(
        items: &[[u32; 4]],
        views: &[u32],
        instances: &[Option<(EntityId, u32)>],
        entries: u32,
    ) -> Self {
        let spans = items
            .iter()
            .filter_map(|&[instance, _, first, bucket]| {
                let (entity, meshlets) = instances.get(instance as usize).copied().flatten()?;
                let view = *views.get(bucket as usize)?;
                Some(Span {
                    entity,
                    view,
                    first,
                    meshlets,
                })
            })
            .collect();
        Self { spans, entries }
    }
}

/// What the CPU decided for the M1 path's draws, which the GPU counts are added to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CpuCounts {
    /// M1 draws in the camera's view.
    pub(crate) draws: u64,
    /// M1 draws outside it.
    pub(crate) culled: u64,
    /// Their triangles.
    pub(crate) triangles: u64,
}

/// A frame's culling statistics on their way back: the GPU tally's counters (`TALLY_WORDS`; none
/// without spans), every code word only when the records are kept, the layout, the CPU counts.
#[derive(Debug, Clone)]
pub(crate) struct CullReadback {
    pub(crate) counts: Option<concordia_rhi::Buffer>,
    pub(crate) codes: Option<concordia_rhi::Buffer>,
    pub(crate) layout: CullLayout,
    pub(crate) cpu: CpuCounts,
}

/// The GPU tally's inputs for one frame: the uploaded span table and the zeroed counters.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TallyJob {
    pub(crate) spans: concordia_rhi::Buffer,
    pub(crate) out: concordia_rhi::Buffer,
}

/// The code in a code word.
pub(crate) fn code_of(word: u32) -> Option<CullCode> {
    CullCode::from_u32(word & 0xff)
}

/// Counts `words` (one per slot of `layout`): the CPU reference `cull_tally.slang` is tested
/// against (frames tally on the GPU since M8 8.14).
#[cfg(test)]
pub(crate) fn tally(words: &[u32], layout: &CullLayout) -> CullTally {
    let mut t = CullTally::default();
    for span in &layout.spans {
        let codes = span_words(words, span).map(|w| (code_of(w), w >> 8 & 0xff));
        if span.view > 0 {
            t.shadow_drawn += codes.filter(|(c, _)| *c == Some(CullCode::Drawn)).count() as u64;
            continue;
        }
        let mut drawn_here = 0;
        for (code, triangles) in codes {
            let reached = |stage: CullCode| code.is_some_and(|c| c > stage);
            t.after_instance_frustum += u64::from(reached(CullCode::Instance));
            t.after_frustum += u64::from(reached(CullCode::Frustum));
            t.after_cone += u64::from(reached(CullCode::Cone));
            t.after_occlusion += u64::from(reached(CullCode::Occluded));
            if reached(CullCode::Occluded) {
                drawn_here += 1;
                t.triangles += u64::from(triangles);
            }
            t.drawn_late += u64::from(code == Some(CullCode::DrawnLate));
        }
        t.candidates += u64::from(span.meshlets);
        t.drawn += drawn_here;
        match drawn_here {
            0 => t.instances_culled += 1,
            _ => t.instances += 1,
        }
    }
    t
}

/// Counter words the GPU tally writes (`cull_tally.slang`, in `CullTally` field order).
pub(crate) const TALLY_WORDS: u32 = 11;

/// The span table the GPU tally reads: `first, meshlets, view, 0` per span.
pub(crate) fn span_table(layout: &CullLayout) -> Vec<u32> {
    layout
        .spans
        .iter()
        .flat_map(|s| [s.first, s.meshlets, s.view, 0])
        .collect()
}

/// A tally of `span_count` spans of `codes` into `out` (`TALLY_WORDS` zeroed words); the
/// arguments are bindless buffer indices.
pub(crate) fn tally_commands(
    pipeline: Pipeline,
    (codes, spans): (u32, u32),
    span_count: u32,
    out: u32,
) -> Vec<Command> {
    dispatch(pipeline, [codes, spans, span_count, out], span_count)
}

/// Adds how many of `count` codes say `Drawn` to word 0 of `out` (bindless indices).
pub(crate) fn drawn_commands(pipeline: Pipeline, codes: u32, count: u32, out: u32) -> Vec<Command> {
    dispatch(pipeline, [codes, 0, count, out], count)
}

fn dispatch(pipeline: Pipeline, push: [u32; 4], threads: u32) -> Vec<Command> {
    if threads == 0 {
        return Vec::new();
    }
    let bytes = push.iter().flat_map(|w| w.to_le_bytes()).collect();
    vec![
        Command::SetPipeline(pipeline),
        Command::PushConstants(bytes),
        Command::Dispatch {
            groups: concordia_rhi::dispatch_rows(threads.div_ceil(TALLY_GROUP)),
        },
    ]
}

/// Threads per group in `cull_tally.slang`.
const TALLY_GROUP: u32 = 64;

/// The tally the GPU wrote (`TALLY_WORDS` words; missing words read 0).
pub(crate) fn from_words(words: &[u32]) -> CullTally {
    let w = |i: usize| u64::from(words.get(i).copied().unwrap_or(0));
    CullTally {
        candidates: w(0),
        after_instance_frustum: w(1),
        after_frustum: w(2),
        after_cone: w(3),
        after_occlusion: w(4),
        drawn: w(5),
        drawn_late: w(6),
        triangles: w(7),
        instances: w(8),
        instances_culled: w(9),
        shadow_drawn: w(10),
    }
}

/// `words` zeroed counter words the GPU can add to and the CPU can copy back, zeroed by `up`
/// before the frame's work.
pub(crate) fn counters(
    device: &dyn concordia_rhi::Device,
    up: &mut crate::gpu::Uploads,
    words: u32,
    label: &str,
) -> Result<concordia_rhi::Buffer, concordia_rhi::RhiError> {
    use concordia_rhi::{BufferDesc, BufferUsage, MemoryLocation};
    let bytes = u64::from(words.max(1)) * 4;
    let buffer = up.alloc(
        device,
        &BufferDesc {
            size: std::num::NonZeroU64::new(bytes).unwrap_or(std::num::NonZeroU64::MIN),
            usage: BufferUsage::STORAGE
                | BufferUsage::BINDLESS
                | BufferUsage::COPY_DST
                | BufferUsage::COPY_SRC,
            memory: MemoryLocation::GpuOnly,
            label: label.into(),
        },
    )?;
    up.write_into(device, buffer, &vec![0u8; bytes as usize])?;
    Ok(buffer)
}

/// The code words of `span`'s slots (zero past the end of a short readback).
fn span_words<'a>(words: &'a [u32], span: &Span) -> impl Iterator<Item = u32> + 'a {
    (span.first..span.first + span.meshlets)
        .map(|slot| words.get(slot as usize).copied().unwrap_or(0))
}

/// One record per slot of `layout`, in slot order.
pub(crate) fn records(words: &[u32], layout: &CullLayout) -> Vec<CulledMeshlet> {
    layout
        .spans
        .iter()
        .flat_map(|span| {
            span_words(words, span)
                .enumerate()
                .map(move |(m, w)| CulledMeshlet {
                    entity: span.entity,
                    view: span.view,
                    meshlet: m as u32,
                    code: code_of(w),
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(code: CullCode, triangles: u32) -> u32 {
        code as u32 | triangles << 8
    }

    fn layout() -> (CullLayout, [EntityId; 2]) {
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let mut ids = DeterministicIdGen::new(7);
        let (a, b) = (ids.next_id().unwrap(), ids.next_id().unwrap());
        let spans = vec![
            Span {
                entity: a,
                view: 0,
                first: 0,
                meshlets: 3,
            },
            Span {
                entity: b,
                view: 0,
                first: 3,
                meshlets: 2,
            },
            Span {
                entity: a,
                view: 1,
                first: 5,
                meshlets: 3,
            },
        ];
        (CullLayout { spans, entries: 8 }, [a, b])
    }

    #[test]
    fn tally_counts_each_stage_for_the_camera_and_drawn_shadows() {
        let (layout, _) = layout();
        use CullCode::*;
        let words = [
            word(Drawn, 100),
            word(Cone, 90),
            word(Drawn, 28),
            word(Instance, 128),
            word(Instance, 64),
            word(Drawn, 100),
            word(Frustum, 90),
            word(Drawn, 28),
        ];
        assert_eq!(
            tally(&words, &layout),
            CullTally {
                candidates: 5,
                after_instance_frustum: 3,
                after_frustum: 3,
                after_cone: 2,
                drawn: 2,
                triangles: 128,
                instances: 1,
                instances_culled: 1,
                shadow_drawn: 2,
                after_occlusion: 2,
                drawn_late: 0,
            }
        );
    }

    /// Two-pass codes: occluded meshlets passed the cone test but aren't drawn; pass 1's and pass
    /// 2's draws are both drawn, and pass 2's counted apart.
    #[test]
    fn tally_counts_occluded_and_both_passes() {
        let (layout, _) = layout();
        use CullCode::*;
        let words = [
            word(Drawn, 100),
            word(Occluded, 90),
            word(DrawnLate, 28),
            word(Occluded, 128),
            word(DrawnLate, 64),
            word(Drawn, 100),
            word(Frustum, 90),
            word(Drawn, 28),
        ];
        let t = tally(&words, &layout);
        assert_eq!(
            (t.after_cone, t.after_occlusion, t.drawn, t.drawn_late),
            (5, 3, 3, 2)
        );
        assert_eq!((t.triangles, t.instances, t.instances_culled), (192, 2, 0));
        assert_eq!(t.shadow_drawn, 2);
    }

    #[test]
    fn records_name_each_slots_entity_view_and_meshlet() {
        let (layout, [a, b]) = layout();
        let words: Vec<u32> = (0..8).map(|i| word(CullCode::Drawn, i)).collect();
        let r = records(&words, &layout);
        assert_eq!(r.len(), 8);
        assert_eq!(
            r[4],
            CulledMeshlet {
                entity: b,
                view: 0,
                meshlet: 1,
                code: Some(CullCode::Drawn)
            }
        );
        assert_eq!(
            r[7],
            CulledMeshlet {
                entity: a,
                view: 1,
                meshlet: 2,
                code: Some(CullCode::Drawn)
            }
        );
        let unknown = records(&[0; 8], &layout);
        assert!(unknown.iter().all(|m| m.code.is_none()));
    }

    #[test]
    fn layouts_follow_the_work_items() {
        let (want, [a, b]) = layout();
        let items = [[4, 0, 0, 0], [7, 1, 3, 0], [4, 0, 5, 1], [9, 0, 8, 1]];
        let mut instances = vec![None; 10];
        instances[4] = Some((a, 3));
        instances[7] = Some((b, 2));
        let got = CullLayout::new(&items, &[0, 1], &instances, 8);
        assert_eq!(got, want, "an instance without an entity is skipped");
    }

    #[test]
    fn short_readbacks_count_only_what_they_hold() {
        let (layout, _) = layout();
        assert_eq!(
            tally(&[], &layout).candidates,
            5,
            "slots come from the layout"
        );
        assert_eq!(tally(&[], &layout).drawn, 0);
        assert!(records(&[], &layout).iter().all(|m| m.code.is_none()));
    }

    /// A seeded generator for the GPU cases (one device for them all).
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % u64::from(n.max(1))) as u32
        }
    }

    /// A random layout of `spans` spans over every view, and its code words (some unknown).
    fn random_case(rng: &mut Lcg, spans: u32) -> (CullLayout, Vec<u32>) {
        let entity = layout().1[0];
        let mut layout = CullLayout::default();
        let mut words = Vec::new();
        for _ in 0..spans {
            let meshlets = rng.below(40);
            layout.spans.push(Span {
                entity,
                view: rng.below(4),
                first: words.len() as u32,
                meshlets,
            });
            for _ in 0..meshlets {
                let code = match rng.below(10) {
                    0 => 0,
                    1 => 8 + rng.below(248),
                    _ => 1 + rng.below(7),
                };
                words.push(code | rng.below(129) << 8);
            }
        }
        layout.entries = words.len() as u32;
        (layout, words)
    }

    /// Words as a bindless storage buffer the GPU can read and the test can copy back.
    fn gpu_words(
        device: &dyn concordia_rhi::Device,
        words: &[u32],
        label: &str,
    ) -> concordia_rhi::Buffer {
        let mut up = crate::gpu::Uploads::new();
        let buffer = counters(device, &mut up, words.len().max(1) as u32, label).unwrap();
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        if !bytes.is_empty() {
            up.write_into(device, buffer, &bytes).unwrap();
        }
        up.flush(device).unwrap();
        buffer
    }

    #[test]
    fn gpu_tally_matches_the_cpu_tally() {
        let Some(device) = crate::test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let pipeline = crate::test_gpu::compute(device, "cull_tally.slang", "cull_tally");
        let mut rng = Lcg(8);
        for case in 0..40 {
            let spans = 1 + rng.below(300);
            let (layout, words) = random_case(&mut rng, spans);
            let codes = gpu_words(device, &words, "codes");
            let spans: Vec<u32> = span_table(&layout);
            let spans = gpu_words(device, &spans, "spans");
            let out = gpu_words(device, &[0; TALLY_WORDS as usize], "tally");
            let index = |b| device.buffer_index(b).unwrap().0;
            crate::test_gpu::run_commands(
                device,
                tally_commands(
                    pipeline,
                    (index(codes), index(spans)),
                    layout.spans.len() as u32,
                    index(out),
                ),
            );
            let got = crate::test_gpu::download(device, out, u64::from(TALLY_WORDS) * 4);
            assert_eq!(from_words(&got), tally(&words, &layout), "case {case}");
        }
    }

    #[test]
    fn gpu_drawn_count_matches_the_cpu_count() {
        let Some(device) = crate::test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let pipeline = crate::test_gpu::compute(device, "cull_tally.slang", "count_drawn");
        let mut rng = Lcg(9);
        for case in 0..20 {
            let spans = 1 + rng.below(400);
            let (_, words) = random_case(&mut rng, spans);
            let codes = gpu_words(device, &words, "codes");
            let out = gpu_words(device, &[0], "drawn");
            let index = |b| device.buffer_index(b).unwrap().0;
            crate::test_gpu::run_commands(
                device,
                drawn_commands(pipeline, index(codes), words.len() as u32, index(out)),
            );
            let got = crate::test_gpu::download(device, out, 4)[0];
            let want = words
                .iter()
                .filter(|w| code_of(**w) == Some(CullCode::Drawn))
                .count();
            assert_eq!(got as usize, want, "case {case}");
        }
    }
}
