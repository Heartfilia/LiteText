//! Input-level regressions shared by the ordinary and viewport editors.
use super::*;
mod input_safety;
mod document_safety;

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn draw(
    ctx: &egui::Context,
    app: &mut LiteTextApp,
    mut events: Vec<egui::Event>,
) -> egui::FullOutput {
    let modifiers = events
        .iter()
        .find_map(|e| match e {
            egui::Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        })
        .unwrap_or_default();
    let releases: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Key { key, modifiers, .. } => Some(egui::Event::Key {
                key: *key,
                modifiers: *modifiers,
                physical_key: None,
                pressed: false,
                repeat: false,
            }),
            _ => None,
        })
        .collect();
    events.extend(releases);
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            modifiers,
            ..Default::default()
        },
        |ctx| {
            app.handle_shortcuts(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En)
            });
        },
    )
}

fn select(ctx: &egui::Context, app: &mut LiteTextApp, start: usize, end: usize) {
    app.active_mut().unwrap().editor_state.pending_selection = Some(start..end);
    draw(ctx, app, vec![]);
    let file = app.active().unwrap();
    ctx.memory_mut(|m| {
        m.request_focus(
            egui::Id::new(if file.editor_state.large.active {
                "large_editor"
            } else {
                "draft_editor"
            })
            .with(file.id),
        )
    });
    draw(ctx, app, vec![]);
}

fn document(text: &str) -> LiteTextApp {
    let mut app = LiteTextApp::default();
    app.new_document();
    app.active_mut().unwrap().draft_text = Some(text.to_owned());
    app.active_mut().unwrap().sync_draft();
    app
}

#[test]
fn select_all_keeps_same_frame_edit_order_and_copy_and_replace_semantics() {
    for (events, expected) in [
        (vec![egui::Event::Text("X".into()), key(egui::Key::A, egui::Modifiers::COMMAND), egui::Event::Copy], "aXbc"),
        (vec![key(egui::Key::A, egui::Modifiers::COMMAND), egui::Event::Text("X".into()), key(egui::Key::A, egui::Modifiers::COMMAND), egui::Event::Copy], "X"),
    ] {
        let ctx = egui::Context::default();
        let mut app = document("abc");
        select(&ctx, &mut app, 1, 1);
        let output = draw(&ctx, &mut app, events);
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(expected));
        assert!(output.platform_output.commands.iter().any(|command|
            matches!(command, egui::OutputCommand::CopyText(text) if text == expected)));
    }
}

