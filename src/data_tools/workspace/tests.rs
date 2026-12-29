use super::*;
use egui::{Event, Pos2, Rect, vec2};

fn document(app: &mut LiteTextApp, name: &str, text: &str) -> u64 {
    app.new_document();
    let f = app.active_mut().unwrap();
    f.name = name.into();
    f.draft_text = Some(text.into());
    f.sync_draft();
    f.id
}

fn frame(
    app: &mut LiteTextApp,
    ctx: &egui::Context,
    pal: &Palette,
    size: egui::Vec2,
    events: Vec<Event>,
) -> egui::FullOutput {
    // egui counts clicks across widgets. Keep separate gestures farther apart
    // than its triple-click interval, but preserve both clicks within a gesture.
    let step = if matches!(events.as_slice(), [Event::PointerMoved(_)]) {
        0.7
    } else {
        1. / 60.
    };
    ctx.run(
        egui::RawInput {
            time: Some(ctx.input(|i| i.time) + step),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            modifiers: events
                .iter()
                .find_map(|ev| match ev {
                    Event::PointerButton { modifiers, .. } | Event::Key { modifiers, .. } => {
                        Some(*modifiers)
                    }
                    _ => None,
                })
                .unwrap_or_default(),
            events,
            ..Default::default()
        },
        |ctx| {
            let save = app.handle_shortcuts(ctx);
            app.top_bar(ctx, pal);
            app.vertical_tab_panel(ctx, pal);
            app.status_bar(ctx, pal);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(pal.bg_window))
                .show(ctx, |ui| {
                    if !app.show_table_workspace(ui, pal) {
                        let lang = app.lang;
                        let focus = app.focus_editor.take().is_some();
                        if let Some(file) = app.active_mut() {
                            crate::draft_editor(ui, file, pal, focus, lang);
                        }
                    }
                });
            app.text_processing_window(ctx, pal);
            app.data_window(ctx, pal);
            app.finish_shortcut_save(ctx, save);
        },
    )
}

fn draw(app: &mut LiteTextApp, ctx: &egui::Context, events: Vec<Event>) -> egui::FullOutput {
    frame(app, ctx, &crate::DARK, vec2(1100., 740.), events)
}

fn settle(app: &mut LiteTextApp, ctx: &egui::Context) -> egui::FullOutput {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    for _ in 0..3 {
        draw(app, ctx, vec![]);
    }
    while app
        .table_workspace
        .as_ref()
        .is_some_and(|s| s.job.is_some())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "table reader did not finish"
        );
        draw(app, ctx, vec![]);
    }
    draw(app, ctx, vec![])
}

