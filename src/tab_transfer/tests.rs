use super::*;
use crate::{recovery::Encoding, split::Direction, text_tools};

impl LiteTextApp {
    // Exercise the actual inbox worker without creating native windows.
    pub(crate) fn activation_frame(&mut self, dir: &Path, ctx: &Context) -> egui::FullOutput {
        let inbox = self
            .tab_transfer
            .inbox
            .get_or_insert_with(|| Inbox::start(dir.to_owned(), false).unwrap());
        let mut incoming = inbox.ready.try_recv().ok();
        ctx.run(Default::default(), |ctx| {
            if let Some(offer) = incoming.take() {
                self.receive_offers(ctx, [offer]);
            }
            self.poll_file_activation(ctx);
        })
    }

    pub(crate) fn activation_frame_focused(
        &mut self,
        dir: &Path,
        ctx: &Context,
    ) -> egui::FullOutput {
        let inbox = self
            .tab_transfer
            .inbox
            .get_or_insert_with(|| Inbox::start(dir.to_owned(), false).unwrap());
        let mut incoming = inbox.ready.try_recv().ok();
        ctx.run(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ctx| {
                if let Some(offer) = incoming.take() {
                    self.receive_offers(ctx, [offer]);
                }
                self.poll_file_activation(ctx);
            },
        )
    }

    // Tests that inspect a ready packet synchronize here; the UI never waits.
    fn offer_tab(&mut self, ctx: &Context, id: u64, dir: &Path) -> io::Result<()> {
        let dir = dir.to_owned();
        self.queue_offer(ctx, id, move || Ok(dir))?;
        self.wait_for_sender()
    }

    fn wait_for_sender(&mut self) -> io::Result<()> {
        self.tab_transfer.pending = Some(
            self.tab_transfer
                .sending
                .take()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap()?,
        );
        Ok(())
    }
}

#[test]
fn receiver_without_recovery_refuses_unprotected_file_edits() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("receiver");
    let mut source = app(&temp.path().join("source"));
    let mut target = app(&dir);
    target.restore_session_on_startup = false;
    target.scratch_dir.clone_from(&source.scratch_dir);
    let path = temp.path().join("local.txt");
    fs::write(&path, "base").unwrap();
    source.open_paths(vec![path.clone()]);
    let id = source.active_id.unwrap();
    let ctx = Context::default();
    text_tools::replace_range(source.active_mut().unwrap(), &ctx, 0..4, "pending".into());
    source.write_recovery().unwrap();
    let mirror = source.active().unwrap().scratch_path.clone().unwrap();
    source.offer_tab(&ctx, id, &dir).unwrap();
    target.receive_offers(&Context::default(), claim_offers(&dir));
    source.finish_offer(&ctx);
    assert!(target.files.is_empty() && source.io_error.is_some());
    assert_eq!(source.active_id, Some(id));
    assert_eq!(fs::read(mirror).unwrap(), b"pending");
    assert_eq!(fs::read(&path).unwrap(), b"base");
    assert!(source.save_file(id));
    source.offer_tab(&ctx, id, &dir).unwrap();
    target.receive_offers(&Context::default(), claim_offers(&dir));
    source.finish_offer(&ctx);
    assert!(source.files.is_empty());
    assert_eq!(
        target.active().unwrap().draft_text.as_deref(),
        Some("pending")
    );
}

#[test]
fn unavailable_pin_cannot_send_an_empty_document_to_another_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.txt");
    fs::write(&path, "clean").unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![path.clone()]);
    app.active_mut().unwrap().pinned = true;
    let session = crate::recovery::Session::capture(&app.files, app.active_id);
    fs::remove_file(&path).unwrap();
    let restored = session.restore();
    assert!(packet::Snapshot::capture(&Context::default(), &restored[0]).is_err());
    assert!(!path.exists());
}

