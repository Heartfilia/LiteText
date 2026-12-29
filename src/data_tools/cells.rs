//! Editing a cell changes a single span in the working copy. Keep only a
//! record offset in the grid; locate and verify the raw field on demand.
use super::*;
use egui::{Event, Id, Key, Rect, TextEdit, Ui};
use std::ops::Range;

const MAX_FIELD: usize = 64 * 1024;
const TOO_LONG: &str = "单元格超过 64 KiB，请在原文中编辑 / Cell exceeds 64 KiB. Edit in Source.";
const INVALID: &str =
    "无法确认字段边界，请在原文中编辑 / Uncertain field boundaries. Edit in Source.";

/// The csv reader deliberately accepts malformed quotes. Refuse to rewrite
/// such records rather than guessing where the next field starts.
fn field(text: &str, row: &scan::Row, column: usize, sep: u8) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let mut at = row.byte as usize;
    let mut target = None;
    for (i, value) in row.cells.iter().enumerate() {
        let start = at;
        if bytes.get(at) == Some(&b'"') {
            at += 1;
            loop {
                at += bytes.get(at..)?.iter().position(|&b| b == b'"')? + 1;
                if bytes.get(at) != Some(&b'"') {
                    break;
                }
                at += 1;
            }
            let raw = text.get(start + 1..at - 1)?;
            if raw != value && raw.replace("\"\"", "\"") != *value {
                return None;
            }
        } else {
            at += value.len();
            if text.get(start..at)? != value || value.contains(['\r', '\n', sep as char]) {
                return None;
            }
        }
        if i == column {
            target = Some(start..at);
        }
        if i + 1 < row.cells.len() {
            if bytes.get(at) != Some(&sep) {
                return None;
            }
            at += 1;
        }
    }
    if !matches!(bytes.get(at), None | Some(b'\r' | b'\n')) {
        return None;
    }
    Some(target.unwrap_or(at..at))
}

fn replacement(
    text: &str,
    row: &scan::Row,
    column: usize,
    sep: u8,
    value: &str,
) -> Result<(Range<usize>, String), String> {
    if value.len() > MAX_FIELD {
        return Err(TOO_LONG.into());
    }
    let span = field(text, row, column, sep).ok_or(INVALID)?;
    let mut raw = String::new();
    for _ in row.cells.len()..=column {
        raw.push(sep as char);
    }
    // Keep an empty one-column record visible. Preserve existing quotes and
    // protect separators, embedded quotes and line breaks in the new value.
    if text[span.clone()].starts_with('"')
        || value.contains([sep as char, '"', '\r', '\n'])
        || (value.is_empty() && row.cells.len() == 1 && column == 0)
        || (span.start == 0 && value.starts_with('\u{feff}'))
    {
        raw.push('"');
        raw.push_str(&value.replace('"', "\"\""));
        raw.push('"');
    } else {
        raw.push_str(value);
    }
    if text.len() - span.len() + raw.len() > scan::LIMIT {
        return Err("编辑后超过表格上限 64 MiB / Edit exceeds the 64 MiB table limit".into());
    }
    Ok((span, raw))
}

#[derive(Default)]
pub(super) struct Grid {
    pub zh: bool,
    pub writable: bool,
    pub rect: Option<Rect>,
    pub start_edit: bool,
    pub reveal: bool,
    pub offset: egui::Vec2,
    pub edit: Option<Edit>,
    pub action: Option<CellAction>,
    restore: Option<(usize, usize)>,
}

pub(super) struct Edit {
    value: String,
    bounds: Rect,
    initial: bool,
    composing: bool,
}

pub(super) enum CellAction {
    Copy,
    Clear,
    Paste,
    Reveal,
}

impl Grid {
    pub(super) fn menu(&mut self, menu: &mut Ui) {
        let t = |cn, en| if self.zh { cn } else { en };
        if self.writable && menu.button(t("编辑单元格", "Edit cell")).clicked() {
            self.start_edit = true;
            menu.close_menu();
        }
        for (label, action, write) in [
            (t("复制", "Copy"), CellAction::Copy, false),
            (t("粘贴", "Paste"), CellAction::Paste, true),
            (t("清空", "Clear"), CellAction::Clear, true),
            (t("定位原文", "Reveal in source"), CellAction::Reveal, false),
        ] {
            if (!write || self.writable) && menu.button(label).clicked() {
                self.action = Some(action);
                menu.close_menu();
            }
        }
    }
}

