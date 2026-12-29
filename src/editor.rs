use crate::{Palette, i18n::Strings};
use eframe::egui;
use egui::{FontId, Stroke};
use std::ops::Range;

pub(crate) const GUTTER_NUMBER_GAP: f32 = 3.0;
pub(crate) const BOOKMARK_WIDTH: f32 = 9.0;
const EDITOR_LEFT_PADDING: f32 = 4.0;

/// Keep the number/fold lane distinct without changing the workspace hue.
pub(crate) fn gutter_background(background: egui::Color32) -> egui::Color32 {
    let darker = |channel: u8| channel.saturating_sub((channel / 16).max(8));
    egui::Color32::from_rgb(
        darker(background.r()),
        darker(background.g()),
        darker(background.b()),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WordClass {
    Han,
    Word,
    Space,
    Other,
}

pub(crate) fn word_class(c: char) -> WordClass {
    if matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0x20000..=0x2FA1F | 0x30000..=0x3347F)
        || c == '〇'
    {
        WordClass::Han
    } else if c.is_alphanumeric() || c == '_' {
        WordClass::Word
    } else if c.is_whitespace() && c != '\r' && c != '\n' {
        WordClass::Space
    } else {
        WordClass::Other
    }
}

/// Character range of the word-like run at `index` (punctuation is its own
/// one-character run, whitespace runs together).
pub(crate) fn word_range(text: &str, index: usize) -> Range<usize> {
    word_at_byte(text, byte_of_char(text, index), index)
}

/// The windowed editor already knows the hit's source byte. Scan just the
/// adjacent run, even when it continues beyond both edges of the galley.
pub(crate) fn word_at_byte(text: &str, byte: usize, index: usize) -> Range<usize> {
    let Some(hit) = text[byte..].chars().next() else {
        let end = text.chars().count();
        return end..end;
    };
    let class = word_class(hit);
    if class == WordClass::Other {
        return index..index + 1;
    }
    let same = |c: &char| word_class(*c) == class;
    let left = text[..byte].chars().rev().take_while(same).count();
    let right = text[byte..].chars().take_while(same).count();
    index - left..index + right
}

pub(crate) fn char_selection(range: Range<usize>) -> egui::text::CCursorRange {
    egui::text::CCursorRange::two(
        egui::text::CCursor::new(range.start),
        egui::text::CCursor::new(range.end),
    )
}

/// Resolve multi-clicks against the document. The caller maps the resulting
/// range back to this galley for painting; a chunk edge isn't a line break.
pub(crate) fn select_on_click(
    ui: &egui::Ui,
    output: &mut egui::text_edit::TextEditOutput,
    resolve: impl FnOnce(usize, bool) -> egui::text::CCursorRange,
    layout: impl FnOnce() -> std::sync::Arc<egui::Galley>,
) -> bool {
    let line = output.response.triple_clicked();
    if output.response.changed() || !(line || output.response.double_clicked()) {
        return false;
    }
    let Some(pointer) = output.response.interact_pointer_pos() else {
        return false;
    };
    let local = pointer - output.galley_pos;
    let hit = output.galley.cursor_from_pos(local);
    let row = &output.galley.rows[hit.rcursor.row];
    let mut index = hit.ccursor.index;
    // cursor_from_pos rounds to the closest caret. On the right half of a
    // glyph, select that glyph, not the punctuation/word after it.
    if hit.rcursor.column > 0 && local.x < row.x_offset(hit.rcursor.column) {
        index = index.saturating_sub(1);
    }
    let cursor = resolve(index, line);
    if output.state.cursor.char_range() == Some(cursor) {
        return true;
    }
    let moved = output.cursor_range.is_some_and(|r| r.primary.ccursor.index != cursor.primary.index);
    output.state.cursor.set_char_range(Some(cursor));
    output.state.clone().store(ui.ctx(), output.response.id);
    output.cursor_range = Some(egui::text::CursorRange {
        primary: output.galley.from_ccursor(cursor.primary),
        secondary: output.galley.from_ccursor(cursor.secondary),
    });
    let old = output.galley.clone();
    // TextEdit painted its native selection before we resolved the click.
    // Move its existing lit caret and the OS insertion point together on this
    // release frame; later passes use the stored cursor and native blink clock.
    let caret = (moved && output.response.has_focus()).then(|| {
        let layer = ui.ctx().layer_transform_to_global(ui.layer_id()).unwrap_or_default();
        let rect = egui::text_selection::text_cursor_state::cursor_rect(
            &old, &output.cursor_range.as_ref().unwrap().primary, 0.,
        ).translate(output.galley_pos.to_vec2());
        ui.output_mut(|o| o.ime.as_mut().map(|ime| {
            let before = layer.inverse() * ime.cursor_rect;
            ime.cursor_rect = layer * rect;
            (before, rect)
        }))
    }).flatten();
    let mut galley = layout();
    egui::text_selection::visuals::paint_text_selection(
        &mut galley,
        ui.visuals(),
        output.cursor_range.as_ref().unwrap(),
        None,
    );
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(ui.layer_id());
        let indices: Vec<_> = list
            .all_entries()
            .enumerate()
            .filter_map(|(index, shape)| match &shape.shape {
                egui::Shape::Text(t) if t.pos == output.galley_pos && std::sync::Arc::ptr_eq(&t.galley, &old) => Some(index),
                _ => None,
            })
            .collect();
        for index in indices {
            list.mutate_shape(egui::layers::ShapeIdx(index), |shape| {
                if let egui::Shape::Text(t) = &mut shape.shape {
                    t.galley = galley.clone();
                }
            });
            if let Some((before, rect)) = caret && index + 1 < list.next_idx().0 {
                list.mutate_shape(egui::layers::ShapeIdx(index + 1), |shape| {
                    if let egui::Shape::LineSegment { points, .. } = &mut shape.shape
                        && points[0].distance(before.center_top()) < 0.01
                        && points[1].distance(before.center_bottom()) < 0.01
                    {
                        *points = [rect.center_top(), rect.center_bottom()];
                    }
                });
            }
        }
    });
    output.galley = galley;
    ui.ctx().request_repaint();
    true
}

/// TextEdit hides selection on focus loss (e.g. opening the app/plugin menu).
/// Retain the document selection visually without stealing focus from menus.
pub(crate) fn paint_unfocused_selection(
    ui: &egui::Ui,
    output: &mut egui::text_edit::TextEditOutput,
) {
    if output.response.has_focus() {
        return;
    }
    let Some(range) = output
        .state
        .cursor
        .char_range()
        .filter(|range| range.primary.index != range.secondary.index)
    else {
        return;
    };
    let old = output.galley.clone();
    let mut galley = std::sync::Arc::new((*old).clone());
    let cursor = egui::text::CursorRange {
        primary: galley.from_ccursor(range.primary),
        secondary: galley.from_ccursor(range.secondary),
    };
    egui::text_selection::visuals::paint_text_selection(&mut galley, ui.visuals(), &cursor, None);
    ui.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(ui.layer_id());
        let indices: Vec<_> = list
            .all_entries()
            .enumerate()
            .filter_map(|(index, shape)| match &shape.shape {
                egui::Shape::Text(text) if text.pos == output.galley_pos && std::sync::Arc::ptr_eq(&text.galley, &old) => {
                    Some(index)
                }
                _ => None,
            })
            .collect();
        for index in indices {
            list.mutate_shape(egui::layers::ShapeIdx(index), |shape| {
                if let egui::Shape::Text(text) = &mut shape.shape {
                    text.galley = galley.clone();
                }
            });
        }
    });
    output.galley = galley;
    output.cursor_range = Some(cursor);
}

/// Protect the editor on the first frame an overlay appears (egui hit tests
/// against the previous frame's areas). Navigation must not collapse selection.
pub(crate) fn minimap_pointer(
    ui: &egui::Ui,
    viewport: egui::Rect,
    file: u64,
    find_open: bool,
) -> bool {
    let id = egui::Id::new(("text_minimap", file));
    let visible = ui.ctx().data(|d| {
        d.get_temp::<bool>(id.with("persistent")).unwrap_or(false)
            || d.get_temp::<f32>(id.with("minimap_visibility")).unwrap_or(0.0) > 0.001
    });
    if !visible { return false; }
    let mut rect = egui::Rect::from_min_max(
        egui::pos2(viewport.right() - crate::minimap::WIDTH, viewport.top()),
        viewport.max,
    );
    if find_open
        && let Some(find) = ui
            .ctx()
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("find_overlay_rect", file))))
    {
        rect.min.y = rect.min.y.max(find.bottom() + 4.0);
    }
    ui.input(|input| {
        input
            .pointer
            .press_origin()
            .is_some_and(|pos| rect.contains(pos))
            && (input.pointer.primary_down()
                || input.pointer.button_released(egui::PointerButton::Primary))
    })
}

pub(crate) fn select_all_key(event: &egui::Event) -> bool {
    matches!(event, egui::Event::Key {
        key: egui::Key::A, pressed: true, modifiers, ..
    } if modifiers.command)
}

/// Only edits and navigation need the caret's layout. Copy and Select All
/// can use the document coordinates without moving or expanding the view.
pub(crate) fn moves_cursor(event: &egui::Event) -> bool {
    match event {
        egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut | egui::Event::Ime(_) => true,
        egui::Event::Key { pressed: true, .. } => !select_all_key(event),
        _ => false,
    }
}

/// A single shortcut can extend the selection far beyond the visible rows.
/// Leave repeated single-character/row moves and edge dragging scrollable.
pub(crate) fn extends_to_boundary(key: egui::Key, modifiers: egui::Modifiers) -> bool {
    use egui::Key::*;
    modifiers.shift && (matches!(key, Home | End)
        || matches!(key, ArrowLeft | ArrowRight | ArrowUp | ArrowDown)
            && (modifiers.command || modifiers.ctrl || modifiers.alt))
}

pub(crate) fn keep_native_selection(
    ui: &egui::Ui,
    output: &egui::text_edit::TextEditOutput,
    previous: Option<egui::text::CCursorRange>,
) -> bool {
    if !output.response.has_focus() { return false; }
    let Some(cursor) = output.state.cursor.char_range() else { return false };
    if cursor.primary.index == cursor.secondary.index
        || (Some(cursor) == previous && !output.response.changed())
    {
        return false;
    }
    let selecting = ui.input(|i| {
        let last = i.events.iter().rev().find(|e| moves_cursor(e) || select_all_key(e));
        last.is_some_and(|e| select_all_key(e) || matches!(e,
            egui::Event::Key { key, modifiers, .. } if extends_to_boundary(*key, *modifiers)))
    });
    if selecting {
        // Replace the implicit TextEdit scroll target before the enclosing
        // ScrollArea can start an animation to an offscreen endpoint.
        ui.scroll_to_rect(egui::Rect::from_center_size(ui.clip_rect().center(), egui::Vec2::ZERO), None);
        return true;
    }
    false
}

/// Apply select-all before TextEdit processes input. egui otherwise treats it
/// as caret navigation and automatically reveals the document's final row.
fn select_all_input(ui: &egui::Ui, id: egui::Id, text: &str) -> bool {
    if ui.is_enabled() && ui.memory(|memory| memory.has_focus(id))
        && ui.input_mut(|input| {
            // TextEdit applies pointer interaction before keyboard events.
            // Let it own combined click/drag + key frames in their native order.
            if input.pointer.any_down() || input.pointer.any_pressed() {
                return false;
            }
            let mut selected = false;
            loop {
                let first = input.events.iter().position(|event| matches!(event,
                    egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Copy
                    | egui::Event::Cut | egui::Event::Ime(_)
                    | egui::Event::Key { pressed: true, .. }
                    | egui::Event::PointerButton { pressed: true, .. }));
                let Some(first) = first else { break };
                if !select_all_key(&input.events[first]) { break; }
                input.events.remove(first);
                selected = true;
            }
            // Do not reorder select-all ahead of earlier edits in the same
            // frame; those mixed batches stay with TextEdit's ordered handler.
            selected
        })
    {
        let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        edit.cursor.set_char_range(Some(char_selection(0..text.chars().count())));
        edit.store(ui.ctx(), id);
        return true;
    }
    false
}

