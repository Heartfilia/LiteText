use super::*;

fn app(dir: &Path) -> LiteTextApp {
    let mut app = LiteTextApp {
        recovery_path_override: Some(dir.join("session.json")),
        ..Default::default()
    };
    app.preferences.path_override = Some(dir.join("prefs.json"));
    app
}

fn edit(app: &mut LiteTextApp, text: &str) {
    let f = app.active_mut().unwrap();
    f.draft_text = Some(text.into());
    f.sync_draft();
}

#[test]
fn disabled_excluded_and_failed_saves_do_not_create_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("doc.txt");
    fs::write(&path, "before").unwrap();
    let mut app = app(root);
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    edit(&mut app, "first");
    assert!(app.save_file(id));
    let history = app.history_root().unwrap();
    assert!(!history.exists());
    app.history_settings.enabled = true;
    app.history_settings.excluded.push(linkage::resolved(root));
    edit(&mut app, "excluded");
    assert!(app.save_file(id));
    assert!(!history.exists());
    app.history_settings.excluded.clear();
    fs::write(&path, "external").unwrap();
    edit(&mut app, "modified");
    assert!(!app.save_file(id));
    assert!(!history.exists());
    let pending = app.pending_save.take().unwrap();
    fs::write(&path, "newer").unwrap();
    assert!(!app.commit_save(id, &path, Some(&pending.expected)));
    assert!(!history.exists());
    assert_eq!(fs::read_to_string(&path).unwrap(), "newer");
}

#[test]
fn saves_keep_utf16_and_restore_as_an_independent_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("文档.txt");
    let enc = Encoding::Utf16Le;
    fs::write(&path, enc.encode("猫\r\n🐈").unwrap()).unwrap();
    let mut app = app(dir.path());
    app.history_settings.enabled = true;
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    edit(&mut app, "two");
    assert!(app.save_file(id));
    assert!(app.save_file(id));
    edit(&mut app, "three");
    assert!(app.save_file(id));
    let rows = entries(&app.history_root().unwrap()).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.text().unwrap()).collect::<Vec<_>>(),
        ["three", "two", "猫\r\n🐈"]
    );
    edit(&mut app, "working copy");
    let ctx = egui::Context::default();
    app.text_diff
        .compare_history(&ctx, "old", &rows[2].text().unwrap(), &app.files[0])
        .unwrap();
    assert!(app.text_diff.open);
    app.text_diff.close();
    app.restore_history_tab(&rows[2]).unwrap();
    let draft = app.active().unwrap();
    assert!(draft.path.as_os_str().is_empty() && draft.has_unsaved_changes());
    assert_eq!(draft.encoding, enc);
    assert_eq!(draft.draft_text.as_deref(), Some("猫\r\n🐈"));
    assert_eq!(app.files[0].draft_text.as_deref(), Some("working copy"));
    assert_eq!(fs::read(&path).unwrap(), enc.encode("three").unwrap());
    fs::write(&rows[2].path, "tampered").unwrap();
    assert!(app.restore_history_tab(&rows[2]).is_err());
    assert_eq!(app.files.len(), 2);
}

#[test]
fn approved_overwrite_captures_the_exact_external_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.txt");
    let mut app = app(dir.path());
    app.history_settings.enabled = true;
    app.new_document();
    edit(&mut app, "draft");
    fs::write(&path, "original").unwrap();
    let id = app.active_id.unwrap();
    assert!(!app.request_save_to(id, path.clone()));
    let pending = app.pending_save.take().unwrap();
    assert!(app.commit_save(id, &path, Some(&pending.expected)));
    let rows = entries(&app.history_root().unwrap()).unwrap();
    assert_eq!(rows[1].text().unwrap(), "original");
    assert_eq!(rows[0].text().unwrap(), "draft");
}