pub(super) fn focus_id(id: u64) -> Id {
    Id::new(("table_grid", id))
}
fn input_id(id: u64) -> Id {
    Id::new(("table_cell", id))
}

impl State {
    pub(super) fn editing(&self) -> bool {
        self.grid_ui.edit.is_some()
    }

    fn ready(&self, file: &LoadedFile) -> bool {
        self.job.is_none()
            && self.valid(file)
            && file.in_table()
            && self.applied.as_ref() == Some(&self.opt)
    }

    pub(super) fn value(&self) -> Option<&str> {
        let row = self.table.rows.get(self.selected?)?;
        Some(row.cells.get(self.selected_cell).map_or("", String::as_str))
    }

    fn write_cell(
        &mut self,
        file: &mut LoadedFile,
        ctx: &egui::Context,
        value: &str,
    ) -> Result<(), String> {
        if !self.ready(file) || file.editor_state.read_only || !self.grid_ui.writable {
            return Err("表格已变化或只读 / Table changed or read-only".into());
        }
        let index = self.selected.ok_or(INVALID)?;
        let row = self.table.rows.get(index).ok_or(INVALID)?;
        let col = self.selected_cell;
        if col >= self.table.headers.len() || !self.table.can_fill(row, col) {
            return Err(INVALID.into());
        }
        let old = self.value().ok_or(INVALID)?;
        if old == value {
            return Ok(());
        }
        if old.len() > MAX_FIELD {
            return Err(TOO_LONG.into());
        }
        let text = file.draft_text.as_deref().ok_or(INVALID)?;
        let (span, raw) = replacement(text, row, col, self.table.delimiter.ok_or(INVALID)?, value)?;
        crate::text_processing::check_encoding(file, &raw)?;
        let delta = raw.len() as isize - span.len() as isize;
        if !file.editor_state.large.active && text.len() < crate::large_editor::THRESHOLD {
            crate::undo_settings::configure(
                ctx,
                Id::new("draft_editor").with(file.editor_key()),
                text,
            );
        }
        crate::text_tools::replace_range(file, ctx, span, raw);
        clear_source_selection(file);
        self.revision = (file.content_revision, file.editor_state.large.revision);
        self.selected = self
            .table
            .edited(&self.opt, index, col, value.to_owned(), delta);
        self.grid_ui.reveal = self.selected.is_some();
        self.error.clear();
        self.export_status.clear();
        ctx.request_repaint();
        Ok(())
    }

    fn finish_edit(&mut self, file: &mut LoadedFile, ctx: &egui::Context, cancel: bool) -> bool {
        let Some(mut edit) = self.grid_ui.edit.take() else {
            return true;
        };
        if !cancel && let Err(message) = self.write_cell(file, ctx, &edit.value) {
            self.error = message;
            edit.initial = true;
            self.grid_ui.reveal = true;
            self.grid_ui.edit = Some(edit);
            ctx.request_repaint();
            return false;
        }
        self.error.clear();
        ctx.memory_mut(|m| m.surrender_focus(input_id(self.source)));
        ctx.request_repaint();
        true
    }

    fn step(&mut self, key: Key, reverse: bool) {
        let Some(row) = self.selected else { return };
        let cols = self.table.headers.len();
        let count = self.table.rows.len();
        let last = count * cols - 1;
        let i = row * cols + self.selected_cell;
        let next = match key {
            Key::Tab if reverse => i.saturating_sub(1),
            Key::Tab => (i + 1).min(last),
            Key::ArrowLeft if self.selected_cell > 0 => i - 1,
            Key::ArrowRight if self.selected_cell + 1 < cols => i + 1,
            Key::ArrowUp | Key::Enter if (key == Key::ArrowUp || reverse) && row > 0 => i - cols,
            Key::ArrowDown | Key::Enter if !reverse && row + 1 < count => i + cols,
            _ => i,
        };
        self.selected = Some(next / cols);
        self.selected_cell = next % cols;
        self.grid_ui.reveal = true;
    }

