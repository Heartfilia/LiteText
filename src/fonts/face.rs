//! egui 0.31 copies owned font buffers into ab_glyph on every atlas rebuild.
//! Keep one immutable copy per fixed system fallback. Installed choices and
//! font-list previews stay out of this process-lifetime cache.
use super::{u16be, u32be};
use eframe::egui::FontData;
use std::{
    borrow::Cow,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::OnceLock,
};

#[cfg(test)]
mod tests;

pub(crate) type Slot = OnceLock<Option<FontData>>;

pub(crate) fn shared(
    slot: &'static Slot,
    load: impl FnOnce() -> Option<FontData>,
) -> Option<FontData> {
    let source = slot.get_or_init(load).as_ref()?;
    Some(FontData {
        font: Cow::Borrowed(source.font.as_ref()),
        index: source.index,
        tweak: source.tweak,
    })
}

/// Load a single face, retaining the original collection index only when
/// the collection layout requires the old whole-file loading path.
pub(crate) fn read(path: &Path, index: u32) -> Option<FontData> {
    let mut file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mut header = [0; 12];
    file.read_exact(&mut header).ok()?;
    if &header[..4] == b"ttcf" {
        let count = u32be(&header, 8)?;
        let directory_end = 12 + 4 * u64::from(count);
        if index >= count || directory_end > metadata.len() {
            return None;
        }
        file.seek(SeekFrom::Start(12 + 4 * u64::from(index))).ok()?;
        let mut offset = [0; 4];
        file.read_exact(&mut offset).ok()?;
        let offset = u64::from(u32::from_be_bytes(offset));
        if offset < directory_end {
            return None;
        }
        if let Some(bytes) = extract(&mut file, offset, metadata.len())
            && ab_glyph::FontRef::try_from_slice(&bytes).is_ok()
        {
            return Some(FontData::from_owned(bytes));
        }
    } else if index != 0 {
        return None;
    }
    // Bound whole-file reads even for broken collections. Larger collections
    // remain usable when the selected face fits the extraction budget.
    const FULL_FILE_LIMIT: u64 = 128 * 1024 * 1024;
    if metadata.len() > FULL_FILE_LIMIT {
        return None;
    }
    file.rewind().ok()?;
    let mut bytes = vec![0; metadata.len() as usize];
    file.read_exact(&mut bytes).ok()?;
    ab_glyph::FontRef::try_from_slice_and_index(&bytes, index).ok()?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    Some(data)
}

/// TTC table offsets are absolute. Preserve every table and its order,
/// rebasing the selected directory only. This buffer is never exported.
fn extract(file: &mut File, offset: u64, length: u64) -> Option<Vec<u8>> {
    const LIMIT: usize = 32 * 1024 * 1024;
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut header = [0; 12];
    file.read_exact(&mut header).ok()?;
    if !matches!(&header[..4], b"OTTO" | b"\0\x01\0\0" | b"true") {
        return None;
    }
    let count = usize::from(u16be(&header, 4)?);
    if !(1..=128).contains(&count) {
        return None;
    }
    let mut records = vec![0; count * 16];
    file.read_exact(&mut records).ok()?;
    let directory = header.len() + records.len();
    let mut total = directory;
    for record in records.as_chunks::<16>().0 {
        let original = u32be(record, 8)?;
        let size = u32be(record, 12)?;
        if u64::from(original) + u64::from(size) > length {
            return None;
        }
        total = total.next_multiple_of(4).checked_add(size as usize)?;
        if total > LIMIT {
            return None;
        }
    }
    // One exact allocation. Filling the largest table via a temporary Vec
    // or repeatedly growing the destination can double the retained capacity.
    let mut bytes = vec![0; total];
    bytes[..12].copy_from_slice(&header);
    bytes[12..directory].copy_from_slice(&records);
    let mut end = directory;
    for (i, record) in records.as_chunks::<16>().0.iter().enumerate() {
        let dest = end.next_multiple_of(4);
        let field = 12 + i * 16 + 8;
        bytes[field..field + 4].copy_from_slice(&(dest as u32).to_be_bytes());
        end = dest + u32be(record, 12)? as usize;
        file.seek(SeekFrom::Start(u64::from(u32be(record, 8)?)))
            .ok()?;
        file.read_exact(&mut bytes[dest..end]).ok()?;
    }
    Some(bytes)
}
