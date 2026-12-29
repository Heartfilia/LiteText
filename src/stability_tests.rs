//! Lifecycle tests use only private, synthetic workspaces.
mod recovery_safety;
use super::*;
use std::{fs, path::Path, time::Duration};

fn workspace(root: &Path) -> LiteTextApp {
    LiteTextApp {
        recovery_path_override: Some(root.join("recovery/session.json")),
        scratch_dir: Some(root.join("drafts")),
        ..Default::default()
    }
}

fn edit(app: &mut LiteTextApp, text: &str) {
    let file = app.active_mut().unwrap();
    file.draft_text = Some(text.into());
    file.sync_draft();
}

// v0.5.2 stored a draft's title in the index and its path in the session.
// Neither file carried a mirror fingerprint.
fn legacy_drafts(root: &Path) -> Vec<(String, PathBuf, String)> {
    let app = workspace(root);
    let drafts = app.scratch_root().unwrap();
    let session = app.recovery_path().unwrap();
    fs::create_dir_all(&drafts).unwrap();
    fs::create_dir_all(session.parent().unwrap()).unwrap();
    let mut meta = serde_json::Map::new();
    let mut files = Vec::new();
    let mut expected = Vec::new();
    for (i, title) in ["查询草稿", "未命名 4", "未命名 9"].into_iter().enumerate() {
        let name = format!("{title}.txt");
        let path = drafts.join(&name);
        let body = format!("草稿 {i}\r\n第二行 ✓\n");
        fs::write(&path, &body).unwrap();
        let pinned = i == 0;
        meta.insert(
            name,
            serde_json::json!({
                "name":title, "pinned":pinned, "markdown_mode":"Source"
            }),
        );
        files.push(serde_json::json!({
            "id":i, "path":"", "name":title, "pinned":pinned, "view":"Text",
            "encoding":"Utf8", "saved_encoding":"Utf8", "line_ending":"Lf",
            "markdown_mode":"Source", "mirror":path
        }));
        expected.push((title.into(), path, body));
    }
    fs::write(
        drafts.join(".litetext-drafts.json"),
        serde_json::to_vec(&meta).unwrap(),
    )
    .unwrap();
    fs::write(
        session,
        serde_json::to_vec(&serde_json::json!({
            "version":2, "active_id":1, "files":files
        }))
        .unwrap(),
    )
    .unwrap();
    expected
}

fn archived_original(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap().join("LiteText Draft Backups");
    let mut paths = fs::read_dir(parent)
        .unwrap()
        .flatten()
        .map(|batch| batch.path().join(path.file_name().unwrap()))
        .filter(|p| p.is_file());
    let archived = paths
        .next()
        .expect("the original must be preserved in a backup batch");
    assert!(
        paths.next().is_none(),
        "unchanged drafts are archived only once"
    );
    archived
}

#[test]
fn legacy_drafts_import_once_and_move_originals_only_after_commit() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    for round in 0..3 {
        let mut app = workspace(dir.path());
        app.start_restore(app.recovery_path().unwrap(), app.scratch_root());
        app.finish_restore();
        assert_eq!(app.io_error, None);
        assert_eq!(app.files.len(), 3);
        assert_eq!(app.active().unwrap().name, original[1].0);
        assert!(app.files[0].pinned);
        if round == 0 {
            assert_eq!(
                app.recovery_indicator(app.active().unwrap()),
                RecoveryIndicator::Pending
            );
        }
        for (i, (name, path, text)) in original.iter().enumerate() {
            let f = &app.files[i];
            assert_eq!(f.name, *name);
            assert!(f.is_untitled());
            assert_ne!(f.scratch_path.as_ref(), Some(path));
            if round == 0 {
                assert_eq!(fs::read_to_string(path).unwrap(), *text);
            }
            if round < 2 || i != 1 {
                assert_eq!(f.draft_text.as_ref(), Some(text));
            } else {
                assert_eq!(f.draft_text.as_deref(), Some("new edit"));
            }
        }
        if round == 1 {
            edit(&mut app, "new edit");
        }
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        for (f, (name, path, text)) in app.files.iter().zip(&original) {
            assert_eq!(f.name, *name);
            assert_ne!(f.scratch_path.as_ref(), Some(path));
            assert!(f.mirror_proof.is_some());
            assert!(
                !path.exists(),
                "v0.5.2 must not rediscover an imported file"
            );
            assert_eq!(fs::read_to_string(archived_original(path)).unwrap(), *text);
        }
        assert_eq!(
            fs::read_dir(dir.path().join("recovery")).unwrap().count(),
            1
        );
    }
}

#[test]
fn already_copied_legacy_drafts_do_not_multiply_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    // Stop between publishing the replacement session and retiring its old
    // sources. All three titles (including the numbers) still match.
    let mut old = workspace(dir.path());
    old.restore_session();
    old.scratch_flush(None, true);
    recovery::store_buffers(
        &old.recovery_path().unwrap(),
        &old.files,
        old.active_id,
        true,
    )
    .unwrap();
    drop(old);
    for round in 0..2 {
        let mut next = workspace(dir.path());
        next.restore_session();
        assert_eq!(next.files.len(), 3);
        for (name, path, text) in &original {
            let source = if round > 0 {
                archived_original(path)
            } else {
                path.clone()
            };
            assert_eq!(fs::read_to_string(source).unwrap(), *text);
            assert_eq!(
                next.files
                    .iter()
                    .filter(|f| f.name == *name && f.draft_text.as_ref() == Some(text))
                    .count(),
                1
            );
        }
        next.write_recovery().unwrap();
    }
}

