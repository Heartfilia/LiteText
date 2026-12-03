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
        if self.reload_task.is_some() || self.pending_save.is_some() || self.pending_close.is_some()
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
                || file.draft_text.is_none()
                || !file.has_unsaved_changes()
                || file.disk.pending.is_some()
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
        for (id, signature) in candidates {
            if self
                .save_failure
                .as_ref()
                .is_some_and(|failure| failure.document_id() == id)
            {
                continue;
            }
            if self.save_file(id) {
                self.auto_save_state.remove(&id);
            } else {
                // Keep the idle clock so a transient failure is retried after
                // another full interval instead of on every frame.
                self.auto_save_state.insert(id, (signature, Instant::now()));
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
