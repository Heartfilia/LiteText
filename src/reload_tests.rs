use super::*;

fn poll(app: &mut LiteTextApp, ctx: &egui::Context) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let _ = ctx.run(Default::default(), |ctx| app.reload_dialog(ctx));
        if app
            .reload_task
            .as_ref()
            .is_none_or(|task| task.receiver.is_none())
        {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let task = app.reload_task.as_ref().unwrap();
            panic!(
                "reload timed out: phase={}, bytes={}/{}",
                task.phase.load(Ordering::Relaxed),
                task.progress.load(Ordering::Relaxed),
                task.total.load(Ordering::Relaxed),
            );
        }
        std::thread::yield_now();
    }
}

fn app(dir: &std::path::Path) -> LiteTextApp {
    LiteTextApp {
        recovery_path_override: Some(dir.join("session.json")),
        ..Default::default()
    }
}

#[test]
fn unavailable_pin_manual_retry_detects_empty_binary_and_bom_and_respects_close() {
    let ctx = egui::Context::default();
    for bytes in [&b""[..], b"a\0b", b"\xef\xbb\xbfbody", b"caf\xe9"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("removable.txt");
        std::fs::write(&path, "clean").unwrap();
        let mut initial = app(dir.path());
        initial.open_paths(vec![path.clone()]);
        initial.active_mut().unwrap().pinned = true;
        if !bytes.starts_with(b"\xef") {
            let file = initial.active_mut().unwrap();
            file.encoding = recovery::Encoding::Windows1252;
            file.saved_encoding = file.encoding;
        }
        initial.write_recovery().unwrap();
        drop(initial);
        std::fs::remove_file(&path).unwrap();
        let mut restored = app(dir.path());
        restored.restore_session();
        let id = restored.active_id.unwrap();
        restored.request_external_reload(id, false);
        poll(&mut restored, &ctx);
        assert!(restored.active().unwrap().disk.reload_error.is_some());
        assert!(!restored.active().unwrap().has_unsaved_changes());
        std::fs::write(&path, bytes).unwrap();
        restored.request_reload(id, true);
        restored.request_reload(id, true);
        poll(&mut restored, &ctx);
        assert!(restored.reload_task.is_none());
        let file = restored.active().unwrap();
        assert!(file.disk.unavailable.is_none() && file.pinned);
        assert_eq!(file.bytes.as_ref(), bytes);
        if bytes.contains(&0) {
            assert!(file.is_binary && file.draft_text.is_none());
            assert!(file.view == crate::ViewMode::Hex);
        } else if bytes.is_empty() {
            assert_eq!(file.draft_text.as_deref(), Some(""));
        } else if bytes.ends_with(b"\xe9") {
            assert_eq!(file.encoding, recovery::Encoding::Windows1252);
            assert_eq!(file.draft_text.as_deref(), Some("café"));
        } else {
            assert_eq!(file.encoding, recovery::Encoding::Utf8Bom);
            assert_eq!(file.draft_text.as_deref(), Some("body"));
        }
        drop(restored);
        std::fs::remove_file(&path).unwrap();
        let mut closing = app(dir.path());
        closing.restore_session();
        closing.toggle_pin(id);
        std::fs::write(&path, bytes).unwrap();
        closing.request_external_reload(id, false);
        closing.close_tab(id);
        poll(&mut closing, &ctx);
        assert!(closing.files.is_empty());
        closing.write_recovery().unwrap();
        let mut next = app(dir.path());
        next.restore_session();
        assert!(next.files.is_empty());
    }
}

#[test]
fn reload_confirmation_ui_cancel_and_confirm_are_transactional() {
    for confirm in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        std::fs::write(&path, "original").unwrap();
        let mut app = app(dir.path());
        app.lang = Lang::En;
        app.open_paths(vec![path.clone()]);
        let ctx = egui::Context::default();
        let id = app.active_id.unwrap();
        crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "edited ".into());
        std::fs::write(&path, "latest").unwrap();
        app.request_reload(id, false);
        let cancelled = app.reload_task.as_ref().unwrap().cancel.clone();
        let mut position = None;
        for frame in 0..4 {
            let events = if frame >= 2 {
                let pos = position.unwrap();
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: Default::default(),
                    },
                ]
            } else {
                vec![]
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.reload_dialog(ctx),
            );
            if frame == 1 {
                position = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text)
                        if text.galley.text()
                            == if confirm {
                                "Reload"
                            } else {
                                crate::tr(app.lang).cancel
                            } =>
                    {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                });
                assert!(position.is_some());
            }
        }
        if confirm {
            poll(&mut app, &ctx);
        }
        assert!(app.reload_task.is_none());
        assert!(cancelled.load(Ordering::Relaxed));
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(if confirm { "latest" } else { "edited original" })
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "latest");
    }
}

