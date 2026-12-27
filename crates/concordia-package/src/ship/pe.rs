//! Editing a Windows executable: its icon and its subsystem. Written from Microsoft's PE format
//! documentation ("PE Format", "Icons" and `GRPICONDIR`).

use super::icon::SizedPng;

const PE32_PLUS: u16 = 0x20b;
const SECTION_HEADER: usize = 40;
const SUBSYSTEM_WINDOWS_GUI: u16 = 2;
const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;
const LANG_EN_US: u32 = 0x409;
/// Marks a resource directory entry that points at another directory.
const SUBDIRECTORY: u32 = 0x8000_0000;
/// `CNT_INITIALIZED_DATA | MEM_READ`.
const RESOURCE_FLAGS: u32 = 0x4000_0040;

// Offsets in the PE32+ optional header.
const INITIALIZED_DATA: usize = 8;
const SECTION_ALIGNMENT: usize = 32;
const FILE_ALIGNMENT: usize = 36;
const IMAGE_SIZE: usize = 56;
const HEADERS_SIZE: usize = 60;
const CHECKSUM: usize = 64;
const SUBSYSTEM: usize = 68;
const DIRECTORY_COUNT: usize = 108;
const RESOURCE_DIRECTORY: usize = 112 + 2 * 8;
const SECURITY_DIRECTORY: usize = 112 + 4 * 8;

/// A 64-bit Windows executable.
#[derive(Debug, Clone)]
pub(super) struct Executable {
    bytes: Vec<u8>,
    /// Offset of the COFF header.
    coff: usize,
    /// Offset of the optional header.
    optional: usize,
    /// Offset of the section table.
    sections: usize,
}

impl Executable {
    /// Checks `bytes` is an unsigned PE32+ file with the headers this module edits.
    pub(super) fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        let bad = |why: &str| format!("not a 64-bit Windows executable ({why})");
        if !bytes.starts_with(b"MZ") {
            return Err(bad("no MZ header"));
        }
        let pe = read_u32(&bytes, 0x3c).ok_or_else(|| bad("truncated"))? as usize;
        if bytes.get(pe..pe.saturating_add(4)) != Some(b"PE\0\0") {
            return Err(bad("no PE header"));
        }
        let coff = pe + 4;
        let optional = coff + 20;
        let size = read_u16(&bytes, coff + 16).ok_or_else(|| bad("truncated"))? as usize;
        let sections = optional + size;
        let count = read_u16(&bytes, coff + 2).ok_or_else(|| bad("truncated"))? as usize;
        if read_u16(&bytes, optional) != Some(PE32_PLUS)
            || size < SECURITY_DIRECTORY + 8
            || bytes.len() < sections + count * SECTION_HEADER
        {
            return Err(bad("unexpected headers"));
        }
        let exe = Self {
            bytes,
            coff,
            optional,
            sections,
        };
        if exe.optional_u32(DIRECTORY_COUNT) < 5 {
            return Err(bad("too few data directories"));
        }
        if exe.optional_u32(SECURITY_DIRECTORY + 4) != 0 {
            return Err("it is signed; icons go in before signing".into());
        }
        Ok(exe)
    }

    /// The edited file.
    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Makes it a windowed program, so a double-click opens no console.
    pub(super) fn set_windowed(&mut self) {
        let at = self.optional + SUBSYSTEM;
        self.bytes[at..at + 2].copy_from_slice(&SUBSYSTEM_WINDOWS_GUI.to_le_bytes());
        self.set_optional_u32(CHECKSUM, 0);
    }

    /// Whether it already has a resource section.
    pub(super) fn has_resources(&self) -> bool {
        self.optional_u32(RESOURCE_DIRECTORY + 4) != 0
    }

    /// Adds a resource section holding `pngs` as the program's icon.
    pub(super) fn add_icon(&mut self, pngs: &[SizedPng]) -> Result<(), String> {
        if self.has_resources() {
            return Err("it already has resources".into());
        }
        let too_large = |_| "it is too large for an icon section".to_owned();
        let count = usize::from(read_u16(&self.bytes, self.coff + 2).unwrap_or_default());
        let header = self.sections + count * SECTION_HEADER;
        let headers_end = self.optional_u32(HEADERS_SIZE) as usize;
        let free = self.bytes.get(header..header + SECTION_HEADER);
        if header + SECTION_HEADER > headers_end || free.is_none_or(|h| h.iter().any(|b| *b != 0)) {
            return Err("its header has no room for an icon section".into());
        }
        let section_alignment = self.optional_u32(SECTION_ALIGNMENT);
        let file_alignment = self.optional_u32(FILE_ALIGNMENT);
        if !section_alignment.is_power_of_two() || !file_alignment.is_power_of_two() {
            return Err("its alignments are invalid".into());
        }
        let address = align(self.optional_u32(IMAGE_SIZE), section_alignment)?;
        let data = icon_resources(pngs, address)?;
        let size = u32::try_from(data.len()).map_err(too_large)?;
        let raw_size = align(size, file_alignment)?;
        let raw_start = align(
            u32::try_from(self.bytes.len()).map_err(too_large)?,
            file_alignment,
        )?;
        let image_size = align(
            address.checked_add(size).ok_or("it is too large")?,
            section_alignment,
        )?;

        self.bytes.resize(raw_start as usize, 0);
        self.bytes.extend(data);
        self.bytes.resize(raw_start as usize + raw_size as usize, 0);

        let mut section = b".rsrc\0\0\0".to_vec();
        for field in [size, address, raw_size, raw_start, 0, 0, 0, RESOURCE_FLAGS] {
            section.extend(field.to_le_bytes());
        }
        self.bytes[header..header + SECTION_HEADER].copy_from_slice(&section);
        let count_at = self.coff + 2;
        self.bytes[count_at..count_at + 2].copy_from_slice(&(count as u16 + 1).to_le_bytes());
        let initialized = self.optional_u32(INITIALIZED_DATA);
        self.set_optional_u32(INITIALIZED_DATA, initialized.saturating_add(raw_size));
        self.set_optional_u32(IMAGE_SIZE, image_size);
        self.set_optional_u32(RESOURCE_DIRECTORY, address);
        self.set_optional_u32(RESOURCE_DIRECTORY + 4, size);
        self.set_optional_u32(CHECKSUM, 0);
        Ok(())
    }

    /// A field of the optional header, whose size `parse` checked.
    fn optional_u32(&self, offset: usize) -> u32 {
        read_u32(&self.bytes, self.optional + offset).unwrap_or_default()
    }

    fn set_optional_u32(&mut self, offset: usize, value: u32) {
        let at = self.optional + offset;
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
}

