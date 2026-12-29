//! Exercise the real event routing, including the frame where global and local
//! selection handling meet. Every document and disk target here is synthetic.
use super::*;
use egui::{Event, ImeEvent, Key, Modifiers};

fn assert_body(app: &LiteTextApp, expected: &str) {
    let file = app.active().unwrap();
    let actual = file.draft_text.as_deref().unwrap();
    assert!(
        actual == expected,
        "unexpected document: {} bytes, expected {}",
        actual.len(),
        expected.len()
    );
    assert_eq!(file.character_count, expected.chars().count());
    if file.editor_state.large.active {
        let large = &file.editor_state.large;
        assert_eq!(large.indexed_len, Some(expected.len()));
        assert_eq!(large.newlines, line_endings::Counts::of(expected));
        assert_eq!(large.utf16_units, expected.encode_utf16().count());
    }
}

fn ime_start() -> Vec<Event> {
    vec![
        Event::Ime(ImeEvent::Enabled),
        Event::Ime(ImeEvent::Preedit("ni".into())),
    ]
}

#[test]
fn preedit_backspace_and_delete_never_cut_the_global_selection() {
    for source in [
        "中🙂\r\n".repeat(40_000),
        format!("{}\r\nTAIL", "x".repeat(110_000)),
    ] {
        let ctx = egui::Context::default();
        let mut app = document(&source);
        select(&ctx, &mut app, 90_000, 2);
        draw(&ctx, &mut app, ime_start());
        for k in [Key::Backspace, Key::Delete, Key::ArrowRight] {
            draw(&ctx, &mut app, vec![key(k, Modifiers::NONE)]);
            assert_body(&app, &source);
            assert_eq!(app.active().unwrap().editor_state.large.revision, 0);
        }
        draw(&ctx, &mut app, vec![Event::Ime(ImeEvent::Disabled)]);
        let cursor = app.active().unwrap().editor_state.cursor.unwrap();
        assert_eq!((cursor.secondary.index, cursor.primary.index), (90_000, 2));
        assert_body(&app, &source);
    }
}

#[test]
fn preedit_cannot_restore_an_old_selection_after_repositioning() {
    let source = format!("{}\nTAIL", "x".repeat(110_000));
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 3, 80_000);
    draw(&ctx, &mut app, ime_start());
    let at = source.len() - 1;
    select(&ctx, &mut app, at, at);
    draw(
        &ctx,
        &mut app,
        vec![Event::Ime(ImeEvent::Commit("你".into()))],
    );
    let mut expected = source.clone();
    expected.insert(at, '你');
    assert_body(&app, &expected);
    draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_body(&app, &source);
}

#[test]
fn pending_jump_supersedes_previous_wide_selection_before_paste() {
    for source in [
        "a🙂\r\n".repeat(40_000),
        format!("{}\nTAIL", "x".repeat(110_000)),
    ] {
        let ctx = egui::Context::default();
        let mut app = document(&source);
        select(&ctx, &mut app, 0, 80_000);
        let end = source.chars().count();
        app.active_mut().unwrap().editor_state.pending_selection = Some(end..end);
        draw(&ctx, &mut app, vec![Event::Paste("!".into())]);
        assert_body(&app, &format!("{source}!"));
        draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_body(&app, &source);
    }
}

#[test]
fn paste_before_document_navigation_stays_at_original_insertion_point() {
    let source = "abc中🙂\r\n".repeat(30_000);
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 2, 2);
    draw(
        &ctx,
        &mut app,
        vec![Event::Paste("X".into()), key(Key::End, Modifiers::CTRL)],
    );
    let mut expected = source.clone();
    expected.insert(2, 'X');
    assert_body(&app, &expected);
    assert_eq!(
        app.active()
            .unwrap()
            .editor_state
            .cursor
            .unwrap()
            .primary
            .index,
        expected.chars().count()
    );
}

#[test]
fn cut_paste_and_undo_in_one_frame_preserve_the_intermediate_revision() {
    let source = "abc中🙂\r\n".repeat(30_000);
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 1, 3);
    let result = draw(
        &ctx,
        &mut app,
        vec![
            Event::Cut,
            Event::Paste("新".into()),
            key(Key::Z, Modifiers::COMMAND),
        ],
    );
    assert!(
        result
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(v) if v == "bc"))
    );
    let mut cut = source.clone();
    cut.replace_range(1..3, "");
    assert_body(&app, &cut);
    draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_body(&app, &source);
}