fn locate(output: &egui::FullOutput, label: &str) -> Pos2 {
    output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == label => {
                let pos = t.pos + t.galley.size() * 0.5;
                shape.clip_rect.contains(pos).then_some(pos)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing visible label {label}"))
}

fn click_at(
    app: &mut LiteTextApp,
    ctx: &egui::Context,
    pos: Pos2,
    count: usize,
) -> egui::FullOutput {
    let mut out = draw(app, ctx, vec![Event::PointerMoved(pos)]);
    for _ in 0..count {
        for pressed in [true, false] {
            out = draw(
                app,
                ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }
    out
}

fn click(app: &mut LiteTextApp, ctx: &egui::Context, label: &str) -> egui::FullOutput {
    let pos = locate(&settle(app, ctx), label);
    click_at(app, ctx, pos, 1)
}

fn column_menu(app: &mut LiteTextApp, ctx: &egui::Context, index: usize) {
    settle(app, ctx);
    let trigger = ctx
        .data(|d| d.get_temp::<Rect>(Id::new(("column_trigger", index))))
        .unwrap();
    click_at(app, ctx, trigger.center(), 1);
    settle(app, ctx);
}

fn filter_column(app: &mut LiteTextApp, ctx: &egui::Context, index: usize, value: &str) {
    column_menu(app, ctx, index);
    draw(app, ctx, vec![Event::Text(value.into())]);
    click(app, ctx, "Apply");
    settle(app, ctx);
    assert_eq!(
        app.table_workspace
            .as_ref()
            .unwrap()
            .opt
            .filters
            .get(&index)
            .map(String::as_str),
        Some(value)
    );
}

fn extend_selection(
    app: &mut LiteTextApp,
    ctx: &egui::Context,
    label: &str,
    modifiers: egui::Modifiers,
) {
    let pos = locate(&settle(app, ctx), label);
    draw(app, ctx, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(
            app,
            ctx,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            }],
        );
    }
}

fn pick_view(app: &mut LiteTextApp, ctx: &egui::Context, label: &str) {
    let id = Id::new(("table_mode", app.active_id.unwrap()));
    let closed = settle(app, ctx);
    let rect = |id: Id| ctx.data(|d| d.get_temp::<Rect>(id)).unwrap();
    let icon = rect(id.with("rect"));
    assert!(!closed.shapes.iter().any(|s| match &s.shape {
        egui::Shape::Text(t) if t.pos.y >= icon.top() - 3. =>
            matches!(t.galley.text(), "Source" | "Table"),
        _ => false,
    }));
    assert!(icon.left() > rect(Id::new("status_line_ending").with("rect")).right());
    click_at(app, ctx, icon.center(), 1);
    let menu = settle(app, ctx);
    let popup = rect(id.with("popup_rect"));
    assert!(popup.bottom() <= icon.top());
    for name in ["Source", "Table"] {
        assert!(popup.contains(locate(&menu, name)));
    }
    click_at(app, ctx, locate(&menu, label), 1);
    assert!(!ctx.memory(|m| m.is_popup_open(id)));
    settle(app, ctx);
    assert_eq!(
        rect(id.with("rect")),
        icon,
        "switching views moved the picker"
    );
}

fn press(app: &mut LiteTextApp, ctx: &egui::Context, key: egui::Key, modifiers: egui::Modifiers) {
    let events = [true, false].map(|pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    });
    draw(app, ctx, events.to_vec());
}

#[test]
fn mixed_script_ink_in_headers_cells_and_active_cell_editor() {
    use crate::typography::ink_tests::{context, painted};
    let Some(ctx) = context() else { return };
    for (name, sep, scale) in [("a.csv", ',', 1.25), ("a.tsv", '\t', 1.75)] {
        ctx.set_pixels_per_point(scale);
        let mut app = LiteTextApp::default();
        let source = format!("列H0中{sep}qty\n值H0中{sep}12\n");
        let id = document(&mut app, name, &source);
        app.set_table_view(&ctx, true);
        let out = settle(&mut app, &ctx);
        painted(&out, "列H0中");
        painted(&out, "值H0中");
        click_at(&mut app, &ctx, locate(&out, "值H0中"), 2);
        assert!(app.editing_table_cell(id));
        draw(&mut app, &ctx, vec![Event::Text("编辑H0中".into())]);
        painted(&draw(&mut app, &ctx, vec![]), "编辑H0中");
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&source));
    }
}

#[test]
fn smooth_typing_follows_the_cell_without_committing_it() {
    use crate::caret_motion::{Feel, tests::positions};
    use egui::ImeEvent;
    let ctx = egui::Context::default();
    Feel::Smooth.publish(&ctx);
    let mut app = LiteTextApp::default();
    let source = "name,qty\napple,1\n";
    let id = document(&mut app, "test.csv", source);
    app.set_table_view(&ctx, true);
    let out = settle(&mut app, &ctx);
    click_at(&mut app, &ctx, locate(&out, "apple"), 2);
    assert!(app.editing_table_cell(id));
    let (x, at) = positions(&draw(&mut app, &ctx, vec![Event::Text("a".into())]));
    assert_eq!(x, at, "replacing a selection lands immediately");
    let (start, end) = positions(&draw(&mut app, &ctx, vec![Event::Text("b".into())]));
    assert!(start == at && end > at);
    let events = vec![
        Event::Ime(ImeEvent::Enabled),
        Event::Ime(ImeEvent::Preedit("hao".into())),
    ];
    let (next, pinyin) = positions(&draw(&mut app, &ctx, events));
    assert!(at < next && next < end && end < pinyin);
    for _ in 0..5 {
        draw(&mut app, &ctx, vec![]);
    }
    let events = vec![
        Event::Ime(ImeEvent::Commit("好".into())),
        Event::Ime(ImeEvent::Disabled),
    ];
    let (from, han) = positions(&draw(&mut app, &ctx, events));
    assert!(from == pinyin && end < han && han < pinyin);
    assert!(app.editing_table_cell(id));
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(source));
}

