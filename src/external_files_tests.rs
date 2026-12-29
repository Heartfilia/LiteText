use super::*;

fn app(dir: &std::path::Path) -> LiteTextApp {
    LiteTextApp {
        recovery_path_override: Some(dir.join("session.json")),
        lang: Lang::En,
        ..Default::default()
    }
}

fn notify(app: &mut LiteTextApp, ctx: &egui::Context) -> egui::FullOutput {
    ctx.run(Default::default(), |ctx| {
        app.external_file_notifications(ctx)
    })
}

#[test]
fn dirty_conflicts_can_be_kept_associated_without_silent_manual_or_auto_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "original").unwrap();
    let mut app = app(dir.path());
    app.open_paths(vec![path.clone()]);
    let ctx = egui::Context::default();
    crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "local ".into());
    std::fs::write(&path, "external").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    notify(&mut app, &ctx);
    assert!(app.reload_task.is_none());
    assert!(!app.shortcuts_blocked());
    assert!(!app.status_controls_blocked());
    let old_baseline = app.active().unwrap().saved_bytes.clone();
    linkage::retain(app.active_mut().unwrap());
    notify(&mut app, &ctx);
    assert!(app.reload_task.is_none());
    assert_eq!(app.active().unwrap().path, linkage::resolved(&path));
    assert_eq!(app.active().unwrap().saved_bytes, old_baseline);
    assert!(!app.save_file(app.active_id.unwrap()));
    assert!(app.active().unwrap().disk.notice_dismissed);
    assert_eq!(app.pending_save.as_ref().unwrap().expected, b"external");
    assert!(crate::recovery::save_document(app.active_mut().unwrap(), &path).is_err());
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("local original")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "external");
    assert!(app.active().unwrap().disk.pending.is_some());
}

#[test]
fn clean_kept_and_missing_text_is_recoverable_without_accepting_external_baseline() {
    for missing in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        std::fs::write(&path, "original").unwrap();
        let mut app = app(dir.path());
        app.open_paths(vec![path.clone()]);
        if missing {
            std::fs::remove_file(&path).unwrap();
        } else {
            std::fs::write(&path, "external").unwrap();
        }
        let before = app.active().unwrap().content_revision;
        linkage::check(app.active_mut().unwrap(), true);
        assert!(app.active().unwrap().content_revision > before);
        if !missing {
            linkage::retain(app.active_mut().unwrap());
        }
        assert!(app.active().unwrap().is_modified());
        app.write_recovery().unwrap();
        let restored = crate::recovery::load(&dir.path().join("session.json"))
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(restored[0].draft_text.as_deref(), Some("original"));
        assert_eq!(&restored[0].saved_bytes[..], b"original");
        assert_eq!(restored[0].path, app.active().unwrap().path);
        assert!(restored[0].disk.retained);
        let second = crate::recovery::Session::capture(&restored, Some(restored[0].id)).restore();
        assert_eq!(second[0].draft_text.as_deref(), Some("original"));
        if !missing {
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "external");
        }
    }
}

#[test]
fn binary_conflict_bytes_survive_repeated_session_capture_and_restore() {
    for missing in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.bin");
        let bytes = b"old\0binary\xff";
        std::fs::write(&path, bytes).unwrap();
        let mut app = app(dir.path());
        app.open_paths(vec![path.clone()]);
        assert!(app.active().unwrap().is_binary);
        if missing {
            std::fs::remove_file(&path).unwrap();
        } else {
            std::fs::write(&path, b"new\0binary\xff").unwrap();
        }
        linkage::check(app.active_mut().unwrap(), true);
        linkage::retain(app.active_mut().unwrap());
        app.write_recovery().unwrap();
        let first = crate::recovery::load(&dir.path().join("session.json"))
            .unwrap()
            .unwrap()
            .restore();
        assert!(first[0].is_binary && first[0].disk.retained);
        assert_eq!(&first[0].bytes[..], bytes);
        assert_eq!(first[0].path, app.active().unwrap().path);
        // Exercise both production incremental capture and the synchronous
        // snapshot used on exit. Neither may turn raw data into a path-only tab.
        let mut capture = crate::recovery::Capture::new(&first, Some(first[0].id));
        while !capture.step(&first, 1024) {}
        let second = capture.finish().restore();
        assert_eq!(&second[0].bytes[..], bytes);
        let mut restored_app = LiteTextApp {
            recovery_path_override: Some(dir.path().join("session.json")),
            ..Default::default()
        };
        restored_app.active_id = Some(second[0].id);
        restored_app.files = second;
        restored_app.write_recovery().unwrap();
        let third = crate::recovery::load(&dir.path().join("session.json"))
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(&third[0].bytes[..], bytes);
        assert!(third[0].disk.retained);
    }
}

#[test]
fn missing_and_unreadable_notices_preserve_data_and_never_start_automatic_reload() {
    for missing in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        std::fs::write(&path, "original").unwrap();
        let mut app = app(dir.path());
        app.open_paths(vec![path.clone()]);
        let associated = app.active().unwrap().path.clone();
        std::fs::remove_file(&path).unwrap();
        if !missing {
            // A directory is deterministically unreadable as file bytes even
            // when tests run with a privileged user (unlike chmod(000)).
            std::fs::create_dir(&path).unwrap();
        }
        linkage::check(app.active_mut().unwrap(), true);
        let ctx = egui::Context::default();
        let focus = egui::Id::new("unrelated search input");
        for _ in 0..3 {
            let _ = ctx.run(Default::default(), |ctx| {
                ctx.memory_mut(|memory| memory.request_focus(focus));
                app.external_file_notifications(ctx);
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(focus));
            });
            assert!(app.reload_task.is_none());
        }
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("original")
        );
        assert_eq!(app.active().unwrap().path, associated);
        assert!(if missing {
            app.active().unwrap().disk.pending == Some(linkage::External::Missing)
        } else {
            matches!(
                app.active().unwrap().disk.pending,
                Some(linkage::External::Unreadable(_))
            )
        });
        linkage::retain(app.active_mut().unwrap());
        notify(&mut app, &ctx);
        assert!(app.active().unwrap().disk.notice_dismissed);
    }
}