#[test]
fn plain_cut_without_a_selection_does_not_delete_a_chunked_line() {
    for length in [15, 110_000] {
        let source = format!("{}\r\nTAIL", "x".repeat(length));
        let ctx = egui::Context::default();
        let mut app = document(&source);
        select(&ctx, &mut app, 2, 2);
        draw(&ctx, &mut app, vec![Event::Cut]);
        assert_body(&app, &source);
    }
}

#[test]
fn shift_typing_cannot_leave_a_hidden_selection_for_bulk_paste() {
    let source = "abc中🙂\r\n".repeat(30_000);
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 2, 2);
    draw(
        &ctx,
        &mut app,
        vec![key(Key::X, Modifiers::SHIFT), Event::Text("X".into())],
    );
    let payload = "add\n".repeat(17_000);
    let mut expected = source.clone();
    expected.insert_str(2, &format!("X{payload}"));
    draw(&ctx, &mut app, vec![Event::Paste(payload)]);
    assert_body(&app, &expected);
    draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_body(&app, &source.replacen("ab", "abX", 1));
}

fn start_of_tail(ctx: &egui::Context, app: &mut LiteTextApp) -> egui::Pos2 {
    let output = draw(ctx, app, vec![]);
    output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().ends_with("\nTAIL") => {
                let row = t.galley.rows.last().unwrap();
                Some(t.pos + egui::vec2(1., row.rect.center().y))
            }
            _ => None,
        })
        .unwrap()
}

fn press(pos: egui::Pos2) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }
}

fn release(pos: egui::Pos2) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn focus_click_then_enter_uses_the_new_position_and_document_ending() {
    let body = format!("    {}", "中🙂".repeat(20_000));
    let source = format!("{body}\r\nTAIL");
    for focused in [false, true] {
        let ctx = egui::Context::default();
        let mut app = document(&source);
        app.active_mut().unwrap().line_ending = line_endings::LineEnding::Crlf;
        if focused {
            select(&ctx, &mut app, 5, 5);
        } else {
            draw(&ctx, &mut app, vec![]);
        }
        let pos = start_of_tail(&ctx, &mut app);
        draw(
            &ctx,
            &mut app,
            vec![
                Event::PointerMoved(pos),
                press(pos),
                key(Key::Enter, Modifiers::NONE),
            ],
        );
        assert_body(&app, &format!("{body}\r\n\r\nTAIL"));
        draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_body(&app, &source);
    }
}

#[test]
fn first_click_and_composition_do_not_send_backspace_to_the_document() {
    for length in [12, 110_000] {
        let source = format!("{}\nTAIL", "x".repeat(length));
        let ctx = egui::Context::default();
        let mut app = document(&source);
        draw(&ctx, &mut app, vec![]);
        let pos = start_of_tail(&ctx, &mut app);
        let mut events = vec![Event::PointerMoved(pos), press(pos)];
        events.extend(ime_start());
        events.push(key(Key::Backspace, Modifiers::NONE));
        draw(&ctx, &mut app, events);
        assert_body(&app, &source);
        assert!(app.active().unwrap().editor_state.composing);
        let out = draw(&ctx, &mut app, vec![]);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().ends_with("\nniTAIL"))), "missing preview for {length}");
        draw(&ctx, &mut app, vec![Event::Ime(ImeEvent::Disabled)]);
        assert_body(&app, &source);
        assert!(!app.active().unwrap().editor_state.composing);
    }
}

#[test]
fn composition_on_a_chunked_line_paints_without_committing_until_confirmation() {
    let source = format!("{}\nTAIL", "x".repeat(110_000));
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 2, 2);
    let output = draw(&ctx, &mut app, ime_start());
    assert!(
        output.shapes.iter().any(
            |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with("xxnix"))
        )
    );
    assert_body(&app, &source);
    draw(
        &ctx,
        &mut app,
        vec![Event::Ime(ImeEvent::Commit("你".into()))],
    );
    let expected = source.replacen("xx", "xx你", 1);
    assert_body(&app, &expected);
    let output = draw(&ctx, &mut app, vec![]);
    assert!(
        output.shapes.iter().any(
            |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with("xx你x"))
        )
    );
    assert_body(&app, &expected);
}