#[test]
fn edit_filtered_csv_preserves_source_and_shared_history() {
    use egui::{Key, Modifiers};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("filtered.csv");
    let text = "name,qty,note\r\n\"line\r\nbreak\",12,keep\r\n\r\n梨,2,keep\r\norange,4,hidden\r\n";
    std::fs::write(&path, text).unwrap();
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    app.open_data(&ctx, Csv);
    settle(&mut app, &ctx);
    filter_column(&mut app, &ctx, 2, "keep");
    column_menu(&mut app, &ctx, 1);
    click(&mut app, &ctx, "Ascending");
    let out = settle(&mut app, &ctx);
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows.len(), 2);
    let pos = locate(&out, "梨");
    click_at(&mut app, &ctx, pos, 2);
    assert!(app.editing_table_cell(id));
    let value = "新,\"苹果\"";
    draw(&mut app, &ctx, vec![Event::Text(value.into())]);
    assert!(!app.active().unwrap().has_unsaved_changes());
    press(&mut app, &ctx, Key::Tab, Modifiers::NONE);
    let edited = text.replace("梨", "\"新,\"\"苹果\"\"\"");
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&edited));
    assert!(app.active().unwrap().has_unsaved_changes());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let state = app.table_workspace.as_ref().unwrap();
    assert!(state.job.is_none());
    assert_eq!((state.selected, state.selected_cell), (Some(0), 1));
    press(&mut app, &ctx, Key::F2, Modifiers::NONE);
    assert!(app.editing_table_cell(id));
    draw(&mut app, &ctx, vec![Event::Text("99".into())]);
    press(&mut app, &ctx, Key::Escape, Modifiers::NONE);
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&edited));
    draw(&mut app, &ctx, vec![Event::Paste("25".into())]);
    let state = app.table_workspace.as_ref().unwrap();
    assert_eq!(state.table.rows[1].cells[0], value);
    let final_text = edited.replace(",2,keep", ",25,keep");
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&final_text));
    press(&mut app, &ctx, Key::Z, Modifiers::COMMAND);
    settle(&mut app, &ctx);
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&edited));
    press(
        &mut app,
        &ctx,
        Key::Z,
        Modifiers::COMMAND | Modifiers::SHIFT,
    );
    settle(&mut app, &ctx);
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&final_text));
    pick_view(&mut app, &ctx, "Source");
    press(&mut app, &ctx, Key::Z, Modifiers::COMMAND);
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&edited));
    pick_view(&mut app, &ctx, "Table");
    assert!(app.save_file(id));
    assert_eq!(std::fs::read_to_string(path).unwrap(), edited);
}

#[test]
fn tsv_paste_one_field_and_clear_respect_boundaries_and_read_only() {
    use egui::{Key, Modifiers};
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let text = "id\tvalue\textra\r\na\tbefore\r\nb\tsecond\t\"old\"\r\n";
    let id = document(&mut app, "test.tsv", text);
    app.set_table_view(&ctx, true);
    click(&mut app, &ctx, "before");
    let pasted = "文\t字\r\n\"ABC\"";
    draw(&mut app, &ctx, vec![Event::Paste(pasted.into())]);
    let edited = text.replace("before", "\"文\t字\r\n\"\"ABC\"\"\"");
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&edited));
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows[1].line, 4);
    let output = draw(&mut app, &ctx, vec![Event::Copy]);
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(v) if v==pasted))
    );
    press(&mut app, &ctx, Key::ArrowRight, Modifiers::NONE);
    draw(&mut app, &ctx, vec![Event::Paste("extra1".into())]);
    click(&mut app, &ctx, "old");
    press(&mut app, &ctx, Key::Delete, Modifiers::NONE);
    let expected = edited
        .replace("\r\nb\t", "\textra1\r\nb\t")
        .replace("old", "");
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&expected));
    app.active_mut().unwrap().editor_state.read_only = true;
    click(&mut app, &ctx, "second");
    press(&mut app, &ctx, Key::F2, Modifiers::NONE);
    assert!(!app.editing_table_cell(id));
    draw(&mut app, &ctx, vec![Event::Paste("bad".into())]);
    press(&mut app, &ctx, Key::Delete, Modifiers::NONE);
    press(&mut app, &ctx, Key::Z, Modifiers::COMMAND);
    assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&expected));
}

