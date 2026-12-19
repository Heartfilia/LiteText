//! The tab keeps only its view preferences. At most one parsed workspace table
//! (and one cancelable reader) is retained in a window, independent of log tailing.
use super::*;
use crate::tool_ui::{self, Icon};
use egui::{Align2, FontId, Id, Ui};

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct TableView {
    format: &'static str,
    visible: bool,
    options: Options,
}

impl TableView {
    fn new(format: &'static str) -> Self {
        Self {
            format,
            visible: true,
            options: Options {
                tool: Csv,
                delimiter: (format == "TSV").then_some(b'\t'),
                ..Default::default()
            },
        }
    }
}

impl LoadedFile {
    pub(crate) fn table_format(&self) -> Option<&'static str> {
        if !Csv.available(Some(self)) {
            return None;
        }
        let path = self.source_path.as_deref().unwrap_or(&self.path);
        let path = if path.as_os_str().is_empty() {
            std::path::Path::new(&self.name)
        } else {
            path
        };
        let ext = path.extension()?.to_str()?;
        let format = if ext.eq_ignore_ascii_case("csv") {
            "CSV"
        } else if ext.eq_ignore_ascii_case("tsv") {
            "TSV"
        } else {
            return None;
        };
        (!crate::markdown::is_markdown(self)).then_some(format)
    }

    pub(crate) fn in_table(&self) -> bool {
        self.editor_state
            .table_view
            .as_ref()
            .is_some_and(|view| view.visible)
            && self.table_format().is_some()
    }

    /// Source navigation hides the preview, but the tab keeps its filter and sort.
    pub(crate) fn leave_table(&mut self) {
        if let Some(view) = &mut self.editor_state.table_view {
            view.visible = false;
        }
    }

    pub(crate) fn table_picker(
        &self,
        ui: &mut Ui,
        pal: &Palette,
        lang: Lang,
        enabled: bool,
        format: &'static str,
    ) -> Option<bool> {
        let table = self.in_table();
        crate::view_picker::Picker {
            id: Id::new(("table_mode", self.id)),
            title: format,
            current: table,
            choices: &[false, true],
            label: |table, zh| match (table, zh) {
                (false, true) => "原文",
                (false, false) => "Source",
                (true, true) => "表格",
                (true, false) => "Table",
            },
            paint: |ui, rect, table, color| {
                let icon = if table { Icon::Table } else { Icon::Lines };
                icon.paint(ui, rect.center(), color);
            },
        }
        .show(ui, lang, pal, enabled)
        .filter(|&picked| picked != table)
    }
}

impl LiteTextApp {
    pub(crate) fn set_table_view(&mut self, ctx: &egui::Context, table: bool) {
        if self.status_controls_blocked() || !self.finish_table_cell(ctx, true) {
            return;
        }
        let Some(file) = self.active_mut() else {
            return;
        };
        if table {
            let Some(format) = file.table_format() else {
                return;
            };
            let view = file
                .editor_state
                .table_view
                .get_or_insert_with(|| Box::new(TableView::new(format)));
            view.visible = true;
            file.editor_state.composing = false;
            file.editor_state.tools.pen_menu = false;
            file.editor_state.tools.pending_action = None;
            file.editor_state.tools.focus_find = None;
            let key = file.editor_key();
            ctx.memory_mut(|m| {
                for name in ["draft_editor", "large_editor"] {
                    m.surrender_focus(Id::new(name).with(key));
                }
            });
            self.focus_editor = None;
        } else {
            file.leave_table();
            self.focus_editor = Some(file.id);
            if let Some(state) = self.table_workspace.take() {
                state.columns.dismiss(ctx);
            }
        }
        ctx.request_repaint();
    }