/// A resource section at `address` with one icon group: a directory of types, then names, then
/// languages, then the data.
fn icon_resources(pngs: &[SizedPng], address: u32) -> Result<Vec<u8>, String> {
    let count = u16::try_from(pngs.len()).map_err(|_| "too many icon sizes")?;
    let mut group = Vec::new();
    for field in [0, 1, count] {
        group.extend(field.to_le_bytes());
    }
    for (id, (side, png)) in (1u16..).zip(pngs) {
        // 0 stands for 256.
        let side = u8::try_from(side % 256).unwrap_or_default();
        group.extend([side, side, 0, 0]);
        group.extend(1u16.to_le_bytes());
        group.extend(32u16.to_le_bytes());
        let bytes = u32::try_from(png.len()).map_err(|_| "the icon is too large")?;
        group.extend(bytes.to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    let icons: Vec<(u32, &[u8])> = (1..).zip(pngs.iter().map(|(_, png)| &png[..])).collect();
    resource_section(
        &[(RT_ICON, icons), (RT_GROUP_ICON, vec![(1, &group)])],
        address,
    )
}

/// A resource type's id, and its resources by ascending id.
type ResourceType<'a> = (u32, Vec<(u32, &'a [u8])>);

/// The section for `types`, by ascending id.
fn resource_section(types: &[ResourceType<'_>], address: u32) -> Result<Vec<u8>, String> {
    let directory = |entries: usize| 16 + 8 * entries;
    let resources: Vec<&(u32, &[u8])> = types.iter().flat_map(|(_, r)| r).collect();
    // Offsets of each level, in order: types, names, languages, data entries, data.
    let names = directory(types.len());
    let languages = names + types.iter().map(|(_, r)| directory(r.len())).sum::<usize>();
    let entries = languages + resources.len() * directory(1);
    let data = entries + resources.len() * 16;

    let mut out = Vec::new();
    let mut at = names;
    push_directory(&mut out, types.len());
    for (kind, r) in types {
        push_u32s(&mut out, &[*kind, SUBDIRECTORY | at as u32]);
        at += directory(r.len());
    }
    let mut at = languages;
    for (_, r) in types {
        push_directory(&mut out, r.len());
        for (id, _) in r {
            push_u32s(&mut out, &[*id, SUBDIRECTORY | at as u32]);
            at += directory(1);
        }
    }
    for i in 0..resources.len() {
        push_directory(&mut out, 1);
        push_u32s(&mut out, &[LANG_EN_US, (entries + i * 16) as u32]);
    }
    let mut at = data;
    for (_, bytes) in &resources {
        let start = u32::try_from(at)
            .ok()
            .and_then(|a| a.checked_add(address))
            .ok_or("the icon is too large")?;
        push_u32s(&mut out, &[start, bytes.len() as u32, 0, 0]);
        at += bytes.len().next_multiple_of(8);
    }
    for (_, bytes) in &resources {
        out.extend_from_slice(bytes);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    Ok(out)
}

/// A resource directory header with `entries` entries by id.
fn push_directory(out: &mut Vec<u8>, entries: usize) {
    out.extend([0; 14]);
    out.extend((entries as u16).to_le_bytes());
}

fn push_u32s(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn align(value: u32, to: u32) -> Result<u32, String> {
    value
        .checked_next_multiple_of(to)
        .ok_or_else(|| "it is too large".to_owned())
}

pub(super) fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(field.try_into().ok()?))
}

pub(super) fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(field.try_into().ok()?))
}
