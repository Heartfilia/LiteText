use super::*;
use crate::TabCloseMode;

#[test]
fn close_tab_settings_offer_all_six_modes_with_unclipped_labels() {
    for lang in Lang::ALL {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut app = LiteTextApp {
            lang,
            ..Default::default()
        };
        let id = egui::Id::new("settings_tab_close_mode");
        let run = |app: &mut LiteTextApp| {
            ctx.run(input(vec![]), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.shortcuts_ui(ui, &crate::DARK));
            })
        };
        let t = tr(lang);
        let modes = [
            (TabCloseMode::DoubleClick, t.close_tab_double),
            (TabCloseMode::MiddleClick, t.close_tab_middle),
            (TabCloseMode::DoubleOrMiddle, t.close_tab_both),
            (TabCloseMode::Button, t.close_tab_button),
            (TabCloseMode::ButtonOrDouble, t.close_tab_button_double),
            (TabCloseMode::ButtonOrMiddle, t.close_tab_button_middle),
        ];
        for (mode, label) in modes {
            assert_eq!(mode.label(lang), label);
            app.tab_close_mode = mode;
            let output = run(&mut app);
            let chip = ctx
                .data(|d| d.get_temp::<egui::Rect>(id.with("button_rect")))
                .unwrap();
            let text = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => Some(text),
                    _ => None,
                })
                .expect("selected mode must be painted");
            assert!(text.galley.size().x + 56.0 <= chip.width() + 1.0);
            ctx.memory_mut(|m| m.open_popup(id));
            run(&mut app);
            run(&mut app);
            let option = ctx
                .data(|d| d.get_temp::<egui::Rect>(id.with(("option_rect", label.to_owned()))))
                .expect("all six modes must appear in the dropdown");
            app.tab_close_mode = TabCloseMode::DoubleClick;
            for pressed in [true, false] {
                let _ = ctx.run(
                    input(vec![
                        egui::Event::PointerMoved(option.center()),
                        egui::Event::PointerButton {
                            pos: option.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ]),
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.shortcuts_ui(ui, &crate::DARK));
                    },
                );
            }
            assert_eq!(app.tab_close_mode, mode);
        }
        if lang == Lang::En {
            assert_eq!(t.close_tab_button, "Button");
            assert_eq!(t.close_tab_button_double, "Button + double-click");
            assert_eq!(t.close_tab_button_middle, "Button + middle-click");
        } else {
            assert_eq!(t.close_tab_button, "标签按钮关闭");
            assert_eq!(t.close_tab_button_double, "标签按钮+双击关闭");
            assert_eq!(t.close_tab_button_middle, "标签按钮+中键关闭");
        }
    }
}

#[test]
fn escape_exits_continuous_marker_without_removing_marks() {
    for pen in [0, crate::text_tools::CONCEAL] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("marked".into());
        file.editor_state.tools.pen = Some(pen);
        file.editor_state.tools.pen_menu = true;
        file.editor_state.tools.marks.push(crate::text_tools::Mark {
            range: 0..6,
            color: pen,
        });
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                app.handle_shortcuts(ctx);
            },
        );
        let file = app.active().unwrap();
        assert!(file.editor_state.tools.pen.is_none());
        assert!(!file.editor_state.tools.pen_menu);
        assert_eq!(
            file.editor_state.tools.marks,
            vec![crate::text_tools::Mark {
                range: 0..6,
                color: pen
            }]
        );
        assert_eq!(file.draft_text.as_deref(), Some("marked"));
    }
}

#[test]
fn workspace_zoom_accepts_plus_equals_is_bounded_persistent_and_configurable() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    for key in [Key::Plus, Key::Equals] {
        for shift in [false, true] {
            let before = app.workspace_font_size;
            let mut modifiers = Modifiers::COMMAND;
            modifiers.shift = shift;
            let _ = ctx.run(
                input(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }]),
                |ctx| {
                    ctx.options_mut(|o| o.zoom_with_keyboard = false);
                    app.handle_shortcuts(ctx);
                },
            );
            assert_eq!(app.workspace_font_size, before + 1.0);
        }
    }
    for _ in 0..100 {
        app.zoom_workspace(1.0, &ctx);
    }
    assert_eq!(app.workspace_font_size, 32.0);
    for _ in 0..100 {
        app.zoom_workspace(-1.0, &ctx);
    }
    assert_eq!(app.workspace_font_size, 10.0);
    assert_eq!(ctx.zoom_factor(), 1.0);
    let restored: LiteTextApp =
        serde_json::from_str(&serde_json::to_string(&app).unwrap()).unwrap();
    assert_eq!(restored.workspace_font_size, 10.0);
    assert_eq!(
        serde_json::from_str::<LiteTextApp>("{}")
            .unwrap()
            .workspace_font_size,
        14.0
    );
    let custom = KeyboardShortcut::new(Modifiers::ALT, Key::F8);
    app.shortcut_keys.set(Action::ZoomIn, custom).unwrap();
    let _ = ctx.run(input(vec![key(Action::ZoomIn)]), |ctx| {
        app.handle_shortcuts(ctx);
    });
    assert_eq!(app.workspace_font_size, 10.0);
    let _ = ctx.run(
        input(vec![egui::Event::Key {
            key: Key::F8,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::ALT,
        }]),
        |ctx| {
            app.handle_shortcuts(ctx);
        },
    );
    assert_eq!(app.workspace_font_size, 11.0);
}

