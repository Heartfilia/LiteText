use super::*;

fn query(text: &str, opt: Options) -> scan::Table {
    scan::scan(text, &opt, &Default::default(), &AtomicBool::new(false)).unwrap()
}

fn frame(app: &mut LiteTextApp, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1080., 760.),
            )),
            events,
            ..Default::default()
        },
        |ctx| app.data_window(ctx, &crate::DARK),
    )
}

fn locate(app: &mut LiteTextApp, ctx: &egui::Context, label: &str) -> egui::Pos2 {
    for _ in 0..3 {
        frame(app, ctx, vec![]);
    }
    frame(app, ctx, vec![])
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}"))
}

fn click(app: &mut LiteTextApp, ctx: &egui::Context, label: &str, times: usize) {
    let pos = locate(app, ctx, label);
    // Separate gestures in virtual time; egui counts clicks globally across widgets.
    let time = ctx.input(|i| i.time) + 0.7;
    let _ = ctx.run(
        egui::RawInput {
            time: Some(time),
            events: vec![egui::Event::PointerMoved(pos)],
            ..Default::default()
        },
        |ctx| app.data_window(ctx, &crate::DARK),
    );
    for _ in 0..times {
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }
}

fn loaded(app: &mut LiteTextApp, ctx: &egui::Context) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while app.data_tools.job.is_some() && app.data_tools.table.rows.is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            app.data_tools.error
        );
        frame(app, ctx, vec![]);
    }
    assert!(app.data_tools.error.is_empty(), "{}", app.data_tools.error);
}

#[test]
fn export_uses_filtered_rows_and_keeps_open_documents_and_stale_results_safe() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source.log");
    let target = temp.path().join("only-errors.txt");
    let text = "INFO start\r\nERROR 猫\r\nWARN retry\nERROR end";
    std::fs::write(&source, text).unwrap();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    app.open_paths(vec![source.clone()]);
    app.open_data(&ctx, Logs);
    loaded(&mut app, &ctx);
    app.data_tools.opt.levels = [true, false, false, false, false];
    app.data_tools.export_target = Some(target.clone());
    click(&mut app, &ctx, "Export…", 1);
    assert!(!target.exists());
    click(&mut app, &ctx, "Apply / refresh", 1);
    loaded(&mut app, &ctx);
    click(&mut app, &ctx, "Export…", 1);
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "ERROR 猫\r\nERROR end"
    );
    app.data_tools.export_target = Some(source.clone());
    click(&mut app, &ctx, "Export…", 1);
    assert!(app.data_tools.export_status.contains("Export failed"));
    assert_eq!(std::fs::read_to_string(&source).unwrap(), text);
    let file = app.active_mut().unwrap();
    file.draft_text = Some("unsaved".into());
    file.sync_draft();
    app.data_tools.export_target = Some(temp.path().join("stale.txt"));
    click(&mut app, &ctx, "Export…", 1);
    assert!(!temp.path().join("stale.txt").exists());
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("unsaved"));
}

#[test]
fn jsonl_window_reveals_errors_and_extracts_only_valid_records() {
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    app.new_document();
    let text = "{\"id\":1}\r\n{bad}\r\n{\"id\":2}";
    let f = app.active_mut().unwrap();
    f.draft_text = Some(text.into());
    f.sync_draft();
    f.editor_state.read_only = true;
    app.open_data(&ctx, JsonLines);
    app.data_tools.opt.paths = "$.id".into();
    click(&mut app, &ctx, "Query", 1);
    loaded(&mut app, &ctx);
    let err = app.data_tools.table.rows[1].cells[0].clone();
    click(&mut app, &ctx, "Errors only", 1);
    click(&mut app, &ctx, &err, 2);
    assert_eq!(
        app.active().unwrap().editor_state.pending_selection,
        Some(10..10)
    );
    click(&mut app, &ctx, "Extract to tab", 1);
    assert_eq!(app.files.len(), 2);
    assert_eq!(app.files[0].draft_text.as_deref(), Some(text));
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("1\n2\n"));
    assert!(app.active().unwrap().has_unsaved_changes());
}

#[test]
fn stale_bookmarks_cannot_be_extracted_or_revealed() {
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.draft_text = Some("猫\r\nexample".into());
    file.sync_draft();
    file.editor_state.tools.bookmarks.insert(5);
    app.open_data(&ctx, Bookmarks);
    loaded(&mut app, &ctx);
    app.active_mut()
        .unwrap()
        .editor_state
        .tools
        .bookmarks
        .clear();
    click(&mut app, &ctx, "example", 2);
    click(&mut app, &ctx, "Extract bookmarked lines", 1);
    assert!(
        app.active()
            .unwrap()
            .editor_state
            .pending_selection
            .is_none()
    );
    assert_eq!(app.files.len(), 1);
}