#[test]
fn legacy_drafts_with_different_numbers_need_more_than_a_unique_body_match() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    let mut old = workspace(dir.path());
    for (i, (name, _, text)) in original.iter().enumerate() {
        old.new_document();
        old.active_mut().unwrap().name = name.clone();
        old.active_mut().unwrap().pinned = i == 0;
        edit(&mut old, text);
    }
    old.write_recovery().unwrap();
    let names = old.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    drop(old);
    for _ in 0..3 {
        let mut app = workspace(dir.path());
        app.restore_session();
        assert_eq!(app.files.len(), 5);
        for (i, (name, _, body)) in original.iter().enumerate() {
            let matches = |title: &str| {
                app.files
                    .iter()
                    .any(|f| f.name == title && f.draft_text.as_ref() == Some(body))
            };
            assert!(matches(name) && matches(&names[i]));
        }
        app.write_recovery().unwrap();
    }
}

#[test]
fn interrupted_legacy_import_retries_and_keeps_different_edits() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    let mut app = workspace(dir.path());
    app.restore_session();
    edit(&mut app, "edited before session commit");
    app.scratch_flush(None, true);
    let index = app.scratch_root().unwrap().join(".litetext-drafts.json");
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(index).unwrap()).unwrap();
    assert!(meta["未命名 4.txt"].get("imported").is_none());
    assert!(scratch::claim(&original[1].1).is_err());
    drop(app);

    for round in 0..2 {
        let mut app = workspace(dir.path());
        app.restore_session();
        assert_eq!(app.io_error, None);
        assert_eq!(app.files.len(), 4);
        assert!(
            app.files
                .iter()
                .any(|f| f.draft_text.as_deref() == Some("edited before session commit"))
        );
        for (_, path, text) in &original {
            assert!(
                app.files
                    .iter()
                    .any(|f| f.draft_text.as_ref() == Some(text))
            );
            let source = if round == 0 {
                path.clone()
            } else {
                archived_original(path)
            };
            assert_eq!(fs::read_to_string(source).unwrap(), *text);
        }
        app.write_recovery().unwrap();
    }
}

#[test]
fn legacy_import_preserves_old_files_after_save_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    let mut app = workspace(dir.path());
    app.restore_session();
    let saved = dir.path().join("saved.txt");
    edit(&mut app, "saved copy");
    assert!(app.request_save_to(app.active_id.unwrap(), saved.clone()));
    app.close_tab(app.files[2].id);
    app.write_recovery().unwrap();
    drop(app);

    let mut next = workspace(dir.path());
    next.restore_session();
    assert_eq!(next.files.len(), 2);
    assert_eq!(fs::read_to_string(saved).unwrap(), "saved copy");
    for (_, path, text) in original {
        assert_eq!(fs::read_to_string(archived_original(&path)).unwrap(), text);
    }
}

#[test]
fn legacy_draft_without_matching_index_or_readable_text_still_warns() {
    for damage in ["missing index", "wrong name", "empty", "invalid text"] {
        let dir = tempfile::tempdir().unwrap();
        let original = legacy_drafts(dir.path());
        let mut app = workspace(dir.path());
        let index = app.scratch_root().unwrap().join(".litetext-drafts.json");
        let path = &original[1].1;
        match damage {
            "missing index" => fs::remove_file(index).unwrap(),
            "wrong name" => {
                let mut meta: serde_json::Value =
                    serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
                meta["未命名 4.txt"]["name"] = "other".into();
                fs::write(index, serde_json::to_vec(&meta).unwrap()).unwrap();
            }
            "empty" => fs::write(path, "").unwrap(),
            _ => fs::write(path, [0xfe, 0x80]).unwrap(),
        }
        let bytes = fs::read(path).unwrap();
        app.restore_session();
        let message = app.io_error.as_deref().unwrap();
        assert!(message.contains("未命名 4: 缺少镜像校验信息"));
        assert!(message.contains("unresolved-"));
        assert!(!message.contains(tr(app.lang).recovery_failed));
        assert!(app.active().unwrap().scratch_path.is_none());
        app.write_recovery().unwrap();
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn background_legacy_import_preserves_titles_and_commits_once() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    let mut app = workspace(dir.path());
    app.restore_session();
    let ctx = egui::Context::default();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while app.files.iter().any(|f| f.scratch_path.is_none()) {
        assert!(std::time::Instant::now() < until);
        app.scratch_flush(Some(&ctx), false);
        assert_eq!(app.io_error, None);
        std::thread::yield_now();
    }
    app.start_background_recovery();
    while app.recovery_indicator(app.active().unwrap()) == RecoveryIndicator::Pending {
        assert!(std::time::Instant::now() < until);
        app.poll_background_io(&ctx);
        std::thread::yield_now();
    }
    drop(app);
    let mut next = workspace(dir.path());
    next.restore_session();
    assert_eq!(next.io_error, None);
    assert_eq!(next.files.len(), original.len());
    for (f, (name, path, text)) in next.files.iter().zip(original) {
        assert_eq!(f.name, name);
        assert_eq!(f.draft_text.as_deref(), Some(text.as_str()));
        assert_eq!(fs::read_to_string(archived_original(&path)).unwrap(), text);
    }
}

#[test]
fn old_real_file_edit_cannot_use_legacy_draft_import_to_bypass_review() {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("linked.txt");
    fs::write(&doc, "on disk").unwrap();
    let original = legacy_drafts(dir.path());
    let mut app = workspace(dir.path());
    let session = app.recovery_path().unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&session).unwrap()).unwrap();
    json["files"][1]["path"] = serde_json::json!(doc);
    fs::write(session, serde_json::to_vec(&json).unwrap()).unwrap();
    app.restore_session();
    assert!(app.io_error.as_deref().unwrap().contains("未命名 4"));
    let file = app.active().unwrap();
    assert!(file.disk.unverified && file.disk.pending.is_some());
    assert_eq!(file.draft_text.as_ref(), Some(&original[1].2));
    assert!(file.scratch_path.is_none());
    assert!(!app.save_file(file.id));
    assert!(app.pending_save.is_some());
    assert_eq!(fs::read_to_string(&doc).unwrap(), "on disk");
}