#[test]
fn bindings_highlight_clear_to_clickable_blank_and_can_be_reassigned() {
    for delete in [Key::Delete, Key::Backspace] {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut app = LiteTextApp {
            show_settings: true,
            shortcuts_page: true,
            ..Default::default()
        };
        let run = |app: &mut LiteTextApp, events| {
            ctx.run(input(events), |ctx| app.settings_window(ctx, &crate::DARK))
        };
        let click = |app: &mut LiteTextApp, rect: egui::Rect| {
            for pressed in [true, false] {
                run(
                    app,
                    vec![
                        egui::Event::PointerMoved(rect.center()),
                        egui::Event::PointerButton {
                            pos: rect.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let binding_rect = || {
            ctx.data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new((
                    "shortcut_binding_rect",
                    Action::Save as usize,
                )))
            })
            .unwrap()
        };
        run(&mut app, vec![]);
        run(&mut app, vec![]);
        click(&mut app, binding_rect());
        assert_eq!(app.shortcut_recording, Some(Action::Save));
        let output = run(&mut app, vec![]);
        let rect = binding_rect();
        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(r) if r.rect == rect.expand(2.0) && r.stroke.color == crate::DARK.accent
        )));
        run(
            &mut app,
            vec![egui::Event::Key {
                key: delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(app.shortcut_keys.binding(Action::Save).is_none());
        assert!(app.shortcut_recording.is_none());
        let output = run(&mut app, vec![]);
        let blank = binding_rect();
        assert!(blank.width() >= 90.0);
        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if blank.contains(text.pos)
        )));
        let restored: LiteTextApp =
            serde_json::from_str(&serde_json::to_string(&app).unwrap()).unwrap();
        assert!(restored.shortcut_keys.binding(Action::Save).is_none());
        app.show_settings = false;
        app.new_document();
        let mut saved = None;
        let _ = ctx.run(input(vec![key(Action::Save)]), |ctx| {
            saved = app.handle_shortcuts(ctx);
        });
        assert!(saved.is_none());
        app.show_settings = true;
        run(&mut app, vec![]);
        run(&mut app, vec![]);
        click(&mut app, binding_rect());
        assert_eq!(app.shortcut_recording, Some(Action::Save));
        run(&mut app, vec![key(Action::Open)]);
        assert!(app.shortcut_error.is_some());
        assert_eq!(app.shortcut_recording, Some(Action::Save));
        assert!(app.shortcut_keys.binding(Action::Save).is_none());
        let new_key = egui::Event::Key {
            key: Key::F8,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, vec![new_key.clone()]);
        assert_eq!(
            app.shortcut_keys.binding(Action::Save),
            Some(KeyboardShortcut::new(Modifiers::NONE, Key::F8))
        );
        assert!(app.shortcut_recording.is_none() && app.shortcut_error.is_none());
        app.show_settings = false;
        let _ = ctx.run(input(vec![new_key]), |ctx| {
            saved = app.handle_shortcuts(ctx);
        });
        assert!(saved.is_some_and(|request| !request.save_as));
    }
}

#[test]
fn unbound_native_keys_stay_disabled_and_legacy_configuration_still_loads() {
    let mut map = Keymap::default();
    map.clear(Action::Copy);
    map.set(Action::Save, Action::Copy.binding()).unwrap(); // Cleared keys are available to other actions.
    let json = r#"{"overrides":{"Save":{"modifiers":{"alt":false,"ctrl":false,"shift":true,"mac_cmd":false,"command":true},"logical_key":"S"}}}"#;
    let legacy: Keymap = serde_json::from_str(json).unwrap();
    assert_eq!(legacy.binding(Action::SaveAs), None);
    assert!(legacy.conflict(Action::Save).is_none());
    assert_eq!(
        legacy.binding(Action::Save),
        Some(KeyboardShortcut::new(
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::S
        ))
    );
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    app.shortcut_keys.clear(Action::Copy);
    let _ = ctx.run(input(vec![key(Action::Copy)]), |ctx| {
        app.handle_shortcuts(ctx);
        assert!(!ctx.input(|i| i.events.contains(&egui::Event::Copy)));
    });
    app.shortcut_keys = Keymap::default();
    assert_eq!(
        app.shortcut_keys.binding(Action::Copy),
        Some(Action::Copy.binding())
    );
}

#[test]
fn keycaps_use_keyboard_symbols_but_keep_enter_and_delete_names() {
    for mac in [true, false] {
        for (key, legend) in [
            (Key::Comma, ","),
            (Key::Questionmark, "?"),
            (Key::Slash, "/"),
            (Key::Backslash, "\\"),
            (Key::Quote, "'"),
            (Key::Semicolon, ";"),
            (Key::OpenBracket, "["),
            (Key::CloseBracket, "]"),
            (Key::OpenCurlyBracket, "{"),
            (Key::CloseCurlyBracket, "}"),
            (Key::Backtick, "`"),
            (Key::Minus, "-"),
            (Key::Equals, "="),
            (Key::ArrowLeft, "←"),
            (Key::ArrowRight, "→"),
            (Key::ArrowUp, "↑"),
            (Key::ArrowDown, "↓"),
            (Key::Tab, "⇥"),
            (Key::Space, "␣"),
            (Key::Escape, "⎋"),
            (Key::Enter, "Enter"),
            (Key::Delete, "Delete"),
            (Key::F3, "F3"),
            (Key::A, "A"),
        ] {
            assert_eq!(key_legend(key, mac), legend);
        }
        let ctx = egui::Context::default();
        let output = ctx.run(input(vec![]), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for action in [
                    Action::Settings,
                    Action::Comment,
                    Action::NextTab,
                    Action::Replace,
                ] {
                    shortcut_row(
                        ui,
                        action,
                        Some(action.binding_for(mac)),
                        false,
                        None,
                        Lang::ZhCn,
                        &crate::DARK,
                    );
                }
            });
        });
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        for symbol in [",", "/", "⇥", "Enter"] {
            assert!(labels.contains(&symbol));
        }
        for old in ["Comma", "Questionmark", "Tab"] {
            assert!(!labels.contains(&old));
        }
    }
    assert_eq!(key_legend(Key::Backspace, true), "Delete");
}

fn input(mut events: Vec<egui::Event>) -> egui::RawInput {
    let releases: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } => Some(egui::Event::Key {
                key: *key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: *modifiers,
            }),
            _ => None,
        })
        .collect();
    events.extend(releases);
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1080.0, 720.0),
        )),
        events,
        ..Default::default()
    }
}

fn key(action: Action) -> egui::Event {
    let binding = action.binding();
    chord(binding)
}

fn chord(binding: KeyboardShortcut) -> egui::Event {
    egui::Event::Key {
        key: binding.logical_key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: binding.modifiers,
    }
}