#[test]
fn select_all_preserves_viewport_in_regular_and_large_editors() {
    for lines in [300, 20_000] {
        let source = format!("{}\n", "alpha beta gamma ".repeat(10)).repeat(lines);
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut app = document(&source);
        select(&ctx, &mut app, 3, 3);
        let file_id = app.active().unwrap().id;
        let geometry = egui::Id::new(("editor_scroll_geometry", file_id));
        for y in [0.0, 1200.0] {
            select(&ctx, &mut app, 3, 3);
            let (scroll_id, _, _) = ctx.data(|data| data.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(geometry)).unwrap();
            let mut scroll = egui::scroll_area::State::load(&ctx, scroll_id).unwrap();
            scroll.offset = egui::vec2(100.0, y);
            scroll.store(&ctx, scroll_id);
            for _ in 0..5 { draw(&ctx, &mut app, vec![]); }
            let before = egui::scroll_area::State::load(&ctx, scroll_id).unwrap().offset;
            draw(&ctx, &mut app, vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
            for _ in 0..10 { draw(&ctx, &mut app, vec![]); }
            let after = egui::scroll_area::State::load(&ctx, scroll_id).unwrap().offset;
            assert!((before - after).length() < 0.5,
                "select-all must not reveal its end: lines={lines}, before={before:?}, after={after:?}");
            let cursor = app.active().unwrap().editor_state.cursor.unwrap();
            assert_eq!(cursor.primary.index.min(cursor.secondary.index), 0);
            assert_eq!(cursor.primary.index.max(cursor.secondary.index), source.chars().count());
            let copied = draw(&ctx, &mut app, vec![egui::Event::Copy]);
            assert!(copied.platform_output.commands.iter().any(|command|
                matches!(command, egui::OutputCommand::CopyText(text) if text == &source)));
            let after_copy = egui::scroll_area::State::load(&ctx, scroll_id).unwrap().offset;
            assert!((before - after_copy).length() < 0.5, "copy must also preserve viewport");
            // A subsequent navigation command must still reveal the caret.
            draw(&ctx, &mut app, vec![key(egui::Key::ArrowLeft, egui::Modifiers::NONE)]);
            for _ in 0..30 { draw(&ctx, &mut app, vec![]); }
            let navigated = egui::scroll_area::State::load(&ctx, scroll_id).unwrap().offset;
            assert!(navigated.y <= 24.0, "navigation after all-selection must still reveal document start: {navigated:?}");
        }
    }
}

#[test]
fn ime_candidate_anchor_tracks_caret_in_regular_and_scrolled_large_editors() {
    for lines in [30, 20_000] {
        let source = "alpha beta gamma\n".repeat(lines);
        let ctx = egui::Context::default();
        crate::ime::install(&ctx);
        let mut app = document(&source);
        let at = if lines > 100 {
            source.chars().count() - 5
        } else {
            3
        };
        select(&ctx, &mut app, at, at);
        for _ in 0..5 {
            draw(&ctx, &mut app, vec![]);
        }
        let output = draw(&ctx, &mut app, vec![egui::Event::Ime(egui::ImeEvent::Enabled)]);
        let ime = output.platform_output.ime.expect("focused editor must publish an IME caret");
        assert_eq!(ime.rect, ime.cursor_rect);
        assert!(ime.rect.height() < 50.0, "candidate anchor is a caret row, not the text widget");
        assert!(
            ime.rect.top() >= 0.0 && ime.rect.bottom() <= 600.0,
            "scrolled caret must use screen coordinates: {:?}", ime.rect
        );
        assert_eq!(app.active().unwrap().editor_state.large.active, lines > 100);
        let first_anchor = ime.rect;
        draw(&ctx, &mut app, vec![egui::Event::Ime(egui::ImeEvent::Disabled)]);
        let moved = if lines > 100 { at - 18 } else { at + 17 };
        select(&ctx, &mut app, moved, moved);
        let output = draw(&ctx, &mut app, vec![]);
        let moved_ime = output.platform_output.ime.unwrap();
        assert_eq!(moved_ime.rect, moved_ime.cursor_rect);
        // The virtual editor may recenter the viewport on a requested line;
        // also change the column so a stationary native anchor cannot pass.
        assert!(moved_ime.rect.min.distance(first_anchor.min) > 1.0,
            "native anchor must follow caret changes: lines={lines}, first={first_anchor:?}, moved={:?}", moved_ime.rect);
    }
}

#[test]
fn very_long_line_layout_is_bounded_and_tail_edit_copy_and_undo_keep_full_text() {
    let source = "中文🙂abcdef".repeat(80_000);
    let ctx = egui::Context::default();
    let mut app = document(&source);
    app.active_mut().unwrap().editor_state.tools.wrap = true;
    let end = source.chars().count();
    select(&ctx, &mut app, end, end);
    assert!(app.active().unwrap().editor_state.large.laid_out_bytes <= 64 * 1024);
    draw(&ctx, &mut app, vec![egui::Event::Text("尾".into())]);
    assert_eq!(
        app.active().unwrap().draft_text.as_ref().unwrap(),
        &format!("{source}尾")
    );
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some(source.as_str())
    );
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::A, egui::Modifiers::COMMAND)],
    );
    let output = draw(&ctx, &mut app, vec![egui::Event::Copy]);
    assert!(output.platform_output.commands.iter().any(
        |command| matches!(command, egui::OutputCommand::CopyText(value) if value == &source)
    ));
    assert!(app.active().unwrap().editor_state.large.laid_out_bytes <= 64 * 1024);
}

#[test]
fn background_search_replacement_keeps_single_undo_and_global_cursor() {
    let source = "中hit42\r\n".repeat(40_000);
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 0, 0);
    let tools = &mut app.active_mut().unwrap().editor_state.tools;
    tools.query = "hit(\\d+)".into();
    tools.replacement = "value$1".into();
    tools.regex = true;
    text_tools::background_search::start(app.active_mut().unwrap(), &ctx, 4);
    text_tools::background_search::drain(&mut app, &ctx);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("中value42\r\n".repeat(40_000).as_str())
    );
    draw(&ctx, &mut app, vec![]);
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some(source.as_str())
    );
    draw(
        &ctx,
        &mut app,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("中value42\r\n".repeat(40_000).as_str())
    );
}

#[test]
fn multiline_indent_preserves_direction_newlines_boundary_and_single_undo() {
    for large in [false, true] {
        for ending in ["\n", "\r\n"] {
            for mode in [
                whitespace::TabMode::Default,
                whitespace::TabMode::Spaces2,
                whitespace::TabMode::Spaces4,
            ] {
                for reverse in [false, true] {
                    let original = format!(
                        "中{ending}🙂{ending}tail{ending}{}",
                        "padding\n".repeat(if large { 40_000 } else { 0 })
                    );
                    let ctx = egui::Context::default();
                    let mut app = document(&original);
                    app.tab_mode = mode;
                    let end = format!("中{ending}🙂{ending}").chars().count();
                    let (anchor, primary) = if reverse { (end, 0) } else { (0, end) };
                    select(&ctx, &mut app, anchor, primary);
                    draw(
                        &ctx,
                        &mut app,
                        vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
                    );
                    let unit = if mode == whitespace::TabMode::Default {
                        "\t".to_owned()
                    } else {
                        " ".repeat(mode.width())
                    };
                    let expected = format!(
                        "{unit}中{ending}{unit}🙂{ending}tail{ending}{}",
                        "padding\n".repeat(if large { 40_000 } else { 0 })
                    );
                    assert_eq!(
                        app.active().unwrap().draft_text.as_deref(),
                        Some(expected.as_str())
                    );
                    let cursor = app.active().unwrap().editor_state.cursor.unwrap();
                    assert_eq!(cursor.primary.index < cursor.secondary.index, reverse);
                    draw(
                        &ctx,
                        &mut app,
                        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
                    );
                    assert_eq!(
                        app.active().unwrap().draft_text.as_deref(),
                        Some(original.as_str())
                    );
                    draw(
                        &ctx,
                        &mut app,
                        vec![key(
                            egui::Key::Z,
                            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        )],
                    );
                    draw(
                        &ctx,
                        &mut app,
                        vec![key(egui::Key::Tab, egui::Modifiers::SHIFT)],
                    );
                    assert_eq!(
                        app.active().unwrap().draft_text.as_deref(),
                        Some(original.as_str())
                    );
                }
            }
        }
    }
}