#[test]
fn mismatched_draft_fingerprints_are_not_treated_as_legacy() {
    for lang in [Lang::ZhCn, Lang::En] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.new_document();
        edit(&mut app, "body");
        app.write_recovery().unwrap();
        let path = app.active().unwrap().scratch_path.clone().unwrap();
        drop(app);
        recovery::atomic_write(&path, b"replacement").unwrap();
        let mut next = workspace(dir.path());
        next.lang = lang;
        next.restore_session();
        let message = next.io_error.as_deref().unwrap();
        assert!(message.starts_with(tr(lang).recovery_review));
        assert!(message.contains(if lang == Lang::En {
            "Mirror differs"
        } else {
            "镜像与恢复记录不符"
        }));
        assert!(message.contains("unresolved-"));
        assert_eq!(
            next.active().unwrap().draft_text.as_deref(),
            Some("replacement")
        );
        assert!(next.active().unwrap().scratch_path.is_none());
        next.close_tab(next.active_id.unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
    }
}

fn finish_save(app: &mut LiteTextApp) {
    assert!(app.large_save.is_some());
    let ctx = egui::Context::default();
    let until = std::time::Instant::now() + Duration::from_secs(15);
    while app.large_save.is_some() {
        assert!(std::time::Instant::now() < until);
        app.poll_large_save(&ctx);
        if app.large_save.is_some() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn damaged_edit_mirror_is_never_written_to_the_original() {
    for body in ["", "foreign text"] {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("real.txt");
        fs::write(&original, "important").unwrap();
        let mut app = workspace(dir.path());
        app.open_paths(vec![original.clone()]);
        edit(&mut app, "unsaved text");
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        drop(app);
        fs::write(&mirror, body).unwrap();
        let mut restored = workspace(dir.path());
        restored.start_restore(restored.recovery_path().unwrap(), restored.scratch_root());
        restored.finish_restore();
        assert!(restored.io_error.is_some());
        assert!(restored.active().unwrap().path.as_os_str().is_empty());
        let id = restored.active_id.unwrap();
        restored.auto_save_seconds = 1;
        let ctx = egui::Context::default();
        restored.auto_save_tick(&ctx);
        assert!(restored.auto_save_state.is_empty());
        restored.save_as_target_override = Some(Some(original.clone()));
        assert!(!restored.save_file(id));
        assert!(restored.pending_save.is_some());
        restored.close_tab(id);
        assert_eq!(fs::read(original).unwrap(), b"important");
        assert_eq!(fs::read_to_string(mirror).unwrap(), body);
    }
}

#[test]
fn formal_saves_and_reused_names_in_draft_folder_are_never_reclaimed() {
    for operation in 0..4 {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.new_document();
        let id = app.active_id.unwrap();
        if operation == 2 {
            app.rename_draft_to(id, "project-notes").unwrap();
        }
        edit(&mut app, "saved document");
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        let target = if operation == 1 {
            mirror.with_file_name("Untitled 77.txt")
        } else {
            mirror.clone()
        };
        if operation < 2 {
            if !app.request_save_to(id, target.clone()) {
                let pending = app.pending_save.take().unwrap();
                assert!(app.commit_save(id, &target, Some(&pending.expected)));
            }
        } else if operation == 3 {
            recovery::atomic_write(&target, b"unrelated").unwrap();
            edit(&mut app, "later");
            app.write_recovery().unwrap();
        }
        app.apply_tab_action(TabAction::Close(id));
        if operation == 2 {
            fs::write(&target, "unrelated").unwrap();
        }
        let bytes = fs::read(&target).unwrap();
        drop(app);
        let mut next = workspace(dir.path());
        next.restore_session();
        assert!(next.files.is_empty());
        assert_eq!(fs::read(&target).unwrap(), bytes);
    }
}

#[test]
fn turning_restore_off_preserves_the_last_published_mirror_across_save_as() {
    for linked in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        if linked {
            let doc = dir.path().join("doc.txt");
            fs::write(&doc, "disk").unwrap();
            app.open_paths(vec![doc]);
        } else {
            app.new_document();
        }
        edit(&mut app, "before");
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        let snapshot = app.recovery_path().unwrap();
        let previous = fs::read(&snapshot).unwrap();
        app.restore_session_on_startup = false;
        edit(&mut app, "later");
        app.write_recovery().unwrap();
        assert!(app.request_save_to(app.active_id.unwrap(), dir.path().join("saved.txt")));
        assert_eq!(fs::read(&mirror).unwrap(), b"before");
        assert_eq!(fs::read(snapshot).unwrap(), previous);
        drop(app);
        let mut next = workspace(dir.path());
        next.restore_session();
        assert!(next.io_error.is_none());
        assert_eq!(next.active().unwrap().draft_text.as_deref(), Some("before"));
    }
}

#[test]
fn one_close_decision_continues_after_background_save() {
    for window in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.restore_session_on_startup = false;
        app.new_document();
        let keep = app.active_id.unwrap();
        let first = dir.path().join("one.txt");
        let second = dir.path().join("two.txt");
        for p in [&first, &second] {
            fs::write(p, "base").unwrap();
        }
        app.open_paths(vec![first.clone()]);
        edit(&mut app, &"s".repeat(4 * 1024 * 1024));
        app.open_paths(vec![second.clone()]);
        edit(&mut app, "second edit");
        let ctx = egui::Context::default();
        if window {
            let _ = ctx.run(Default::default(), |ctx| app.request_window_close(ctx));
            app.resolve_window_close(&ctx, 1);
        } else {
            app.request_tab_action(TabAction::CloseOthers(keep));
            let ids = app.closing_ids(app.pending_close.as_ref().unwrap());
            assert!(!app.save_before_close(&ids));
        }
        finish_save(&mut app);
        assert_eq!(fs::metadata(first).unwrap().len(), 4 * 1024 * 1024);
        assert_eq!(fs::read(second).unwrap(), b"second edit");
        assert!(!app.pending_window_close && app.pending_close.is_none());
        assert!(if window {
            app.window_close_ready
        } else {
            app.files.len() == 1
        });
    }
}