#[test]
fn new_defaults_respect_legacy_owners_and_can_be_remapped_or_cleared() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    app.new_document();
    let mut map = Keymap::default();
    map.overrides
        .insert(Action::Save, Some(Action::SaveAs.binding()));
    map.overrides
        .insert(Action::Find, Some(Action::GoToLine.binding()));
    map.overrides
        .insert(Action::New, Some(Action::SelectNextOccurrence.binding()));
    map.overrides
        .insert(Action::Open, Some(Action::FolderSearch.binding()));
    map.overrides
        .insert(Action::Close, Some(Action::SaveAll.binding()));
    let roundtrip = |map: &Keymap| {
        serde_json::from_str::<Keymap>(&serde_json::to_string(map).unwrap()).unwrap()
    };
    app.shortcut_keys = roundtrip(&map);
    let _ = ctx.run(
        input(vec![key(Action::GoToLine), key(Action::SaveAs)]),
        |ctx| {
            let save = app.handle_shortcuts(ctx).unwrap();
            assert!(!save.save_as);
            assert_eq!(
                app.active().unwrap().editor_state.tools.focus_find,
                Some(false)
            );
        },
    );
    for (action, owner) in [
        (Action::SaveAs, Action::Save),
        (Action::GoToLine, Action::Find),
        (Action::SelectNextOccurrence, Action::New),
        (Action::FolderSearch, Action::Open),
        (Action::SaveAll, Action::Close),
    ] {
        assert!(app.shortcut_keys.binding(action).is_none());
        assert_eq!(app.shortcut_keys.set(action, action.binding()), Err(owner));
    }
    let custom = KeyboardShortcut::new(Modifiers::ALT, Key::F8);
    app.shortcut_keys.set(Action::GoToLine, custom).unwrap();
    app.shortcut_keys = roundtrip(&app.shortcut_keys);
    let _ = ctx.run(input(vec![chord(custom)]), |ctx| {
        app.handle_shortcuts(ctx);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new(("jump_line", app.active_id.unwrap())))));
    });
    app.shortcut_keys.clear(Action::GoToLine);
    assert_eq!(
        roundtrip(&app.shortcut_keys).binding(Action::GoToLine),
        None
    );
}

fn editor_frame(ctx: &egui::Context, app: &mut LiteTextApp, events: Vec<egui::Event>) {
    let _ = ctx.run(input(events), |ctx| {
        let save = app.handle_shortcuts(ctx);
        let focus = app.focus_editor.take() == app.active_id;
        egui::CentralPanel::default().show(ctx, |ui| {
            crate::draft_editor(ui, app.active_mut().unwrap(), &crate::DARK, focus, Lang::En);
        });
        app.finish_shortcut_save(ctx, save);
    });
}

#[test]
fn multi_edit_shortcuts_append_wrap_and_commit_across_editor_windows() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let middle = "unchanged\r\n".repeat(if large { 30_000 } else { 1 });
        let original = format!("词语 词语表\r\n{middle}词语");
        let file = app.active_mut().unwrap();
        file.draft_text = Some(original.clone());
        file.sync_draft();
        let end = original.chars().count();
        file.editor_state.pending_selection = Some(end..end);
        editor_frame(&ctx, &mut app, vec![]);
        let id = egui::Id::new(if large { "large_editor" } else { "draft_editor" })
            .with(app.active_id.unwrap());
        ctx.memory_mut(|m| m.request_focus(id));
        editor_frame(&ctx, &mut app, vec![]);
        editor_frame(&ctx, &mut app, vec![key(Action::SelectNextOccurrence)]);
        assert_eq!(app.active().unwrap().editor_state.selected_characters, 2);
        editor_frame(&ctx, &mut app, vec![key(Action::SelectNextOccurrence)]);
        assert_eq!(app.active().unwrap().editor_state.selected_characters, 4);
        editor_frame(&ctx, &mut app, vec![egui::Event::Text("A".into())]);
        let once = format!("A 词语表\r\n{middle}A");
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&once));
        editor_frame(&ctx, &mut app, vec![egui::Event::Paste("好".into())]);
        let twice = format!("A好 词语表\r\n{middle}A好");
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&twice));
        editor_frame(&ctx, &mut app, vec![key(Action::Undo)]);
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&once));
        editor_frame(&ctx, &mut app, vec![key(Action::Undo)]);
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&original));
        editor_frame(&ctx, &mut app, vec![key(Action::Redo)]);
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&once));
    }
}

#[test]
fn multi_edit_explicit_selection_is_literal_and_does_not_steal_other_inputs() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.draft_text = Some("aa 你a\r\nA".into());
    file.sync_draft();
    file.editor_state.pending_selection = Some(0..1);
    editor_frame(&ctx, &mut app, vec![]);
    let id = egui::Id::new("draft_editor").with(app.active_id.unwrap());
    ctx.memory_mut(|m| m.request_focus(id));
    editor_frame(&ctx, &mut app, vec![key(Action::SelectAllOccurrences)]);
    assert_eq!(app.active().unwrap().editor_state.selected_characters, 3);
    editor_frame(&ctx, &mut app, vec![egui::Event::Ime(egui::ImeEvent::Commit("字".into()))]);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("字字 你字\r\nA"));
    editor_frame(&ctx, &mut app, vec![chord(KeyboardShortcut::new(Modifiers::NONE, Key::Backspace))]);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(" 你\r\nA"));
    editor_frame(&ctx, &mut app, vec![chord(KeyboardShortcut::new(Modifiers::NONE, Key::Escape))]);
    assert!(!crate::multi_edit::active(app.active().unwrap()));
    let _ = ctx.run(input(vec![key(Action::SelectNextOccurrence), key(Action::DuplicateLineDown)]), |ctx| {
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("another_input")));
        app.handle_shortcuts(ctx);
        assert!(take(ctx, Action::SelectNextOccurrence));
        assert!(take(ctx, Action::DuplicateLineDown));
    });
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(" 你\r\nA"));
}

#[test]
fn multi_edit_line_shortcuts_preserve_crlf_and_undo() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let prefix = "unchanged\r\n".repeat(if large { 30_000 } else { 0 });
        let original = format!("{prefix}一\r\n二");
        let end = original.chars().count();
        let file = app.active_mut().unwrap();
        file.draft_text = Some(original.clone());
        file.sync_draft();
        file.editor_state.pending_selection = Some(end..end);
        editor_frame(&ctx, &mut app, vec![]);
        let id = egui::Id::new(if large { "large_editor" } else { "draft_editor" })
            .with(app.active_id.unwrap());
        ctx.memory_mut(|m| m.request_focus(id));
        editor_frame(&ctx, &mut app, vec![]);
        for (action, suffix) in [(Action::MoveLineUp, "二\r\n一"), (Action::DuplicateLineDown, "一\r\n二\r\n二")] {
            editor_frame(&ctx, &mut app, vec![key(action)]);
            assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&format!("{prefix}{suffix}")));
            editor_frame(&ctx, &mut app, vec![key(Action::Undo)]);
            assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&original));
        }
    }
}