#[test]
fn bulk_paste_respects_reversed_pending_selection_and_one_undo() {
    let ctx = egui::Context::default();
    let prefix = "中🙂abc\r\n".repeat(30_000);
    let source = format!("{prefix}选择🙂end");
    let mut app = document(&source);
    let at = prefix.chars().count();
    select(&ctx, &mut app, at, at);
    let payload = "test🙂\n".repeat(8192);
    let file = app.active_mut().unwrap();
    file.editor_state.pending_selection = Some(at + 3..at);
    draw(&ctx, &mut app, vec![egui::Event::Paste(payload.clone())]);
    let file = app.active().unwrap();
    assert!(file.draft_text.as_ref() == Some(&format!("{prefix}{payload}end")));
    assert_eq!(
        file.editor_state.large.tool_cursor().unwrap().primary.index,
        at + payload.chars().count()
    );
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&source));
}

#[test]
fn enter_at_depth_uses_the_start_of_a_reversed_unicode_selection() {
    let prefix = "日志🙂\tcolumn\r\n".repeat(22_000);
    let text = format!("{prefix}\t  中文🙂end\r\ntail");
    let ctx = egui::Context::default();
    let mut app = document(&text);
    let at = prefix.chars().count();
    select(&ctx, &mut app, at + 6, at + 2);
    assert!(app.active().unwrap().editor_state.large.active);
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    let expected = format!("{prefix}\t \r\n\t end\r\ntail");
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&expected));
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&text));
}

#[test]
fn shift_tab_removes_one_partial_indent_and_enter_inherits_only_caret_prefix() {
    for large in [false, true] {
        for ending in ["\n", "\r\n"] {
            let ctx = egui::Context::default();
            let original = format!(
                "  \t中文{ending}{}",
                format!("padding{ending}").repeat(if large { 40_000 } else { 0 })
            );
            let mut app = document(&original);
            select(&ctx, &mut app, 5, 5);
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            );
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .starts_with(&format!("  \t中文{ending}  \t{ending}"))
            );
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            );
            select(&ctx, &mut app, 1, 1);
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            );
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .starts_with(&format!(" {ending}  \t中文"))
            );
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            );
            select(&ctx, &mut app, 0, 0);
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Tab, egui::Modifiers::SHIFT)],
            );
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .starts_with("\t中文")
            );
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Tab, egui::Modifiers::SHIFT)],
            );
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .starts_with("中文")
            );
        }
    }
}

#[test]
fn huge_selection_copy_cut_replace_undo_and_navigation_keep_layout_bounded() {
    let source = "中文🙂 line\r\n".repeat(50_000);
    for operation in [
        egui::Event::Cut,
        egui::Event::Paste("replacement".into()),
        key(egui::Key::Delete, egui::Modifiers::NONE),
    ] {
        let ctx = egui::Context::default();
        let mut app = document(&source);
        select(&ctx, &mut app, 0, 0);
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::A, egui::Modifiers::COMMAND)],
        );
        assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 64 * 1024);
        let output = draw(&ctx, &mut app, vec![egui::Event::Copy]);
        assert!(output.platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if text == &source)
        ));
        draw(&ctx, &mut app, vec![operation.clone()]);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(if matches!(operation, egui::Event::Paste(_)) {
                "replacement"
            } else {
                ""
            })
        );
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(source.as_str())
        );
        assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 64 * 1024);
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::ArrowLeft, egui::Modifiers::NONE)],
        );
        assert_eq!(
            app.active()
                .unwrap()
                .editor_state
                .cursor
                .unwrap()
                .primary
                .index,
            0
        );
        draw(
            &ctx,
            &mut app,
            vec![key(
                egui::Key::ArrowDown,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )],
        );
        assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 64 * 1024);
    }
}

#[test]
fn background_line_batch_is_atomic_version_checked_and_undoable() {
    let original = format!("{}\n", "x".repeat(800)).repeat(3000);
    for stale in [false, true] {
        let ctx = egui::Context::default();
        let mut app = document(&original);
        select(&ctx, &mut app, 0, 0);
        let edits = original
            .match_indices('\n')
            .map(|(at, _)| (at..at, "\r".to_owned()))
            .collect();
        line_commands::commit_edits(app.active_mut().unwrap(), &ctx, edits, None);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        if stale {
            app.active_mut().unwrap().content_revision += 1;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let _ = ctx.run(Default::default(), |ctx| app.poll_batch(ctx));
            if app.pending_batch.is_none() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let expected = if stale {
            original.clone()
        } else {
            original.replace('\n', "\r\n")
        };
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(expected.as_str())
        );
        if !stale {
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            );
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(original.as_str())
            );
        }
    }
}