#[test]
fn manual_save_of_large_editor_preserves_new_input_and_queues_other_tabs() {
    for repeat in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        let first = dir.path().join("one.txt");
        let second = dir.path().join("two.txt");
        fs::write(&first, "0123456789abcde\n".repeat(256 * 1024)).unwrap();
        fs::write(&second, "before").unwrap();
        app.open_paths(vec![first.clone()]);
        let ctx = egui::Context::default();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().activate_large(&ctx);
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..1, "X".into());
        assert!(!app.save_file(id));
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..1, "Y".into());
        if repeat {
            assert!(!app.save_file(id));
            assert!(!app.save_file(id));
        }
        app.open_paths(vec![second.clone()]);
        edit(&mut app, "queued");
        assert!(!app.save_file(app.active_id.unwrap()));
        finish_save(&mut app);
        assert_eq!(
            fs::read(first).unwrap()[0],
            if repeat { b'Y' } else { b'X' }
        );
        assert!(app.files[0].draft_text.as_ref().unwrap().starts_with('Y'));
        assert_eq!(app.files[0].has_unsaved_changes(), !repeat);
        assert_eq!(fs::read(second).unwrap(), b"queued");
        assert!(app.io_error.is_none());
    }
}

#[test]
#[ignore = "manual synthetic 32 MiB save timing; no wall-clock threshold"]
fn benchmark_staged_log_save() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("synthetic.log");
    let line = format!("{}\n", "x".repeat(127));
    fs::write(&target, line.repeat(32 * 1024 * 1024 / line.len())).unwrap();
    let mut app = workspace(dir.path());
    app.open_paths(vec![target.clone()]);
    let id = app.active_id.unwrap();
    let ctx = egui::Context::default();
    app.active_mut().unwrap().activate_large(&ctx);
    for replacement in ["A", "B", "C"] {
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..1, replacement.into());
        let start = std::time::Instant::now();
        assert!(!app.save_file(id));
        let submit = start.elapsed();
        let mut peak = Duration::ZERO;
        while app.large_save.is_some() {
            let now = std::time::Instant::now();
            app.poll_large_save(&ctx);
            peak = peak.max(now.elapsed());
            if app.large_save.is_some() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        eprintln!(
            "32 MiB save: submit={submit:?}, longest poll={peak:?}, elapsed={:?}",
            start.elapsed()
        );
        assert!(!app.active().unwrap().has_unsaved_changes());
        assert_eq!(fs::read(&target).unwrap()[0], replacement.as_bytes()[0]);
    }
}

#[test]
fn staged_save_rejects_new_edits_and_preserves_the_previous_version() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("large.txt");
    fs::write(&target, "base").unwrap();
    let mut app = workspace(dir.path());
    app.open_paths(vec![target.clone()]);
    let id = app.active_id.unwrap();
    edit(&mut app, &"a".repeat(4 * 1024 * 1024));
    let generation = app.active().unwrap().saved_generation;
    assert!(!app.save_file(id));
    assert!(app.backup_for_update().is_err());
    edit(&mut app, "new edit");
    finish_save(&mut app);
    assert_eq!(fs::read(&target).unwrap(), b"base");
    assert_eq!(app.active().unwrap().saved_generation, generation);
    assert!(app.active().unwrap().has_unsaved_changes());
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("new edit")
    );
    assert!(app.io_error.is_some());
}

#[test]
fn large_idle_save_never_approves_overwrite_and_confirmation_is_version_specific() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("large.txt");
    fs::write(&target, "base").unwrap();
    let mut app = workspace(dir.path());
    app.open_paths(vec![target.clone()]);
    let id = app.active_id.unwrap();
    let text = "a".repeat(4 * 1024 * 1024);
    edit(&mut app, &text);
    fs::write(&target, "external").unwrap();
    app.auto_save_seconds = 1;
    let ctx = egui::Context::default();
    app.auto_save_tick(&ctx);
    for (_, since) in app.auto_save_state.values_mut() {
        *since -= Duration::from_secs(2);
    }
    app.auto_save_tick(&ctx);
    finish_save(&mut app);
    assert!(app.pending_save.is_none());
    assert_eq!(
        app.active().unwrap().disk.pending,
        Some(linkage::External::Changed)
    );
    assert!(!app.save_file(id));
    finish_save(&mut app);
    let pending = app.pending_save.take().unwrap();
    assert_eq!(pending.expected, b"external");
    fs::write(&target, "replaced").unwrap();
    assert!(!app.commit_save(id, &target, Some(&pending.expected)));
    finish_save(&mut app);
    assert!(app.save_failure.is_some());
    assert_eq!(fs::read(&target).unwrap(), b"replaced");
    app.resolve_save_failure(1);
    finish_save(&mut app);
    let pending = app.pending_save.take().unwrap();
    assert_eq!(pending.expected, b"replaced");
    assert!(!app.commit_save(id, &target, Some(&pending.expected)));
    finish_save(&mut app);
    assert_eq!(fs::read(&target).unwrap(), text.as_bytes());
    assert!(!app.active().unwrap().has_unsaved_changes());
    assert!(app.active().unwrap().disk.pending.is_none());
}