#[test]
fn large_filtered_edit_disappears_then_undo_restores_record() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let text = format!(
        "id,key\n{}end,needle\n",
        "normal,unchanged\n".repeat(20_000)
    );
    document(&mut app, "large.csv", &text);
    app.open_data(&ctx, Csv);
    settle(&mut app, &ctx);
    filter_column(&mut app, &ctx, 1, "needle");
    click(&mut app, &ctx, "needle");
    press(&mut app, &ctx, egui::Key::F2, egui::Modifiers::NONE);
    assert!(app.editing_table_cell(app.active_id.unwrap()));
    draw(&mut app, &ctx, vec![Event::Text("new".into())]);
    press(&mut app, &ctx, egui::Key::Enter, egui::Modifiers::NONE);
    assert!(app.active().unwrap().editor_state.large.active);
    assert!(
        app.active()
            .unwrap()
            .draft_text
            .as_ref()
            .unwrap()
            .ends_with("end,new\n")
    );
    let state = app.table_workspace.as_ref().unwrap();
    assert!(state.job.is_none() && state.table.rows.is_empty());
    press(&mut app, &ctx, egui::Key::Z, egui::Modifiers::COMMAND);
    settle(&mut app, &ctx);
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&text));
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows.len(), 1);
}

#[test]
fn save_includes_last_cell_input_and_ime_confirmation_is_not_a_row_change() {
    use egui::{ImeEvent, Key, Modifiers};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("pending.csv");
    std::fs::write(&path, "name,n\r\nold,1\r\nother,2\r\n").unwrap();
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    app.set_table_view(&ctx, true);
    click(&mut app, &ctx, "old");
    press(&mut app, &ctx, Key::F2, Modifiers::NONE);
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    draw(
        &mut app,
        &ctx,
        vec![
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("xin".into())),
        ],
    );
    draw(
        &mut app,
        &ctx,
        vec![
            Event::Ime(ImeEvent::Commit("新".into())),
            key(Key::Enter, Modifiers::NONE),
        ],
    );
    assert!(app.editing_table_cell(id));
    draw(
        &mut app,
        &ctx,
        vec![Event::Text("品".into()), key(Key::S, Modifiers::COMMAND)],
    );
    assert!(!app.editing_table_cell(id));
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "name,n\r\n新品,1\r\nother,2\r\n"
    );
    assert!(!app.active().unwrap().has_unsaved_changes());
}

#[test]
fn invalid_or_stale_cell_never_overwrites_source() {
    use egui::{Key, Modifiers};
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let text = "name,n\nold,1\nother,2\n";
    let id = document(&mut app, "valid.csv", text);
    app.active_mut().unwrap().encoding = Encoding::Windows1252;
    app.set_table_view(&ctx, true);
    click(&mut app, &ctx, "old");
    press(&mut app, &ctx, Key::F2, Modifiers::NONE);
    draw(&mut app, &ctx, vec![Event::Text("不支持".into())]);
    press(&mut app, &ctx, Key::Enter, Modifiers::NONE);
    assert!(app.editing_table_cell(id));
    assert!(!app.table_workspace.as_ref().unwrap().error.is_empty());
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(text));
    press(&mut app, &ctx, Key::Escape, Modifiers::NONE);
    assert!(!app.editing_table_cell(id));
    press(&mut app, &ctx, Key::F2, Modifiers::NONE);
    draw(&mut app, &ctx, vec![Event::Text("stale".into())]);
    let file = app.active_mut().unwrap();
    file.draft_text = Some("name,n\nnew,3".into());
    file.sync_draft();
    press(&mut app, &ctx, Key::Enter, Modifiers::NONE);
    settle(&mut app, &ctx);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("name,n\nnew,3")
    );
    assert_eq!(
        app.table_workspace.as_ref().unwrap().table.rows[0].cells[0],
        "new"
    );
}

