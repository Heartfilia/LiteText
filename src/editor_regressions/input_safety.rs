use super::*;
use egui::{Event::Ime, ImeEvent::*};

fn fixture(root: &std::path::Path, text: &str) -> (LiteTextApp, PathBuf, egui::Context) {
    let path = root.join("test.log");
    std::fs::write(&path, text).unwrap();
    let mut app = LiteTextApp {
        scratch_dir: Some(root.join("drafts")),
        recovery_path_override: Some(root.join("recovery/session.json")),
        auto_save_seconds: 1,
        ..Default::default()
    };
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    crate::ime::install(&ctx);
    (app, path, ctx)
}

#[test]
fn ime_cancel_and_commit_only_persist_confirmed_text() {
    for lines in [0, 40_000] {
        for (clear, commit) in [(false, false), (true, false), (false, true), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let src = format!("abcdef{}", " sample\n".repeat(lines));
            let (mut app, path, ctx) = fixture(dir.path(), &src);
            select(&ctx, &mut app, 3, 3);
            draw(&ctx, &mut app, vec![egui::Event::Text("!".into())]);
            let before = src.replacen("abc", "abc!", 1);
            select(&ctx, &mut app, 3, 0);
            draw(
                &ctx,
                &mut app,
                vec![Ime(Enabled), Ime(Preedit("nihao".into()))],
            );
            draw(&ctx, &mut app, vec![]);
            assert!(app.active().unwrap().editor_state.composing);
            assert!(app.active().unwrap().draft_text.as_ref() == Some(&before));
            app.write_recovery().unwrap();
            let restored = recovery::load(&app.recovery_path().unwrap())
                .unwrap()
                .unwrap()
                .restore();
            assert!(restored[0].draft_text.as_ref() == Some(&before));
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![key(egui::Key::S, egui::Modifiers::COMMAND)],
                    modifiers: egui::Modifiers::COMMAND,
                    ..Default::default()
                },
                |ctx| {
                    let request = app.handle_shortcuts(ctx);
                    assert!(request.is_none());
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En)
                    });
                    app.finish_shortcut_save(ctx, request);
                },
            );
            assert!(std::fs::read(&path).unwrap() == src.as_bytes());
            if clear {
                draw(&ctx, &mut app, vec![Ime(Preedit(String::new()))]);
            }
            draw(&ctx, &mut app, vec![Ime(Disabled)]);
            assert!(app.active().unwrap().draft_text.as_ref() == Some(&before));
            let cursor = app.active().unwrap().editor_state.cursor.unwrap();
            assert_eq!((cursor.secondary.index, cursor.primary.index), (3, 0));
            if commit {
                draw(
                    &ctx,
                    &mut app,
                    vec![Ime(Commit("你好".into())), Ime(Disabled)],
                );
            }
            draw(&ctx, &mut app, vec![]);
            app.auto_save_tick(&ctx);
            for (_, since) in app.auto_save_state.values_mut() {
                *since -= std::time::Duration::from_secs(2);
            }
            draw(&ctx, &mut app, vec![]);
            app.auto_save_tick(&ctx);
            let expected = if commit {
                before.replacen("abc", "你好", 1)
            } else {
                before
            };
            assert!(
                app.active().unwrap().draft_text.as_ref() == Some(&expected),
                "wrong committed buffer"
            );
            assert!(
                std::fs::read(path).unwrap() == expected.as_bytes(),
                "lines={lines} clear={clear} commit={commit}"
            );
        }
    }
}

