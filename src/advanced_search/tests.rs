use super::*;

#[test]
fn mixed_script_ink_in_search_result_title_and_preview() {
    use crate::typography::ink_tests::{context, painted};
    let Some(ctx) = context() else { return };
    let row = scan::Row {
        tab: 0,
        line: 10,
        column: 4,
        characters: 3..6,
        preview: "结果 H0中".into(),
    };
    ctx.set_pixels_per_point(1.25);
    let output = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            tool_ui::style(ui, &crate::DARK);
            search_row(ui, &crate::DARK, 28., "文件 H0中.log", &row);
        });
    });
    painted(&output, "文件 H0中.log");
    painted(&output, "结果 H0中");
}

fn draft(app: &mut LiteTextApp, source: &str) {
    app.new_document();
    let file = app.active_mut().unwrap();
    file.draft_text = Some(source.into());
    file.sync_draft();
}

fn run(
    state: &mut State,
    app: &mut LiteTextApp,
    ctx: &egui::Context,
    action: Action,
) -> Result<(), String> {
    state.start(app, ctx, action)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.job.is_some() {
        state.poll(app, ctx)?;
        assert!(
            std::time::Instant::now() < deadline,
            "search worker timeout"
        );
        std::thread::yield_now();
    }
    Ok(())
}

fn undo(ctx: &egui::Context, app: &mut LiteTextApp) {
    for focus in [true, false] {
        let mut input = egui::RawInput::default();
        if !focus {
            input.modifiers = egui::Modifiers::COMMAND;
            input.events.push(egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            });
        }
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::draft_editor(
                    ui,
                    app.active_mut().unwrap(),
                    &crate::DARK,
                    focus,
                    crate::Lang::En,
                );
            });
        });
    }
}

#[test]
fn replacement_preview_expands_groups_without_edit_and_revalidates_at_confirmation() {
    let ctx = egui::Context::default();
    for mode in ["apply", "stale", "lock", "cancel", "close"] {
        let mut app = LiteTextApp::default();
        draft(&mut app, "a\n猫12\n猫34");
        let mut state = State::default();
        state.options.query = r"猫(\d+)".into();
        state.options.regex = true;
        state.options.replacement = "id:$1".into();
        state.start_preview(&app, &ctx).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.job.is_some() {
            state.poll(&mut app, &ctx).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            state.preview.as_ref().unwrap().preview,
            vec![
                (2, "猫12".to_owned(), "id:12".to_owned()),
                (3, "猫34".to_owned(), "id:34".to_owned())
            ]
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("a\n猫12\n猫34")
        );
        match mode {
            "close" => {
                app.advanced_search = state;
                app.close_tab(app.active_id.unwrap());
                assert!(app.advanced_search.preview.is_none());
                assert!(app.advanced_search.docs.is_empty());
                continue;
            }
            "cancel" => {
                state.reset();
                assert!(state.preview.is_none());
                continue;
            }
            "lock" => app.active_mut().unwrap().editor_state.read_only = true,
            "stale" => crate::text_tools::replace_range(
                app.active_mut().unwrap(),
                &ctx,
                0..1,
                "later".into(),
            ),
            _ => {}
        }
        let output = scan::Output {
            change: state.preview.take(),
            ..Default::default()
        };
        let result = state.publish(&mut app, &ctx, Action::Replace, output);
        if mode == "apply" {
            result.unwrap();
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some("a\nid:12\nid:34")
            );
            undo(&ctx, &mut app);
        } else {
            assert!(result.is_err());
        }
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(if mode == "stale" {
                "later\n猫12\n猫34"
            } else {
                "a\n猫12\n猫34"
            })
        );
    }
}

#[test]
fn quick_preview_limits_rows_but_applies_the_whole_large_document_once() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    let original = "猫12\r\n".repeat(40_000);
    draft(&mut app, &original);
    let file = app.active_mut().unwrap();
    let tools = &mut file.editor_state.tools;
    tools.query = r"猫(\d+)".into();
    tools.replacement = "id=$1".into();
    tools.regex = true;
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("preview_search"), file.id));
    let _ = ctx.run(Default::default(), |ctx| {
        app.advanced_search_window(ctx, &crate::DARK)
    });
    let mut state = std::mem::take(&mut app.advanced_search);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.job.is_some() {
        state.poll(&mut app, &ctx).unwrap();
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let preview = state.preview.as_ref().unwrap();
    assert_eq!(preview.count, 40_000);
    assert_eq!(preview.preview.len(), 200);
    assert_eq!(preview.preview[199].0, 200);
    assert!(preview.prepared.is_some());
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&original));
    let output = scan::Output {
        change: state.preview.take(),
        ..Default::default()
    };
    state
        .publish(&mut app, &ctx, Action::Replace, output)
        .unwrap();
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&"id=12\r\n".repeat(40_000)));
    undo(&ctx, &mut app);
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&original));
}