/// ScrollArea includes the frozen gutter in its viewport, but TextEdit does not
/// know that it is covered. Reserve that width on the left of its reveal target.
/// Only reveal on cursor/edit changes, so manual scrolling can leave it offscreen.
pub(crate) fn reveal_cursor(
    ui: &egui::Ui,
    output: &egui::text_edit::TextEditOutput,
    previous: Option<egui::text::CCursorRange>,
    gutter_width: f32,
    explicit: bool,
) {
    let composing = output.response.has_focus() && ui.input(|i| i.raw.events.iter().any(|event|
        matches!(event, egui::Event::Ime(egui::ImeEvent::Preedit(s)) if !s.is_empty())));
    let cursor = if composing { output.cursor_range.map(|r| r.as_ccursor_range()) }
        else { output.state.cursor.char_range() };
    if (explicit
        || (output.response.has_focus() && (output.response.changed() || cursor != previous)))
        && let Some(cursor) = cursor
    {
        let mut target = output
            .galley
            .pos_from_ccursor(cursor.primary)
            .translate(output.galley_pos.to_vec2());
        target.min.x -= gutter_width + EDITOR_LEFT_PADDING;
        if explicit {
            // Find / go-to-line jumps must land on the target in this frame:
            // the split view re-applies its shared offset on the next frame,
            // which would freeze an animated scroll halfway.
            ui.scroll_to_rect_animation(
                target,
                Some(egui::Align::Center),
                egui::style::ScrollAnimation::none(),
            );
        } else {
            ui.scroll_to_rect(target, None);
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct EditorState {
    /// Per-tab presentation only. Parsed rows and workers live in the active window.
    pub(crate) table_view: Option<Box<crate::data_tools::TableView>>,
    pub(crate) read_only: bool,
    pub(crate) no_pairs: bool,
    pub(crate) split: Option<Box<crate::split::Split>>,
    pub(crate) split_peer: bool,
    /// Inclusive logical line indices, independent of the text editor's character selection.
    pub(crate) selection: Option<(usize, usize)>,
    pub(crate) anchor: Option<usize>,
    pub(crate) large: crate::large_editor::State,
    pub(crate) tools: crate::text_tools::Tools,
    pub(crate) cursor: Option<egui::text::CCursorRange>,
    pub(crate) selected_characters: usize,
    pub(crate) cursor_line: usize,
    pub(crate) font_size: f32,
    pub(crate) pending_selection: Option<Range<usize>>,
    /// Allow bottom whitespace after folding so a shorter document does not pull
    /// the existing viewport upward merely to keep its old bottom edge filled.
    pub(crate) fold_scroll_extent: f32,
    pub(crate) focus_requested: bool,
    pub(crate) changes: crate::changes::Changes,
    pub(crate) folds: crate::json_plugin::Folds,
    pub(crate) syntax_cache: std::sync::Arc<std::sync::Mutex<crate::workspace_theme::SyntaxCache>>,
    pub(crate) line_ending: crate::line_endings::LineEnding,
    pub(crate) composing: bool,
    pub(crate) typing_effects: crate::typing_effects::State,
    pub(crate) context_plugin: Option<crate::plugin_menu::Action>,
    pub(crate) block: Option<crate::block_select::Block>,
    pub(crate) block_action: Option<crate::block_select::Command>,
    pub(crate) block_edits: Vec<(usize, usize)>,
    pub(crate) block_input: String,
    pub(crate) block_carets: Vec<usize>,
    pub(crate) multi: crate::multi_edit::State,
    /// Alt-clicked cursors that are not tied to a column block.
    pub(crate) caret_active: bool,
    pub(crate) minimap: crate::minimap::Preview,
    pub(crate) minimap_rows: Vec<usize>,
    pub(crate) minimap_rows_key: Option<(usize, u64, u32)>,
    /// Source editors enable this explicitly; Markdown split keeps it off.
    pub(crate) minimap_enabled: bool,
    pub(crate) minimap_persistent: bool,
}

impl EditorState {
    pub(crate) fn clear_line_selection(&mut self) {
        self.selection = None;
        self.anchor = None;
    }

    /// Gutter coordinates are inclusive logical lines, whereas the document
    /// selection runs up to (and excludes) the next line's first character.
    pub(crate) fn gutter_selection(
        &mut self,
        response: &egui::Response,
        start: Option<usize>,
        current: Option<usize>,
        bookmark: bool,
    ) -> Option<Range<usize>> {
        let selecting = (!bookmark && response.clicked()) || response.drag_started();
        if selecting && let Some(line) = start
            && (!response.ctx.input(|i| i.modifiers.shift) || self.anchor.is_none() || self.selection.is_none())
        {
            self.anchor = Some(line);
        }
        if (selecting || response.dragged()) && let (Some(anchor), Some(line)) = (self.anchor, current) {
            let first = anchor.min(line);
            let last = anchor.max(line);
            if self.selection != Some((first, last)) {
                // TextEdit has already painted this pass, including during a drag.
                response.ctx.request_repaint();
            }
            self.selection = Some((first, last));
            self.multi = Default::default();
            return Some(first..last + 1);
        }
        if !self.folds.enabled && response.secondary_clicked() && let Some(line) = current
            && !self.selection.is_some_and(|(a, b)| a <= line && line <= b)
        {
            // A context-menu target alone keeps the existing Copy This Line
            // semantics. An explicit selection always has a drag anchor.
            self.selection = Some((line, line));
            self.anchor = None;
        }
        None
    }

    pub(crate) fn select_lines(&mut self, start: usize, end: usize) -> egui::text::CCursorRange {
        let backwards = self.selection.is_some_and(|(first, _)| self.anchor != Some(first));
        let cursor = char_selection(if backwards { end..start } else { start..end });
        self.cursor = Some(cursor);
        cursor
    }

    pub(crate) fn single_editable_caret(&self) -> bool {
        !self.read_only && !self.multi.active() && !self.caret_active && self.block.is_none()
    }

    pub(crate) fn gutter_font(&self) -> FontId {
        let mut font = self.font();
        font.size -= 1.0;
        font
    }

    pub(crate) fn document_font(&self, ui: &egui::Ui) -> FontId {
        let mono = self.font();
        if self
            .tools
            .workspace
            .as_ref()
            .is_none_or(|render| matches!(render.language.as_str(), "Plain Text" | "text"))
        {
            let prose = crate::fonts::prose(ui, mono.size);
            if prose.family != egui::FontFamily::Proportional {
                return prose;
            }
        }
        mono
    }

    pub(crate) fn font(&self) -> FontId {
        FontId::monospace(if self.font_size > 0.0 {
            self.font_size
        } else {
            13.5
        })
    }

    pub(crate) fn invalidate(&mut self) {
        self.large.indexed_len = None;
        self.large.invalidate_window();
    }
}

/// Native metrics for HEX and Markdown's independently measured split rows.
pub(crate) fn native_row_height(ui: &egui::Ui, font: &FontId) -> f32 {
    let ppp = ui.pixels_per_point();
    (ui.fonts(|f| f.row_height(font)) * ppp).round() / ppp
}

/// epaint places the extra leading below the glyphs. Give line numbers the
/// same line box as the text, rather than centering a shorter box inside it.
pub(crate) fn paint_line_number(
    painter: &egui::Painter,
    right_center: egui::Pos2,
    number: usize,
    font: &FontId,
    color: egui::Color32,
    height: Option<f32>,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(number.to_string(), font.clone(), color);
    job.sections[0].format.line_height = height;
    let galley = painter.layout_job(job);
    let pos = right_center - egui::vec2(galley.size().x, galley.size().y * 0.5);
    painter.galley(pos, galley, color);
}

/// Compact line actions, independent of document zoom and editor row spacing.
pub(crate) fn line_menu_style(ui: &mut egui::Ui, copy: &str, clear: &str) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
    ui.spacing_mut().interact_size.y = 24.0;
    let font = egui::FontId::proportional(13.0);
    let width = [copy, clear]
        .into_iter()
        .map(|label| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), font.clone(), ui.visuals().text_color())
                .size()
                .x
        })
        .fold(0.0_f32, f32::max)
        + 16.0;
    ui.set_min_width(width);
}

pub(crate) fn line_menu_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(13.0))
            .wrap_mode(egui::TextWrapMode::Extend),
    )
}

pub(crate) fn scroll_style(ui: &mut egui::Ui, pal: &Palette) {
    let mut style = egui::style::ScrollStyle::solid();
    style.foreground_color = true;
    style.bar_width = 10.0;
    let editor_style = ui.style_mut();
    editor_style.spacing.scroll = style;
    // Fractional scroll offsets are expected. egui's debug-only alignment
    // overlay otherwise flashes an orange line just inside the viewport.
    #[cfg(debug_assertions)]
    {
        editor_style.debug.show_unaligned = false;
    }
    let v = &mut editor_style.visuals;
    // ScrollArea normally extends its clip by 3 points for widget strokes.
    // Keep moving text and row decorations out of the solid scrollbar gaps.
    v.clip_rect_margin = 0.0;
    v.widgets.inactive.fg_stroke.color = pal.text_faint.gamma_multiply(0.45);
    v.widgets.hovered.fg_stroke.color = pal.text_faint.gamma_multiply(0.65);
    v.widgets.active.fg_stroke.color = pal.text_faint.gamma_multiply(0.85);
}

/// Byte ranges exclude line terminators; even a blank document has one line.
pub(crate) fn line_ranges(text: &str) -> Vec<Range<usize>> {
    let mut offset = 0;
    text.split('\n')
        .map(|line| {
            let start = offset;
            offset += line.len() + 1;
            let end = start + line.strip_suffix('\r').unwrap_or(line).len();
            start..end
        })
        .collect()
}

pub(crate) fn line_bytes(text: &str, lines: Range<usize>) -> Range<usize> {
    let mut starts = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1));
    let start = starts.nth(lines.start).unwrap_or(text.len());
    if lines.is_empty() { return start..start; }
    let end = starts.nth(lines.len() - 1).unwrap_or(text.len());
    start..end
}

fn line_content(text: &str, line: usize) -> &str {
    let raw = &text[line_bytes(text, line..line + 1)];
    let content = raw.strip_suffix('\n').unwrap_or(raw);
    content.strip_suffix('\r').unwrap_or(content)
}

/// Clear selected line contents without deleting their line breaks or shifting other lines.
pub(crate) fn clear_lines(text: &mut String, selection: (usize, usize)) -> usize {
    let ranges = line_ranges(text);
    let start = ranges[selection.0].start;
    for range in ranges
        .into_iter()
        .skip(selection.0)
        .take(selection.1 - selection.0 + 1)
        .rev()
    {
        text.replace_range(range, "");
    }
    text[..start].chars().count()
}

/// Reserved line-number columns: two for 1–99 lines, four for 100–9999, then
/// exactly as many columns as the highest line number needs (5 for 99999, 6
/// for 666666, …).
pub(crate) fn gutter_columns(line_count: usize) -> usize {
    match line_count.max(1) {
        1..=99 => 2,
        100..=9999 => 4,
        lines => lines.ilog10() as usize + 1,
    }
}

/// Reserve digits for original logical line numbers, not the visible row count.
/// The fold lane is allocated separately and must not also become left padding.
pub(crate) fn gutter_number_width(line_count: usize, digit_width: f32) -> f32 {
    let left_padding = BOOKMARK_WIDTH;
    left_padding + gutter_columns(line_count) as f32 * digit_width + GUTTER_NUMBER_GAP
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ui: &mut egui::Ui,
    text: &mut String,
    state: &mut EditorState,
    file_id: u64,
    pal: &Palette,
    focus: bool,
    t: &Strings,
) -> bool {
    show_impl(ui, text, state, file_id, pal, focus, t, None, None)
}

/// Byte offset of an egui character index.
fn byte_of_char(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(index, _)| index)
}

/// Byte range of a non-empty TextEdit selection.
fn selected_bytes(text: &str, selection: Option<egui::text::CCursorRange>) -> Option<Range<usize>> {
    let selection = selection?;
    let start = byte_of_char(text, selection.primary.index.min(selection.secondary.index));
    let end = byte_of_char(text, selection.primary.index.max(selection.secondary.index));
    (start < end).then_some(start..end)
}

/// Byte range of the word under a collapsed caret, so "jump to next match"
/// also works when the user right-clicks a word instead of selecting it first.
pub(crate) fn word_bytes_at(text: &str, char_index: usize) -> Option<Range<usize>> {
    let range = word_range(text, char_index);
    if range.is_empty() {
        return None;
    }
    let start = byte_of_char(text, range.start);
    let end = byte_of_char(text, range.end);
    (start < end && !text[start..end].chars().all(char::is_whitespace)).then_some(start..end)
}

/// Byte range for a character-index selection; `None` when it is empty.
fn selection_bytes(text: &str, first: usize, second: usize) -> Option<Range<usize>> {
    let start = byte_of_char(text, first.min(second));
    let end = byte_of_char(text, first.max(second));
    (start < end).then_some(start..end)
}

/// Next occurrence of `needle` outside `selection`, wrapping around the
/// document. The result is a character range ready for `pending_selection`.
pub(crate) fn next_occurrence(
    text: &str,
    needle: &str,
    selection: Range<usize>,
) -> Option<Range<usize>> {
    if needle.is_empty() || selection.start > selection.end || selection.end > text.len() {
        return None;
    }
    let hit = text[selection.end..]
        .find(needle)
        .map(|at| selection.end + at)
        .or_else(|| text[..selection.start].find(needle))?;
    let start = text[..hit].chars().count();
    Some(start..start + needle.chars().count())
}

/// Last vertical scroll offset of the document editor, used to keep the
/// Markdown split view's two panes aligned.
pub(crate) fn last_scroll_offset(ctx: &egui::Context, file_id: u64) -> Option<f32> {
    ctx.data(|data| data.get_temp::<f32>(egui::Id::new(("editor_scroll_y", file_id))))
}

/// Editor variant used by the Markdown split view. Each logical source line
/// receives the height of its rendered counterpart, so both panes share a
/// vertical rhythm while the left pane stays fully editable.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show_synced(
    ui: &mut egui::Ui,
    text: &mut String,
    state: &mut EditorState,
    file_id: u64,
    pal: &Palette,
    focus: bool,
    t: &Strings,
    line_heights: &[f32],
    font_sizes: &[f32],
    scroll_y: Option<f32>,
) -> bool {
    show_impl(
        ui,
        text,
        state,
        file_id,
        pal,
        focus,
        t,
        Some((line_heights, font_sizes)),
        scroll_y,
    )
}