#[test]
fn huge_selection_ime_commit_replaces_full_selection_without_full_layout() {
    let source = "中文🙂\r\n".repeat(50_000);
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 0, 0);
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::A, egui::Modifiers::COMMAND)],
    );
    draw(
        &ctx,
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Enabled)],
    );
    draw(
        &ctx,
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit("新".into()))],
    );
    draw(
        &ctx,
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("新".into()))],
    );
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("新"));
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert!(app.active().unwrap().draft_text.as_deref() == Some(source.as_str()));
    assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 64 * 1024);
}

#[test]
fn cancelling_prepared_batch_keeps_content_and_newline_preference() {
    let original = format!("{}\n", "x".repeat(800)).repeat(3000);
    let ctx = egui::Context::default();
    let mut app = document(&original);
    select(&ctx, &mut app, 0, 0);
    line_endings::convert(
        app.active_mut().unwrap(),
        &ctx,
        line_endings::LineEnding::Crlf,
    );
    type Handoff = std::sync::Arc<std::sync::Mutex<Option<line_commands::PendingBatch>>>;
    // Cancel the handoff before any worker result is allowed to publish.
    let handoff = ctx
        .data_mut(|data| data.remove_temp::<Handoff>(egui::Id::new("prepared_line_batch")))
        .unwrap();
    drop(handoff.lock().unwrap().take());
    let _ = ctx.run(Default::default(), |ctx| app.poll_batch(ctx));
    assert_eq!(
        app.active().unwrap().line_ending,
        line_endings::LineEnding::Lf
    );
    assert!(app.active().unwrap().draft_text.as_deref() == Some(original.as_str()));
    assert!(app.pending_batch.is_none());
}

#[test]
fn enter_preserves_document_endings_and_does_not_rewrite_paste_or_search() {
    for large in [false, true] {
        for ending in ["\n", "\r\n"] {
            let ctx = egui::Context::default();
            let original = format!(
                "a{ending}b{ending}{}",
                format!("padding{ending}").repeat(if large { 40_000 } else { 1 })
            );
            let mut app = document(&original);
            select(&ctx, &mut app, 1, 1);
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            );
            let expected = format!("a{ending}{}", &original[1..]);
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(expected.as_str())
            );
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            );
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(original.as_str())
            );
            draw(
                &ctx,
                &mut app,
                vec![key(
                    egui::Key::Z,
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                )],
            );
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(expected.as_str())
            );
            draw(&ctx, &mut app, vec![egui::Event::Paste("p\nq\r\nr".into())]);
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .contains("p\nq\r\nr")
            );
            let before = app.active().unwrap().draft_text.clone();
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
            );
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            );
            assert_eq!(app.active().unwrap().draft_text, before);
        }
    }
}

#[test]
fn line_ending_conversion_is_active_only_undoable_preserves_original_and_recovers() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mixed.txt");
        let original = "中文\r\nsecond\nthird\r\n".to_owned()
            + &"padding\n".repeat(if large { 40_000 } else { 0 });
        std::fs::write(&path, &original).unwrap();
        let mut app = LiteTextApp::default();
        app.open_paths(vec![path.clone()]);
        select(&ctx, &mut app, 0, 2);
        line_endings::convert(
            app.active_mut().unwrap(),
            &ctx,
            line_endings::LineEnding::Crlf,
        );
        let converted = app.active().unwrap().draft_text.clone().unwrap();
        assert_eq!(line_endings::Counts::of(&converted).lf, 0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let cursor = app.active().unwrap().editor_state.cursor.unwrap();
        assert_eq!(
            cursor.primary.index.min(cursor.secondary.index)
                ..cursor.primary.index.max(cursor.secondary.index),
            0..2
        );
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        draw(
            &ctx,
            &mut app,
            vec![key(
                egui::Key::Z,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(converted.as_str())
        );
        let snapshot = dir.path().join("session.json");
        recovery::store_buffers(&snapshot, &app.files, app.active_id, false).unwrap();
        let files = recovery::load(&snapshot).unwrap().unwrap().restore();
        assert_eq!(files[0].line_ending, line_endings::LineEnding::Crlf);
        assert_eq!(files[0].draft_text.as_deref(), Some(converted.as_str()));
        recovery::save_document(app.active_mut().unwrap(), &path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), converted);
        app.new_document();
        line_endings::convert(
            app.active_mut().unwrap(),
            &ctx,
            line_endings::LineEnding::Crlf,
        );
        assert_eq!(app.files[0].draft_text.as_deref(), Some(converted.as_str()));
        recovery::store_buffers(&snapshot, &app.files, app.active_id, false).unwrap();
        let files = recovery::load(&snapshot).unwrap().unwrap().restore();
        assert_eq!(files[1].line_ending, line_endings::LineEnding::Crlf);
    }
}

