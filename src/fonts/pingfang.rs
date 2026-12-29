//! Resolve the regular Simplified Chinese face without loading every weight
//! and locale in the macOS collection.
use super::{families_in_file, read_at, table_range, u16be};
use ab_glyph::Font;
use eframe::egui;
use std::{fs, path::PathBuf};

fn locate() -> Option<PathBuf> {
    let direct = PathBuf::from("/System/Library/Fonts/PingFang.ttc");
    if direct.is_file() {
        return Some(direct);
    }
    // System font assets live under a versioned directory and opaque ID.
    for group in fs::read_dir("/System/Library/AssetsV2").ok()?.flatten() {
        if !group
            .file_name()
            .to_string_lossy()
            .starts_with("com_apple_MobileAsset_Font")
        {
            continue;
        }
        let Ok(assets) = fs::read_dir(group.path()) else {
            continue;
        };
        if let Some(path) = assets
            .flatten()
            .map(|a| a.path().join("AssetData/PingFang.ttc"))
            .find(|p| p.is_file())
        {
            return Some(path);
        }
    }
    None
}

pub(super) fn regular_source() -> Option<(PathBuf, u32)> {
    let path = locate()?;
    let (_, index, _, _) = families_in_file(&path)
        .into_iter()
        .find(|(family, _, at, _)| {
            family == "PingFang SC"
                && table_range(&path, *at, b"OS/2")
                    .and_then(|(start, _)| read_at(&path, start, 6))
                    .and_then(|b| u16be(&b, 4))
                    == Some(400)
        })?;
    Some((path, index))
}

pub(super) fn regular() -> Option<egui::FontData> {
    let (path, index) = regular_source()?;
    let mut data = super::face::read(&path, index)?;
    crate::patch_cjk_line_gap(data.font.to_mut(), data.index);
    let font = ab_glyph::FontRef::try_from_slice_and_index(&data.font, data.index).ok()?;
    super::CHINESE_SAMPLE
        .iter()
        .all(|&c| font.glyph_id(c).0 != 0)
        .then_some(data)
}

#[test]
fn loads_regular_face_if_the_system_collection_is_available() {
    if locate().is_some() {
        let face = regular().expect("regular PingFang SC face");
        assert!(face.font.len() <= 32 * 1024 * 1024);
    }
}