#[test]
fn go_to_line_focuses_and_selects_the_number_in_source_large_and_markdown_views() {
    use crate::markdown::Mode;
    for (mode, large) in [
        (Mode::Source, false),
        (Mode::Source, true),
        (Mode::Split, false),
        (Mode::Live, false),
    ] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        if mode != Mode::Source {
            file.language_override = Some("Markdown".into());
        }
        file.markdown_mode = mode;
        let text = format!(
            "# 中文\n\nTarget\n{}",
            "more\n".repeat(if large { 60_000 } else { 0 })
        );
        file.draft_text = Some(text.clone());
        file.sync_draft();
        let id = egui::Id::new(("jump_line", file.id));
        let tools = &mut file.editor_state.tools;
        tools.query = "中文".into();
        tools.replacement = "保留".into();
        tools.pending_action = Some(4);
        tools.jump_line = "12".into();
        editor_frame(&ctx, &mut app, vec![key(Action::GoToLine)]);
        assert!(ctx.memory(|m| m.has_focus(id)), "{mode:?} large={large}");
        editor_frame(&ctx, &mut app, vec![key(Action::FocusReplace)]);
        assert!(app.active().unwrap().editor_state.tools.replace_open);
        editor_frame(&ctx, &mut app, vec![key(Action::GoToLine)]);
        assert!(ctx.memory(|m| m.has_focus(id)));
        editor_frame(&ctx, &mut app, vec![egui::Event::Text("3".into())]);
        let tools = &app.active().unwrap().editor_state.tools;
        assert!(tools.find_open && !tools.replace_open);
        assert_eq!(tools.jump_line, "3");
        assert_eq!(tools.query, "中文");
        assert_eq!(tools.replacement, "保留");
        editor_frame(
            &ctx,
            &mut app,
            vec![chord(KeyboardShortcut::new(Modifiers::NONE, Key::Enter))],
        );
        let file = app.active().unwrap();
        assert_eq!(file.editor_state.large.active, large);
        assert!(file.editor_state.pending_selection.is_none());
        assert_eq!(file.editor_state.cursor_line, 2, "{mode:?} large={large}");
        assert_eq!(file.draft_text.as_deref(), Some(text.as_str()));
    }
}

#[test]
fn save_all_includes_editor_input_and_cancels_at_an_untitled_document() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.txt");
    let last = dir.path().join("last.txt");
    std::fs::write(&first, "").unwrap();
    std::fs::write(&last, "original").unwrap();
    let mut app = LiteTextApp {
        recovery_path_override: Some(dir.path().join("session.json")),
        save_as_target_override: Some(None),
        ..Default::default()
    };
    app.open_paths(vec![first.clone()]);
    app.new_document();
    app.open_paths(vec![last.clone()]);
    for f in &mut app.files[1..] {
        f.draft_text = Some("pending".into());
        f.sync_draft();
    }
    app.active_id = Some(app.files[0].id);
    app.focus_editor = app.active_id;
    let ctx = egui::Context::default();
    editor_frame(&ctx, &mut app, vec![]);
    editor_frame(&ctx, &mut app, vec![egui::Event::Text("just typed".into()), key(Action::SaveAll)]);
    assert!(app.save_all.running());
    for _ in 0..3 {
        let _ = ctx.run(input(vec![]), |ctx| app.save_all_tick(ctx, &crate::DARK));
    }
    assert!(!app.save_all.running());
    assert!(app.save_as_target_override.is_none());
    assert_eq!(std::fs::read_to_string(first).unwrap(), "just typed");
    assert_eq!(std::fs::read_to_string(last).unwrap(), "original");
    assert!(app.files[1..].iter().all(|file| file.has_unsaved_changes()));
}

#[test]
fn save_as_includes_same_frame_input_and_never_retargets_after_a_tab_change() {
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.txt");
    let mut app = LiteTextApp {
        recovery_path_override: Some(dir.path().join("session.json")),
        save_as_target_override: Some(Some(path.clone())),
        ..Default::default()
    };
    app.new_document();
    editor_frame(&ctx, &mut app, vec![]);
    editor_frame(
        &ctx,
        &mut app,
        vec![egui::Event::Text("same frame".into()), key(Action::SaveAs)],
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), "same frame");
    app.save_as_target_override = Some(None);
    let _ = ctx.run(input(vec![key(Action::SaveAs)]), |ctx| {
        let pending = app.handle_shortcuts(ctx);
        assert!(pending.is_some());
        app.new_document();
        app.finish_shortcut_save(ctx, pending);
        assert_eq!(app.save_as_target_override, Some(None));
    });
}

#[test]
fn dialogs_and_ime_block_new_chords_and_hex_only_allows_save_as() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    app.new_document();
    let blocked = |app: &mut LiteTextApp, mut events: Vec<egui::Event>| {
        events.extend([key(Action::GoToLine), key(Action::SaveAs)]);
        let _ = ctx.run(input(events), |ctx| {
            assert!(app.handle_shortcuts(ctx).is_none());
            assert!(!app.active().unwrap().editor_state.tools.find_open);
        });
    };
    app.show_settings = true;
    blocked(&mut app, vec![]);
    app.show_settings = false;
    let focus = egui::Id::new("composition");
    ctx.memory_mut(|m| m.request_focus(focus));
    blocked(
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit("中".into()))],
    );
    ctx.memory_mut(|m| m.request_focus(focus));
    blocked(&mut app, vec![]);
    blocked(
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("中".into()))],
    );
    app.active_mut().unwrap().view = ViewMode::Hex;
    let _ = ctx.run(
        input(vec![key(Action::GoToLine), key(Action::SaveAs)]),
        |ctx| {
            assert!(app.handle_shortcuts(ctx).unwrap().save_as);
            assert!(!app.active().unwrap().editor_state.tools.find_open);
        },
    );
}

