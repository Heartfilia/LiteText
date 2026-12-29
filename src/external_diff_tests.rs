use super::*;

pub(super) fn app(dir: &std::path::Path) -> LiteTextApp {
    LiteTextApp {
        recovery_path_override: Some(dir.join("session.json")),
        lang: Lang::En,
        ..Default::default()
    }
}

pub(super) fn poll(app: &mut LiteTextApp) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.external_diff.pending.is_some() {
        app.external_diff.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "external comparison timed out"
        );
        std::thread::yield_now();
    }
}

pub(super) fn draw(app: &mut LiteTextApp, ctx: &egui::Context, pal: &Palette) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        },
        |ctx| app.external_diff_window(ctx, pal),
    )
}

#[test]
fn dirty_markdown_preview_is_read_only_and_keeps_exact_file_and_selection_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("document.md");
    std::fs::write(&path, "# title\nbase\nunchanged\n").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 8..12, "local".into());
    app.active_mut().unwrap().markdown_mode = crate::markdown::Mode::Live;
    std::fs::write(&path, "# title\ndisk\nunchanged\nextra\n").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    app.active_mut().unwrap().disk.notice_dismissed = true;
    app.selection = Some((2, 4));
    app.focus_editor = None;
    let id = app.active_id.unwrap();
    let before = app.active().unwrap().clone();
    let selection = app.selection;
    app.open_external_diff(&ctx, id);
    assert!(app.shortcuts_blocked());
    assert!(app.status_controls_blocked());
    poll(&mut app);
    assert!(
        app.external_diff.error.is_none(),
        "{:?}",
        app.external_diff.error
    );
    let Content::Lines(diff) = &app.external_diff.snapshot.as_ref().unwrap().content else {
        panic!("expected line diff")
    };
    assert!(diff.left.iter().any(|line| line == "local"));
    assert!(diff.right.iter().any(|line| line == "disk"));
    assert!(
        diff.rows
            .iter()
            .any(|row| row.changed && row.right.is_some())
    );
    for lang in [Lang::En, Lang::ZhCn] {
        app.lang = lang;
        for pal in [&crate::DARK, &crate::LIGHT] {
            assert!(!draw(&mut app, &ctx, pal).shapes.is_empty());
        }
    }
    let after = app.active().unwrap();
    assert_eq!(after.draft_text, before.draft_text);
    assert_eq!(after.bytes, before.bytes);
    assert_eq!(after.saved_bytes, before.saved_bytes);
    assert_eq!(after.content_revision, before.content_revision);
    assert_eq!(after.saved_generation, before.saved_generation);
    assert_eq!(
        after.editor_state.large.revision,
        before.editor_state.large.revision
    );
    assert_eq!(after.editor_state.cursor, before.editor_state.cursor);
    assert_eq!(
        after.editor_state.pending_selection,
        before.editor_state.pending_selection
    );
    assert_eq!(after.path, before.path);
    assert_eq!(after.encoding, before.encoding);
    assert_eq!(after.markdown_mode, before.markdown_mode);
    assert_eq!(after.disk.pending, before.disk.pending);
    assert_eq!(after.disk.retained, before.disk.retained);
    assert_eq!(after.disk.notice_dismissed, before.disk.notice_dismissed);
    assert_eq!(app.selection, selection);
    assert_eq!(app.active_id, Some(id));
    assert!(app.focus_editor.is_none());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# title\ndisk\nunchanged\nextra\n"
    );
    app.external_diff.close();
    assert!(!app.shortcuts_blocked());
    assert!(!app.status_controls_blocked());
}