#[test]
fn workspace_sort_and_jump_reveal_original_record_in_unsaved_csv() {
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let text = "name,price\r\n\"row\r\ncontinued\",12\r\nsecond,2\r\n";
    document(&mut app, "items.CsV", text);
    let revision = app.active().unwrap().content_revision;
    pick_view(&mut app, &ctx, "Table");
    assert!(app.active().unwrap().in_table());
    column_menu(&mut app, &ctx, 1);
    click(&mut app, &ctx, "Ascending");
    let output = settle(&mut app, &ctx);
    let state = app.table_workspace.as_ref().unwrap();
    assert_eq!(state.table.rows[0].line, 4);
    let pos = locate(&output, "4");
    click_at(&mut app, &ctx, pos, 2);
    let f = app.active().unwrap();
    assert!(!f.in_table());
    let index = text.find("second").unwrap();
    assert_eq!(f.editor_state.pending_selection, Some(index..index));
    assert_eq!(f.content_revision, revision);
    assert_eq!(f.draft_text.as_deref(), Some(text));
    pick_view(&mut app, &ctx, "Table");
    settle(&mut app, &ctx);
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows[0].line, 4);
}

#[test]
fn header_filters_and_sort_follow_only_their_own_tab() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let id = document(&mut app, "report.TSV", "code\tproduct\n1\tpear\n2\tapple\n");
    app.active_mut().unwrap().editor_state.read_only = true;
    pick_view(&mut app, &ctx, "Table");
    assert_eq!(
        app.table_workspace.as_ref().unwrap().table.delimiter,
        Some(b'\t')
    );
    filter_column(&mut app, &ctx, 1, "apple");
    column_menu(&mut app, &ctx, 0);
    click(&mut app, &ctx, "Descending");
    let out = click(&mut app, &ctx, "Copy all");
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(s) if s=="2\tapple\n"))
    );
    document(&mut app, "notes.txt", "code\tproduct\n3\tpear");
    settle(&mut app, &ctx);
    assert!(app.table_workspace.is_none() && app.active().unwrap().table_format().is_none());
    document(&mut app, "orders.csv", "sku,qty\nA,3\nB,2");
    app.text_processing
        .return_to(crate::text_processing::Page::Data);
    click(&mut app, &ctx, "CSV / TSV table");
    settle(&mut app, &ctx);
    assert!(
        app.active().unwrap().in_table() && !app.data_tools.open && !app.text_processing.is_open()
    );
    assert_eq!(app.table_workspace.as_ref().unwrap().opt.sort, None);
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows.len(), 2);
    app.active_id = Some(id);
    settle(&mut app, &ctx);
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows.len(), 1);
    pick_view(&mut app, &ctx, "Source");
    assert!(app.table_workspace.is_none());
    assert!(app.active().unwrap().editor_state.read_only);
    pick_view(&mut app, &ctx, "Table");
    settle(&mut app, &ctx);
    assert_eq!(
        app.table_workspace.as_ref().unwrap().table.rows[0].cells[1],
        "apple"
    );
    click(&mut app, &ctx, "Clear filters");
    settle(&mut app, &ctx);
    let state = app.table_workspace.as_ref().unwrap();
    assert_eq!(state.opt.sort, Some((0, true)));
    assert_eq!(state.table.rows.len(), 2);
    assert_eq!(state.table.rows[0].line, 3);
    column_menu(&mut app, &ctx, 0);
    click(&mut app, &ctx, "Original order");
    settle(&mut app, &ctx);
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows[0].line, 2);
}