#[test]
fn save_all_waits_for_staged_file_then_saves_the_next_document() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    let ctx = egui::Context::default();
    let large = dir.path().join("one.log");
    let small = dir.path().join("two.log");
    for path in [&large, &small] {
        fs::write(path, "old").unwrap();
    }
    app.open_paths(vec![large.clone()]);
    let text = "a".repeat(4 * 1024 * 1024);
    edit(&mut app, &text);
    app.open_paths(vec![small.clone()]);
    edit(&mut app, "next");
    app.request_save_all();
    let pal = app.workspace_theme.palette(None);
    let _ = ctx.run(Default::default(), |ctx| app.save_all_tick(ctx, &pal));
    assert!(app.save_all.running());
    assert_eq!(fs::read(&small).unwrap(), b"old");
    finish_save(&mut app);
    let _ = ctx.run(Default::default(), |ctx| app.save_all_tick(ctx, &pal));
    assert!(!app.save_all.running());
    assert_eq!(fs::read(large).unwrap(), text.as_bytes());
    assert_eq!(fs::read(small).unwrap(), b"next");
}

#[test]
fn large_save_as_never_replaces_a_new_arrival_and_window_close_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    let target = dir.path().join("new.log");
    app.new_document();
    edit(&mut app, &"a".repeat(4 * 1024 * 1024));
    let id = app.active_id.unwrap();
    assert!(!app.request_save_to(id, target.clone()));
    let ctx = egui::Context::default();
    let out = ctx.run(Default::default(), |ctx| app.request_window_close(ctx));
    assert!(
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
    fs::write(&target, "came later").unwrap();
    finish_save(&mut app);
    assert_eq!(fs::read(target).unwrap(), b"came later");
    assert!(app.active().unwrap().is_untitled());
    assert!(app.pending_save.is_some() || app.save_failure.is_some());
}

#[test]
fn restored_edits_require_explicit_consent_after_external_changes_or_unknown_baseline() {
    for legacy in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let doc = dir.path().join("notes.txt");
        fs::write(&doc, "initial").unwrap();
        let mut app = workspace(dir.path());
        app.open_paths(vec![doc.clone()]);
        edit(&mut app, "in editor");
        app.write_recovery().unwrap();
        let session = app.recovery_path().unwrap();
        drop(app);
        if legacy {
            let mut json: serde_json::Value =
                serde_json::from_slice(&fs::read(&session).unwrap()).unwrap();
            assert!(
                json["files"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("baseline_hash")
                    .is_some()
            );
            fs::write(session, serde_json::to_vec(&json).unwrap()).unwrap();
        } else {
            fs::write(&doc, "outside").unwrap();
        }
        let disk = fs::read(&doc).unwrap();
        for round in 0..2 {
            let mut next = workspace(dir.path());
            next.start_restore(next.recovery_path().unwrap(), next.scratch_root());
            next.finish_restore();
            assert_eq!(
                next.active().unwrap().draft_text.as_deref(),
                Some("in editor")
            );
            assert_eq!(
                next.active().unwrap().disk.pending,
                Some(linkage::External::Changed)
            );
            let id = next.active_id.unwrap();
            next.auto_save_seconds = 1;
            let ctx = egui::Context::default();
            next.auto_save_tick(&ctx);
            for (_, since) in next.auto_save_state.values_mut() {
                *since -= Duration::from_secs(2);
            }
            next.auto_save_tick(&ctx);
            assert!(next.pending_save.is_none());
            assert!(!next.commit_save(id, &doc, None));
            next.resolve_save_failure(3);
            assert!(!next.save_file(id));
            let pending = next.pending_save.take().unwrap();
            assert_eq!(pending.expected, disk);
            assert_eq!(fs::read(&doc).unwrap(), disk);
            if round == 0 {
                next.write_recovery().unwrap();
            } else {
                assert!(next.commit_save(id, &doc, Some(&pending.expected)));
                assert_eq!(fs::read(&doc).unwrap(), b"in editor");
                assert!(!next.active().unwrap().disk.unverified);
            }
        }
    }
}

#[test]
fn unchanged_disk_and_current_mirror_allow_normal_save() {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("notes.txt");
    fs::write(&doc, "initial").unwrap();
    let mut app = workspace(dir.path());
    app.open_paths(vec![doc.clone()]);
    edit(&mut app, "in editor");
    app.scratch_flush(None, true);
    let mut capture = recovery::Capture::new(&app.files, app.active_id);
    while !capture.step(&app.files, 1024) {}
    recovery::write_session(&app.recovery_path().unwrap(), &capture.finish()).unwrap();
    drop(app);
    let mut next = workspace(dir.path());
    next.restore_session();
    assert!(next.active().unwrap().disk.pending.is_none());
    assert!(next.save_file(next.active_id.unwrap()));
    assert_eq!(fs::read(doc).unwrap(), b"in editor");
}

