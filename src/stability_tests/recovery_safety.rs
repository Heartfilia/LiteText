use super::*;

#[test]
fn newer_edits_after_staged_save_survive_restart_and_disk_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.txt");
    let source = format!("{}\r\n尾", "x".repeat(4 * 1024 * 1024));
    fs::write(&path, &source).unwrap();
    let mut app = workspace(dir.path());
    let ctx = egui::Context::default();
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    app.active_mut().unwrap().activate_large(&ctx);
    text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..1, "A".into());
    assert!(!app.save_file(id));
    let end = source.len();
    text_tools::replace_range(app.active_mut().unwrap(), &ctx, end..end, "更新🙂".into());
    finish_save(&mut app);
    let saved = source.replacen('x', "A", 1);
    assert!(fs::read(&path).unwrap() == saved.as_bytes());
    let latest = format!("{saved}更新🙂");
    assert!(app.active().unwrap().draft_text.as_ref() == Some(&latest));
    assert!(app.active().unwrap().has_unsaved_changes());
    app.write_recovery().unwrap();
    drop(app);
    let external = saved.replacen('A', "B", 1);
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, &external).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let mut restored = workspace(dir.path());
    restored.restore_session();
    assert!(restored.active().unwrap().draft_text.as_ref() == Some(&latest));
    assert!(restored.active().unwrap().has_unsaved_changes());
    assert!(!restored.save_file(restored.active_id.unwrap()));
    finish_save(&mut restored);
    assert!(restored.pending_save.is_some());
    assert!(fs::read(&path).unwrap() == external.as_bytes());
}

fn dirty(root: &Path, linked: bool, body: &str) -> LiteTextApp {
    let mut app = workspace(root);
    if linked {
        let path = root.join("disk.txt");
        fs::write(&path, "base").unwrap();
        app.open_paths(vec![path]);
    } else {
        app.new_document();
    }
    edit(&mut app, body);
    app.write_recovery().unwrap();
    app
}

#[test]
fn directory_change_lock_failure_inlines_latest_or_cancels_close() {
    for linked in [true, false] {
        for blocked_session in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = dirty(dir.path(), linked, "old");
            let old = app.active().unwrap().scratch_path.clone().unwrap();
            let new = dir.path().join("new");
            let dest = new.join(old.strip_prefix(app.scratch_root().unwrap()).unwrap());
            let lock = scratch::claim(&dest).unwrap();
            app.scratch_dir = Some(new.clone());
            edit(&mut app, "latest");
            if blocked_session {
                let blocked = dir.path().join("blocked");
                fs::write(&blocked, "occupied").unwrap();
                app.recovery_path_override = Some(blocked.join("session.json"));
            }
            let ctx = egui::Context::default();
            let output = ctx.run(Default::default(), |ctx| app.request_window_close(ctx));
            let cancelled = output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose);
            assert_eq!(cancelled, blocked_session);
            assert!(app.active().unwrap().scratch_path.is_none());
            assert!(app.active().unwrap().mirror_proof.is_none());
            if blocked_session {
                assert_eq!(fs::read(old).unwrap(), b"old");
                assert!(matches!(
                    app.recovery_indicator(app.active().unwrap()),
                    RecoveryIndicator::Pending
                ));
                app.recovery_path_override = workspace(dir.path()).recovery_path_override;
                app.write_recovery().unwrap();
            }
            drop(app);
            drop(lock);
            let mut reopened = workspace(dir.path());
            reopened.scratch_dir = Some(new);
            reopened.restore_session();
            assert_eq!(reopened.files.len(), 1);
            assert_eq!(
                reopened.active().unwrap().draft_text.as_deref(),
                Some("latest")
            );
        }
    }
}

#[test]
fn equal_stamp_mirror_change_keeps_foreign_and_local_bytes() {
    for linked in [true, false] {
        for modify in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = dirty(dir.path(), linked, "aaa");
            let mirror = app.active().unwrap().scratch_path.clone().unwrap();
            let stamp = fs::metadata(&mirror).unwrap().modified().unwrap();
            fs::write(&mirror, b"bbb").unwrap();
            fs::File::options()
                .write(true)
                .open(&mirror)
                .unwrap()
                .set_modified(stamp)
                .unwrap();
            if modify {
                edit(&mut app, "ccc");
            }
            app.backup_for_update().unwrap();
            assert_ne!(app.active().unwrap().scratch_path.as_ref(), Some(&mirror));
            drop(app);
            let mut reopened = workspace(dir.path());
            reopened.restore_session();
            let wanted = if modify { "ccc" } else { "aaa" };
            assert!(
                reopened
                    .files
                    .iter()
                    .any(|f| f.draft_text.as_deref() == Some(wanted))
            );
            assert_eq!(fs::read(mirror).unwrap(), b"bbb");
        }
    }
}

