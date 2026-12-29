//! Viewport-windowed editing: only nearby lines are laid out by TextEdit.
use crate::{Palette, editor, i18n::Strings};
use eframe::egui;
use egui::{FontId, Stroke};
use std::ops::Range;

mod lines;

pub(crate) const THRESHOLD: usize = 256 * 1024;

pub(crate) fn needs_windowing(text: &str) -> bool {
    text.len() >= THRESHOLD
        || text.len() > LAYOUT_BYTES && text.split('\n').any(|line| line.len() > LAYOUT_BYTES)
}

#[derive(Clone, Default)]
pub(crate) struct State {
    pub(crate) active: bool,
    pub(crate) indexed_len: Option<usize>,
    lines: lines::Index,
    window: String,
    window_lines: Range<usize>,
    window_bytes: Range<usize>,
    projection: Vec<ProjectedLine>,
    projection_generation: Option<u64>,
    char_start: usize,
    cursor: Option<egui::text::CCursorRange>,
    pub(crate) characters: usize,
    pub(crate) newlines: crate::line_endings::Counts,
    pub(crate) utf16_units: usize,
    metrics_encoding: Option<crate::recovery::Encoding>,
    pub(crate) legacy_bytes: usize,
    pub(crate) legacy_invalid: usize,
    pub(crate) revision: u64,
    next_revision: u64,
    undo: Vec<Edit>,
    undo_limit: usize,
    redo: Vec<Edit>,
    wrap_key: Option<(u32, usize)>,
    wrap_next: usize,
    visual_starts: Vec<usize>,
    visual_rows: Vec<usize>,
    visual_width: Option<u32>,
    font_key: Option<(u32, u32, crate::typography::Spacing, u64, bool)>,
    fold_generation: Option<u64>,
    visible_lines: Vec<usize>,
    fingerprints: Vec<u64>,
    tool_edits: Vec<(Range<usize>, usize)>,
    pub(crate) split_edits: Option<Vec<(usize, usize, usize)>>,
    layout_limited: bool,
    wrap_incomplete: bool,
    #[cfg(test)]
    pub(crate) laid_out_bytes: usize,
    #[cfg(test)]
    pub(crate) window_builds: usize,
}

const HISTORY_BYTES: usize = 16 * 1024 * 1024;

/// Only display caches and cursor state vary with the pane. In particular, the
/// byte/character indexes and the edit history never move out of State.
#[derive(Clone, Default)]
pub(crate) struct Viewport {
    window: String,
    window_lines: Range<usize>,
    window_bytes: Range<usize>,
    projection: Vec<ProjectedLine>,
    projection_generation: Option<u64>,
    char_start: usize,
    cursor: Option<egui::text::CCursorRange>,
    wrap_key: Option<(u32, usize)>,
    wrap_next: usize,
    visual_starts: Vec<usize>,
    visual_rows: Vec<usize>,
    visual_width: Option<u32>,
    font_key: Option<(u32, u32, crate::typography::Spacing, u64, bool)>,
    fold_generation: Option<u64>,
    visible_lines: Vec<usize>,
    layout_limited: bool,
    wrap_incomplete: bool,
}

impl Viewport {
    pub(crate) fn invalidate(&mut self, cursor: Option<egui::text::CCursorRange>) {
        self.cursor = cursor;
        // A deletion can put the entire old window beyond EOF. The reuse
        // check runs before projection_generation is inspected.
        self.window_lines = 0..0;
        self.window_bytes = 0..0;
        self.projection_generation = None;
        self.wrap_key = None;
        self.visual_width = None;
    }
}

impl State {
    pub(crate) fn swap_view(&mut self, view: &mut Viewport) {
        macro_rules! exchange {
            ($($field:ident),+) => { $(std::mem::swap(&mut self.$field, &mut view.$field);)+ };
        }
        exchange!(window, window_lines, window_bytes, projection, projection_generation,
            char_start, cursor, wrap_key, wrap_next, visual_starts, visual_rows, visual_width,
            font_key, fold_generation, visible_lines, layout_limited, wrap_incomplete);
    }
}
// A small navigation cushion, not hundreds of potentially long JSONL rows.
const OVERSCAN_LINES: usize = 12;
const LAYOUT_BYTES: usize = 64 * 1024;
const LONG_LINE_COLUMNS: usize = 32 * 1024;

#[derive(PartialEq, Eq)]
enum CursorAction {
    None,
    Select,
    Reveal,
}

#[derive(PartialEq, Eq)]
enum InputMode {
    Native,
    Block,
    AfterPointer(crate::line_endings::LineEnding),
}

/// A mouse press can both give this widget focus and change its selection.
/// Let TextEdit hit-test the painted rows first. In particular a projected LF
/// can sit between source positions that are hundreds of thousands of bytes apart.
fn take_pointer_input(ui: &egui::Ui, id: egui::Id) -> Vec<egui::Event> {
    use egui::{Event, PointerButton::Primary};
    let input = |e: &Event| {
        editor::moves_cursor(e) || editor::select_all_key(e) || matches!(e, Event::Copy)
    };
    if !ui.is_enabled() || !ui.input(|i| {
        (i.pointer.button_pressed(Primary) || i.pointer.primary_down() || i.pointer.button_released(Primary))
            && i.events.iter().any(input)
    }) {
        return Vec::new();
    }
    let over_body = ui.ctx().read_response(id).is_some_and(|r| {
        r.dragged() || r.double_clicked() || r.triple_clicked() || editor::pointer_press(&r)
    });
    let over_gutter = ui.ctx().read_response(id.with("gutter"))
        .is_some_and(|r| r.dragged() || r.clicked() && !crate::editing::gutter_click(&r));
    if !over_body && !over_gutter { return Vec::new(); }
    ui.input_mut(|i| {
        // Do not retarget a commit or paste that arrived before the press.
        let start = i.events.iter().position(|e| matches!(e,
            Event::PointerButton { button: Primary, pressed: true, .. }
        )).map_or(0, |index| index + 1);
        i.events.extract_if(start.., |e| input(e)).collect()
    })
}

fn history_key(event: &egui::Event) -> Option<bool> {
    let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { return None };
    if !modifiers.command || modifiers.alt { return None; }
    match key {
        egui::Key::Z => Some(modifiers.shift),
        egui::Key::Y => Some(true),
        _ => None,
    }
}

fn document_boundary(event: &egui::Event) -> Option<bool> {
    let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { return None };
    if modifiers.alt { return None; }
    match key {
        egui::Key::Home | egui::Key::End if modifiers.ctrl => Some(*key == egui::Key::End),
        egui::Key::ArrowUp | egui::Key::ArrowDown if modifiers.command => Some(*key == egui::Key::ArrowDown),
        _ => None,
    }
}