#[test]
fn lost_mirror_is_repaired_before_exit_or_reported_at_restore() {
    for repair in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.new_document();
        edit(&mut app, "draft body");
        app.write_recovery().unwrap();
        fs::remove_file(app.active().unwrap().scratch_path.as_ref().unwrap()).unwrap();
        if repair {
            app.write_recovery().unwrap();
        }
        drop(app);
        let mut next = workspace(dir.path());
        next.restore_session();
        if repair {
            assert_eq!(
                next.active().unwrap().draft_text.as_deref(),
                Some("draft body")
            );
            assert!(next.io_error.is_none());
        } else {
            assert!(next.io_error.is_some());
            assert!(next.files.is_empty());
            next.write_recovery().unwrap();
            assert!(
                fs::read_dir(dir.path().join("recovery"))
                    .unwrap()
                    .flatten()
                    .any(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .starts_with("unresolved-")
                            && recovery::load(&entry.path()).unwrap().unwrap().has_files()
                    })
            );
        }
    }
}

#[test]
fn replaced_mirror_survives_edit_discard_and_save_as() {
    for operation in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.new_document();
        edit(&mut app, "old value");
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        recovery::atomic_write(&mirror, b"new value").unwrap();
        let id = app.active_id.unwrap();
        match operation {
            0 => {
                edit(&mut app, "work");
                app.write_recovery().unwrap();
                assert_ne!(app.active().unwrap().scratch_path.as_ref(), Some(&mirror));
            }
            1 => app.close_tab(id),
            _ => assert!(app.request_save_to(id, dir.path().join("saved.txt"))),
        }
        assert_eq!(fs::read(mirror).unwrap(), b"new value");
    }
}

#[test]
fn disabling_recovery_does_not_hide_unprotected_detached_copies() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.new_document();
    edit(&mut app, "detached");
    app.active_mut().unwrap().source_path = Some(dir.path().join("original.txt"));
    app.restore_session_on_startup = false;
    assert!(app.needs_window_confirmation(false));
    assert!(app.write_recovery().is_err());
}

#[test]
fn disabled_restore_never_publishes_even_an_in_flight_capture() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.new_document();
    edit(&mut app, "first");
    app.write_recovery().unwrap();
    let path = app.recovery_path().unwrap();
    let initial = fs::read(&path).unwrap();
    app.new_document();
    edit(&mut app, "second");
    let ctx = egui::Context::default();
    app.start_background_recovery();
    app.poll_background_io(&ctx);
    app.restore_session_on_startup = false;
    app.poll_background_io(&ctx);
    assert!(app.background_io.recovery.is_none());
    app.start_background_recovery();
    app.write_recovery().unwrap();
    assert_eq!(fs::read(path).unwrap(), initial);
}

#[test]
fn unavailable_pin_keeps_its_place_among_draft_pins_and_reserves_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    let root = app.scratch_root().unwrap();
    fs::create_dir_all(&root).unwrap();
    let path = root.join("notes.txt");
    fs::write(&path, "original").unwrap();
    app.new_document();
    edit(&mut app, "first");
    app.toggle_pin(app.active_id.unwrap());
    app.open_paths(vec![path.clone()]);
    let pin = app.active_id.unwrap();
    app.toggle_pin(pin);
    app.new_document();
    edit(&mut app, "third");
    app.toggle_pin(app.active_id.unwrap());
    let ids = app.files.iter().map(|f| f.id).collect::<Vec<_>>();
    app.write_recovery().unwrap();
    drop(app);
    fs::remove_file(&path).unwrap();
    let mut next = workspace(dir.path());
    next.restore_session();
    assert_eq!(next.files.iter().map(|f| f.id).collect::<Vec<_>>(), ids);
    assert_eq!(next.files[1].id, pin);
    assert!(next.files[1].disk.unavailable.is_some());
    assert!(crate::advanced_search::export(&next, &path, "export").is_err());
    next.new_document();
    next.rename_draft_to(next.active_id.unwrap(), "notes.txt")
        .unwrap();
    edit(&mut next, "draft with same title");
    next.write_recovery().unwrap();
    assert!(!path.exists());
    assert_ne!(next.active().unwrap().scratch_path.as_ref(), Some(&path));
}

#[test]
fn disabled_restore_repairs_same_size_changed_draft_before_exit() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.restore_session_on_startup = false;
    app.new_document();
    app.rename_draft_to(app.active_id.unwrap(), "sample.tmp")
        .unwrap();
    edit(&mut app, "retain");
    app.write_recovery().unwrap();
    let old = app.active().unwrap().scratch_path.clone().unwrap();
    let time = fs::metadata(&old).unwrap().modified().unwrap();
    fs::write(&old, "change").unwrap();
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(time)
        .unwrap();
    app.write_recovery().unwrap();
    assert_ne!(app.active().unwrap().scratch_path.as_ref(), Some(&old));
    assert!(!app.needs_window_confirmation(false));
    drop(app);
    let mut next = workspace(dir.path());
    next.restore_session();
    assert_eq!(next.files.len(), 1);
    assert_eq!(next.active().unwrap().draft_text.as_deref(), Some("retain"));
    assert_eq!(fs::read(old).unwrap(), b"change");
}

