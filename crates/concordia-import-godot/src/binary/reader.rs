//! A bounds-checked little-endian cursor over a binary resource's bytes.

use super::BinaryError;

/// Reads scalars, strings and arrays from a byte slice; every read checks the bounds.
pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    /// Whether `real` values are 64-bit (`FORMAT_FLAG_REAL_T_IS_DOUBLE`).
    pub(super) real64: bool,
}

impl<'a> Reader<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            real64: false,
        }
    }

    /// Moves to `offset` (an internal resource's start).
    pub(super) fn seek(&mut self, offset: u64) -> Result<(), BinaryError> {
        match usize::try_from(offset) {
            Ok(o) if o <= self.bytes.len() => {
                self.pos = o;
                Ok(())
            }
            _ => Err(BinaryError::new(format!(
                "offset {offset} is past the end ({} bytes)",
                self.bytes.len()
            ))),
        }
    }

    /// Where the next read starts.
    pub(super) fn position(&self) -> usize {
        self.pos
    }

    /// The bytes not read yet.
    pub(super) fn left(&self) -> usize {
        self.bytes.len() - self.pos
    }

    /// The next `n` bytes.
    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8], BinaryError> {
        let end = self.pos.checked_add(n).filter(|e| *e <= self.bytes.len());
        let Some(end) = end else {
            return Err(BinaryError::new(format!(
                "{n} bytes wanted at {}, past the end ({} bytes)",
                self.pos,
                self.bytes.len()
            )));
        };
        let out = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], BinaryError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    pub(super) fn u16(&mut self) -> Result<u16, BinaryError> {
        self.array().map(u16::from_le_bytes)
    }

    pub(super) fn u32(&mut self) -> Result<u32, BinaryError> {
        self.array().map(u32::from_le_bytes)
    }

    pub(super) fn i32(&mut self) -> Result<i32, BinaryError> {
        self.array().map(i32::from_le_bytes)
    }

    pub(super) fn u64(&mut self) -> Result<u64, BinaryError> {
        self.array().map(u64::from_le_bytes)
    }

    pub(super) fn i64(&mut self) -> Result<i64, BinaryError> {
        self.array().map(i64::from_le_bytes)
    }

    pub(super) fn f32(&mut self) -> Result<f32, BinaryError> {
        self.array().map(f32::from_le_bytes)
    }

    pub(super) fn f64(&mut self) -> Result<f64, BinaryError> {
        self.array().map(f64::from_le_bytes)
    }

    /// A `real_t`: 32- or 64-bit as the header says.
    pub(super) fn real(&mut self) -> Result<f64, BinaryError> {
        match self.real64 {
            true => self.f64(),
            false => self.f32().map(f64::from),
        }
    }

    /// `N` reals.
    pub(super) fn reals<const N: usize>(&mut self) -> Result<[f64; N], BinaryError> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = self.real()?;
        }
        Ok(out)
    }

    /// `N` 32-bit floats (colours are always single precision).
    pub(super) fn floats<const N: usize>(&mut self) -> Result<[f64; N], BinaryError> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = f64::from(self.f32()?);
        }
        Ok(out)
    }

    /// `N` 32-bit integers.
    pub(super) fn ints<const N: usize>(&mut self) -> Result<[i32; N], BinaryError> {
        let mut out = [0; N];
        for v in &mut out {
            *v = self.i32()?;
        }
        Ok(out)
    }

    /// An element count for items of at least `min_size` bytes each; a count the rest of the
    /// file can't hold is an error (so garbage never allocates gigabytes).
    pub(super) fn count(&mut self, min_size: usize) -> Result<usize, BinaryError> {
        let n = self.u32()? as usize;
        let left = self.left();
        match n.checked_mul(min_size.max(1)) {
            Some(need) if need <= left => Ok(n),
            _ => Err(BinaryError::new(format!(
                "{n} items at {} can't fit in the {left} bytes left",
                self.pos
            ))),
        }
    }

    /// A length-prefixed UTF-8 string (Godot writes a trailing NUL, dropped here).
    pub(super) fn string(&mut self) -> Result<String, BinaryError> {
        let len = self.u32()? as usize;
        self.string_of(len)
    }

    /// `len` bytes of UTF-8, up to the first NUL.
    pub(super) fn string_of(&mut self, len: usize) -> Result<String, BinaryError> {
        let raw = self.take(len)?;
        let text = raw.split(|b| *b == 0).next().unwrap_or_default();
        String::from_utf8(text.to_vec())
            .map_err(|_| BinaryError::new(format!("a string before {} is not UTF-8", self.pos)))
    }

    /// Skips the padding that aligns a byte array's end to four bytes.
    pub(super) fn pad(&mut self, len: usize) -> Result<(), BinaryError> {
        let extra = (4 - len % 4) % 4;
        self.take(extra).map(|_| ())
    }
}