    /// Called in place of the source editor. Never send an input event to
    /// both views or use a different tab's snapshot for a jump/export.
    pub(crate) fn show_table_workspace(&mut self, ui: &mut Ui, pal: &Palette) -> bool {
        // Taking the cache up front also cancels the worker on every early exit.
        let reloading = self.active_id.is_some_and(|id| self.reload_in_progress(id));
        let previous = self.table_workspace.take();
        if let Some(state) = &previous
            && !self
                .active()
                .is_some_and(|f| f.in_table() && state.valid(f))
        {
            state.columns.dismiss(ui.ctx());
        }
        let Some(file) = self.files.iter_mut().find(|f| Some(f.id) == self.active_id) else {
            return false;
        };
        if file.view != crate::ViewMode::Text || file.editor_state.table_view.is_none() {
            return false;
        }
        let Some(format) = file.table_format() else {
            file.editor_state.table_view = None;
            return false;
        };
        let needs_parse = previous.as_ref().is_none_or(|s| !s.valid(file));
        let Some(view) = file.editor_state.table_view.as_deref_mut() else {
            return false;
        };
        if !view.visible {
            return false;
        }
        let changed_format = view.format != format;
        if changed_format {
            *view = TableView::new(format);
        }
        let id = file.id;
        let ctx = ui.ctx().clone();
        let zh = self.lang == Lang::ZhCn;
        let mut state = previous.unwrap_or_default();
        if changed_format || needs_parse {
            // Only committed menu choices live on the tab. Each scroll area
            // already has a distinct persistent id per tab.
            state.opt.clone_from(&view.options);
            state.start(file, &ctx);
            state.scroll = None;
        }
        state.poll();
        state.grid_ui.zh = zh;
        state.grid_ui.writable = !file.editor_state.read_only && !reloading;
        state.grid_input(ui, file);
        let mut line = None;
        let mut output = None;
        let mut run = false;
        ui.push_id(("table_workspace", id), |ui| {
            tool_ui::style(ui, pal);
            ui.style_mut().text_styles.insert(
                egui::TextStyle::Monospace,
                FontId::monospace(self.workspace_font_size),
            );
            egui::Frame::new()
                .fill(pal.bg_panel)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    run = state.workspace_grid(ui, pal, zh, format, &mut line, &mut output);
                    state.cell_editor(ui, file, pal, &mut line);
                });
        });
        state.columns.finish_frame(&ctx);
        if run {
            state.columns.dismiss(&ctx);
            state.start(file, &ctx);
            if !state.columns.selected.is_empty() {
                ctx.memory_mut(|m| m.request_focus(cells::focus_id(id)));
            }
        }
        if let Some(view) = &mut file.editor_state.table_view
            && view.options != state.opt
        {
            view.options.clone_from(&state.opt);
        }
        self.focus_editor = None;
        if self.finish_data(&ctx, &mut state, line, output) && line.is_none() {
            self.table_workspace = Some(state);
        }
        true
    }
}

impl State {
    fn workspace_grid(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        zh: bool,
        format: &str,
        line: &mut Option<usize>,
        output: &mut Option<Output>,
    ) -> bool {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        if self.table_bar(ui, pal, zh, format, output) {
            return true;
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if self.job.is_some() {
            return false;
        }
        if self.table.rows.is_empty() && self.error.is_empty() {
            let prompt = if !self.opt.include.is_empty() || !self.opt.filters.is_empty() {
                t(
                    "没有匹配的记录，请调整筛选条件",
                    "No matches. Adjust the header filters.",
                )
            } else {
                t(
                    "暂无记录，可在「更多」中调整表头或分隔符",
                    "No records. Check the header or delimiter in More.",
                )
            };
            let rect = ui.available_rect_before_wrap();
            if rect.height() > 120. {
                ui.painter_at(rect).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    prompt,
                    FontId::proportional(13.),
                    tool_ui::muted(pal),
                );
            }
        }
        if self.table.headers.is_empty() {
            return false;
        }
        self.grid(ui, pal, !self.editing(), line, true)
    }
}