#[test]
fn unsaved_logs_to_new_tab_count_undo_and_deduplicate_in_source_order() {
    use crate::line_tools::Operation;
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    let first = "ignore\nreq-7 发起\nreq-7 接收 req-7";
    let second = "req-7 发起\nunrelated\nreq-7 完成";
    draft(&mut app, first);
    let first_id = app.active_id.unwrap();
    draft(&mut app, second);
    let second_id = app.active_id.unwrap();
    let mut state = State::default();
    state.options.query = "req-7".into();
    state.options.scope = Scope::All;
    run(&mut state, &mut app, &ctx, Action::Find).unwrap();
    let results = state.results.as_ref().unwrap();
    assert_eq!((results.tabs, results.count), (2, 5));
    assert_eq!(
        results
            .rows
            .iter()
            .map(|r| (r.tab, r.line))
            .collect::<Vec<_>>(),
        [(0, 2), (0, 3), (0, 3), (1, 1), (1, 3)]
    );
    reveal(&mut app, &state.docs[0], &results.rows[0]).unwrap();
    assert_eq!(app.active_id, Some(first_id));
    assert_eq!(
        app.active().unwrap().editor_state.pending_selection,
        Some(7..12)
    );
    assert!(state.start(&app, &ctx, Action::Replace).is_err());
    run(
        &mut state,
        &mut app,
        &ctx,
        Action::Extract(Destination::Tab),
    )
    .unwrap();
    let extracted = "req-7 发起\nreq-7 接收 req-7\nreq-7 发起\nreq-7 完成";
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(extracted));
    app.apply_line_tool(&ctx, Operation::Count);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("2\treq-7 发起\n1\treq-7 接收 req-7\n1\treq-7 完成")
    );
    undo(&ctx, &mut app);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(extracted));
    app.apply_line_tool(&ctx, Operation::Deduplicate);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("req-7 发起\nreq-7 接收 req-7\nreq-7 完成")
    );
    for (id, original) in [(first_id, first), (second_id, second)] {
        let file = app.files.iter().find(|f| f.id == id).unwrap();
        assert_eq!(file.draft_text.as_deref(), Some(original));
        assert!(file.path.as_os_str().is_empty());
    }
}

#[test]
fn selection_is_frozen_for_regex_replace_and_one_undo_in_both_editors() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        let prefix = format!("{}🙂猫7\r\n", "a".repeat(if large { 270_000 } else { 0 }));
        let selected = "猫1 和 猫22";
        let original = format!("{prefix}{selected}\r\n猫3");
        draft(&mut app, &original);
        let file = app.active_mut().unwrap();
        file.encoding = crate::recovery::Encoding::Utf16Le;
        if large {
            file.activate_large(&ctx);
        }
        let start = prefix.chars().count();
        file.editor_state.cursor = Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(start + selected.chars().count()),
            egui::text::CCursor::new(start),
        ));
        let mut state = State::default();
        state.options.scope = Scope::Selection;
        state.options.query = r"猫(?P<n>\d+)".into();
        state.options.regex = true;
        state.options.replacement = "狗${n}".into();
        run(&mut state, &mut app, &ctx, Action::Find).unwrap();
        let results = state.results.as_ref().unwrap();
        assert_eq!(results.count, 2);
        assert_eq!(results.rows[1].characters, start + 5..start + 8);
        assert_eq!((results.rows[1].line, results.rows[1].column), (2, 6));
        app.active_mut().unwrap().editor_state.cursor = None;
        app.focus_editor = None;
        run(&mut state, &mut app, &ctx, Action::Replace).unwrap();
        assert_eq!(app.focus_editor, app.active_id);
        let editor = &app.active().unwrap().editor_state;
        assert!(editor.focus_requested);
        assert!(editor.pending_selection.is_none());
        assert_eq!(editor.cursor.unwrap().primary.index, start);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(format!("{prefix}狗1 和 狗22\r\n猫3").as_str())
        );
        assert_eq!(
            app.active().unwrap().encoding,
            crate::recovery::Encoding::Utf16Le
        );
        undo(&ctx, &mut app);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
    }
}

fn scan(text: &str, options: Options, action: Action) -> Result<scan::Output, String> {
    let mut app = LiteTextApp::default();
    draft(&mut app, text);
    let doc = targets(&app, Scope::Current)?.pop().unwrap();
    let mut scan = scan::Scan::new(options, action, Arc::new(AtomicBool::new(false)))?;
    scan.document(0, &doc, text, action)?;
    Ok(scan.output)
}