#[test]
fn default_keymap_is_unique_localized_and_uses_exact_platform_modifiers() {
    for (index, action) in ACTIONS.iter().enumerate() {
        assert!(
            ACTIONS[..index]
                .iter()
                .all(|other| other.binding() != action.binding())
        );
        for lang in Lang::ALL {
            assert!(!action.label(lang).is_empty());
        }
    }
    for modifiers in [
        Modifiers::CTRL | Modifiers::COMMAND,
        Modifiers::MAC_CMD | Modifiers::COMMAND,
    ] {
        let ctx = egui::Context::default();
        let mut event = key(Action::Save);
        if let egui::Event::Key { modifiers: m, .. } = &mut event {
            *m = modifiers;
        }
        let _ = ctx.run(input(vec![event]), |ctx| {
            assert!(take(ctx, Action::Save));
            assert!(!take(ctx, Action::Save));
        });
        let _ = ctx.run(
            input(vec![
                chord(KeyboardShortcut::new(modifiers | Modifiers::SHIFT, Key::S)),
                chord(KeyboardShortcut::new(modifiers, Key::G)),
            ]),
            |ctx| {
                assert!(!take(ctx, Action::Save));
                assert!(take(ctx, Action::SaveAs));
                assert!(take(ctx, Action::GoToLine));
            },
        );
    }
    let ctx = egui::Context::default();
    let _ = ctx.run(
        input(vec![
            key(Action::PreviousMatch),
            key(Action::Count),
            key(Action::FocusReplace),
        ]),
        |ctx| {
            assert!(!take(ctx, Action::NextMatch));
            assert!(!take(ctx, Action::Copy));
            assert!(!take(ctx, Action::Find));
            assert!(take(ctx, Action::PreviousMatch));
            assert!(take(ctx, Action::Count));
            assert!(take(ctx, Action::FocusReplace));
        },
    );
    let held = || egui::RawInput {
        events: vec![key(Action::HexCase)],
        ..Default::default()
    };
    let _ = ctx.run(held(), |ctx| {
        assert!(take(ctx, Action::HexCase));
    });
    let _ = ctx.run(held(), |ctx| {
        assert!(!take(ctx, Action::HexCase));
        assert!(ctx.input(|i| i.events.is_empty()));
    });
}

#[test]
fn shortcuts_toggle_tools_per_tab_and_respect_view_and_dialogs() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    app.new_document();
    let first = app.active_id;
    app.new_document();
    let second = app.active_id;
    let press = |app: &mut LiteTextApp, action| {
        let _ = ctx.run(input(vec![key(action)]), |ctx| {
            app.handle_shortcuts(ctx);
        });
    };
    app.active_mut().unwrap().editor_state.tools.wrap = true;
    press(&mut app, Action::PreviousTab);
    assert_eq!(app.active_id, first);
    assert!(!app.active().unwrap().editor_state.tools.wrap);
    press(&mut app, Action::NextTab);
    assert_eq!(app.active_id, second);
    app.active_mut().unwrap().view = ViewMode::Hex;
    assert!(app.active().unwrap().view == ViewMode::Hex);
    press(&mut app, Action::DimZeros);
    assert!(app.dim_zeros);
    app.active_mut().unwrap().view = ViewMode::Text;
    press(&mut app, Action::DimZeros);
    assert!(app.dim_zeros);
    press(&mut app, Action::Settings);
    assert!(app.show_settings);
    press(&mut app, Action::New);
    assert_eq!(app.files.len(), 2);
    assert!(app.active().unwrap().editor_state.tools.wrap);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(""));
    app.show_settings = false;
    crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "unsaved".to_owned());
    press(&mut app, Action::Close);
    assert!(app.pending_close.is_some());
    assert_eq!(app.files.len(), 2);
    press(&mut app, Action::New);
    assert_eq!(app.files.len(), 2);
}

#[test]
fn shortcut_search_is_on_demand_and_replacement_uses_current_result_in_both_editors() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        let original = format!(
            "hit middle hit\n{}",
            "unchanged\n".repeat(if large { 30_000 } else { 0 })
        );
        file.draft_text = Some(original.clone());
        file.sync_draft();
        file.editor_state.tools.query = "hit".to_owned();
        file.editor_state.tools.replacement = "NEW".to_owned();
        let run = |app: &mut LiteTextApp, events| {
            let output = ctx.run(input(events), |ctx| {
                app.handle_shortcuts(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        app.active_mut().unwrap(),
                        &crate::DARK,
                        false,
                        Lang::En,
                    );
                });
            });
            if ctx.data(|data| {
                data.get_temp::<std::sync::Arc<
                    std::sync::Mutex<Option<crate::text_tools::background_search::PendingSearch>>,
                >>(egui::Id::new("search_handoff"))
                    .is_some()
            }) {
                crate::text_tools::background_search::drain(app, &ctx);
                let _ = ctx.run(input(vec![]), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            Lang::En,
                        )
                    });
                });
            }
            output
        };
        run(&mut app, vec![key(Action::Find)]);
        run(&mut app, vec![]);
        let file = app.active_mut().unwrap();
        assert!(file.editor_state.tools.current.is_none());
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new(("find_query", file.id)))));
        file.editor_state.pending_selection = Some(4..4);
        run(&mut app, vec![]);
        run(&mut app, vec![key(Action::NextMatch)]);
        assert_eq!(
            app.active().unwrap().editor_state.tools.current,
            Some(11..14)
        );
        run(&mut app, vec![key(Action::Replace)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("hit middle NEW\n")
        );
        // Replacing selects the next hit, so the second replace wraps to the
        // remaining "hit" at the top instead of doing nothing.
        run(&mut app, vec![key(Action::Replace)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("NEW middle NEW\n")
        );
        run(&mut app, vec![key(Action::Count)]);
        assert!(app.active().unwrap().editor_state.tools.current.is_none());
        run(&mut app, vec![key(Action::ReplaceAll)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("NEW middle NEW\n")
        );
        run(&mut app, vec![key(Action::FocusReplace)]);
        let id = app.active_id.unwrap();
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new(("find_replacement", id)))));
    }
}

