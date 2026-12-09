use super::*;

fn drain(app: &mut LiteTextApp, ctx: &egui::Context) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.external_diff.applying.is_some() {
        app.poll_external_apply(ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
}

fn fixture() -> (tempfile::TempDir, LiteTextApp, egui::Context, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("document.md");
    std::fs::write(&path, "# left\nsame\nlocal\n").unwrap();
    let mut app = super::tests::app(dir.path());
    app.open_paths(vec![path.clone()]);
    app.active_mut().unwrap().markdown_mode = crate::markdown::Mode::Live;
    std::fs::write(&path, "# right\nsame\nremote\n").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    let ctx = egui::Context::default();
    app.open_external_diff(&ctx, app.active_id.unwrap());
    super::tests::poll(&mut app);
    (dir, app, ctx, path)
}

#[test]
fn mixed_choices_only_change_working_copy_on_apply_and_are_one_undo_step() {
    let (_dir, mut app, ctx, path) = fixture();
    app.active_mut().unwrap().markdown.split_offset = 123.0;
    app.active_mut().unwrap().markdown.paste_at = Some(99999);
    app.active_mut().unwrap().markdown.toc_target = Some(99999);
    app.active_mut().unwrap().markdown.table_picker = Some(crate::markdown::TablePicker {
        at: 99999,
        rows: 2,
        columns: 2,
    });
    app.active_mut().unwrap().editor_state.pending_selection = Some(99999..99999);
    app.active_mut().unwrap().editor_state.tools.pending_action = Some(1);
    let before = app.active().unwrap().clone();
    let snapshot = app.external_diff.snapshot.as_mut().unwrap();
    let plan = snapshot.plan.as_mut().unwrap();
    assert_eq!(plan.choices.len(), 2);
    plan.choose(0, Side::Right).unwrap();
    plan.choose(1, Side::Left).unwrap();
    assert_eq!(app.active().unwrap().draft_text, before.draft_text);
    app.start_external_apply(&ctx);
    assert_eq!(app.active().unwrap().draft_text, before.draft_text);
    drain(&mut app, &ctx);
    assert!(!app.external_diff.open);
    let file = app.active().unwrap();
    assert_eq!(file.draft_text.as_deref(), Some("# right\nsame\nlocal\n"));
    assert_eq!(file.saved_bytes, before.saved_bytes);
    assert_eq!(file.saved_generation, before.saved_generation);
    assert_eq!(file.encoding, before.encoding);
    assert_eq!(file.markdown_mode, before.markdown_mode);
    assert_eq!(file.markdown.split_offset, 123.0);
    assert!(file.markdown.paste_at.is_none());
    assert!(file.markdown.toc_target.is_none());
    assert!(file.markdown.table_picker.is_none());
    assert!(file.editor_state.pending_selection.is_none());
    assert!(file.editor_state.tools.pending_action.is_none());
    assert!(file.has_unsaved_changes());
    assert!(file.disk.retained);
    assert_eq!(file.disk.pending, Some(linkage::External::Changed));
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "# right\nsame\nremote\n"
    );
    let native =
        egui::TextEdit::load_state(&ctx, egui::Id::new("draft_editor").with(file.id)).unwrap();
    let mut undoer = native.undoer();
    let point = (
        native.cursor.char_range().unwrap_or_default(),
        file.draft_text.clone().unwrap(),
    );
    assert_eq!(undoer.undo(&point).unwrap().1, before.draft_text.unwrap());
}

#[test]
fn all_left_preserves_document_but_keeps_external_save_guard() {
    let (_dir, mut app, ctx, path) = fixture();
    let before = app.active().unwrap().clone();
    app.external_diff
        .snapshot
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .choose_all(Side::Left);
    app.start_external_apply(&ctx);
    drain(&mut app, &ctx);
    assert!(!app.external_diff.open);
    assert_eq!(app.active().unwrap().draft_text, before.draft_text);
    assert_eq!(app.active().unwrap().saved_bytes, before.saved_bytes);
    assert!(app.active().unwrap().disk.retained);
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "# right\nsame\nremote\n"
    );
}

#[test]
fn applied_local_mixed_and_disk_results_can_be_explicitly_saved_to_original_path() {
    for mode in 0..3 {
        let (_dir, mut app, ctx, path) = fixture();
        let plan = app
            .external_diff
            .snapshot
            .as_mut()
            .unwrap()
            .plan
            .as_mut()
            .unwrap();
        plan.choose_all(if mode == 2 { Side::Right } else { Side::Left });
        if mode == 1 {
            plan.choose(0, Side::Right).unwrap();
        }
        let expected = match mode {
            0 => "# left\nsame\nlocal\n",
            1 => "# right\nsame\nlocal\n",
            _ => "# right\nsame\nremote\n",
        };
        app.start_external_apply(&ctx);
        drain(&mut app, &ctx);
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(expected));
        let id = app.active_id.unwrap();
        assert!(!app.save_file(id));
        let pending = app
            .pending_save
            .take()
            .expect("same-path external change needs overwrite confirmation");
        assert_eq!(pending.expected, b"# right\nsame\nremote\n");
        assert!(app.commit_save(id, &pending.target, Some(&pending.expected)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        let file = app.active().unwrap();
        assert_eq!(file.saved_bytes, expected.as_bytes());
        assert!(!file.has_unsaved_changes());
        assert!(!file.disk.retained);
        assert!(file.disk.pending.is_none());
        assert!(app.save_file(id));
        assert!(app.pending_save.is_none());
    }
}

#[test]
fn incomplete_and_stale_plans_never_mutate_document_or_disk() {
    for change in ["unresolved", "disk", "working", "association", "closed"] {
        let (_dir, mut app, ctx, path) = fixture();
        if change != "unresolved" {
            app.external_diff
                .snapshot
                .as_mut()
                .unwrap()
                .plan
                .as_mut()
                .unwrap()
                .choose_all(Side::Right);
        }
        if change == "disk" {
            std::fs::write(&path, "newer disk").unwrap();
        }
        app.start_external_apply(&ctx);
        if change == "working" {
            crate::text_tools::replace_range(
                app.active_mut().unwrap(),
                &ctx,
                0..0,
                "newer local".into(),
            );
        }
        if change == "association" {
            app.active_mut().unwrap().path = path.with_extension("other");
        }
        if change == "closed" {
            app.files.clear();
        }
        let before = app
            .files
            .first()
            .map(|file| (file.draft_text.clone(), file.saved_bytes.clone()));
        drain(&mut app, &ctx);
        assert!(app.external_diff.open, "{change}");
        assert!(app.external_diff.error.is_some(), "{change}");
        assert_eq!(
            app.files
                .first()
                .map(|file| (file.draft_text.clone(), file.saved_bytes.clone())),
            before,
            "{change}"
        );
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            if change == "disk" {
                "newer disk"
            } else {
                "# right\nsame\nremote\n"
            }
        );
    }
}