#[allow(clippy::too_many_arguments)]
fn show_impl(
    ui: &mut egui::Ui,
    text: &mut String,
    state: &mut EditorState,
    file_id: u64,
    pal: &Palette,
    focus: bool,
    t: &Strings,
    line_layout: Option<(&[f32], &[f32])>,
    scroll_y: Option<f32>,
) -> bool {
    if line_layout.is_none() && (crate::large_editor::needs_windowing(text) || state.large.active) {
        return crate::large_editor::show(ui, text, state, file_id, pal, focus, t);
    }
    let bounds = ui.available_rect_before_wrap();
    let editor_id = egui::Id::new("draft_editor").with(file_id);
    if state.read_only { crate::editing::protect_input(ui.ctx(), editor_id, focus); }
    let typing_input = crate::typing_effects::input(ui.ctx(), editor_id, state.composing);
    // Block selection is only meaningful where one galley row is one document
    // line; soft-wrapped and Markdown-synchronised editors keep normal selection.
    let block_allowed = !state.tools.wrap && line_layout.is_none() && !state.split_peer;
    if !block_allowed {
        state.block = None;
        state.block_carets.clear();
        state.caret_active = false;
    }
    // A plain click or context menu leaves multi-caret mode so the caret can
    // move where the user just clicked. Alt+click adds a cursor instead.
    let alt_press = ui.input(|input| input.events.iter().any(|event| matches!(
        event,
        egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: true, modifiers, .. }
            if modifiers.alt
    )));
    if ui.input(|input| {
        input.pointer.button_pressed(egui::PointerButton::Secondary)
            || (input.pointer.button_pressed(egui::PointerButton::Primary) && !alt_press)
    }) {
        state.block = None;
        state.block_carets.clear();
        state.caret_active = false;
    }
    let mut block_command = None;
    if state.block.is_some() || state.caret_active {
        block_command = crate::block_select::take_command(ui);
        if block_command.is_none()
            && (state.caret_active || state.block.is_some_and(crate::block_select::is_caret))
            && let Some(arrow) = crate::block_select::take_arrow(ui)
        {
            crate::block_select::move_carets(text, &mut state.block_carets, arrow);
        }
        if block_command.is_none()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            state.block_input = "\n".into();
            block_command = Some(crate::block_select::Command::Insert);
        }
        if block_command.is_none()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
        {
            state.block_input = "\t".into();
            block_command = Some(crate::block_select::Command::Insert);
        }
        if block_command.is_none()
            && let Some(text) = crate::block_select::take_text(ui)
        {
            state.block_input = text;
            block_command = Some(crate::block_select::Command::Insert);
        }
        if crate::block_select::cancelled(ui) {
            state.block = None;
            state.block_carets.clear();
            state.caret_active = false;
            block_command = None;
        }
    }
    // egui collapses a text selection as soon as any pointer button is
    // pressed on the widget, including the secondary button that opens the
    // context menu. Keep the pre-click selection so the menu can still copy,
    // cut or jump from the text the user actually selected. Clear it when the
    // press started without a selection so a later menu never acts on a stale
    // range.
    if ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Secondary)) {
        let id = egui::Id::new(("editor_menu_selection", file_id));
        let range = egui::TextEdit::load_state(ui.ctx(), editor_id)
            .and_then(|state| state.cursor.char_range())
            .filter(|range| range.primary.index != range.secondary.index)
            .map(|range| {
                (
                    range.primary.index.min(range.secondary.index),
                    range.primary.index.max(range.secondary.index),
                )
            });
        ui.ctx().data_mut(|data| match range {
            Some(range) => {
                data.insert_temp(id, range);
            }
            None => {
                data.remove_temp::<(usize, usize)>(id);
            }
        });
    }
    if ui.is_enabled() {
        if !state.read_only && !state.split_peer {
            crate::ime::focus_on_composition_click(ui, editor_id);
        }
        state.line_ending.remap_enter(
            ui.ctx(),
            editor_id,
            &mut state.composing,
            state.cursor,
            |character| {
                let byte = crate::text_tools::byte_at(text, character);
                let prefix = text[..byte].rsplit('\n').next().unwrap_or_default();
                crate::indentation::inherited(prefix, prefix.len())
            },
        );
    }
    let fold_selection =
        state
            .folds
            .prepare_input(ui, state.pending_selection.is_some(), editor_id);
    if state.pending_selection.is_some() && !fold_selection || !state.folds.has_collapsed() {
        state.fold_scroll_extent = 0.0;
    }
    let folds = state.folds.clone();
    let fold_w = folds.width();
    scroll_style(ui, pal);
    let font = state.document_font(ui);
    let metrics = crate::typography::Spacing::current(ui.ctx()).metrics(ui, &font);
    let gutter_font = state.gutter_font();
    let tools = state.tools.clone();
    if let Some(render) = &tools.workspace {
        render.apply_style(ui);
    }
    let colors = tools.workspace.as_ref().map(|r| r.colors);
    let gutter_bg = gutter_background(colors.map_or(pal.bg_window, |c| c.background));
    let before_layout = (state.split.is_some() || !tools.marks.is_empty() || !tools.bookmarks.is_empty() || tools.current.is_some()).then(|| text.clone());
    let line_count = text.bytes().filter(|&b| b == b'\n').count() + 1;
    // Use the rounded glyph advance from a multi-digit galley, not a single glyph's width.
    let probe = ui.painter().layout_no_wrap(
        "0000000000".to_owned(),
        gutter_font.clone(),
        colors.map_or(pal.text_faint, |c| c.gutter),
    );
    let digit_w = probe
        .rows
        .first()
        .and_then(|row| (row.glyphs.len() >= 2).then(|| row.glyphs[1].pos.x - row.glyphs[0].pos.x))
        .unwrap_or(8.0);
    let number_w = gutter_number_width(line_count, digit_w);
    let gutter_w = number_w + fold_w;
    let gutter = egui::Rect::from_min_max(
        bounds.min,
        egui::pos2(bounds.left() + gutter_w, bounds.bottom()),
    );
    ui.painter().rect_filled(gutter, 0.0, gutter_bg);
    let mut changed = false;
    let mut fold_pointer = false;
    let mut keep_view = false;
    let mut viewport_offset = egui::Vec2::ZERO;
    let mut depth_action = None;
    let mut depth_offset = None;
    let mut minimap_galley: Option<std::sync::Arc<egui::Galley>> = None;
    let salt = ("draft_scroll", file_id);
    let resized = line_layout.is_none() && anchor_line_spacing(ui, file_id, state, metrics.height);
    crate::scroll_motion::begin(ui, salt, resized || state.pending_selection.is_some());
    let mut scroll_area = egui::ScrollArea::both()
        .id_salt(salt)
        .drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .scroll_bar_rect(egui::Rect::from_min_max(
            egui::pos2(gutter.right() + 1.0, bounds.top()),
            bounds.max,
        ))
        .auto_shrink([false, false]);
    if let Some(offset) = scroll_y {
        scroll_area = scroll_area.vertical_scroll_offset(offset);
    }
    let scroll_output = scroll_area
        .show_viewport(ui, |ui, viewport| {
            viewport_offset = viewport.min.to_vec2();
            let origin = ui.cursor().min;
            let viewport_clip = ui.clip_rect();
            let editor_rect = egui::Rect::from_min_size(
                origin + egui::vec2(gutter_w + EDITOR_LEFT_PADDING, 12.0),
                egui::vec2(
                    (viewport.width() - gutter_w - EDITOR_LEFT_PADDING - 12.0).max(24.0),
                    (viewport.height() - 24.0).max(24.0),
                ),
            );
            let editor_id = egui::Id::new("draft_editor").with(file_id);
            let mut layouter = |ui: &egui::Ui, text: &str, width: f32| {
                let mut current_tools = tools.clone();
                if let Some(render) = &mut current_tools.workspace {
                    render.defer_cold_markdown(ui.ctx(), text);
                }
                if let Some(before) = &before_layout
                    && before != text
                {
                    let (removed, inserted) = crate::large_editor::difference(before, text);
                    current_tools.apply_edit(removed, inserted.len());
                }
                let mut job = crate::text_tools::layout(
                    text,
                    font.clone(),
                    pal,
                    // In the split view each logical line must stay one row so
                    // its stretched height lines up with the rendered block.
                    if tools.wrap && line_layout.is_none() {
                        let reserve = if state.minimap_enabled && state.minimap_persistent { crate::minimap::WIDTH } else { 0.0 };
                        (width - if tools.whitespace { 12.0 } else { 0.0 } - reserve).max(24.0)
                    } else { f32::INFINITY },
                    &current_tools,
                );
                if let Some((heights, fonts)) = line_layout {
                    apply_line_heights(&mut job, heights, fonts);
                } else {
                    metrics.apply(&mut job);
                }
                folds.layout(ui.painter().layout_job(job), 0)
            };
            let reveal = state.pending_selection.is_some() && !fold_selection;
            if let Some(range) = state.pending_selection.take() {
                let mut edit = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
                edit.cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(range.start),
                        egui::text::CCursor::new(range.end),
                    )));
                edit.store(ui.ctx(), editor_id);
            }
            let selected_all = select_all_input(ui, editor_id, text);
            if state.split.is_none() && !state.split_peer {
                crate::undo_settings::configure(ui.ctx(), editor_id, text);
            }
            let previous = egui::TextEdit::load_state(ui.ctx(), editor_id)
                .and_then(|edit| edit.cursor.char_range());
            let rule_viewport = egui::Rect::from_min_max(
                egui::pos2(gutter.right() + 1.0, viewport_clip.top()), viewport_clip.max);
            let rule_painter = ui.painter().with_clip_rect(rule_viewport);
            let rule_slot = crate::notebook::slot(&rule_painter, tools.workspace.as_ref());
            let guides = crate::text_tools::indent_guides::reserve(&rule_painter, &tools, pal);
            let editor_output =
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(editor_rect), |ui| {
                    // Keep the gutter frozen during horizontal scrolling.
                    ui.set_clip_rect(ui.clip_rect().intersect(egui::Rect::from_min_max(
                        egui::pos2(gutter.right() + 1.0, bounds.top()),
                        viewport_clip.max,
                    )));
                    let mut preview = crate::ime::Preview::begin(ui.ctx(), editor_id, text);
                    let mut frozen = text.as_str();
                    let mut editable;
                    let buffer: &mut dyn egui::TextBuffer = if state.read_only {
                        &mut frozen
                    } else {
                        editable = crate::line_endings::Buffer(preview.buffer(text));
                        &mut editable
                    };
                    let edit = egui::TextEdit::multiline(buffer)
                        .id(editor_id)
                        .interactive(state.block.is_none() && !state.caret_active)
                        .font(font.clone())
                        .text_color(colors.map_or(pal.text_main, |c| c.text))
                        .frame(false)
                        .margin(egui::Margin::ZERO)
                        .desired_width(editor_rect.width())
                        .min_size(editor_rect.size())
                        .layouter(&mut layouter)
                        .lock_focus(true);
                    let mut output = crate::caret_motion::paint_edit(ui, edit);
                    if state.single_editable_caret() {
                        crate::caret_motion::follow(ui, &output);
                    }
                    preview.finish(ui.ctx(), &mut output);
                    keep_view = select_on_click(ui, &mut output, |index, line| {
                        if line {
                            let byte = byte_of_char(text, index);
                            let span = crate::line_commands::line_span(text, byte..byte);
                            let start = text[..span.start].chars().count();
                            char_selection(start..start + text[span].chars().count())
                        } else {
                            char_selection(word_range(text, index))
                        }
                    }, || layouter(ui, text, editor_rect.width()));
                    output
                });
            // Propagate the full text extent to the scroll area, not just the viewport-sized child.
            let mut output = editor_output.inner;
            // egui's TextEdit starts a linear selection for any mouse button, so
            // a middle drag would also highlight everything between the two
            // points. Collapse its cursor while a block selection is active;
            // the block itself is painted below.
            if let Some(block) = state.block {
                let cursor = output.galley.cursor_from_pos(block.anchor.to_vec2());
                output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor.ccursor)));
                output.state.clone().store(ui.ctx(), editor_id);
            }
            if state.minimap_enabled && minimap_pointer(ui, viewport_clip, file_id, tools.find_open)
                && let Some(saved) = previous
            {
                output.state.cursor.set_char_range(Some(saved));
                output.state.clone().store(ui.ctx(), editor_id);
            }
            if state.minimap_enabled { minimap_galley = Some(output.galley.clone()); }
            crate::notebook::paint_rows(&rule_painter, rule_slot, tools.workspace.as_ref(),
                &output.galley, output.galley_pos, rule_viewport);
            if let Some(guides) = guides {
                guides.paint(&output, text, false);
            }
            // egui collapses a text selection on any pointer press, including
            // the secondary click that opens the context menu. When the user
            // right-clicks inside the selection, restore it so the highlight
            // stays visible while the menu is open and copy/cut still target
            // the text the user picked.
            if ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Secondary))
                && let Some(saved) = previous
                && saved.primary.index != saved.secondary.index
                && let Some(clicked) = output.state.cursor.char_range()
            {
                let start = saved.primary.index.min(saved.secondary.index);
                let end = saved.primary.index.max(saved.secondary.index);
                if start <= clicked.primary.index && clicked.primary.index <= end {
                    output.state.cursor.set_char_range(Some(saved));
                    output.state.clone().store(ui.ctx(), editor_id);
                    ui.ctx().request_repaint();
                }
            }
            paint_unfocused_selection(ui, &mut output);
            state.typing_effects.paint(ui, &output, &typing_input,
                state.block.is_none() && !state.caret_active, rule_viewport.intersect(ui.clip_rect()));
            if let Some(render) = &tools.workspace {
                render.paint_selected_text(ui, &output);
            } else {
                crate::text_tools::paint_selected_text(ui, &output, ui.visuals().selection.stroke.color);
            }
            if block_allowed {
                let text_rect = egui::Rect::from_min_size(output.galley_pos, output.galley.size())
                    .intersect(ui.clip_rect());
                let clamp = |pos: egui::Pos2| egui::pos2(
                    pos.x.clamp(text_rect.left(), text_rect.right()),
                    pos.y.clamp(text_rect.top(), text_rect.bottom()),
                );
                let to_galley = |pos: egui::Pos2| egui::pos2(pos.x - output.galley_pos.x, pos.y - output.galley_pos.y);
                let pointer = ui.input(|input| input.pointer.interact_pos());
                let middle_pressed = ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Middle));
                let middle_down = ui.input(|input| input.pointer.middle_down());
                if alt_press
                    && ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Primary))
                    && let Some(pos) = pointer.filter(|pos| text_rect.contains(*pos))
                {
                    let cursor = output.galley.cursor_from_pos(to_galley(pos).to_vec2());
                    state.block = None;
                    state.caret_active = true;
                    state.block_carets.push(cursor.ccursor.index);
                    state.block_carets.sort_unstable();
                    state.block_carets.dedup();
                    output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor.ccursor)));
                    output.state.clone().store(ui.ctx(), editor_id);
                } else if middle_pressed
                    && let Some(pos) = pointer.filter(|pos| text_rect.contains(*pos))
                {
                    let at = to_galley(pos);
                    state.block = Some(crate::block_select::Block { anchor: at, current: at });
                    state.caret_active = false;
                    state.selection = None;
                    state.anchor = None;
                } else if middle_down
                    && let Some(block) = state.block.as_mut()
                    && let Some(pos) = pointer
                {
                    block.current = to_galley(clamp(pos));
                }
                #[cfg(test)]
                ui.ctx().data_mut(|data| data.insert_temp(
                    egui::Id::new(("block_geometry", file_id)),
                    (output.galley_pos, output.galley.rows.iter()
                        .map(|row| (row.rect.top(), row.glyphs.iter().map(|glyph| glyph.pos.x).collect::<Vec<_>>()))
                        .collect::<Vec<_>>()),
                ));
                // Dragging past the visible edge keeps extending the block by
                // scrolling the viewport instead of clamping at the edge.
                if middle_down
                    && let Some(pos) = pointer
                {
                    let edge = 24.0;
                    let speed = 18.0;
                    let dy = if pos.y < text_rect.top() + edge {
                        ((text_rect.top() + edge - pos.y).min(edge) / edge) * speed
                    } else if pos.y > text_rect.bottom() - edge {
                        -(((pos.y - (text_rect.bottom() - edge)).min(edge) / edge) * speed)
                    } else { 0.0 };
                    if dy != 0.0 {
                        ui.scroll_with_delta(egui::vec2(0.0, dy));
                        ui.ctx().request_repaint();
                    }
                }
                if let Some(block) = state.block {
                    let thin = crate::block_select::is_caret(block);
                    let carets = crate::block_select::caret_positions_for(&output.galley, block, 0);
                    if middle_down || state.block_carets.is_empty() {
                        state.block_carets = carets.clone();
                    }
                    if !thin {
                        crate::block_select::paint(ui, output.galley_pos, &output.galley, block,
                            crate::block_select::selection_fill(ui));
                    }
                    crate::block_select::paint_carets(ui, output.galley_pos, &output.galley,
                        &state.block_carets, 0, ui.visuals().text_cursor.stroke.color);
                    if let Some(command) = block_command {
                        state.block_edits = crate::block_select::edits_for(text, &output.galley, block,
                            &state.block_carets, 0, command);
                        state.block_action = Some(command);
                    }
                } else if state.caret_active {
                    if let Some(&caret) = state.block_carets.first() {
                        output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                            egui::text::CCursor::new(caret))));
                        output.state.clone().store(ui.ctx(), editor_id);
                    }
                    crate::block_select::paint_carets(ui, output.galley_pos, &output.galley,
                        &state.block_carets, 0, ui.visuals().text_cursor.stroke.color);
                    if let Some(command) = block_command {
                        state.block_edits = crate::block_select::edits_for_carets(
                            text, &state.block_carets, command);
                        state.block_action = Some(command);
                    }
                }
            }
            // Reserve the full tail from the outset, independent of hover or
            // animation. Short documents still fit without a horizontal bar.
            let minimap_tail = if state.minimap_enabled && !tools.wrap { crate::minimap::WIDTH } else { 0.0 };
            ui.set_min_width(gutter_w + EDITOR_LEFT_PADDING + output.galley.size().x
                + if tools.whitespace { 24.0 } else { 12.0 } + minimap_tail);
            if focus {
                output.response.request_focus();
            }
            changed |= output.response.changed();
            state.cursor = output.state.cursor.char_range();
            keep_view |= selected_all && !changed && previous == state.cursor;
            keep_view |= pointer_press(&output.response) && !changed && !reveal;
            keep_view |= !reveal && keep_native_selection(ui, &output, previous);
            if !state.split_peer { state.tools.handle_marker(ui, &output, text, 0); }
            if !state.multi.active() { crate::editing::highlight(&rule_painter, &output, pal.accent); }
            if !fold_selection && !keep_view { reveal_cursor(ui, &output, previous, gutter_w, reveal); }
            if tools.whitespace {
                crate::text_tools::paint_whitespace(ui, &output.galley, output.galley_pos, pal, "");
            }
            if state.multi.active() {
                state.multi.paint(&rule_painter, &output, colors.map_or(pal.accent, |c| c.cursor), |i| i);
            } else if tools.highlight_selection && state.block.is_none() && !state.caret_active {
                crate::text_tools::selection_matches::paint(
                    &rule_painter, &output, colors.map_or(pal.accent, |c| c.cursor), None, &[]);
            }
            folds.paint_summaries(ui, &output.galley, output.galley_pos, 0, pal);
            let mut logical = 0;
            let row_lines: Vec<_> = output
                .galley
                .rows
                .iter()
                .map(|row| {
                    let line = logical;
                    if row.ends_with_newline {
                        logical += 1;
                    }
                    line
                })
                .collect();
            let last_line = line_count - 1;
            if let Some((start, end)) = state.selection {
                state.selection = Some((start.min(last_line), end.min(last_line)));
            }
            if output.response.clicked() || changed || selected_all || reveal || state.cursor != previous {
                state.clear_line_selection();
            }

            let number_gutter = egui::Rect::from_min_max(
                gutter.min,
                egui::pos2(gutter.left() + number_w, gutter.bottom()),
            );
            let gutter_clip = number_gutter.intersect(ui.clip_rect());
            let response = ui.interact(
                gutter_clip,
                egui::Id::new("editor_gutter").with(file_id),
                egui::Sense::click_and_drag(),
            );
            let pointer_line = response.interact_pointer_pos().map(|p| {
                output
                    .galley
                    .rows
                    .partition_point(|row| output.galley_pos.y + row.rect.bottom() <= p.y)
                    .min(row_lines.len() - 1)
            });
            let pointer_line = pointer_line.map(|row| row_lines[row]);
            let start_line = if response.drag_started() {
                ui.input(|i| i.pointer.press_origin())
                    .map(|p| {
                        output
                            .galley
                            .rows
                            .partition_point(|row| output.galley_pos.y + row.rect.bottom() <= p.y)
                            .min(row_lines.len() - 1)
                    })
                    .map(|row| row_lines[row])
            } else {
                pointer_line
            };
            let bookmark = crate::editing::gutter_click(&response);
            keep_view |= pointer_press(&response);
            if let Some(lines) = state.gutter_selection(&response, start_line, pointer_line, bookmark) {
                let bytes = line_bytes(text, lines);
                let start = text[..bytes.start].chars().count();
                let cursor = state.select_lines(start, start + text[bytes].chars().count());
                output.state.cursor.set_char_range(Some(cursor));
                output.state.clone().store(ui.ctx(), editor_id);
                output.response.request_focus();
                keep_view = true;
            }
            state.cursor_line = state.cursor.map_or(0, |c| {
                text.chars().take(c.primary.index).filter(|&c| c == '\n').count()
            });

            let painter = ui.painter().with_clip_rect(gutter_clip);
            let line_box = native_row_height(ui, &font);
            let top_aligned = line_layout.is_some();
            let mut starts = std::iter::once(0).chain(text.match_indices('\n').map(|(p,_)|p+1)).peekable();
            for (row_index, row) in output.galley.rows.iter().enumerate() {
                let line = row_lines[row_index];
                let first = row_index == 0 || row_lines[row_index-1] != line;
                let line_range = if first && (bookmark || !tools.bookmarks.is_empty()) {
                    starts.next().map(|a|a..starts.peek().copied().unwrap_or(text.len()+1))
                } else {None};
                if folds.hidden(line) {
                    continue;
                }
                let row_rect = egui::Rect::from_min_max(
                    egui::pos2(gutter.left(), output.galley_pos.y + row.rect.top()),
                    egui::pos2(
                        number_gutter.right(),
                        output.galley_pos.y + row.rect.bottom(),
                    ),
                );
                if !row_rect.intersects(gutter_clip) {
                    continue;
                }
                let selected = state
                    .selection
                    .is_some_and(|(start, end)| start <= line && line <= end);
                if selected {
                    painter.rect_filled(
                        row_rect,
                        0.0,
                        colors.map_or(pal.accent.gamma_multiply(0.25), |c| c.selection),
                    );
                }
                let modified = state.changes.is_marked(line);
                if modified && !selected {
                    painter.rect_filled(row_rect, 0.0, pal.accent.gamma_multiply(0.10));
                    painter.line_segment(
                        [row_rect.left_top(), row_rect.left_bottom()],
                        Stroke::new(2.0_f32, pal.accent),
                    );
                }
                // Painted numbers are never part of a selectable text widget.
                if first {
                    if let Some(bytes) = line_range {
                        crate::editing::bookmark_row(&mut state.tools.bookmarks, bytes, bookmark && pointer_line == Some(line), &painter, row_rect, pal.accent);
                    }
                    paint_line_number(
                        &painter,
                        egui::pos2(
                            number_gutter.right() - GUTTER_NUMBER_GAP,
                            gutter_number_center(
                                row_rect,
                                // Enlarged source fonts must move the number to
                                // the center of the glyphs, not the body font.
                                row.glyphs
                                    .iter()
                                    .map(|glyph| glyph.font_height)
                                    .fold(0.0_f32, f32::max)
                                    .max(line_box),
                                top_aligned,
                            ),
                        ),
                        line + 1,
                        &gutter_font,
                        if selected || modified {
                            pal.accent
                        } else {
                            colors.map_or(pal.text_faint, |c| c.gutter)
                        },
                        (!top_aligned).then_some(metrics.height),
                    );
                }
            }

            if fold_w > 0.0 {
                let lane = egui::Rect::from_min_max(
                    egui::pos2(number_gutter.right(), gutter.top()),
                    gutter.max,
                );
                ui.painter()
                    .rect_filled(lane, 0.0, gutter_bg);
                for block in folds.blocks.iter() {
                    if folds.hidden(block.start) {
                        continue;
                    }
                    let Some((row_index, _)) = row_lines
                        .iter()
                        .enumerate()
                        .find(|(_, line)| **line == block.start)
                    else {
                        continue;
                    };
                    let row = &output.galley.rows[row_index];
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(lane.left(), output.galley_pos.y + row.rect.top()),
                        egui::pos2(lane.right(), output.galley_pos.y + row.rect.bottom()),
                    );
                    let menu_rect = egui::Rect::from_min_max(
                        egui::pos2(number_gutter.left(), rect.top()), rect.max);
                    if menu_rect.intersects(ui.clip_rect()) {
                        fold_pointer |= ui.input(|i| i.pointer.interact_pos().is_some_and(|p| menu_rect.contains(p))
                            && (i.pointer.secondary_down() || i.pointer.button_released(egui::PointerButton::Secondary)));
                        if crate::json_plugin::depth_menu(menu_rect, file_id, block.start,
                            folds.collapsed(block.start), t.encoding_binary == "二进制", &response) {
                            depth_action = Some((block.start, row_index));
                        }
                    }
                    fold_pointer |= rect.intersects(lane.intersect(ui.clip_rect())) && ui.input(|input| {
                        input.pointer.interact_pos().is_some_and(|pos| rect.contains(pos))
                            && (input.pointer.any_down() || input.pointer.any_released())
                    });
                    if rect.intersects(lane.intersect(ui.clip_rect()))
                        && crate::json_plugin::fold_button(
                            ui,
                            rect,
                            file_id,
                            block.start,
                            folds.collapsed(block.start),
                            pal,
                        )
                    {
                        state.folds.toggle(block.start);
                        log::info!(target: "litetext::fold", "Toggle node: tab_id={file_id}; line={}; collapsed={}", block.start + 1, state.folds.collapsed(block.start));
                        state.fold_scroll_extent = viewport.bottom();
                        let start = text
                            .split_inclusive('\n')
                            .take(block.start)
                            .map(|l| l.chars().count())
                            .sum::<usize>();
                        state.pending_selection = Some(start..start);
                        state.clear_line_selection();
                        ui.ctx().request_repaint();
                    }
                }
            }

            let mut menu_select_all = false;
            if !folds.enabled { response.context_menu(|menu| {
                let selection = state.selection.unwrap_or((0, 0));
                let label = if selection.0 == selection.1 {
                    t.copy_line
                } else {
                    t.copy_lines
                };
                line_menu_style(menu, t.select_all, t.clear_content);
                let copied = || if state.anchor.is_some() {
                    text[line_bytes(text, selection.0..selection.1 + 1)].to_owned()
                } else {
                    line_content(text, selection.0).to_owned()
                };
                if line_menu_button(menu, label).clicked() {
                    menu.ctx().copy_text(copied());
                    menu.close_menu();
                }
                let cut = !state.read_only && line_menu_button(menu, t.cut).clicked();
                if cut {
                    menu.ctx().copy_text(copied());
                }
                if !state.read_only && line_menu_button(menu, t.paste).clicked() {
                    // Ask the platform for the clipboard contents and deliver
                    // them as a paste event to the (re-focused) editor.
                    menu.ctx().memory_mut(|memory| memory.request_focus(editor_id));
                    menu.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    menu.close_menu();
                }
                if line_menu_button(menu, t.select_all).clicked() {
                    menu_select_all = true;
                    menu.close_menu();
                }
                menu.separator();
                let clear = !state.read_only && line_menu_button(menu, t.clear_content).clicked();
                if cut || clear {
                    let before = text.clone();
                    let cursor = output.state.cursor.char_range().unwrap_or_default();
                    let mut undoer = output.state.undoer();
                    undoer.add_undo(&(cursor, before.clone()));
                    let index = clear_lines(text, selection);
                    let cursor = egui::text::CCursorRange::one(egui::text::CCursor::new(index));
                    output.state.cursor.set_char_range(Some(cursor));
                    undoer.add_undo(&(cursor, text.clone()));
                    output.state.set_undoer(undoer);
                    output.state.clone().store(menu.ctx(), editor_id);
                    state.cursor = Some(cursor);
                    state.clear_line_selection();
                    changed |= *text != before;
                    menu.close_menu();
                }
            }); }
            output.response.context_menu(|menu| {
                let bytes = menu
                    .ctx()
                    .data(|data| {
                        data.get_temp::<(usize, usize)>(egui::Id::new((
                            "editor_menu_selection",
                            file_id,
                        )))
                    })
                    .and_then(|(start, end)| selection_bytes(text, start, end))
                    .or_else(|| selected_bytes(text, output.state.cursor.char_range()));
                let label = if bytes.is_some() {
                    t.copy_lines
                } else {
                    t.copy_line
                };
                line_menu_style(menu, t.select_all, t.cut);
                if line_menu_button(menu, label).clicked() {
                    let copied = bytes
                        .as_ref()
                        .map(|range| text[range.clone()].to_owned())
                        .unwrap_or_else(|| {
                            line_content(text, state.cursor_line).to_owned()
                        });
                    menu.ctx().copy_text(copied);
                    menu.close_menu();
                }
                if !state.read_only && line_menu_button(menu, t.cut).clicked() {
                    let before = text.clone();
                    let cursor = output.state.cursor.char_range().unwrap_or_default();
                    let mut undoer = output.state.undoer();
                    undoer.add_undo(&(cursor, before.clone()));
                    let (index, copied) = if let Some(range) = &bytes {
                        let index = text[..range.start].chars().count();
                        let copied = text[range.clone()].to_owned();
                        text.replace_range(range.clone(), "");
                        (index, copied)
                    } else {
                        let line = (state.cursor_line, state.cursor_line);
                        (clear_lines(text, line), line_content(&before, line.0).to_owned())
                    };
                    menu.ctx().copy_text(copied);
                    let cursor = egui::text::CCursorRange::one(
                        egui::text::CCursor::new(index),
                    );
                    output.state.cursor.set_char_range(Some(cursor));
                    undoer.add_undo(&(cursor, text.clone()));
                    output.state.set_undoer(undoer);
                    output.state.clone().store(menu.ctx(), editor_id);
                    state.cursor = Some(cursor);
                    state.clear_line_selection();
                    changed = true;
                    menu.close_menu();
                }
                if !state.read_only && line_menu_button(menu, t.paste).clicked() {
                    menu.ctx().memory_mut(|memory| memory.request_focus(editor_id));
                    menu.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    menu.close_menu();
                }
                if line_menu_button(menu, t.select_all).clicked() {
                    menu_select_all = true;
                    menu.close_menu();
                }
                menu.separator();
                if !state.read_only && let Some(stamp) = crate::insert_time::submenu(menu, t.insert_time, t.unix_timestamp) {
                    // Insert the local time at the caret, replacing any
                    // selection, as one undoable edit. The menu holds focus,
                    // so hand it back for the caret to be painted.
                    let before = text.clone();
                    let cursor = output.state.cursor.char_range().unwrap_or_default();
                    let mut undoer = output.state.undoer();
                    undoer.add_undo(&(cursor, before.clone()));
                    let start = cursor.primary.index.min(cursor.secondary.index);
                    let end = cursor.primary.index.max(cursor.secondary.index);
                    let start_byte = crate::markdown::char_to_byte(text, start);
                    let end_byte = crate::markdown::char_to_byte(text, end);
                    text.replace_range(start_byte..end_byte, &stamp);
                    let after = egui::text::CCursorRange::one(egui::text::CCursor::new(
                        start + stamp.chars().count(),
                    ));
                    output.state.cursor.set_char_range(Some(after));
                    undoer.add_undo(&(after, text.clone()));
                    output.state.set_undoer(undoer);
                    output.state.clone().store(menu.ctx(), editor_id);
                    state.cursor = Some(after);
                    state.clear_line_selection();
                    menu.ctx().memory_mut(|memory| memory.request_focus(editor_id));
                    changed = true;
                    menu.close_menu();
                }
                if !state.read_only && line_layout.is_none() && !text.is_empty()
                    && let Some(action) = crate::plugin_menu::submenu(menu, file_id, true, t.plugins == "插件") {
                    state.context_plugin = Some(action);
                    state.cursor = output.state.cursor.char_range();
                    menu.close_menu();
                }
                let jump_range = bytes.clone().or_else(|| {
                    let cursor = output.state.cursor.char_range()?;
                    (cursor.primary.index == cursor.secondary.index)
                        .then(|| word_bytes_at(text, cursor.primary.index))
                        .flatten()
                });
                let next_jump = jump_range
                    .as_ref()
                    .and_then(|range| next_occurrence(text, &text[range.clone()], range.clone()));
                let jump = menu.add_enabled(
                    next_jump.is_some(),
                    egui::Button::new(egui::RichText::new(t.jump_next).size(13.0))
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                if jump.clicked() && let Some(next) = next_jump {
                    // Move the selection to the next hit and reveal it without
                    // opening the find bar; wrapping keeps this usable as a
                    // symbol-usage jump. Without a selection the word under
                    // the right-clicked caret is the needle. The context menu
                    // holds focus, so hand it back to the editor or the caret
                    // would not be painted at the end of the new match.
                    menu.ctx().memory_mut(|memory| memory.request_focus(editor_id));
                    // Store the range immediately as well: the widget may have
                    // stored a collapsed cursor earlier in this frame, and the
                    // caret must be drawn at the end of the new match on the
                    // first frame after the menu closes.
                    let mut edit = output.state.clone();
                    edit.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(next.start),
                        egui::text::CCursor::new(next.end),
                    )));
                    let cursor = edit.cursor.char_range();
                    edit.store(menu.ctx(), editor_id);
                    state.clear_line_selection();
                    state.cursor = cursor;
                    state.pending_selection = Some(next);
                    menu.ctx().request_repaint();
                    menu.close_menu();
                }
            });
            if menu_select_all {
                keep_view = true;
                state.clear_line_selection();
                state.cursor = Some(char_selection(0..text.chars().count()));
                state.cursor_line = line_count - 1;
                output.state.cursor.set_char_range(state.cursor);
                output.state.clone().store(ui.ctx(), editor_id);
                output.response.request_focus();
            }
            if let Some((line, row_index)) = depth_action {
                state.folds.toggle_depth(line);
                log::info!(target: "litetext::fold", "Toggle depth: tab_id={file_id}; line={}; collapsed={}", line + 1, state.folds.collapsed(line));
                // Re-layout once, then compensate for same-depth blocks above
                // the clicked header. Numeric offset alone cannot anchor it.
                let galley = ui.fonts(|fonts| fonts.layout_job((*output.galley.job).clone()));
                let galley = state.folds.layout(galley, 0);
                let delta = galley.rows[row_index].rect.top() - output.galley.rows[row_index].rect.top();
                let height = galley.size().y + if line_layout.is_none() {
                    12.0 + viewport.height() * 0.5
                } else { 24.0 };
                let offset = depth_scroll_offset(viewport, delta, height);
                depth_offset = Some(offset);
                // Batch folding may remove most of the document, including
                // nodes above this header. Keep the real document origin and
                // scrollbar range instead of manufacturing scrollable space.
                state.fold_scroll_extent = 0.0;
                let start = text.split_inclusive('\n').take(line).map(|l| l.chars().count()).sum();
                state.pending_selection = Some(start..start);
                ui.ctx().request_repaint();
            }
            ui.set_min_height(state.fold_scroll_extent);
            if line_layout.is_none() {
                // Use the real folded/wrapped galley, not the viewport-sized
                // TextEdit response: short and empty documents must not overflow.
                // Split view keeps its shared source/preview extent unchanged.
                ui.expand_to_include_rect(egui::Rect::from_min_size(origin, egui::vec2(
                    0.0, output.galley.size().y + 12.0 + viewport.height() * 0.5,
                )));
            }
        });
    crate::scroll_motion::finish(ui, &scroll_output);
    let mut scroll_output = finish_scroll(
        ui.ctx(),
        scroll_output,
        depth_offset.or((fold_pointer || fold_selection).then_some(viewport_offset)),
        keep_view.then_some(viewport_offset),
    );
    if state.minimap_enabled
        && let Some(galley) = minimap_galley
    {
        let cache_key = egui::Id::new(("text_minimap_layout", file_id));
        let layout_key = (
            std::sync::Arc::as_ptr(&galley) as usize,
            galley.size().x.to_bits(),
            galley.size().y.to_bits(),
        );
        if changed
            || ui
                .ctx()
                .data(|d| d.get_temp::<(usize, u32, u32)>(cache_key))
                != Some(layout_key)
        {
            state.minimap.invalidate();
            ui.ctx().data_mut(|d| d.insert_temp(cache_key, layout_key));
        }
        let viewport = scroll_output.inner_rect;
        let mut rect = egui::Rect::from_min_max(
            egui::pos2(
                (viewport.right() - crate::minimap::WIDTH).max(gutter.right() + 8.0),
                viewport.top(),
            ),
            viewport.max,
        );
        if let Some(find) = ui
            .ctx()
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("find_overlay_rect", file_id))))
            .filter(|_| tools.find_open)
            && rect.intersects(find)
        {
            rect.min.y = rect.min.y.max(find.bottom() + 4.0);
        }
        let rows_key = (
            galley.rows.len(),
            state.folds.generation,
            galley.size().y.to_bits(),
        );
        if state.minimap_rows_key != Some(rows_key) {
            state.minimap_rows = galley
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.rect.height() >= 1.0)
                .map(|(index, _)| index)
                .collect();
            state.minimap_rows_key = Some(rows_key);
        }
        state.minimap.scrollbar = crate::minimap::vertical_scrollbar(ui, &scroll_output);
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new(("text_minimap", file_id)).with("persistent"),
                state.minimap_persistent,
            )
        });
        if let Some(y) = state.minimap.show(
            ui,
            egui::Id::new(("text_minimap", file_id)),
            rect,
            state.minimap_rows.len(),
            scroll_output.state.offset.y,
            scroll_output.content_size.y,
            viewport.height(),
            pal,
            |index| {
                let row = &galley.rows[state.minimap_rows[index]];
                crate::minimap::MiniLine::from_glyphs(row, &galley.job, pal.text_main)
            },
        ) {
            // Preserve scrollbar visibility/interaction while navigating: a
            // fresh State makes the actual bar disappear during a held drag.
            scroll_output.state.offset = egui::vec2(viewport_offset.x, y);
            scroll_output.state.store(ui.ctx(), scroll_output.id);
            ui.ctx().request_repaint();
        }
    }
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            egui::Id::new(("editor_scroll_y", file_id)),
            scroll_output.state.offset.y,
        )
    });
    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            egui::Id::new(("editor_scroll_geometry", file_id)),
            (
                scroll_output.id,
                scroll_output.state.offset,
                scroll_output.inner_rect,
            ),
        )
    });
    #[cfg(test)]
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            egui::Id::new(("editor_content_geometry", file_id)),
            (gutter, scroll_output.content_size),
        )
    });
    #[cfg(not(test))]
    let _ = scroll_output;
    state.selected_characters = if state.multi.active() {
        state.multi.selected_characters()
    } else {
        state
            .cursor
            .map_or(0, |c| c.primary.index.abs_diff(c.secondary.index))
    };
    if changed && let Some(before) = before_layout {
        let (removed, inserted) = crate::large_editor::difference(&before, text);
        if let Some(split) = &mut state.split {
            split.adjust(before[..removed.start].chars().count(), &before[removed.clone()], &text[inserted.clone()]);
        }
        state.tools.apply_edit(removed, inserted.len());
    }
    ui.painter().line_segment(
        [gutter.right_top(), gutter.right_bottom()],
        Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)),
    );
    changed
}