#[test]
fn handoff_cleanup_preserves_failed_restore_and_replaced_snapshot() {
    for damaged in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut sender = dirty(dir.path(), true, "unsaved");
        sender.restore_session_on_startup = false;
        sender.backup_for_update().unwrap();
        let handoff = sender.update_snapshot_path().unwrap();
        drop(sender);
        if damaged {
            fs::write(&handoff, "unreadable").unwrap();
        }
        let mut candidate = workspace(dir.path());
        candidate.restore_session_on_startup = false;
        candidate.restore_session();
        if damaged {
            assert!(candidate.io_error.is_some());
        } else {
            assert_eq!(
                candidate.active().unwrap().draft_text.as_deref(),
                Some("unsaved")
            );
            recovery::atomic_write(&handoff, b"replacement").unwrap();
        }
        candidate.acknowledge_startup();
        assert_eq!(
            fs::read_to_string(handoff).unwrap(),
            if damaged { "unreadable" } else { "replacement" }
        );
    }
}

#[test]
fn unresolved_mirror_survives_periodic_and_final_snapshots() {
    for gate in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let app = dirty(dir.path(), true, "pending");
        let path = app.active().unwrap().scratch_path.clone().unwrap();
        let id = app.active_id.unwrap();
        drop(app);
        let lock = if gate {
            scratch::edit_claim_gate(path.parent().unwrap())
                .unwrap()
                .unwrap()
        } else {
            scratch::claim(&path).unwrap()
        };
        let mut next = workspace(dir.path());
        next.restore_session();
        assert!(next.files.is_empty() && next.io_error.is_some());
        assert!(next.scratch.deferred.contains(&path));
        next.new_document();
        assert_ne!(next.active_id, Some(id));
        edit(&mut next, "newer");
        let mut capture = recovery::Capture::new(&next.files, next.active_id)
            .with_deferred(&next.scratch.deferred);
        while !capture.step(&next.files, 4) {}
        assert_eq!(capture.finish().restore().len(), 2);
        next.write_recovery().unwrap();
        drop(next);
        drop(lock);
        let mut later = workspace(dir.path());
        later.restore_session();
        assert_eq!(later.files.len(), 2);
        for text in ["pending", "newer"] {
            assert!(
                later
                    .files
                    .iter()
                    .any(|f| f.draft_text.as_deref() == Some(text))
            );
        }
        assert_eq!(fs::read(dir.path().join("disk.txt")).unwrap(), b"base");
    }
}

#[test]
fn shift_jis_aliases_never_become_clean_or_overwrite_disk() {
    use recovery::Encoding::ShiftJis;
    for (alias, decoded) in [("¥", "\\"), ("‾", "~"), ("−", "－")] {
        assert!(ShiftJis.encode(alias).is_err());
        assert_eq!(ShiftJis.legacy_metrics(alias).1, 1);
        assert_eq!(ShiftJis.legacy_metrics(decoded).1, 0);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sjis.txt");
        let original = ShiftJis.encode(decoded).unwrap();
        fs::write(&path, &original).unwrap();
        let mut app = workspace(dir.path());
        app.open_paths(vec![path.clone()]);
        let ctx = egui::Context::default();
        app.request_encoding(true, ShiftJis);
        app.begin_encoding();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while app.encoding_task.is_some() {
            assert!(std::time::Instant::now() < until);
            let _ = ctx.run(Default::default(), |ctx| app.encoding_dialog(ctx));
        }
        let file = app.active_mut().unwrap();
        assert_eq!(file.encoding, ShiftJis);
        text_tools::replace_range(file, &ctx, 0..decoded.len(), alias.into());
        assert!(
            file.has_unsaved_changes() && file.hex_preview_error.is_some() && file.bytes.is_empty()
        );
        assert!(!app.save_file(app.active_id.unwrap()));
        app.write_recovery().unwrap();
        drop(app);
        let mut after = workspace(dir.path());
        after.restore_session();
        let restored = after.active().unwrap();
        assert_eq!(restored.draft_text.as_deref(), Some(alias));
        assert!(restored.has_unsaved_changes());
        assert_eq!(fs::read(path).unwrap(), original);
    }
    assert_eq!(
        ShiftJis
            .decode_explicit(&ShiftJis.encode("中").unwrap())
            .unwrap(),
        "中"
    );
}

#[test]
fn staged_shift_jis_save_and_conversion_refuse_irreversible_text() {
    use recovery::Encoding::ShiftJis;
    let dir = tempfile::tempdir().unwrap();
    let mut app = dirty(dir.path(), true, "¥");
    let ctx = egui::Context::default();
    app.request_encoding(false, ShiftJis);
    app.begin_encoding();
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while app.encoding_task.is_some() {
        assert!(std::time::Instant::now() < until);
        let _ = ctx.run(Default::default(), |ctx| app.encoding_dialog(ctx));
    }
    assert!(app.io_error.is_some());
    let file = app.active_mut().unwrap();
    assert_eq!(file.encoding, recovery::Encoding::Utf8);
    assert_eq!(file.draft_text.as_deref(), Some("¥"));
    file.encoding = ShiftJis;
    text_tools::replace_range(
        file,
        &ctx,
        0..2,
        format!("{}¥", "x".repeat(4 * 1024 * 1024)),
    );
    assert_eq!(file.editor_state.large.legacy_invalid, 1);
    assert!(!app.save_file(app.active_id.unwrap()));
    finish_save(&mut app);
    assert!(app.active().unwrap().has_unsaved_changes());
    assert_eq!(fs::read(dir.path().join("disk.txt")).unwrap(), b"base");
}