#[test]
fn settings_shortcuts_entry_opens_secondary_page_and_back_preserves_settings() {
    for lang in Lang::ALL {
        let ctx = egui::Context::default();
        ctx.style_mut(|style| style.animation_time = 0.0);
        let mut app = LiteTextApp {
            lang,
            show_settings: true,
            ..Default::default()
        };
        let run = |app: &mut LiteTextApp, events| {
            ctx.run(input(events), |ctx| app.settings_window(ctx, &crate::DARK))
        };
        let click = |app: &mut LiteTextApp, rect: egui::Rect| {
            // Hover a settled target before pressing, just as a real pointer does.
            run(app, vec![egui::Event::PointerMoved(rect.center())]);
            for pressed in [true, false] {
                run(
                    app,
                    vec![
                        egui::Event::PointerMoved(rect.center()),
                        egui::Event::PointerButton {
                            pos: rect.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
            run(app, vec![]);
        };
        run(&mut app, vec![]);
        run(&mut app, vec![]);
        let label = tr(lang).controls;
        assert_eq!(label, if lang == Lang::ZhCn { "操控设置" } else { "Controls" });
        for name in ["settings_scroll_feel", "settings_ui_motion"] {
            assert!(ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(name).with("button_rect"))).is_none());
        }
        assert!(ctx.data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::new("settings_scroll_speed"))).is_none());
        // Navigation is no longer the last card: stop at the visible entry,
        // rather than scrolling to the bottom and clicking a cached rectangle.
        let mut entry = None;
        for _ in 0..80 {
            let mut output = run(&mut app, vec![]);
            for _ in 0..12 {
                output = run(&mut app, vec![]);
            }
            let home = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect")))
                .unwrap();
            let candidate =
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_shortcuts_rect")));
            if let Some(rect) = candidate
                && home.contains_rect(rect)
                && output.shapes.iter().any(|s| {
                    matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text() == label
                        && home.contains_rect(egui::Rect::from_min_size(t.pos, t.galley.size())))
                })
            {
                entry = Some(rect);
                break;
            }
            let delta = if candidate.is_some_and(|rect| rect.top() < home.top()) {
                100.0
            } else {
                -100.0
            };
            run(
                &mut app,
                vec![
                    egui::Event::PointerMoved(home.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, delta),
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        click(
            &mut app,
            entry.expect("controls entry must be visibly reachable"),
        );
        assert!(app.shortcuts_page && app.show_settings);
        for _ in 0..8 {
            run(&mut app, vec![]);
        }
        let output = run(&mut app, vec![]);
        for label in [tr(lang).controls, tr(lang).shortcuts, tr(lang).shortcuts_desc] {
            assert!(output.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label)
            }), "{label}");
        }
        app.scrolling.speed = 170;
        app.scrolling.feel = crate::scroll_motion::Feel::Classic;
        app.ui_motion = false;
        app.tab_close_mode = TabCloseMode::MiddleClick;
        app.shortcut_keys.clear(Action::Save);
        let reset = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("shortcut_reset_rect")))
            .unwrap();
        click(&mut app, reset);
        assert_eq!(app.shortcut_keys.binding(Action::Save), Some(Action::Save.binding()));
        assert_eq!(app.scrolling.speed, 170);
        assert_eq!(app.scrolling.feel, crate::scroll_motion::Feel::Classic);
        assert!(!app.ui_motion);
        assert_eq!(app.tab_close_mode, TabCloseMode::MiddleClick);
        let back = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("shortcuts_back_rect")))
            .unwrap();
        click(&mut app, back);
        assert!(!app.shortcuts_page && app.show_settings);
        assert_eq!(app.lang, lang);
    }
}

#[test]
fn controls_scroll_past_the_options_to_the_last_binding_in_a_short_window() {
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    let mut app = LiteTextApp {
        lang: Lang::En,
        show_settings: true,
        shortcuts_page: true,
        ..Default::default()
    };
    let frame = |app: &mut LiteTextApp, events| {
        let mut raw = input(events);
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 420.)));
        ctx.run(raw, |ctx| app.settings_window(ctx, &crate::DARK))
    };
    for _ in 0..5 {
        frame(&mut app, vec![]);
    }
    let viewport = || ctx.data(|d| {
        d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new("shortcut_scroll_geometry"))
    }).unwrap().0;
    let last = || ctx.data(|d| {
        d.get_temp::<egui::Rect>(egui::Id::new(("shortcut_binding_rect", Action::MarkdownLink as usize)))
    }).unwrap();
    assert!(last().top() > viewport().bottom());
    frame(&mut app, vec![
        egui::Event::PointerMoved(viewport().center()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., -3000.),
            modifiers: Modifiers::NONE,
        },
    ]);
    for _ in 0..24 {
        frame(&mut app, vec![]);
    }
    assert!(viewport().contains_rect(last()));
    let pos = last().center();
    frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(&mut app, vec![egui::Event::PointerButton {
            pos, pressed, button: egui::PointerButton::Primary, modifiers: Modifiers::NONE,
        }]);
    }
    assert_eq!(app.shortcut_recording, Some(Action::MarkdownLink));
    let output = frame(&mut app, vec![key(Action::Save)]);
    let error = app.shortcut_error.as_deref().unwrap();
    let top = viewport().top();
    assert!(output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == error && t.pos.y < top)
    }));
}

#[test]
fn shortcuts_page_uses_at_most_two_columns_and_keeps_labels_next_to_controls() {
    for lang in Lang::ALL {
        for size in [
            egui::vec2(1080.0, 720.0),
            egui::vec2(1440.0, 900.0),
            egui::vec2(640.0, 420.0),
        ] {
            let ctx = egui::Context::default();
            ctx.style_mut(|style| style.animation_time = 0.0);
            let mut app = LiteTextApp {
                lang,
                show_settings: true,
                shortcuts_page: true,
                ..Default::default()
            };
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.settings_window(ctx, &crate::DARK),
                ));
            }
            let output = output.unwrap();
            let (viewport, content) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new(
                        "shortcut_scroll_geometry",
                    ))
                })
                .unwrap();
            let cards: Vec<egui::Rect> = (0..3)
                .map(|group| {
                    ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("shortcut_card", group))))
                        .unwrap()
                })
                .collect();
            let two_columns = viewport.width() >= 660.0;
            assert!(
                content.x <= viewport.width() + 1.0,
                "lang={lang:?}, size={size:?} must not scroll horizontally: {content:?} in {viewport:?}"
            );
            for card in &cards {
                assert!(
                    card.left() >= viewport.left() - 1.0 && card.right() <= viewport.right() + 1.0,
                    "card clipped horizontally: {card:?}, viewport={viewport:?}"
                );
                assert!(card.width() >= 240.0, "card too narrow: {card:?}");
                if two_columns {
                    assert!(
                        card.width() <= 460.0,
                        "two-column cards must stay compact: {card:?}, viewport={viewport:?}"
                    );
                }
            }
            if two_columns {
                assert!((cards[0].top() - cards[1].top()).abs() < 1.0);
                assert!(cards[1].left() >= cards[0].right());
                assert!(
                    cards[2].top() > cards[0].top(),
                    "third card starts a new row"
                );
                assert!((cards[2].left() - cards[0].left()).abs() < 1.0);
            } else {
                for pair in cards.windows(2) {
                    assert!(pair[1].top() > pair[0].top(), "one card per row");
                }
            }

            // The tab-close label and its dropdown must sit next to each other.
            let label_right = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == tr(lang).close_tab_mode => {
                        Some(text.pos.x + text.galley.size().x)
                    }
                    _ => None,
                })
                .expect("tab-close label must be painted");
            let chip = ctx
                .data(|d| {
                    d.get_temp::<egui::Rect>(
                        egui::Id::new("settings_tab_close_mode").with("button_rect"),
                    )
                })
                .expect("tab-close chip must be painted");
            assert!(chip.width() >= 230.0);
            let control = |name| ctx.data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new(name).with("button_rect"))
            }).unwrap();
            let (slider, reset) = ctx.data(|d| {
                d.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::new("settings_scroll_speed"))
            }).unwrap();
            let controls = [chip, control("settings_scroll_feel"), slider.union(reset), control("settings_ui_motion")];
            for row in controls {
                assert!(viewport.contains_rect(row), "{lang:?} {size:?} {row:?} in {viewport:?}");
                assert!((row.left() - chip.left()).abs() < 1.0 && (row.right() - chip.right()).abs() < 1.0);
            }
            assert!(controls.windows(2).all(|rows| rows[0].bottom() < rows[1].top()));
            assert!(
                chip.left() - label_right <= 40.0,
                "close-tab label and options drifted apart: {label_right} vs {}",
                chip.left()
            );

            assert!(
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("shortcut_card", 3usize))))
                    .is_some()
            );
            for action in ACTIONS.iter().filter(|action| action.group() == 3) {
                assert!(
                    ctx.data(
                        |d| d.get_temp::<(egui::Rect, egui::Rect, f32)>(egui::Id::new((
                            "shortcut_row",
                            *action as usize
                        )))
                    )
                    .is_none()
                );
            }
            for &action in ACTIONS.iter().filter(|action| action.group() < 3) {
                let (row, label, keys) = ctx
                    .data(|d| {
                        d.get_temp::<(egui::Rect, egui::Rect, f32)>(egui::Id::new((
                            "shortcut_row",
                            action as usize,
                        )))
                    })
                    .unwrap();
                assert!(
                    row.right() - keys - label.right() >= 13.0,
                    "label/key collision: {action:?}"
                );
                let mut previous = None;
                let mut count = 0;
                for index in 0..4usize {
                    if let Some(rect) = ctx.data(|d| {
                        d.get_temp::<egui::Rect>(egui::Id::new((
                            "shortcut_keycap",
                            action as usize,
                            index,
                        )))
                    }) {
                        if let Some(right) = previous {
                            assert!(rect.left() - right >= 5.0);
                        }
                        assert!(row.contains_rect(rect));
                        previous = Some(rect.right());
                        count += 1;
                    }
                }
                assert!(count > 0);
            }
        }
    }
}