#[test]
fn column_selection_copies_only_matching_rows_in_source_column_order() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let text = "name,qty,region,status\nred,12,west,open\nblue,3,east,open\nblack,9,east,closed\n\"two\nlines\",8,east,open\n";
    let id = document(&mut app, "colors.csv", text);
    app.set_table_view(&ctx, true);
    click(&mut app, &ctx, "blue");
    let out = click(&mut app, &ctx, "Copy cell");
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c,egui::OutputCommand::CopyText(s) if s == "blue"))
    );
    filter_column(&mut app, &ctx, 2, "east");
    filter_column(&mut app, &ctx, 3, "open");
    column_menu(&mut app, &ctx, 0);
    draw(&mut app, &ctx, vec![Event::Text("ignored".into())]);
    press(&mut app, &ctx, egui::Key::Escape, egui::Modifiers::NONE);
    click(&mut app, &ctx, "region");
    extend_selection(&mut app, &ctx, "name", egui::Modifiers::COMMAND);
    let expected = "blue\teast\n\"two\nlines\"\teast\n";
    let assert_copy = |out: egui::FullOutput, expected: &str| {
        assert!(
            out.platform_output
                .commands
                .iter()
                .any(|c| matches!(c,egui::OutputCommand::CopyText(s) if s == expected)),
            "{:?}",
            out.platform_output.commands
        )
    };
    assert_copy(draw(&mut app, &ctx, vec![Event::Copy]), expected);
    assert_copy(click(&mut app, &ctx, "Copy columns"), expected);
    draw(&mut app, &ctx, vec![Event::Paste("not a bulk edit".into())]);
    press(&mut app, &ctx, egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(text));
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("selection.tsv");
    let state = app.table_workspace.as_mut().unwrap();
    assert_eq!(state.table.rows.len(), 2);
    state.export_target = Some(target.clone());
    click(&mut app, &ctx, "More");
    click(&mut app, &ctx, "Export…");
    assert_eq!(std::fs::read_to_string(target).unwrap(), expected);
    click(&mut app, &ctx, "qty");
    assert_copy(click(&mut app, &ctx, "Copy columns"), "3\n8\n");
    extend_selection(&mut app, &ctx, "status", egui::Modifiers::SHIFT);
    click(&mut app, &ctx, "More");
    click(&mut app, &ctx, "Extract to tab");
    assert_ne!(app.active_id, Some(id));
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("3\teast\topen\n8\teast\topen\n")
    );
    assert_eq!(
        app.files
            .iter()
            .find(|f| f.id == id)
            .unwrap()
            .draft_text
            .as_deref(),
        Some(text)
    );
}

#[test]
fn filtered_selection_keeps_order_and_recovers_from_empty_results() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let text = "id,area,qty\na,north,10\nb,south,3\nc,north,2\n";
    document(&mut app, "orders.csv", text);
    app.set_table_view(&ctx, true);
    click(&mut app, &ctx, "id");
    extend_selection(&mut app, &ctx, "qty", egui::Modifiers::CTRL);
    filter_column(&mut app, &ctx, 1, "north");
    column_menu(&mut app, &ctx, 2);
    click(&mut app, &ctx, "Ascending");
    settle(&mut app, &ctx);
    let out = draw(&mut app, &ctx, vec![Event::Copy]);
    assert!(
        out.platform_output
            .commands
            .iter()
            .any(|c| matches!(c,egui::OutputCommand::CopyText(s) if s=="c\t2\na\t10\n"))
    );
    column_menu(&mut app, &ctx, 0);
    draw(&mut app, &ctx, vec![Event::Text("no matches".into())]);
    press(&mut app, &ctx, egui::Key::Enter, egui::Modifiers::NONE);
    settle(&mut app, &ctx);
    assert!(app.table_workspace.as_ref().unwrap().table.rows.is_empty());
    column_menu(&mut app, &ctx, 0);
    click(&mut app, &ctx, "Clear filter");
    settle(&mut app, &ctx);
    assert_eq!(app.table_workspace.as_ref().unwrap().table.rows.len(), 2);
    click(&mut app, &ctx, "north");
    assert!(
        app.table_workspace
            .as_ref()
            .unwrap()
            .columns
            .selected
            .is_empty()
    );
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(text));
}