/// One visible source line in a compact display buffer. Document cursor and
/// byte coordinates always remain in the original, unprojected text.
#[derive(Clone)]
struct ProjectedLine {
    line: usize,
    local_char: usize,
    global_char: usize,
    local_byte: usize,
    global_byte: usize,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Edit {
    start: usize,
    removed: String,
    inserted: String,
    before: u64,
    after: u64,
    cursor_before: Option<egui::text::CCursorRange>,
    cursor_after: Option<egui::text::CCursorRange>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct History {
    revision: u64,
    next_revision: u64,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl State {
    pub(crate) fn history(&self) -> History {
        History {
            revision: self.revision,
            next_revision: self.next_revision,
            undo: self.undo.clone(),
            redo: self.redo.clone(),
        }
    }

    pub(crate) fn restore_history(&mut self, history: History) {
        self.revision = history.revision;
        self.next_revision = history.next_revision;
        self.undo = history.undo;
        self.redo = history.redo;
    }
}

fn columns(text: &str) -> usize {
    text.chars()
        .map(|c| {
            if c == '\t' {
                4
            } else if c.is_ascii() {
                1
            } else {
                2
            }
        })
        .sum()
}

/// Count a line's scalars, UTF-16 code units and display columns together.
/// A chunk boundary can bisect a scalar: only its leading byte contributes.
#[derive(Default)]
struct LineMetrics {
    characters: usize,
    units: usize,
    columns: usize,
}

impl LineMetrics {
    fn add(&mut self, bytes: &[u8]) {
        if bytes.is_ascii() && !bytes.contains(&b'\t') {
            self.characters += bytes.len();
            self.units += bytes.len();
            self.columns += bytes.len();
            return;
        }
        for &byte in bytes {
            match byte {
                0x80..=0xbf => continue, // UTF-8 continuation
                b'\t' => self.columns += 4,
                0..=0x7f => self.columns += 1,
                _ => {
                    self.columns += 2;
                    self.units += usize::from(byte >= 0xf0); // surrogate pair
                }
            }
            self.characters += 1;
            self.units += 1;
        }
    }
}

/// Count the edited span in one pass. Only the LF immediately after the
/// span can change kind without being replaced (joining or splitting CRLF).
/// Include it in the newline counts on both sides, never in the text length.
#[derive(Default)]
struct EditMetrics {
    characters: usize,
    units: usize,
    newlines: crate::line_endings::Counts,
}

impl EditMetrics {
    fn measure(span: &str, mut previous_cr: bool, following_lf: bool) -> Self {
        let mut result = Self::default();
        for &byte in span.as_bytes() {
            if byte == b'\n' {
                if previous_cr {
                    result.newlines.crlf += 1;
                } else {
                    result.newlines.lf += 1;
                }
            }
            previous_cr = byte == b'\r';
            match byte {
                0x80..=0xbf => continue,
                0xf0.. => result.units += 2,
                _ => result.units += 1,
            }
            result.characters += 1;
        }
        if following_lf {
            if previous_cr {
                result.newlines.crlf += 1;
            } else {
                result.newlines.lf += 1;
            }
        }
        result
    }
}

/// The smallest UTF-8-boundary replacement between two viewport buffers.
pub(crate) fn difference(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let mut suffix = old[prefix..]
        .bytes()
        .rev()
        .zip(new[prefix..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    (prefix..old.len() - suffix, prefix..new.len() - suffix)
}

impl State {
    #[cfg(test)]
    pub(crate) fn wrapping_pending(&self) -> bool {
        self.wrap_incomplete
    }
    /// Install a worker-built document/index without rescanning the live text.
    /// Keep the existing delta history, with precisely one new undo point.
    pub(crate) fn commit_prepared(&mut self, text: &mut String, mut prepared: PreparedReplacement) {
        let _timing = crate::timing::phase("batch.publish");
        if let Some(mut edits) = self.split_edits.take() {
            edits.push((
                self.char_for_byte(text, prepared.edit.start),
                prepared.edit.removed.chars().count(),
                prepared.edit.inserted.chars().count(),
            ));
            prepared.state.split_edits = Some(edits);
        }
        self.next_revision += 1;
        prepared.edit.before = self.revision;
        prepared.edit.after = self.next_revision;
        prepared.edit.cursor_before = self.cursor;
        prepared.state.revision = self.next_revision;
        prepared.state.next_revision = self.next_revision;
        prepared.state.cursor = prepared.edit.cursor_after;
        prepared.state.undo_limit = self.undo_limit;
        prepared.state.undo = std::mem::take(&mut self.undo);
        prepared.state.undo.push(prepared.edit);
        prepared.state.trim_history();
        *text = prepared.text;
        *self = prepared.state;
    }
    pub(crate) fn prepare_loaded(&mut self, text: &str) {
        self.index(text);
        self.active = true;
    }

    /// Cancelled builds never install a partial index in a document.
    pub(crate) fn for_open(text: &str, cancelled: impl FnMut() -> bool) -> Option<Self> {
        let mut state = Self::default();
        if !state.build_index(text, cancelled) {
            return None;
        }
        state.active = true;
        Some(state)
    }

    pub(crate) fn line_fingerprints(&self) -> &[u64] {
        &self.fingerprints
    }
    /// Import native undo points once when switching renderers; retain bounded
    /// deltas afterwards, not the native editor's full document snapshots.
    pub(crate) fn import_history(
        &mut self,
        ctx: &egui::Context,
        id: u64,
        text: &str,
        cursor: Option<egui::text::CCursorRange>,
        saved: Option<&str>,
    ) -> Option<u64> {
        let id = egui::Id::new("draft_editor").with(id);
        let split_edits = self.split_edits.take();
        *self = Self::default();
        // A restored inactive tab has never had a TextEdit. Index it directly
        // without making several document-sized copies for an empty history.
        let Some(mut native) = egui::TextEdit::load_state(ctx, id) else {
            self.index(text);
            self.cursor = cursor;
            self.split_edits = split_edits;
            return (saved == Some(text)).then_some(0);
        };
        let mut undoer = native.undoer();
        let mut current = (cursor.unwrap_or_default(), text.to_owned());
        let mut points = vec![current.clone()];
        while let Some(previous) = undoer.undo(&current).cloned() {
            if previous.1 != current.1 {
                points.push(previous.clone());
            }
            current = previous;
        }
        points.reverse();
        let mut points = points.into_iter();
        let (mut before, mut working) = points.next().expect("current editor state");
        let mut saved_revision = (saved == Some(working.as_str())).then_some(0);
        for (after, next) in points {
            let (old, new) = difference(&working, &next);
            self.record(
                &mut working,
                old,
                next[new].to_owned(),
                Some(before),
                Some(after),
            );
            if saved == Some(working.as_str()) {
                saved_revision = Some(self.revision);
            }
            before = after;
        }
        self.index(text);
        self.cursor = cursor;
        self.tool_edits.clear(); // These edits already happened in the native editor.
        self.split_edits = split_edits;
        native.clear_undoer();
        native.store(ctx, id);
        saved_revision
    }
    pub(crate) fn line_start(&mut self, text: &str, line: usize) -> Option<usize> {
        self.index(text);
        self.lines.get(line).map(|l| l.character)
    }
    pub(crate) fn take_tool_edits(&mut self) -> Vec<(Range<usize>, usize)> {
        std::mem::take(&mut self.tool_edits)
    }
    pub(crate) fn external_replace(
        &mut self,
        text: &mut String,
        range: Range<usize>,
        inserted: String,
    ) {
        self.index(text);
        let start = self.char_for_byte(text, range.start);
        let after = Some(egui::text::CCursorRange::one(egui::text::CCursor::new(
            start + inserted.chars().count(),
        )));
        self.record(text, range, inserted, self.cursor, after);
        self.cursor = after;
    }
    pub(crate) fn invalidate_window(&mut self) {
        self.window_lines = 0..0;
        self.projection_generation = None;
    }
    pub(crate) fn set_tool_cursor(&mut self, cursor: egui::text::CCursorRange) {
        self.cursor = Some(cursor);
        if let Some(edit) = self.undo.last_mut() {
            edit.cursor_after = Some(cursor);
        }
    }
    pub(crate) fn tool_cursor(&self) -> Option<egui::text::CCursorRange> {
        self.cursor
    }
    fn index(&mut self, text: &str) {
        if self.indexed_len == Some(text.len()) {
            return;
        }
        self.build_index(text, || false);
    }

    fn build_index(&mut self, text: &str, mut cancelled: impl FnMut() -> bool) -> bool {
        const BLOCK: usize = 256 * 1024;
        self.lines = lines::Index::default();
        self.fingerprints.clear();
        self.visual_rows.clear();
        self.characters = 0;
        self.utf16_units = 0;
        self.newlines = Default::default();
        let mut start = 0;
        let mut next_check = 0;
        for raw in text.split('\n') {
            if start >= next_check {
                if cancelled() {
                    return false;
                }
                next_check = start + BLOCK;
            }
            // Match editor::line_ranges (trim a final CR for display) and
            // changes::lines (keep the CR in the saved-line fingerprint).
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            let end = start + raw.len();
            let mut metrics = LineMetrics::default();
            if line.len() <= BLOCK {
                metrics.add(line.as_bytes());
            } else {
                for chunk in line.as_bytes().chunks(BLOCK) {
                    if cancelled() {
                        return false;
                    }
                    metrics.add(chunk);
                }
            }
            self.lines.push(lines::Line {
                byte: start,
                character: self.characters,
                len: line.len(),
                columns: metrics.columns,
            });
            self.fingerprints.push(crate::changes::fingerprint(raw));
            let has_lf = end < text.len();
            let has_cr = line.len() != raw.len();
            let terminators = usize::from(has_cr) + usize::from(has_lf);
            self.characters += metrics.characters + terminators;
            self.utf16_units += metrics.units + terminators;
            if has_lf {
                if has_cr {
                    self.newlines.crlf += 1;
                } else {
                    self.newlines.lf += 1;
                }
            }
            start = end + 1;
        }
        self.indexed_len = Some(text.len());
        self.wrap_key = None;
        true
    }

    fn line_for_char(&self, character: usize) -> usize {
        self.lines.for_char(character)
    }

    /// With a live index, count characters only within the nearest end of this line.
    pub(crate) fn char_for_byte(&self, text: &str, byte: usize) -> usize {
        if self.indexed_len != Some(text.len()) {
            return text[..byte].chars().count();
        }
        let line = self.line_for_byte(byte);
        let current = self.lines.at(line);
        let next = self.lines.get(line + 1);
        let first = current.byte;
        let last = next.map_or(text.len(), |l| l.byte);
        let start = current.character;
        let end = next.map_or(self.characters, |l| l.character);
        if last - first == end - start {
            start + (byte - first)
        } else if byte - first <= last - byte {
            start + text[first..byte].chars().count()
        } else {
            end - text[byte..last].chars().count()
        }
    }

    pub(crate) fn line_byte_start(&self, line: usize) -> usize {
        self.lines
            .get(line)
            .map_or(self.indexed_len.unwrap_or_default(), |l| l.byte)
    }

    fn line_char_start(&self, line: usize) -> usize {
        self.lines.get(line).map_or(self.characters, |l| l.character)
    }

    /// A truncated row still has a real line break and neighbours. Keep their
    /// starts in the same galley so the caret, hit testing and IME use the same
    /// coordinates. The source span may be huge; only copy bounded row slices.
    fn project_window(&mut self, text: &str, window: Range<usize>, start: usize, limited: bool) {
        let visible = &self.visible_lines;
        let rows = if visible.is_empty() {
            window.clone()
        } else {
            visible.partition_point(|&l| l < window.start)..visible.partition_point(|&l| l < window.end)
        };
        let mut display = String::new();
        let mut characters = 0;
        let last = rows.end;
        // Reserve up to half the budget for the prefixes of neighbouring
        // rows, including their separators. Keep the caret's half-page intact.
        let prefix = (LAYOUT_BYTES / 2 / rows.len().max(1)).clamp(1, 1024);
        for index in rows {
            let line = self.visible_line(index);
            if !self.projection.is_empty() {
                display.push('\n');
                characters += 1;
            }
            let source = self.lines.at(line);
            let byte = source.byte.max(start);
            let character = if byte == source.byte { source.character } else { self.char_start };
            self.projection.push(ProjectedLine {
                line, local_char: characters, global_char: character,
                local_byte: display.len(), global_byte: byte,
            });
            // Keep CR before LF for exact offsets in complete rows. Reserve
            // space for following rows before slicing, even for a final empty row.
            let mut end = self.lines.get(line + 1).map_or(text.len(), |l| l.byte - 1);
            if limited {
                let following = last - index - 1;
                let available = LAYOUT_BYTES.saturating_sub(display.len());
                let reserve = following * prefix;
                end = text.floor_char_boundary(end.min(byte + available.saturating_sub(reserve)));
            }
            let value = &text[byte..end];
            display.push_str(value);
            characters += value.chars().count();
        }
        self.window = display;
    }

    fn local_char(&self, global: usize) -> usize {
        let rows = &self.projection;
        let at = rows.partition_point(|line| line.global_char <= global).saturating_sub(1);
        let Some(row) = rows.get(at) else { return global.saturating_sub(self.char_start) };
        let local = row.local_char + global.saturating_sub(row.global_char);
        // A word that ends in the omitted tail still ends on this row. Only
        // the actual next line's start maps past the displayed newline.
        rows.get(at + 1).map_or(local, |next| local.min(next.local_char - 1))
    }

    fn global_char(&self, local: usize) -> usize {
        let at = self.projection.partition_point(|line| line.local_char <= local).saturating_sub(1);
        self.projection.get(at).map_or(self.char_start + local, |row| {
            row.global_char + (local - row.local_char)
        })
    }

    fn global_byte(&self, local: usize) -> usize {
        let at = self.projection.partition_point(|line| line.local_byte <= local).saturating_sub(1);
        self.projection.get(at).map_or(self.window_bytes.start + local, |row| {
            row.global_byte + (local - row.local_byte)
        })
    }

    fn local_selection(&self, mut cursor: egui::text::CCursorRange) -> egui::text::CCursorRange {
        let length = self.window.chars().count();
        cursor.primary.index = self.local_char(cursor.primary.index).min(length);
        cursor.secondary.index = self.local_char(cursor.secondary.index).min(length);
        cursor
    }

    fn click_selection(&self, text: &str, index: usize, whole_line: bool) -> egui::text::CCursorRange {
        let at = self.global_char(index);
        if whole_line {
            let line = self.line_for_char(at);
            editor::char_selection(self.line_char_start(line)..self.line_char_start(line + 1))
        } else {
            let byte = self.global_byte(crate::text_tools::byte_at(&self.window, index));
            editor::char_selection(editor::word_at_byte(text, byte, at))
        }
    }

    pub(crate) fn byte_for_char(&self, text: &str, character: usize) -> usize {
        let line = self.line_for_char(character);
        let Some(current) = self.lines.get(line) else {
            return crate::text_tools::byte_at(text, character);
        };
        let next = self.lines.get(line + 1);
        let byte = current.byte;
        let next_byte = next.map_or(text.len(), |l| l.byte);
        let first_char = current.character;
        let next_char = next.map_or(self.characters, |l| l.character);
        // Equal UTF-8 byte and scalar counts prove this indexed line is ASCII.
        // No repeated is_ascii scan and no O(line length) nth() near its end.
        if next_byte - byte == next_char - first_char {
            return byte + character.saturating_sub(first_char).min(next_byte - byte);
        }
        let local = character.saturating_sub(first_char);
        if local > (next_char - first_char) / 2 {
            let remaining = next_char.saturating_sub(character);
            return if remaining == 0 { next_byte } else {
                text[byte..next_byte].char_indices().rev().nth(remaining - 1)
                    .map_or(byte, |(at, _)| byte + at)
            };
        }
        byte + crate::text_tools::byte_at(&text[byte..next_byte], local)
    }

    fn global_selection_input(
        &mut self,
        text: &mut String,
        ctx: &egui::Context,
        mode: InputMode,
        events: &mut Vec<egui::Event>,
    ) -> (bool, CursorAction) {
        let mut changed = false;
        let mut action = CursorAction::None;
        // TextEdit receives retained events only after this document-level
        // pass. A document command cannot overtake earlier edits, even when
        // the old selection is small enough for native editing.
        let last_global = events.iter().rposition(|event| {
            editor::select_all_key(event) || history_key(event).is_some() || document_boundary(event).is_some()
                || matches!(event, egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: true, .. })
        });
        for (index, event) in std::mem::take(events).into_iter().enumerate() {
            if let Some(redo) = history_key(&event) {
                if self.undo(text, redo) {
                    changed = true;
                    action = CursorAction::None;
                }
                continue;
            }
            if mode == InputMode::Block {
                events.push(event);
                continue;
            }
            if editor::select_all_key(&event) {
                self.cursor = Some(editor::char_selection(0..self.characters));
                action = CursorAction::Select;
                continue;
            }
            let cursor = self.cursor.unwrap_or_default();
            // Copy the document range even if both ends are outside the
            // current galley. Don't relocate the window to do this.
            if matches!(event, egui::Event::Copy) && cursor.primary.index != cursor.secondary.index
                && !events.iter().any(editor::moves_cursor)
            {
                let [a, b] = cursor.sorted().map(|c| self.byte_for_char(text, c.index));
                ctx.copy_text(text[a..b].to_owned());
                continue;
            }
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = &event
            {
                use egui::Key::*;
                let target = if let Some(end) = document_boundary(&event) {
                    Some(if end { self.characters } else { 0 })
                } else if self.layout_limited && (matches!(key, Home | End)
                    || modifiers.mac_cmd && matches!(key, ArrowLeft | ArrowRight)) {
                    let line = self.line_for_char(cursor.primary.index);
                    Some(if matches!(key, Home | ArrowLeft) {
                        self.line_char_start(line)
                    } else {
                        self.char_for_byte(text, self.lines.at(line).range().end)
                    })
                } else {
                    None
                };
                if let Some(target) = target {
                    let anchor = if modifiers.shift { cursor.secondary.index } else { target };
                    self.cursor = Some(editor::char_selection(anchor..target));
                    action = if anchor != target && target != cursor.primary.index {
                        CursorAction::Select
                    } else {
                        CursorAction::Reveal
                    };
                    continue;
                }
            }
            // A bounded local selection remains native. Wider selections are
            // document state, never a request to lay out all selected text.
            if mode == InputMode::Native && cursor.primary.index.abs_diff(cursor.secondary.index) < 4096 && !self.layout_limited
                && last_global.is_none_or(|last| index >= last)
            {
                events.push(event);
                continue;
            }
            let mut first_character = cursor.primary.index.min(cursor.secondary.index);
            let mut last_character = cursor.primary.index.max(cursor.secondary.index);
            let empty = first_character == last_character;
            // Only the explicit line menu operates on an unselected line.
            if empty && matches!(event, egui::Event::Copy | egui::Event::Cut) {
                continue;
            }
            if empty
                && let egui::Event::Key {
                    key, pressed: true, ..
                } = &event
            {
                match key {
                    egui::Key::Backspace => first_character = first_character.saturating_sub(1),
                    egui::Key::Delete => last_character = (last_character + 1).min(self.characters),
                    _ => {}
                }
            }
            let cutting = matches!(event, egui::Event::Cut);
            let inserted = match event {
                egui::Event::Cut => String::new(),
                egui::Event::Text(value) if value.is_empty() || value == "\r" || value == "\n" => continue,
                egui::Event::Paste(value) if value.is_empty() => continue,
                egui::Event::Text(value) | egui::Event::Paste(value) => value,
                // Preedit never mutates the document cursor. A later commit
                // must use the live view, even after a jump or peer edit.
                egui::Event::Ime(egui::ImeEvent::Commit(value)) => {
                    // Clear the disposable preview even when the document
                    // (rather than TextEdit) applies this commit.
                    events.push(egui::Event::Ime(egui::ImeEvent::Disabled));
                    if value.is_empty() || value == "\r" || value == "\n" { continue; }
                    value
                }
                egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. }
                    if modifiers.is_none() && let InputMode::AfterPointer(ending) = mode => {
                    let line = self.lines.at(self.line_for_char(first_character));
                    ending.newline(crate::indentation::inherited(&text[line.range()], first_character - line.character))
                }
                egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. }
                    if modifiers.is_none() && matches!(mode, InputMode::AfterPointer(_)) => "\t".into(),
                egui::Event::Key {
                    key: egui::Key::Backspace | egui::Key::Delete,
                    pressed: true,
                    ..
                } => String::new(),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if matches!(
                    key,
                    egui::Key::ArrowLeft
                        | egui::Key::ArrowRight
                        | egui::Key::ArrowUp
                        | egui::Key::ArrowDown
                        | egui::Key::Home
                        | egui::Key::End
                        | egui::Key::PageUp
                        | egui::Key::PageDown
                        | egui::Key::Escape
                ) =>
                {
                    let mut primary = cursor.primary.index;
                    let line = self.line_for_char(primary);
                    let line_start = self.line_char_start(line);
                    primary = match key {
                        egui::Key::ArrowLeft => {
                            if modifiers.shift || empty {
                                primary.saturating_sub(1)
                            } else {
                                cursor.primary.index.min(cursor.secondary.index)
                            }
                        }
                        egui::Key::ArrowRight => {
                            if modifiers.shift || empty {
                                (primary + 1).min(self.characters)
                            } else {
                                cursor.primary.index.max(cursor.secondary.index)
                            }
                        }
                        egui::Key::Home => line_start,
                        egui::Key::End => self.char_for_byte(text, self.lines.at(line).range().end),
                        egui::Key::Escape => primary,
                        _ => {
                            let step = if matches!(key, egui::Key::PageUp | egui::Key::PageDown) {
                                20
                            } else {
                                1
                            };
                            let target = if matches!(key, egui::Key::ArrowUp | egui::Key::PageUp) {
                                line.saturating_sub(step)
                            } else {
                                (line + step).min(self.line_count() - 1)
                            };
                            let target = self.lines.at(target);
                            target.character
                                + (primary - line_start).min(text[target.range()].chars().count())
                        }
                    };
                    self.cursor = Some(egui::text::CCursorRange::two(
                        if modifiers.shift && key != egui::Key::Escape {
                            cursor.secondary
                        } else {
                            egui::text::CCursor::new(primary)
                        },
                        egui::text::CCursor::new(primary),
                    ));
                    action = if editor::extends_to_boundary(key, modifiers)
                        && primary != cursor.secondary.index && primary != cursor.primary.index {
                        CursorAction::Select
                    } else {
                        CursorAction::Reveal
                    };
                    continue;
                }
                other => {
                    events.push(other);
                    continue;
                }
            };
            if first_character == last_character && inserted.is_empty() { continue; }
            let start = self.byte_for_char(text, first_character);
            let end = self.byte_for_char(text, last_character);
            let mut range = start..end;
            if empty && inserted.is_empty() {
                range = crate::line_endings::join_range(text, range);
                first_character -= start - range.start;
            }
            if cutting {
                ctx.copy_text(text[start..end].to_owned());
            }
            let after = egui::text::CCursorRange::one(egui::text::CCursor::new(
                first_character + inserted.chars().count(),
            ));
            self.record(text, range, inserted, Some(cursor), Some(after));
            self.cursor = Some(after);
            changed = true;
            // Reveal a replacement at the start of an off-screen selection.
            // Plain typing in a chunk must not center the row on every key.
            if !empty {
                action = CursorAction::Reveal;
            }
        }
        (changed, action)
    }

    /// Rescan touched logical lines only; shift the compact suffix metadata, not its text.
    fn replace(&mut self, text: &mut String, range: Range<usize>, replacement: &str) {
        self.tool_edits.push((range.clone(), replacement.len()));
        self.index(text);
        let first = self.line_for_byte(range.start);
        let last = self.line_for_byte(range.end);
        let first_line = self.lines.at(first);
        let start = first_line.byte;
        let old_end = self.line_byte_start(last + 1);
        let byte_delta = replacement.len() as isize - range.len() as isize;
        let previous_cr = text[..range.start].ends_with('\r');
        let following_lf = text[range.end..].starts_with('\n');
        let old = EditMetrics::measure(&text[range.clone()], previous_cr, following_lf);
        let new = EditMetrics::measure(replacement, previous_cr, following_lf);
        let inserted = new.characters;
        let removed = old.characters;
        let char_delta = inserted as isize - removed as isize;
        if let Some(edits) = &mut self.split_edits {
            let at = first_line.character + text[start..range.start].chars().count();
            edits.push((at, removed, inserted));
        }
        let units_delta = new.units as isize - old.units as isize;
        if let Some(encoding) = self.metrics_encoding {
            let (added, added_invalid) = encoding.legacy_metrics(replacement);
            let (removed, removed_invalid) = encoding.legacy_metrics(&text[range.clone()]);
            self.legacy_bytes = self.legacy_bytes + added - removed;
            self.legacy_invalid = self.legacy_invalid + added_invalid - removed_invalid;
        }
        // Freshly decoded buffers typically have no spare capacity. A single
        // keystroke must not reserve another copy of every open large file.
        // Keep room for subsequent typing and avoid reallocating on every edit.
        if text.len() >= THRESHOLD && byte_delta > 0 {
            let growth = byte_delta as usize;
            if growth > text.capacity() - text.len() {
                let spare = (text.len() / 16).clamp(64 * 1024, 1024 * 1024);
                if text.try_reserve_exact(growth + spare).is_err() {
                    text.reserve_exact(growth);
                }
            }
        }
        text.replace_range(range, replacement);
        self.newlines.lf = self.newlines.lf + new.newlines.lf - old.newlines.lf;
        self.newlines.crlf = self.newlines.crlf + new.newlines.crlf - old.newlines.crlf;
        // The total newline delta tells us exactly how many lines replace
        // this span. A trailing LF before an untouched suffix belongs here,
        // but the next empty split field belongs to the suffix.
        let new_lines =
            self.newlines.lf + self.newlines.crlf + 1 - (self.line_count() - (last + 1 - first));
        let end = old_end.saturating_add_signed(byte_delta);
        let mut raw_lines = text[start..end].split('\n');
        let mut byte = start;
        let mut chars = first_line.character;
        // Move the untouched suffix once and fill the gap while indexing.
        // A dense paste can have millions of rows; a second fingerprint
        // vector for the inserted span used to coexist with the final one.
        let same_rows =
            new_lines == last - first + 1 && self.wrap_key == Some((0, self.line_count()));
        let old_tail = last + 1;
        let new_tail = first + new_lines;
        let old_len = self.fingerprints.len();
        let new_len = new_tail + (old_len - old_tail);
        if new_tail > old_tail {
            self.fingerprints.resize(new_len, 0);
        }
        if new_tail != old_tail {
            self.fingerprints.copy_within(old_tail..old_len, new_tail);
            self.fingerprints.truncate(new_len);
        }
        let lines = self.fingerprints[first..new_tail].iter_mut().map(|fingerprint| {
            let raw = raw_lines.next().expect("newline count matches edited span");
            let content = raw.strip_suffix('\r').unwrap_or(raw);
            *fingerprint = crate::changes::fingerprint(raw);
            let mut metrics = LineMetrics::default();
            metrics.add(content.as_bytes());
            let line = lines::Line {
                byte,
                character: chars,
                len: content.len(),
                columns: metrics.columns,
            };
            byte += raw.len() + 1;
            chars += metrics.characters + (raw.len() - content.len()) + 1;
            line
        });
        // Unwrapped lines always occupy one row. If the line count is stable,
        // both the visual offsets and the list of visible lines are reusable.
        self.lines
            .replace(first..last + 1, lines, byte_delta, char_delta);
        if !same_rows {
            if self.visual_rows.len() > last {
                self.visual_rows
                    .splice(first..=last, std::iter::repeat_n(0, new_lines));
            }
            self.wrap_next = self.wrap_next.min(first);
            self.fold_generation = None;
            self.wrap_key = None;
        }
        self.characters = self.characters.saturating_add_signed(char_delta);
        self.utf16_units = self.utf16_units.saturating_add_signed(units_delta);
        self.indexed_len = Some(text.len());
        self.invalidate_window();
    }

    fn record(
        &mut self,
        text: &mut String,
        range: Range<usize>,
        inserted: String,
        before: Option<egui::text::CCursorRange>,
        after: Option<egui::text::CCursorRange>,
    ) {
        self.next_revision += 1;
        let edit = Edit {
            start: range.start,
            removed: text[range.clone()].to_owned(),
            inserted,
            before: self.revision,
            after: self.next_revision,
            cursor_before: before,
            cursor_after: after,
        };
        self.replace(text, range, &edit.inserted);
        self.revision = edit.after;
        self.redo.clear();
        self.undo.push(edit);
        self.trim_history();
    }

    fn trim_history(&mut self) {
        let mut size: usize = self
            .undo
            .iter()
            .map(|e| e.removed.len() + e.inserted.len())
            .sum();
        while self.undo.len() > 1
            && (size > HISTORY_BYTES
                || self.undo.len()
                    > if self.undo_limit == 0 {
                        crate::undo_settings::DEFAULT
                    } else {
                        self.undo_limit
                    })
        {
            let removed = self.undo.remove(0);
            size -= removed.removed.len() + removed.inserted.len();
        }
    }

    pub(crate) fn undo(&mut self, text: &mut String, redo: bool) -> bool {
        let Some(edit) = (if redo { &mut self.redo } else { &mut self.undo }).pop() else {
            return false;
        };
        if redo {
            self.replace(
                text,
                edit.start..edit.start + edit.removed.len(),
                &edit.inserted,
            );
            self.revision = edit.after;
            self.cursor = edit.cursor_after;
            self.undo.push(edit);
        } else {
            self.replace(
                text,
                edit.start..edit.start + edit.inserted.len(),
                &edit.removed,
            );
            self.revision = edit.before;
            self.cursor = edit.cursor_before;
            self.redo.push(edit);
        }
        true
    }

    pub(crate) fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub(crate) fn bookmark_bounds(&self, line: usize, len: usize) -> (usize, usize) {
        (
            self.lines.get(line).map_or(len, |l| l.byte),
            self.lines.get(line + 1).map_or(len + 1, |l| l.byte),
        )
    }

    pub(crate) fn line_for_byte(&self, byte: usize) -> usize {
        self.lines.for_byte(byte)
    }

    pub(crate) fn set_encoding(&mut self, text: &str, encoding: crate::recovery::Encoding) {
        let encoding = encoding.is_legacy().then_some(encoding);
        if self.metrics_encoding != encoding {
            self.metrics_encoding = encoding;
            (self.legacy_bytes, self.legacy_invalid) =
                encoding.map_or((0, 0), |e| e.legacy_metrics(text));
        }
    }
    pub(crate) fn install_encoding_metrics(
        &mut self,
        encoding: crate::recovery::Encoding,
        metrics: (usize, usize),
    ) {
        self.metrics_encoding = encoding.is_legacy().then_some(encoding);
        (self.legacy_bytes, self.legacy_invalid) = metrics;
    }

    fn clear_lines(&mut self, text: &mut String, selection: (usize, usize)) {
        let range = self.lines.at(selection.0).byte..self.lines.at(selection.1).range().end;
        let mut cleared = String::new();
        let mut previous = self.lines.at(selection.0);
        for line in self.lines.iter(selection.0 + 1..selection.1 + 1) {
            cleared.push_str(&text[previous.range().end..line.byte]);
            previous = line;
        }
        let cursor = Some(egui::text::CCursorRange::one(egui::text::CCursor::new(
            self.lines.at(selection.0).character,
        )));
        self.record(text, range, cleared, self.cursor, cursor);
        self.cursor = cursor;
    }

    fn visual_index(
        &mut self,
        ui: &egui::Ui,
        text: &str,
        font: &FontId,
        pal: &Palette,
        width: f32,
        wrap: bool,
    ) {
        let spacing = crate::typography::Spacing::current(ui.ctx());
        let font_key = (
            font.size.to_bits(),
            ui.pixels_per_point().to_bits(),
            spacing,
            crate::fonts::workspace_revision(ui.ctx()),
            font.family == egui::FontFamily::Monospace,
        );
        if self.font_key != Some(font_key) {
            self.font_key = Some(font_key);
            self.wrap_key = None;
            self.visual_width = None;
            self.invalidate_window();
        }
        let key = (if wrap { width.to_bits() } else { 0 }, self.line_count());
        if self.wrap_key == Some(key) {
            return;
        }
        // Without wrapping, all heights are implicitly one. Only collapsed
        // folds need a mapping from visual rows to logical lines.
        if !wrap {
            self.visual_rows = Vec::new();
            self.wrap_next = key.1;
            self.wrap_incomplete = false;
            self.visual_width = Some(0);
            self.wrap_key = Some(key);
            self.fold_generation = None;
            return;
        }
        // A width change invalidates every layout; edits invalidate touched lines only.
        if self.visual_width != Some(key.0) || self.visual_rows.len() != self.line_count() {
            self.visual_rows = vec![0; self.line_count()];
            self.wrap_next = 0;
            self.fold_generation = None;
        }
        self.visual_width = Some(key.0);
        let _timing = crate::timing::phase("layout.wrap_slice");
        {
            // Resume at the first pending line. Charging an already measured
            // prefix against the next slice can prevent progress indefinitely.
            let metrics = spacing.metrics(ui, font);
            let started = std::time::Instant::now();
            let mut measured = false;
            while self.wrap_next < self.line_count() {
                let i = self.wrap_next;
                if self.visual_rows[i] != 0 {
                    self.wrap_next += 1;
                    continue;
                }
                if measured && started.elapsed() >= std::time::Duration::from_millis(3) {
                    break;
                }
                let mut job = egui::text::LayoutJob::simple(
                    text[self.lines.at(i).range()].to_owned(),
                    font.clone(),
                    pal.text_main,
                    width,
                );
                job.wrap.break_anywhere = true;
                metrics.apply(&mut job);
                let rows = ui.painter().layout_job(job).rows.len().max(1);
                self.visual_rows[i] = rows;
                if rows > 1 {
                    // fold_index already counts unmeasured lines as one row.
                    self.fold_generation = None;
                }
                self.wrap_next += 1;
                measured = true;
            }
        }
        self.wrap_incomplete = self.wrap_next < self.line_count();
        self.wrap_key = (!self.wrap_incomplete).then_some(key);
        if self.wrap_incomplete {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    fn fold_index(&mut self, folds: &crate::json_plugin::Folds) {
        if self.fold_generation == Some(folds.generation) {
            return;
        }
        self.fold_generation = Some(folds.generation);
        if self.visual_rows.is_empty() && !folds.has_collapsed() {
            self.visual_starts = Vec::new();
            self.visible_lines = Vec::new();
            return;
        }
        let mut rows = 0;
        self.visual_starts.clear();
        self.visible_lines.clear();
        for line in 0..self.line_count() {
            self.visual_starts.push(rows);
            if !folds.hidden(line) {
                self.visible_lines.push(line);
                rows += self.visual_rows.get(line).copied().unwrap_or(1).max(1);
            }
        }
        self.visual_starts.push(rows);
    }

    fn visual_start(&self, line: usize) -> usize {
        self.visual_starts.get(line).copied().unwrap_or(line)
    }

    fn visual_total(&self) -> usize {
        self.visual_starts
            .last()
            .copied()
            .unwrap_or_else(|| self.line_count())
    }

    // Empty maps represent the identity layout. Keep row mapping shared by
    // the viewport, gutter and minimap, including the frame of a deletion.
    fn line_at_row(&self, row: usize) -> usize {
        let last = self.line_count().saturating_sub(1);
        if self.visible_lines.is_empty() {
            return row.min(last);
        }
        let at = self
            .visible_lines
            .partition_point(|&line| self.visual_starts[line] <= row);
        self.visible_lines[at.saturating_sub(1)].min(last)
    }

    fn visible_window(&self, first: usize, end: usize) -> (Range<usize>, Range<usize>) {
        if self.visible_lines.is_empty() {
            let window =
                first.saturating_sub(OVERSCAN_LINES)..(end + OVERSCAN_LINES).min(self.line_count());
            return (first..end, window);
        }
        let start = self.visible_lines.partition_point(|&line| line < first);
        let end = self.visible_lines.partition_point(|&line| line < end);
        let left = start.saturating_sub(OVERSCAN_LINES);
        let right = (end + OVERSCAN_LINES).min(self.visible_lines.len());
        (
            start..end,
            self.visible_lines[left]..self.visible_lines[right - 1] + 1,
        )
    }

    fn visible_line(&self, index: usize) -> usize {
        self.visible_lines.get(index).copied().unwrap_or(index)
    }
}

pub(crate) struct PreparedReplacement {
    text: String,
    state: State,
    edit: Edit,
}

pub(crate) fn prepare_replacement(
    source: &str,
    range: Range<usize>,
    inserted: String,
    cursor: egui::text::CCursorRange,
    encoding: crate::recovery::Encoding,
) -> PreparedReplacement {
    prepare_replacement_checked(source, range, inserted, cursor, encoding, || false)
        .expect("uninterruptible replacement")
}

pub(crate) fn prepare_replacement_checked(
    source: &str,
    range: Range<usize>,
    inserted: String,
    cursor: egui::text::CCursorRange,
    encoding: crate::recovery::Encoding,
    cancelled: impl Fn() -> bool,
) -> Option<PreparedReplacement> {
    let _timing = crate::timing::phase("batch.output_and_index");
    if cancelled() { return None; }
    let mut text = String::with_capacity(source.len() - range.len() + inserted.len());
    text.push_str(&source[..range.start]);
    text.push_str(&inserted);
    text.push_str(&source[range.end..]);
    let mut state = State::for_open(&text, &cancelled)?;
    state.set_encoding(&text, encoding);
    if cancelled() { return None; }
    Some(PreparedReplacement {
        text,
        state,
        edit: Edit {
            start: range.start,
            removed: source[range].to_owned(),
            inserted,
            before: 0,
            after: 0,
            cursor_before: None,
            cursor_after: Some(cursor),
        },
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn show(
    ui: &mut egui::Ui,
    text: &mut String,
    state: &mut editor::EditorState,
    file_id: u64,
    pal: &Palette,
    focus: bool,
    t: &Strings,
) -> bool {
    let _timing = crate::timing::phase("editor.large");
    state.large.active = true;
    state.large.undo_limit = crate::undo_settings::limit(ui.ctx());
    state.large.trim_history();
    if state.large.redo.len() > state.large.undo_limit {
        let excess = state.large.redo.len() - state.large.undo_limit;
        state.large.redo.drain(..excess);
    }
    let id = egui::Id::new("large_editor").with(file_id);
    state.large.index(text);
    // Find, jump and peer commands have already chosen the insertion point.
    // Apply it before any document-level input, including Enter and IME.
    let pending = state.pending_selection.take();
    if let Some(range) = &pending {
        let len = state.large.characters;
        state.large.cursor = Some(editor::char_selection(range.start.min(len)..range.end.min(len)));
        state.large.invalidate_window();
    }
    if state.read_only { crate::editing::protect_input(ui.ctx(), id, focus); }
    let typing_input = crate::typing_effects::input(ui.ctx(), id, state.composing);
    let mut after_pointer = if state.read_only || state.split_peer {
        Vec::new()
    } else {
        take_pointer_input(ui, id)
    };
    if ui.is_enabled() {
        state.line_ending.remap_enter(
            ui.ctx(),
            id,
            &mut state.composing,
            state.large.cursor,
            |character| {
                let line = state.large.lines.at(state.large.line_for_char(character));
                crate::indentation::inherited(&text[line.range()], character - line.character)
            },
        );
    }
    let fold_selection = state
        .folds
        .prepare_input(ui, pending.is_some(), id);
    if pending.is_some() && !fold_selection || !state.folds.has_collapsed() {
        state.fold_scroll_extent = 0.0;
    }
    let folds = state.folds.clone();
    let fold_w = folds.width();
    editor::scroll_style(ui, pal);
    let font = state.document_font(ui);
    let gutter_font = state.gutter_font();
    let mut tools = state.tools.clone();
    if let Some(render) = &tools.workspace {
        render.apply_style(ui);
    }
    let colors = tools.workspace.as_ref().map(|r| r.colors);
    let gutter_bg = editor::gutter_background(colors.map_or(pal.bg_window, |c| c.background));
    let metrics = crate::typography::Spacing::current(ui.ctx()).metrics(ui, &font);
    let row_height = metrics.height;
    let probe = ui
        .painter()
        .layout_no_wrap("0000000000".to_owned(), font.clone(), pal.text_main);
    let digit_w = probe.rows[0].glyphs[1].pos.x - probe.rows[0].glyphs[0].pos.x + metrics.gap;
    let number_probe =
        ui.painter()
            .layout_no_wrap("0000000000".to_owned(), gutter_font.clone(), pal.text_faint);
    let number_digit_w =
        number_probe.rows[0].glyphs[1].pos.x - number_probe.rows[0].glyphs[0].pos.x;
    let long_lines = state.large.lines.max_columns > LONG_LINE_COLUMNS;
    if long_lines {
        tools.wrap = false;
    }
    if long_lines || state.large.wrap_incomplete {
        let zh = t.encoding_binary == "二进制";
        ui.add(egui::Label::new(egui::RichText::new(if long_lines {
            if zh { "长行保护：暂停自动换行，按光标附近分段显示；全文搜索／复制／保存不截断。使用首尾导航或查找定位。" }
            else { "Long-line protection: wrap paused; display is chunked near the caret. Search, copy and save retain all text. Use document navigation or Find." }
        } else if zh { "正在分帧计算自动换行…" } else { "Preparing wrapped layout across frames…" }).small().color(pal.text_faint)).wrap());
    }
    let bounds = ui.available_rect_before_wrap();
    state
        .changes
        .update(&state.large.fingerprints, state.large.revision);
    let count = state.large.line_count();
    let number_w = editor::gutter_number_width(count, number_digit_w);
    let wrap_reserve = if state.minimap_enabled && state.minimap_persistent {
        crate::minimap::WIDTH
    } else {
        0.0
    };
    let wrap_width = (bounds.width()
        - number_w
        - fold_w
        - 38.0
        - if tools.whitespace { 12.0 } else { 0.0 }
        - wrap_reserve)
        .max(24.0);
    state
        .large
        .visual_index(ui, text, &font, pal, wrap_width, tools.wrap);
    state.large.fold_index(&folds);
    if let Some((start, end)) = state.selection {
        state.selection = Some((start.min(count - 1), end.min(count - 1)));
    }
    let gutter_w = number_w + fold_w;
    let gutter = egui::Rect::from_min_max(
        bounds.min,
        egui::pos2(bounds.left() + gutter_w, bounds.bottom()),
    );
    ui.painter().rect_filled(gutter, 0.0, gutter_bg);
    let (mut changed, action) = if ui.is_enabled() && ui.memory(|m| m.has_focus(id)) {
        let mode = if state.block.is_some() || state.caret_active { InputMode::Block } else { InputMode::Native };
        let mut events = ui.input_mut(|i| std::mem::take(&mut i.events));
        let result = state.large.global_selection_input(text, ui.ctx(), mode, &mut events);
        ui.input_mut(|i| i.events = events);
        result
    } else {
        (false, CursorAction::None)
    };
    let sync_cursor = action == CursorAction::Select;
    let mut keep_view = sync_cursor && !ui.input(|i| i.events.iter().any(editor::moves_cursor));
    if action != CursorAction::None || changed {
        state.clear_line_selection();
    }
    if changed {
        for (range, inserted) in state.large.take_tool_edits() {
            state.tools.apply_edit(range, inserted);
        }
        tools = state.tools.clone();
        state
            .large
            .visual_index(ui, text, &font, pal, wrap_width, tools.wrap);
        state.large.fold_index(&folds);
    }
    let resized = editor::anchor_line_spacing(ui, file_id, state, row_height);
    let reveal = !fold_selection && !sync_cursor && (pending.is_some() || action == CursorAction::Reveal);
    if reveal && let Some(cursor) = state.large.cursor {
        state.large.invalidate_window();
        let line = state.large.line_for_char(cursor.primary.index);
        let scroll_id = ui.make_persistent_id(egui::Id::new(("draft_scroll", file_id)));
        let mut scroll = egui::scroll_area::State::load(ui.ctx(), scroll_id).unwrap_or_default();
        scroll.offset.y = state.large.visual_start(line) as f32 * row_height;
        scroll.store(ui.ctx(), scroll_id);
    }
    let count = state.large.line_count();
    // Position the viewport before layout. The OS needs the candidate rect
    // on the first preedit frame, even after scrolling away from the caret.
    if state.composing && ui.memory(|m| m.has_focus(id))
        && let Some(cursor) = state.large.cursor
        && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))))
    {
        let y = state.large.visual_start(state.large.line_for_char(cursor.primary.index)) as f32 * row_height;
        let scroll_id = ui.make_persistent_id(egui::Id::new(("draft_scroll", file_id)));
        if let Some(mut scroll) = egui::scroll_area::State::load(ui.ctx(), scroll_id)
            && (y + row_height < scroll.offset.y || y > scroll.offset.y + bounds.height())
        {
            scroll.offset.y = (y - bounds.height() * 0.5).max(0.0);
            scroll.store(ui.ctx(), scroll_id);
        }
    }
    let mut line_action = None;
    let mut fold_pointer = false;
    let mut viewport_offset = egui::Vec2::ZERO;
    let mut depth_action = None;
    let mut depth_offset = None;
    let mut minimap_galley: Option<(usize, std::sync::Arc<egui::Galley>)> = None;
    if let Some((start, end)) = state.selection {
        state.selection = Some((start.min(count - 1), end.min(count - 1)));
    }
    let salt = ("draft_scroll", file_id);
    crate::scroll_motion::begin(ui, salt, resized || reveal || fold_selection);
    let scroll_output = egui::ScrollArea::both()
        .id_salt(salt)
        .drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .scroll_bar_rect(egui::Rect::from_min_max(
            egui::pos2(gutter.right() + 1.0, bounds.top()),
            bounds.max,
        ))
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            viewport_offset = viewport.min.to_vec2();
            let origin = ui.cursor().min;
            let viewport_clip = ui.clip_rect();
            let at_row = |row: usize| state.large.line_at_row(row);
            let first = at_row(((viewport.top() - 12.0).max(0.0) / row_height) as usize);
            let visible_end =
                (at_row((viewport.bottom() / row_height).ceil() as usize + 2) + 1).min(count);
            // Overscan visible rows, never a large span of hidden logical lines.
            let (visible, desired) = state.large.visible_window(first, visible_end);
            let focused = ui.is_enabled() && ui.memory(|m| m.has_focus(id));
            let keyboard_input = focused && ui.input(|i| i.events.iter().any(editor::moves_cursor));
            let mut window = desired;
            let cached = &state.large.window_lines;
            if cached.start <= first.saturating_sub(2)
                && cached.end >= (visible_end + 2).min(count)
                && cached.len() <= window.len() + 2 * OVERSCAN_LINES
            {
                // Reuse the same text/galley for small scroll steps until the
                // viewport nears its edge, instead of re-highlighting each row.
                window = cached.clone();
            }
            // Keep a focused off-screen cursor valid when typing after scrolling away.
            if keyboard_input
                && let Some(cursor) = state.large.cursor
            {
                let line = state.large.line_for_char(cursor.primary.index);
                if line < window.start || line >= window.end {
                    window =
                        line.saturating_sub(OVERSCAN_LINES)..(line + OVERSCAN_LINES + 1).min(count);
                }
            }
            if keyboard_input
                && let Some(cursor) = state.large.cursor
                && cursor.primary.index != cursor.secondary.index
                && cursor.primary.index.abs_diff(cursor.secondary.index) < 4096
            {
                // Keep nearby selections native. Scrolling far from a selection
                // must not lay out every intervening line. Keyboard input above
                // brings its primary endpoint back into the editing window.
                let [a, b] = cursor.sorted().map(|c| state.large.line_for_char(c.index));
                if a < window.end && b >= window.start {
                    window.start = window.start.min(a);
                    window.end = window.end.max((b + 1).min(count));
                }
            }
            let mut start = state.large.lines.at(window.start).byte;
            // Exclude the boundary newline; edits replace exactly this byte range.
            let mut end = state.large.lines.at(window.end - 1).range().end;
            if long_lines && end - start > LAYOUT_BYTES && !folds.has_collapsed() {
                // A click is relative to the painted chunk. A new caret or
                // selection alone must never recenter it on the next pass.
                let cached = &state.large.window_bytes;
                if !reveal && !changed && !keyboard_input && !state.large.window_lines.is_empty()
                    && !cached.is_empty() && cached.start >= start && cached.end <= end
                    && visible_end <= state.large.window_lines.end && visible_end > state.large.window_lines.start
                {
                    start = cached.start;
                    end = cached.end;
                } else {
                    let primary = state.large.cursor.unwrap_or_default().primary.index;
                    let caret = state.large.byte_for_char(text, primary);
                    let target = if caret >= start && caret <= end { caret } else { start };
                    // Keep at least a half-page before the caret; chunk boundaries
                    // are UTF-8 safe and do not become document/newline boundaries.
                    start = target.saturating_sub(LAYOUT_BYTES / 2).max(start);
                    while !text.is_char_boundary(start) { start += 1; }
                    if end == caret && caret > start {
                        start = end.saturating_sub(LAYOUT_BYTES);
                        while !text.is_char_boundary(start) { start += 1; }
                    }
                }
                window.start = state.large.line_for_byte(start);
                // Keep a contiguous slice when only the final row is cut, or
                // when TextEdit still has native edit commands to process.
                let limit = start + LAYOUT_BYTES;
                if limit < end && (keyboard_input || state.large.line_for_byte(limit) == window.end - 1) {
                    end = text.floor_char_boundary(limit);
                }
                window.end = state.large.line_for_byte(end) + 1;
            }
            let bytes = start..end;
            let clipped_rows = long_lines && bytes.len() > LAYOUT_BYTES;
            let projected = folds.has_collapsed() || clipped_rows;
            let first_line = state.large.lines.at(window.start);
            state.large.layout_limited = clipped_rows || start != first_line.byte || end != state.large.lines.at(window.end - 1).range().end;
            let wide_selection = state.large.cursor.is_some_and(|cursor| cursor.primary.index.abs_diff(cursor.secondary.index) >= 4096 || state.large.layout_limited && cursor.primary.index != cursor.secondary.index);
            let rebuild = state.large.window_lines != window || state.large.window_bytes != bytes || changed
                || state.large.projection_generation != Some(folds.generation);
            if rebuild {
                #[cfg(test)]
                { state.large.window_builds += 1; }
                state.large.projection.clear();
                state.large.char_start = state.large.char_for_byte(text, start);
                if projected {
                    state.large.project_window(text, window.clone(), start, clipped_rows);
                } else {
                    state.large.window = text[bytes.clone()].to_owned();
                }
                state.large.projection_generation = Some(folds.generation);
                state.large.window_lines = window.clone();
                state.large.window_bytes = bytes.clone();
            }
            if rebuild || sync_cursor {
                let mut edit_state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                if let Some(cursor) = state.large.cursor {
                    edit_state.cursor.set_char_range(Some(state.large.local_selection(cursor)));
                }
                if rebuild { edit_state.clear_undoer(); }
                edit_state.store(ui.ctx(), id);
            }
            // Map marks and search highlights across gaps in the display.
            let mut layout_tools = tools.clone();
            if projected {
                let project_ranges = |range: &Range<usize>| -> Vec<Range<usize>> {
                    state.large.projection.iter().enumerate().filter_map(|(i, line)| {
                        let local_end = state.large.projection.get(i + 1).map_or(state.large.window.len(), |l| l.local_byte.saturating_sub(1));
                        let start = range.start.max(line.global_byte);
                        let end = range.end.min(line.global_byte + local_end - line.local_byte);
                        (start < end).then_some(line.local_byte + start.saturating_sub(line.global_byte)..line.local_byte + end.saturating_sub(line.global_byte))
                    }).collect()
                };
                layout_tools.marks = tools.marks.iter().flat_map(|m| project_ranges(&m.range).into_iter().map(|range| crate::text_tools::Mark { range, color: m.color })).collect();
                layout_tools.current = tools.current.as_ref().and_then(|r| project_ranges(r).into_iter().next());
            }
            let content_w = if long_lines {
                (columns(&state.large.window) as f32 * digit_w + gutter_w + 20.0).max(bounds.width() - 16.0)
            } else if tools.wrap {
                wrap_width + gutter_w + 16.0
            } else {
                (state.large.lines.max_columns as f32 * digit_w + gutter_w + if tools.whitespace { 32.0 } else { 20.0 })
                    .max(bounds.width() - 16.0)
            };
            let rect = egui::Rect::from_min_size(
                origin
                    + egui::vec2(
                        gutter_w + 4.0,
                        12.0 + state.large.visual_start(window.start) as f32 * row_height,
                    ),
                egui::vec2((content_w - gutter_w - 16.0).max(24.0), row_height),
            );
            // TextEdit can receive a click that transfers focus and an edit in
            // one pass. Diff against the bounded display in that case, never
            // against the entire source span containing omitted text.
            let before_layout = (projected || !tools.marks.is_empty() || tools.current.is_some())
                .then(|| state.large.window.clone());
            if let Some(render) = &mut tools.workspace
                && !render.prepare_prefix(text, bytes.start)
            {
                render.syntax = false;
                ui.ctx().request_repaint();
            }
            let mut layouter = |ui: &egui::Ui, text: &str, _: f32| {
                let mut current_tools = layout_tools.clone();
                if let Some(before) = &before_layout
                    && before != text
                {
                    let (removed, inserted) = difference(before, text);
                    let base = if projected { 0 } else { bytes.start };
                    current_tools.apply_edit(base + removed.start..base + removed.end, inserted.len());
                }
                let mut job = crate::text_tools::layout_window(
                    text,
                    font.clone(),
                    pal,
                    if tools.wrap {
                        wrap_width
                    } else {
                        f32::INFINITY
                    },
                    &current_tools,
                    if projected { 0 } else { bytes.start },
                );
                metrics.apply(&mut job);
                let galley = ui.painter().layout_job(job);
                if projected { galley } else { folds.layout(galley, window.start) }
            };
            let cursor_before = state.large.cursor;
            let pointer_extends = ui.input(|input| {
                input.pointer.button_pressed(egui::PointerButton::Primary) && input.modifiers.shift
                    || input.pointer.primary_down() && !input.pointer.any_pressed()
            });
            let previous =
                egui::TextEdit::load_state(ui.ctx(), id).and_then(|edit| edit.cursor.char_range());
            let rule_viewport = egui::Rect::from_min_max(
                egui::pos2(gutter.right() + 1.0, viewport_clip.top()), viewport_clip.max);
            let rule_painter = ui.painter().with_clip_rect(rule_viewport);
            let rule_slot = crate::notebook::slot(&rule_painter, tools.workspace.as_ref());
            let guides = crate::text_tools::indent_guides::reserve(&rule_painter, &tools, pal);
            let block_allowed = !tools.wrap && !state.split_peer;
            if !block_allowed {
                state.block = None;
                state.block_carets.clear();
                state.caret_active = false;
            }
            let alt_press = ui.input(|input| input.events.iter().any(|event| matches!(
        event,
        egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: true, modifiers, .. }
            if modifiers.alt
    )));
            if ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Secondary)
                || (input.pointer.button_pressed(egui::PointerButton::Primary) && !alt_press))
            {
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
                }
            }
            let mut click_selection = None;
            let mut output = ui
                .allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(egui::Rect::from_min_max(
                        egui::pos2(gutter.right() + 1.0, bounds.top()),
                        viewport_clip.max,
                    )));
                    let mut preview = crate::ime::Preview::begin(ui.ctx(), id, &state.large.window);
                    let mut frozen = state.large.window.as_str();
                    let mut editable;
                    let buffer: &mut dyn egui::TextBuffer = if state.read_only {
                        &mut frozen
                    } else {
                        editable = crate::line_endings::Buffer(preview.buffer(&mut state.large.window));
                        &mut editable
                    };
                    let edit = egui::TextEdit::multiline(buffer)
                        .id(id)
                        .interactive(state.block.is_none() && !state.caret_active)
                        .font(font.clone())
                        .text_color(colors.map_or(pal.text_main, |c| c.text))
                        .frame(false)
                        .margin(egui::Margin::ZERO)
                        .desired_width(rect.width())
                        .desired_rows(1)
                        .layouter(&mut layouter)
                        .lock_focus(true);
                    let mut output = crate::caret_motion::paint_edit(ui, edit);
                    if !wide_selection && state.single_editable_caret() {
                        crate::caret_motion::follow(ui, &output);
                    }
                    preview.finish(ui.ctx(), &mut output);
                    editor::select_on_click(
                        ui,
                        &mut output,
                        |index, line| {
                            let cursor = state.large.click_selection(text, index, line);
                            click_selection = Some(cursor);
                            state.large.local_selection(cursor)
                        },
                        || layouter(ui, &state.large.window, rect.width()),
                    );
                    output
                })
                .inner;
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
                    state.block_carets.push(state.large.global_char(cursor.ccursor.index));
                    state.block_carets.sort_unstable();
                    state.block_carets.dedup();
                    output.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cursor.ccursor)));
                    output.state.clone().store(ui.ctx(), id);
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
                let paint_carets = |carets: &[usize]| {
                    let local: Vec<_> = carets.iter().map(|&c| state.large.local_char(c)).collect();
                    crate::block_select::paint_carets(ui, output.galley_pos, &output.galley,
                        &local, 0, ui.visuals().text_cursor.stroke.color);
                };
                if let Some(block) = state.block {
                    let thin = crate::block_select::is_caret(block);
                    if middle_down || state.block_carets.is_empty() {
                        state.block_carets = crate::block_select::caret_positions_for(&output.galley, block, 0)
                            .into_iter().map(|c| state.large.global_char(c)).collect();
                    }
                    if !thin {
                        crate::block_select::paint(ui, output.galley_pos, &output.galley, block,
                            crate::block_select::selection_fill(ui));
                    }
                    paint_carets(&state.block_carets);
                    if let Some(command) = block_command {
                        state.block_edits = crate::block_select::edits_for(text, &output.galley, block,
                            &state.block_carets, 0, command);
                        if !thin {
                            for (start, end) in &mut state.block_edits {
                                *start = state.large.global_char(*start);
                                *end = state.large.global_char(*end);
                            }
                        }
                        state.block_action = Some(command);
                    }
                } else if state.caret_active {
                    paint_carets(&state.block_carets);
                    if let Some(command) = block_command {
                        state.block_edits = crate::block_select::edits_for_carets(
                            text, &state.block_carets, command);
                        state.block_action = Some(command);
                    }
                }
            }
            let minimap_pointer = state.minimap_enabled && editor::minimap_pointer(ui, viewport_clip, file_id, tools.find_open);
            if minimap_pointer && let Some(saved) = previous {
                output.state.cursor.set_char_range(Some(saved)); output.state.clone().store(ui.ctx(), id);
            }
            if state.minimap_enabled {
                let first_visual = state.large.visual_start(window.start);
                minimap_galley = Some((first_visual, output.galley.clone()));
            }
            crate::notebook::paint_rows(&rule_painter, rule_slot, tools.workspace.as_ref(),
                &output.galley, output.galley_pos, rule_viewport);
            if let Some(guides) = guides {
                // A long-line window may start halfway through a logical line.
                guides.paint(&output, text, bytes.start != first_line.byte);
            }
            // egui collapses a selection on any pointer press, including the
            // right-click that opens the context menu. Restore it when the
            // right-click lands inside the selection so the highlight stays
            // visible and copy/cut still target the selected text.
            let mut restored = false;
            if ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Secondary))
                && let Some(saved) = previous
                && saved.primary.index != saved.secondary.index
                && let Some(clicked) = output.state.cursor.char_range()
            {
                let start = saved.primary.index.min(saved.secondary.index);
                let end = saved.primary.index.max(saved.secondary.index);
                if start <= clicked.primary.index && clicked.primary.index <= end {
                    output.state.cursor.set_char_range(Some(saved));
                    output.state.clone().store(ui.ctx(), id);
                    // The local range may be clipped at either edge. Retain
                    // the original document endpoints for the context menu.
                    restored = true;
                    ui.ctx().request_repaint();
                }
            }
            editor::paint_unfocused_selection(ui, &mut output);
            state.typing_effects.paint(ui, &output, &typing_input,
                state.block.is_none() && !state.caret_active && !state.large.layout_limited,
                rule_viewport.intersect(ui.clip_rect()));
            if let Some(render) = &tools.workspace {
                render.paint_selected_text(ui, &output);
            } else {
                crate::text_tools::paint_selected_text(ui, &output, ui.visuals().selection.stroke.color);
            }
            if focus {
                output.response.request_focus();
            }
            let pressed = editor::pointer_press(&output.response);
            keep_view |= click_selection.is_some() || (pressed && !output.response.changed() && !reveal);
            keep_view |= !reveal && editor::keep_native_selection(ui, &output, previous);
            if !fold_selection && !keep_view { editor::reveal_cursor(ui, &output, previous, gutter_w, reveal); }
            if tools.whitespace && !state.large.layout_limited {
                crate::text_tools::paint_whitespace(ui, &output.galley, output.galley_pos, pal, &text[bytes.end..]);
            }
            let mut folded_after = Vec::new();
            if projected {
                let mut logical = 0;
                for (index, row) in output.galley.rows.iter().enumerate() {
                    if let Some(line) = state.large.projection.get(logical)
                        && folds.collapsed(line.line) && row.ends_with_newline {
                        if tools.highlight_selection { folded_after.push(index); }
                        ui.painter().text(output.galley_pos + row.rect.right_center().to_vec2() + egui::vec2(8.0, 0.0),
                            egui::Align2::LEFT_CENTER, "…", FontId::monospace(13.5), pal.text_faint);
                    }
                    if row.ends_with_newline { logical += 1; }
                }
            } else { folds.paint_summaries(ui, &output.galley, output.galley_pos, window.start, pal); }
            if let Some(selection) = click_selection.filter(|_| !minimap_pointer) {
                state.large.cursor = Some(selection);
            } else if output.response.has_focus() && !minimap_pointer && !restored
                && (output.response.clicked()
                    || output.response.changed()
                    || (pressed && ui.input(|i| i.pointer.primary_down())) || output.response.dragged()
                    || (!wide_selection && keyboard_input))
                && let Some(cursor) = output.state.cursor.char_range()
            {
                let mut global = cursor;
                global.primary.index = state.large.global_char(cursor.primary.index);
                global.secondary.index = state.large.global_char(cursor.secondary.index);
                if pointer_extends && !output.response.changed() && let Some(before) = cursor_before {
                    global.secondary = before.secondary;
                }
                state.large.cursor = Some(global);
            }
            #[cfg(test)]
            {
                state.large.laid_out_bytes = state.large.window.len();
            }
            if !state.read_only && output.response.changed() {
                let before = before_layout.as_deref().unwrap_or(&text[bytes.clone()]);
                let (old, new) = difference(before, &state.large.window);
                let removed = state.large.global_byte(old.start)..state.large.global_byte(old.end);
                // A projection is only a display buffer. An unexpected native
                // edit spanning an omitted run must never replace that run.
                if projected && text.get(removed.clone()) != Some(&before[old]) {
                    state.large.cursor = cursor_before;
                    state.large.invalidate_window();
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("projected_edit_blocked"), true));
                    ui.ctx().request_repaint();
                } else {
                    let inserted = state.large.window[new].to_owned();
                    state.large.record(text, removed, inserted, cursor_before, state.large.cursor);
                    changed = true;
                }
            }
            if output.response.clicked() || changed || reveal || cursor_before != state.large.cursor {
                state.clear_line_selection();
            }
            state.cursor = state.large.cursor;
            if !projected && !state.multi.active() { crate::editing::highlight(&rule_painter, &output, pal.accent); }
            if state.multi.active() && !folds.has_collapsed() {
                state.multi.paint(&rule_painter, &output, colors.map_or(pal.accent, |c| c.cursor), |i| state.large.global_char(i));
            } else if tools.highlight_selection && state.block.is_none() && !state.caret_active {
                crate::text_tools::selection_matches::paint(
                    &rule_painter, &output, colors.map_or(pal.accent, |c| c.cursor),
                    Some((&state.large, text)), &folded_after);
            }
            if !state.split_peer {
                state.tools.handle_marker_mapped(ui, &output, text, |i| state.large.global_char(i));
            }
            // A proportional face can draw a line of wide letters well past
            // the digit-based estimate. Include the measured visible window.
            let scroll_width = if tools.wrap {
                content_w
            } else {
                let columns = if long_lines { columns(&state.large.window) } else { state.large.lines.max_columns };
                let measured = output.galley.size().x.max(columns as f32 * digit_w);
                let padding = if tools.whitespace { 32.0 } else { 20.0 };
                let map = if state.minimap_enabled { crate::minimap::WIDTH } else { 0.0 };
                content_w.max(measured + gutter_w + padding + map)
            };
            ui.expand_to_include_rect(egui::Rect::from_min_size(origin, egui::vec2(
                scroll_width,
                (24.0 + state.large.visual_total() as f32
                    * row_height + viewport.height() * 0.5).max(state.fold_scroll_extent),
            )));
            let number_gutter = egui::Rect::from_min_max(
                gutter.min,
                egui::pos2(gutter.left() + number_w, gutter.bottom()),
            );
            let gutter_clip = number_gutter.intersect(ui.clip_rect());
            let response = ui.interact(
                gutter_clip,
                id.with("gutter"),
                egui::Sense::click_and_drag(),
            );
            let line_at = |p: egui::Pos2| {
                let row = ((p.y - origin.y - 12.0).max(0.0) / row_height) as usize;
                state.large.line_at_row(row)
            };
            let bookmark = crate::editing::gutter_click(&response);
            let bookmark_line = response.interact_pointer_pos().filter(|_| bookmark).map(line_at);
            let current = response.interact_pointer_pos().map(line_at);
            let start = if response.drag_started() {
                ui.input(|i| i.pointer.press_origin()).map(line_at)
            } else { current };
            keep_view |= editor::pointer_press(&response);
            if let Some(lines) = state.gutter_selection(&response, start, current, bookmark) {
                let cursor = state.select_lines(state.large.line_char_start(lines.start),
                    state.large.line_char_start(lines.end));
                state.large.cursor = Some(cursor);
                output.state.cursor.set_char_range(Some(state.large.local_selection(cursor)));
                output.state.clone().store(ui.ctx(), id);
                output.response.request_focus();
                keep_view = true;
            }
            let painter = ui.painter().with_clip_rect(gutter_clip);
            for index in visible.clone() {
                let line = state.large.visible_line(index);
                if line >= state.large.line_count() { break; }
                let rect = egui::Rect::from_min_size(
                    egui::pos2(
                        gutter.left(),
                        origin.y
                            + 12.0
                            + state.large.visual_start(line) as f32
                                * row_height,
                    ),
                    egui::vec2(number_w, row_height),
                );
                let selected = state.selection.is_some_and(|(a, b)| a <= line && line <= b);
                if selected {
                    painter.rect_filled(
                        rect,
                        0.0,
                        colors.map_or(pal.accent.gamma_multiply(0.25), |c| c.selection),
                    );
                }
                let modified = state.changes.is_marked(line);
                if modified && !selected {
                    painter.rect_filled(rect, 0.0, pal.accent.gamma_multiply(0.10));
                    painter.line_segment(
                        [rect.left_top(), rect.left_bottom()],
                        Stroke::new(2.0_f32, pal.accent),
                    );
                }
                if bookmark || !tools.bookmarks.is_empty() {
                    let (a,b) = state.large.bookmark_bounds(line, text.len());
                    crate::editing::bookmark_row(&mut state.tools.bookmarks, a..b, bookmark_line == Some(line), &painter, rect, pal.accent);
                }
                editor::paint_line_number(
                    &painter,
                    egui::pos2(number_gutter.right() - editor::GUTTER_NUMBER_GAP, rect.center().y),
                    line + 1,
                    &gutter_font,
                    if selected || modified {
                        pal.accent
                    } else {
                        colors.map_or(pal.text_faint, |c| c.gutter)
                    },
                    Some(row_height),
                );
            }
            if fold_w > 0.0 {
                let lane = egui::Rect::from_min_max(
                    egui::pos2(number_gutter.right(), gutter.top()),
                    gutter.max,
                );
                ui.painter()
                    .rect_filled(lane, 0.0, gutter_bg);
                for index in visible {
                    let line = state.large.visible_line(index);
                    if line >= state.large.line_count() { break; }
                    let Ok(index) = folds.blocks.binary_search_by_key(&line, |b| b.start) else { continue };
                    let block = &folds.blocks[index];
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(
                            lane.left(),
                            origin.y
                                + 12.0
                                + state.large.visual_start(block.start) as f32 * row_height,
                        ),
                        egui::vec2(fold_w, row_height),
                    );
                    let menu_rect = egui::Rect::from_min_max(
                        egui::pos2(number_gutter.left(), rect.top()), rect.max);
                    if menu_rect.intersects(ui.clip_rect()) {
                        fold_pointer |= ui.input(|i| i.pointer.interact_pos().is_some_and(|p| menu_rect.contains(p))
                            && (i.pointer.secondary_down() || i.pointer.button_released(egui::PointerButton::Secondary)));
                        if crate::json_plugin::depth_menu(menu_rect, file_id, block.start,
                            folds.collapsed(block.start), t.encoding_binary == "二进制", &response) {
                            depth_action = Some(block.start);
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
                        let start = state.large.lines.at(block.start).character;
                        state.pending_selection = Some(start..start);
                        state.clear_line_selection();
                        ui.ctx().request_repaint();
                    }
                }
            }
            let mut menu_select_all = false;
            if !folds.enabled { response.context_menu(|ui| {
                let selection = state.selection.unwrap_or((0, 0));
                let label = if selection.0 == selection.1 {
                        t.copy_line
                    } else {
                        t.copy_lines
                    };
                editor::line_menu_style(ui, t.select_all, t.clear_content);
                let copied = || if state.anchor.is_some() {
                    text[state.large.line_byte_start(selection.0)..state.large.line_byte_start(selection.1 + 1)].to_owned()
                } else {
                    text[state.large.lines.at(selection.0).range()].to_owned()
                };
                if editor::line_menu_button(ui, label).clicked() {
                    ui.ctx().copy_text(copied());
                    ui.close_menu();
                }
                if !state.read_only && editor::line_menu_button(ui, t.cut).clicked() {
                    ui.ctx().copy_text(copied());
                    line_action = Some(selection);
                    ui.close_menu();
                }
                if !state.read_only && editor::line_menu_button(ui, t.paste).clicked() {
                    ui.ctx().memory_mut(|memory| memory.request_focus(id));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    ui.close_menu();
                }
                if editor::line_menu_button(ui, t.select_all).clicked() {
                    menu_select_all = true;
                    ui.close_menu();
                }
                ui.separator();
                if !state.read_only && editor::line_menu_button(ui, t.clear_content).clicked() {
                    line_action = Some(selection);
                    ui.close_menu();
                }
            }); }
            output.response.context_menu(|ui| {
                let cursor = state.large.cursor.unwrap_or_default();
                let start = cursor.primary.index.min(cursor.secondary.index);
                let end = cursor.primary.index.max(cursor.secondary.index);
                let has_selection = start < end;
                let line = state.large.line_for_char(start);
                let copied = || {
                    if has_selection {
                        let range = state.large.byte_for_char(text, start)
                            ..state.large.byte_for_char(text, end);
                        text[range].to_owned()
                    } else {
                        state.large.lines.get(line)
                            .map_or_else(String::new, |l| text[l.range()].to_owned())
                    }
                };
                editor::line_menu_style(ui, t.select_all, t.cut);
                if editor::line_menu_button(
                    ui,
                    if has_selection { t.copy_lines } else { t.copy_line },
                )
                .clicked()
                {
                    ui.ctx().copy_text(copied());
                    ui.close_menu();
                }
                if !state.read_only && editor::line_menu_button(ui, t.cut).clicked() {
                    ui.ctx().copy_text(copied());
                    if has_selection {
                        let range = state.large.byte_for_char(text, start)
                            ..state.large.byte_for_char(text, end);
                        let after = Some(egui::text::CCursorRange::one(
                            egui::text::CCursor::new(start),
                        ));
                        state.large.record(text, range, String::new(), Some(cursor), after);
                        state.large.cursor = after;
                        changed = true;
                    } else {
                        line_action = Some((line, line));
                    }
                    ui.close_menu();
                }
                if !state.read_only && editor::line_menu_button(ui, t.paste).clicked() {
                    ui.ctx().memory_mut(|memory| memory.request_focus(id));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    ui.close_menu();
                }
                if editor::line_menu_button(ui, t.select_all).clicked() {
                    menu_select_all = true;
                    ui.close_menu();
                }
                ui.separator();
                if !state.read_only && let Some(stamp) = crate::insert_time::submenu(ui, t.insert_time, t.unix_timestamp) {
                    // Insert the local time at the caret, replacing any
                    // selection, as one undoable edit of the large buffer.
                    ui.ctx().memory_mut(|memory| memory.request_focus(id));
                    let start_byte = state.large.byte_for_char(text, start);
                    let end_byte = state.large.byte_for_char(text, end);
                    let after = Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(start + stamp.chars().count()),
                    ));
                    state.large.record(text, start_byte..end_byte, stamp, Some(cursor), after);
                    state.large.cursor = after;
                    changed = true;
                    ui.close_menu();
                }
                if !state.read_only && !text.is_empty() && let Some(action) = crate::plugin_menu::submenu(ui, file_id, true, t.plugins == "插件") {
                    state.context_plugin = Some(action);
                    state.cursor = state.large.cursor;
                    ui.close_menu();
                }
                let jump_range = if has_selection {
                    Some(
                        state.large.byte_for_char(text, start)
                            ..state.large.byte_for_char(text, end),
                    )
                } else {
                    editor::word_bytes_at(text, start)
                };
                let next_jump = jump_range.as_ref().and_then(|range| {
                    editor::next_occurrence(text, &text[range.clone()], range.clone())
                });
                let jump = ui.add_enabled(
                    next_jump.is_some(),
                    egui::Button::new(egui::RichText::new(t.jump_next).size(13.0))
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                if jump.clicked() && let Some(next) = next_jump {
                    // The menu owns focus; give it back so the caret is drawn
                    // at the end of the new match.
                    ui.ctx().memory_mut(|memory| memory.request_focus(id));
                    state.large.cursor = Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(next.start),
                        egui::text::CCursor::new(next.end),
                    ));
                    state.pending_selection = Some(next);
                    state.clear_line_selection();
                    ui.ctx().request_repaint();
                    ui.close_menu();
                }
            });
            if menu_select_all {
                let cursor = editor::char_selection(0..state.large.characters);
                state.clear_line_selection();
                state.large.cursor = Some(cursor);
                output.state.cursor.set_char_range(Some(state.large.local_selection(cursor)));
                output.state.clone().store(ui.ctx(), id);
                output.response.request_focus();
                keep_view = true;
            }
            if let Some(line) = depth_action {
                let before = state.large.visual_start(line);
                state.folds.toggle_depth(line);
                log::info!(target: "litetext::fold", "Toggle depth: tab_id={file_id}; line={}; collapsed={}", line + 1, state.folds.collapsed(line));
                state.large.fold_index(&state.folds);
                let delta = (state.large.visual_start(line) as f32 - before as f32) * row_height;
                let height = 24.0 + state.large.visual_total() as f32 * row_height
                    + viewport.height() * 0.5;
                let offset = editor::depth_scroll_offset(viewport, delta, height);
                depth_offset = Some(offset);
                state.fold_scroll_extent = 0.0;
                let start = state.large.lines.at(line).character;
                state.pending_selection = Some(start..start);
                ui.ctx().request_repaint();
            }
        });
    crate::scroll_motion::finish(ui, &scroll_output);
    let mut scroll_output = editor::finish_scroll(
        ui.ctx(),
        scroll_output,
        depth_offset.or((fold_pointer || fold_selection).then_some(viewport_offset)),
        keep_view.then_some(viewport_offset),
    );
    if state.minimap_enabled {
        let cache_key = egui::Id::new(("large_minimap_revision", file_id));
        let revision = (
            state.large.revision,
            state.large.fold_generation,
            state.large.visual_width,
            state.large.window_lines.start,
            pal.text_main,
            pal.bg_window,
            state
                .tools
                .workspace
                .as_ref()
                .map(|render| render.colors.keyword),
        );
        if changed
            || ui.ctx().data(|d| {
                d.get_temp::<(
                    u64,
                    Option<u64>,
                    Option<u32>,
                    usize,
                    egui::Color32,
                    egui::Color32,
                    Option<egui::Color32>,
                )>(cache_key)
            }) != Some(revision)
        {
            state.minimap.invalidate();
            ui.ctx().data_mut(|d| d.insert_temp(cache_key, revision));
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
        let visual_total = state.large.visual_total().max(1);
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
            visual_total,
            scroll_output.state.offset.y,
            scroll_output.content_size.y,
            viewport.height(),
            pal,
            |visual| {
                if let Some((first, galley)) = &minimap_galley
                    && let Some(index) = visual.checked_sub(*first)
                    && index < 160
                    && let Some(row) = galley
                        .rows
                        .iter()
                        .filter(|row| row.rect.height() >= 1.0)
                        .nth(index)
                {
                    return crate::minimap::MiniLine::from_glyphs(row, &galley.job, pal.text_main);
                }
                let logical = state.large.line_at_row(visual);
                let range = state.large.lines.at(logical).range();
                crate::minimap::MiniLine::from_chars(text[range.clone()].char_indices().map(
                    |(offset, ch)| {
                        if tools.marks.iter().any(|mark| {
                            mark.color == crate::text_tools::CONCEAL
                                && mark.range.contains(&(range.start + offset))
                        }) {
                            '▪'
                        } else {
                            ch
                        }
                    },
                ))
            },
        ) {
            let x = scroll_output.state.offset.x;
            scroll_output.state.offset = egui::vec2(x, y);
            scroll_output.state.store(ui.ctx(), scroll_output.id);
            ui.ctx().request_repaint();
        }
    }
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
    if let Some(selection) = line_action {
        state.large.clear_lines(text, selection);
        changed = true;
    }
    if !after_pointer.is_empty() && ui.memory(|m| m.has_focus(id))
        && state.block.is_none() && !state.caret_active
    {
        // The pointer has now resolved to document coordinates. Operate on
        // those directly and leave the widget's clipped selection out of edits.
        crate::line_endings::protect_composition(&mut after_pointer, &mut state.composing);
        crate::ime::defer_preedit(ui.ctx(), id, &after_pointer);
        let (edited, action) = state.large.global_selection_input(
            text, ui.ctx(), InputMode::AfterPointer(state.line_ending), &mut after_pointer,
        );
        changed |= edited;
        if edited || action != CursorAction::None {
            state.clear_line_selection();
            if action == CursorAction::Reveal && let Some(cursor) = state.large.cursor {
                state.pending_selection = Some(cursor.secondary.index..cursor.primary.index);
            } else if action == CursorAction::Select && let Some(cursor) = state.large.cursor {
                let mut edit = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                edit.cursor.set_char_range(Some(state.large.local_selection(cursor)));
                edit.store(ui.ctx(), id);
            }
            ui.ctx().request_repaint();
        }
    }
    if changed { state.clear_line_selection(); }
    state.cursor = state.large.cursor;
    for (range, inserted) in state.large.tool_edits.drain(..) {
        state.tools.apply_edit(range, inserted);
    }
    ui.painter().line_segment(
        [gutter.right_top(), gutter.right_bottom()],
        Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)),
    );
    state.selected_characters = if state.multi.active() {
        state.multi.selected_characters()
    } else {
        state
            .large
            .cursor
            .map_or(0, |c| c.primary.index.abs_diff(c.secondary.index))
    };
    state.cursor_line = state
        .large
        .cursor
        .map_or(0, |c| state.large.line_for_char(c.primary.index));
    changed
}

