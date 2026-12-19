use super::*;
use std::fs;

fn request(dir: &Path, query: &str) -> Request {
    Request {
        folder: dir.to_string_lossy().into_owned(),
        search: Options {
            query: query.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn directory_scopes_match_relative_paths_and_count_only_eligible_text() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for folder in [
        "logs/2026",
        "target",
        "logs/.old",
        "logs/node_modules",
        "archive",
    ] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for path in [
        "a.log",
        "logs/2026/猫.LOG",
        "logs/.old/a.log",
        "target/a.log",
        "logs/node_modules/a.log",
        "logs/a.bak",
        "archive/x.log",
        "b.txt",
    ] {
        fs::write(dir.join(path), "猫🐈\r\nID=7 id=8 id=84x\n").unwrap();
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("a.log"), dir.join("link.log")).unwrap();
        std::os::unix::fs::symlink(dir, dir.join("logs/cycle")).unwrap();
    }
    let mut req = request(dir, r"id=\d+");
    req.search.regex = true;
    req.search.ignore_case = true;
    req.search.word = true;
    req.include = "**/*.log, ?.txt".into();
    req.exclude.push_str(",archive/");
    let report = search(req.clone(), &Progress::default()).unwrap();
    assert_eq!(
        (report.scanned, report.hits.tabs, report.hits.count),
        (3, 3, 6)
    );
    let first = &report.hits.rows[0];
    assert_eq!(
        (first.line, first.column, first.characters.clone()),
        (2, 1, 4..8)
    );
    assert_eq!(report.hits.rows[1].column, 6);
    req.hidden = true;
    req.include = "logs/**/*.log".into();
    let report = search(req.clone(), &Progress::default()).unwrap();
    assert_eq!(report.hits.tabs, 2);
    assert!(
        report
            .sources
            .iter()
            .any(|s| s.display == "logs/.old/a.log")
    );
    req.recursive = false;
    req.include = String::new();
    assert_eq!(search(req, &Progress::default()).unwrap().hits.count, 4);
}

#[test]
fn detects_bom_and_reports_skipped_files_without_modifying_them() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for enc in [Encoding::Utf16Be, Encoding::Utf16Le, Encoding::Utf8Bom] {
        fs::write(
            dir.join(format!("{enc:?}.txt")),
            enc.encode("a\n🐈猫").unwrap(),
        )
        .unwrap();
    }
    fs::write(dir.join("bytes"), [0, 9, 12]).unwrap();
    fs::write(dir.join("invalid"), [0xff, 0xff, 0xff]).unwrap();
    File::create(dir.join("huge"))
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    let report = search(request(dir, "猫"), &Progress::default()).unwrap();
    assert_eq!(
        (
            report.scanned,
            report.non_text,
            report.oversized,
            report.unreadable
        ),
        (3, 2, 1, 0)
    );
    assert_eq!(report.hits.count, 3);
    for row in &report.hits.rows {
        assert_eq!(row.characters, 3..4);
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 6);
}

#[test]
fn preview_limit_does_not_truncate_totals_or_keep_all_paths() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a", "b"] {
        fs::write(dir.path().join(name), "abc ".repeat(20_001)).unwrap();
    }
    let p = Progress::default();
    let report = search(request(dir.path(), "abc"), &p).unwrap();
    assert_eq!(
        (report.hits.rows.len(), report.hits.count, report.hits.tabs),
        (20_000, 40_002, 2)
    );
    assert_eq!(report.sources.len(), 1);
    assert_eq!(p.matches.load(Ordering::Relaxed), 40_002);
}

#[test]
fn cancel_discards_a_pending_worker_and_a_new_request_gets_its_own_results() {
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("data.txt"), "abc abc def").unwrap();
    let mut s = State {
        request: request(dir.path(), "abc"),
        ..Default::default()
    };
    s.start(&ctx);
    let progress = s.worker.as_ref().unwrap().progress.clone();
    s.reset();
    assert!(progress.canceled.load(Ordering::Relaxed));
    assert!(s.report.is_none());
    s.request.search.query = "def".into();
    s.start(&ctx);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while s.worker.is_some() {
        s.poll(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let results = s.report.unwrap();
    assert_eq!(results.hits.count, 1);
    assert_eq!(results.hits.rows[0].characters, 8..11);
}

fn drain_open(app: &mut LiteTextApp, ctx: &egui::Context) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while app.opening_files() {
        app.poll_background_io(ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        app.folder_search_window(ctx, &crate::DARK)
    });
}