#[test]
fn preview_preserves_split_selection_undo_and_guards_hidden_source() {
    use crate::shortcuts::Action;
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let text = "key,value\nA,1\nB,2\n";
    document(&mut app, "keys.csv", text);
    let file = app.active_mut().unwrap();
    file.set_split(&ctx, Some(crate::split::Direction::Columns));
    file.editor_state.pending_selection = Some(10..11);
    settle(&mut app, &ctx);
    let key = |action: Action| {
        let binding = action.binding();
        Event::Key {
            key: binding.logical_key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: binding.modifiers,
        }
    };
    pick_view(&mut app, &ctx, "Table");
    draw(
        &mut app,
        &ctx,
        vec![key(Action::DeleteLine), Event::Paste("bad".into())],
    );
    pick_view(&mut app, &ctx, "Source");
    settle(&mut app, &ctx);
    let file = app.active().unwrap();
    assert_eq!(file.draft_text.as_deref(), Some(text));
    assert!(file.editor_state.split.is_some());
    let cursor = file.editor_state.cursor.unwrap();
    assert_eq!(cursor.secondary.index..cursor.primary.index, 10..11);
    draw(&mut app, &ctx, vec![Event::Text("C".into())]);
    pick_view(&mut app, &ctx, "Table");
    settle(&mut app, &ctx);
    assert_eq!(
        app.table_workspace.as_ref().unwrap().table.rows[0].cells[0],
        "C"
    );
    pick_view(&mut app, &ctx, "Source");
    draw(&mut app, &ctx, vec![key(Action::Undo)]);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(text));
    let tools = &mut app.active_mut().unwrap().editor_state.tools;
    tools.query = "A".into();
    tools.replacement = "bad".into();
    pick_view(&mut app, &ctx, "Table");
    draw(&mut app, &ctx, vec![key(Action::ReplaceAll)]);
    let file = app.active().unwrap();
    assert!(!file.in_table() && file.editor_state.tools.replace_open);
    assert_eq!(file.draft_text.as_deref(), Some(text));
}

#[test]
fn wide_table_scrolls_both_axes_and_only_paints_visible_cells() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let header = (0..40)
        .map(|i| format!("col{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let text = format!(
        "{header}\n{}",
        format!("{}last\n", "v,".repeat(39)).repeat(20_000)
    );
    document(&mut app, "wide.csv", &text);
    app.set_table_view(&ctx, true);
    let out = settle(&mut app, &ctx);
    assert_eq!(
        app.table_workspace.as_ref().unwrap().table.rows.len(),
        20_000
    );
    assert!(out.shapes.len() < 1500);
    let pos = locate(&out, "v");
    for delta in [vec2(-20_000., 0.), vec2(0., -4000.)] {
        draw(
            &mut app,
            &ctx,
            vec![
                Event::PointerMoved(pos),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    modifiers: Default::default(),
                },
            ],
        );
        settle(&mut app, &ctx);
    }
    // egui smooths wheel deltas across frames. Finish the gesture before
    // locating and clicking the first visible record in the final column.
    for _ in 0..4 {
        draw(&mut app, &ctx, vec![Event::PointerMoved(pos)]);
    }
    let out = settle(&mut app, &ctx);
    let last = locate(&out, "last");
    assert!((last.x - locate(&out, "col39").x).abs() < 20.);
    click_at(&mut app, &ctx, last, 1);
    let s = app.table_workspace.as_ref().unwrap();
    assert!(
        s.selected.is_some_and(|n| n > 0),
        "selected {:?} at {last:?}",
        s.selected
    );
    assert_eq!(s.selected_cell, 39);
}

#[test]
fn stale_table_is_reparsed_and_hex_and_other_suffixes_have_no_picker() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    document(&mut app, "items.csv", "sku,qty\nA,1\n");
    app.set_table_view(&ctx, true);
    settle(&mut app, &ctx);
    let f = app.active_mut().unwrap();
    f.draft_text = Some("sku,qty\nB,3\n".into());
    f.sync_draft();
    settle(&mut app, &ctx);
    assert_eq!(
        app.table_workspace.as_ref().unwrap().table.rows[0].cells[0],
        "B"
    );
    let f = app.active_mut().unwrap();
    f.view = crate::ViewMode::Hex;
    assert!(f.table_format().is_none());
    f.view = crate::ViewMode::Text;
    f.path = PathBuf::from("/synthetic/items.csv.txt");
    assert!(f.table_format().is_none());
    f.source_path = Some(PathBuf::from("/synthetic/items.TSV"));
    assert_eq!(f.table_format(), Some("TSV"));
    f.is_binary = true;
    assert!(f.table_format().is_none());
}