#[cfg(test)]
mod tests {
    #[test]
    fn indexed_coordinates_match_unicode_reference_before_and_after_edit(){
        for original in ["abc\r\ndef\n", "中文abc🙂\r\néx\n", "", "ascii", "\t中文 end"] {
            let mut state=super::State::default();let mut text=original.to_owned();state.index(&text);
            for i in 0..=text.chars().count(){assert_eq!(state.byte_for_char(&text,i),crate::text_tools::byte_at(&text,i),"{original:?} {i}");}
            state.replace(&mut text,0..0,"前🙂");
            for i in 0..=text.chars().count(){assert_eq!(state.byte_for_char(&text,i),crate::text_tools::byte_at(&text,i));}
        }
    }

    #[test]
    #[ignore = "manual long-line coordinate benchmark"]
    fn benchmark_indexed_long_line_offsets(){
        for(name,unit)in [("JSON","{\"key\":123,\"value\":\"abcdef\"}"),("Log","2026-12-04 INFO request_id=123 status=200 "),("SQL","SELECT id, name FROM events WHERE id = 123; ")] {
            let text=unit.repeat(1024*1024/unit.len()+1);let mut state=super::State::default();state.index(&text);
            let positions=[text.len()/4,text.len()/2,text.len()-1];let start=std::time::Instant::now();let mut checksum=0usize;
            for _ in 0..400 {for &pos in &positions{checksum^=std::hint::black_box(state.byte_for_char(std::hint::black_box(&text),std::hint::black_box(pos)));}}
            eprintln!("indexed-long-line {name}: bytes={} lookups=1200 elapsed_ms={:.3} checksum={checksum}",text.len(),start.elapsed().as_secs_f64()*1000.0);
        }
    }