#[test]
fn reload_confirmation_cancel_and_failure_preserve_content_history_and_association() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "original\r\n").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    let original_path = app.active().unwrap().path.clone();
    crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "edited ".into());
    let original = app.active().unwrap().draft_text.clone();
    app.request_reload(id, false);
    assert!(app.reload_task.as_ref().unwrap().confirm);
    assert!(app.reload_task.as_ref().unwrap().receiver.is_none());
    assert_eq!(app.active().unwrap().draft_text, original);
    app.reload_task = None;
    std::fs::remove_file(&path).unwrap();
    app.request_reload(id, false);
    app.begin_reload();
    poll(&mut app, &ctx);
    assert!(app.reload_task.as_ref().unwrap().error.is_some());
    assert_eq!(app.active().unwrap().draft_text, original);
    assert_eq!(app.active().unwrap().path, original_path);
    let native = egui::TextEdit::load_state(&ctx, egui::Id::new("draft_editor").with(id)).unwrap();
    assert!(native.undoer().has_undo(&(
        native.cursor.char_range().unwrap_or_default(),
        original.unwrap()
    )));
}

#[test]
fn background_reload_preserves_read_encoding_preferences_and_line_without_stealing_focus() {
    for large in [false, true] {
        // Keep Chinese text around the cursor and at EOF. ASCII filler exercises
        // the same 50k-line index without benchmarking the debug GBK encoder.
        let document = |line: &str, count: usize| {
            let mut text = line.repeat(count);
            if large {
                text.push_str(&"content\r\n".repeat(50_000 - count - 1));
                text.push_str(line);
            }
            text
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gbk.txt");
        let encoding = recovery::Encoding::Gbk;
        let original = document("中文\r\n", 3);
        std::fs::write(&path, encoding.encode(&original).unwrap()).unwrap();
        let mut app = app(dir.path());
        app.queue_open(vec![path.clone()]);
        // For this test the existing document is explicitly decoded by the shared loader.
        app.cancel_open();
        let mut loaded = background_io::load_with_encoding(
            &path,
            &AtomicBool::new(false),
            &AtomicU64::new(0),
            &AtomicU64::new(0),
            Some(encoding),
        )
        .unwrap();
        assert_eq!(loaded.editor_state.large.active, large);
        loaded.id = 1;
        loaded.pinned = true;
        loaded.editor_state.cursor_line = 2;
        loaded.editor_state.tools.wrap = true;
        loaded.editor_state.tools.whitespace = true;
        loaded.language_override = Some("Plain Text".into());
        app.files.push(loaded);
        app.active_id = Some(1);
        app.next_file_id = 2;
        // An unsaved save-encoding choice must not change the read encoding.
        app.active_mut()
            .unwrap()
            .change_encoding(recovery::Encoding::Utf8)
            .unwrap();
        let updated = document("新内容\r\n", 4);
        std::fs::write(&path, encoding.encode(&updated).unwrap()).unwrap();
        app.request_reload(1, true);
        app.new_document();
        let selected = app.active_id;
        let ctx = egui::Context::default();
        poll(&mut app, &ctx);
        assert!(app.reload_task.is_none());
        assert_eq!(app.active_id, selected);
        let file = &app.files[0];
        assert_eq!(file.editor_state.large.active, large);
        assert_eq!(file.encoding, encoding);
        assert_eq!(file.saved_encoding, encoding);
        assert_eq!(file.draft_text.as_deref(), Some(updated.as_str()));
        assert!(file.editor_state.tools.wrap && file.editor_state.tools.whitespace);
        assert_eq!(file.language_override.as_deref(), Some("Plain Text"));
        assert_eq!(file.editor_state.pending_selection, Some(10..10));
        assert!(!file.is_modified());
        assert_eq!(file.id, 1);
        assert!(file.pinned);
        assert!(
            !egui::TextEdit::load_state(&ctx, egui::Id::new("draft_editor").with(1))
                .unwrap()
                .undoer()
                .has_undo(&(egui::text::CCursorRange::default(), updated))
        );
    }
}

#[test]
fn markdown_reload_preserves_tab_mode_and_rebuilds_rendered_content() {
    use crate::markdown::Mode;

    for background in [false, true] {
        for mode in [Mode::Source, Mode::Live, Mode::Split] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("document.md");
            std::fs::write(&path, "# Original heading\n\nOriginal paragraph.\n").unwrap();
            let mut app = app(dir.path());
            // The current tab mode, not the global new-file preference, wins.
            app.markdown_mode = Mode::Source;
            app.open_paths(vec![path.clone()]);
            app.active_mut().unwrap().markdown_mode = mode;
            let id = app.active_id.unwrap();
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let render = |app: &mut LiteTextApp| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1000.0, 700.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            crate::draft_editor(
                                ui,
                                app.active_mut().unwrap(),
                                &crate::DARK,
                                false,
                                Lang::En,
                            );
                        });
                    },
                )
            };
            let _ = render(&mut app);
            for heading in ["Updated heading", "Updated again"] {
                let updated = format!("# {heading}\n\nExternally saved **content**.\n");
                // These source-relative transient actions must not be carried
                // into the new document alongside its presentation settings.
                app.active_mut().unwrap().markdown.paste_at = Some(1);
                app.active_mut().unwrap().markdown.toc_target = Some(1);
                app.active_mut().unwrap().markdown.split_offset = 42.0;
                std::fs::write(&path, &updated).unwrap();
                if background {
                    linkage::check(app.active_mut().unwrap(), true);
                    let _ = ctx.run(Default::default(), |ctx| {
                        app.external_file_notifications(ctx)
                    });
                } else {
                    app.request_reload(id, true);
                }
                assert!(app.reload_task.is_some());
                poll(&mut app, &ctx);
                assert!(app.reload_task.is_none());
                let file = app.active().unwrap();
                assert_eq!(file.markdown_mode, mode, "background={background}");
                assert_eq!(file.markdown.split_offset, 42.0);
                assert!(file.markdown.paste_at.is_none());
                assert!(file.markdown.toc_target.is_none());
                assert_eq!(file.draft_text.as_deref(), Some(updated.as_str()));
                let output = render(&mut app);
                if mode != Mode::Source {
                    assert!(
                        output.shapes.iter().any(|shape| matches!(
                            &shape.shape,
                            egui::Shape::Text(text) if text.galley.text() == heading
                        )),
                        "the latest heading must be rendered, not shown as raw Markdown"
                    );
                }
                assert_eq!(app.active().unwrap().markdown_mode, mode);
                assert_eq!(
                    app.active().unwrap().draft_text.as_deref(),
                    Some(updated.as_str())
                );
                assert!(!app.active().unwrap().has_unsaved_changes());
                assert_eq!(app.active_id, Some(id));
            }
        }
    }
}