#[test]
fn empty_and_oversize_tables_recover_without_exposing_previous_rows() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    document(&mut app, "records.tsv", "code\tname\n1\tpear\n");
    app.open_data(&ctx, Csv);
    settle(&mut app, &ctx);
    for text in [
        "code\tname\n".to_owned(),
        "x\t".repeat(513),
        "code\tname\n2\tapple".to_owned(),
    ] {
        let file = app.active_mut().unwrap();
        file.draft_text = Some(text.clone());
        file.sync_draft();
        settle(&mut app, &ctx);
        let state = app.table_workspace.as_ref().unwrap();
        assert_eq!(state.error.contains("512"), text.len() > 512);
        assert_eq!(state.table.rows.len(), usize::from(text.contains("apple")));
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&text));
    }
}

#[test]
#[ignore = "manual review: set LT_VIS to an output directory"]
fn preview_workspace_tables() {
    use crate::external_diff::visual_tests::{rasterize, update_textures};
    let root = PathBuf::from(std::env::var_os("LT_VIS").unwrap());
    for (name, zh, light, width) in [
        ("table", true, false, 1200.),
        ("filter", true, true, 1200.),
        ("columns", true, false, 1200.),
        ("more", true, true, 1200.),
        ("narrow", false, true, 480.),
        ("source", true, false, 1200.),
        ("picker", true, false, 1200.),
        ("cell-edit", true, false, 1200.),
    ] {
        let mut app = LiteTextApp {
            lang: if zh { Lang::ZhCn } else { Lang::En },
            ..Default::default()
        };
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let pal = app.workspace_theme.palette(Some(if light {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        }));
        crate::apply_style(&ctx, &pal);
        let mut text = String::from("订单编号,商品名称,分类,数量,单价,状态,发货城市\n");
        for i in 0..48 {
            let j = i % 4;
            text.push_str(&format!(
                "LT-{:05},{},{},{},{:.2},{},{}\n",
                1000 + i,
                ["钢笔", "A5 笔记本", "收纳箱", "USB-C 充电线"][j],
                ["文具", "文具", "家居", "数码"][j],
                1 + i % 6,
                12.5 + i as f64,
                ["已发货", "待打包", "已签收", "已发货"][j],
                ["上海", "成都", "深圳", "杭州"][j]
            ));
        }
        let id = document(&mut app, "订单明细.csv", &text);
        if name != "source" {
            app.set_table_view(&ctx, true);
            if matches!(name, "columns" | "narrow") {
                let view = app
                    .active_mut()
                    .unwrap()
                    .editor_state
                    .table_view
                    .as_mut()
                    .unwrap();
                view.options.filters.insert(5, "已发货".into());
                view.options.sort = Some((4, true));
            }
        } else {
            app.active_mut().unwrap().editor_state.pending_selection = Some(0..0);
        }
        let mut textures = std::collections::HashMap::new();
        let mut trigger = None;
        for n in 0..16 {
            if name == "picker" && n == 8 {
                ctx.memory_mut(|m| m.open_popup(Id::new(("table_mode", id))));
            }
            if name == "cell-edit" && n == 8 {
                let state = app.table_workspace.as_mut().unwrap();
                state.selected = Some(5);
                state.selected_cell = 1;
                state.grid_ui.start_edit = true;
            }
            if matches!(name, "columns" | "narrow") && n == 8 {
                app.table_workspace
                    .as_mut()
                    .unwrap()
                    .columns
                    .selected
                    .extend([0, 1, 4]);
            }
            let events = match (n, trigger) {
                (5 | 6, Some(pos)) => vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: n == 5,
                        modifiers: Default::default(),
                    },
                ],
                (9, _) if name == "filter" => vec![Event::Text("已发货".into())],
                _ => vec![],
            };
            let out = frame(&mut app, &ctx, &pal, vec2(width, 800.), events);
            if n == 4 {
                trigger = match name {
                    "filter" => Some(
                        ctx.data(|d| d.get_temp::<Rect>(Id::new(("column_trigger", 5usize))))
                            .unwrap()
                            .center(),
                    ),
                    "more" => Some(locate(&out, "更多")),
                    _ => None,
                };
            }
            update_textures(&mut textures, &out.textures_delta);
            if n == 15 {
                let p = ctx.tessellate(out.shapes, 1.);
                let img = rasterize(&p, &textures);
                image::imageops::crop_imm(&img, 0, 0, width as u32, 800)
                    .to_image()
                    .save(root.join(format!("{name}.png")))
                    .unwrap();
            }
            for id in &out.textures_delta.free {
                textures.remove(id);
            }
        }
    }
}