#[test]
fn retention_and_cleanup_only_touch_owned_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.txt");
    let mut app = app(dir.path());
    app.history_settings.enabled = true;
    app.new_document();
    let id = app.active_id.unwrap();
    edit(&mut app, "initial");
    assert!(app.request_save_to(id, path.clone()));
    for n in 0..22 {
        edit(&mut app, &format!("version {n}"));
        assert!(app.save_file(id));
    }
    let history = app.history_root().unwrap();
    let rows = entries(&history).unwrap();
    assert_eq!(rows.len(), PER_FILE);
    assert_eq!(rows[0].text().unwrap(), "version 21");
    fs::write(history.join("unrelated.snapshot"), "keep").unwrap();
    let second = dir.path().join("two.txt");
    assert!(app.request_save_to(id, second.clone()));
    clear(&history, Some(&key(&linkage::resolved(&path)))).unwrap();
    let left = entries(&history).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].key, key(&linkage::resolved(&second)));
    prune(
        &left,
        &app.history_settings,
        now() + 31 * 86_400_000_000_000,
    )
    .unwrap();
    assert!(entries(&history).unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(history.join("unrelated.snapshot")).unwrap(),
        "keep"
    );
}

#[test]
fn history_failure_does_not_report_failed_document_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.txt");
    let mut app = app(dir.path());
    app.history_settings.enabled = true;
    fs::write(app.history_root().unwrap(), "occupied").unwrap();
    app.new_document();
    edit(&mut app, "written");
    let id = app.active_id.unwrap();
    assert!(app.request_save_to(id, path.clone()));
    assert_eq!(fs::read_to_string(path).unwrap(), "written");
    assert!(app.local_history.warning.is_some());
    assert!(app.save_failure.is_none());
}

#[test]
fn autosave_records_versions_and_settings_survive_restart_without_snapshot_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.txt");
    fs::write(&path, "old").unwrap();
    let mut first = app(dir.path());
    first.load_preferences().unwrap();
    first.history_settings.enabled = true;
    first.history_settings.days = 7;
    first.history_settings.mib = 64;
    first
        .history_settings
        .excluded
        .push(dir.path().join("exclude"));
    first.auto_save_seconds = 1;
    first.open_paths(vec![path.clone()]);
    edit(&mut first, "new autosaved text");
    let ctx = egui::Context::default();
    first.auto_save_tick(&ctx);
    first
        .auto_save_state
        .get_mut(&first.active_id.unwrap())
        .unwrap()
        .1 -= std::time::Duration::from_secs(2);
    first.auto_save_tick(&ctx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "new autosaved text");
    first.save_preferences(true).unwrap();
    let mut restored = app(dir.path());
    restored.load_preferences().unwrap();
    assert!(restored.history_settings.enabled);
    assert_eq!(restored.history_settings.days, 7);
    assert_eq!(restored.history_settings.mib, 64);
    assert_eq!(
        restored.history_settings.excluded,
        first.history_settings.excluded
    );
    assert!(
        !fs::read_to_string(dir.path().join("prefs.json"))
            .unwrap()
            .contains("new autosaved text")
    );
    let rows = entries(&restored.history_root().unwrap()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text().unwrap(), "new autosaved text");
    assert_eq!(rows[1].text().unwrap(), "old");
}

#[test]
fn global_budget_keeps_newest_versions_across_documents_and_ignores_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let at = now();
    let mut paths = Vec::new();
    for i in 0..3 {
        let path = dir.path().join(format!(
            "lt1-{}-{}-0-{}.snapshot",
            key(Path::new(&i.to_string())),
            at - i,
            "b".repeat(64)
        ));
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX as u64)
            .unwrap();
        paths.push(path);
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        &paths[0],
        dir.path().join(format!(
            "lt1-{}-{at}-0-{}.snapshot",
            "a".repeat(64),
            "e".repeat(64)
        )),
    )
    .unwrap();
    let rows = entries(dir.path()).unwrap();
    assert_eq!(rows.len(), 3);
    prune(
        &rows,
        &Settings {
            mib: 16,
            ..Default::default()
        },
        at,
    )
    .unwrap();
    assert!(paths[0].exists() && paths[1].exists());
    assert!(!paths[2].exists());
}