#[test]
fn idle_inbox_notices_an_offer_directory_before_its_ready_marker() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let mut watcher = watch::Watch::new(dir).unwrap();
    let offer = tempfile::Builder::new()
        .prefix(OFFER)
        .tempdir_in(dir)
        .unwrap();
    let started = Instant::now();
    watcher.wait(Duration::from_secs(3)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    let mut writing = false;
    assert_eq!(scan_offers(dir, &mut writing).count(), 0);
    assert!(writing);
    let mut source = app(&dir.join("source"));
    source.new_document();
    let ctx = Context::default();
    let inbox = Inbox::start(dir.to_owned(), false).unwrap();
    let snapshot = packet::Snapshot::capture(&ctx, source.active().unwrap()).unwrap();
    snapshot.write(offer.path()).unwrap();
    let lease = fs::File::create_new(offer.path().join("lease")).unwrap();
    fs2::FileExt::try_lock_exclusive(&lease).unwrap();
    fs::File::create_new(offer.path().join("ready")).unwrap();
    let received = inbox.ready.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(received.payload, Payload::Tab(Ok(_))));
    assert!(claim_offers(dir).is_empty());
}

#[test]
fn detached_window_prepares_before_first_frame_and_installs_only_on_ui() {
    for indexed in [false, true] {
        let a = Context::default();
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("target");
        let mut source = app(&temp.path().join("source"));
        let mut target = app(&dir);
        let path = temp.path().join("sample.txt");
        let text = "0123456789 abcdefghijklmnopqrst\n".repeat(131072);
        fs::write(&path, &text).unwrap();
        source.open_paths(vec![path]);
        let id = source.active_id.unwrap();
        // open_paths_now is synchronous in tests. Also exercise the state produced
        // by the normal background loader after it has indexed a large document.
        if indexed {
            let file = source.active_mut().unwrap();
            file.editor_state.large.prepare_loaded(&text);
            file.saved_large_revision = Some(0);
        }
        let t = Instant::now();
        let dest = dir.clone();
        source.queue_offer(&a, id, move || Ok(dest)).unwrap();
        let send = t.elapsed();
        let inbox = Inbox::start(dir, true).unwrap();
        let offer = inbox.ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let prepare = t.elapsed() - send;
        source.wait_for_sender().unwrap();
        assert!(!offer.path.join("accepted").exists());
        assert!(target.files.is_empty());
        assert_eq!(source.active_id, Some(id));
        let b = Context::default();
        let install = Instant::now();
        target.receive_offers(&b, [offer]);
        let receive = install.elapsed();
        source.finish_offer(&a);
        eprintln!(
            "indexed={indexed} send={send:?} background={prepare:?} receive={receive:?} finish={:?}",
            install.elapsed() - receive
        );
        assert!(source.files.is_empty());
        let file = target.active().unwrap();
        assert_eq!(file.draft_text.as_deref(), Some(text.as_str()));
        assert_eq!(file.saved_bytes, text.as_bytes());
        assert_eq!(file.editor_state.large.active, indexed);
        assert_eq!(file.character_count, text.len());
        assert_eq!(
            file.editor_state.changes.baseline.as_deref(),
            Some(crate::changes::lines(&text).as_slice())
        );
        assert!(!file.has_unsaved_changes());
    }
}