#[test]
fn paste_before_click_and_typing_after_click_modify_two_distinct_positions() {
    for source in [
        format!("{}\nTAIL", "x".repeat(110_000)),
        format!("xx\nTAIL{}", "\nabc".repeat(70_000)),
    ] {
        let ctx = egui::Context::default();
        let mut app = document(&source);
        select(&ctx, &mut app, 1, 1);
        let out = draw(&ctx, &mut app, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains("\nTAIL") => {
                    Some(t.pos + egui::vec2(1., t.galley.rows[1].rect.center().y))
                }
                _ => None,
            })
            .unwrap();
        draw(
            &ctx,
            &mut app,
            vec![
                Event::Paste("P".into()),
                Event::PointerMoved(pos),
                press(pos),
                Event::Text("Q".into()),
            ],
        );
        let prefix = source.replacen('x', "xP", 1);
        assert_body(&app, &prefix.replacen("TAIL", "QTAIL", 1));
        draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_body(&app, &prefix);
        draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_body(&app, &source);
    }
}

#[test]
fn crlf_join_keeps_adjacent_text_and_undo_restores_both_bytes() {
    for body in [
        "a中🙂".into(),
        "中🙂".repeat(20_000),
        "a🙂\n".repeat(60_000) + "last",
    ] {
        let source = format!("{body}\r\nTAIL");
        let end = body.chars().count();
        for (at, k) in [(end + 2, Key::Backspace), (end, Key::Delete)] {
            let ctx = egui::Context::default();
            let mut app = document(&source);
            select(&ctx, &mut app, at, at);
            draw(&ctx, &mut app, vec![key(k, Modifiers::NONE)]);
            assert_body(&app, &format!("{body}TAIL"));
            assert_eq!(
                app.active()
                    .unwrap()
                    .editor_state
                    .cursor
                    .unwrap()
                    .primary
                    .index,
                end
            );
            draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
            assert_body(&app, &source);
        }
    }
}

#[test]
fn word_line_and_gutter_selections_with_same_frame_cut_use_source_bytes() {
    let body = "x".repeat(110_000);
    let source = format!("{body}\r\nTAIL");
    for clicks in [2, 3, 1] {
        let ctx = egui::Context::default();
        let mut app = document(&source);
        select(&ctx, &mut app, 0, 0);
        let output = draw(&ctx, &mut app, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().ends_with("\nTAIL") => {
                    let row = &t.galley.rows[0];
                    Some(
                        t.pos + egui::vec2(if clicks == 1 { -9. } else { 8. }, row.rect.center().y),
                    )
                }
                _ => None,
            })
            .unwrap();
        for _ in 1..clicks {
            draw(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(pos), press(pos), release(pos)],
            );
        }
        draw(&ctx, &mut app, vec![Event::PointerMoved(pos), press(pos)]);
        let out = draw(&ctx, &mut app, vec![release(pos), Event::Cut]);
        let end = body.len() + if clicks == 2 { 0 } else { 2 };
        assert!(
            out.platform_output
                .commands
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::CopyText(v) if v == &source[..end])),
            "{clicks} click(s)"
        );
        assert_body(&app, &source[end..]);
        draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_body(&app, &source);
        draw(
            &ctx,
            &mut app,
            vec![key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)],
        );
        assert_body(&app, &source[end..]);
    }
}

#[test]
fn focus_click_and_backspace_cannot_remove_the_omitted_line_tail() {
    let body = "中🙂".repeat(20_000);
    let source = format!("{body}\nTAIL");
    let ctx = egui::Context::default();
    let mut app = document(&source);
    draw(&ctx, &mut app, vec![]);
    let pos = start_of_tail(&ctx, &mut app);
    draw(
        &ctx,
        &mut app,
        vec![
            Event::PointerMoved(pos),
            press(pos),
            key(Key::Backspace, Modifiers::NONE),
        ],
    );
    assert_body(&app, &format!("{body}TAIL"));
    draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_body(&app, &source);
}

