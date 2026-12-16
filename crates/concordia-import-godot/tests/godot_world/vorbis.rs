//! A silent Ogg Vorbis file of any channel count, written by hand (Vorbis I specification §4,
//! §6 and §8): one two-entry codebook, a floor 1 with no partitions, a residue 0 that reads
//! nothing, one mapping and one short-block mode; every audio packet marks each channel's
//! floor unused, so it decodes to silence. No encoder is needed, so tests make surround files.

/// Writes bits least significant first, as Vorbis packs them.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for i in 0..count {
            if self.used == 0 {
                self.bytes.push(0);
            }
            let bit = ((value >> i) & 1) as u8;
            *self.bytes.last_mut().unwrap() |= bit << self.used;
            self.used = (self.used + 1) % 8;
        }
    }
}

fn header(kind: u8) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(b"vorbis");
    out
}

fn ident(channels: u8, rate: u32) -> Vec<u8> {
    let mut out = header(1);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(channels);
    out.extend_from_slice(&rate.to_le_bytes());
    for _ in 0..3 {
        out.extend_from_slice(&0i32.to_le_bytes());
    }
    out.push(0x88); // blocksizes 2^8 and 2^8.
    out.push(1);
    out
}

fn comment() -> Vec<u8> {
    let vendor = b"concordia test";
    let mut out = header(3);
    out.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(vendor);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(1);
    out
}

fn setup() -> Vec<u8> {
    let mut b = Bits {
        bytes: header(5),
        used: 0,
    };
    // One codebook: 1 dimension, 2 entries of length 1, no lookup.
    b.put(0, 8);
    b.put(0x56_4342, 24);
    b.put(1, 16);
    b.put(2, 24);
    b.put(0, 1);
    b.put(0, 1);
    b.put(0, 5);
    b.put(0, 5);
    b.put(0, 4);
    // One time-domain placeholder.
    b.put(0, 6);
    b.put(0, 16);
    // One floor 1 with no partitions.
    b.put(0, 6);
    b.put(1, 16);
    b.put(0, 5);
    b.put(0, 2);
    b.put(7, 4);
    // One residue 0 over nothing.
    b.put(0, 6);
    b.put(0, 16);
    b.put(0, 24);
    b.put(0, 24);
    b.put(0, 24);
    b.put(0, 6);
    b.put(0, 8);
    b.put(0, 3);
    b.put(0, 1);
    // One mapping: one submap, no coupling.
    b.put(0, 6);
    b.put(0, 16);
    b.put(0, 1);
    b.put(0, 1);
    b.put(0, 2);
    b.put(0, 8);
    b.put(0, 8);
    b.put(0, 8);
    // One mode: a short block.
    b.put(0, 6);
    b.put(0, 1);
    b.put(0, 16);
    b.put(0, 16);
    b.put(0, 8);
    b.put(1, 1);
    b.bytes
}

/// A silent `channels`-channel Ogg Vorbis file at `rate` of `packets` short blocks (each after
/// the first adds 128 frames).
pub fn silent_vorbis(channels: u8, rate: u32, packets: u32) -> Vec<u8> {
    use ogg::writing::{PacketWriteEndInfo as End, PacketWriter};
    let mut out = Vec::new();
    {
        let mut w = PacketWriter::new(&mut out);
        let serial = 1;
        w.write_packet(ident(channels, rate).into(), serial, End::EndPage, 0)
            .unwrap();
        w.write_packet(comment().into(), serial, End::NormalPacket, 0)
            .unwrap();
        w.write_packet(setup().into(), serial, End::EndPage, 0)
            .unwrap();
        for i in 0..packets {
            let end = match i + 1 == packets {
                true => End::EndStream,
                false => End::NormalPacket,
            };
            let granule = u64::from(i) * 128;
            w.write_packet(vec![0u8].into(), serial, end, granule)
                .unwrap();
        }
    }
    out
}