#[test]
fn snapshots_are_explicit_and_refresh_does_not_accept_the_disk_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "base").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    std::fs::write(&path, "disk v1").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    linkage::retain(app.active_mut().unwrap());
    app.open_external_diff(&ctx, id);
    poll(&mut app);
    crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..4, "local v2".into());
    std::fs::write(&path, "disk v2").unwrap();
    let Content::Lines(diff) = &app.external_diff.snapshot.as_ref().unwrap().content else {
        panic!()
    };
    assert_eq!(diff.left, ["base"]);
    assert_eq!(diff.right, ["disk v1"]);
    app.refresh_external_diff(&ctx);
    poll(&mut app);
    let Content::Lines(diff) = &app.external_diff.snapshot.as_ref().unwrap().content else {
        panic!()
    };
    assert_eq!(diff.left, ["local v2"]);
    assert_eq!(diff.right, ["disk v2"]);
    assert_eq!(&app.active().unwrap().saved_bytes[..], b"base");
    assert!(app.active().unwrap().disk.retained);
    assert_eq!(
        app.active().unwrap().disk.pending,
        Some(linkage::External::Changed)
    );
}

#[test]
fn unsaved_output_encoding_conversion_does_not_change_disk_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "中文 original").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    let ctx = egui::Context::default();
    for target in [
        crate::recovery::Encoding::Gbk,
        crate::recovery::Encoding::Utf16Le,
    ] {
        app.active_mut().unwrap().encoding = target;
        std::fs::write(&path, "中文 external").unwrap();
        app.open_external_diff(&ctx, id);
        poll(&mut app);
        let Content::Lines(diff) = &app.external_diff.snapshot.as_ref().unwrap().content else {
            panic!("disk should use saved UTF8, not unsaved output encoding")
        };
        assert_eq!(diff.left, ["中文 original"]);
        assert_eq!(diff.right, ["中文 external"]);
        assert_eq!(app.active().unwrap().encoding, target);
        assert_eq!(
            app.active().unwrap().saved_encoding,
            crate::recovery::Encoding::Utf8
        );
        assert_eq!(
            app.active().unwrap().saved_bytes,
            "中文 original".as_bytes()
        );
    }
}

#[test]
fn oversized_and_binary_working_copies_have_summaries_not_fake_equality() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "small").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    for text in [
        "x".repeat(external_diff_read::MAX_BYTES + 1),
        "\n".repeat(external_diff_read::MAX_LINES),
    ] {
        app.active_mut().unwrap().draft_text = Some(text);
        assert!(matches!(
            WorkingCopy::capture(app.active().unwrap()),
            WorkingCopy::Summary { .. }
        ));
        app.open_external_diff(&ctx, id);
        poll(&mut app);
        assert!(matches!(
            app.external_diff.snapshot.as_ref().unwrap().content,
            Content::Summary(_)
        ));
    }
    app.active_mut().unwrap().draft_text = None;
    app.active_mut().unwrap().is_binary = true;
    app.open_external_diff(&ctx, id);
    poll(&mut app);
    assert!(matches!(
        app.external_diff.snapshot.as_ref().unwrap().content,
        Content::Summary(_)
    ));
}

#[test]
fn missing_disk_failure_preserves_previous_snapshot_and_closed_or_reassociated_tabs_are_safe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "base").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    app.open_external_diff(&ctx, id);
    poll(&mut app);
    let resolved = linkage::resolved(&path);
    assert_eq!(app.active().unwrap().path, resolved);
    // This path belongs to the fresh TempDir above, not a user file.
    std::fs::remove_file(&path).unwrap();
    app.refresh_external_diff(&ctx);
    poll(&mut app);
    assert!(app.external_diff.error.is_some());
    assert!(app.external_diff.snapshot.is_some());
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("base"));
    assert_eq!(&app.active().unwrap().saved_bytes[..], b"base");
    app.active_mut().unwrap().path = dir.path().join("new.txt");
    app.refresh_external_diff(&ctx);
    assert!(app.external_diff.pending.is_none());
    assert!(
        app.external_diff
            .error
            .as_ref()
            .unwrap()
            .contains("association changed")
    );
    app.files.clear();
    app.refresh_external_diff(&ctx);
    assert!(
        app.external_diff
            .error
            .as_ref()
            .unwrap()
            .contains("tab closed")
    );
}