    pub(super) fn grid_input(&mut self, ui: &Ui, file: &mut LoadedFile) {
        let ctx = ui.ctx();
        let id = focus_id(self.source);
        ui.interact(
            ui.available_rect_before_wrap(),
            id,
            egui::Sense::focusable_noninteractive(),
        );
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        if self.job.is_none()
            && let Some((row, col)) = self.grid_ui.restore.take()
        {
            self.selected = self
                .table
                .rows
                .len()
                .checked_sub(1)
                .map(|last| row.min(last));
            self.selected_cell = col.min(self.table.headers.len().saturating_sub(1));
        }
        if !ui.is_enabled()
            || self.editing()
            || !self.ready(file)
            || !ctx.memory(|m| m.has_focus(id) && !m.any_popup_open())
        {
            return;
        }
        let writable = self.grid_ui.writable;
        let event = ctx.input_mut(|i| {
            let at = i.events.iter().position(|e| {
                matches!(
                    e,
                    Event::Copy
                        | Event::Cut
                        | Event::Paste(_)
                        | Event::Key {
                            pressed: true,
                            key: Key::Z
                                | Key::F2
                                | Key::Delete
                                | Key::Backspace
                                | Key::ArrowDown
                                | Key::ArrowUp
                                | Key::ArrowLeft
                                | Key::ArrowRight
                                | Key::Tab
                                | Key::Enter
                                | Key::Escape,
                            ..
                        }
                )
            })?;
            Some(i.events.remove(at))
        });
        match event {
            Some(Event::Copy) if !self.columns.selected.is_empty() => self.copy_selection(ctx),
            Some(Event::Key {
                key: Key::Escape, ..
            }) if !self.columns.selected.is_empty() => self.columns.clear(),
            Some(Event::Key {
                key: Key::Z,
                modifiers,
                ..
            }) if writable && modifiers.command && !modifiers.alt => {
                if crate::text_tools::document_history(file, ctx, modifiers.shift) {
                    clear_source_selection(file);
                    let restore = self.selected.map(|n| (n, self.selected_cell));
                    self.start(file, ctx);
                    self.scroll = None;
                    self.grid_ui.restore = restore;
                }
            }
            Some(Event::Key { key, modifiers, .. })
                if self.selected.is_some()
                    && !modifiers.command
                    && !modifiers.alt
                    && !modifiers.ctrl =>
            {
                match key {
                    Key::F2 if writable => self.grid_ui.start_edit = true,
                    Key::Delete | Key::Backspace if writable => {
                        self.grid_ui.action = Some(CellAction::Clear)
                    }
                    Key::ArrowDown
                    | Key::ArrowUp
                    | Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::Tab
                    | Key::Enter => self.step(key, modifiers.shift),
                    Key::Escape => self.selected = None,
                    _ => return,
                }
            }
            Some(Event::Copy | Event::Cut) => {
                if let Some(value) = self.value() {
                    ctx.copy_text(value.to_owned());
                }
                if writable && self.selected.is_some() && matches!(event, Some(Event::Cut)) {
                    self.grid_ui.action = Some(CellAction::Clear);
                }
            }
            Some(Event::Paste(value))
                if writable && self.selected.is_some() && !value.is_empty() =>
            {
                if let Err(error) = self.write_cell(file, ctx, &value) {
                    self.error = error;
                }
            }
            _ => return,
        }
        ctx.request_repaint();
    }