#[test]
fn custom_bindings_record_conflicts_cancel_and_survive_serialization() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        show_settings: true,
        shortcuts_page: true,
        ..Default::default()
    };
    let run = |app: &mut LiteTextApp, events| {
        let _ = ctx.run(input(events), |ctx| app.settings_window(ctx, &crate::DARK));
    };
    run(&mut app, vec![]);
    run(&mut app, vec![]);
    let cap = ctx
        .data(|d| {
            d.get_temp::<egui::Rect>(egui::Id::new((
                "shortcut_keycap",
                Action::Save as usize,
                0usize,
            )))
        })
        .unwrap();
    for pressed in [true, false] {
        run(
            &mut app,
            vec![
                egui::Event::PointerMoved(cap.center()),
                egui::Event::PointerButton {
                    pos: cap.center(),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.shortcut_recording, Some(Action::Save));
    run(&mut app, vec![key(Action::Open)]);
    assert!(app.shortcut_error.is_some());
    assert_eq!(app.shortcut_conflict, Some((Action::Save, Action::Open)));
    assert_eq!(app.shortcut_recording, Some(Action::Save));
    run(&mut app, vec![key(Action::SaveAs)]);
    assert_eq!(app.shortcut_conflict, Some((Action::Save, Action::SaveAs)));
    app.shortcut_keys.clear(Action::SaveAs);
    let binding = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
    run(
        &mut app,
        vec![egui::Event::Key {
            key: binding.logical_key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: binding.modifiers,
        }],
    );
    assert!(app.shortcut_recording.is_none());
    assert!(app.shortcut_conflict.is_none());
    assert_eq!(app.shortcut_keys.binding(Action::Save), Some(binding));
    let restored: LiteTextApp =
        serde_json::from_str(&serde_json::to_string(&app).unwrap()).unwrap();
    assert_eq!(restored.shortcut_keys.binding(Action::Save), Some(binding));
    assert!(restored.shortcut_recording.is_none());
    app.shortcut_recording = Some(Action::Open);
    run(
        &mut app,
        vec![egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(app.shortcut_recording.is_none() && app.shortcuts_page && app.show_settings);
    assert!(app.shortcut_keys.set(Action::Open, binding).is_err());
    assert!(
        !ACTIONS
            .iter()
            .any(|a| a.label(Lang::En).contains("Highlighter"))
    );
}

#[test]
fn native_edit_bindings_can_move_without_old_keys_or_swapped_keys_firing() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    app.shortcut_keys
        .set(
            Action::Copy,
            KeyboardShortcut::new(Modifiers::COMMAND, Key::J),
        )
        .unwrap();
    app.shortcut_keys
        .set(Action::SelectAll, Action::Copy.binding())
        .unwrap();
    let _ = ctx.run(input(vec![key(Action::Copy)]), |ctx| {
        app.handle_shortcuts(ctx);
        assert!(ctx.input(|i| i.events.iter().any(|e| matches!(
            e,
            egui::Event::Key {
                key: Key::A,
                pressed: true,
                ..
            }
        ))));
        assert!(!ctx.input(|i| i.events.contains(&egui::Event::Copy)));
    });
    let _ = ctx.run(
        input(vec![egui::Event::Key {
            key: Key::J,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]),
        |ctx| {
            app.handle_shortcuts(ctx);
            assert!(ctx.input(|i| i.events.contains(&egui::Event::Copy)));
        },
    );
    app.shortcut_keys
        .set(
            Action::Paste,
            KeyboardShortcut::new(Modifiers::COMMAND, Key::P),
        )
        .unwrap();
    let output = ctx.run(
        input(vec![egui::Event::Key {
            key: Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]),
        |ctx| {
            app.handle_shortcuts(ctx);
        },
    );
    assert!(
        output
            .viewport_output
            .values()
            .any(|v| v.commands.contains(&egui::ViewportCommand::RequestPaste))
    );
    let _ = ctx.run(
        input(vec![egui::Event::Paste("original\r\nbytes".to_owned())]),
        |ctx| {
            app.handle_shortcuts(ctx);
            assert!(ctx.input(|i| {
                i.events
                    .contains(&egui::Event::Paste("original\r\nbytes".to_owned()))
            }));
        },
    );
}

#[test]
fn platform_line_delete_and_slash_comment_bindings_are_explicit() {
    assert_eq!(
        Action::DeleteLine.binding_for(true),
        KeyboardShortcut::new(Modifiers::COMMAND, Key::Backspace)
    );
    assert_eq!(
        Action::DeleteLine.binding_for(false),
        KeyboardShortcut::new(Modifiers::COMMAND, Key::Y)
    );
    let ctx = egui::Context::default();
    for mac in [true, false] {
        assert_eq!(
            Action::Comment.binding_for(mac),
            KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash)
        );
    }
    let _ = ctx.run(
        input(vec![egui::Event::Key {
            key: Key::Slash,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]),
        |ctx| assert!(take(ctx, Action::Comment)),
    );
    let _ = ctx.run(
        input(vec![egui::Event::Key {
            key: Key::Slash,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
        }]),
        |ctx| assert!(!take(ctx, Action::Comment)),
    );
    let mut map = Keymap::default();
    assert!(
        map.set(
            Action::Save,
            KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash)
        )
        .is_err()
    );
}

#[test]
fn line_shortcuts_are_undoable_in_both_editors_and_do_not_edit_from_search_fields() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let original = format!(
            "  first()\nsecond()\n{}",
            "unchanged\n".repeat(if large { 30_000 } else { 0 })
        );
        let file = app.active_mut().unwrap();
        file.draft_text = Some(original.clone());
        file.sync_draft();
        file.editor_state.pending_selection = Some(0.."  first()\nsecond()".chars().count());
        let run = |app: &mut LiteTextApp, events| {
            let _ = ctx.run(input(events), |ctx| {
                app.handle_shortcuts(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        app.active_mut().unwrap(),
                        &crate::DARK,
                        false,
                        Lang::En,
                    )
                });
            });
        };
        run(&mut app, vec![]);
        let id = egui::Id::new(if large {
            "large_editor"
        } else {
            "draft_editor"
        })
        .with(app.active_id.unwrap());
        ctx.memory_mut(|m| m.request_focus(id));
        run(&mut app, vec![]);
        run(&mut app, vec![key(Action::Comment)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("  # first()\n# second()\n")
        );
        run(&mut app, vec![key(Action::Undo)]);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        run(&mut app, vec![key(Action::Redo)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("  # first()\n# second()\n")
        );
        run(&mut app, vec![key(Action::Undo)]);
        app.active_mut().unwrap().editor_state.pending_selection = Some(0..0);
        run(&mut app, vec![]);
        run(&mut app, vec![key(Action::DeleteLine)]);
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_deref()
                .unwrap()
                .starts_with("second()\n")
        );
        run(&mut app, vec![key(Action::Undo)]);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        run(&mut app, vec![key(Action::Find)]);
        run(&mut app, vec![]);
        run(
            &mut app,
            vec![key(Action::DeleteLine), key(Action::Comment)],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
    }
}

#[test]
fn language_comment_shortcut_toggles_blocks_and_prefixes_and_undoes_in_both_editors() {
    for large in [false, true] {
        for (language, expected) in [
            ("CSS", "  /* first */\r\n\t/* second */\r\n"),
            ("HTML", "  <!-- first -->\r\n\t<!-- second -->\r\n"),
            ("SQL", "  -- first\r\n\t-- second\r\n"),
            ("Batch File", "  REM first\r\n\tREM second\r\n"),
            ("Clojure", "  ; first\r\n\t; second\r\n"),
        ] {
            let ctx = egui::Context::default();
            let mut app = LiteTextApp::default();
            app.new_document();
            let original = format!(
                "  first\r\n\tsecond\r\n{}",
                "padding\n".repeat(if large { 40_000 } else { 0 })
            );
            app.active_mut().unwrap().draft_text = Some(original.clone());
            app.active_mut().unwrap().sync_draft();
            app.active_mut().unwrap().language_override = Some(language.to_owned());
            app.active_mut().unwrap().editor_state.pending_selection =
                Some(0.."  first\r\n\tsecond".chars().count());
            let run = |app: &mut LiteTextApp, events| {
                let _ = ctx.run(input(events), |ctx| {
                    app.handle_shortcuts(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            Lang::En,
                        )
                    });
                });
            };
            run(&mut app, vec![]);
            let id = egui::Id::new(if large {
                "large_editor"
            } else {
                "draft_editor"
            })
            .with(app.active_id.unwrap());
            ctx.memory_mut(|m| m.request_focus(id));
            run(&mut app, vec![]);
            run(&mut app, vec![key(Action::Comment)]);
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .starts_with(expected),
                "{large} {language}"
            );
            run(&mut app, vec![key(Action::Undo)]);
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(original.as_str())
            );
            run(&mut app, vec![key(Action::Redo)]);
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .starts_with(expected)
            );
            run(&mut app, vec![key(Action::Comment)]);
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(original.as_str())
            );
        }
    }
}

