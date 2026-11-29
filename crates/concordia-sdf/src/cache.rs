//! A field's bytes and its place in the derived-data cache (`.concordia/ddc`; ADR-0201): little
//! endian, versioned, keyed by the mesh's bytes and the settings, so a field is built once.

use concordia_core::ddc::{Ddc, DdcKey};
use concordia_core::math::{UVec3, Vec3};

use crate::field::{BRICK_SAMPLES, MeshSdf, SdfLevel};
use crate::{SdfError, SdfSettings};

const MAGIC: &[u8; 4] = b"CSDF";
/// Bumped whenever the build or the layout changes (old cache entries are then ignored).
const VERSION: u32 = 1;

impl MeshSdf {
    /// The field's bytes (deterministic: one build, one encoding).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(MAGIC);
        put_u32(&mut out, VERSION);
        put_vec3(&mut out, self.origin);
        put_vec3(&mut out, self.extent);
        put_u32(&mut out, self.band);
        put_u32(&mut out, u32::from(self.open));
        put_u32(&mut out, self.levels.len() as u32);
        for level in &self.levels {
            out.extend(level.voxel.to_le_bytes());
            for c in level.bricks.to_array() {
                put_u32(&mut out, c);
            }
            put_u32(&mut out, level.table.len() as u32);
            level.table.iter().for_each(|&e| put_u32(&mut out, e));
            put_u32(&mut out, level.data.len() as u32);
            level.data.iter().for_each(|d| out.extend(d.to_le_bytes()));
        }
        out
    }

    /// A field from [`MeshSdf::encode`]'s bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, SdfError> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err(SdfError::Decode("no CSDF header".into()));
        }
        let version = r.u32()?;
        if version != VERSION {
            return Err(SdfError::Decode(format!(
                "version {version}, not {VERSION}"
            )));
        }
        let (origin, extent, band, open) = (r.vec3()?, r.vec3()?, r.u32()?, r.u32()? != 0);
        let count = r.u32()?;
        let mut levels = Vec::new();
        for _ in 0..count {
            let voxel = r.f32()?;
            let bricks = UVec3::new(r.u32()?, r.u32()?, r.u32()?);
            let table = (0..r.u32()?)
                .map(|_| r.u32())
                .collect::<Result<Vec<_>, _>>()?;
            let data = (0..r.u32()?)
                .map(|_| r.f32())
                .collect::<Result<Vec<_>, _>>()?;
            if table.len() != (bricks.x * bricks.y * bricks.z) as usize
                || !data.len().is_multiple_of(BRICK_SAMPLES)
            {
                return Err(SdfError::Decode(
                    "a level's table or bricks don't fit".into(),
                ));
            }
            levels.push(SdfLevel {
                voxel,
                bricks,
                table,
                data,
            });
        }
        Ok(Self {
            origin,
            extent,
            band,
            open,
            levels,
        })
    }

    /// The cache key of the field of `positions` and `indices` with `settings`.
    pub fn cache_key(positions: &[[f32; 3]], indices: &[u32], settings: &SdfSettings) -> DdcKey {
        let p: Vec<u8> = positions
            .iter()
            .flatten()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        let i: Vec<u8> = indices.iter().flat_map(|c| c.to_le_bytes()).collect();
        DdcKey::of(&[
            b"concordia-sdf mesh field",
            &VERSION.to_le_bytes(),
            &settings.key_bytes(),
            &p,
            &i,
        ])
    }

    /// The field from `ddc` when it holds it, else built and stored; and whether it was cached.
    pub fn build_cached(
        ddc: &Ddc,
        positions: &[[f32; 3]],
        indices: &[u32],
        settings: &SdfSettings,
    ) -> Result<(Self, bool), SdfError> {
        let key = Self::cache_key(positions, indices, settings);
        let stored = ddc.get(&key).map_err(|e| SdfError::Cache(e.to_string()))?;
        if let Some(field) = stored.and_then(|bytes| Self::decode(&bytes).ok()) {
            return Ok((field, true));
        }
        let field = Self::build(positions, indices, settings)?;
        ddc.put(&key, &field.encode())
            .map_err(|e| SdfError::Cache(e.to_string()))?;
        Ok((field, false))
    }
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend(v.to_le_bytes());
}

fn put_vec3(out: &mut Vec<u8>, v: Vec3) {
    v.to_array()
        .iter()
        .for_each(|c| out.extend(c.to_le_bytes()));
}

/// Reads little-endian values off a byte slice.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], SdfError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len());
        let end = end.ok_or_else(|| SdfError::Decode("the bytes end early".into()))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u32(&mut self) -> Result<u32, SdfError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f32, SdfError> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn vec3(&mut self) -> Result<Vec3, SdfError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
}