#[test]
fn slow_or_failed_launch_keeps_the_source_editable() {
    let temp = tempfile::tempdir().unwrap();
    let mut source = app(temp.path());
    let ctx = Context::default();
    source.new_document();
    let id = source.active_id.unwrap();
    let (release, blocked) = mpsc::channel();
    source
        .queue_offer(&ctx, id, move || {
            blocked.recv_timeout(Duration::from_secs(5)).unwrap();
            Err(io::Error::other("synthetic launch failure"))
        })
        .unwrap();
    assert!(!finish_requests_close(&mut source, &ctx));
    assert!(source.tab_transfer.sending.is_some());
    text_tools::replace_range(
        source.active_mut().unwrap(),
        &ctx,
        0..0,
        "still here".into(),
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while source.tab_transfer.sending.is_some() {
        assert!(Instant::now() < deadline);
        assert!(!finish_requests_close(&mut source, &ctx));
        std::thread::yield_now();
    }
    assert!(
        source
            .io_error
            .unwrap()
            .contains("synthetic launch failure")
    );
    assert_eq!(source.active_id, Some(id));
    assert_eq!(source.files[0].draft_text.as_deref(), Some("still here"));
}

fn app(dir: &Path) -> LiteTextApp {
    fs::create_dir_all(dir).unwrap();
    LiteTextApp {
        scratch_dir: Some(dir.join("scratch")),
        recovery_path_override: Some(dir.join("session.json")),
        ..Default::default()
    }
}

fn finish_requests_close(source: &mut LiteTextApp, ctx: &Context) -> bool {
    let output = ctx.run(Default::default(), |ctx| source.finish_offer(ctx));
    output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .contains(&egui::ViewportCommand::Close)
}

#[test]
fn linked_edit_survives_receiver_exit_in_shared_drafts_directory() {
    const CHILD: &str = "LITETEXT_TEST_LINKED_RECEIVER";
    const RESTORE: &str = "LITETEXT_TEST_LINKED_RESTORE";
    let ctx = Context::default();
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = PathBuf::from(dir);
        let mut target = app(&dir);
        target.scratch_dir = Some(dir.parent().unwrap().join("drafts"));
        let enabled = std::env::var_os(RESTORE).is_some();
        target.restore_session_on_startup = enabled;
        let inbox = Inbox::start(dir, true).unwrap();
        target.receive_offers(
            &ctx,
            [inbox.ready.recv_timeout(Duration::from_secs(5)).unwrap()],
        );
        assert_eq!(target.files.len(), usize::from(enabled));
        // Exit without any final UI backup.
        return;
    }
    for enabled in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let dest = root.join("target");
        fs::create_dir(&dest).unwrap();
        let mut source = app(&root.join("source"));
        source.scratch_dir = Some(root.join("drafts"));
        let path = root.join("file.txt");
        fs::write(&path, "base").unwrap();
        source.open_paths(vec![path.clone()]);
        let id = source.active_id.unwrap();
        text_tools::replace_range(source.active_mut().unwrap(), &ctx, 0..4, "pending".into());
        source.write_recovery().unwrap();
        source.offer_tab(&ctx, id, &dest).unwrap();
        let mut process = std::process::Command::new(std::env::current_exe().unwrap());
        process.args(["--exact", "tab_transfer::tests::linked_edit_survives_receiver_exit_in_shared_drafts_directory"])
            .env(CHILD, &dest).env_remove(RESTORE);
        if enabled {
            process.env(RESTORE, "1");
        }
        let output = process.output().unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed")
        );
        source.finish_offer(&ctx);
        assert_eq!(source.files.is_empty(), enabled);
        drop(source);
        let owner = if enabled { dest } else { root.join("source") };
        let mut recovered = app(&owner);
        recovered.scratch_dir = Some(root.join("drafts"));
        recovered.restore_session();
        assert_eq!(
            recovered.active().unwrap().draft_text.as_deref(),
            Some("pending")
        );
        assert_eq!(fs::read(path).unwrap(), b"base");
    }
}

#[test]
fn draft_moves_across_processes_only_after_recovery_commit() {
    const CHILD: &str = "LITETEXT_TEST_TAB_RECEIVER";
    let ctx = Context::default();
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = PathBuf::from(dir);
        let mut target = app(&dir);
        target.new_document();
        let pinned = target.active_id.unwrap();
        target.toggle_pin(pinned);
        let inbox = Inbox::start(dir.clone(), true).unwrap();
        let path = inbox.ready.recv_timeout(Duration::from_secs(5)).unwrap();
        target.receive_offers(&ctx, [path]);
        target.receive_offers(&ctx, claim_offers(&dir));
        assert_eq!(target.files.len(), 2);
        assert!(target.files[0].pinned);
        let moved = target.active().unwrap();
        assert_ne!(moved.id, pinned);
        assert_eq!(moved.draft_text.as_deref(), Some("交接🙂\r\n"));
        assert!(moved.editor_state.tools.highlight_selection);
        assert!(moved.editor_state.tools.indent_guides);
        assert_eq!(
            moved.editor_state.split.as_ref().unwrap().layout(),
            (Direction::Columns, 0.35)
        );
        assert_eq!(
            fs::read_to_string(moved.scratch_path.as_ref().unwrap()).unwrap(),
            "交接🙂\r\n"
        );
        assert!(dir.join("session.json").is_file());
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("target");
    fs::create_dir(&dir).unwrap();
    let mut source = app(&temp.path().join("source"));
    source.new_document();
    let file = source.active_mut().unwrap();
    let id = file.id;
    file.draft_text = Some("交接🙂\r\n".into());
    file.sync_draft();
    file.editor_state.tools.highlight_selection = true;
    file.editor_state.tools.indent_guides = true;
    file.set_split(&ctx, Some(Direction::Columns));
    file.editor_state.split.as_mut().unwrap().set_fraction(0.35);
    source.write_recovery().unwrap();
    let mirror = source.active().unwrap().scratch_path.clone().unwrap();
    source.offer_tab(&ctx, id, &dir).unwrap();
    assert!(!finish_requests_close(&mut source, &ctx));
    assert!(mirror.exists());
    assert_eq!(source.active_id, Some(id));
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tab_transfer::tests::draft_moves_across_processes_only_after_recovery_commit",
        ])
        .env(CHILD, &dir)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(finish_requests_close(&mut source, &ctx));
    assert!(!mirror.exists());
    assert_eq!(source.active_id, None);
    assert!(source.files.is_empty());
    assert!(source.io_error.is_none());
    assert!(source.tab_transfer.pending.is_none());
}