#[test]
fn custom_selection_and_copy_apply_to_entire_small_and_large_documents() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let original = format!(
            "中🙂\n{}",
            "unchanged\n".repeat(if large { 30_000 } else { 0 })
        );
        let file = app.active_mut().unwrap();
        file.draft_text = Some(original.clone());
        file.sync_draft();
        app.shortcut_keys
            .set(
                Action::SelectAll,
                KeyboardShortcut::new(Modifiers::NONE, Key::F6),
            )
            .unwrap();
        app.shortcut_keys
            .set(
                Action::Copy,
                KeyboardShortcut::new(Modifiers::NONE, Key::F7),
            )
            .unwrap();
        let run = |app: &mut LiteTextApp, events| {
            ctx.run(input(events), |ctx| {
                app.handle_shortcuts(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        app.active_mut().unwrap(),
                        &crate::DARK,
                        false,
                        Lang::En,
                    )
                });
            })
        };
        run(&mut app, vec![]);
        let id = egui::Id::new(if large {
            "large_editor"
        } else {
            "draft_editor"
        })
        .with(app.active_id.unwrap());
        ctx.memory_mut(|m| m.request_focus(id));
        run(&mut app, vec![]);
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, vec![press(Key::F6)]);
        let output = run(&mut app, vec![press(Key::F7)]);
        assert!(
            output.platform_output.commands.iter().any(
                |cmd| matches!(cmd, egui::OutputCommand::CopyText(value) if value == &original)
            )
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
    }
}