    use super::*;

    #[test]
    fn first_edit_of_a_full_buffer_leaves_bounded_room_for_typing_and_undo() {
        let original = format!("{}\r\n", "x".repeat(126)).repeat(8192);
        let mut text = original.clone().into_boxed_str().into_string();
        let mut state = State::default();
        state.prepare_loaded(&text);
        let at = text.len() / 2;
        state.external_replace(&mut text, at..at, "中".into());
        let capacity = text.capacity();
        assert!(capacity - text.len() <= 64 * 1024);
        state.external_replace(&mut text, at..at, "🙂".repeat(4096));
        assert_eq!(text.capacity(), capacity);
        let edited = text.clone();
        for _ in 0..2 {
            assert!(state.undo(&mut text, false));
        }
        assert!(text == original);
        for _ in 0..2 {
            assert!(state.undo(&mut text, true));
        }
        assert!(text == edited);
        assert_eq!(state.characters, text.chars().count());
        assert_eq!(state.newlines, crate::line_endings::Counts::of(&text));
    }

    #[test]
    fn unwrapped_rows_use_identity_mapping_until_folds_collapse() {
        let mut state = State::default();
        let mut text = format!("[\n{}]\ntail", "  {\"k\":1},\n".repeat(2048));
        state.prepare_loaded(&text);
        let ctx = egui::Context::default();
        let mut folds = crate::json_plugin::Folds::default();
        folds.set_enabled(true);
        folds.sync(&text, (0, 0));
        let layout = |s: &mut State, text: &str, folds: &crate::json_plugin::Folds| {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    s.visual_index(
                        ui,
                        text,
                        &FontId::monospace(14.0),
                        &crate::DARK,
                        320.0,
                        false,
                    );
                    s.fold_index(folds);
                });
            });
        };
        layout(&mut state, &text, &folds);
        assert_eq!(state.visual_total(), 2051);
        assert_eq!(state.line_at_row(1024), 1024);
        assert_eq!(state.visible_window(100, 140), (100..140, 88..152));
        assert!(
            state.visual_rows.is_empty()
                && state.visible_lines.is_empty()
                && state.visual_starts.is_empty()
        );
        folds.toggle(0);
        layout(&mut state, &text, &folds);
        assert_eq!(state.visual_total(), 2);
        assert_eq!(state.line_at_row(1), 2050);
        assert_eq!(state.visual_start(2050), 1);
        folds.expand_all();
        layout(&mut state, &text, &folds);
        assert_eq!(state.line_at_row(1), 1);
        assert!(state.visible_lines.is_empty() && state.visual_starts.is_empty());
        state.external_replace(&mut text, 0..0, "\n".to_owned());
        layout(&mut state, &text, &folds);
        assert_eq!(state.visual_total(), 2052);
        assert_eq!(state.line_at_row(usize::MAX), 2051);
        assert!(
            state.visual_rows.is_empty()
                && state.visible_lines.is_empty()
                && state.visual_starts.is_empty()
        );
    }

    #[test]
    fn sliced_wrapping_eventually_has_exact_rows_and_never_caches_placeholders() {
        let ctx = egui::Context::default();
        let text: String = (0..2000)
            .map(|line| format!("{line} {}\n", "value ".repeat(line % 24 + 1)))
            .collect();
        let mut state = State::default();
        state.prepare_loaded(&text);
        for _ in 0..400 {
            let before = state.wrap_next;
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    state.visual_index(
                        ui,
                        &text,
                        &FontId::monospace(13.5),
                        &crate::DARK,
                        250.0,
                        true,
                    );
                    state.fold_index(&Default::default());
                });
            });
            assert!(state.wrap_next > before);
            assert_eq!(
                state.visual_starts.last().copied(),
                Some(state.visual_rows.iter().map(|&rows| rows.max(1)).sum())
            );
            if !state.wrap_incomplete {
                break;
            }
            assert!(state.wrap_key.is_none());
        }
        assert!(!state.wrap_incomplete);
        assert!(state.visual_rows.iter().all(|rows| *rows > 0));
        assert_eq!(
            state.visual_starts.last().copied(),
            Some(state.visual_rows.iter().sum())
        );
        assert!(state.visual_rows.iter().any(|rows| *rows > 1));
    }

    #[test]
    fn incremental_newline_counts_match_full_scan_through_crlf_boundary_edits_and_undo() {
        for source in ["\r\n\n中🙂\r\nend", "\n\r\nx\n", "", "abc\r"] {
            for start in 0..=source.len() {
                if !source.is_char_boundary(start) {
                    continue;
                }
                for end in start..=source.len() {
                    if !source.is_char_boundary(end) {
                        continue;
                    }
                    for inserted in ["", "\r", "\n", "\r\n", "中🙂\n"] {
                        let mut text = source.to_owned();
                        let mut state = State::default();
                        state.index(&text);
                        state.record(&mut text, start..end, inserted.into(), None, None);
                        assert_eq!(
                            state.newlines,
                            crate::line_endings::Counts::of(&text),
                            "{source:?} {start}..{end} {inserted:?}"
                        );
                        state.undo(&mut text, false);
                        assert_eq!(text, source);
                        assert_eq!(state.newlines, crate::line_endings::Counts::of(source));
                    }
                }
            }
        }
    }

    #[test]
    fn font_role_change_rebuilds_wraps_without_changing_zoom() {
        let ctx = egui::Context::default();
        crate::fonts::Profile::default().apply(&ctx);
        let mut state = State::default();
        let text = "iiii".repeat(100);
        state.index(&text);
        let mut counts = Vec::new();
        for code in [false, true, false] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let font = if code {
                        FontId::monospace(14.)
                    } else {
                        crate::fonts::prose(ui, 14.)
                    };
                    state.visual_index(ui, &text, &font, &crate::DARK, 240., true);
                });
            });
            counts.push(state.visual_rows[0]);
        }
        assert!(counts[0] < counts[1]);
        assert_eq!(counts[0], counts[2]);
    }

    #[test]
    fn changing_workspace_face_rebuilds_mixed_line_wraps_at_the_same_size() {
        let ctx = egui::Context::default();
        let text = "iiiiii中文".repeat(25);
        // The system CJK fallback varies by platform. Use a wide, fixed-pitch
        // Latin face and compare the cached row count with a fresh layout.
        let choice = crate::fonts::Choice {
            family: "JetBrains Mono".into(),
            path: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets/fonts/reading/JetBrainsMono-Regular.ttf"),
            index: 0,
        };
        let mut state = State::default();
        state.index(&text);
        let mut counts = Vec::new();
        for selected in [false, true, false] {
            let profile = if selected {
                crate::fonts::Profile::with_prose(choice.clone())
            } else {
                crate::fonts::Profile::default()
            };
            profile.apply(&ctx);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let font = crate::fonts::prose(ui, 14.);
                    state.visual_index(ui, &text, &font, &crate::DARK, 240., true);
                    let mut job = egui::text::LayoutJob::simple(
                        text.clone(), font.clone(), crate::DARK.text_main, 240.,
                    );
                    job.wrap.break_anywhere = true;
                    crate::typography::Spacing::current(ctx).metrics(ui, &font).apply(&mut job);
                    assert_eq!(state.visual_rows[0], ui.painter().layout_job(job).rows.len());
                });
            });
            counts.push(state.visual_rows[0]);
        }
        assert!(counts[1] > counts[0], "wrap counts: {counts:?}");
        assert_eq!(counts[0], counts[2]);
        assert_eq!(state.revision, 0);
    }

    #[test]
    fn changing_spacing_rebuilds_wrap_cache_without_editing() {
        use crate::typography::Spacing;
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.);
        let text = "abc0123456789".repeat(80);
        let font = FontId::monospace(14.);
        let mut state = State::default();
        state.index(&text);
        let mut counts = Vec::new();
        for spacing in [Spacing::Compact, Spacing::Comfortable, Spacing::Compact] {
            spacing.publish(&ctx);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    state.visual_index(ui, &text, &font, &crate::DARK, 240., true);
                    let mut job = egui::text::LayoutJob::simple(text.clone(), font.clone(), crate::DARK.text_main, 240.);
                    job.wrap.break_anywhere = true;
                    spacing.metrics(ui, &font).apply(&mut job);
                    assert_eq!(state.visual_rows[0], ui.painter().layout_job(job).rows.len());
                });
            });
            counts.push(state.visual_rows[0]);
        }
        assert!(counts[1] > counts[0]);
        assert_eq!(counts[0], counts[2]);
        assert_eq!(state.revision, 0);
    }

    #[test]
    fn zoom_rebuilds_wrapped_visual_index_without_changing_document_or_cursor() {
        let text = "中文 hello world 🙂 ".repeat(60) + "\nlast";
        let mut state = State::default();
        state.index(&text);
        let ctx = egui::Context::default();
        let mut row_counts = Vec::new();
        for size in [10.0, 32.0, 10.0] {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    state.visual_index(
                        ui,
                        &text,
                        &FontId::monospace(size),
                        &crate::DARK,
                        400.0,
                        true,
                    );
                    state.fold_index(&Default::default());
                    row_counts.push(state.visual_starts.last().copied().unwrap());
                });
            });
        }
        assert!(row_counts[0] < row_counts[1]);
        assert_eq!(row_counts[0], row_counts[2]);
        assert_eq!(state.characters, text.chars().count());
        assert_eq!(state.revision, 0);
    }

    #[test]
    fn jsonl_viewport_is_bounded_reused_for_small_scrolls_and_editable_at_depth() {
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        let row = format!("{{\"payload\":\"{}\",\"count\":42}}\n", "x".repeat(1000));
        let original = row.repeat(2000);
        app.active_mut().unwrap().draft_text = Some(original.clone());
        app.active_mut().unwrap().language_override = Some("JSON".to_owned());
        let ctx = egui::Context::default();
        let draw = |app: &mut crate::LiteTextApp, events| {
            crate::workspace_theme::configure(app.active_mut().unwrap(), &Default::default(), true);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            true,
                            crate::Lang::En,
                        );
                    });
                },
            );
        };
        draw(&mut app, vec![]);
        let initial = app
            .active()
            .unwrap()
            .editor_state
            .large
            .window_lines
            .clone();
        assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 64 * 1024);
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(egui::pos2(300.0, 300.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -18.0),
                    modifiers: Default::default(),
                },
            ],
        );
        assert_eq!(
            app.active().unwrap().editor_state.large.window_lines,
            initial
        );
        let at = row.chars().count() * 1800;
        app.active_mut().unwrap().editor_state.pending_selection = Some(at..at);
        draw(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.active().unwrap().editor_state.large.window_lines.start > 1700);
        assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 90 * 1024);
        draw(&mut app, vec![egui::Event::Text(" ".to_owned())]);
        assert_ne!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        draw(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
    }

    #[test]
    fn large_wrap_offsets_and_selection_survive_edit_and_undo() {
        let original = format!("{}\r\n中文🙂\r\n", "abcdef".repeat(60)).repeat(1000);
        let mut text = original.clone();
        let mut state = editor::EditorState::default();
        state.tools.wrap = true;
        state.tools.whitespace = true;
        state.pending_selection = Some(362..365);
        let ctx = egui::Context::default();
        let settle = |state: &mut editor::EditorState, text: &mut String, focus: bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            for frame in 0.. {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(500.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            editor::show(
                                ui,
                                text,
                                state,
                                1,
                                &crate::DARK,
                                focus && frame == 0,
                                crate::tr(crate::Lang::ZhCn),
                            );
                        });
                    },
                );
                // Selection needs the initial frames; the full index may take more
                // time slices. Never snapshot placeholder rows for the undo check.
                if frame >= 2 && !state.large.wrapping_pending() {
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "wrap did not settle");
            }
        };
        settle(&mut state, &mut text, true);
        assert_eq!(state.selected_characters, 3);
        assert_eq!(text, original);
        assert!(state.large.visual_starts[1] > 1);
        let before = state.large.visual_starts.clone();
        let selection = state.large.cursor;
        state
            .large
            .external_replace(&mut text, 0..0, "\n".to_owned());
        assert!(state.large.undo(&mut text, false));
        settle(&mut state, &mut text, false);
        assert_eq!(state.large.cursor, selection);
        assert_eq!(state.selected_characters, 3);
        assert_eq!(state.large.visual_starts, before);
        assert_eq!(text, original);
    }

    #[test]
    fn legacy_size_and_invalid_counts_update_incrementally_and_through_undo() {
        use crate::recovery::Encoding;
        let mut text = "中文\r\nhello".repeat(30_000);
        let mut state = State::default();
        state.index(&text);
        state.set_encoding(&text, Encoding::Gbk);
        assert_eq!(
            state.legacy_bytes,
            Encoding::Gbk.encode(&text).unwrap().len()
        );
        state.record(&mut text, 0..3, "简体".to_owned(), None, None);
        assert_eq!(
            state.legacy_bytes,
            Encoding::Gbk.encode(&text).unwrap().len()
        );
        state.record(&mut text, 0..0, "🙂".to_owned(), None, None);
        assert_eq!(state.legacy_invalid, 1);
        assert!(Encoding::Gbk.encode(&text).is_err());
        state.undo(&mut text, false);
        assert_eq!(state.legacy_invalid, 0);
        assert_eq!(
            state.legacy_bytes,
            Encoding::Gbk.encode(&text).unwrap().len()
        );
        state.set_encoding(&text, Encoding::Gb18030);
        state.undo(&mut text, true);
        assert_eq!(state.legacy_invalid, 0);
        assert_eq!(
            state.legacy_bytes,
            Encoding::Gb18030.encode(&text).unwrap().len()
        );
    }

    #[test]
    fn difference_preserves_multibyte_boundaries_and_clear_keeps_line_breaks() {
        for old in ["", "中🙂abc", "中文\r\n🙂", "a中a"] {
            for new in ["", "中新abc", "中🙃abc", "\n", "a🙂a"] {
                let (removed, inserted) = difference(old, new);
                let mut result = old.to_owned();
                result.replace_range(removed, &new[inserted]);
                assert_eq!(result, new);
            }
        }
        let original = "before\r\n中文🙂\r\nabc\nlast\r\n";
        let mut text = original.to_owned();
        let mut state = State::default();
        state.index(&text);
        state.clear_lines(&mut text, (1, 3));
        assert_eq!(text, "before\r\n\r\n\n\r\n");
        assert_index(&state, &text);
        assert!(state.undo(&mut text, false));
        assert_eq!(text, original);
    }

    fn assert_ranges(state: &State, text: &str) {
        let expected = editor::line_ranges(text);
        assert_eq!(state.line_count(), expected.len());
        for (i, range) in expected.into_iter().enumerate() {
            assert_eq!(state.lines.at(i).range(), range, "line {i}");
        }
    }

    fn assert_index(state: &State, text: &str) {
        assert_eq!(state.newlines, crate::line_endings::Counts::of(text));
        assert_eq!(state.fingerprints, crate::changes::lines(text));
        assert_ranges(state, text);
        assert_eq!(state.characters, text.chars().count());
        assert_eq!(
            state.lines.max_columns,
            (0..state.line_count())
                .map(|i| state.lines.at(i).columns)
                .max()
                .unwrap_or(0)
        );
        for (character, byte) in text
            .char_indices()
            .map(|(b, _)| b)
            .chain([text.len()])
            .enumerate()
        {
            assert_eq!(state.char_for_byte(text, byte), character);
        }
        assert_eq!(
            state.utf16_units,
            text.chars().map(char::len_utf16).sum::<usize>()
        );
        for i in 0..state.line_count() {
            let line = state.lines.at(i);
            assert_eq!(line.character, text[..line.byte].chars().count());
            assert_eq!(line.columns, columns(&text[line.range()]));
            assert_eq!(state.line_for_char(line.character), i);
        }
    }

    #[test]
    fn loading_unicode_across_index_blocks_can_be_cancelled_without_a_partial_result() {
        let text = format!("{}🙂中\tß\r\nend\r", "a".repeat(256 * 1024 - 1));
        let mut checks = 0;
        let cancelled = State::for_open(&text, || {
            checks += 1;
            checks == 3
        });
        assert!(cancelled.is_none());
        let state = State::for_open(&text, || false).unwrap();
        assert_eq!(state.characters, text.chars().count());
        assert_eq!(state.utf16_units, text.encode_utf16().count());
        assert_eq!(
            state.lines.at(0).columns,
            columns(text.split('\r').next().unwrap())
        );
        assert_eq!(state.lines.at(1).columns, 3);
        assert_eq!(state.newlines, crate::line_endings::Counts::of(&text));
        assert_eq!(state.fingerprints, crate::changes::lines(&text));
        assert_ranges(&state, &text);
    }

    #[test]
    fn ascii_log_index_matches_character_scan_with_tabs_and_crlf() {
        for text in ["", "abc\r\n\n123\n", "\t\t\r\nabc\tdef\r", "a\r\nb🙂\t\n"] {
            let mut state = State::default();
            state.prepare_loaded(text);
            assert_index(&state, text);
        }
    }

    #[test]
    fn paged_coordinates_match_full_scan_after_splits_joins_and_undo() {
        let original = format!("{}end\r", "\t中🙂\r\n\nabc\n".repeat(850));
        let mut text = original.clone();
        let mut state = State::default();
        state.prepare_loaded(&text);
        let check = |s: &State, text: &str| {
            let expected = editor::line_ranges(text);
            assert_eq!(s.line_count(), expected.len());
            assert_eq!(s.newlines, crate::line_endings::Counts::of(text));
            assert_eq!(s.fingerprints, crate::changes::lines(text));
            let mut chars = 0;
            let mut widest = 0;
            for (i, r) in expected.iter().enumerate() {
                let line = s.lines.at(i);
                assert_eq!(line.range(), *r);
                assert_eq!(line.character, chars);
                assert_eq!(s.line_for_byte(r.start), i);
                assert_eq!(s.line_for_char(chars), i);
                assert_eq!(s.byte_for_char(text, chars), r.start);
                assert_eq!(s.char_for_byte(text, r.start), chars);
                let end = expected.get(i + 1).map_or(text.len(), |next| next.start);
                chars += text[r.start..end].chars().count();
                widest = widest.max(columns(&text[r.clone()]));
            }
            assert_eq!(s.characters, chars);
            assert_eq!(s.lines.max_columns, widest);
            let len = s.line_count();
            for span in [0..len, len / 3..len, len - 1..len, 0..1] {
                let bytes = editor::line_bytes(text, span.clone());
                assert_eq!(bytes, s.line_byte_start(span.start)..s.line_byte_start(span.end));
                assert_eq!(
                    s.line_char_start(span.end) - s.line_char_start(span.start),
                    text[bytes].chars().count()
                );
            }
        };
        check(&state, &text);
        for (from, to, insertion) in [
            (511, 511, "中🙂\n".to_owned()),
            (512, 513, "\t\t\t长行\r\n".to_owned()),
            (31, 1456, "join".to_owned()),
            (0, 0, "\n中\r\n".repeat(1000)),
            (511, 1025, String::new()),
        ] {
            let range = state.line_byte_start(from)..state.line_byte_start(to);
            state.external_replace(&mut text, range, insertion);
            check(&state, &text);
        }
        state.clear_lines(&mut text, (8, 1030));
        check(&state, &text);
        let len = text.len();
        state.external_replace(&mut text, 0..len, String::new());
        check(&state, &text);
        while state.undo(&mut text, false) {
            check(&state, &text);
        }
        assert_eq!(text, original);
        while state.undo(&mut text, true) {
            check(&state, &text);
        }
        assert!(text.is_empty());
    }

    #[test]
    fn edit_metrics_cover_crlf_boundaries_and_supplementary_characters() {
        for left in ["", "\r", "中", "\n"] {
            for right in ["", "\n", "\r\n", "🙂"] {
                for fragment in ["", "\n", "\r", "\r\n", "\n𐀀🙂\r", "ß中🙂\n\r\n"] {
                    let mut text = format!("{left}{right}");
                    let mut state = State::default();
                    state.external_replace(&mut text, left.len()..left.len(), fragment.into());
                    assert_index(&state, &text);
                    assert!(state.undo(&mut text, false));
                    assert_eq!(text, format!("{left}{right}"));
                    assert_index(&state, &text);
                }
            }
        }
    }

    #[test]
    fn incremental_index_matches_full_scan_for_unicode_crlf_and_line_merges() {
        let original = "中文🙂\r\n\nabc\tdef\r\n末尾\r".repeat(12);
        let mut text = original.clone();
        let mut state = State {
            undo_limit: 500,
            ..Default::default()
        };
        state.index(&text);
        let mut seed = 42u64;
        for i in 0..300 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let boundaries = text
                .char_indices()
                .map(|(b, _)| b)
                .chain(std::iter::once(text.len()))
                .collect::<Vec<_>>();
            let a = seed as usize % boundaries.len();
            let b = (a + i % 5).min(boundaries.len() - 1);
            let insert = ["中🙂", "\r", "\n", "\r\n\n", "", "\tabc"][i % 6];
            state.record(
                &mut text,
                boundaries[a]..boundaries[b],
                insert.to_owned(),
                None,
                None,
            );
            assert_index(&state, &text);
        }
        for _ in 0..300 {
            assert!(state.undo(&mut text, false));
            assert_index(&state, &text);
        }
        assert_eq!(text, original);
        assert_eq!(state.revision, 0);
        for _ in 0..300 {
            assert!(state.undo(&mut text, true));
            assert_index(&state, &text);
        }
    }

    #[test]
    fn configurable_large_history_limits_records() {
        let mut text = "abc".to_owned();
        let mut state = State {
            undo_limit: 3,
            ..Default::default()
        };
        state.index(&text);
        for _ in 0..10 {
            state.record(&mut text, 0..0, "x".into(), None, None);
        }
        assert_eq!(state.undo.len(), 3);
        for _ in 0..3 {
            assert!(state.undo(&mut text, false));
        }
        assert!(!state.undo(&mut text, false));
    }

    #[test]
    fn delta_history_does_not_retain_full_documents_and_branch_revisions_are_unique() {
        let mut text = "line 中文🙂\r\n".repeat(100_000);
        let mut state = State {
            undo_limit: 100,
            ..Default::default()
        };
        state.index(&text);
        for i in 0..100 {
            state.record(&mut text, i..i, "x".to_owned(), None, None);
        }
        assert_eq!(
            state
                .undo
                .iter()
                .map(|e| e.removed.len() + e.inserted.len())
                .sum::<usize>(),
            100
        );
        let revision = state.revision;
        assert!(state.undo(&mut text, false));
        state.record(&mut text, 0..0, "y".to_owned(), None, None);
        assert!(state.revision > revision);
        assert!(state.redo.is_empty());
    }

    #[test]
    #[ignore = "manual synthetic large-buffer benchmark"]
    fn benchmark_large_incremental_edits() {
        for mb in [3, 32, 128] {
            let line = format!("中文🙂 {}\r\n", "x".repeat(180));
            let mut text = line.repeat(mb * 1024 * 1024 / line.len());
            let mut state = State::default();
            let start = std::time::Instant::now();
            state.index(&text);
            let indexing = start.elapsed();
            text.reserve(1024);
            let mut times = Vec::new();
            for i in 0..20 {
                let offset = state.line_byte_start(state.line_count() / 2);
                let start = std::time::Instant::now();
                state.record(
                    &mut text,
                    offset..offset,
                    if i % 2 == 0 { "中" } else { "\n" }.to_owned(),
                    None,
                    None,
                );
                times.push(start.elapsed());
            }
            times.sort();
            eprintln!(
                "{mb} MiB: index {indexing:?}, middle-edit median {:?}, max {:?}, history {} bytes",
                times[10],
                times[19],
                state
                    .undo
                    .iter()
                    .map(|e| e.removed.len() + e.inserted.len())
                    .sum::<usize>()
            );
            assert_eq!(state.characters, text.chars().count());
            assert_ranges(&state, &text);
        }
    }

    #[test]
    fn select_all_and_copy_keep_long_line_layout_chunk_and_viewport() {
        let original = "abcde".repeat(80_000);
        let mut text = original.clone();
        let mut state = editor::EditorState {
            pending_selection: Some(100_000..100_000),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut baseline = None;
        for frame in 0..9 {
            let events = match frame {
                3 => vec![egui::Event::Key {
                    key: egui::Key::A, physical_key: None, pressed: true,
                    repeat: false, modifiers: egui::Modifiers::COMMAND,
                }],
                4 => vec![egui::Event::Copy],
                8 => vec![egui::Event::Key {
                    key: egui::Key::End, physical_key: None, pressed: true,
                    repeat: false, modifiers: egui::Modifiers::SHIFT,
                }],
                _ => vec![],
            };
            let output = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events, ..Default::default()
            }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    editor::show(ui, &mut text, &mut state, 1, &crate::DARK,
                        frame == 0, crate::tr(crate::Lang::En));
                });
            });
            let geometry = ctx.data(|data| data.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(
                egui::Id::new(("editor_scroll_geometry", 1u64)))).unwrap();
            if frame == 2 { baseline = Some((state.large.window_bytes.clone(), geometry.1)); }
            if (3..8).contains(&frame) {
                let (bytes, offset) = baseline.as_ref().unwrap();
                assert_eq!(&state.large.window_bytes, bytes,
                    "select-all/copy must not replace the visible long-line chunk with the document tail");
                assert!((geometry.1 - *offset).length() < 0.5,
                    "select-all/copy must preserve the long-line viewport");
            }
            if frame == 8 {
                assert_eq!(state.large.window_bytes.end, original.len(),
                    "explicit Shift+End must reveal EOF even when the all-selection stays unchanged");
            }
            if frame == 4 {
                assert!(output.platform_output.commands.iter().any(|command|
                    matches!(command, egui::OutputCommand::CopyText(value) if value == &original)));
            }
        }
    }

    #[test]
    fn select_all_copies_entire_document_not_only_the_visible_window() {
        let original = "中文 line\r\n".repeat(25000);
        let mut text = original.clone();
        let mut state = editor::EditorState::default();
        let ctx = egui::Context::default();
        let mut copied = false;
        for frame in 0..5 {
            let events = match frame {
                2 => vec![egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                3 => vec![egui::Event::Copy],
                _ => vec![],
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    modifiers: if frame == 2 {
                        egui::Modifiers::COMMAND
                    } else {
                        egui::Modifiers::default()
                    },
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        editor::show(
                            ui,
                            &mut text,
                            &mut state,
                            1,
                            &crate::DARK,
                            frame == 0,
                            crate::tr(crate::Lang::En),
                        );
                    });
                },
            );
            copied |= output.platform_output.commands.iter().any(
                |cmd| matches!(cmd, egui::OutputCommand::CopyText(value) if value == &original),
            );
        }
        assert!(copied);
        assert_eq!(text, original);
    }

    #[test]
    fn large_document_layout_is_bounded_and_editing_undo_preserves_other_lines() {
        let original = (0..18000)
            .map(|i| format!("row {i}: 中文 {}\n", "x".repeat(100)))
            .collect::<String>();
        let mut text = original.clone();
        let mut state = editor::EditorState::default();
        let ctx = egui::Context::default();
        let mut last = None;
        for frame in 0..7 {
            let events = match frame {
                3 => vec![egui::Event::Text("inserted".to_owned())],
                5 => vec![egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                _ => vec![],
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    modifiers: if frame == 5 {
                        egui::Modifiers::COMMAND
                    } else {
                        egui::Modifiers::default()
                    },
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        editor::show(
                            ui,
                            &mut text,
                            &mut state,
                            1,
                            &crate::DARK,
                            frame == 1,
                            crate::tr(crate::Lang::En),
                        );
                    });
                },
            );
            if frame == 2 {
                assert!(state.large.laid_out_bytes < original.len() / 10);
            }
            if frame == 3 {
                assert_eq!(text.len(), original.len() + "inserted".len());
                assert!(text.ends_with(&original[original.len() - 1000..]));
            }
            last = Some(output);
        }
        assert_eq!(text, original);
        assert!(last.is_some());
    }

    #[test]
    fn scrolling_to_middle_then_editing_uses_global_line_offsets() {
        let mut text = (0..18000)
            .map(|i| format!("row {i}: {}\n", "x".repeat(100)))
            .collect::<String>();
        let original = text.clone();
        let mut state = editor::EditorState::default();
        let ctx = egui::Context::default();
        let mut target = None;
        let mut expected_start = 0;
        for frame in 0..10 {
            let mut events = vec![];
            if frame == 2 {
                events = vec![
                    egui::Event::PointerMoved(egui::pos2(200.0, 200.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(-100.0, -5000.0),
                        modifiers: egui::Modifiers::default(),
                    },
                ];
            }
            if frame == 6 || frame == 7 {
                let pos = target.unwrap();
                events = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 6,
                        modifiers: egui::Modifiers::default(),
                    },
                ];
            }
            if frame == 8 {
                events = vec![egui::Event::Text("INSERTED".to_owned())];
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    time: Some(frame as f64),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        editor::show(
                            ui,
                            &mut text,
                            &mut state,
                            1,
                            &crate::DARK,
                            false,
                            crate::tr(crate::Lang::En),
                        );
                    });
                },
            );
            if frame == 5 {
                assert!(state.large.window_lines.start > 100);
                expected_start = state.large.window_bytes.start;
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape
                        && text.galley.text().chars().all(|c| c.is_ascii_digit())
                        && text.pos.y > 150.0
                        && text.pos.y < 200.0
                    {
                        target = Some(egui::pos2(150.0, text.pos.y + 5.0));
                        break;
                    }
                }
            }
        }
        assert_eq!(text.len(), original.len() + 8);
        assert_eq!(text[..expected_start], original[..expected_start]);
        assert!(text[expected_start..].contains("INSERTED"));
        assert!(text.ends_with(&original[original.len() - 1000..]));
    }
}
