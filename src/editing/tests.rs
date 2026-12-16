use super::*;
use egui::Modifiers;

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        modifiers,
        physical_key: None,
        pressed: true,
        repeat: false,
    }
}

fn draw(app: &mut LiteTextApp, ctx: &Context, events: Vec<Event>, focus: bool) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            events,
            ..Default::default()
        },
        |ctx| {
            app.handle_shortcuts(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::draft_editor(ui, app.active_mut().unwrap(), &crate::DARK, focus, Lang::En);
            });
        },
    )
}

fn setup(large: bool) -> (LiteTextApp, Context) {
    let mut app = LiteTextApp::default();
    let ctx = Context::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.draft_text = Some(format!(
        "猫🙂\r\nhello\n{}",
        if large {
            "test line\n".repeat(30000)
        } else {
            String::new()
        }
    ));
    file.sync_draft();
    file.editor_state.pending_selection = Some(0..2);
    draw(&mut app, &ctx, vec![], true);
    draw(&mut app, &ctx, vec![], false);
    (app, ctx)
}

#[test]
fn typing_wraps_a_unicode_selection_with_one_undo_in_both_editors() {
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        let original = app.active().unwrap().draft_text.clone();
        draw(&mut app, &ctx, vec![Event::Text("[".into())], false);
        let f = app.active().unwrap();
        let text = f.draft_text.as_deref().unwrap();
        assert!(text.starts_with("[猫🙂]\r\n"), "large={large}");
        assert_eq!(&text[line_commands::selected_bytes(f, text)], "猫🙂");
        draw(&mut app, &ctx, vec![key(Key::Z, Modifiers::COMMAND)], false);
        assert!(
            app.active().unwrap().draft_text == original,
            "undo large={large}"
        );
    }
}

#[test]
fn backspace_removes_an_empty_pair_and_the_toggle_is_per_tab() {
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        let original = app.active().unwrap().draft_text.clone();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().editor_state.pending_selection = Some(2..2);
        draw(&mut app, &ctx, vec![], false);
        draw(&mut app, &ctx, vec![Event::Text("{".into())], false);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_ref()
                .unwrap()
                .starts_with("猫🙂{}")
        );
        draw(
            &mut app,
            &ctx,
            vec![key(Key::Backspace, Modifiers::NONE)],
            false,
        );
        assert!(app.active().unwrap().draft_text == original);
        app.editing_command(&ctx, id, AutoPairs);
        draw(&mut app, &ctx, vec![Event::Text("{".into())], false);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_ref()
                .unwrap()
                .starts_with("猫🙂{\r")
        );
        app.new_document();
        assert!(!app.active().unwrap().editor_state.no_pairs);
    }
}

#[test]
fn locked_markdown_keeps_rendered_views_without_replaying_pending_input() {
    let (mut app, ctx) = setup(false);
    let id = app.active_id.unwrap();
    let f = app.active_mut().unwrap();
    f.language_override = Some("Markdown".into());
    f.markdown_mode = crate::markdown::Mode::Live;
    f.markdown.paste_at = Some(0);
    let original = f.draft_text.clone();
    app.editing_command(&ctx, id, ReadOnly);
    draw(&mut app, &ctx, vec![Event::Paste("bad".into())], false);
    assert!(
        ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("markdown_block", id, 0usize))))
            .is_some()
    );
    assert!(app.active().unwrap().markdown.paste_at.is_none());
    app.active_mut().unwrap().markdown_mode = crate::markdown::Mode::Split;
    draw(&mut app, &ctx, vec![], true);
    draw(&mut app, &ctx, vec![Event::Text("bad".into())], false);
    assert!(
        ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("markdown_split_right", id))))
            .is_some()
    );
    assert_eq!(app.active().unwrap().draft_text, original);
}

#[test]
fn gutter_click_bookmarks_without_selecting_and_split_shares_the_lock() {
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        let id = app.active_id.unwrap();
        let original = app.active().unwrap().draft_text.clone();
        let out = draw(&mut app, &ctx, vec![], false);
        let y = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == "2" => {
                    Some(t.pos.y + t.galley.size().y / 2.)
                }
                _ => None,
            })
            .unwrap();
        let gutter = ctx
            .data(|d| {
                d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new((
                    "editor_content_geometry",
                    id,
                )))
            })
            .unwrap()
            .0;
        let pos = egui::pos2(gutter.left() + 5., y);
        for pressed in [true, false] {
            draw(
                &mut app,
                &ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
                false,
            );
        }
        let f = app.active_mut().unwrap();
        assert!(f.editor_state.selection.is_none());
        assert!(f.editor_state.tools.bookmarks.contains(&"猫🙂\r\n".len()));
        f.set_split(&ctx, Some(crate::split::Direction::Rows));
        app.editing_command(&ctx, id, ReadOnly);
        draw(&mut app, &ctx, vec![], true);
        draw(&mut app, &ctx, vec![Event::Paste("bad".into())], false);
        let f = app.active_mut().unwrap();
        f.set_split(&ctx, None);
        assert!(f.editor_state.read_only && f.editor_state.tools.bookmarks.len() == 1);
        assert!(f.draft_text == original);
    }
}