#[test]
fn reload_keeps_markdown_mode_selected_while_read_is_inflight() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("document.md");
    std::fs::write(&path, "# Before\n").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    app.active_mut().unwrap().markdown_mode = crate::markdown::Mode::Live;
    std::fs::write(&path, "# After\n").unwrap();
    app.request_external_reload(app.active_id.unwrap(), false);
    app.active_mut().unwrap().markdown_mode = crate::markdown::Mode::Split;
    poll(&mut app, &egui::Context::default());
    assert!(app.reload_task.is_none());
    assert_eq!(
        app.active().unwrap().markdown_mode,
        crate::markdown::Mode::Split
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("# After\n")
    );
}

#[test]
fn automatic_reload_keeps_cursor_scroll_preferences_and_focus_for_small_and_large_text() {
    for large in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        let text = "alpha beta gamma\n".repeat(if large { 35_000 } else { 100 });
        std::fs::write(&path, &text).unwrap();
        let mut app = app(dir.path());
        app.open_paths(vec![path.clone()]);
        let ctx = egui::Context::default();
        let id = app.active_id.unwrap();
        let file = app.active_mut().unwrap();
        let cursor = egui::text::CCursorRange::two(
            egui::text::CCursor::new(20),
            egui::text::CCursor::new(23),
        );
        file.editor_state.cursor = Some(cursor);
        file.editor_state.large.set_tool_cursor(cursor);
        file.editor_state.tools.query = "gamma".into();
        file.editor_state.tools.replacement = "delta".into();
        file.editor_state.tools.regex = true;
        file.editor_state.tools.ignore_case = true;
        file.editor_state.tools.find_open = true;
        file.editor_state.tools.replace_open = true;
        file.editor_state.tools.wrap = true;
        file.editor_state.pending_selection = Some(20..23);
        app.focus_editor = None;
        let render = |app: &mut LiteTextApp| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            Lang::En,
                        );
                    });
                },
            );
        };
        render(&mut app);
        // Capture the actual editor ScrollArea, independent of native TextEdit
        // state. Moving its offset verifies no pending-selection reveal occurs.
        // Discover the persistent id inside the same panel scope.
        let mut persistent_id = None;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                persistent_id = Some(ui.make_persistent_id(egui::Id::new(("draft_scroll", id))));
            });
        });
        let persistent_id = persistent_id.unwrap();
        let mut scroll = egui::scroll_area::State::load(&ctx, persistent_id).unwrap_or_default();
        scroll.offset = egui::vec2(0.0, 180.0);
        scroll.store(&ctx, persistent_id);
        let focus = egui::Id::new("find elsewhere");
        ctx.memory_mut(|memory| memory.request_focus(focus));
        let updated = text.replace("gamma", "delta");
        std::fs::write(&path, &updated).unwrap();
        linkage::check(app.active_mut().unwrap(), true);
        app.request_external_reload(id, false);
        assert!(!app.reload_blocks_ui());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while app.reload_task.is_some() {
            let _ = ctx.run(Default::default(), |ctx| {
                ctx.memory_mut(|memory| memory.request_focus(focus));
                app.reload_dialog(ctx);
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(focus));
            });
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let file = app.active().unwrap();
        assert_eq!(file.draft_text.as_deref(), Some(updated.as_str()));
        assert_eq!(file.editor_state.cursor, Some(cursor));
        assert!(file.editor_state.pending_selection.is_none());
        assert_eq!(app.focus_editor, None);
        assert_eq!(
            egui::scroll_area::State::load(&ctx, persistent_id)
                .unwrap()
                .offset
                .y,
            180.0
        );
        assert_eq!(file.editor_state.tools.query, "gamma");
        assert_eq!(file.editor_state.tools.replacement, "delta");
        assert!(file.editor_state.tools.find_open && file.editor_state.tools.replace_open);
        assert!(
            file.editor_state.tools.regex
                && file.editor_state.tools.ignore_case
                && file.editor_state.tools.wrap
        );
    }
}

