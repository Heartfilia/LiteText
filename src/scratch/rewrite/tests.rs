use super::*;

fn workspace(root: &Path) -> LiteTextApp {
    LiteTextApp {
        scratch_dir: Some(root.join("drafts")),
        recovery_path_override: Some(root.join("recovery/session.json")),
        ..Default::default()
    }
}

fn edit(app: &mut LiteTextApp, text: &str) {
    let file = app.active_mut().unwrap();
    file.draft_text = Some(text.to_owned());
    file.sync_draft();
}

fn publish_mirror(app: &mut LiteTextApp, background: bool) {
    app.scratch.last_flush = None;
    let ctx = egui::Context::default();
    let until = Instant::now() + Duration::from_secs(10);
    app.scratch_flush(Some(&ctx), !background);
    while app.scratch.pending.is_some() {
        assert!(Instant::now() < until);
        app.scratch_flush(Some(&ctx), false);
        std::thread::yield_now();
    }
    assert!(app.io_error.is_none(), "{:?}", app.io_error);
}

#[test]
fn multiple_writes_and_repeated_interruptions_resume_only_the_latest_mirror() {
    for linked in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let original = root.join("original.txt");
        let mut app = workspace(root);
        if linked {
            fs::write(&original, "base").unwrap();
            app.open_paths(vec![original.clone()]);
        } else {
            app.new_document();
        }
        edit(&mut app, "first");
        app.write_recovery().unwrap();
        let path = app.active().unwrap().scratch_path.clone().unwrap();
        let snapshot = fs::read(app.recovery_path().unwrap()).unwrap();
        for (n, text) in ["second", "third", "第四版"].into_iter().enumerate() {
            edit(&mut app, text);
            publish_mirror(&mut app, n != 1);
            assert!(receipt(&path).is_file());
            assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
            assert_eq!(fs::read(app.recovery_path().unwrap()).unwrap(), snapshot);
            if n != 0 {
                drop(app);
                app = workspace(root);
                app.restore_session();
                assert_eq!(app.io_error, None);
                assert_eq!(app.files.len(), 1);
                assert_eq!(app.active().unwrap().scratch_path.as_ref(), Some(&path));
                assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(text));
                assert_eq!(app.active().unwrap().is_untitled(), !linked);
            }
        }
        app.write_recovery().unwrap();
        assert!(!receipt(&path).exists());
        drop(app);
        for _ in 0..2 {
            let mut app = workspace(root);
            app.restore_session();
            assert_eq!(app.files.len(), 1);
            assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("第四版"));
            assert_eq!(app.io_error, None);
            app.write_recovery().unwrap();
        }
        if linked {
            assert_eq!(fs::read(original).unwrap(), b"base");
        }
    }
}

#[test]
fn interrupted_rewrite_never_authenticates_a_substituted_file() {
    for replace in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = workspace(dir.path());
        app.new_document();
        edit(&mut app, "old");
        app.write_recovery().unwrap();
        edit(&mut app, "next");
        publish_mirror(&mut app, true);
        let path = app.active().unwrap().scratch_path.clone().unwrap();
        drop(app);
        if replace {
            recovery::atomic_write(&path, b"next").unwrap();
        } else {
            let mtime = fs::metadata(&path).unwrap().modified().unwrap();
            fs::write(&path, b"late").unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }
        let mut app = workspace(dir.path());
        app.restore_session();
        assert!(app.io_error.is_some());
        assert!(app.active().unwrap().scratch_path.is_none());
        app.write_recovery().unwrap();
        assert_eq!(
            fs::read(path).unwrap(),
            if replace { b"next" } else { b"late" }
        );
    }
}

#[test]
fn deferred_retirement_keeps_an_external_edit_with_unchanged_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = workspace(dir.path());
    app.new_document();
    edit(&mut app, "ours");
    app.write_recovery().unwrap();
    let mirror = app.active().unwrap().scratch_path.clone().unwrap();
    let mtime = fs::metadata(&mirror).unwrap().modified().unwrap();
    app.close_tab(app.active_id.unwrap());
    fs::write(&mirror, b"late").unwrap();
    fs::File::options()
        .write(true)
        .open(&mirror)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    app.write_recovery().unwrap();
    assert_eq!(fs::read(&mirror).unwrap(), b"late");
    assert!(claim(&mirror).is_ok());
}

#[test]
fn failed_commit_keeps_the_prior_snapshot_and_lease_until_retry() {
    for operation in ["clear", "close", "undo", "save-as"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut app = workspace(root);
        if operation == "undo" {
            let original = root.join("original.txt");
            fs::write(&original, "base").unwrap();
            app.open_paths(vec![original]);
        } else {
            app.new_document();
        }
        edit(&mut app, "last snapshot");
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        let session = app.recovery_path().unwrap();
        let expected = fs::read(&session).unwrap();
        let blocker = root.join("blocked");
        fs::write(&blocker, "blocked").unwrap();
        app.recovery_path_override = Some(blocker.join("session.json"));
        match operation {
            "clear" => edit(&mut app, ""),
            "close" => app.close_tab(app.active_id.unwrap()),
            "undo" => edit(&mut app, "base"),
            _ => assert!(app.request_save_to(app.active_id.unwrap(), root.join("saved.txt"))),
        }
        assert!(app.write_recovery().is_err());
        assert_eq!(fs::read(&session).unwrap(), expected);
        assert_eq!(fs::read(&mirror).unwrap(), b"last snapshot");
        assert!(claim(&mirror).is_err());
        assert_eq!(
            recovery::load(&session).unwrap().unwrap().restore()[0]
                .draft_text
                .as_deref(),
            Some("last snapshot")
        );
        app.recovery_path_override = Some(session);
        app.write_recovery().unwrap();
        assert!(!mirror.exists());
    }
}