/// Keep the row crossing the top of each viewport in place when adjusting
/// leading. The 12 points above row zero are fixed padding, not part of a row.
pub(crate) fn anchor_line_spacing(
    ui: &egui::Ui,
    file_id: u64,
    state: &mut EditorState,
    height: f32,
) -> bool {
    let id = ui.make_persistent_id(egui::Id::new(("draft_scroll", file_id)));
    let key = id.with("line_spacing");
    let mode = crate::typography::LineSpacing::current(ui.ctx());
    let (previous, old_height) = ui.ctx().data_mut(|data| {
        let entry = data.get_temp_mut_or(key, (mode, height));
        std::mem::replace(entry, (mode, height))
    });
    if previous == mode || old_height == height || old_height <= 0. {
        return false;
    }
    if let Some(mut scroll) = egui::scroll_area::State::load(ui.ctx(), id) {
        let old = scroll.offset.y;
        if old > 12. {
            scroll.offset.y = 12. + (old - 12.) / old_height * height;
            if state.fold_scroll_extent > 0. {
                state.fold_scroll_extent += scroll.offset.y - old;
            }
            scroll.store(ui.ctx(), id);
        }
    }
    true
}

pub(crate) fn pointer_press(response: &egui::Response) -> bool {
    response.hovered() && response.ctx.input(|i| i.pointer.any_pressed())
}