#[test]
fn whitespace_hints_distinguish_actual_endings_without_changing_text() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let original =
            "a\r\nb\nc\r\n".to_owned() + &"padding\n".repeat(if large { 40_000 } else { 0 });
        let mut app = document(&original);
        app.active_mut().unwrap().editor_state.tools.whitespace = true;
        draw(&ctx, &mut app, vec![]);
        let output = draw(&ctx, &mut app, vec![]);
        for label in ["↵", "CR"] {
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label)),
                "large={large}: {label}"
            );
        }
        assert!(!output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if ["LF", "CRLF"].contains(&t.galley.text()))));
        let arrows: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "↵" => Some(t),
                _ => None,
            })
            .collect();
        let crs: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "CR" => Some(t),
                _ => None,
            })
            .collect();
        assert!(arrows.len() > crs.len(), "LF has an arrow without CR");
        for cr in crs {
            assert!(
                arrows.iter().any(|arrow| {
                    let cr_rect = egui::Rect::from_min_size(cr.pos, cr.galley.size());
                    let arrow_rect = egui::Rect::from_min_size(arrow.pos, arrow.galley.size());
                    (cr_rect.center().x - arrow_rect.center().x).abs() < 3.0
                        && cr_rect.center().y < arrow_rect.center().y
                        && arrow_rect.center().y - cr_rect.center().y < 14.0
                        && cr.galley.size().y < arrow.galley.size().y
                }),
                "CR is smaller and above its return arrow"
            );
        }
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        select(&ctx, &mut app, 0, 0);
        draw(&ctx, &mut app, vec![egui::Event::Text("edit".into())]);
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        app.active_mut().unwrap().editor_state.tools.whitespace = false;
        let output = draw(&ctx, &mut app, vec![]);
        assert!(!output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if ["↵", "CR", "LF", "CRLF"].contains(&t.galley.text()))));
    }
}

#[test]
fn status_line_ending_picker_follows_tab_and_converts_only_after_selection() {
    for lang in [Lang::ZhCn, Lang::En] {
        for pal in [&DARK, &LIGHT] {
            for width in [640.0, 1080.0] {
                let ctx = egui::Context::default();
                setup_fonts(&ctx);
                let mut app = document("a\n中文\r\n");
                app.lang = lang;
                let run = |app: &mut LiteTextApp, events| {
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(width, 720.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| app.status_bar(ctx, pal),
                    )
                };
                run(&mut app, vec![]);
                let id = egui::Id::new("status_line_ending");
                let rect = ctx
                    .data(|d| d.get_temp::<egui::Rect>(id.with("rect")))
                    .unwrap();
                let tab = ctx
                    .data(|d| {
                        d.get_temp::<egui::Rect>(egui::Id::new("status_tab_mode").with("rect"))
                    })
                    .unwrap();
                assert!(rect.left() > tab.right());
                assert!(
                    rect.right() < width - 8.0,
                    "status picker clipped: {lang:?} {width} {rect:?}"
                );
                let click = |point: egui::Pos2, pressed| {
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ]
                };
                for pressed in [true, false] {
                    run(&mut app, click(rect.center(), pressed));
                }
                run(&mut app, vec![]);
                assert_eq!(
                    app.active().unwrap().draft_text.as_deref(),
                    Some("a\n中文\r\n")
                );
                let choice = ctx
                    .data(|d| d.get_temp::<egui::Rect>(id.with("CRLF")))
                    .unwrap();
                assert!(choice.bottom() < rect.top());
                for pressed in [true, false] {
                    run(&mut app, click(choice.center(), pressed));
                }
                assert_eq!(
                    app.active().unwrap().draft_text.as_deref(),
                    Some("a\r\n中文\r\n")
                );
                assert_eq!(
                    app.active().unwrap().line_ending,
                    line_endings::LineEnding::Crlf
                );
            }
        }
    }
}

#[test]
fn crlf_enter_does_not_remap_ime_confirmation() {
    let ctx = egui::Context::default();
    let mut app = document("a\r\nb");
    select(&ctx, &mut app, 1, 1);
    draw(
        &ctx,
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Enabled)],
    );
    draw(
        &ctx,
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit("中".into()))],
    );
    draw(
        &ctx,
        &mut app,
        vec![
            egui::Event::Ime(egui::ImeEvent::Commit("中".into())),
            key(egui::Key::Enter, egui::Modifiers::NONE),
        ],
    );
    assert_eq!(app.active().unwrap().newline_counts().crlf, 1);
    assert_eq!(app.active().unwrap().newline_counts().lf, 0);
}

#[test]
fn ordinary_typing_across_threshold_keeps_undo_redo_cursor_and_save_baseline() {
    for paste in [false, true] {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("threshold.txt");
        let original = "line\n".repeat(52_428) + "xy"; // 262142 bytes
        assert_eq!(original.len(), large_editor::THRESHOLD - 2);
        std::fs::write(&path, &original).unwrap();
        let mut app = LiteTextApp::default();
        app.open_paths(vec![path.clone()]);
        select(&ctx, &mut app, 2, 2);
        crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..1, "L".into());
        let previous = app.active().unwrap().draft_text.clone().unwrap();
        select(&ctx, &mut app, 2, 2);
        let event = if paste {
            egui::Event::Paste("中🙂".into())
        } else {
            egui::Event::Text("中🙂".into())
        };
        draw(&ctx, &mut app, vec![event]);
        let edited = app.active().unwrap().draft_text.clone().unwrap();
        assert!(app.active().unwrap().editor_state.large.active);
        assert_eq!(
            app.active()
                .unwrap()
                .editor_state
                .cursor
                .unwrap()
                .primary
                .index,
            4
        );
        draw(&ctx, &mut app, vec![]);
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(previous.as_str())
        );
        draw(
            &ctx,
            &mut app,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        assert!(!app.active().unwrap().is_modified());
        for _ in 0..2 {
            draw(
                &ctx,
                &mut app,
                vec![key(
                    egui::Key::Z,
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                )],
            );
        }
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(edited.as_str())
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }
}