#[test]
fn round_trip_closes_only_the_window_left_empty() {
    let temp = tempfile::tempdir().unwrap();
    let (left, right) = (temp.path().join("left"), temp.path().join("right"));
    let (mut original, mut detached) = (app(&left), app(&right));
    let (a, b) = (Context::default(), Context::default());
    original.new_document();
    let first = original.active_id;
    original.new_document();
    text_tools::replace_range(original.active_mut().unwrap(), &a, 0..0, "move back".into());
    let state = &mut original.active_mut().unwrap().editor_state;
    state.tools.bookmarks.insert(0);
    state.read_only = true;
    state.no_pairs = true;
    original
        .offer_tab(&a, original.active_id.unwrap(), &right)
        .unwrap();
    detached.receive_offers(&b, claim_offers(&right));
    assert!(!finish_requests_close(&mut original, &a));
    assert_eq!(original.active_id, first);
    detached
        .offer_tab(&b, detached.active_id.unwrap(), &left)
        .unwrap();
    original.receive_offers(&a, claim_offers(&left));
    assert!(finish_requests_close(&mut detached, &b));
    assert!(detached.files.is_empty());
    assert_eq!(original.files.len(), 2);
    let state = &original.active().unwrap().editor_state;
    assert!(state.read_only && state.no_pairs && state.tools.bookmarks.contains(&0));
    assert_eq!(
        original.active().unwrap().draft_text.as_deref(),
        Some("move back")
    );
}

#[test]
fn moves_dirty_utf16_with_undo_baseline_and_external_change_protection() {
    for large in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("target");
        let path = temp.path().join("original.txt");
        let mut source = app(&temp.path().join("source"));
        let mut target = app(&dir);
        let (a, b) = (Context::default(), Context::default());
        let original = "hello 世界\r\n".repeat(if large { 25000 } else { 1 });
        let baseline = Encoding::Utf16Le.encode(&original).unwrap();
        fs::write(&path, &baseline).unwrap();
        source.open_paths(vec![path.clone()]);
        let id = source.active_id.unwrap();
        let file = source.active_mut().unwrap();
        text_tools::replace_range(file, &a, 0..5, "改动".into());
        let edited = file.draft_text.clone().unwrap();
        assert_eq!(file.editor_state.large.active, large);
        source.offer_tab(&a, id, &dir).unwrap();
        fs::write(&path, "external").unwrap();
        target.receive_offers(&b, claim_offers(&dir));
        source.finish_offer(&a);
        assert_ne!(source.active_id, Some(id));
        let moved = target.active_mut().unwrap();
        assert_eq!(moved.encoding, Encoding::Utf16Le);
        assert!(moved.saved_bytes == baseline);
        assert!(moved.draft_text.as_ref() == Some(&edited));
        assert!(moved.has_unsaved_changes());
        moved.ensure_bytes();
        assert!(moved.bytes == Encoding::Utf16Le.encode(&edited).unwrap());
        crate::linkage::check(moved, true);
        assert_eq!(moved.disk.pending, Some(crate::linkage::External::Changed));
        assert_eq!(fs::read_to_string(&path).unwrap(), "external");
        let render = |target: &mut LiteTextApp, undo: bool| {
            let modifiers = egui::Modifiers {
                command: undo,
                ..Default::default()
            };
            let mut raw = egui::RawInput {
                modifiers,
                ..Default::default()
            };
            if undo {
                raw.events.push(Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                });
            }
            let _ = b.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        target.active_mut().unwrap(),
                        &crate::DARK,
                        !undo,
                        Lang::En,
                    );
                });
            });
        };
        render(&mut target, false);
        render(&mut target, true);
        assert!(
            target.active().unwrap().draft_text.as_ref() == Some(&original),
            "undo large={large}"
        );
    }
}

