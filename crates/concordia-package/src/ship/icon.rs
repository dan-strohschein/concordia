//! The game's icon: one square PNG, resized for each platform's container.

use std::io::Cursor;
use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};

use crate::error::{PackageError, io};

/// The engine's icon (own work, CC0), for games that give none.
const DEFAULT: &[u8] = include_bytes!("../../assets/icon.png");

/// The smallest side accepted.
const MINIMUM: u32 = 256;

/// The sizes a Windows executable carries.
pub(super) const WINDOWS_SIZES: [u32; 4] = [16, 32, 48, 256];

/// The `.icns` entries that hold PNGs: type and side in pixels.
const ICNS_ENTRIES: [(&[u8; 4], u32); 5] = [
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
];

/// A PNG and its side in pixels.
pub(super) type SizedPng = (u32, Vec<u8>);

/// A game's icon.
#[derive(Debug, Clone)]
pub(super) struct Icon(DynamicImage);

impl Icon {
    /// The PNG at `path`, or the engine's.
    pub(super) fn load(path: Option<&Path>) -> Result<Self, PackageError> {
        match path {
            Some(path) => {
                let bytes = std::fs::read(path).map_err(|e| io(path, e))?;
                Self::from_png(&bytes)
                    .map_err(|e| PackageError::Bundle(format!("icon {}: {e}", path.display())))
            }
            None => Self::from_png(DEFAULT).map_err(PackageError::Bundle),
        }
    }

    fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let image = image::load_from_memory_with_format(bytes, ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        let (width, height) = (image.width(), image.height());
        if width != height || width < MINIMUM {
            return Err(format!(
                "{width}x{height}: it must be square and at least {MINIMUM} pixels wide"
            ));
        }
        Ok(Self(image))
    }

    /// The icon as PNGs of `sizes`.
    pub(super) fn pngs(&self, sizes: &[u32]) -> Result<Vec<SizedPng>, PackageError> {
        sizes
            .iter()
            .map(|&side| {
                let image = self.0.resize_exact(side, side, FilterType::Lanczos3);
                let mut png = Cursor::new(Vec::new());
                DynamicImage::ImageRgba8(image.to_rgba8())
                    .write_to(&mut png, ImageFormat::Png)
                    .map_err(|e| PackageError::Bundle(format!("icon: {e}")))?;
                Ok((side, png.into_inner()))
            })
            .collect()
    }

    /// The icon as a macOS `.icns` file.
    pub(super) fn icns(&self) -> Result<Vec<u8>, PackageError> {
        let pngs = self.pngs(&ICNS_ENTRIES.map(|(_, side)| side))?;
        let mut entries = Vec::new();
        for ((kind, _), (_, png)) in ICNS_ENTRIES.iter().zip(pngs) {
            entries.extend_from_slice(*kind);
            entries.extend_from_slice(&chunk_length(png.len())?);
            entries.extend(png);
        }
        let mut out = b"icns".to_vec();
        out.extend_from_slice(&chunk_length(entries.len())?);
        out.extend(entries);
        Ok(out)
    }
}

/// An `.icns` chunk's length field: its content plus its own 8-byte header, big-endian.
fn chunk_length(content: usize) -> Result<[u8; 4], PackageError> {
    u32::try_from(content + 8)
        .map(u32::to_be_bytes)
        .map_err(|_| PackageError::Bundle("the icon is too large".into()))
}