#[test]
fn large_document_navigation_uses_global_endpoints_and_shift_anchor() {
    for (start_key, end_key, modifiers) in [
        (
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
            egui::Modifiers::COMMAND,
        ),
        (egui::Key::Home, egui::Key::End, egui::Modifiers::CTRL),
    ] {
        let ctx = egui::Context::default();
        let source = "中文🙂 line\r\n".repeat(30_000);
        let length = source.chars().count();
        let mut app = document(&source);
        select(&ctx, &mut app, 20, 20);
        draw(&ctx, &mut app, vec![key(end_key, modifiers)]);
        assert_eq!(
            app.active()
                .unwrap()
                .editor_state
                .cursor
                .unwrap()
                .primary
                .index,
            length
        );
        draw(
            &ctx,
            &mut app,
            vec![key(start_key, modifiers | egui::Modifiers::SHIFT)],
        );
        let cursor = app.active().unwrap().editor_state.cursor.unwrap();
        assert_eq!(cursor.primary.index, 0);
        assert_eq!(cursor.secondary.index, length);
        let output = draw(&ctx, &mut app, vec![egui::Event::Copy]);
        assert!(output.platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if text == &source)
        ));
        draw(&ctx, &mut app, vec![key(start_key, modifiers)]);
        assert_eq!(
            app.active()
                .unwrap()
                .editor_state
                .cursor
                .unwrap()
                .primary
                .index,
            0
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(source.as_str())
        );
    }
}

#[test]
fn end_navigation_expands_folds_and_keeps_cursor_editable() {
    let ctx = egui::Context::default();
    let mut app = document(&format!("[{}0]", "1,".repeat(70_000)));
    app.format_active_json(&ctx);
    select(&ctx, &mut app, 0, 0);
    app.active_mut().unwrap().editor_state.folds.toggle(0);
    let length = app
        .active()
        .unwrap()
        .draft_text
        .as_ref()
        .unwrap()
        .chars()
        .count();
    draw(
        &ctx,
        &mut app,
        vec![key(egui::Key::ArrowDown, egui::Modifiers::COMMAND)],
    );
    assert_eq!(
        app.active()
            .unwrap()
            .editor_state
            .cursor
            .unwrap()
            .primary
            .index,
        length
    );
    assert!(!app.active().unwrap().editor_state.folds.collapsed(0));
    draw(&ctx, &mut app, vec![egui::Event::Text("x".into())]);
    assert!(
        app.active()
            .unwrap()
            .draft_text
            .as_ref()
            .unwrap()
            .ends_with("]x")
    );
}

#[test]
fn newline_rendering_marks_fragment_boundary_but_not_soft_wrapping() {
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let galley = ui.painter().layout(
                "a long line wraps here".to_owned(),
                egui::FontId::monospace(13.0),
                DARK.text_main,
                35.0,
            );
            assert!(galley.rows.len() > 1);
            text_tools::paint_whitespace(ui, &galley, egui::pos2(30.0, 30.0), &DARK, "\r\nnext");
        });
    });
    let output = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let galley = ui.painter().layout(
                "a long line wraps here".to_owned(),
                egui::FontId::monospace(13.0),
                DARK.text_main,
                35.0,
            );
            text_tools::paint_whitespace(ui, &galley, egui::pos2(30.0, 30.0), &DARK, "\r\nnext");
        });
    });
    let hints: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if ["↵", "CR", "LF", "CRLF"].contains(&t.galley.text()) => {
                Some(t.galley.text())
            }
            _ => None,
        })
        .collect();
    assert_eq!(hints, ["↵", "CR"]);
}