/// The viewport used for painting precedes the current scroll animation step.
/// Cancel a moving target as well as its offset. Keep the scrollbar's hover,
/// visibility and drag state intact when selection didn't cause any movement.
pub(crate) fn finish_scroll<R>(
    ctx: &egui::Context,
    mut output: egui::scroll_area::ScrollAreaOutput<R>,
    fold_offset: Option<egui::Vec2>,
    selection_offset: Option<egui::Vec2>,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    if let Some(offset) = fold_offset.or(selection_offset.filter(|&p| p != output.state.offset)) {
        output.state = egui::scroll_area::State::default();
        output.state.offset = offset;
        output.state.store(ctx, output.id);
    }
    output
}

/// Split-view rows are stretched to the rendered block height and the source
/// text is top-aligned inside them, so a vertically centered number would sit
/// far below its own line. Keep the number centered on the first text line.
fn gutter_number_center(row: egui::Rect, line_box: f32, top_aligned: bool) -> f32 {
    if top_aligned {
        row.top() + line_box.min(row.height()) * 0.5
    } else {
        row.center().y
    }
}

pub(crate) fn depth_scroll_offset(
    viewport: egui::Rect,
    delta: f32,
    content_height: f32,
) -> egui::Vec2 {
    let max_offset = (content_height - viewport.height()).max(0.0);
    egui::vec2(
        viewport.left(),
        (viewport.top() + delta).clamp(0.0, max_offset),
    )
}

/// Split-view line heights are applied to the syntax-highlighted layout job
/// instead of post-processing the galley: egui then places glyphs, cursors and
/// selections using the stretched rows from the start.
fn apply_line_heights(job: &mut egui::text::LayoutJob, heights: &[f32], fonts: &[f32]) {
    if heights.is_empty() || job.sections.is_empty() {
        return;
    }
    let mut starts = vec![0usize];
    for (index, byte) in job.text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    let line_end = |line: usize| starts.get(line + 1).copied().unwrap_or(job.text.len());
    let mut sections = Vec::with_capacity(job.sections.len());
    for section in job.sections.drain(..) {
        let mut start = section.byte_range.start;
        let mut first = true;
        while start < section.byte_range.end {
            let line = starts
                .partition_point(|offset| *offset <= start)
                .saturating_sub(1);
            let end = section.byte_range.end.min(line_end(line).max(start + 1));
            let mut format = section.format.clone();
            // A new line typed in split view arrives before the next measurement
            // pass; fall back to the editor font height instead of a 1 px row.
            let fallback = (format.font_id.size + 4.0).max(1.0);
            format.line_height = Some(heights.get(line).copied().unwrap_or(fallback).max(1.0));
            // Tall rendered blocks should align the source line at the top of
            // its stretched row instead of sinking to the row baseline.
            format.valign = egui::Align::TOP;
            // Headings and code inherit the rendered block's font size; only
            // the family (monospace) stays that of the source editor.
            if let Some(size) = fonts.get(line).copied().filter(|size| *size > 0.0) {
                format.font_id.size = size;
            }
            sections.push(egui::text::LayoutSection {
                leading_space: if first { section.leading_space } else { 0.0 },
                byte_range: start..end,
                format,
            });
            start = end;
            first = false;
        }
    }
    job.sections = sections;
}

#[cfg(test)]
#[path = "editor_scroll_tail_tests.rs"]
mod scroll_tail_tests;

#[cfg(test)]
mod tests {
    use super::*;

    mod selection;