    pub(super) fn cell_editor(
        &mut self,
        ui: &mut Ui,
        file: &mut LoadedFile,
        pal: &Palette,
        line: &mut Option<usize>,
    ) {
        let ctx = ui.ctx().clone();
        if !ui.is_enabled() || !self.ready(file) {
            return;
        }
        let id = input_id(self.source);
        if let Some(action) = self.grid_ui.action.take() {
            match action {
                CellAction::Clear => {
                    if let Err(error) = self.write_cell(file, &ctx, "") {
                        self.error = error;
                    }
                }
                CellAction::Copy => {
                    if let Some(value) = self.value() {
                        ctx.copy_text(value.to_owned());
                    }
                }
                CellAction::Reveal => {
                    *line = self
                        .selected
                        .and_then(|n| self.table.rows.get(n))
                        .map(|row| row.line)
                }
                CellAction::Paste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            }
            ctx.memory_mut(|m| m.request_focus(focus_id(self.source)));
            ctx.request_repaint();
        }
        if std::mem::take(&mut self.grid_ui.start_edit)
            && self.grid_ui.writable
            && let Some(value) = self.value()
        {
            if value.len() > MAX_FIELD {
                self.error = TOO_LONG.into();
                return;
            }
            self.grid_ui.edit = Some(Edit {
                value: value.to_owned(),
                initial: true,
                composing: false,
                bounds: Rect::NOTHING,
            });
            self.grid_ui.reveal = true;
            ctx.request_repaint();
        }
        let Some(edit) = &mut self.grid_ui.edit else {
            return;
        };
        let Some(cell) = self.grid_ui.rect else {
            // A resize can move the row out of the virtual viewport.
            self.grid_ui.reveal = true;
            ctx.request_repaint();
            return;
        };
        let bounds = cell.shrink(1.);
        edit.bounds = bounds;
        if std::mem::take(&mut edit.initial) {
            let mut state = egui::text_edit::TextEditState::default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(edit.value.chars().count()),
                )));
            state.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let mut composing = edit.composing;
        ui.input(|i| {
            for event in &i.events {
                if let Event::Ime(ime) = event {
                    composing = true;
                    edit.composing = matches!(ime,egui::ImeEvent::Preedit(s) if !s.is_empty());
                }
            }
        });
        // Refuse a large clipboard event before TextEdit lays it out. Never
        // truncate it silently or discard the existing selection.
        let oversized = ui.input_mut(|i| {
            let n = i.events.len();
            i.events.retain(
                |event| !matches!(event, Event::Paste(s) | Event::Text(s) if s.len() > MAX_FIELD),
            );
            i.events.len() != n
        });
        if oversized {
            self.error = TOO_LONG.into();
            ctx.request_repaint();
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(bounds));
        child.set_clip_rect(ui.clip_rect().intersect(bounds));
        child.painter().rect_filled(bounds, 2., pal.bg_panel);
        child.painter().rect_stroke(
            bounds,
            2.,
            egui::Stroke::new(1.5_f32, pal.accent),
            egui::StrokeKind::Inside,
        );
        let font = egui::TextStyle::Monospace.resolve(child.style());
        let metrics = crate::typography::Spacing::current(&ctx).metrics(&child, &font);
        let mut layout = |ui: &Ui, text: &str, _: f32| {
            ui.painter()
                .layout_job(metrics.single_line(text, font.clone(), pal.text_main))
        };
        let mut preview = crate::ime::Preview::begin(&ctx, id, &edit.value);
        let input = TextEdit::singleline(preview.buffer(&mut edit.value))
            .id(id)
            .layouter(&mut layout)
            .font(egui::TextStyle::Monospace)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 6))
            .frame(false)
            .return_key(None)
            .lock_focus(true);
        let mut output = crate::caret_motion::show(&mut child, input);
        preview.finish(&ctx, &mut output);
        let response = output.response;
        if !composing
            && !oversized
            && let Some((key, reverse)) = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    Event::Key {
                        key: key @ (Key::Escape | Key::Enter | Key::Tab),
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, modifiers.shift)),
                    _ => None,
                })
            })
        {
            if self.finish_edit(file, &ctx, key == Key::Escape) {
                if key != Key::Escape {
                    self.step(key, reverse);
                }
                ctx.memory_mut(|m| m.request_focus(focus_id(self.source)));
            }
        } else if !response.has_focus() && ui.is_enabled() {
            response.request_focus();
        }
    }
}

fn clear_source_selection(file: &mut LoadedFile) {
    let s = &mut file.editor_state;
    s.anchor = None;
    s.pending_selection = None;
    s.multi = Default::default();
    s.block = None;
    s.block_carets.clear();
    s.caret_active = false;
    if s.large.active {
        s.cursor = s.large.tool_cursor();
    }
    s.selected_characters = s
        .cursor
        .map_or(0, |c| c.primary.index.abs_diff(c.secondary.index));
}

impl LiteTextApp {
    pub(crate) fn editing_table_cell(&self, id: u64) -> bool {
        self.table_workspace
            .as_ref()
            .is_some_and(|s| s.source == id && s.editing())
    }

    /// Finish before a pointer press can activate a different tab, toolbar
    /// command or filter. Keyboard actions use the same checked commit.
    pub(crate) fn finish_table_cell(&mut self, ctx: &egui::Context, force: bool) -> bool {
        let Some(state) = self.table_workspace.as_deref_mut() else {
            return true;
        };
        let Some(edit) = &state.grid_ui.edit else {
            return true;
        };
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !edit.bounds.contains(p))
                || i.raw_scroll_delta != egui::Vec2::ZERO
        });
        if !force && !outside {
            return true;
        }
        let Some(file) = self.files.iter_mut().find(|f| f.id == state.source) else {
            return true;
        };
        if !state.valid(file) || !file.in_table() {
            return false;
        }
        if edit.composing {
            return false;
        }
        let done = state.finish_edit(file, ctx, false);
        if done && force {
            ctx.memory_mut(|m| m.request_focus(focus_id(state.source)));
        }
        done
    }
}