#[test]
fn open_result_reveals_unicode_and_refuses_stale_disk_or_edited_tab() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.txt");
    let text = format!("{}猫🐈 hit", "abc\n".repeat(70_000));
    fs::write(&path, &text).unwrap();
    let mut app = LiteTextApp::default();
    let ctx = egui::Context::default();
    let mut state = State {
        open: true,
        report: Some(search(request(dir.path(), "hit"), &Progress::default()).unwrap()),
        ..Default::default()
    };
    state.jump(&mut app, 0, false).unwrap();
    app.folder_search = state;
    drain_open(&mut app, &ctx);
    let file = app.active_mut().unwrap();
    assert_eq!(
        file.editor_state.pending_selection.take(),
        Some(280_003..280_006)
    );
    file.draft_text = Some("not yet saved".into());
    file.sync_draft();
    let mut state = std::mem::take(&mut app.folder_search);
    assert_eq!(state.jump(&mut app, 0, false).unwrap_err(), DIFFERENT);
    assert_eq!(app.files.len(), 1);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("not yet saved")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    fs::write(&path, "replacement").unwrap();
    assert_eq!(state.jump(&mut app, 0, false).unwrap_err(), CHANGED);
    assert!(
        app.active()
            .unwrap()
            .editor_state
            .pending_selection
            .is_none()
    );
}

#[test]
fn switching_tabs_while_opening_a_result_preserves_focus() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("a.txt"), "hit").unwrap();
    let mut app = LiteTextApp::default();
    let ctx = egui::Context::default();
    let mut state = State {
        open: true,
        report: Some(search(request(temp.path(), "hit"), &Progress::default()).unwrap()),
        ..Default::default()
    };
    state.jump(&mut app, 0, false).unwrap();
    app.folder_search = state;
    app.poll_background_io(&ctx);
    app.new_document();
    let id = app.active_id;
    drain_open(&mut app, &ctx);
    assert_eq!(app.active_id, id);
    assert!(
        app.files
            .iter()
            .all(|f| f.editor_state.pending_selection.is_none())
    );
}

#[test]
fn selection_seeds_a_literal_query_and_directory_without_starting_search() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("current.log");
    fs::write(&path, "🐈a.*猫\nnext").unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![path]);
    app.folder_search.request.search.regex = true;
    let cursor = egui::text::CCursor::new;
    app.active_mut().unwrap().editor_state.cursor =
        Some(egui::text::CCursorRange::two(cursor(1), cursor(5)));
    app.open_folder_search();
    let req = &app.folder_search.request;
    assert_eq!(Path::new(&req.folder), dir.path().canonicalize().unwrap());
    assert_eq!(req.search.query, "a.*猫");
    assert!(!req.search.regex);
    assert!(app.folder_search.worker.is_none());
}

#[test]
fn shortcut_opens_from_welcome_without_searching_or_serializing_paths() {
    let mut app = LiteTextApp::default();
    let ctx = egui::Context::default();
    let event = egui::Event::Key {
        key: egui::Key::F,
        physical_key: None,
        modifiers: egui::Modifiers::SHIFT | egui::Modifiers::COMMAND,
        pressed: true,
        repeat: false,
    };
    let _ = ctx.run(
        egui::RawInput {
            events: vec![event],
            ..Default::default()
        },
        |ctx| {
            app.handle_shortcuts(ctx);
        },
    );
    assert!(app.folder_search.open && app.folder_search.worker.is_none());
    app.folder_search.request.folder = "search-path-not-persisted".into();
    assert!(
        !serde_json::to_string(&app)
            .unwrap()
            .contains("search-path-not-persisted")
    );
}
