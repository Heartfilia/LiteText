//! Document-specific state owned by egui outlives LoadedFile. In particular,
//! TextEditState owns full undo snapshots, including those of inactive panes.
use crate::LiteTextApp;
use eframe::egui::{self, Context, Id};
use std::collections::HashSet;

#[derive(Clone, Default)]
struct Widgets {
    editors: HashSet<Id>,
    hex: Option<Id>,
}

fn key(tab: u64) -> Id {
    Id::new(("tab_widgets", tab))
}

// Markdown blocks and cells have offset-dependent identities. They may no
// longer exist in the current parse tree when the tab closes.
pub(crate) fn track_editor(ctx: &Context, tab: u64, id: Id) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Widgets>(key(tab))
            .editors
            .insert(id)
    });
}

pub(crate) fn track_hex(ctx: &Context, tab: u64, id: Id) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Widgets>(key(tab)).hex = Some(id));
}

fn remove_editor(data: &mut egui::util::IdTypeMap, id: Id) {
    data.remove::<egui::text_edit::TextEditState>(id);
    data.remove::<usize>(id.with("configured_undo_limit"));
    crate::ime::forget(data, id);
}

impl LiteTextApp {
    /// Drain at the end of the UI pass: the closing editor may have been
    /// painted in this pass, and the action itself may have no Context.
    pub(crate) fn release_retired_tabs(&mut self, ctx: &Context) {
        if self.retired_tabs.is_empty() {
            return;
        }
        ctx.data_mut(|data| {
            for tab in self.retired_tabs.drain(..) {
                for pane in [tab, !tab] {
                    for kind in ["draft_editor", "large_editor"] {
                        remove_editor(data, Id::new(kind).with(pane));
                    }
                    data.remove::<f32>(Id::new(("editor_scroll_y", pane)));
                    data.remove::<(usize, usize)>(Id::new(("editor_menu_selection", pane)));
                    data.remove::<egui::Rect>(Id::new(("find_overlay_rect", pane)));
                    data.remove::<(usize, u32, u32)>(Id::new(("text_minimap_layout", pane)));
                }
                for kind in ["find_query", "find_replacement", "table_cell"] {
                    remove_editor(data, Id::new((kind, tab)));
                }
                for jump in [false, true] {
                    remove_editor(data, Id::new(("hex_query", tab, jump)));
                }
                if let Some(widgets) = data.remove_temp::<Widgets>(key(tab)) {
                    for id in widgets.editors {
                        remove_editor(data, id);
                    }
                    if let Some(id) = widgets.hex {
                        data.remove::<crate::minimap::Preview>(id.with("cache"));
                        data.remove::<(u64, u64, usize, bool)>(id.with("revision"));
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_retirement_releases_only_closed_histories_and_reopen_uses_fresh_identity() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = LiteTextApp {
            scratch_dir: Some(dir.path().into()),
            ..Default::default()
        };
        let ctx = Context::default();
        for i in 0..4 {
            app.new_document();
            crate::text_tools::replace_range(
                app.active_mut().unwrap(),
                &ctx,
                0..0,
                format!("draft {i}"),
            );
        }
        let keep = app.files[0].id;
        let close = app.files[1].id;
        let pinned = app.files[2].id;
        app.files[2].pinned = true;
        let draft = |id| Id::new("draft_editor").with(id);
        let inline = Id::new(("markdown_edit", close, 15usize));
        let cell = Id::new(("markdown_cell_edit", close, 0usize, 1usize, 2usize));
        for id in [inline, cell] {
            track_editor(&ctx, close, id);
        }
        let extra = [
            inline,
            cell,
            draft(!close),
            Id::new("large_editor").with(close),
            Id::new(("find_replacement", close)),
            Id::new(("table_cell", close)),
        ];
        for id in extra {
            crate::undo_settings::configure(&ctx, id, "private");
        }
        let hex = Id::new("test_hex");
        track_hex(&ctx, close, hex);
        ctx.data_mut(|d| d.insert_temp(hex.with("cache"), crate::minimap::Preview::default()));
        app.request_tab_action(crate::TabAction::Close(close));
        assert!(app.pending_close.take().is_some());
        app.release_retired_tabs(&ctx);
        assert!(egui::TextEdit::load_state(&ctx, draft(close)).is_some());
        app.close_others(keep);
        app.release_retired_tabs(&ctx);
        for id in extra.into_iter().chain([draft(close)]) {
            assert!(egui::TextEdit::load_state(&ctx, id).is_none());
            assert!(
                ctx.data(|d| d.get_temp::<usize>(id.with("configured_undo_limit")))
                    .is_none()
            );
        }
        assert!(
            ctx.data(|d| d.get_temp::<crate::minimap::Preview>(hex.with("cache")))
                .is_none()
        );
        assert_eq!(ctx.data(|d| d.count::<egui::text_edit::TextEditState>()), 2);
        for id in [keep, pinned] {
            let state = egui::TextEdit::load_state(&ctx, draft(id)).unwrap();
            let file = app.files.iter().find(|f| f.id == id).unwrap();
            let current = (
                state.cursor.char_range().unwrap(),
                file.draft_text.clone().unwrap(),
            );
            assert_eq!(state.undoer().undo(&current).unwrap().1, "");
        }
        app.reopen_closed_tab();
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("draft 3"));
        assert!(egui::TextEdit::load_state(&ctx, draft(app.active_id.unwrap())).is_none());
    }
}