#[test]
fn unicode_whole_words_literals_and_named_capture_extraction() {
    let opts = Options {
        word: true,
        ignore_case: true,
        query: "C++".into(),
        ..Default::default()
    };
    let found = scan("中C++ C++ C++9 c++_ c++", opts, Action::Find).unwrap();
    assert_eq!(found.results.count, 2);
    let mut options = Options {
        regex: true,
        extract: Extract::Capture,
        query: r"id=(?P<id>\w+)".into(),
        ..Default::default()
    };
    let action = Action::Extract(Destination::Copy);
    for group in ["id", "1"] {
        options.group = group.into();
        let out = scan("id=猫\r\nid=a id=b", options.clone(), action).unwrap();
        assert_eq!(out.extracted, "猫\na\nb");
    }
    options.group = "2".into();
    assert!(scan("id=x", options.clone(), action).is_err());
    options.query = "(".into();
    assert!(scan("id=x", options, Action::Find).is_err());
    let empty = Options {
        regex: true,
        extract: Extract::Capture,
        query: r"id=(\w*)".into(),
        group: "1".into(),
        ..Default::default()
    };
    assert_eq!(
        scan("id= id= id=x", empty, action).unwrap().extracted,
        "\n\nx"
    );
}

#[test]
fn extraction_preserves_crlf_handles_multiline_and_empty_hits_and_ignores_preview_limit() {
    let action = Action::Extract(Destination::Copy);
    let mut opts = Options {
        regex: true,
        query: r"a\r\nb|x+|(?m:^z)".into(),
        ..Default::default()
    };
    let text = "aa\r\nbb\r\nno\nx x\nz";
    assert_eq!(
        scan(text, opts.clone(), action).unwrap().extracted,
        "aa\r\nbb\r\nx x\nz"
    );
    opts.extract = Extract::Other;
    assert_eq!(scan(text, opts.clone(), action).unwrap().extracted, "no\n");
    opts.query = "(?m:^)".into();
    opts.extract = Extract::Matching;
    let many = "x\n".repeat(scan::PREVIEW_LIMIT + 1);
    let results = scan(&many, opts.clone(), Action::Find).unwrap().results;
    assert_eq!(results.rows.len(), scan::PREVIEW_LIMIT);
    assert!(results.count > results.rows.len());
    assert_eq!(scan(&many, opts, action).unwrap().extracted, many);
}

#[test]
fn stale_or_canceled_workers_cannot_edit_and_selection_never_falls_back_to_all() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp::default();
    draft(&mut app, "abc");
    assert!(targets(&app, Scope::Selection).is_err());
    let mut state = State::default();
    state.options.query = "abc".into();
    state.options.replacement = "wrong".into();
    state.start(&app, &ctx, Action::Replace).unwrap();
    let flag = state.job.as_ref().unwrap().canceled.clone();
    state.reset();
    assert!(flag.load(Ordering::Relaxed));
    state.start(&app, &ctx, Action::Replace).unwrap();
    app.active_mut().unwrap().draft_text = Some("xyz".into());
    app.active_mut().unwrap().sync_draft();
    assert!(state.poll(&mut app, &ctx).is_err());
    assert!(state.job.is_none());
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("xyz"));
    app.active_mut().unwrap().editor_state.caret_active = true;
    assert!(state.start(&app, &ctx, Action::Replace).is_err());
    assert!(targets(&app, Scope::Selection).is_err());
}

#[test]
fn export_is_utf8_and_refuses_an_open_original() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("input.txt");
    let to = dir.path().join("results.txt");
    std::fs::write(&from, "original").unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![from.clone()]);
    assert!(export(&app, &from, "other").is_err());
    let alias = dir.path().join("alias.txt");
    std::fs::hard_link(&from, &alias).unwrap();
    assert!(export(&app, &alias, "other").is_err());
    assert_eq!(std::fs::read_to_string(&alias).unwrap(), "original");
    assert_eq!(std::fs::read_to_string(from).unwrap(), "original");
    export(&app, &to, "中文\r\n").unwrap();
    assert_eq!(std::fs::read(to).unwrap(), "中文\r\n".as_bytes());
}

#[test]
fn read_only_views_block_replacement_both_at_start_and_on_publish() {
    let mut app = LiteTextApp::default();
    let ctx = egui::Context::default();
    draft(&mut app, "original");
    let mut state = State::default();
    state.options.query = "original".into();
    state.options.replacement = "other".into();
    run(&mut state, &mut app, &ctx, Action::Find).unwrap();
    for live in [false, true] {
        let file = app.active_mut().unwrap();
        file.view = if live { ViewMode::Text } else { ViewMode::Hex };
        file.language_override = Some("Markdown".into());
        file.markdown_mode = if live {
            markdown::Mode::Live
        } else {
            markdown::Mode::Source
        };
        assert!(state.start(&app, &ctx, Action::Replace).is_err());
        let prepared = scan("original", state.options.clone(), Action::Replace).unwrap();
        assert!(
            state
                .publish(&mut app, &ctx, Action::Replace, prepared)
                .is_err()
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("original")
        );
    }
}

#[test]
fn repeated_capture_growth_is_rejected_before_expansion() {
    let options = Options {
        regex: true,
        query: "(a+)".into(),
        replacement: "$1".repeat(100_000),
        ..Default::default()
    };
    assert!(scan(&"a".repeat(10_000), options, Action::Replace).is_err());
}
