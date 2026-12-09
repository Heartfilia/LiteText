//! A retained external conflict must remain guarded, but explicit Save must
//! offer a usable, exact-version overwrite transaction for the original path.
use super::*;

const ORIGINAL: &str = "original baseline\r\n";
const LOCAL: &str = "本地工作副本\r\nkeep my edit\r\n";
const EXTERNAL: &str = "external version\r\n";

fn fixture() -> (tempfile::TempDir, LiteTextApp, u64, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("document.txt");
    std::fs::write(&path, ORIGINAL).unwrap();
    let mut app = LiteTextApp {
        recovery_path_override: Some(dir.path().join("session.json")),
        lang: Lang::En,
        ..Default::default()
    };
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    let file = app.active_mut().unwrap();
    file.draft_text = Some(LOCAL.into());
    file.sync_draft();
    std::fs::write(&path, EXTERNAL).unwrap();
    linkage::check(file, true);
    linkage::retain(file);
    assert_eq!(file.disk.pending, Some(linkage::External::Changed));
    assert!(file.disk.retained);
    (dir, app, id, path)
}

fn assert_uncommitted(app: &LiteTextApp, path: &std::path::Path, disk: &str) {
    let file = app.active().unwrap();
    assert_eq!(file.path, linkage::resolved(path));
    assert_eq!(file.draft_text.as_deref(), Some(LOCAL));
    assert_eq!(file.saved_bytes, ORIGINAL.as_bytes());
    assert!(file.has_unsaved_changes());
    assert!(file.disk.retained);
    assert_eq!(file.disk.pending, Some(linkage::External::Changed));
    assert_eq!(std::fs::read(path).unwrap(), disk.as_bytes());
}

fn assert_committed(app: &LiteTextApp, path: &std::path::Path) {
    let file = app.active().unwrap();
    assert_eq!(file.path, linkage::resolved(path));
    assert_eq!(file.draft_text.as_deref(), Some(LOCAL));
    assert_eq!(file.saved_bytes, LOCAL.as_bytes());
    assert_eq!(file.bytes, LOCAL.as_bytes());
    assert!(!file.has_unsaved_changes());
    assert!(!file.disk.retained);
    assert!(file.disk.pending.is_none());
    assert!(app.pending_save.is_none());
    assert_eq!(std::fs::read(path).unwrap(), LOCAL.as_bytes());
}

#[test]
fn manual_save_prompts_exact_disk_version_cancel_keeps_baseline_and_retry_can_commit() {
    let (_dir, mut app, id, path) = fixture();
    let generation = app.active().unwrap().saved_generation;
    assert!(!app.save_file(id));
    let pending = app.pending_save.take().expect("Save must offer overwrite");
    assert_eq!(pending.id, id);
    assert_eq!(linkage::resolved(&pending.target), linkage::resolved(&path));
    assert_eq!(pending.expected, EXTERNAL.as_bytes());
    assert_uncommitted(&app, &path, EXTERNAL);
    assert_eq!(app.active().unwrap().saved_generation, generation);

    // Taking and dropping the pending transaction is the cancellation path.
    drop(pending);
    assert!(!app.save_file(id));
    let pending = app.pending_save.take().unwrap();
    assert_eq!(pending.expected, EXTERNAL.as_bytes());
    assert!(app.commit_save(pending.id, &pending.target, Some(&pending.expected)));
    assert_committed(&app, &path);
    assert_eq!(app.active().unwrap().saved_generation, generation + 1);
}

