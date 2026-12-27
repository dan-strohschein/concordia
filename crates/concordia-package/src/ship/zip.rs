//! Writing a zip (PKWARE's APPNOTE): deflated entries with Unix modes and one fixed time, and
//! 64-bit sizes and offsets where a game needs them.

use std::io::{self, Read, Seek, SeekFrom, Write};

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

/// 1980-01-01, as a DOS date (the oldest there is); the time is 0.
const DATE: u16 = 0x0021;
/// The version with 64-bit fields.
const VERSION64: u16 = 45;
/// Marks an entry as made on Unix, so readers honour its mode.
const UNIX: u16 = 0x0300;
/// From this size, 256 MiB short of 32 bits (deflating may grow a file), an entry's sizes are
/// 64-bit.
const LARGE: u64 = 0xf000_0000;
/// Names are UTF-8.
const FLAGS: u16 = 0x0800;
const DEFLATE: u16 = 8;
const ZIP64_EXTRA: u16 = 1;
/// `S_IFREG`.
const REGULAR_FILE: u32 = 0o100_000;
/// Offset of the CRC and the sizes in a local header.
const LOCAL_CRC: u64 = 14;

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const END64_LOCATOR: u32 = 0x0706_4b50;

/// A written entry, for the central directory.
struct Written {
    name: String,
    mode: u32,
    crc: u32,
    compressed: u64,
    size: u64,
    offset: u64,
}

/// Writes a zip to `W`, entry by entry.
pub(super) struct ZipWriter<W> {
    out: W,
    entries: Vec<Written>,
}

impl<W: Write + Seek> ZipWriter<W> {
    pub(super) fn new(out: W) -> Self {
        Self {
            out,
            entries: Vec::new(),
        }
    }

    /// Adds the file `name` holding `content`, `expected` bytes long.
    pub(super) fn add(
        &mut self,
        name: &str,
        mode: u32,
        expected: u64,
        content: &mut impl Read,
    ) -> io::Result<()> {
        let length = u16::try_from(name.len()).map_err(|_| invalid("a file name is too long"))?;
        let offset = self.out.stream_position()?;
        // Not every unpacker reads zip64, so only a file that may need it gets its field.
        let large = expected >= LARGE;
        let sizes = if large { u32::MAX } else { 0 };
        // The CRC and sizes are filled in once known.
        let mut header = Fields::default();
        header.u32(LOCAL).u16(version(large)).u16(FLAGS);
        header.u16(DEFLATE).u16(0).u16(DATE).u32(0);
        header.u32(sizes).u32(sizes).u16(length);
        header.u16(if large { 20 } else { 0 });
        header.bytes(name.as_bytes());
        let extra = offset + header.0.len() as u64 + 4;
        if large {
            header.u16(ZIP64_EXTRA).u16(16).u64(0).u64(0);
        }
        self.out.write_all(&header.0)?;

        let start = self.out.stream_position()?;
        let mut crc = Crc::new();
        let mut encoder = DeflateEncoder::new(&mut self.out, Compression::new(6));
        let mut buffer = vec![0; 1 << 16];
        loop {
            let n = content.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            crc.update(&buffer[..n]);
            encoder.write_all(&buffer[..n])?;
        }
        let size = encoder.total_in();
        encoder.finish()?;
        let end = self.out.stream_position()?;
        let entry = Written {
            name: name.to_owned(),
            mode,
            crc: crc.sum(),
            compressed: end - start,
            size,
            offset,
        };
        if !large && entry.size.max(entry.compressed) >= u64::from(u32::MAX) {
            return Err(invalid("a file grew while it was read"));
        }
        let mut crc_and_sizes = Fields::default();
        crc_and_sizes.u32(entry.crc);
        if large {
            let mut sizes = Fields::default();
            sizes.u64(entry.size).u64(entry.compressed);
            self.patch(extra, &sizes)?;
        } else {
            crc_and_sizes
                .u32(clamp(entry.compressed))
                .u32(clamp(entry.size));
        }
        self.patch(offset + LOCAL_CRC, &crc_and_sizes)?;
        self.out.seek(SeekFrom::Start(end))?;
        self.entries.push(entry);
        Ok(())
    }

    fn patch(&mut self, at: u64, fields: &Fields) -> io::Result<()> {
        self.out.seek(SeekFrom::Start(at))?;
        self.out.write_all(&fields.0)
    }

    /// Writes the central directory and the end records.
    pub(super) fn finish(mut self) -> io::Result<W> {
        let start = self.out.stream_position()?;
        for entry in &self.entries {
            self.out.write_all(&central_header(entry).0)?;
        }
        let end = self.out.stream_position()?;
        let (count, size) = (self.entries.len() as u64, end - start);
        let mut fields = Fields::default();
        if count >= u64::from(u16::MAX) || end >= u64::from(u32::MAX) {
            fields.u32(END64).u64(44);
            fields.u16(UNIX | VERSION64).u16(VERSION64);
            fields.u32(0).u32(0).u64(count).u64(count);
            fields.u64(size).u64(start);
            fields.u32(END64_LOCATOR).u32(0).u64(end).u32(1);
        }
        let short_count = u16::try_from(count).unwrap_or(u16::MAX);
        fields.u32(END).u16(0).u16(0);
        fields.u16(short_count).u16(short_count);
        fields.u32(clamp(size)).u32(clamp(start)).u16(0);
        self.out.write_all(&fields.0)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// `entry`'s record in the central directory; what doesn't fit 32 bits goes in a zip64 field.
fn central_header(entry: &Written) -> Fields {
    let mut wide = Fields::default();
    for value in [entry.size, entry.compressed, entry.offset] {
        if value >= u64::from(u32::MAX) {
            wide.u64(value);
        }
    }
    let wide_length = wide.0.len() as u16;
    let extra_length = if wide_length == 0 { 0 } else { wide_length + 4 };
    let mut fields = Fields::default();
    let version = version(entry.size >= LARGE || wide_length != 0);
    fields.u32(CENTRAL).u16(UNIX | version).u16(version);
    fields.u16(FLAGS);
    fields.u16(DEFLATE).u16(0).u16(DATE).u32(entry.crc);
    fields.u32(clamp(entry.compressed)).u32(clamp(entry.size));
    fields.u16(entry.name.len() as u16).u16(extra_length);
    fields.u16(0).u16(0).u16(0);
    fields.u32((REGULAR_FILE | entry.mode) << 16);
    fields.u32(clamp(entry.offset)).bytes(entry.name.as_bytes());
    if extra_length != 0 {
        fields.u16(ZIP64_EXTRA).u16(wide_length).bytes(&wide.0);
    }
    fields
}

/// The version a reader needs.
fn version(zip64: bool) -> u16 {
    if zip64 { VERSION64 } else { 20 }
}

/// `value`, or the marker that a zip64 field holds it.
fn clamp(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

/// Little-endian fields.
#[derive(Debug, Default)]
struct Fields(Vec<u8>);

impl Fields {
    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }
}