#[test]
fn cursor_relocation_clamps_unicode_columns_removed_lines_and_trailing_empty_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "中文🙂\nsecond\n").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let old = app.active_mut().unwrap();
    old.editor_state.cursor = Some(egui::text::CCursorRange::one(egui::text::CCursor::new(11)));
    std::fs::write(&path, "short\n").unwrap();
    let new = background_io::load_with_encoding(
        &path,
        &AtomicBool::new(false),
        &AtomicU64::new(0),
        &AtomicU64::new(0),
        None,
    )
    .unwrap();
    assert_eq!(relocated_cursor(old, &new).unwrap().primary.index, 6);
    old.editor_state.cursor = Some(egui::text::CCursorRange::one(egui::text::CCursor::new(3)));
    std::fs::write(&path, "中\n").unwrap();
    let new = background_io::load_with_encoding(
        &path,
        &AtomicBool::new(false),
        &AtomicU64::new(0),
        &AtomicU64::new(0),
        None,
    )
    .unwrap();
    assert_eq!(relocated_cursor(old, &new).unwrap().primary.index, 1);
}

#[test]
fn automatic_read_failure_reports_once_and_local_edit_invalidates_inflight_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "original").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    std::fs::write(&path, "external").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    std::fs::remove_file(&path).unwrap();
    let before = app.active().unwrap().content_revision;
    app.request_external_reload(id, false);
    poll(&mut app, &ctx);
    assert!(app.reload_task.is_none());
    assert!(app.active().unwrap().disk.reload_error.is_some());
    assert!(app.active().unwrap().content_revision > before);
    let _ = ctx.run(Default::default(), |ctx| {
        app.external_file_notifications(ctx)
    });
    assert!(app.reload_task.is_none());
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("original")
    );
    std::fs::write(&path, "external").unwrap();
    app.request_external_reload(id, true);
    crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "local ".into());
    poll(&mut app, &ctx);
    assert!(app.reload_task.is_none());
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("local original")
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "external");
}

#[test]
fn user_encoding_transaction_cancels_background_reload_before_publish() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "original").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    std::fs::write(&path, "external").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    app.request_external_reload(id, false);
    let cancelled = app.reload_task.as_ref().unwrap().cancel.clone();
    app.request_encoding(false, recovery::Encoding::Utf16Le);
    assert!(app.encoding_task.is_some());
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.reload_dialog(ctx));
    assert!(app.reload_task.is_none());
    assert!(cancelled.load(Ordering::Relaxed));
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("original")
    );
    assert!(app.active().unwrap().disk.pending.is_some());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "external");
    // A still-active encoding operation also prevents an automatic restart.
    let _ = ctx.run(Default::default(), |ctx| {
        app.external_file_notifications(ctx)
    });
    assert!(app.reload_task.is_none());
}

#[test]
fn stale_reload_results_and_replaced_paths_cannot_overwrite_working_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "original").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    for stale in [true, false] {
        app.request_reload(app.active_id.unwrap(), true);
        let receiver = app.reload_task.as_ref().unwrap().receiver.as_ref().unwrap();
        let file = receiver.recv().unwrap().unwrap();
        let (sender, receiver) = mpsc::channel();
        sender.send(Ok(file)).unwrap();
        app.reload_task.as_mut().unwrap().receiver = Some(receiver);
        if stale {
            app.active_mut().unwrap().content_revision += 1;
        } else {
            std::fs::write(&path, "different length").unwrap();
        }
        poll(&mut app, &ctx);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("original")
        );
        if stale {
            assert!(app.reload_task.is_none());
        } else {
            assert!(app.reload_task.as_ref().unwrap().error.is_some());
        }
    }
}