#[test]
fn skip_closer_and_leave_paste_and_ime_alone() {
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        app.active_mut().unwrap().editor_state.pending_selection = Some(2..2);
        draw(&mut app, &ctx, vec![], false);
        for s in ["(", ")"] {
            draw(&mut app, &ctx, vec![Event::Text(s.into())], false);
        }
        draw(&mut app, &ctx, vec![Event::Paste("{".into())], false);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("猫🙂(){\r\n"),
            "large={large}"
        );
        let _ = ctx.run(
            egui::RawInput {
                events: vec![Event::Ime(egui::ImeEvent::Enabled), Event::Text("[".into())],
                ..Default::default()
            },
            |ctx| {
                pair_input(app.active_mut().unwrap(), ctx);
                assert!(ctx.input(|i| {
                    i.events
                        .iter()
                        .any(|e| matches!(e,Event::Text(s) if s=="["))
                }));
            },
        );
    }
    assert_eq!(pair_at("猫{a[()]}", 1), Some((1, 7)));
    assert_eq!(pair_at("猫{a[()]}", 8), Some((1, 7)));
    assert_eq!(pair_at("([)]", 0), None);
}

#[test]
fn locked_copy_stays_selectable_and_edit_keys_and_tools_do_not_mutate() {
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        let original = app.active().unwrap().draft_text.clone();
        let id = app.active_id.unwrap();
        app.editing_command(&ctx, id, ReadOnly);
        let output = draw(&mut app, &ctx, vec![Event::Copy], false);
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|c| matches!(c,egui::OutputCommand::CopyText(s) if s=="猫🙂"))
        );
        for e in [
            Event::Cut,
            Event::Paste("changed".into()),
            Event::Text("!".into()),
            key(Key::Delete, Modifiers::NONE),
            key(Key::Z, Modifiers::COMMAND),
            key(Key::Enter, Modifiers::NONE),
        ] {
            draw(&mut app, &ctx, vec![e], false);
        }
        let f = app.active_mut().unwrap();
        line_commands::apply(f, &ctx, false);
        text_tools::replace_range(f, &ctx, 0..0, "x".into());
        assert!(f.draft_text == original);
        app.editing_command(&ctx, id, ReadOnly);
        draw(&mut app, &ctx, vec![Event::Text("a".into())], false);
        assert!(app.active().unwrap().draft_text != original);
    }
}

#[test]
fn locked_document_allows_find_input_but_rejects_replace_all() {
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        let id = app.active_id.unwrap();
        app.editing_command(&ctx, id, ReadOnly);
        let file = app.active_mut().unwrap();
        let original = file.draft_text.clone();
        file.editor_state.tools.find_open = true;
        file.editor_state.tools.focus_find = Some(false);
        draw(&mut app, &ctx, vec![], false);
        draw(&mut app, &ctx, vec![Event::Text("(".into())], false);
        let tools = &mut app.active_mut().unwrap().editor_state.tools;
        assert_eq!(tools.query, "(");
        tools.query = "hello".into();
        tools.replacement = "bad".into();
        tools.pending_action = Some(4);
        draw(&mut app, &ctx, vec![], false);
        let f = app.active().unwrap();
        assert!(f.draft_text == original);
        assert!(
            f.editor_state
                .tools
                .search_error
                .as_deref()
                .is_some_and(|e| e.contains("Read-only"))
        );
    }
}

#[test]
fn lock_preserves_dirty_buffer_but_prevents_idle_and_manual_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("test.txt");
    std::fs::write(&path, "original").unwrap();
    let mut app = LiteTextApp {
        auto_save_seconds: 1,
        ..Default::default()
    };
    let ctx = Context::default();
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "new".into());
    app.editing_command(&ctx, id, ReadOnly);
    app.auto_save_tick(&ctx);
    assert!(!app.auto_save_state.contains_key(&id));
    assert!(!app.save_file(id));
    assert!(!app.request_save_to(id, tmp.path().join("other.txt")));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
    assert!(app.active().unwrap().has_unsaved_changes());
}

#[test]
fn bookmark_shortcuts_follow_utf8_edits_and_wrap() {
    let f2 = |mods| {
        let mut release = key(Key::F2, mods);
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        vec![key(Key::F2, mods), release]
    };
    for large in [false, true] {
        let (mut app, ctx) = setup(large);
        for pos in [0, 4] {
            app.active_mut().unwrap().editor_state.pending_selection = Some(pos..pos);
            draw(&mut app, &ctx, vec![], false);
            draw(&mut app, &ctx, f2(Modifiers::COMMAND), false);
        }
        assert_eq!(app.active().unwrap().editor_state.tools.bookmarks.len(), 2);
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "前\n".into());
        app.active_mut().unwrap().editor_state.pending_selection = Some(6..6);
        draw(&mut app, &ctx, vec![], false);
        for (mods, line) in [(Modifiers::NONE, 1), (Modifiers::SHIFT, 2)] {
            draw(&mut app, &ctx, f2(mods), false);
            assert_eq!(
                app.active().unwrap().editor_state.cursor_line,
                line,
                "large={large}"
            );
        }
    }
}

#[test]
fn tab_actions_target_clicked_tab_and_window_level_is_reversible() {
    let (mut app, ctx) = setup(false);
    let selected = app.active_id.unwrap();
    app.new_document();
    app.editing_command(&ctx, selected, SelectionTab);
    assert_eq!(app.files.len(), 3);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("猫🙂"));
    assert!(
        app.files[0]
            .draft_text
            .as_deref()
            .unwrap()
            .starts_with("猫🙂\r\n")
    );
    for level in [egui::WindowLevel::AlwaysOnTop, egui::WindowLevel::Normal] {
        let out = ctx.run(Default::default(), |ctx| {
            app.editing_command(ctx, selected, PinWindow)
        });
        assert!(
            out.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::WindowLevel(level))
        );
    }
}
