//! HEX must describe bytes in the declared encoding, or explicitly refuse a preview.
use super::*;

fn text_document(encoding: recovery::Encoding, text: &str) -> LoadedFile {
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.encoding = encoding;
    file.draft_text = Some(text.to_owned());
    file.sync_draft();
    file.clone()
}

#[test]
fn hex_encoding_eager_failure_has_no_utf8_or_stale_bytes_and_remains_modified() {
    let mut file = text_document(recovery::Encoding::Windows1252, "before");
    file.path = PathBuf::from("existing.txt");
    // Even an empty baseline must not hide an unencodable edit when bytes are cleared.
    file.saved_bytes.clear();
    file.saved_encoding = file.encoding;
    file.draft_text = Some("中文🙂".to_owned());
    file.sync_draft();
    assert!(file.bytes.is_empty());
    assert!(!file.bytes_dirty);
    assert!(
        file.hex_preview_error
            .as_deref()
            .unwrap()
            .contains("Windows-1252")
    );
    assert_eq!(file.encoding, recovery::Encoding::Windows1252);
    assert_eq!(file.draft_text.as_deref(), Some("中文🙂"));
    assert!(file.is_modified());
    file.ensure_bytes();
    assert!(file.bytes.is_empty());
    assert!(file.hex_preview_error.is_some());

    file.draft_text = Some("café".to_owned());
    file.sync_draft();
    assert_eq!(&file.bytes[..], b"caf\xe9");
    assert!(file.hex_preview_error.is_none());
}

#[test]
fn hex_encoding_lazy_failure_and_recovery_preserve_the_declared_encoding() {
    let ctx = egui::Context::default();
    let mut file = text_document(recovery::Encoding::Windows1252, &"a\n".repeat(20_000));
    file.activate_large(&ctx);
    assert!(file.editor_state.large.active);
    file.draft_text.as_mut().unwrap().push('🙂');
    file.bytes_dirty = true;
    file.ensure_bytes();
    assert!(file.bytes.is_empty());
    assert!(file.hex_preview_error.is_some());
    assert!(!file.bytes_dirty);
    // Idle frames do not repeatedly encode or substitute UTF-8 bytes.
    file.ensure_bytes();
    assert!(file.hex_preview_error.is_some());
    assert!(file.bytes.is_empty());

    file.draft_text.as_mut().unwrap().pop();
    file.bytes_dirty = true;
    file.ensure_bytes();
    assert!(file.hex_preview_error.is_none());
    assert_eq!(file.bytes, file.draft_text.as_ref().unwrap().as_bytes());
    assert_eq!(file.encoding, recovery::Encoding::Windows1252);
}

#[test]
fn hex_encoding_explicit_valid_conversion_restores_preview_without_changing_text() {
    let mut file = text_document(recovery::Encoding::Windows1252, "中文🙂");
    assert!(file.hex_preview_error.is_some());
    file.change_encoding(recovery::Encoding::Utf8Bom).unwrap();
    assert!(file.hex_preview_error.is_none());
    assert_eq!(
        &file.bytes[..],
        b"\xef\xbb\xbf\xe4\xb8\xad\xe6\x96\x87\xf0\x9f\x99\x82"
    );
    assert_eq!(file.draft_text.as_deref(), Some("中文🙂"));
}

#[test]
fn hex_encoding_failure_ui_is_localized_and_exposes_no_byte_grid_or_selection() {
    let ctx = egui::Context::default();
    let file = text_document(recovery::Encoding::Windows1252, "中文🙂");
    for lang in [Lang::ZhCn, Lang::En] {
        let mut selection = Some((0, 4));
        let mut anchor = Some(0);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    hex_view(
                        ui,
                        &file,
                        &DARK,
                        &mut selection,
                        &mut anchor,
                        &HexViewOpts {
                            font_size: 14.0,
                            upper: true,
                            dim_zero: true,
                            show_ascii: true,
                            show_invisible: false,
                        },
                        lang,
                    );
                });
            },
        );
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    Some(text.galley.text().to_owned())
                } else {
                    None
                }
            })
            .collect();
        let rendered = labels.join("\n");
        assert!(
            rendered.contains(if lang == Lang::ZhCn {
                "HEX 预览不可用"
            } else {
                "HEX preview unavailable"
            }),
            "{rendered}"
        );
        assert!(rendered.contains("Windows-1252"));
        assert!(rendered.contains(if lang == Lang::ZhCn {
            "未改用 UTF-8"
        } else {
            "no UTF-8 fallback"
        }));
        assert!(!rendered.contains("Address"));
        assert!(!rendered.contains(tr(lang).empty_file));
        assert_eq!(selection, None);
        assert_eq!(anchor, None);
        assert_eq!(file.draft_text.as_deref(), Some("中文🙂"));
    }
}

#[test]
fn hex_encoding_preview_failure_never_writes_or_changes_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("legacy.txt");
    let mut file = text_document(recovery::Encoding::Windows1252, "café");
    recovery::save_document(&mut file, &target).unwrap();
    let original = std::fs::read(&target).unwrap();
    let saved = file.saved_bytes.clone();
    file.draft_text = Some("中文🙂".to_owned());
    file.sync_draft();
    file.view = ViewMode::Hex;
    file.ensure_bytes();
    assert!(file.hex_preview_error.is_some());
    assert_eq!(std::fs::read(&target).unwrap(), original);
    assert!(recovery::save_document(&mut file, &target).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), original);
    assert_eq!(file.saved_bytes, saved);
    assert_eq!(file.encoding, recovery::Encoding::Windows1252);
    assert_eq!(file.draft_text.as_deref(), Some("中文🙂"));
    assert!(file.has_unsaved_changes());
}

#[test]
fn hex_encoding_unmodified_unknown_source_retains_original_read_only_preview() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("unknown.txt");
    let original = [0x80, 0x81, 0xff];
    std::fs::write(&target, original).unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![target.clone()]);
    let file = app.active_mut().unwrap();
    assert_eq!(file.encoding, recovery::Encoding::Lossy);
    file.ensure_bytes();
    assert_eq!(&file.bytes[..], original);
    assert!(file.hex_preview_error.is_none());
    file.draft_text.as_mut().unwrap().push('x');
    file.sync_draft();
    assert!(file.hex_preview_error.is_some());
    assert!(file.bytes.is_empty());
    assert_eq!(std::fs::read(target).unwrap(), original);
}