#[test]
fn wheel_then_ime_uses_document_cursor_in_both_scroll_modes() {
    use eframe::App;
    for mode in [scroll_motion::Feel::Classic, scroll_motion::Feel::Smooth] {
        for (a, b, preedit) in [(2, 2, true), (2, 5, false), (5, 2, true)] {
            let dir = tempfile::tempdir().unwrap();
            let src = "alpha beta gamma\n".repeat(25_000);
            let (mut app, path, ctx) = fixture(dir.path(), &src);
            app.scrolling.feel = mode;
            app.active_mut().unwrap().editor_state.tools.wrap = a > b;
            if a == 5 {
                app.active_mut()
                    .unwrap()
                    .set_split(&ctx, Some(split::Direction::Columns));
            }
            select(&ctx, &mut app, a, b);
            for i in 0..35 {
                let mut raw = egui::RawInput {
                    events: vec![egui::Event::PointerMoved(egui::pos2(175., 200.))],
                    ..Default::default()
                };
                if i < 10 {
                    raw.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., -360.),
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                app.raw_input_hook(&ctx, &mut raw);
                draw(&ctx, &mut app, raw.events);
            }
            assert_eq!(
                app.active()
                    .unwrap()
                    .editor_state
                    .cursor
                    .unwrap()
                    .primary
                    .index,
                b
            );
            let id = app.active().unwrap().editor_key();
            let (_, offset, _) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                        "editor_scroll_geometry",
                        id,
                    )))
                })
                .unwrap();
            assert!(
                offset.y > 600.,
                "test needs the cursor outside the viewport"
            );
            if preedit {
                let out = draw(
                    &ctx,
                    &mut app,
                    vec![Ime(Enabled), Ime(Preedit("ni".into()))],
                );
                let anchor = out.platform_output.ime.unwrap().rect;
                assert!(
                    anchor.top() >= 0. && anchor.bottom() <= 600.,
                    "{mode:?}: {anchor:?}"
                );
            }
            draw(
                &ctx,
                &mut app,
                vec![Ime(Commit("你".into())), Ime(Disabled)],
            );
            let mut expected = src.clone();
            expected.replace_range(a.min(b)..a.max(b), "你");
            assert!(
                app.active().unwrap().draft_text.as_ref() == Some(&expected),
                "{mode:?} {a} {b}"
            );
            assert!(app.save_file(app.active_id.unwrap()));
            assert!(std::fs::read(path).unwrap() == expected.as_bytes());
            draw(
                &ctx,
                &mut app,
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            );
            assert!(app.active().unwrap().draft_text.as_ref() == Some(&src));
            draw(
                &ctx,
                &mut app,
                vec![key(
                    egui::Key::Z,
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                )],
            );
            assert!(app.active().unwrap().draft_text.as_ref() == Some(&expected));
        }
    }
}

#[test]
fn bulk_paste_honors_same_frame_input_and_undo() {
    use egui::Key::*;
    for lines in [1, 80_000] {
        for action in [A, ArrowRight, Backspace] {
            let dir = tempfile::tempdir().unwrap();
            let src = "abc\n".repeat(lines);
            let (mut app, path, ctx) = fixture(dir.path(), &src);
            let payload = "test\n".repeat(if lines == 1 { 60_000 } else { 14_000 });
            let (start, end) = if action == ArrowRight { (3, 0) } else { (1, 1) };
            select(&ctx, &mut app, start, end);
            let mods = if action == A {
                egui::Modifiers::COMMAND
            } else {
                egui::Modifiers::NONE
            };
            draw(
                &ctx,
                &mut app,
                vec![key(action, mods), egui::Event::Paste(payload.clone())],
            );
            let mut expected = src.clone();
            expected.replace_range(
                match action {
                    A => 0..src.len(),
                    ArrowRight => 3..3,
                    _ => 0..1,
                },
                &payload,
            );
            assert!(
                app.active().unwrap().draft_text.as_ref() == Some(&expected),
                "{lines} {action:?}"
            );
            assert!(app.save_file(app.active_id.unwrap()));
            assert!(std::fs::read(path).unwrap() == expected.as_bytes());
            draw(&ctx, &mut app, vec![key(Z, egui::Modifiers::COMMAND)]);
            let before_paste = if action == Backspace { &src[1..] } else { &src };
            assert!(
                app.active().unwrap().draft_text.as_deref() == Some(before_paste),
                "undo: {lines} {action:?}"
            );
        }
    }
}