#[test]
fn tail_scroll_pauses_and_resumes_without_touching_unsaved_editor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.log");
    std::fs::write(&path, format!("{}last\n", "record\n".repeat(1000))).unwrap();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.path = path.clone();
    file.draft_text = Some("unsaved".into());
    file.sync_draft();
    let id = file.id;
    app.open_data(&ctx, Tail);
    loaded(&mut app, &ctx);
    assert!(app.data_tools.following(id));
    let pos = locate(&mut app, &ctx, "last");
    frame(
        &mut app,
        &ctx,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., 140.),
                modifiers: Default::default(),
            },
        ],
    );
    assert!(!app.data_tools.follow);
    let paused = app.data_tools.scroll.unwrap();
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"new record\n")
        .unwrap();
    let job = app.data_tools.job.as_ref().unwrap();
    let Message::Append(delta) = job.rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!()
    };
    app.data_tools.live.append(&mut app.data_tools.table, delta);
    frame(&mut app, &ctx, vec![]);
    assert!(app.data_tools.scroll.unwrap() <= paused);
    click(&mut app, &ctx, "Latest +1", 1);
    locate(&mut app, &ctx, "new record");
    assert!(app.data_tools.follow);
    click(&mut app, &ctx, "Stop", 1);
    assert!(!app.data_tools.following(id));
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("unsaved"));
}

#[test]
fn leaving_tail_from_header_cancels_worker_and_only_back_reopens_the_launcher() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sample.log");
    std::fs::write(&path, "INFO ready\n").unwrap();
    for (button, back) in [("Back to text processing", true), ("Close", false)] {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp {
            lang: Lang::En,
            ..Default::default()
        };
        app.open_paths(vec![path.clone()]);
        let id = app.active_id.unwrap();
        app.open_data(&ctx, Tail);
        loaded(&mut app, &ctx);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let stop = app.data_tools.job.as_ref().unwrap().stop.clone();
        assert!(app.data_tools.following(id));
        let pos = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("tool_header", button))))
            .unwrap()
            .center();
        for pressed in [true, false] {
            frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert!(stop.load(Ordering::Acquire));
        assert!(!app.data_tools.following(id) && !app.data_tools.open);
        assert_eq!(app.text_processing.is_open(), back);
    }
}

#[test]
fn csv_header_reorders_rows_and_virtualizes_large_input() {
    let ctx = egui::Context::default();
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    app.new_document();
    let f = app.active_mut().unwrap();
    f.draft_text = Some(format!("name,price\n{}end,2\n", "item,55\n".repeat(40_000)));
    f.sync_draft();
    app.open_data(&ctx, Csv);
    loaded(&mut app, &ctx);
    click(&mut app, &ctx, "price", 1);
    loaded(&mut app, &ctx);
    assert_eq!(app.data_tools.table.rows[0].line, 40_002);
    assert!(frame(&mut app, &ctx, vec![]).shapes.len() < 1000);
    click(&mut app, &ctx, "end", 2);
    assert_eq!(
        app.active().unwrap().editor_state.pending_selection,
        Some(320011..320011)
    );
}

#[test]
fn invalid_queries_and_cancel_return_no_partial_table() {
    for opt in [
        Options {
            regex: true,
            include: "[".into(),
            ..Default::default()
        },
        Options {
            tool: JsonLines,
            paths: "$[".into(),
            ..Default::default()
        },
    ] {
        assert!(scan::scan("{}", &opt, &Default::default(), &AtomicBool::new(false)).is_err());
    }
    for tool in [Json, JsonLines, Logs, Csv, Bookmarks] {
        assert!(
            scan::scan(
                "{}",
                &Options {
                    tool,
                    ..Default::default()
                },
                &Default::default(),
                &AtomicBool::new(true)
            )
            .is_err()
        );
    }
}

#[test]
fn tail_evicts_old_records_while_counting_all_levels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("many.log");
    std::fs::write(&path, "WARN\n".repeat(25_000)).unwrap();
    let mut table = scan::Table::default();
    let mut live = tail::Live::default();
    let filter = scan::Filter::new(&Options::default()).unwrap();
    live.append(
        &mut table,
        tail::Tail::default().read(&path, &filter).unwrap().unwrap(),
    );
    assert_eq!(
        (table.rows.len(), table.rows[0].line, table.levels[1]),
        (20_000, 5001, 25_000)
    );
    assert!(live.skipped);
}

