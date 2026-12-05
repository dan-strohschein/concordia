//! A ring of readback buffers read with latency (generalised from Sparx telemetry, M11 11.11b;
//! M16 16.2, ADR-0341): a frame copies GPU results into its slot, and a later frame reads a slot
//! once its frame is known finished, so nothing in the frame path waits on the GPU. Sparx's
//! telemetry and auto-exposure's histogram share it.

use std::num::NonZeroU64;

use concordia_rhi::{Buffer, BufferDesc, BufferUsage, Device, MemoryLocation};

use crate::RenderError;

/// Slots in a ring (the renderer keeps at most three frames in flight).
pub(crate) const RING: usize = 3;

/// The `finished` test the rings take, given that frames numbered below `finished` are known
/// finished on the GPU (`Renderer::finished_frames`).
pub(crate) fn finished_before(finished: u64) -> impl Fn(u64) -> bool {
    move |frame| frame < finished
}

/// One slot: its buffer, the frame last written into it, the bytes written and what the writer
/// noted about them.
#[derive(Debug)]
struct Slot<T> {
    buffer: Buffer,
    capacity: u64,
    frame: u64,
    bytes: u64,
    meta: T,
    read: bool,
}

/// A slot's contents once read: the frame that wrote it, the writer's note and the bytes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Readout<T> {
    pub(crate) frame: u64,
    pub(crate) meta: T,
    pub(crate) bytes: Vec<u8>,
}

/// The ring; `T` is what a writer notes about a slot's contents.
#[derive(Debug)]
pub(crate) struct ReadbackRing<T> {
    slots: [Option<Slot<T>>; RING],
    label: &'static str,
}

impl<T> ReadbackRing<T> {
    /// An empty ring whose buffers carry `label`.
    pub(crate) fn new(label: &'static str) -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            label,
        }
    }

    /// Frame `frame`'s slot, grown to `bytes`, noted with `meta`: the buffer to copy into. Frame
    /// `frame - RING`, its last user, has retired (at most `RING` frames are in flight).
    pub(crate) fn write(
        &mut self,
        device: &dyn Device,
        frame: u64,
        bytes: u64,
        meta: T,
    ) -> Result<Buffer, RenderError> {
        let at = (frame % RING as u64) as usize;
        let capacity = bytes.max(4);
        let grown = match self.slots[at].take() {
            Some(slot) if slot.capacity >= capacity => (slot.buffer, slot.capacity),
            old => {
                if let Some(old) = old {
                    device.destroy_buffer(old.buffer);
                }
                let buffer = device.create_buffer(&BufferDesc {
                    size: NonZeroU64::new(capacity).unwrap_or(NonZeroU64::MIN),
                    usage: BufferUsage::COPY_DST,
                    memory: MemoryLocation::Readback,
                    label: self.label.into(),
                })?;
                (buffer, capacity)
            }
        };
        self.slots[at] = Some(Slot {
            buffer: grown.0,
            capacity: grown.1,
            frame,
            bytes,
            meta,
            read: false,
        });
        Ok(grown.0)
    }

    /// Reads frame `target`'s slot if that frame wrote it, it is unread and `finished(target)`.
    /// Never waits.
    pub(crate) fn read(
        &mut self,
        device: &dyn Device,
        target: u64,
        finished: impl Fn(u64) -> bool,
    ) -> Result<Option<Readout<T>>, RenderError>
    where
        T: Clone,
    {
        let at = (target % RING as u64) as usize;
        match &self.slots[at] {
            Some(s) if !s.read && s.frame == target && finished(target) => self.take(device, at),
            _ => Ok(None),
        }
    }

    /// Reads the newest unread slot whose frame is finished, and drops older unread ones. Never
    /// waits.
    pub(crate) fn read_newest(
        &mut self,
        device: &dyn Device,
        finished: impl Fn(u64) -> bool,
    ) -> Result<Option<Readout<T>>, RenderError>
    where
        T: Clone,
    {
        let newest = (0..RING)
            .filter_map(|i| self.slots[i].as_ref().map(|s| (i, s)))
            .filter(|(_, s)| !s.read && finished(s.frame))
            .max_by_key(|(_, s)| s.frame)
            .map(|(i, s)| (i, s.frame));
        let Some((at, frame)) = newest else {
            return Ok(None);
        };
        self.slots
            .iter_mut()
            .flatten()
            .filter(|s| s.frame < frame)
            .for_each(|s| s.read = true);
        self.take(device, at)
    }

    fn take(&mut self, device: &dyn Device, at: usize) -> Result<Option<Readout<T>>, RenderError>
    where
        T: Clone,
    {
        let Some(slot) = self.slots[at].as_mut() else {
            return Ok(None);
        };
        let bytes = match slot.bytes {
            0 => Vec::new(),
            n => device.read_buffer(slot.buffer, 0, n)?,
        };
        slot.read = true;
        Ok(Some(Readout {
            frame: slot.frame,
            meta: slot.meta.clone(),
            bytes,
        }))
    }

    /// Marks every slot read: what was written before is never read (a view starting over).
    pub(crate) fn discard(&mut self) {
        self.slots.iter_mut().flatten().for_each(|s| s.read = true);
    }

    /// Takes the slots' buffers, for freeing once no frame in flight uses them.
    pub(crate) fn take_buffers(&mut self) -> Vec<Buffer> {
        self.slots
            .iter_mut()
            .filter_map(Option::take)
            .map(|s| s.buffer)
            .collect()
    }

    /// Frees the slots' buffers (once the GPU is idle).
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        self.take_buffers()
            .into_iter()
            .for_each(|b| device.destroy_buffer(b));
    }
}