#[test]
fn concurrent_disk_edit_invalidates_approval_and_retry_requires_fresh_exact_bytes() {
    let (_dir, mut app, id, path) = fixture();
    assert!(!app.save_file(id));
    let pending = app.pending_save.take().unwrap();
    let newer = "newer external content\r\n";
    std::fs::write(&path, newer).unwrap();
    assert!(!app.commit_save(pending.id, &pending.target, Some(&pending.expected)));
    assert_uncommitted(&app, &path, newer);
    assert!(app.save_failure.is_some());

    // A fresh request, not the stale confirmation, authorizes the new version.
    assert!(!app.save_file(id));
    let refreshed = app.pending_save.take().expect("retry must reapprove disk");
    assert_eq!(refreshed.expected, newer.as_bytes());
    assert!(app.commit_save(refreshed.id, &refreshed.target, Some(&refreshed.expected)));
    assert_committed(&app, &path);
    assert!(app.save_failure.is_none());
    assert!(app.io_error.is_none());
}

#[test]
fn save_as_to_current_changed_path_also_requires_explicit_overwrite() {
    let (_dir, mut app, id, path) = fixture();
    assert!(!app.request_save_to(id, path.clone()));
    let pending = app
        .pending_save
        .take()
        .expect("same path must not bypass approval");
    assert_eq!(pending.id, id);
    assert_eq!(pending.expected, EXTERNAL.as_bytes());
    assert_uncommitted(&app, &path, EXTERNAL);
    assert!(app.commit_save(pending.id, &pending.target, Some(&pending.expected)));
    assert_committed(&app, &path);
}

#[test]
fn unapproved_recovery_save_still_cannot_overwrite_retained_external_version() {
    let (_dir, mut app, _id, path) = fixture();
    assert!(recovery::save_document_checked(app.active_mut().unwrap(), &path, None).is_err());
    assert_uncommitted(&app, &path, EXTERNAL);
    assert!(app.pending_save.is_none());
}

fn click_dialog_button(app: &mut LiteTextApp, ctx: &egui::Context, label: &str) {
    let mut click = None;
    for frame in 0..8 {
        let events = if (4..=6).contains(&frame) {
            let pos = click.expect("overwrite dialog button must be rendered");
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if frame != 4 {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: frame == 5,
                    modifiers: Default::default(),
                });
            }
            events
        } else {
            vec![]
        };
        let output = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1080.0, 720.0),
                )),
                ..Default::default()
            },
            |ctx| app.file_dialogs(ctx),
        );
        for shape in output.shapes {
            if let egui::Shape::Text(text) = shape.shape
                && text.galley.text() == label
            {
                click = Some(text.pos + text.galley.size() * 0.5);
            }
        }
    }
    assert!(click.is_some(), "missing dialog button: {label}");
}

#[test]
fn overwrite_dialog_cancel_button_keeps_working_copy_and_disk_then_save_can_reprompt() {
    for lang in [Lang::En, Lang::ZhCn] {
        let (_dir, mut app, id, path) = fixture();
        app.lang = lang;
        assert!(!app.save_file(id));
        assert!(app.pending_save.is_some());
        let ctx = egui::Context::default();
        click_dialog_button(&mut app, &ctx, tr(lang).cancel);
        assert!(
            app.pending_save.is_none(),
            "Cancel must consume the approval"
        );
        assert_uncommitted(&app, &path, EXTERNAL);
        assert!(!app.save_file(id));
        assert_eq!(
            app.pending_save.as_ref().unwrap().expected,
            EXTERNAL.as_bytes()
        );
    }
}

#[test]
fn external_notice_offers_explicit_overwrite_without_loading_disk_content() {
    let (_dir, mut app, _id, path) = fixture();
    app.active_mut().unwrap().disk.notice_dismissed = false;
    let ctx = egui::Context::default();
    click_dialog_button(&mut app, &ctx, "Overwrite disk…");
    assert!(app.pending_save.is_some());
    assert_eq!(
        app.pending_save.as_ref().unwrap().expected,
        EXTERNAL.as_bytes()
    );
    assert_uncommitted(&app, &path, EXTERNAL);
    let confirm = tr(app.lang).confirm_overwrite;
    click_dialog_button(&mut app, &ctx, confirm);
    assert_committed(&app, &path);
}