#[test]
fn pointer_then_paste_cannot_replace_the_previous_document_selection() {
    let body = "x".repeat(110_000);
    let source = format!("{body}\nTAIL");
    let ctx = egui::Context::default();
    let mut app = document(&source);
    select(&ctx, &mut app, 0, 0);
    draw(&ctx, &mut app, vec![key(Key::A, Modifiers::COMMAND)]);
    let pos = start_of_tail(&ctx, &mut app);
    draw(
        &ctx,
        &mut app,
        vec![
            Event::PointerMoved(pos),
            press(pos),
            Event::Paste("!".into()),
        ],
    );
    assert_body(&app, &format!("{body}\n!TAIL"));
    assert_eq!(
        app.active()
            .unwrap()
            .editor_state
            .cursor
            .unwrap()
            .primary
            .index,
        body.len() + 2
    );
}

#[test]
fn split_focus_edit_undo_and_recovery_keep_every_omitted_byte() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("source.txt");
    let source = format!("{}\r\nTAIL", "中🙂".repeat(40_000));
    let edited = source.replace("TAIL", "新TAIL");
    std::fs::write(&path, &source).unwrap();
    let workspace = || LiteTextApp {
        scratch_dir: Some(root.join("drafts")),
        recovery_path_override: Some(root.join("session.json")),
        ..Default::default()
    };
    let mut app = workspace();
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    let id = app.active_id.unwrap();
    app.active_mut()
        .unwrap()
        .set_split(&ctx, Some(split::Direction::Columns));
    select(&ctx, &mut app, 0, 0);
    draw(&ctx, &mut app, vec![key(Key::A, Modifiers::COMMAND)]);
    let output = draw(&ctx, &mut app, vec![]);
    let right = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.pos.x > 400. && t.galley.text().ends_with("\nTAIL") => {
                Some(t.pos + egui::vec2(1., t.galley.rows.last().unwrap().rect.center().y))
            }
            _ => None,
        })
        .unwrap();
    draw(
        &ctx,
        &mut app,
        vec![
            Event::PointerMoved(right),
            press(right),
            Event::Paste("新".into()),
        ],
    );
    draw(
        &ctx,
        &mut app,
        vec![Event::PointerButton {
            pos: right,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(app.active().unwrap().editor_key(), !id);
    assert_body(&app, &edited);
    draw(&ctx, &mut app, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_body(&app, &source);
    assert!(!app.active().unwrap().has_unsaved_changes());
    draw(
        &ctx,
        &mut app,
        vec![key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)],
    );
    assert_body(&app, &edited);
    app.write_recovery().unwrap();
    drop(app);
    let mut restored = workspace();
    restored.restore_session();
    assert_body(&restored, &edited);
    assert!(restored.active().unwrap().has_unsaved_changes());
    assert!(std::fs::read(&path).unwrap() == source.as_bytes());
    assert!(restored.save_file(restored.active_id.unwrap()));
    assert!(std::fs::read(&path).unwrap() == edited.as_bytes());
}

#[test]
fn preedit_tab_change_and_close_only_recover_committed_text() {
    let root = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        scratch_dir: Some(root.path().join("drafts")),
        recovery_path_override: Some(root.path().join("session.json")),
        ..Default::default()
    };
    app.new_document();
    let source = format!("{}\r\n尾", "abc🙂".repeat(50_000));
    let original = app.active_id.unwrap();
    let file = app.active_mut().unwrap();
    file.draft_text = Some(source.clone());
    file.sync_draft();
    select(&ctx, &mut app, 80_000, 1);
    draw(&ctx, &mut app, ime_start());
    draw(&ctx, &mut app, vec![key(Key::Backspace, Modifiers::NONE)]);
    app.new_document();
    select(&ctx, &mut app, 0, 0);
    draw(&ctx, &mut app, vec![Event::Text("peer".into())]);
    app.write_recovery().unwrap();
    let session = recovery::load(&app.recovery_path().unwrap())
        .unwrap()
        .unwrap()
        .restore();
    assert_eq!(session.len(), 2);
    assert!(
        session
            .iter()
            .any(|f| f.id == original && f.draft_text.as_ref() == Some(&source))
    );
    assert!(
        session
            .iter()
            .any(|f| f.draft_text.as_deref() == Some("peer"))
    );
    app.request_tab_action(TabAction::Close(original));
    assert!(app.pending_close.is_some());
    assert_eq!(app.files.len(), 2);
}