impl<T> Drop for ReadbackRing<T> {
    fn drop(&mut self) {
        debug_assert!(
            std::thread::panicking() || self.slots.iter().all(Option::is_none),
            "{}: a ring dropped holding its buffers (take_buffers or destroy it first)",
            self.label
        );
    }
}

#[cfg(test)]
mod tests {
    use concordia_rhi::Command;

    use super::*;
    use crate::test_gpu;

    /// Copies `word` into frame `frame`'s slot through an upload buffer.
    fn put(device: &dyn Device, ring: &mut ReadbackRing<u32>, frame: u64, word: u32) {
        let src = device
            .create_buffer(&BufferDesc {
                size: NonZeroU64::new(4).unwrap(),
                usage: BufferUsage::COPY_SRC,
                memory: MemoryLocation::Upload,
                label: "ring test".into(),
            })
            .unwrap();
        device.write_buffer(src, 0, &word.to_le_bytes()).unwrap();
        let dst = ring.write(device, frame, 4, word).unwrap();
        test_gpu::run_commands(
            device,
            [Command::CopyBuffer {
                src,
                src_offset: 0,
                dst,
                dst_offset: 0,
                size: 4,
            }],
        );
        device.destroy_buffer(src);
    }

    fn word(read: Option<Readout<u32>>) -> Option<(u64, u32, u32)> {
        read.map(|r| {
            let w = u32::from_le_bytes(r.bytes[..4].try_into().unwrap());
            (r.frame, r.meta, w)
        })
    }

    /// A slot is read once, only for its own finished frame; the newest finished one wins and
    /// drops older ones; a discarded ring reads nothing.
    #[test]
    fn readback_ring_reads_finished_slots_once() {
        let Some(device) = test_gpu::device() else {
            return;
        };
        let device = device.as_ref();
        let mut ring = ReadbackRing::new("ring test");
        put(device, &mut ring, 4, 40);
        put(device, &mut ring, 5, 50);
        let all = |_| true;
        assert_eq!(
            word(ring.read(device, 5, |f| f < 5).unwrap()),
            None,
            "unfinished"
        );
        assert_eq!(
            word(ring.read(device, 2, all).unwrap()),
            None,
            "slot 2 holds frame 5"
        );
        assert_eq!(word(ring.read(device, 5, all).unwrap()), Some((5, 50, 50)));
        assert_eq!(word(ring.read(device, 5, all).unwrap()), None, "read once");
        put(device, &mut ring, 6, 60);
        put(device, &mut ring, 7, 70);
        assert_eq!(
            word(ring.read_newest(device, |f| f < 7).unwrap()),
            Some((6, 60, 60)),
            "the newest finished"
        );
        assert_eq!(word(ring.read_newest(device, |f| f < 7).unwrap()), None);
        assert_eq!(
            word(ring.read_newest(device, all).unwrap()),
            Some((7, 70, 70))
        );
        put(device, &mut ring, 8, 80);
        put(device, &mut ring, 9, 90);
        assert_eq!(
            word(ring.read_newest(device, all).unwrap()),
            Some((9, 90, 90)),
            "of two finished slots the newer wins"
        );
        assert_eq!(
            word(ring.read_newest(device, all).unwrap()),
            None,
            "the older is dropped"
        );
        put(device, &mut ring, 10, 100);
        ring.discard();
        assert_eq!(
            word(ring.read_newest(device, all).unwrap()),
            None,
            "discarded"
        );
        ring.destroy(device);
    }

    /// Frames numbered below the clock are finished; the clock's own frame is not.
    #[test]
    fn finished_before_excludes_the_clocks_frame() {
        let finished = finished_before(5);
        assert!(finished(0) && finished(4));
        assert!(!finished(5) && !finished(6));
        assert!(!finished_before(0)(0));
    }
}