#[test]
fn rejected_corrupt_timed_out_and_changed_transfers_retain_source() {
    for case in [
        "duplicate",
        "broken",
        "timeout",
        "edit",
        "backup",
        "source_backup",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("target");
        let path = temp.path().join("note.txt");
        fs::write(&path, "original").unwrap();
        let mut source = app(&temp.path().join("source"));
        let mut target = app(&dir);
        let (a, b) = (Context::default(), Context::default());
        source.open_paths(vec![path.clone()]);
        let id = source.active_id.unwrap();
        text_tools::replace_range(source.active_mut().unwrap(), &a, 0..0, "prefix ".into());
        source.offer_tab(&a, id, &dir).unwrap();
        let pending = source.tab_transfer.pending.as_mut().unwrap();
        match case {
            "duplicate" => target.open_paths(vec![path.clone()]),
            "broken" => fs::write(pending.offer.path().join("text"), "partial").unwrap(),
            "timeout" => pending.start -= TIMEOUT,
            "edit" => {
                text_tools::replace_range(source.active_mut().unwrap(), &a, 0..0, "later ".into())
            }
            "backup" => target.recovery_path_override = Some(dir.join("blocked/session.json")),
            "source_backup" => source.recovery_path_override = Some(path.join("session.json")),
            _ => unreachable!(),
        }
        if case == "backup" {
            fs::write(dir.join("blocked"), "file").unwrap();
        }
        if case != "timeout" {
            target.receive_offers(&b, claim_offers(&dir));
        }
        assert!(!finish_requests_close(&mut source, &a), "{case}");
        assert_eq!(source.active_id, Some(id), "{case}");
        assert!(source.io_error.is_some(), "{case}");
        assert_eq!(
            source.active().unwrap().draft_text.as_deref(),
            Some(if case == "edit" {
                "later prefix original"
            } else {
                "prefix original"
            })
        );
        assert_eq!(
            target.active().and_then(|f| f.draft_text.as_deref()),
            match case {
                "edit" | "source_backup" => Some("prefix original"),
                "duplicate" => Some("original"),
                _ => None,
            }
        );
        assert_eq!(fs::read_to_string(path).unwrap(), "original");
    }
}

#[test]
fn only_live_native_window_can_receive_and_binary_bytes_survive() {
    use fs2::FileExt;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("windows/target");
    let mut target = app(&dir);
    register_window(&dir, 450).unwrap();
    register_window(&dir, 451).unwrap();
    assert!(live_target(temp.path(), 451).unwrap().is_none());
    let lease = fs::File::create(dir.join("window.lock")).unwrap();
    lease.try_lock_exclusive().unwrap();
    assert_eq!(live_target(temp.path(), 451).unwrap(), Some(dir.clone()));
    let mut source = app(&temp.path().join("source"));
    let path = temp.path().join("binary");
    let bytes = [0, 0xff, 0x73, 0, 0xcc];
    fs::write(&path, bytes).unwrap();
    source.open_paths(vec![path]);
    let id = source.active_id.unwrap();
    let ctx = Context::default();
    source.offer_tab(&ctx, id, &dir).unwrap();
    target.receive_offers(&Context::default(), claim_offers(&dir));
    source.finish_offer(&ctx);
    let file = target.active().unwrap();
    assert!(file.is_binary && file.view == crate::ViewMode::Hex);
    assert_eq!(&file.bytes[..], bytes);
    assert!(file.draft_text.is_none());
}