pub(super) fn click(app: &mut LiteTextApp, ctx: &egui::Context, rect: egui::Rect, notify: bool) {
    for pressed in [true, false] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events: vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                if notify {
                    app.external_file_notifications(ctx);
                } else {
                    app.external_diff_window(ctx, &crate::DARK);
                }
            },
        );
    }
}

#[test]
fn notification_button_opens_preview_and_change_navigation_wraps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "old one\nsame\nold two").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    std::fs::write(&path, "new one\nsame\nnew two").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    linkage::retain(app.active_mut().unwrap());
    app.active_mut().unwrap().disk.notice_dismissed = false;
    for _ in 0..3 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                ..Default::default()
            },
            |ctx| app.external_file_notifications(ctx),
        );
    }
    let button = ctx
        .data(|data| data.get_temp::<egui::Rect>(egui::Id::new("external_file_diff_button")))
        .unwrap();
    click(&mut app, &ctx, button, true);
    assert!(app.external_diff.open);
    poll(&mut app);
    for _ in 0..3 {
        let _ = draw(&mut app, &ctx, &crate::DARK);
    }
    let Content::Lines(diff) = &app.external_diff.snapshot.as_ref().unwrap().content else {
        panic!()
    };
    assert_eq!(diff.changes.len(), 2);
    for (button, expected) in [
        ("external_diff_next", 1),
        ("external_diff_next", 0),
        ("external_diff_previous", 1),
    ] {
        let rect = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::new(button)))
            .unwrap();
        click(&mut app, &ctx, rect, false);
        assert_eq!(app.external_diff.current, expected);
    }
    assert_eq!(&app.active().unwrap().saved_bytes[..], b"old one\nsame\nold two");
}

#[test]
fn very_long_lines_keep_both_panes_visible_in_the_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    let text = format!("{}\nshort", "中".repeat(4096));
    std::fs::write(&path, &text).unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    app.open_external_diff(&ctx, id);
    poll(&mut app);
    app.external_diff.scroll_to = Some(0);
    for _ in 0..3 {
        let _ = draw(&mut app, &ctx, &crate::DARK);
    }
    let cells: Vec<_> = (0..3)
        .map(|side| {
            ctx.data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::new(("external_diff_cell", side)))
            })
            .unwrap()
        })
        .collect();
    assert!(cells[0].min.x >= 0.0);
    assert!(cells[0].max.x <= cells[1].min.x);
    assert!(cells[1].max.x <= cells[2].min.x);
    assert!(
        cells[2].max.x <= 1200.0,
        "right pane must not be pushed offscreen by a long line"
    );
    assert!(cells.iter().all(|cell| cell.width() > 100.0));
}

#[test]
fn display_reveals_cr_tabs_and_truncation_without_splitting_unicode() {
    assert_eq!(display_line("same\r"), "same\\r");
    assert_eq!(display_line("a\tb"), "a\\tb");
    assert_eq!(display_line("a\u{1b}"), "a\\u{1b}");
    assert_eq!(display_line(&"中".repeat(2048)), "中".repeat(2048));
    assert_eq!(
        display_line(&"中".repeat(2049)),
        format!("{}…", "中".repeat(2048))
    );
}

#[test]
fn closing_cancels_pending_and_reopening_cannot_publish_an_old_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "base").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    let ctx = egui::Context::default();
    app.open_external_diff(&ctx, id);
    let cancel = app.external_diff.pending.as_ref().unwrap().cancel.clone();
    app.external_diff.close();
    assert!(cancel.load(Ordering::Relaxed));
    assert!(app.external_diff.pending.is_none());
    std::fs::write(&path, "new disk").unwrap();
    app.open_external_diff(&ctx, id);
    poll(&mut app);
    let Content::Lines(diff) = &app.external_diff.snapshot.as_ref().unwrap().content else {
        panic!()
    };
    assert_eq!(diff.right, ["new disk"]);
}
