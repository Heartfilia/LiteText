//! Optional idle auto-save. Only files that already have a real path are
//! written: untitled drafts stay in the scratch directory and never trigger a
//! Save-As dialog. Each file is written once its content has been idle for the
//! configured interval.
use std::time::{Duration, Instant};

impl crate::LiteTextApp {
    pub(crate) fn auto_save_tick(&mut self, ctx: &eframe::egui::Context) {
        if self.auto_save_seconds == 0 {
            self.auto_save_state.clear();
            return;
        }
        // Reset the idle clock through composition and the commit/cancel frame,
        // including Markdown editors which do not set the source editor flag.
        let ime_busy = crate::shortcuts::ime_busy(ctx);
        if ime_busy && let Some(id) = self.active_id {
            self.auto_save_state.remove(&id);
        }
        // Do not commit an edit while its owner is deciding whether to
        // discard it, or change the baseline of an encoding transaction.
        if self.saves_busy()
            || self.save_all.running()
            || self.reload_task.is_some()
            || self.pending_save.is_some()
            || self.pending_close.is_some()
            || self.pending_window_close
            || self.encoding_task.is_some()
            || ctx.input(|input| input.viewport().close_requested())
        {
            return;
        }
        let delay = Duration::from_secs(u64::from(self.auto_save_seconds));
        let now = Instant::now();
        let mut candidates = Vec::new();
        let mut pending_idle = false;
        let mut seen = Vec::new();
        for file in &self.files {
            if file.path.as_os_str().is_empty()
                || file.editor_state.composing
                || (ime_busy && Some(file.id) == self.active_id)
                || self.editing_table_cell(file.id)
                || self.data_tools.following(file.id)
                || file.editor_state.read_only
                || file.draft_text.is_none()
                || !file.has_unsaved_changes()
                || file.disk.pending.is_some()
                || file.disk.auto_save_blocked
                || self.auto_save_blocked.contains(&file.id)
            {
                continue;
            }
            seen.push(file.id);
            let signature = file.content_revision
                ^ (file.editor_state.large.revision << 1)
                ^ u64::from(file.bytes_dirty);
            match self.auto_save_state.get(&file.id) {
                Some((known, since)) if *known == signature => {
                    if now.saturating_duration_since(*since) >= delay {
                        candidates.push((file.id, signature));
                    } else {
                        pending_idle = true;
                    }
                }
                _ => {
                    self.auto_save_state.insert(file.id, (signature, now));
                    pending_idle = true;
                }
            }
        }
        self.auto_save_state.retain(|id, _| seen.contains(id));
        for (id, _signature) in candidates {
            if self
                .save_failure
                .as_ref()
                .is_some_and(|failure| failure.document_id() == id)
            {
                continue;
            }
            // Only explicit user saves may ask to overwrite an external
            // version. Recheck each candidate: the disk worker may not have
            // observed a recent change when the idle list was collected.
            let Some(file) = self.files.iter_mut().find(|file| file.id == id) else {
                continue;
            };
            if crate::large_save::needed(file) {
                let target = file.path.clone();
                self.start_large_save(id, &target, crate::large_save::Intent::Idle);
                self.auto_save_state.remove(&id);
                break;
            }
            crate::linkage::check(file, true);
            if file.disk.pending.is_some() {
                continue;
            }
            let target = file.path.clone();
            // Commit against the saved baseline, never with overwrite approval.
            if self.commit_save_with_intent(id, &target, None, true) {
                self.auto_save_state.remove(&id);
            } else {
                self.auto_save_state.remove(&id);
                if self
                    .save_failure
                    .as_ref()
                    .is_some_and(|failure| failure.document_id() == id)
                {
                    self.scratch_flush(None, true);
                    let revision = self
                        .files
                        .iter()
                        .find(|file| file.id == id)
                        .map(|file| (file.content_revision, file.editor_state.large.revision));
                    let mirror_is_current = self
                        .files
                        .iter()
                        .find(|file| file.id == id)
                        .and_then(|file| file.scratch_path.as_ref())
                        .is_some_and(|path| {
                            revision.is_some_and(|revision| {
                                self.scratch.mirror_is_current(id, path, revision)
                            })
                        });
                    if !mirror_is_current {
                        if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
                            if let Some(path) = file.scratch_path.take() {
                                self.scratch.defer_mirror(id, path);
                            }
                            file.mirror_proof = None;
                        }
                        self.scratch.forget_written(id);
                    }
                    if self.files.iter().any(|file| file.id == id) {
                        if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
                            file.disk.retained = true;
                            file.disk.auto_save_blocked = true;
                        }
                        self.auto_save_blocked.insert(id);
                        self.save_failure = None;
                        self.io_error = None;
                    }
                }
            }
        }
        if pending_idle {
            ctx.request_repaint_after(delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn fixture(seconds: u32) -> (tempfile::TempDir, LiteTextApp, u64, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "original").unwrap();
        let mut app = LiteTextApp {
            recovery_path_override: Some(dir.path().join("session.json")),
            auto_save_seconds: seconds,
            ..Default::default()
        };
        app.open_paths(vec![path.clone()]);
        let id = app.active_id.unwrap();
        (dir, app, id, path)
    }

    #[test]
    fn disabled_auto_save_never_writes_the_file() {
        let ctx = egui::Context::default();
        let (_dir, mut app, id, path) = fixture(0);
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "edit ".into());
        for _ in 0..5 {
            app.auto_save_tick(&ctx);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        assert!(app.active().unwrap().has_unsaved_changes());
        assert!(app.auto_save_state.is_empty());
        let _ = id;
    }

    #[test]
    fn idle_save_waits_for_window_close_and_encoding_decisions() {
        let ctx = egui::Context::default();
        let (_dir, mut app, id, path) = fixture(1);
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "edit ".into());
        app.auto_save_tick(&ctx);
        app.auto_save_state.get_mut(&id).unwrap().1 -= std::time::Duration::from_secs(2);
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let _ = ctx.run(input, |ctx| app.auto_save_tick(ctx));
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        let _ = ctx.run(Default::default(), |_| {});
        app.pending_window_close = true;
        app.auto_save_tick(&ctx);
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        app.resolve_window_close(&ctx, 3); // Cancel close, keep editing.
        app.request_encoding(true, recovery::Encoding::Utf8);
        assert!(app.encoding_task.is_some());
        app.auto_save_tick(&ctx);
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        app.encoding_task = None;
        app.auto_save_tick(&ctx);
        assert_eq!(std::fs::read(&path).unwrap(), b"edit original");
    }

    #[test]
    fn newly_changed_disk_candidates_never_open_overwrite_confirmation() {
        let ctx = egui::Context::default();
        let (dir, mut app, first, path) = fixture(1);
        let other = dir.path().join("second.txt");
        std::fs::write(&other, "second original").unwrap();
        app.open_paths(vec![other.clone()]);
        let second = app.active_id.unwrap();
        for file in &mut app.files {
            text_tools::replace_range(file, &ctx, 0..0, "local ".into());
        }
        app.auto_save_tick(&ctx);
        for id in [first, second] {
            let signature = app.auto_save_state[&id].0;
            app.auto_save_state.insert(
                id,
                (
                    signature,
                    std::time::Instant::now() - std::time::Duration::from_secs(3),
                ),
            );
        }
        std::fs::write(&path, "first external").unwrap();
        std::fs::write(&other, "second external").unwrap();
        app.auto_save_tick(&ctx);
        assert!(app.pending_save.is_none());
        assert!(app.save_failure.is_none());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "first external");
        assert_eq!(std::fs::read_to_string(other).unwrap(), "second external");
        for file in &app.files {
            assert_eq!(file.disk.pending, Some(linkage::External::Changed));
            assert!(file.draft_text.as_ref().unwrap().starts_with("local "));
            assert!(file.has_unsaved_changes());
        }
    }

    #[test]
    fn idle_file_is_saved_once_and_untitled_drafts_are_ignored() {
        let ctx = egui::Context::default();
        let (_dir, mut app, id, path) = fixture(3);
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "edit ".into());
        app.auto_save_tick(&ctx);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "original",
            "first tick only records idleness"
        );
        let signature = app.auto_save_state[&id].0;
        app.auto_save_state.insert(
            id,
            (
                signature,
                std::time::Instant::now() - std::time::Duration::from_secs(4),
            ),
        );
        app.auto_save_tick(&ctx);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edit original");
        assert!(!app.active().unwrap().has_unsaved_changes());
        assert!(!app.auto_save_state.contains_key(&id));

        app.new_document();
        let draft = app.active_id.unwrap();
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "draft".into());
        app.auto_save_state.insert(
            draft,
            (
                0,
                std::time::Instant::now() - std::time::Duration::from_secs(9),
            ),
        );
        app.auto_save_tick(&ctx);
        assert!(
            app.save_failure.is_none(),
            "untitled drafts must not open a Save-As dialog"
        );
        assert!(app.active().unwrap().has_unsaved_changes());
    }
}