    #[test]
    fn split_gutter_numbers_follow_the_top_aligned_source_line() {
        let row = egui::Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(40.0, 120.0));
        assert!((gutter_number_center(row, 20.0, true) - 110.0).abs() < 0.01);
        // Ordinary editor rows still center the number vertically.
        assert!((gutter_number_center(row, 20.0, false) - 160.0).abs() < 0.01);
    }

    #[test]
    fn split_line_heights_stretch_layout_rows_before_placement() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut job = egui::text::LayoutJob::simple(
                    "heading\nbody\n".to_owned(),
                    FontId::monospace(14.0),
                    egui::Color32::WHITE,
                    400.0,
                );
                apply_line_heights(&mut job, &[60.0, 22.0, 12.0], &[30.0, 14.0, 14.0]);
                let galley = ui.fonts(|fonts| fonts.layout_job(job));
                assert!(
                    galley.rows[0].rect.height() >= 59.0,
                    "{:?}",
                    galley.rows[0].rect
                );
                assert!(
                    galley.rows[1].rect.height() >= 21.0,
                    "{:?}",
                    galley.rows[1].rect
                );
                assert!(galley.rows[0].rect.bottom() <= galley.rows[1].rect.top() + 0.5);
                // The heading row must also carry bigger glyphs, not just a
                // taller empty row above body-sized text.
                let heading = galley.rows[0]
                    .glyphs
                    .iter()
                    .map(|glyph| glyph.font_height)
                    .fold(0.0_f32, f32::max);
                let body = galley.rows[1]
                    .glyphs
                    .iter()
                    .map(|glyph| glyph.font_height)
                    .fold(0.0_f32, f32::max);
                assert!(heading > body * 1.5, "heading {heading}, body {body}");
            });
        });
    }

    #[test]
    fn scrollbars_only_take_space_in_directions_with_overflow() {
        let viewport = |text: &str| {
            let mut h = Harness::new(text);
            h.ctx.style_mut(|s| s.animation_time = 0.0);
            for _ in 0..5 {
                h.run(vec![]);
            }
            h.ctx
                .data(|d| {
                    d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                        "editor_scroll_geometry",
                        1u64,
                    )))
                })
                .unwrap()
                .2
        };
        let fitting = viewport("hello");
        let vertical = viewport(&"short\n".repeat(100));
        let horizontal = viewport(&"long ".repeat(500));
        let both = viewport(&format!("{}\n", "long ".repeat(500)).repeat(100));
        assert!((fitting.bottom() - 600.0).abs() < 1.0, "{fitting:?}");
        assert!((fitting.right() - 800.0).abs() < 1.0, "{fitting:?}");
        assert!(vertical.right() < fitting.right());
        assert!((vertical.bottom() - fitting.bottom()).abs() < 1.0);
        assert!(horizontal.bottom() < fitting.bottom());
        assert!((horizontal.right() - fitting.right()).abs() < 1.0);
        assert!(both.right() < fitting.right() && both.bottom() < fitting.bottom());
    }

    #[test]
    fn menu_select_all_keeps_scrolled_viewport_for_regular_and_large_documents() {
        for large in [false, true] {
            for gutter_menu in [false, true] {
                let source = "alpha beta gamma\n".repeat(if large { 20_000 } else { 300 });
                let mut h = Harness::new(&source);
                h.run(vec![]);
                let geometry = egui::Id::new(("editor_scroll_geometry", 1u64));
                let (id, _, _) = h.ctx.data(|d| d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(geometry)).unwrap();
                let mut scroll = egui::scroll_area::State::load(&h.ctx, id).unwrap();
                scroll.offset.y = 1200.0;
                scroll.store(&h.ctx, id);
                for _ in 0..10 { h.run(vec![]); }
                let menu = if gutter_menu { h.open_menu(75) }
                    else { h.open_body(egui::pos2(150.0, 150.0)) };
                let before = egui::scroll_area::State::load(&h.ctx, id).unwrap().offset;
                h.click_menu(menu, crate::tr(h.lang).select_all);
                for _ in 0..10 { h.run(vec![]); }
                let after = egui::scroll_area::State::load(&h.ctx, id).unwrap().offset;
                assert!((after - before).length() < 0.5,
                    "menu select-all moved viewport: large={large}, gutter={gutter_menu}, before={before:?}, after={after:?}");
                let cursor = h.state.cursor.unwrap_or_default();
                assert_eq!(cursor.primary.index.max(cursor.secondary.index), source.chars().count());
                assert_eq!(cursor.primary.index.min(cursor.secondary.index), 0);
            }
        }
    }

    #[test]
    fn scrollbars_stay_muted_and_neutral_in_both_themes() {
        for pal in [&crate::DARK, &crate::LIGHT] {
            let ctx = egui::Context::default();
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    scroll_style(ui, pal);
                    let v = ui.visuals();
                    assert_eq!(
                        v.widgets.inactive.fg_stroke.color,
                        pal.text_faint.gamma_multiply(0.45)
                    );
                    assert_eq!(
                        v.widgets.hovered.fg_stroke.color,
                        pal.text_faint.gamma_multiply(0.65)
                    );
                    assert_eq!(
                        v.widgets.active.fg_stroke.color,
                        pal.text_faint.gamma_multiply(0.85)
                    );
                    assert!(!ui.spacing().scroll.floating);
                });
            });
        }
    }

    #[test]
    fn deep_jsonl_rows_align_and_scrollbar_thumb_tracks_progress_at_all_scales() {
        for large in [false, true] {
            for ppp in [1.0, 1.25, 2.0] {
                let original = (0..1000)
                    .map(|i| {
                        format!(
                            "{{\"row\":{i},\"中文🙂\":\"{}\"}}\n",
                            "x".repeat(if large { 300 } else { 12 })
                        )
                    })
                    .collect::<String>();
                let mut h = Harness::new(&original);
                crate::setup_fonts(&h.ctx);
                h.ctx.set_pixels_per_point(ppp);
                h.ctx.style_mut(|s| s.animation_time = 0.0);
                for size in [13.5, 10.0, 32.0, 13.5] {
                    h.state.font_size = size;
                    for _ in 0..3 {
                        h.run(vec![]);
                    }
                    let mut thumb_tops = Vec::new();
                    for fraction in [0.0_f32, 0.5, 0.95] {
                        h.ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("test_scroll_fraction"), fraction)
                        });
                        let output = h.run(vec![]);
                        let document = output
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                egui::Shape::Text(t) if t.galley.text().contains("\"row\"") => {
                                    Some(t)
                                }
                                _ => None,
                            })
                            .unwrap();
                        // The paint pass may only carry a slice of the rows;
                        // the shared layout job still holds the full source.
                        let base = document.galley.rows[0]
                            .text()
                            .split("\"row\":")
                            .nth(1)
                            .unwrap()
                            .split(',')
                            .next()
                            .unwrap()
                            .parse::<usize>()
                            .unwrap();
                        let mut checked = 0;
                        for shape in &output.shapes {
                            if let egui::Shape::Text(number) = &shape.shape
                                && let Ok(line) = number.galley.text().parse::<usize>()
                                && number.pos.y > 20.0
                                && number.pos.y < 550.0
                            {
                                let row = &document.galley.rows[line - 1 - base];
                                assert!(
                                    row.text().starts_with(&format!("{{\"row\":{},", line - 1))
                                );
                                let expected = document.pos.y + row.rect.center().y;
                                let actual = number.pos.y + number.galley.rows[0].rect.center().y;
                                assert_eq!(
                                    number.galley.job.sections[0].format.font_id.size,
                                    size - 1.0
                                );
                                assert_eq!(
                                    document.galley.job.sections[0].format.font_id.size,
                                    size
                                );
                                let right_gap =
                                    document.pos.x - (number.pos.x + number.galley.size().x);
                                assert!(
                                    number.pos.x + 1.0 / ppp >= right_gap,
                                    "left padding must balance document gap: large={large}, size={size}, line={line}, left={}, right={right_gap}",
                                    number.pos.x
                                );
                                assert!(
                                    (actual - expected).abs() < 1.1 / ppp,
                                    "large={large}, ppp={ppp}, size={size}, line={line}: {actual} != {expected}"
                                );
                                checked += 1;
                            }
                        }
                        assert!(checked > 5);
                        let thumb = output
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                egui::Shape::Rect(r)
                                    if r.fill == crate::DARK.text_faint.gamma_multiply(0.45)
                                        && r.rect.width() <= 11.0
                                        && r.rect.right() > 780.0
                                        && r.rect.height() > 10.0 =>
                                {
                                    Some(r.rect)
                                }
                                _ => None,
                            })
                            .expect("Visible muted vertical scrollbar thumb");
                        thumb_tops.push(thumb.top());
                        if large {
                            assert!(h.state.large.laid_out_bytes < 64 * 1024);
                        }
                    }
                    assert!(
                        thumb_tops[0] < thumb_tops[1] && thumb_tops[1] < thumb_tops[2],
                        "large={large} ppp={ppp} size={size}: {thumb_tops:?}"
                    );
                }
                assert_eq!(h.text, original);
            }
        }
    }

    #[test]
    fn cursor_line_uses_logical_unicode_lines_in_both_editors() {
        for large in [false, true] {
            let text = format!(
                "中文🙂\r\n{}\nlast{}",
                "longword".repeat(200),
                if large {
                    "\npadding".repeat(40000)
                } else {
                    String::new()
                }
            );
            let mut h = Harness::new(&text);
            h.state.tools.wrap = true;
            let at = text[..text.find("last").unwrap()].chars().count();
            h.state.pending_selection = Some(at..at);
            h.run(vec![]);
            assert_eq!(h.state.cursor_line, 2);
            assert_eq!(h.state.selected_characters, 0);
            h.state.pending_selection = Some(at..at + 4);
            h.run(vec![]);
            assert_eq!(h.state.selected_characters, 4);
            assert_eq!(h.text, text);
        }
    }

    #[test]
    fn deep_pending_cursor_reveals_the_requested_large_document_line() {
        let text = (0..1000)
            .map(|i| format!("row {i}: {}\n", "中文".repeat(100)))
            .collect::<String>();
        let mut h = Harness::new(&text);
        let at = text[..text.find("row 990:").unwrap()].chars().count();
        h.state.pending_selection = Some(at..at);
        for _ in 0..30 {
            h.run(vec![]);
        }
        let output = h.run(vec![]);
        let row = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "991" => Some(t.pos.y),
                _ => None,
            })
            .expect("Requested deep line number should be rendered");
        assert!((0.0..580.0).contains(&row));
        assert_eq!(h.state.cursor_line, 990);
        assert!(h.state.large.laid_out_bytes < 64 * 1024);
        assert_eq!(h.text, text);
    }

    #[test]
    fn unicode_words_stop_at_ascii_and_chinese_punctuation() {
        let text = r#"{"message":"中文内容,English_word42！测试。"}"#;
        for expected in ["中文内容", "English_word42", "测试", ",", "！", "。", "\""] {
            let start = text[..text.find(expected).unwrap()].chars().count();
            for offset in 0..expected.chars().count() {
                let range = word_range(text, start + offset);
                assert_eq!(
                    text.chars()
                        .skip(range.start)
                        .take(range.len())
                        .collect::<String>(),
                    expected
                );
            }
        }
        assert_eq!(word_range("", 0), 0..0);
        assert_eq!(word_range("中文", 2), 2..2);
        for (text, index, expected) in [
            ("中文English", 1, "中文"),
            ("中文English", 3, "English"),
            ("甲\r\n乙", 0, "甲"),
            ("甲\r\n乙", 3, "乙"),
            ("café!", 2, "café"),
            ("𠀀中文,", 0, "𠀀中文"),
        ] {
            let range = word_range(text, index);
            assert_eq!(
                text.chars()
                    .skip(range.start)
                    .take(range.len())
                    .collect::<String>(),
                expected
            );
        }
    }

    #[test]
    fn real_double_click_selects_and_copies_words_in_both_editors() {
        let sample = r#"{"msg":"中文内容,English_word42！测试。"}"#;
        for (large, wrap) in [(false, false), (false, true), (true, false), (true, true)] {
            for (expected, offset) in [
                ("中文内容", 0),
                ("中文内容", 3),
                ("English_word42", 4),
                ("测试", 1),
                (",", 0),
            ] {
                let prefix = if large {
                    "padding\n".repeat(20)
                } else {
                    String::new()
                };
                let suffix = if large {
                    "\npadding".repeat(40000)
                } else {
                    "\nend".into()
                };
                let original = format!("{prefix}{sample}{suffix}");
                let mut harness = Harness::new(&original);
                harness.state.tools.wrap = wrap;
                let start = prefix.chars().count()
                    + sample[..sample.find(expected).unwrap()].chars().count();
                for _ in 0..4 {
                    harness.run(vec![]);
                }
                let output = harness.run(vec![]);
                let (pos, galley) = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text().contains(sample) => {
                            Some((t.pos, t.galley.clone()))
                        }
                        _ => None,
                    })
                    .expect("Document text must be rendered");
                let local_start = galley.text()[..galley.text().find(expected).unwrap()]
                    .chars()
                    .count();
                let a = galley.pos_from_ccursor(egui::text::CCursor::new(local_start + offset));
                let b = galley.pos_from_ccursor(egui::text::CCursor::new(local_start + offset + 1));
                // Hit the glyph's right half to exercise nearest-caret rounding.
                let pointer =
                    pos + egui::vec2(a.center().x * 0.25 + b.center().x * 0.75, a.center().y);
                for _ in 0..2 {
                    harness.button(pointer, egui::PointerButton::Primary, true);
                    harness.button(pointer, egui::PointerButton::Primary, false);
                }
                let cursor = harness.state.cursor.unwrap();
                assert_eq!(
                    cursor.secondary.index.min(cursor.primary.index),
                    start,
                    "large={large} {expected}"
                );
                assert_eq!(
                    cursor.secondary.index.max(cursor.primary.index),
                    start + expected.chars().count(),
                    "large={large} {expected} pointer={pointer:?}"
                );
                assert_eq!(harness.state.selected_characters, expected.chars().count());
                let copied = harness.run(vec![egui::Event::Copy]);
                assert!(
                    copied.platform_output.commands.iter().any(
                        |c| matches!(c, egui::OutputCommand::CopyText(value) if value == expected)
                    ),
                    "large={large} {expected}"
                );
                assert_eq!(harness.text, original);
                if large {
                    assert!(harness.state.large.laid_out_bytes < 64 * 1024);
                }
                harness.run(vec![egui::Event::Text("replacement".into())]);
                let at = original.find(expected).unwrap();
                let mut replaced = original.clone();
                replaced.replace_range(at..at + expected.len(), "replacement");
                assert_eq!(harness.text, replaced);
                harness.run(vec![egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }]);
                assert_eq!(harness.text, original);
            }
        }
    }

    #[test]
    fn wrapping_whitespace_and_unicode_selection_do_not_modify_document() {
        let original = format!("{}\r\n中文🙂\t end", "longword".repeat(100));
        let mut harness = Harness::new(&original);
        harness.state.tools.wrap = true;
        harness.state.tools.whitespace = true;
        harness.state.pending_selection = Some(802..805);
        let output = harness.run(vec![]);
        assert_eq!(harness.text, original);
        assert_eq!(harness.state.selected_characters, 3);
        let galley = output
            .shapes
            .iter()
            .find_map(|s| {
                if let egui::Shape::Text(t) = &s.shape {
                    (t.galley.text() == original).then_some(&t.galley)
                } else {
                    None
                }
            })
            .unwrap();
        assert!(galley.rows.len() > 2);
        assert!(galley.size().x < 800.0);
    }

    #[test]
    fn gutter_width_uses_two_four_then_exact_columns() {
        for (lines, columns) in [
            (0, 2),
            (1, 2),
            (9, 2),
            (10, 2),
            (99, 2),
            (100, 4),
            (999, 4),
            (1000, 4),
            (9999, 4),
            (10000, 5),
            (99999, 5),
            (100000, 6),
            (666666, 6),
            (1000000, 7),
        ] {
            assert_eq!(gutter_columns(lines), columns);
        }
    }

    #[test]
    fn rendered_gutter_grows_and_shrinks_with_total_line_count() {
        let mut harness = Harness::new("");
        let first = harness.row_pos(0).x;
        harness.text = "\n".repeat(9);
        let ten = harness.row_pos(0).x;
        harness.text = "\n".repeat(99);
        let hundred = harness.row_pos(0).x;
        assert!(first < 32.0, "增加左留白后仍保持紧凑行号栏");
        assert_eq!(ten, first);
        assert!(hundred > ten);
        harness.text = "\n".repeat(999);
        assert_eq!(harness.row_pos(0).x, hundred);
        harness.text.clear();
        assert_eq!(harness.row_pos(0).x, first);
    }

    #[test]
    fn gutter_left_padding_does_not_duplicate_the_separate_fold_lane() {
        for count in [1usize, 10, 100, 1000, 10000] {
            for digit_width in [5.0, 8.0, 19.0] {
                let width = gutter_number_width(count, digit_width);
                let reserved_digits = gutter_columns(count) as f32 * digit_width;
                let left = width - GUTTER_NUMBER_GAP - reserved_digits;
                let right = GUTTER_NUMBER_GAP;
                assert_eq!(left, BOOKMARK_WIDTH);
                assert_eq!(width, BOOKMARK_WIDTH + reserved_digits + 3.0);
                assert_eq!(right, 3.0);
            }
        }
    }

    #[test]
    fn gutter_border_has_three_point_number_gap_and_compact_text_padding() {
        let mut harness = Harness::new("hello");
        let output = harness.run(vec![]);
        let mut number_right = None;
        let mut text_left = None;
        let mut border_x = None;
        for shape in output.shapes {
            match shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "1" => {
                    number_right = Some(text.pos.x + text.galley.size().x);
                }
                egui::Shape::Text(text) if text.galley.text() == "hello" => {
                    text_left = Some(text.pos.x);
                }
                egui::Shape::LineSegment { points, .. }
                    if points[0].x == points[1].x && points[1].y - points[0].y > 500.0 =>
                {
                    border_x = Some(points[0].x);
                }
                _ => {}
            }
        }
        let border = border_x.expect("行号分隔线应渲染");
        assert!((border - number_right.unwrap() - 3.0).abs() < 0.01);
        assert!((text_left.unwrap() - border - 4.0).abs() < 0.01);
    }

    #[test]
    fn line_actions_preserve_unicode_empty_lines_and_line_breaks() {
        assert_eq!(line_ranges(""), vec![0..0]);
        let source = "第一行\n第二行\n\nlast";
        assert_eq!(&source[line_bytes(source, 0..3)], "第一行\n第二行\n\n");
        let mut text = "keep\r\n中文🙂\r\nthird\r\nlast".to_owned();
        assert_eq!(&text[line_bytes(&text, 1..3)], "中文🙂\r\nthird\r\n");
        assert_eq!(clear_lines(&mut text, (1, 2)), 6);
        assert_eq!(text, "keep\r\n\r\n\r\nlast");
        let mut text = "only".to_owned();
        clear_lines(&mut text, (0, 0));
        assert_eq!(text, "");
    }

    struct Harness {
        ctx: egui::Context,
        text: String,
        state: EditorState,
        frame: usize,
        lang: crate::Lang,
    }

    impl Harness {
        fn new(text: &str) -> Self {
            let mut harness = Self {
                ctx: egui::Context::default(),
                text: text.to_owned(),
                state: EditorState::default(),
                frame: 0,
                lang: crate::Lang::En,
            };
            harness.run(vec![]);
            harness.run(vec![]);
            harness
        }

        fn run(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let output = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    time: Some(self.frame as f64 / 60.0),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    crate::apply_style(ctx, &crate::DARK);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            if let Some(fraction) = ctx.data_mut(|d| {
                                d.remove_temp::<f32>(egui::Id::new("test_scroll_fraction"))
                            }) {
                                let id =
                                    ui.make_persistent_id(egui::Id::new(("draft_scroll", 1u64)));
                                let mut scroll =
                                    egui::scroll_area::State::load(ctx, id).unwrap_or_default();
                                scroll.offset.y =
                                    crate::typography::Spacing::current(ctx).metrics(ui, &self.state.font()).height * 1000.0 * fraction;
                                scroll.store(ctx, id);
                            }
                            show(
                                ui,
                                &mut self.text,
                                &mut self.state,
                                1,
                                &crate::DARK,
                                false,
                                crate::tr(self.lang),
                            );
                        });
                },
            );
            self.frame += 1;
            output
        }

        fn button(
            &mut self,
            pos: egui::Pos2,
            button: egui::PointerButton,
            pressed: bool,
        ) -> egui::FullOutput {
            self.run(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ])
        }

        fn row_pos(&mut self, line: usize) -> egui::Pos2 {
            text_pos(self.run(vec![]), &(line + 1).to_string()).expect("行号应渲染")
        }

        fn select_rows(&mut self, first: usize, last: usize) {
            let first = self.row_pos(first);
            let last = self.row_pos(last);
            self.button(first, egui::PointerButton::Primary, true);
            self.run(vec![egui::Event::PointerMoved(last)]);
            self.button(last, egui::PointerButton::Primary, false);
        }

        fn open_menu(&mut self, line: usize) -> egui::FullOutput {
            let pos = self.row_pos(line);
            self.button(pos, egui::PointerButton::Secondary, true);
            self.button(pos, egui::PointerButton::Secondary, false);
            self.run(vec![])
        }

        fn open_body(&mut self, pos: egui::Pos2) -> egui::FullOutput {
            self.button(pos, egui::PointerButton::Secondary, true);
            self.button(pos, egui::PointerButton::Secondary, false);
            self.run(vec![])
        }

        fn click_menu(&mut self, output: egui::FullOutput, label: &str) -> egui::FullOutput {
            let pos = text_pos(output, label).expect("右键菜单项应渲染");
            self.button(pos, egui::PointerButton::Primary, true);
            self.button(pos, egui::PointerButton::Primary, false)
        }
    }

    fn selection_frames(output: egui::FullOutput) -> Vec<egui::Rect> {
        output.shapes.into_iter().filter_map(|shape| match shape.shape {
            egui::Shape::Rect(r) if r.stroke.color == crate::DARK.accent && r.stroke.width == 1.0 => {
                assert!(r.rect.intersects(shape.clip_rect));
                Some(r.rect)
            }
            _ => None,
        }).collect()
    }

    #[test]
    fn selection_matches_follow_mouse_drag_without_covering_original_or_changing_find() {
        let mut h = Harness::new("abcd bc BC abcd");
        let output = h.run(vec![]);
        let t = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == h.text => Some(t),
            _ => None,
        }).unwrap();
        let row = &t.galley.rows[0];
        let at = |column| t.pos + egui::vec2(row.x_offset(column), row.rect.center().y);
        h.button(at(3), egui::PointerButton::Primary, true);
        h.run(vec![egui::Event::PointerMoved(at(1))]);
        h.button(at(1), egui::PointerButton::Primary, false);
        assert!(selection_frames(h.run(vec![])).is_empty());
        h.state.tools.highlight_selection = true;
        h.state.tools.query = "unchanged".into();
        let frames = selection_frames(h.run(vec![]));
        assert_eq!(frames.len(), 2, "{frames:?}");
        for (rect, col) in frames.iter().zip([5, 12]) {
            assert_eq!((rect.left(), rect.right()), (at(col).x, at(col + 2).x));
        }
        assert_eq!(h.state.tools.query, "unchanged");
        assert_eq!(h.text, "abcd bc BC abcd");
        h.state.tools.highlight_selection = false;
        assert!(selection_frames(h.run(vec![])).is_empty());
        h.state.tools.highlight_selection = true;
        h.button(at(8), egui::PointerButton::Primary, true);
        h.button(at(8), egui::PointerButton::Primary, false);
        assert!(selection_frames(h.run(vec![])).is_empty());
    }

    #[test]
    fn indent_guides_stay_in_the_viewport_across_scroll_and_json_folds() {
        let guides = |output: egui::FullOutput| {
            let mut spans = Vec::new();
            for clipped in output.shapes {
                if let egui::Shape::Vec(group) = clipped.shape {
                    for shape in group {
                        if let egui::Shape::LineSegment { points, stroke } = shape
                            && stroke.color == crate::DARK.text_main.gamma_multiply(0.24)
                        {
                            assert_eq!(points[0].x, points[1].x);
                            assert!(points.iter().all(|p| clipped.clip_rect.contains(*p)));
                            spans.push(points);
                        }
                    }
                }
            }
            spans
        };
        for large in [false, true] {
            let source = format!("[\n  [\n{}    2\n  ],\n  3\n]", "    1,\n".repeat(if large { 48_000 } else { 1_000 }));
            let mut h = Harness::new(&source);
            h.state.folds.set_enabled(true);
            h.state.folds.sync(&source, (1, 1));
            assert!(guides(h.run(vec![])).is_empty());
            h.state.tools.indent_guides = true;
            assert_eq!(guides(h.run(vec![])).len(), 2);
            h.state.folds.toggle(1);
            assert_eq!(guides(h.run(vec![])).len(), 1);
            h.state.folds.toggle(1);
            h.run(vec![]);
            h.ctx.data_mut(|d| d.insert_temp(egui::Id::new("test_scroll_fraction"), 0.5_f32));
            h.run(vec![]);
            let window_builds = h.state.large.window_builds;
            let visible = guides(h.run(vec![]));
            assert_eq!(visible.len(), 2, "large={large}: {visible:?}");
            assert!(visible.iter().all(|[a,b]| a.y <= 1. && b.y >= 590.));
            assert_eq!(h.state.large.active, large);
            if large { assert!(h.state.large.laid_out_bytes < 4096); }
            h.state.tools.indent_guides = false;
            assert!(guides(h.run(vec![])).is_empty());
            assert_eq!(h.state.large.window_builds, window_builds);
            assert_eq!(h.text, source);
        }
    }

    #[test]
    fn selection_matches_track_scroll_outside_original_window() {
        for large in [false, true] {
            let source = format!("a中文🙂b\n{}中文🙂 中文🙂\n{}", "plain\n".repeat(504),
                "plain\n".repeat(if large { 48000 } else { 600 }));
            let mut h = Harness::new(&source);
            h.state.tools.highlight_selection = true;
            h.state.pending_selection = Some(1..4);
            for _ in 0..4 {
                assert!(selection_frames(h.run(vec![])).is_empty());
            }
            assert_eq!(h.state.large.active, large);
            h.ctx.data_mut(|d| d.insert_temp(egui::Id::new("test_scroll_fraction"), 0.5_f32));
            h.run(vec![]);
            let frames = selection_frames(h.run(vec![]));
            assert_eq!(frames.len(), 2, "large={large}, {frames:?}");
            assert_eq!(h.state.selected_characters, 3);
            if large { assert!(h.state.large.laid_out_bytes < 4096); }
        }
    }

    #[test]
    fn selection_matches_skip_folded_text_and_concealed_glyphs() {
        for large in [false, true] {
            let text = format!("[\n\"bc\",\n[\n\"bc\"\n],\n\"bc\"\n]\n{}",
                if large { " \n".repeat(135000) } else { String::new() });
            let mut h = Harness::new(&text);
            h.state.folds.set_enabled(true);
            h.state.folds.sync(&text, (1, 1));
            h.state.tools.highlight_selection = true;
            h.state.pending_selection = Some(3..5);
            assert_eq!(selection_frames(h.run(vec![])).len(), 2);
            h.state.folds.toggle(2);
            assert_eq!(selection_frames(h.run(vec![])).len(), 1);
            let end = text.rfind("bc").unwrap();
            h.state.tools.marks.push(crate::text_tools::Mark {
                range: end..end + 2,
                color: crate::text_tools::CONCEAL,
            });
            assert!(selection_frames(h.run(vec![])).is_empty());
        }
    }

    #[test]
    fn selection_matches_clip_long_rows_and_allow_overlapping_occurrences() {
        let mut h = Harness::new(&format!("aba ababa {}aba", "x".repeat(20000)));
        h.state.tools.highlight_selection = true;
        h.state.pending_selection = Some(0..3);
        let frames = selection_frames(h.run(vec![]));
        assert_eq!(frames.len(), 2);
        assert!(frames[0].intersects(frames[1]));
    }

    #[test]
    fn selection_matches_distinguish_hard_and_soft_breaks() {
        let mut h = Harness::new("ab\ncd\nAB\ncd\nab\ncd\nabcd");
        h.state.tools.highlight_selection = true;
        h.state.pending_selection = Some(1..4);
        let frames = selection_frames(h.run(vec![]));
        assert_eq!(frames.len(), 2, "{frames:?}");
        assert_ne!(frames[0].top(), frames[1].top());

        let repeated = "abcdefgh".repeat(20);
        let mut h = Harness::new(&format!("{repeated}\n{repeated}"));
        h.state.tools.wrap = true;
        h.state.tools.highlight_selection = true;
        h.state.pending_selection = Some(0..repeated.len());
        let frames = selection_frames(h.run(vec![]));
        assert!(frames.len() >= 2, "{frames:?}");
    }

    fn text_pos(output: egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        output.shapes.into_iter().find_map(|shape| {
            if let egui::Shape::Text(text) = shape.shape
                && text.galley.text() == label
            {
                Some(text.pos + text.galley.size() * 0.5)
            } else {
                None
            }
        })
    }

    #[test]
    fn line_menus_are_compact_single_line_and_copy_selected_content() {
        for large in [false, true] {
            for lang in [crate::Lang::ZhCn, crate::Lang::En] {
                let source = if large {
                    "alpha\nbeta\n".repeat(30000)
                } else {
                    "alpha\nbeta\ngamma".into()
                };
                let mut harness = Harness::new(&source);
                crate::setup_fonts(&harness.ctx);
                harness.lang = lang;
                harness.state.font_size = 32.0; // menu must not inherit document zoom
                harness.select_rows(0, 1);
                let output = harness.open_menu(0);
                let t = crate::tr(lang);
                let text = |label| {
                    output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(text) if text.galley.text() == label => Some(text),
                            _ => None,
                        })
                        .unwrap()
                };
                let copy = text(t.copy_lines);
                let cut = text(t.cut);
                let clear = text(t.clear_content);
                assert_eq!(copy.galley.rows.len(), 1);
                assert_eq!(cut.galley.rows.len(), 1);
                assert_eq!(clear.galley.rows.len(), 1);
                let gap = cut.pos.y - (copy.pos.y + copy.galley.size().y);
                assert!(
                    (0.0..=14.0).contains(&gap),
                    "{lang:?}, large={large}: menu gap={gap}"
                );
                assert_eq!(copy.galley.job.sections[0].format.font_id.size, 13.0);
                let result = harness.click_menu(output, t.copy_lines);
                assert!(result.platform_output.commands.iter().any(|cmd|
                    matches!(cmd, egui::OutputCommand::CopyText(text) if text == "alpha\nbeta\n")));
            }
        }
    }

    #[test]
    fn blank_editor_has_first_line_and_right_click_copies_only_line_contents() {
        let mut blank = Harness::new("");
        assert!(blank.row_pos(0).x < 54.0);
        let mut harness = Harness::new("alpha\nbeta\ngamma");
        let menu = harness.open_menu(1);
        let result = harness.click_menu(menu, "Copy This Line");
        assert_eq!(harness.state.selection, Some((1, 1)));
        assert!(
            result
                .platform_output
                .commands
                .iter()
                .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(text) if text == "beta"))
        );
    }

    #[test]
    fn context_menu_offers_cut_paste_and_select_all() {
        let t = crate::i18n::tr(crate::Lang::En);
        let mut harness = Harness::new("alpha\nbeta");
        let menu = harness.open_menu(0);
        let labels: Vec<_> = menu
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        for label in [t.cut, t.paste, t.select_all] {
            assert!(labels.contains(&label), "missing {label:?}: {labels:?}");
        }
        harness.click_menu(menu, t.select_all);
        let editor =
            egui::TextEdit::load_state(&harness.ctx, egui::Id::new("draft_editor").with(1u64))
                .unwrap();
        let range = editor.cursor.char_range().unwrap();
        assert_eq!(
            (
                range.primary.index.min(range.secondary.index),
                range.primary.index.max(range.secondary.index),
            ),
            (0, "alpha\nbeta".chars().count())
        );

        let mut harness = Harness::new("alpha\nbeta");
        let menu = harness.open_menu(0);
        let result = harness.click_menu(menu, t.paste);
        assert!(
            result.viewport_output.values().any(|viewport| viewport
                .commands
                .contains(&egui::ViewportCommand::RequestPaste)),
            "paste must ask the platform for clipboard contents"
        );

        let mut harness = Harness::new("alpha\nbeta");
        let menu = harness.open_menu(0);
        let result = harness.click_menu(menu, t.cut);
        assert!(result.platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if text == "alpha")
        ));
        assert_eq!(harness.text, "\nbeta");
    }

    #[test]
    fn body_context_menu_offers_basic_editing_actions() {
        let t = crate::i18n::tr(crate::Lang::En);
        let mut harness = Harness::new("alpha\nbeta");
        crate::setup_fonts(&harness.ctx);
        let pos = text_pos(harness.run(vec![]), "alpha\nbeta").expect("body text must be rendered");
        for pressed in [true, false] {
            harness.button(pos, egui::PointerButton::Secondary, pressed);
        }
        let menu = harness.run(vec![]);
        let labels: Vec<_> = menu
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        for label in [t.copy_line, t.cut, t.paste, t.select_all] {
            assert!(labels.contains(&label), "missing {label:?}: {labels:?}");
        }
        assert!(!labels.contains(&t.clear_content));
        assert_eq!(
            menu.shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == t.jump_next => {
                        Some(text.fallback_color)
                    }
                    _ => None,
                })
                .count(),
            1,
            "the jump item must be listed even without a selection"
        );
        harness.click_menu(menu, t.select_all);
        let editor =
            egui::TextEdit::load_state(&harness.ctx, egui::Id::new("draft_editor").with(1u64))
                .unwrap();
        let range = editor.cursor.char_range().unwrap();
        assert_eq!(
            (
                range.primary.index.min(range.secondary.index),
                range.primary.index.max(range.secondary.index),
            ),
            (0, "alpha\nbeta".chars().count())
        );
    }

    #[test]
    fn body_menu_copy_keeps_the_selection_collapsed_by_right_click() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "alpha beta alpha";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        let editor_id = egui::Id::new("draft_editor").with(1u64);
        let mut edit = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap_or_default();
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(5),
            )));
        edit.store(&harness.ctx, editor_id);
        harness.state.cursor = Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(5),
        ));
        harness.run(vec![]);
        let pos = text_pos(harness.run(vec![]), source).expect("body text");
        let menu = harness.open_body(pos);
        let result = harness.click_menu(menu, t.copy_lines);
        assert!(
            result.platform_output.commands.iter().any(
                |command| matches!(command, egui::OutputCommand::CopyText(text) if text == "alpha")
            ),
            "right-clicking must still copy the selected text, not the whole line"
        );
    }

    #[test]
    fn right_click_inside_a_selection_keeps_it_highlighted() {
        let source = "alpha beta alpha";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        let editor_id = egui::Id::new("draft_editor").with(1u64);
        let selected =
            egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(5));
        let mut edit = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap_or_default();
        edit.cursor.set_char_range(Some(selected));
        edit.store(&harness.ctx, editor_id);
        harness.state.cursor = Some(selected);
        harness.run(vec![]);
        let pos = text_pos(harness.run(vec![]), source).expect("body text");
        // `text_pos` is the galley centre; step left into the selected word.
        let inside = pos - egui::vec2(45.0, 0.0);
        let _menu = harness.open_body(inside);
        let state = egui::TextEdit::load_state(&harness.ctx, editor_id).expect("editor state");
        let range = state.cursor.char_range().expect("selection must survive");
        assert_eq!(
            (
                range.primary.index.min(range.secondary.index),
                range.primary.index.max(range.secondary.index),
            ),
            (0, 5),
            "right-clicking inside the selection must keep it highlighted"
        );
    }

    #[test]
    fn next_occurrence_wraps_and_skips_the_current_selection() {
        let text = "foo bar foo baz foo";
        assert_eq!(next_occurrence(text, "foo", 0..3), Some(8..11));
        assert_eq!(next_occurrence(text, "foo", 8..11), Some(16..19));
        assert_eq!(next_occurrence(text, "foo", 16..19), Some(0..3));
        assert_eq!(next_occurrence(text, "missing", 0..3), None);
        assert_eq!(next_occurrence(text, "", 0..0), None);
        assert_eq!(next_occurrence("only", "only", 0..4), None);
    }

    #[test]
    fn body_menu_jump_next_selects_the_following_occurrence_and_wraps() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "beta alpha beta gamma";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        let editor_id = egui::Id::new("draft_editor").with(1u64);
        let select = |harness: &mut Harness, start: usize, end: usize| {
            let mut edit = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap_or_default();
            edit.cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(start),
                    egui::text::CCursor::new(end),
                )));
            edit.store(&harness.ctx, editor_id);
            harness.state.cursor = Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(start),
                egui::text::CCursor::new(end),
            ));
            harness.run(vec![]);
        };
        let selection = |harness: &Harness| {
            let edit = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap();
            let range = edit.cursor.char_range().unwrap();
            (
                range.primary.index.min(range.secondary.index),
                range.primary.index.max(range.secondary.index),
            )
        };
        select(&mut harness, 0, 4);
        let pos = text_pos(harness.run(vec![]), source).expect("body text");
        let menu = harness.open_body(pos);
        harness.click_menu(menu, t.jump_next);
        harness.run(vec![]);
        assert_eq!(selection(&harness), (11, 15));

        let menu = harness.open_body(pos);
        harness.click_menu(menu, t.jump_next);
        harness.run(vec![]);
        assert_eq!(selection(&harness), (0, 4), "jumping must wrap to the top");
    }

    #[test]
    fn body_menu_insert_time_at_the_caret_and_replaces_the_selection() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "alpha beta";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        let editor_id = egui::Id::new("draft_editor").with(1u64);
        let select = |harness: &mut Harness, start: usize, end: usize| {
            let mut edit = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap_or_default();
            edit.cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(start),
                    egui::text::CCursor::new(end),
                )));
            edit.store(&harness.ctx, editor_id);
            harness.state.cursor = Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(start),
                egui::text::CCursor::new(end),
            ));
            harness.run(vec![]);
        };
        select(&mut harness, 0, 5);
        let pos = text_pos(harness.run(vec![]), source).expect("body text");
        let menu = harness.open_body(pos);
        let _ = harness.click_menu(menu, t.insert_time);
        let _ = harness.run(vec![]);
        let submenu = harness.run(vec![]);
        harness.click_menu(submenu, "YYYY-mm-dd HH:MM:SS");
        harness.run(vec![]);
        let stamp = harness.text[..19].to_owned();
        let full = regex::Regex::new(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$").unwrap();
        assert!(full.is_match(&stamp), "unexpected stamp: {stamp:?}");
        assert_eq!(
            &harness.text[19..],
            " beta",
            "the selection must be replaced"
        );
        let state = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap();
        let range = state
            .cursor
            .char_range()
            .expect("insert must leave a caret");
        assert_eq!(range.primary.index, 19, "the caret must follow the stamp");
        assert!(
            harness.ctx.memory(|memory| memory.has_focus(editor_id)),
            "focus returns so the caret is painted"
        );
        // The stamp is one undoable edit.
        harness.run(vec![egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }]);
        harness.run(vec![]);
        assert_eq!(harness.text, source);
    }

    #[test]
    fn large_editor_body_menu_inserts_time_at_the_caret() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "alpha beta gamma";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        harness.state.large.active = true;
        harness.run(vec![]);
        harness
            .state
            .large
            .set_tool_cursor(egui::text::CCursorRange::two(
                egui::text::CCursor::new(6),
                egui::text::CCursor::new(11),
            ));
        harness.run(vec![]);
        let body = text_pos(harness.run(vec![]), source).expect("large editor body");
        let menu = harness.open_body(body);
        let _ = harness.click_menu(menu, t.insert_time);
        let _ = harness.run(vec![]);
        let submenu = harness.run(vec![]);
        harness.click_menu(submenu, "YYYY/mm/dd");
        harness.run(vec![]);
        let date = regex::Regex::new(r"^alpha \d{4}/\d{2}/\d{2}gamma$").unwrap();
        assert!(
            date.is_match(&harness.text),
            "unexpected text: {:?}",
            harness.text
        );
        assert_eq!(
            harness
                .state
                .large
                .tool_cursor()
                .map(|cursor| cursor.primary.index),
            Some(16),
            "the caret must follow the inserted stamp"
        );
    }

    #[test]
    fn large_editor_body_menu_jumps_to_the_following_occurrence() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "alpha beta alpha gamma";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        harness.state.large.active = true;
        harness.run(vec![]);
        harness
            .state
            .large
            .set_tool_cursor(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(5),
            ));
        harness.run(vec![]);
        let body = text_pos(harness.run(vec![]), source).expect("large editor body");
        let menu = harness.open_body(body);
        harness.click_menu(menu, t.jump_next);
        harness.run(vec![]);
        assert_eq!(
            harness.state.large.tool_cursor(),
            Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(11),
                egui::text::CCursor::new(16),
            ))
        );
    }

    #[test]
    fn large_editor_jump_next_uses_the_word_under_the_caret_without_a_selection() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "alpha beta alpha gamma";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        harness.state.large.active = true;
        harness.run(vec![]);
        harness
            .state
            .large
            .set_tool_cursor(egui::text::CCursorRange::two(
                egui::text::CCursor::new(11),
                egui::text::CCursor::new(11),
            ));
        harness.run(vec![]);
        let body = text_pos(harness.run(vec![]), source).expect("large editor body");
        let menu = harness.open_body(body);
        harness.click_menu(menu, t.jump_next);
        harness.run(vec![]);
        assert_eq!(
            harness.state.large.tool_cursor(),
            Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(5),
            )),
            "a collapsed caret must still jump to the next matching word"
        );
    }

    #[test]
    fn large_editor_body_menu_copies_and_cuts_the_selection() {
        let t = crate::i18n::tr(crate::Lang::En);
        let mut harness = Harness::new("alpha\nbeta");
        crate::setup_fonts(&harness.ctx);
        harness.state.large.active = true;
        harness.run(vec![]);
        let body = {
            let output = harness.run(vec![]);
            text_pos(output, "alpha\nbeta").expect("large editor body must be rendered")
        };
        for pressed in [true, false] {
            harness.button(body, egui::PointerButton::Secondary, pressed);
        }
        let menu = harness.run(vec![]);
        let labels: Vec<_> = menu
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        for label in [t.copy_line, t.cut, t.paste, t.select_all] {
            assert!(labels.contains(&label), "missing {label:?}: {labels:?}");
        }
        assert!(!labels.contains(&t.clear_content));

        let menu = harness.open_body(body);
        let result = harness.click_menu(menu, t.paste);
        assert!(
            result.viewport_output.values().any(|viewport| viewport
                .commands
                .contains(&egui::ViewportCommand::RequestPaste)),
            "paste must ask the platform for clipboard contents"
        );

        let menu = harness.open_body(body);
        harness.click_menu(menu, t.select_all);
        assert_eq!(
            harness.state.large.tool_cursor().unwrap(),
            egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(harness.text.chars().count()),
            )
        );

        let menu = harness.open_body(body);
        let result = harness.click_menu(menu, t.cut);
        assert!(result.platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if text == "alpha\nbeta")
        ));
        harness.run(vec![]);
        assert_eq!(harness.text, "");
    }

    #[test]
    fn gutter_drag_selection_copies_multiple_lines_and_clears_without_deleting_rows() {
        let mut harness = Harness::new("alpha\nbeta\ngamma\ndelta");
        harness.select_rows(1, 2);
        assert_eq!(harness.state.selection, Some((1, 2)));
        let menu = harness.open_menu(1);
        let result = harness.click_menu(menu, "Copy Contents");
        assert!(result.platform_output.commands.iter().any(
            |cmd| matches!(cmd, egui::OutputCommand::CopyText(text) if text == "beta\ngamma\n")
        ));
        let menu = harness.open_menu(2);
        harness.click_menu(menu, "Clear Contents");
        assert_eq!(harness.text, "alpha\n\n\ndelta");
        let editor =
            egui::TextEdit::load_state(&harness.ctx, egui::Id::new("draft_editor").with(1u64))
                .unwrap();
        let current = (editor.cursor.char_range().unwrap(), harness.text.clone());
        assert_eq!(
            editor.undoer().undo(&current).unwrap().1,
            "alpha\nbeta\ngamma\ndelta"
        );
    }

    #[test]
    fn right_click_outside_selected_lines_targets_only_the_clicked_line() {
        let mut harness = Harness::new("alpha\nbeta\ngamma\ndelta");
        harness.select_rows(0, 1);
        harness.open_menu(3);
        assert_eq!(harness.state.selection, Some((3, 3)));
    }

    #[test]
    fn gutter_numbers_follow_vertical_scroll_but_stay_fixed_horizontally() {
        let content = (0..100)
            .map(|i| format!("line {i} {}", "x".repeat(200)))
            .collect::<Vec<_>>()
            .join("\n");
        let mut harness = Harness::new(&content);
        let before = harness.row_pos(10);
        harness.run(vec![
            egui::Event::PointerMoved(egui::pos2(200.0, 100.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-100.0, -70.0),
                modifiers: egui::Modifiers::default(),
            },
        ]);
        for _ in 0..40 {
            harness.run(vec![]);
        }
        let after = harness.row_pos(10);
        assert!((before.x - after.x).abs() < 0.001);
        assert!(after.y < before.y);
        // Hit-testing must use the scrolled row coordinates, not an unscrolled line-height estimate.
        harness.button(after, egui::PointerButton::Primary, true);
        harness.button(after, egui::PointerButton::Primary, false);
        assert_eq!(harness.state.selection, Some((10, 10)));
    }

    #[test]
    fn active_pen_marks_multiple_mouse_selections_and_deleted_text_loses_its_color() {
        for large in [false, true] {
            let content = format!(
                "abcdefghij{}",
                "\nshort".repeat(if large { 50_000 } else { 0 })
            );
            let mut harness = Harness::new(&content);
            harness.state.tools.pen = Some(0);
            let output = harness.run(vec![]);
            let (pos, glyphs) = output
                .shapes
                .into_iter()
                .find_map(|s| {
                    if let egui::Shape::Text(t) = s.shape
                        && t.galley.text().starts_with("abcdefghij")
                    {
                        Some((t.pos, t.galley.rows[0].glyphs.clone()))
                    } else {
                        None
                    }
                })
                .unwrap();
            let position = |index: usize| pos + egui::vec2(glyphs[index].pos.x, 6.0);
            for (start, end) in [(0, 3), (5, 8)] {
                harness.button(position(start), egui::PointerButton::Primary, true);
                harness.run(vec![egui::Event::PointerMoved(position(end))]);
                harness.button(position(end), egui::PointerButton::Primary, false);
            }
            assert_eq!(
                harness.state.tools.marks,
                [
                    crate::text_tools::Mark {
                        range: 0..3,
                        color: 0
                    },
                    crate::text_tools::Mark {
                        range: 5..8,
                        color: 0
                    }
                ]
            );
            assert_eq!(harness.text, content);
            // The second marked selection is still selected: delete it, leaving the first.
            harness.run(vec![egui::Event::Key {
                key: egui::Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert_eq!(
                harness.state.tools.marks,
                [crate::text_tools::Mark {
                    range: 0..3,
                    color: 0
                }]
            );
        }
    }

    #[test]
    fn line_start_shortcuts_reveal_text_beyond_frozen_gutter_in_both_editors() {
        let mac = egui::Modifiers {
            mac_cmd: true,
            command: true,
            ..Default::default()
        };
        for large in [false, true] {
            for (os, start_key, end_key, modifiers) in [
                (
                    egui::os::OperatingSystem::Windows,
                    egui::Key::Home,
                    egui::Key::End,
                    egui::Modifiers::NONE,
                ),
                (
                    egui::os::OperatingSystem::Mac,
                    egui::Key::ArrowLeft,
                    egui::Key::ArrowRight,
                    mac,
                ),
                (
                    egui::os::OperatingSystem::Mac,
                    egui::Key::A,
                    egui::Key::E,
                    egui::Modifiers::CTRL,
                ),
            ] {
                let line = "abcdefghij".repeat(150);
                let content = if large {
                    format!("{line}\n{}", "short line\n".repeat(30_000))
                } else {
                    line.clone()
                };
                let mut harness = Harness::new(&content);
                harness.ctx.set_os(os);
                let initial = harness.run(vec![]);
                let line_start = |output: egui::FullOutput| {
                    output
                        .shapes
                        .into_iter()
                        .find_map(|shape| {
                            if let egui::Shape::Text(text) = shape.shape
                                && text.galley.text().starts_with(&line)
                            {
                                Some((text.pos.x, shape.clip_rect.left()))
                            } else {
                                None
                            }
                        })
                        .unwrap()
                };
                let (initial_x, clip_left) = line_start(initial);
                let click = egui::pos2(initial_x + 3.0, 18.0);
                harness.button(click, egui::PointerButton::Primary, true);
                harness.button(click, egui::PointerButton::Primary, false);
                let key = |key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                };
                harness.run(vec![key(end_key)]);
                for _ in 0..40 {
                    harness.run(vec![]);
                }
                assert_eq!(harness.state.cursor.unwrap().primary.index, line.len());
                let (scrolled_x, _) = line_start(harness.run(vec![]));
                assert!(scrolled_x < initial_x - 100.0);
                harness.run(vec![key(start_key)]);
                for _ in 0..40 {
                    harness.run(vec![]);
                }
                assert_eq!(harness.state.cursor.unwrap().primary.index, 0);
                let (revealed_x, _) = line_start(harness.run(vec![]));
                assert!(
                    revealed_x >= clip_left,
                    "line start {revealed_x} hidden behind gutter {clip_left}, initial={initial_x}, large={large}, os={os:?}"
                );
                assert!((revealed_x - initial_x).abs() < 0.5);
                assert_eq!(harness.text, content);

                // No cursor move: deliberate wheel scrolling must not snap back.
                harness.run(vec![
                    egui::Event::PointerMoved(egui::pos2(200.0, 100.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(-200.0, 0.0),
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                for _ in 0..40 {
                    harness.run(vec![]);
                }
                assert!(line_start(harness.run(vec![])).0 < initial_x - 150.0);
            }
        }
    }

    #[test]
    fn long_line_scrolls_horizontally_without_moving_gutter() {
        let content = "abcdefghij".repeat(150);
        let mut harness = Harness::new(&content);
        let before_number = harness.row_pos(0);
        let before = text_pos(harness.run(vec![]), &content).unwrap();
        harness.run(vec![
            egui::Event::PointerMoved(egui::pos2(200.0, 100.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-200.0, 0.0),
                modifiers: egui::Modifiers::default(),
            },
        ]);
        for _ in 0..40 {
            harness.run(vec![]);
        }
        let after = text_pos(harness.run(vec![]), &content).unwrap();
        assert!(after.x < before.x - 150.0);
        assert_eq!(harness.row_pos(0).x, before_number.x);
    }

    #[test]
    fn jump_next_scrolls_the_far_match_into_view() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = format!("needle\n{}\nend needle", "filler line\n".repeat(200));
        let mut harness = Harness::new(&source);
        crate::setup_fonts(&harness.ctx);
        let editor_id = egui::Id::new("draft_editor").with(1u64);
        let mut edit = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap_or_default();
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(6),
            )));
        edit.store(&harness.ctx, editor_id);
        harness.state.cursor = Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(6),
        ));
        for _ in 0..3 {
            harness.run(vec![]);
        }
        let output = harness.run(vec![]);
        let (pos, galley) = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains("needle") => {
                    Some((t.pos, t.galley.clone()))
                }
                _ => None,
            })
            .expect("body text");
        let pos = pos
            + galley
                .pos_from_ccursor(egui::text::CCursor::new(0))
                .center()
                .to_vec2();
        let menu = harness.open_body(pos);
        harness.click_menu(menu, t.jump_next);
        for _ in 0..3 {
            harness.run(vec![]);
        }
        let expected = source[..source.rfind("needle").unwrap()].chars().count();
        assert_eq!(
            harness.state.cursor,
            Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(expected),
                egui::text::CCursor::new(expected + 6),
            ))
        );
        assert!(
            crate::editor::last_scroll_offset(&harness.ctx, 1).unwrap_or(0.0) > 0.0,
            "the jumped-to match must be scrolled into view"
        );
        assert!(
            harness.ctx.memory(|memory| memory.has_focus(editor_id)),
            "the editor must get focus back so the caret is visible at the match end"
        );
    }

    #[test]
    fn jump_next_uses_the_word_under_a_collapsed_right_click() {
        let t = crate::i18n::tr(crate::Lang::En);
        let source = "alpha beta alpha gamma";
        let mut harness = Harness::new(source);
        crate::setup_fonts(&harness.ctx);
        let editor_id = egui::Id::new("draft_editor").with(1u64);
        harness.run(vec![]);
        let output = harness.run(vec![]);
        let (pos, galley) = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains(source) => {
                    Some((t.pos, t.galley.clone()))
                }
                _ => None,
            })
            .expect("body text");
        // No selection at all: right-click inside the second "alpha".
        let at = galley
            .pos_from_ccursor(egui::text::CCursor::new(11))
            .center();
        let menu = harness.open_body(pos + at.to_vec2());
        harness.click_menu(menu, t.jump_next);
        harness.run(vec![]);
        let state = egui::TextEdit::load_state(&harness.ctx, editor_id).unwrap();
        let range = state.cursor.char_range().expect("jump must select a match");
        assert_eq!(
            (
                range.primary.index.min(range.secondary.index),
                range.primary.index.max(range.secondary.index),
            ),
            (0, 5),
            "jumping from the second word must wrap to the first"
        );
        assert_eq!(
            range.primary.index, 5,
            "the caret must sit at the tail of the matched word"
        );
    }
}
