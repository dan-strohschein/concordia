//! Sparx telemetry (M11 11.11b, ADR-0241 item 6): each frame with effects copies every live
//! instance's counters into one slot of a ring of three readback buffers; a frame reads the slot
//! written two frames earlier, once that frame is known to be finished, so nothing in the frame
//! path waits on the GPU. [`SparxTelemetry`] is the `vfx` module's [`VfxTelemetry`].

use std::sync::{Arc, Mutex};

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_rhi::{Buffer, BufferDesc, BufferUsage, Command, Device, MemoryLocation};
use concordia_sparx::engine::{DrawTiming, EmitterCounts, TelemetryFrame, VfxTelemetry};

use super::pool::{COUNTER_WORDS, counter};
use crate::RenderError;

/// One slice's counters read back: its effect, emitter, slice and `COUNTER_WORDS` words.
pub type SliceCounters = (AssetRef, String, u32, [u32; 8]);

/// Slots in the ring (the renderer keeps at most three frames in flight).
pub const RING: usize = 3;
/// How many frames late counts are read.
pub const LATENCY: u64 = 2;

/// The latest counts read back, shared by the render thread (writes) and the engine (reads).
#[derive(Debug, Default)]
pub struct SparxTelemetry {
    latest: Mutex<Option<TelemetryFrame>>,
}

impl SparxTelemetry {
    /// An empty telemetry (nothing read back yet).
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn set_counts(&self, frame: u64, emitters: Vec<EmitterCounts>) {
        if let Ok(mut latest) = self.latest.lock() {
            let timing = latest.take().unwrap_or_default();
            *latest = Some(TelemetryFrame {
                counts_frame: frame,
                emitters,
                ..timing
            });
        }
    }

    /// Records the particle GPU time of the latest frame whose timing arrived (µs): the passes,
    /// the draws' spans summed, and whether the draws were timed.
    pub fn set_timing(
        &self,
        simulate_us: Option<f64>,
        sort_us: Option<f64>,
        draw_us: Option<f64>,
        draw_timing: DrawTiming,
    ) {
        if let Ok(mut latest) = self.latest.lock()
            && let Some(frame) = latest.as_mut()
        {
            frame.simulate_us = simulate_us;
            frame.sort_us = sort_us;
            frame.draw_us = draw_us;
            frame.draw_timing = draw_timing;
        }
    }
}

impl VfxTelemetry for SparxTelemetry {
    fn latest(&self) -> Option<TelemetryFrame> {
        self.latest.lock().ok().and_then(|l| l.clone())
    }
}

/// One instance slice whose counters a frame copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CountedSlice {
    pub(crate) entity: EntityId,
    pub(crate) effect: AssetRef,
    pub(crate) emitter: String,
    pub(crate) capacity: u32,
    /// The pool's counters buffer and the slice in it.
    pub(crate) counters: Buffer,
    pub(crate) slice: u32,
}

/// What one slot holds: its buffer and the frame and slices last copied into it.
#[derive(Debug)]
struct Slot {
    buffer: Buffer,
    bytes: u64,
    frame: u64,
    rows: Vec<CountedSlice>,
    read: bool,
}

/// The ring of readback slots.
#[derive(Debug, Default)]
pub(crate) struct TelemetryRing {
    slots: [Option<Slot>; RING],
    sink: Option<Arc<SparxTelemetry>>,
}

/// Bytes of one slice's counters.
const SLICE_BYTES: u64 = COUNTER_WORDS as u64 * 4;

impl TelemetryRing {
    /// Publishes read-back counts to `sink`.
    pub(crate) fn set_sink(&mut self, sink: Arc<SparxTelemetry>) {
        self.sink = Some(sink);
    }

    /// The copies frame `frame` adds after `sparx.simulate` (the barrier before them is the
    /// caller's): `rows`' counters into the frame's slot, which frame `frame - RING` no longer
    /// uses (it has retired: at most `RING` frames are in flight).
    pub(crate) fn record(
        &mut self,
        device: &dyn Device,
        frame: u64,
        rows: Vec<CountedSlice>,
    ) -> Result<Vec<Command>, RenderError> {
        if self.sink.is_none() {
            return Ok(Vec::new());
        }
        let at = (frame % RING as u64) as usize;
        let need = (rows.len() as u64 * SLICE_BYTES).max(SLICE_BYTES);
        if self.slots[at].as_ref().is_none_or(|s| s.bytes < need) {
            if let Some(old) = self.slots[at].take() {
                device.destroy_buffer(old.buffer);
            }
            let buffer = device.create_buffer(&BufferDesc {
                size: std::num::NonZeroU64::new(need).unwrap_or(std::num::NonZeroU64::MIN),
                usage: BufferUsage::COPY_DST,
                memory: MemoryLocation::Readback,
                label: "sparx telemetry".into(),
            })?;
            self.slots[at] = Some(Slot {
                buffer,
                bytes: need,
                frame,
                rows: Vec::new(),
                read: true,
            });
        }
        let Some(slot) = self.slots[at].as_mut() else {
            return Ok(Vec::new());
        };
        let commands = rows
            .iter()
            .enumerate()
            .map(|(i, r)| Command::CopyBuffer {
                src: r.counters,
                src_offset: u64::from(r.slice) * SLICE_BYTES,
                dst: slot.buffer,
                dst_offset: i as u64 * SLICE_BYTES,
                size: SLICE_BYTES,
            })
            .collect();
        slot.frame = frame;
        slot.rows = rows;
        slot.read = false;
        Ok(commands)
    }

    /// At the start of frame `frame`: reads the slot written `LATENCY` frames earlier when
    /// `finished` says that frame is done, and publishes its counts. Never waits.
    pub(crate) fn publish(
        &mut self,
        device: &dyn Device,
        frame: u64,
        finished: impl Fn(u64) -> bool,
    ) -> Result<(), RenderError> {
        let (Some(sink), Some(target)) = (&self.sink, frame.checked_sub(LATENCY)) else {
            return Ok(());
        };
        let at = (target % RING as u64) as usize;
        let Some(slot) = self.slots[at].as_mut() else {
            return Ok(());
        };
        if slot.read || slot.frame != target || !finished(target) {
            return Ok(());
        }
        let bytes = device.read_buffer(slot.buffer, 0, slot.rows.len() as u64 * SLICE_BYTES)?;
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
        let emitters = slot
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let c = &words[i * COUNTER_WORDS as usize..];
                EmitterCounts {
                    entity: r.entity,
                    effect: r.effect.clone(),
                    emitter: r.emitter.clone(),
                    alive: c[counter::ALIVE],
                    capacity: r.capacity,
                    spawned: c[counter::SPAWNED],
                    killed: c[counter::KILLED],
                    dropped: c[counter::DROPPED],
                }
            })
            .collect();
        slot.read = true;
        // Numbered as `render.stats` numbers frames (from 1).
        sink.set_counts(target + 1, emitters);
        Ok(())
    }

    /// The latest counts published (none without a sink or before the first read).
    pub(crate) fn latest(&self) -> Option<TelemetryFrame> {
        self.sink.as_ref().and_then(|s| s.latest())
    }

    /// Frees the slots' buffers (once the GPU is idle).
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        for slot in self.slots.iter_mut().filter_map(Option::take) {
            device.destroy_buffer(slot.buffer);
        }
    }
}