#[test]
fn conflict_actions_have_equal_sizes_and_stay_inside_small_and_large_windows() {
    for lang in [Lang::En, Lang::ZhCn] {
        for dark in [false, true] {
            for screen in [egui::vec2(420.0, 700.0), egui::vec2(1080.0, 720.0)] {
                let (_dir, mut app, id, path) = fixture();
                app.lang = lang;
                app.workspace_theme.preset = if dark {
                    crate::workspace_theme::Preset::DarkPlus
                } else {
                    crate::workspace_theme::Preset::LightPlus
                };
                app.active_mut().unwrap().disk.notice_dismissed = false;
                let ctx = egui::Context::default();
                crate::apply_style(&ctx, if dark { &DARK } else { &LIGHT });
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, screen);
                let draw = |app: &mut LiteTextApp| {
                    for _ in 0..6 {
                        let _ = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(bounds),
                                ..Default::default()
                            },
                            |ctx| app.file_dialogs(ctx),
                        );
                    }
                };
                draw(&mut app);
                let rect = |key: &str| {
                    ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(key)))
                        .unwrap()
                };
                let actions = [
                    "external_file_diff_button",
                    "external_file_keep_button",
                    "external_file_reload_button",
                    "external_file_overwrite_button",
                ]
                .map(rect);
                for action in actions {
                    assert!(
                        bounds.contains_rect(action),
                        "{lang:?} {screen:?}: {action:?}"
                    );
                    assert!((action.height() - 36.0).abs() < 0.1);
                    assert!((action.width() - actions[0].width()).abs() < 0.1);
                }
                assert!((actions[0].top() - actions[1].top()).abs() < 0.1);
                assert!((actions[2].top() - actions[3].top()).abs() < 0.1);
                assert!(actions[0].right() < actions[1].left());
                assert!(actions[0].bottom() < actions[2].top());
                assert!(!app.save_file(id));
                draw(&mut app);
                let confirm = rect("overwrite_confirm_rect");
                let cancel = rect("overwrite_cancel_rect");
                assert!(bounds.contains_rect(confirm) && bounds.contains_rect(cancel));
                assert_eq!(confirm.size(), cancel.size());
                assert!((confirm.height() - 36.0).abs() < 0.1);
                assert!(cancel.right() < confirm.left());
                assert_uncommitted(&app, &path, EXTERNAL);
            }
        }
    }
}

#[test]
fn auto_save_keeps_retained_conflict_without_writing_or_confirming_it() {
    let (_dir, mut app, id, path) = fixture();
    app.auto_save_seconds = 1;
    app.auto_save_state.insert(
        id,
        (
            app.active().unwrap().content_revision,
            std::time::Instant::now() - std::time::Duration::from_secs(3),
        ),
    );
    app.auto_save_tick(&egui::Context::default());
    assert!(app.pending_save.is_none());
    assert_uncommitted(&app, &path, EXTERNAL);
}

#[test]
fn escape_dismisses_overwrite_without_changing_either_version() {
    let (_dir, mut app, id, path) = fixture();
    assert!(!app.save_file(id));
    let ctx = egui::Context::default();
    let _ = ctx.run(
        egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        },
        |ctx| app.file_dialogs(ctx),
    );
    assert!(app.pending_save.is_none());
    assert_uncommitted(&app, &path, EXTERNAL);
}

#[test]
fn overwrite_dialog_confirm_button_writes_working_copy_to_original_path() {
    for lang in [Lang::En, Lang::ZhCn] {
        let (_dir, mut app, id, path) = fixture();
        app.lang = lang;
        assert!(!app.save_file(id));
        assert!(app.pending_save.is_some());
        let ctx = egui::Context::default();
        click_dialog_button(&mut app, &ctx, tr(lang).confirm_overwrite);
        assert_committed(&app, &path);
        assert!(app.save_failure.is_none());
        assert!(app.io_error.is_none());
    }
}