#[test]
fn closing_cancels_apply_and_refresh_resets_choices() {
    let (_dir, mut app, ctx, _path) = fixture();
    app.external_diff
        .snapshot
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .choose_all(Side::Right);
    app.refresh_external_diff(&ctx);
    super::tests::poll(&mut app);
    assert_eq!(
        app.external_diff
            .snapshot
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .unresolved(),
        2
    );
    app.external_diff
        .snapshot
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .choose_all(Side::Right);
    let before = app.active().unwrap().draft_text.clone();
    app.start_external_apply(&ctx);
    let token = app.external_diff.applying.as_ref().unwrap().cancel.clone();
    app.external_diff.close();
    assert!(token.load(Ordering::Relaxed));
    app.poll_external_apply(&ctx);
    assert_eq!(app.active().unwrap().draft_text, before);
}

#[test]
fn in_place_hunk_buttons_stage_independent_choices() {
    let (_dir, mut app, ctx, _path) = fixture();
    for _ in 0..4 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    for (hunk, side) in [(0usize, 1usize), (1, 0)] {
        let rect = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::new(("external_diff_hunk", hunk, side)))
            })
            .unwrap();
        super::tests::click(&mut app, &ctx, rect, false);
    }
    assert_eq!(
        app.external_diff
            .snapshot
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .choices,
        [Some(Side::Right), Some(Side::Left)]
    );
    app.start_external_apply(&ctx);
    drain(&mut app, &ctx);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("# right\nsame\nlocal\n")
    );
}

#[test]
fn large_merge_replacement_undo_and_redo_use_existing_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.txt");
    let original = format!("local\n{}", "x".repeat(crate::large_editor::THRESHOLD));
    let remote = format!("remote\n{}", "x".repeat(crate::large_editor::THRESHOLD));
    std::fs::write(&path, &original).unwrap();
    let mut app = super::tests::app(dir.path());
    app.open_paths(vec![path.clone()]);
    std::fs::write(&path, &remote).unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    let ctx = egui::Context::default();
    app.open_external_diff(&ctx, app.active_id.unwrap());
    super::tests::poll(&mut app);
    app.external_diff
        .snapshot
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .choose_all(Side::Right);
    app.start_external_apply(&ctx);
    drain(&mut app, &ctx);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some(remote.as_str())
    );
    assert!(app.active().unwrap().editor_state.large.active);
    for (key, modifiers, expected) in [
        (None, egui::Modifiers::NONE, remote.as_str()),
        (
            Some(egui::Key::Z),
            egui::Modifiers::COMMAND,
            original.as_str(),
        ),
        (
            Some(egui::Key::Z),
            egui::Modifiers {
                shift: true,
                ..egui::Modifiers::COMMAND
            },
            remote.as_str(),
        ),
    ] {
        for frame in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    modifiers,
                    events: if frame == 1 {
                        key.map(|key| {
                            vec![egui::Event::Key {
                                key,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers,
                            }]
                        })
                        .unwrap_or_default()
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let file = app.active_mut().unwrap();
                        crate::editor::show(
                            ui,
                            file.draft_text.as_mut().unwrap(),
                            &mut file.editor_state,
                            file.id,
                            &crate::DARK,
                            true,
                            crate::tr(Lang::En),
                        );
                    });
                },
            );
        }
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(expected));
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), remote);
    assert_eq!(app.active().unwrap().saved_bytes, original.as_bytes());
}

#[test]
fn current_block_buttons_stage_choices_without_applying_and_apply_button_works() {
    let (_dir, mut app, ctx, _path) = fixture();
    for _ in 0..3 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    for (index, right) in [(0, true), (1, false)] {
        app.external_diff.current = index;
        super::tests::draw(&mut app, &ctx, &crate::DARK);
        let rect = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::new(("external_diff_choose", right)))
            })
            .unwrap();
        super::tests::click(&mut app, &ctx, rect, false);
    }
    assert_eq!(
        app.external_diff
            .snapshot
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .choices,
        [Some(Side::Right), Some(Side::Left)]
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("# left\nsame\nlocal\n")
    );
    for _ in 0..3 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    let rect = ctx
        .data(|data| data.get_temp::<egui::Rect>(egui::Id::new("external_diff_apply")))
        .unwrap();
    super::tests::click(&mut app, &ctx, rect, false);
    drain(&mut app, &ctx);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("# right\nsame\nlocal\n")
    );
}