#[test]
fn disabled_restore_recovers_special_titles_with_exact_text_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.restore_session_on_startup = false;
    let long = "📝".repeat(80);
    let titles = [
        ".env",
        ".gitignore",
        "sample.tmp",
        "session.json",
        "SESSION.JSON",
        "preferences.compat.json",
        "windows.lock",
        "before-reload-123.json",
        "unresolved-1.json",
        ".litetext-drafts.json",
        "name.litetext-lock",
        &long,
    ];
    let root = app.scratch_root().unwrap();
    fs::create_dir_all(&root).unwrap();
    let unrelated = root.join("session.json");
    fs::write(&unrelated, "unrelated").unwrap();
    for (i, title) in titles.iter().enumerate() {
        app.new_document();
        app.rename_draft_to(app.active_id.unwrap(), title).unwrap();
        if i == 0 {
            let file = app.active_mut().unwrap();
            file.pinned = true;
            file.language_override = Some("Markdown".into());
        }
        edit(&mut app, &format!("\u{feff}草稿 {i}\0\r\n"));
    }
    app.write_recovery().unwrap();
    assert!(!app.recovery_path().unwrap().exists());
    assert!(!app.needs_window_confirmation(false));
    for f in &app.files {
        assert_eq!(app.recovery_indicator(f), RecoveryIndicator::BackedUp);
        assert_ne!(f.scratch_path.as_ref().unwrap(), &root.join(&f.name));
    }
    drop(app);
    for _ in 0..2 {
        let mut next = workspace(dir.path());
        next.restore_session();
        assert_eq!(next.io_error, None);
        assert_eq!(next.files.len(), titles.len());
        for (i, title) in titles.iter().enumerate() {
            let f = next.files.iter().find(|f| &f.name == title).unwrap();
            assert_eq!(
                f.draft_text.as_ref().unwrap(),
                &format!("\u{feff}草稿 {i}\0\r\n")
            );
            assert_eq!(f.pinned, i == 0);
            if i == 0 {
                assert_eq!(f.language_override.as_deref(), Some("Markdown"));
            }
        }
        next.write_recovery().unwrap();
        assert_eq!(fs::read_to_string(&unrelated).unwrap(), "unrelated");
    }
}

#[test]
fn draft_feff_round_trips_session_interrupted_rewrite_and_update_handoff() {
    for text in [
        "\u{feff}",
        "\u{feff}abc",
        "\u{feff}\u{feff}中文",
        "a\u{feff}b",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.new_document();
        app.active_mut().unwrap().encoding = recovery::Encoding::Utf16Le;
        edit(&mut app, text);
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(fs::read(&mirror).unwrap(), text.as_bytes());
        drop(app);
        let mut reopened = workspace(dir.path());
        reopened.restore_session();
        assert_eq!(reopened.files.len(), 1);
        assert_eq!(reopened.active().unwrap().draft_text.as_deref(), Some(text));
        assert_eq!(
            reopened.active().unwrap().encoding,
            recovery::Encoding::Utf16Le
        );
        let updated = format!("{text}✓");
        edit(&mut reopened, &updated);
        reopened.scratch_flush(None, true);
        drop(reopened);
        let mut interrupted = workspace(dir.path());
        interrupted.restore_session();
        assert_eq!(interrupted.io_error, None);
        assert_eq!(
            interrupted.active().unwrap().draft_text.as_ref(),
            Some(&updated)
        );
        interrupted.restore_session_on_startup = false;
        interrupted.backup_for_update().unwrap();
        let handoff = interrupted.update_snapshot_path().unwrap();
        assert!(handoff.is_file());
        drop(interrupted);
        let mut next = workspace(dir.path());
        next.restore_session_on_startup = false;
        next.restore_session();
        assert!(handoff.exists());
        next.acknowledge_startup();
        assert!(!handoff.exists());
        assert_eq!(next.io_error, None);
        assert_eq!(next.active().unwrap().draft_text.as_ref(), Some(&updated));
        assert_eq!(next.active().unwrap().scratch_path.as_ref(), Some(&mirror));
    }
}

#[test]
fn draft_feff_legacy_import_preserves_original_and_utf8_file_bom_stays_a_signature() {
    let dir = tempfile::tempdir().unwrap();
    let original = legacy_drafts(dir.path());
    let body = "\u{feff}legacy";
    fs::write(&original[0].1, body).unwrap();
    let mut app = workspace(dir.path());
    app.restore_session();
    assert_eq!(app.files[0].draft_text.as_deref(), Some(body));
    app.write_recovery().unwrap();
    assert_eq!(
        fs::read(archived_original(&original[0].1)).unwrap(),
        body.as_bytes()
    );
    let real = dir.path().join("file.txt");
    fs::write(&real, body).unwrap();
    app.open_paths(vec![real.clone()]);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("legacy"));
    assert_eq!(app.active().unwrap().encoding, recovery::Encoding::Utf8Bom);
    edit(&mut app, "\u{feff}edit");
    app.write_recovery().unwrap();
    drop(app);
    let mut next = workspace(dir.path());
    next.restore_session();
    assert_eq!(next.files.len(), 4);
    assert_eq!(next.files[0].draft_text.as_deref(), Some(body));
    assert_eq!(
        next.active().unwrap().draft_text.as_deref(),
        Some("\u{feff}edit")
    );
    assert_eq!(next.active().unwrap().encoding, recovery::Encoding::Utf8Bom);
    assert_eq!(fs::read(real).unwrap(), body.as_bytes());
}

#[test]
fn disabled_restore_requires_close_decision_when_draft_write_fails() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.restore_session_on_startup = false;
    fs::write(app.scratch_root().unwrap(), "occupied").unwrap();
    app.new_document();
    edit(&mut app, "unsaved");
    let ctx = egui::Context::default();
    let out = ctx.run(Default::default(), |ctx| app.request_window_close(ctx));
    assert!(
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
    assert!(app.pending_window_close);
    app.resolve_window_close(&ctx, 3);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("unsaved"));
    assert!(!app.recovery_path().unwrap().exists());
    let copy = dir.path().join("rescued.txt");
    app.save_as_target_override = Some(Some(copy.clone()));
    app.resolve_window_close(&ctx, 1);
    assert_eq!(fs::read(copy).unwrap(), b"unsaved");
}