#[test]
fn typing_effects_preserve_text_selection_undo_scroll_and_ime_in_both_editors() {
    for (lines, whitespace) in [(30, false), (20_000, false), (30, true), (20_000, true)] {
        let source = "alpha beta gamma\n".repeat(lines);
        let mut results = Vec::new();
        for (enabled, feel) in [
            (false, caret_motion::Feel::Classic),
            (true, caret_motion::Feel::Classic),
            (false, caret_motion::Feel::Smooth),
            (true, caret_motion::Feel::Smooth),
        ] {
            let ctx = egui::Context::default();
            feel.publish(&ctx);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("typing_effects_enabled"), enabled));
            crate::ime::install(&ctx);
            let mut app = document(&source);
            app.active_mut().unwrap().editor_state.tools.whitespace = whitespace;
            let at = if lines > 100 { source.chars().count() - 5 } else { 3 };
            select(&ctx, &mut app, at, at);
            for _ in 0..5 { draw(&ctx, &mut app, vec![]); }
            let sequence = vec![
                vec![egui::Event::Text("中🙂".into())],
                vec![key(egui::Key::Backspace, egui::Modifiers::NONE)],
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
                vec![egui::Event::Ime(egui::ImeEvent::Enabled)],
                vec![egui::Event::Ime(egui::ImeEvent::Preedit("zhong".into()))],
                vec![egui::Event::Ime(egui::ImeEvent::Preedit("中".into()))],
                vec![egui::Event::Ime(egui::ImeEvent::Commit("中".into())),
                     egui::Event::Ime(egui::ImeEvent::Disabled)],
                vec![key(egui::Key::A, egui::Modifiers::COMMAND), egui::Event::Copy],
                vec![egui::Event::Text("replacement".into())],
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            ];
            let mut snapshots = Vec::new();
            for (step, events) in sequence.into_iter().enumerate() {
                // Let a virtualized window settle after insertion before testing
                // the deletion effect; changing window origins cancels overlays.
                if step == 1 { for _ in 0..8 { draw(&ctx, &mut app, vec![]); } }
                let output = draw(&ctx, &mut app, events);
                let file = app.active().unwrap();
                if step == 0 {
                    assert!(!file.editor_state.typing_effects.is_active(), "insertion must remain normal, lines={lines}");
                }
                if enabled && step == 1 {
                    assert!(file.editor_state.typing_effects.is_active(), "source path must play deletion wipe, lines={lines}");
                }
                if (3..=5).contains(&step) {
                    assert!(
                        !file.editor_state.typing_effects.is_active(),
                        "IME preedit must not trigger a deletion wipe"
                    );
                }
                let (_, offset, _) = ctx.data(|d| d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(
                    egui::Id::new(("editor_scroll_geometry", file.id)))).unwrap();
                let ime = output.platform_output.ime.map(|ime| (ime.rect, ime.cursor_rect));
                if let Some((rect, cursor)) = ime { assert_eq!(rect, cursor); }
                let copied: Vec<_> = output.platform_output.commands.iter().filter_map(|command| {
                    if let egui::OutputCommand::CopyText(text) = command { Some(text.clone()) } else { None }
                }).collect();
                let whitespace_shapes: Vec<_> = output.shapes.iter().filter_map(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape
                        && matches!(text.galley.job.text.as_str(), "·" | "→" | "↵" | "␍" | "CR") {
                        Some((text.galley.job.text.clone(), text.pos))
                    } else { None }
                }).collect();
                if whitespace && step <= 1 { assert!(!whitespace_shapes.is_empty()); }
                snapshots.push((file.draft_text.clone(), file.editor_state.cursor,
                    file.content_revision, offset, ime, copied, whitespace_shapes));
                assert!(file.editor_state.large.laid_out_bytes <= 64 * 1024);
            }
            results.push(snapshots);
        }
        for result in &results[1..] {
            assert_eq!(
                &results[0], result,
                "effects must be paint-only, lines={lines}"
            );
        }
    }
}

#[test]
fn font_roles_follow_the_document_language_and_preserve_smooth_typing() {
    for lines in [4, 20_000] {
        let ctx = egui::Context::default();
        crate::ime::install(&ctx);
        caret_motion::Feel::Smooth.publish(&ctx);
        let mut app = document(&"Wi 123 中文 sample\n".repeat(lines));
        app.apply_font_choice(&ctx);
        let text_family = |frame: egui::FullOutput| {
            frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().starts_with("Wi 123") => {
                        Some(t.galley.job.sections[0].format.font_id.family.clone())
                    }
                    _ => None,
                })
                .unwrap()
        };
        for (language, family) in [
            ("JSON", egui::FontFamily::Monospace),
            ("text", egui::FontFamily::Name("reading-prose".into())),
        ] {
            let file = app.active_mut().unwrap();
            file.language_override = Some(language.to_owned());
            workspace_theme::configure(file, &Default::default(), true);
            assert_eq!(text_family(draw(&ctx, &mut app, vec![])), family);
        }
        select(&ctx, &mut app, 2, 2);
        let (at, _) = caret_motion::tests::positions(&draw(&ctx, &mut app, vec![]));
        let edited = draw(&ctx, &mut app, vec![egui::Event::Text("W".into())]);
        let (start, goal) = caret_motion::tests::positions(&edited);
        assert!(goal > at && (start - at).abs() < 0.01);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_ref()
                .unwrap()
                .starts_with("WiW 123")
        );
    }
}

#[test]
fn idle_save_waits_for_ime_commit_and_a_new_idle_interval() {
    use egui::{Event::Ime, ImeEvent::*};
    for padding in [0, 40_000] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.txt");
        let original = format!("abc{}", " sample\n".repeat(padding));
        std::fs::write(&path, &original).unwrap();
        let mut app = LiteTextApp {
            recovery_path_override: Some(dir.path().join("recovery/session.json")),
            scratch_dir: Some(dir.path().join("drafts")),
            auto_save_seconds: 1,
            ..Default::default()
        };
        app.open_paths(vec![path.clone()]);
        let ctx = egui::Context::default();
        crate::ime::install(&ctx);
        select(&ctx, &mut app, 3, 3);
        let expire = |app: &mut LiteTextApp| {
            for (_, since) in app.auto_save_state.values_mut() {
                *since -= std::time::Duration::from_secs(2);
            }
        };
        draw(&ctx, &mut app, vec![Ime(Enabled), Ime(Preedit("nihao".into()))]);
        for _ in 0..3 {
            draw(&ctx, &mut app, vec![]);
            expire(&mut app);
            app.auto_save_tick(&ctx);
            assert!(app.auto_save_state.is_empty());
            assert_eq!(std::fs::read(&path).unwrap(), original.as_bytes());
        }
        draw(&ctx, &mut app, vec![Ime(Commit("你好".into())), Ime(Disabled)]);
        app.auto_save_tick(&ctx);
        draw(&ctx, &mut app, vec![]);
        app.auto_save_tick(&ctx);
        assert_eq!(std::fs::read(&path).unwrap(), original.as_bytes());
        expire(&mut app);
        app.auto_save_tick(&ctx);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original.replacen("abc", "abc你好", 1));
    }
}

