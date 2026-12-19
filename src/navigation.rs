//! Per-window cursor history. Coalesce typing on the same line and skip closed tabs.
use crate::{LiteTextApp, LoadedFile, egui, multi_edit};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Location {
    id: u64,
    line: usize,
    index: usize,
}

#[derive(Default)]
pub(crate) struct History {
    back: Vec<Location>,
    current: Option<Location>,
    forward: Vec<Location>,
}

pub(crate) fn label(zh: bool, forward: bool) -> &'static str {
    match (zh, forward) {
        (true, false) => "光标后退",
        (true, true) => "光标前进",
        (false, false) => "Navigate back",
        (false, true) => "Navigate forward",
    }
}

impl History {
    pub(crate) fn can_move(&self, forward: bool) -> bool {
        if forward {
            !self.forward.is_empty()
        } else {
            !self.back.is_empty()
        }
    }
    fn record(&mut self, loc: Location, explicit: bool) {
        if let Some(prev) = self.current.replace(loc) {
            if prev.id == loc.id
                && (prev.index == loc.index || (!explicit && prev.line == loc.line))
            {
                return;
            }
            if self.back.len() >= 128 {
                self.back.remove(0);
            }
            self.back.push(prev);
            self.forward.clear();
        }
    }
}

fn position(f: &LoadedFile) -> Option<Location> {
    if !multi_edit::available(f)
        || f.editor_state.composing
        || f.editor_state.pending_selection.is_some()
    {
        return None;
    }
    Some(Location {
        id: f.id,
        line: f.editor_state.cursor_line,
        index: f.editor_state.cursor.unwrap_or_default().primary.index,
    })
}

impl LiteTextApp {
    pub(crate) fn record_location(&mut self, explicit: bool) {
        if let Some(loc) = self.active().and_then(position) {
            self.navigation.record(loc, explicit);
        }
    }

    pub(crate) fn navigate(&mut self, ctx: &egui::Context, forward: bool) {
        if self.shortcuts_blocked() {
            return;
        }
        let history = &mut self.navigation;
        let (from, to) = if forward {
            (&mut history.forward, &mut history.back)
        } else {
            (&mut history.back, &mut history.forward)
        };
        while let Some(mut dest) = from.pop() {
            let Some(file) = self
                .files
                .iter_mut()
                .find(|f| f.id == dest.id && (multi_edit::available(f) || f.in_table()))
            else {
                continue;
            };
            dest.index = dest.index.min(file.character_count);
            if let Some(prev) = history.current.replace(dest) {
                to.push(prev);
            }
            file.leave_table();
            let s = &mut file.editor_state;
            s.folds.expand_all();
            s.tools.current = None;
            s.selection = None;
            s.anchor = None;
            s.multi = Default::default();
            s.block = None;
            s.block_carets.clear();
            s.caret_active = false;
            s.pending_selection = Some(dest.index..dest.index);
            s.focus_requested = true;
            self.active_id = Some(dest.id);
            self.reveal_tab = Some(dest.id);
            self.focus_editor = self.active_id;
            self.selection = None;
            self.drag_anchor = None;
            ctx.request_repaint();
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_round_trip_uses_unicode_positions_in_both_editors() {
        for large in [false, true] {
            let mut app = LiteTextApp::default();
            let ctx = egui::Context::default();
            app.new_document();
            let f = app.active_mut().unwrap();
            f.draft_text = Some(format!(
                "猫🐈\nnext\n{}",
                "line\n".repeat(if large { 55_000 } else { 1 })
            ));
            f.sync_draft();
            let draw = |app: &mut LiteTextApp, key: Option<egui::Key>| {
                let events = key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::ALT,
                    })
                    .collect();
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        app.handle_shortcuts(ctx);
                        let f = app.active_mut().unwrap();
                        let explicit = f.editor_state.pending_selection.is_some();
                        egui::CentralPanel::default().show(ctx, |ui| {
                            crate::draft_editor(ui, f, &crate::DARK, true, crate::Lang::En)
                        });
                        app.record_location(explicit);
                    },
                );
                app.active()
                    .unwrap()
                    .editor_state
                    .cursor
                    .unwrap()
                    .primary
                    .index
            };
            for index in [1, 2, 7] {
                app.active_mut().unwrap().editor_state.pending_selection = Some(index..index);
                assert_eq!(draw(&mut app, None), index);
            }
            assert_eq!(draw(&mut app, Some(egui::Key::ArrowLeft)), 2);
            assert_eq!(draw(&mut app, Some(egui::Key::ArrowRight)), 7);
            assert_eq!(app.active().unwrap().editor_state.large.active, large);
        }
    }
    #[test]
    fn skips_closed_tabs_and_clamps_after_shortening() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        for _ in 0..3 {
            app.new_document();
            app.record_location(false);
        }
        let first = app.files[0].id;
        let third = app.active_id;
        app.files.remove(1);
        app.navigation.back[0].index = 500;
        app.navigate(&ctx, false);
        assert_eq!(app.active_id, Some(first));
        assert_eq!(
            app.active().unwrap().editor_state.pending_selection,
            Some(0..0)
        );
        app.navigate(&ctx, true);
        assert_eq!(app.active_id, third);
    }
}
