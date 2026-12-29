use super::*;
use crate::fonts::{Choice, Previews, installed_face};
use eframe::egui;
use std::{fs, sync::Arc};

// Assemble two bundled OFL faces into a collection in a temporary directory.
// They have different advances, making accidental selection of face 0 visible.
fn collection() -> Vec<u8> {
    let mut bytes = b"ttcf\x00\x01\x00\x00\x00\x00\x00\x02".to_vec();
    bytes.resize(20, 0);
    for (i, font) in [
        include_bytes!("../../../assets/fonts/reading/Inter-Regular.ttf").as_slice(),
        include_bytes!("../../../assets/fonts/reading/JetBrainsMono-Regular.ttf").as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        let base = bytes.len().next_multiple_of(4);
        bytes.resize(base, 0);
        bytes[12 + 4 * i..16 + 4 * i].copy_from_slice(&(base as u32).to_be_bytes());
        bytes.extend_from_slice(font);
        for table in 0..usize::from(u16be(font, 4).unwrap()) {
            let field = 20 + table * 16;
            let offset = u32be(font, field).unwrap() + base as u32;
            bytes[base + field..base + field + 4].copy_from_slice(&offset.to_be_bytes());
        }
    }
    bytes
}

fn render(
    data: &Arc<FontData>,
    scale: f32,
    sample: &str,
) -> (Arc<egui::Galley>, egui::epaint::FontImage) {
    let mut defs = egui::FontDefinitions::empty();
    defs.font_data.insert("face".into(), data.clone());
    defs.families
        .insert(egui::FontFamily::Proportional, vec!["face".into()]);
    let fonts = egui::text::Fonts::new(scale, 2048, defs);
    let galley = fonts.layout(
        sample.to_owned(),
        egui::FontId::proportional(16.),
        egui::Color32::WHITE,
        96.,
    );
    (galley, fonts.image())
}

fn check_rendering(whole: FontData, face: &FontData, sample: &str) {
    assert_eq!(face.index, 0);
    assert!(face.font.len() < whole.font.len());
    let whole = Arc::new(whole);
    let face = Arc::new(face.clone());
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let (layout, pixels) = render(&whole, scale, sample);
        let (compact_layout, compact_pixels) = render(&face, scale, sample);
        assert!(layout.rows.len() > 1);
        assert!(layout == compact_layout, "layout changed at {scale}x");
        assert!(pixels == compact_pixels, "glyphs changed at {scale}x");
    }
}

#[test]
fn collection_indices_preserve_layout_and_do_not_share_the_wrong_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("faces.ttc");
    let bytes = collection();
    fs::write(&path, &bytes).unwrap();
    let mut previews = Previews::default();
    let mut original = FontData::from_owned(bytes);
    for index in [0, 1] {
        original.index = index;
        let choice = Choice {
            family: "fixture".into(),
            path: path.clone(),
            index,
        };
        assert_eq!(installed_face(&choice, true).is_some(), index == 1);
        let face = installed_face(&choice, false).unwrap();
        check_rendering(original.clone(), &face, "Wii ff AV 0123\n09 ABCDEF 123456");
        let preview = previews.preview_face(&path, index).unwrap();
        assert_eq!(*preview, face);
        assert!(Arc::ptr_eq(
            &preview,
            &previews.preview_face(&path, index).unwrap()
        ));
    }
    assert_eq!(previews.files.len(), 2);
    let weak = Arc::downgrade(&previews.files[0].2);
    previews.clear();
    assert!(weak.upgrade().is_none());
    assert!(read(&path, 2).is_none());
    assert!(read(&path, u32::MAX).is_none());
    assert_eq!(fs::read(path).unwrap(), original.font.as_ref());
}

#[test]
fn preview_cache_evicts_by_byte_budget_and_entry_count() {
    let dir = tempfile::tempdir().unwrap();
    let mut previews = Previews::default();
    let large = Arc::new(FontData::from_owned(vec![0; 32 * 1024 * 1024]));
    let weak = Arc::downgrade(&large);
    previews.files.push((dir.path().join("old"), 0, large));
    let bytes = collection();
    for i in 0..5 {
        let path = dir.path().join(format!("{i}.ttc"));
        fs::write(&path, &bytes).unwrap();
        previews.preview_face(&path, 0).unwrap();
        assert!(weak.upgrade().is_none());
        assert_eq!(previews.files.len(), (i + 1).min(4));
    }
}

#[test]
fn truncated_directories_and_overflowing_table_ranges_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invalid.ttc");
    let mut bytes = collection();
    for len in [0, 11, 12, 19, 22, 42] {
        fs::write(&path, &bytes[..len]).unwrap();
        assert!(read(&path, 0).is_none());
    }
    let base = u32be(&bytes, 16).unwrap() as usize;
    bytes[base + 20..base + 28].fill(0xff);
    fs::write(&path, &bytes).unwrap();
    assert!(
        extract(
            &mut File::open(&path).unwrap(),
            base as u64,
            bytes.len() as u64
        )
        .is_none()
    );
    assert!(read(&path, 0).is_some());
    bytes[16..20].copy_from_slice(&8_u32.to_be_bytes());
    fs::write(&path, &bytes).unwrap();
    assert!(read(&path, 1).is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn workspace_pingfang_matches_the_original_regular_face_across_dpi() {
    let Some((path, index)) = crate::fonts::pingfang::regular_source() else {
        return;
    };
    let mut original = FontData::from_owned(fs::read(path).unwrap());
    original.index = index;
    crate::patch_cjk_line_gap(original.font.to_mut(), index);
    let selected = crate::fonts::workspace_cjk().unwrap();
    check_rendering(
        original,
        &selected,
        "默认字形：H0中 123\n中文输入法，标点。状态：已完成",
    );
}

#[cfg(target_os = "macos")]
#[test]
fn regular_and_bold_cjk_match_the_original_collection_across_dpi() {
    use ab_glyph::Font;
    let path = Path::new("/System/Library/Fonts/Hiragino Sans GB.ttc");
    if !path.is_file() {
        return;
    }
    let defs = crate::build_font_definitions();
    // Face numbering differs across macOS releases. Compare against the
    // first Chinese semibold or heavier face from this system collection.
    let bold = crate::fonts::families_in_file(path)
        .into_iter()
        .find_map(|(_, i, offset, _)| {
            let (start, _) = crate::fonts::table_range(path, offset, b"OS/2")?;
            let weight = u16be(&crate::fonts::read_at(path, start, 6)?, 4)?;
            (weight >= 600 && crate::fonts::chinese_at(path, offset)).then_some(("strong-cjk", i))
        });
    for (key, index) in [("cjk", 0)].into_iter().chain(bold) {
        let mut original = FontData::from_owned(fs::read(path).unwrap());
        original.index = index;
        crate::patch_cjk_line_gap(original.font.to_mut(), index);
        let face = &defs.font_data[key];
        let font = ab_glyph::FontRef::try_from_slice(&face.font).unwrap();
        assert!(
            crate::fonts::CHINESE_SAMPLE
                .iter()
                .all(|c| font.glyph_id(*c).0 != 0)
        );
        check_rendering(
            original,
            face,
            "中文输入：H0中 123\n汉字 混排 Aa 订单，状态。",
        );
    }
}