#[test]
fn pinyin_conversion_glides_in_prose_and_code_in_both_source_editors() {
    use caret_motion::tests::positions;
    use egui::{Event::Ime, ImeEvent::*};
    for (lines, language, scale) in [
        (3, "text", 2.),
        (3, "JSON", 1.25),
        (20_000, "text", 1.5),
        (20_000, "JSON", 1.),
    ] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        crate::ime::install(&ctx);
        let mut app = document(&"abc 123 中文 sample\n".repeat(lines));
        app.apply_font_choice(&ctx);
        let file = app.active_mut().unwrap();
        file.language_override = Some(language.to_owned());
        workspace_theme::configure(file, &Default::default(), true);
        select(&ctx, &mut app, 3, 3);
        assert_eq!(app.active().unwrap().editor_state.large.active, lines > 100);
        let mut step = |events| {
            let frame = draw(&ctx, &mut app, events);
            let ime = frame.platform_output.ime.unwrap();
            assert_eq!(ime.rect, ime.cursor_rect);
            positions(&frame)
        };
        let (_, initial) = step(vec![]);
        let (x, first) = step(vec![Ime(Enabled), Ime(Preedit("n".into()))]);
        assert!(
            x == initial && x < first,
            "{lines} {language} {x} → {first}"
        );
        let (x, pinyin) = step(vec![Ime(Preedit("ni hao".into()))]);
        assert!(initial < x && x < first && first < pinyin);
        for _ in 0..5 {
            step(vec![]);
        }
        let (from, han) = step(vec![
            Ime(Disabled),
            Ime(Commit("你好".into())),
            Ime(Disabled),
        ]);
        assert!(
            initial < han && han < pinyin && from == pinyin,
            "{lines} {language}: {pinyin} {from} → {han}"
        );
        let (mid, anchor) = step(vec![]);
        assert!(anchor == han && han < mid && mid < pinyin);
        let (next, target) = step(vec![Ime(Enabled), Ime(Preedit("a".into()))]);
        assert!(han < next && next < mid && target > han);
        step(vec![Ime(Commit("啊".into())), Ime(Disabled)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_ref()
                .unwrap()
                .starts_with("abc你好啊 123")
        );
    }
}

#[test]
fn smooth_typing_in_an_empty_draft_keeps_up_with_auto_pairs() {
    use caret_motion::tests::positions;
    let ctx = egui::Context::default();
    caret_motion::Feel::Smooth.publish(&ctx);
    let mut app = document("");
    select(&ctx, &mut app, 0, 0);
    let (initial, _) = positions(&draw(&ctx, &mut app, vec![]));
    let (x, open) = positions(&draw(&ctx, &mut app, vec![egui::Event::Text("(".into())]));
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("()"));
    assert!(open > x && x == initial);
    let (x, typed) = positions(&draw(&ctx, &mut app, vec![egui::Event::Text("a".into())]));
    assert!(x > initial && x < open && typed > open);
    let (x, close) = positions(&draw(&ctx, &mut app, vec![egui::Event::Text(")".into())]));
    assert!(x > initial && x < typed && close > typed);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("(a)"));
}

#[test]
fn smooth_typing_moves_the_painted_caret_in_both_source_editors() {
    use caret_motion::tests::positions;
    for lines in [3, 20_000] {
        let ctx = egui::Context::default();
        crate::ime::install(&ctx);
        caret_motion::Feel::Smooth.publish(&ctx);
        let mut app = document(&"alpha beta gamma\n".repeat(lines));
        select(&ctx, &mut app, 3, 3);
        let (initial, _) = positions(&draw(&ctx, &mut app, vec![]));
        let (first, goal) = positions(&draw(&ctx, &mut app, vec![egui::Event::Text("x".into())]));
        assert!(
            goal > initial && (initial - first).abs() < 0.01,
            "lines={lines}"
        );
        let (next, _) = positions(&draw(&ctx, &mut app, vec![]));
        assert!(initial < next && next < goal);
        for _ in 0..5 {
            draw(&ctx, &mut app, vec![]);
        }
        assert_eq!(positions(&draw(&ctx, &mut app, vec![])), (goal, goal));
        let left = key(egui::Key::ArrowLeft, egui::Modifiers::NONE);
        assert_eq!(
            positions(&draw(&ctx, &mut app, vec![left])),
            (goal, initial)
        );
        let text = app.active().unwrap().draft_text.as_deref().unwrap();
        assert!(text.starts_with("alpxha"));
    }
}
