//! Window-local Save All. Use the same checked transaction and dialogs as Save.
use crate::{Lang, LiteTextApp, LoadedFile, Palette, egui};
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct State {
    requested: bool,
    queue: VecDeque<(u64, u64, u64)>,
    waiting: Option<(u64, u64)>,
    saved: usize,
    skipped: usize,
    notice: Option<(String, f64)>,
}

impl State {
    pub(crate) fn running(&self) -> bool {
        self.requested || self.waiting.is_some() || !self.queue.is_empty()
    }

    fn finish(&mut self, zh: bool, now: f64, stopped: bool) {
        let saved = self.saved;
        let skipped = self.skipped + self.queue.len() + usize::from(stopped);
        let title = match (zh, stopped) {
            (true, true) => "全部保存已停止",
            (true, false) => "全部保存",
            (false, true) => "Save all stopped",
            (false, false) => "Save all",
        };
        let msg = if zh {
            format!("{title} · 已保存 {saved} · 跳过 {skipped}")
        } else {
            format!("{title} · {saved} saved · {skipped} skipped")
        };
        *self = Self {
            notice: Some((msg, now + 3.)),
            ..Default::default()
        };
    }
}

impl LiteTextApp {
    fn batch_writable(&self, f: &LoadedFile) -> bool {
        !f.is_binary
            && !f.editor_state.read_only
            && !f.editor_state.composing
            && !self.reload_in_progress(f.id)
            && !self.data_tools.following(f.id)
    }

    pub(crate) fn can_save_all(&self) -> bool {
        !self.save_all.running()
            && self
                .files
                .iter()
                .any(|f| f.has_unsaved_changes() && self.batch_writable(f))
    }

    pub(crate) fn request_save_all(&mut self) {
        if !self.shortcuts_blocked() && !self.save_all.running() {
            self.save_all.requested = true;
        }
    }

    fn advance_save_all(&mut self, now: f64) {
        if !self.save_all.running() {
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        if self.saves_busy() || self.pending_save.is_some() || self.save_failure.is_some() {
            return;
        }
        if self.shortcuts_blocked() || self.update_restarting {
            self.save_all = State::default();
            return;
        }
        // Build the queue after TextEdit has committed this frame's input.
        if self.save_all.requested {
            let mut state = State::default();
            for file in &self.files {
                if !file.has_unsaved_changes() {
                    continue;
                }
                if self.batch_writable(file) {
                    state.queue.push_back((
                        file.id,
                        file.content_revision,
                        file.editor_state.large.revision,
                    ));
                } else {
                    state.skipped += 1;
                }
            }
            self.save_all = state;
        }
        // Save failure/retry and overwrite confirmation both come back here.
        // A dismissed dialog is never implicit permission to advance the batch.
        if let Some((id, generation)) = self.save_all.waiting.take() {
            if !self
                .files
                .iter()
                .any(|f| f.id == id && f.saved_generation != generation)
            {
                self.save_all.finish(zh, now, true);
                return;
            }
            self.save_all.saved += 1;
        }
        while let Some((id, rev, large)) = self.save_all.queue.pop_front() {
            let Some(file) = self.files.iter().find(|f| {
                f.id == id
                    && f.content_revision == rev
                    && f.editor_state.large.revision == large
                    && self.batch_writable(f)
                    && f.has_unsaved_changes()
            }) else {
                self.save_all.skipped += 1;
                continue;
            };
            let generation = file.saved_generation;
            if self.save_file(id) {
                self.save_all.saved += 1;
                if !self.save_all.queue.is_empty() {
                    return;
                }
            } else if self.large_save.is_some()
                || self.pending_save.is_some()
                || self.save_failure.is_some()
            {
                self.save_all.waiting = Some((id, generation));
                return;
            } else {
                self.save_all.finish(zh, now, true);
                return;
            }
        }
        self.save_all.finish(zh, now, false);
    }

    pub(crate) fn save_all_tick(&mut self, ctx: &egui::Context, pal: &Palette) {
        let now = ctx.input(|i| i.time);
        if self.save_all.running() {
            if ctx.input(|i| i.viewport().close_requested())
                || self.save_all.requested && !self.finish_table_cell(ctx, true)
            {
                self.save_all = State::default();
                return;
            }
            self.advance_save_all(now);
            if self.save_all.waiting.is_none() {
                ctx.request_repaint();
            }
        }
        if let Some((msg, until)) = &self.save_all.notice {
            if now >= *until {
                self.save_all.notice = None;
                return;
            }
            egui::Area::new(egui::Id::new("save_all_notice"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .anchor(egui::Align2::CENTER_BOTTOM, [0., -44.])
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style())
                        .fill(pal.bg_elevated)
                        .show(ui, |ui| {
                            ui.colored_label(pal.text_main, msg);
                        });
                });
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup() -> (tempfile::TempDir, LiteTextApp) {
        let dir = tempfile::tempdir().unwrap();
        let mut app = LiteTextApp {
            recovery_path_override: Some(dir.path().join("session.json")),
            ..Default::default()
        };
        for name in ["one.txt", "two.txt", "three.txt"] {
            let path = dir.path().join(name);
            fs::write(&path, "before").unwrap();
            app.open_paths(vec![path]);
            let file = app.active_mut().unwrap();
            file.draft_text = Some(format!("after {name}"));
            file.sync_draft();
        }
        (dir, app)
    }

    #[test]
    fn batch_includes_pinned_and_drafts_but_skips_readonly_and_changed_tabs() {
        let (dir, mut app) = setup();
        app.files[0].pinned = true;
        app.files[1].editor_state.read_only = true;
        app.new_document();
        let f = app.active_mut().unwrap();
        f.draft_text = Some("草稿".into());
        f.sync_draft();
        app.save_as_target_override = Some(Some(dir.path().join("draft.txt")));
        let active = app.active_id;
        app.request_save_all();
        app.advance_save_all(0.);
        app.files[2].draft_text = Some("newer".into());
        app.files[2].sync_draft();
        app.advance_save_all(1.);
        assert_eq!(app.active_id, active);
        assert!(!app.save_all.running());
        for (file, text) in [
            ("one.txt", "after one.txt"),
            ("two.txt", "before"),
            ("three.txt", "before"),
            ("draft.txt", "草稿"),
        ] {
            assert_eq!(fs::read_to_string(dir.path().join(file)).unwrap(), text);
        }
    }

    #[test]
    fn overwrite_waits_for_approval_and_cancel_stops_the_queue() {
        for accept in [false, true] {
            let (dir, mut app) = setup();
            let first = dir.path().join("one.txt");
            fs::write(&first, "external").unwrap();
            app.request_save_all();
            app.advance_save_all(0.);
            app.advance_save_all(1.);
            assert_eq!(fs::read_to_string(&first).unwrap(), "external");
            let pending = app.pending_save.take().unwrap();
            if accept {
                assert!(app.commit_save(pending.id, &pending.target, Some(&pending.expected)));
            }
            app.advance_save_all(2.);
            app.advance_save_all(3.);
            assert_eq!(
                fs::read_to_string(dir.path().join("three.txt")).unwrap(),
                if accept { "after three.txt" } else { "before" }
            );
            assert!(!app.save_all.running());
        }
    }
}