#[test]
fn update_handoff_is_one_shot_and_independent_of_disabled_restore() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    let original = dir.path().join("file.txt");
    fs::write(&original, "original").unwrap();
    app.open_paths(vec![original.clone()]);
    app.write_recovery().unwrap();
    let path = app.recovery_path().unwrap();
    let previous = fs::read(&path).unwrap();
    app.restore_session_on_startup = false;
    edit(&mut app, "changes");
    app.new_document();
    edit(&mut app, "untitled");
    app.backup_for_update().unwrap();
    let handoff = app.update_snapshot_path().unwrap();
    assert!(handoff.is_file());
    // An update handoff includes text even if a mirror disappears during restart.
    fs::remove_file(app.active().unwrap().scratch_path.as_ref().unwrap()).unwrap();
    drop(app);
    let mut ordinary = workspace(&dir.path().join("different-window"));
    ordinary.restore_session_on_startup = false;
    ordinary.restore_session();
    assert_eq!(ordinary.active().unwrap().draft_text.as_deref(), Some(""));
    assert!(handoff.is_file());
    let mut next = workspace(dir.path());
    next.restore_session_on_startup = false;
    next.restore_session();
    assert_eq!(next.files.len(), 2);
    assert_eq!(next.files[0].draft_text.as_deref(), Some("changes"));
    assert_eq!(
        next.active().unwrap().draft_text.as_deref(),
        Some("untitled")
    );
    assert!(handoff.is_file());
    let ack = dir.path().join("startup-ack");
    fs::write(&ack, "occupied").unwrap();
    assert!(next.publish_startup_ack(&ack).is_err());
    assert_eq!(fs::read(&ack).unwrap(), b"occupied");
    drop(next);
    // Simulate interruption after restore, followed by a retry or rollback.
    let mut next = workspace(dir.path());
    next.restore_session_on_startup = false;
    next.restore_session();
    assert_eq!(next.files[0].draft_text.as_deref(), Some("changes"));
    fs::remove_file(&ack).unwrap();
    next.publish_startup_ack(&ack).unwrap();
    assert_eq!(fs::read_to_string(&ack).unwrap(), updater::VERSION);
    next.confirm_update_receipt("Update failed: startup acknowledgement timed out");
    assert!(handoff.exists());
    next.confirm_update_receipt(&format!("更新完成 / Updated to {}", updater::VERSION));
    assert!(!handoff.exists());
    assert_eq!(fs::read(path).unwrap(), previous);
    assert_eq!(fs::read(original).unwrap(), b"original");
}

#[test]
fn failed_update_snapshot_keeps_the_current_window_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.restore_session_on_startup = false;
    app.new_document();
    edit(&mut app, "unpublished");
    fs::write(dir.path().join("recovery"), "occupied").unwrap();
    assert!(app.backup_for_update().is_err());
    app.update_restarting = true;
    let ctx = egui::Context::default();
    let out = ctx.run(Default::default(), |ctx| app.request_window_close(ctx));
    assert!(
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("unpublished")
    );
    assert!(app.io_error.is_some());
}

#[test]
fn batch_close_displays_review_count_and_actions_in_a_small_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.new_document();
    let keep = app.active_id.unwrap();
    for _ in 0..36 {
        app.new_document();
        edit(&mut app, "dirty");
    }
    app.request_tab_action(TabAction::CloseOthers(keep));
    for lang in [Lang::ZhCn, Lang::En] {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        app.lang = lang;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 420.0));
        let mut labels = Vec::new();
        for _ in 0..4 {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let out = ctx.run(input, |ctx| app.file_dialogs(ctx));
            labels.clear();
            for shape in out.shapes {
                if let egui::Shape::Text(text) = shape.shape
                    && screen.contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size()))
                {
                    labels.push(text.galley.text().to_owned());
                }
            }
        }
        let t = tr(lang);
        for label in [
            t.save_and_close,
            t.discard,
            t.cancel,
            if lang == Lang::ZhCn {
                "未保存的文档（36）"
            } else {
                "Unsaved documents (36)"
            },
        ] {
            assert!(
                labels.iter().any(|l| l == label),
                "{label} must be visible: {labels:?}"
            );
        }
        assert!(labels.contains(&app.files[1].name));
        assert!(!labels.contains(&app.files[0].name));
    }
}

#[test]
fn save_and_export_protect_another_draft_and_recheck_at_commit() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.new_document();
    edit(&mut app, "one");
    app.write_recovery().unwrap();
    let mirror = app.active().unwrap().scratch_path.clone().unwrap();
    app.new_document();
    edit(&mut app, "two");
    let id = app.active_id.unwrap();
    let alias = dir.path().join("alias.html");
    fs::hard_link(&mirror, &alias).unwrap();
    for target in [mirror.clone(), alias, app.recovery_path().unwrap()] {
        assert!(!app.request_save_to(id, target.clone()));
        assert!(app.pending_save.is_none());
        assert!(!app.commit_save(id, &target, Some(b"one")));
        assert!(
            advanced_search::export(&app, &target, &markdown_export::to_html("# two", "title"))
                .is_err()
        );
        app.resolve_save_failure(3);
    }
    let other = workspace(dir.path());
    assert!(other.output_in_use(&mirror, None));
    #[cfg(unix)]
    {
        let symlink = dir.path().join("to-mirror.html");
        std::os::unix::fs::symlink(&mirror, &symlink).unwrap();
        assert!(other.output_in_use(&symlink, None));
    }
    assert_eq!(fs::read(mirror).unwrap(), b"one");
    let target = dir.path().join("ordinary.txt");
    fs::write(&target, "original").unwrap();
    assert!(!app.request_save_to(id, target.clone()));
    let pending = app.pending_save.take().unwrap();
    app.open_paths(vec![target.clone()]);
    assert!(!app.commit_save(id, &target, Some(&pending.expected)));
    assert_eq!(fs::read(target).unwrap(), b"original");
}