#[test]
fn log_levels_regex_and_exclusion_keep_original_line_numbers() {
    let table = query(
        "[WARN] 6\n[ERROR] ID:42\r\nERR id:23 retry\nERROR 5\n",
        Options {
            levels: [true, false, false, false, false],
            include: r"id:\d+".into(),
            exclude: "retry".into(),
            regex: true,
            ..Default::default()
        },
    );
    assert_eq!(table.levels, [3, 1, 0, 0, 0]);
    assert_eq!(table.rows[0].line, 2);
    assert_eq!(table.extract(None).unwrap(), "[ERROR] ID:42\r\n");
}

#[test]
fn tail_reassembles_utf8_and_resets_on_truncation_or_rotation() {
    use std::{fs, io::Write};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.log");
    let mut reader = tail::Tail::default();
    let mut live = tail::Live::default();
    let mut table = scan::Table::default();
    let filter = scan::Filter::new(&Options::default()).unwrap();
    fs::write(&path, b"first\r\n\xe7").unwrap();
    live.append(&mut table, reader.read(&path, &filter).unwrap().unwrap());
    let mut out = fs::OpenOptions::new().append(true).open(&path).unwrap();
    out.write_all(b"\x8c\xab").unwrap();
    live.append(&mut table, reader.read(&path, &filter).unwrap().unwrap());
    assert_eq!(table.extract(None).unwrap(), "first\r\n猫");
    out.write_all(b"!\n").unwrap();
    drop(out);
    live.append(&mut table, reader.read(&path, &filter).unwrap().unwrap());
    assert_eq!(table.extract(None).unwrap(), "first\r\n猫!\n");
    assert!(reader.read(&path, &filter).unwrap().is_none());
    fs::write(&path, "x\n").unwrap();
    live.append(&mut table, reader.read(&path, &filter).unwrap().unwrap());
    assert_eq!(table.extract(None).unwrap(), "x\n");
    fs::rename(&path, dir.path().join("old")).unwrap();
    fs::write(&path, "x\nnext").unwrap();
    let delta = reader.read(&path, &filter).unwrap().unwrap();
    assert!(delta.reset);
    live.append(&mut table, delta);
    assert_eq!(table.extract(None).unwrap(), "x\nnext");
}

#[test]
fn json_lines_preserve_missing_columns_and_report_bad_lines() {
    let table = query(
        "{\"id\":1,\"name\":\"猫\"}\r\n\r\n{bad}\n{\"id\":2}",
        Options {
            tool: JsonLines,
            paths: "$.name\n$.id".into(),
            ..Default::default()
        },
    );
    assert_eq!(table.total, 3);
    assert_eq!(table.errors, 1);
    assert_eq!(table.rows[table.error_rows[0]].line, 3);
    assert_eq!(table.extract(None).unwrap(), "猫\t1\n\t2\n");
    assert_eq!(table.extract(Some(1)).unwrap(), "1\n2\n");
}

#[test]
fn jsonpath_filters_and_array_rows() {
    let text = "[\n {\"price\": 12, \"name\":\"a\"},\n {\"price\": 20, \"name\":\"b\"}]";
    let table = query(
        text,
        Options {
            tool: Json,
            paths: "$[?@.price > 15].name".into(),
            ..Default::default()
        },
    );
    assert_eq!(table.extract(None).unwrap(), "b\n");
    let table = query(
        text,
        Options {
            tool: Json,
            paths: "$.price\n$.name".into(),
            array_rows: true,
            ..Default::default()
        },
    );
    assert_eq!(table.rows[1].line, 3);
    assert_eq!(table.extract(None).unwrap(), "12\ta\n20\tb\n");
}

#[test]
fn table_handles_quoted_newlines_sort_and_source_jump() {
    let table = query(
        "name,price\r\n\"a,b\r\na\",12\r\nb,2\r\nc,55",
        Options {
            tool: Csv,
            sort: Some((1, false)),
            ..Default::default()
        },
    );
    assert_eq!(table.delimiter, Some(b','));
    assert_eq!(table.rows[0].line, 4);
    assert_eq!(table.extract(Some(0)).unwrap(), "b\n\"a,b\r\na\"\nc\n");
    let table = query(
        "one\ttwo\n猫\t42\n42\tno",
        Options {
            tool: Csv,
            column: Some(1),
            include: "42".into(),
            ..Default::default()
        },
    );
    assert_eq!(table.extract(None).unwrap(), "猫\t42\n");
}

#[test]
fn bookmark_extraction_deduplicates_lines_and_preserves_crlf() {
    let table = scan::scan(
        "猫\r\nhello\nend",
        &Options {
            tool: Bookmarks,
            ..Default::default()
        },
        &BTreeSet::from([0, 3, 11]),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(table.extract(None).unwrap(), "猫\r\nend");
}
