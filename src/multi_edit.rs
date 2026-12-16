//! Disjoint document selections. TextEdit owns the primary cursor, the rest
//! are painted against the same galley and edited in one document transaction.
use crate::{Lang, LiteTextApp, LoadedFile, ViewMode, editor, line_commands, shortcuts::Action};
use Action::*;
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
};
use std::ops::Range;

mod input;
mod lines;
pub(crate) use input::handle_input;

pub(crate) const ACTIONS: [Action; 6] = [
    SelectNextOccurrence,
    SelectAllOccurrences,
    MoveLineUp,
    MoveLineDown,
    DuplicateLineUp,
    DuplicateLineDown,
];

pub(crate) fn available(file: &LoadedFile) -> bool {
    file.view == ViewMode::Text
        && !file.is_binary
        && file.draft_text.is_some()
        && (file.editor_state.large.active
            || !crate::markdown::is_markdown(file)
            || file.markdown_mode == crate::markdown::Mode::Source)
}

fn editor_id(file: &LoadedFile) -> egui::Id {
    egui::Id::new(if file.editor_state.large.active {
        "large_editor"
    } else {
        "draft_editor"
    })
    .with(file.editor_key())
}

pub(crate) fn focused(file: &LoadedFile, ctx: &egui::Context) -> bool {
    available(file) && ctx.memory(|m| m.has_focus(editor_id(file)))
}

pub(crate) fn active(file: &LoadedFile) -> bool {
    let s = &file.editor_state;
    s.multi.active() || s.caret_active || s.block.is_some()
}

impl LiteTextApp {
    pub(crate) fn multi_edit_menu(&mut self, ui: &mut egui::Ui) {
        let enabled = self.active().is_some_and(|f| available(f) && !f.editor_state.read_only);
        for action in ACTIONS {
            if action == MoveLineUp {
                ui.separator();
            }
            let mut button = egui::Button::new(action.label(self.lang));
            if let Some(binding) = self.shortcut_keys.binding(action) {
                button = button.shortcut_text(ui.ctx().format_shortcut(&binding));
            }
            if ui.add_enabled(enabled, button).clicked() {
                ui.close_menu();
                self.run_multi_edit(ui.ctx(), action);
            }
        }
    }

    pub(crate) fn run_multi_edit(&mut self, ctx: &egui::Context, action: Action) {
        let Some(file) = self.active_mut().filter(|f| available(f)) else {
            return;
        };
        if file.editor_state.composing || file.editor_state.read_only {
            return;
        }
        let text = file.draft_text.as_deref().unwrap();
        let selection = line_commands::selected_bytes(file, text);
        if matches!(action, SelectNextOccurrence | SelectAllOccurrences) {
            if select(file, selection, action == SelectAllOccurrences).is_err() {
                self.io_error = Some(
                    if self.lang == Lang::ZhCn {
                        "匹配项超过 1,000,000 个，未更改选区。请缩小匹配范围。"
                    } else {
                        "More than 1,000,000 matches. Selection unchanged; narrow the search."
                    }
                    .into(),
                );
                return;
            }
        } else {
            lines::apply(file, ctx, selection, action);
        }
        file.editor_state.focus_requested = true;
        ctx.memory_mut(|m| m.request_focus(editor_id(file)));
        ctx.request_repaint();
    }
}

fn newline(file: &LoadedFile) -> &'static str {
    match file.newline_counts().preferred(file.line_ending) {
        crate::line_endings::LineEnding::Crlf => "\r\n",
        crate::line_endings::LineEnding::Lf => "\n",
    }
}

fn set_primary(file: &mut LoadedFile, cursor: CCursorRange) {
    let s = &mut file.editor_state;
    s.block = None;
    s.caret_active = false;
    s.block_carets.clear();
    s.selection = None;
    s.folds.expand_all();
    s.cursor = Some(cursor);
    s.pending_selection = Some(cursor.secondary.index..cursor.primary.index);
}

// All ranges have the same length, shrinking to zero after the first edit.
// Both offsets are maintained in one pass; no nth() from the document start
// per match, even for a single very long non-ASCII line.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Pos {
    byte: usize,
    ch: usize,
}

#[derive(Clone, Default)]
pub(crate) struct State {
    starts: Vec<Pos>,
    len: Pos,
    primary: usize,
    revision: (u64, u64),
    word: Option<editor::WordClass>,
    composing: bool,
}

impl State {
    pub(crate) fn active(&self) -> bool {
        self.starts.len() > 1
    }
    pub(crate) fn selected_characters(&self) -> usize {
        self.starts.len() * self.len.ch
    }

    fn cursor(&self) -> CCursorRange {
        let start = self.starts[self.primary].ch;
        CCursorRange::two(CCursor::new(start), CCursor::new(start + self.len.ch))
    }

    fn valid(&self, file: &LoadedFile) -> bool {
        let s = &file.editor_state;
        !self.starts.is_empty()
            && self.revision == (file.content_revision, s.large.revision)
            && s.selection.is_none()
            && s.block.is_none()
            && !s.caret_active
            && s.cursor.is_some_and(|c| {
                let expected = self.cursor();
                c.primary.index == expected.primary.index
                    && c.secondary.index == expected.secondary.index
                    && s.pending_selection
                        .as_ref()
                        .is_none_or(|p| p.start == c.secondary.index && p.end == c.primary.index)
            })
    }

    fn install(mut self, file: &mut LoadedFile) {
        self.revision = (file.content_revision, file.editor_state.large.revision);
        set_primary(file, self.cursor());
        file.editor_state.multi = self;
    }

    pub(crate) fn paint(
        &self,
        painter: &egui::Painter,
        output: &egui::text_edit::TextEditOutput,
        color: egui::Color32,
        mut base: usize,
    ) {
        let pos = output.galley_pos.to_vec2();
        let clip = painter.clip_rect().intersect(output.text_clip_rect);
        let view = clip.translate(-pos);
        let painter = painter.with_clip_rect(clip);
        for row in &output.galley.rows {
            if row.rect.top() >= view.bottom() {
                break;
            }
            let start = base;
            base += row.char_count_including_newline();
            if row.rect.bottom() <= view.top() || row.rect.height() <= 0.0 {
                continue;
            }
            let left = start + row.glyphs.partition_point(|g| g.max_x() < view.left());
            let right = start + row.glyphs.partition_point(|g| g.pos.x < view.right());
            let first = self.starts.partition_point(|p| p.ch + self.len.ch < left);
            for (i, p) in self.starts.iter().enumerate().skip(first) {
                if p.ch > right {
                    break;
                }
                if i == self.primary {
                    continue;
                }
                let mut rect = row.rect;
                rect.min.x = row.x_offset(p.ch.saturating_sub(start));
                let end = p.ch + self.len.ch;
                if self.len.ch == 0 {
                    rect.max.x = rect.min.x + 1.5;
                    painter.rect_filled(rect.translate(pos), 0.0, color);
                } else if end > start {
                    rect.max.x = row.x_offset(end.min(base) - start);
                    if row.ends_with_newline && end >= base {
                        rect.max.x += 4.0;
                    }
                    painter.rect_filled(rect.translate(pos), 0.0, color.gamma_multiply(0.35));
                }
            }
        }
    }
}

fn word_at(text: &str, at: usize) -> Option<(Range<usize>, Option<editor::WordClass>)> {
    use editor::{WordClass::*, word_class};
    let left = text[..at].chars().next_back();
    let right = text[at..].chars().next();
    let word = |c| matches!(word_class(c), Word | Han);
    let ch = right
        .filter(|&c| word(c))
        .or_else(|| left.filter(|&c| word(c)))
        .or_else(|| right.filter(|c| !c.is_whitespace()))?;
    if !word(ch) {
        return Some((at..at + ch.len_utf8(), None));
    }
    let class = word_class(ch);
    let same = |c: &char| word_class(*c) == class;
    let before: usize = text[..at]
        .chars()
        .rev()
        .take_while(same)
        .map(char::len_utf8)
        .sum();
    let after: usize = text[at..]
        .chars()
        .take_while(same)
        .map(char::len_utf8)
        .sum();
    Some((at - before..at + after, Some(class)))
}

fn select(file: &mut LoadedFile, mut range: Range<usize>, all: bool) -> Result<(), ()> {
    const LIMIT: usize = 1_000_000;
    let text = file.draft_text.as_deref().unwrap();
    let old = &file.editor_state.multi;
    let implicit = range.is_empty();
    let continuing = !implicit && old.valid(file);
    let word = if implicit {
        let Some((found, class)) = word_at(text, range.start) else {
            return Ok(());
        };
        range = found;
        class
    } else if continuing {
        old.word
    } else {
        None
    };
    let needle = &text[range.clone()];
    let len = Pos {
        byte: needle.len(),
        ch: needle.chars().count(),
    };
    let origin = Pos {
        byte: range.start,
        ch: text[..range.start].chars().count(),
    };
    let boundary = |byte: usize| {
        word.is_none_or(|class| {
            let same = |c| editor::word_class(c) == class;
            !text[..byte].chars().next_back().is_some_and(same)
                && !text[byte + len.byte..].chars().next().is_some_and(same)
        })
    };
    let mut state = State {
        len,
        word,
        ..Default::default()
    };
    if all {
        // Split at the seed so an overlapping earlier match cannot consume it.
        let mut prev = Pos::default();
        for byte in text[..range.start]
            .match_indices(needle)
            .map(|(i, _)| i)
            .chain(std::iter::once(range.start))
            .chain(
                text[range.end..]
                    .match_indices(needle)
                    .map(|(i, _)| range.end + i),
            )
        {
            if byte != range.start && !boundary(byte) {
                continue;
            }
            if state.starts.len() >= LIMIT {
                return Err(());
            }
            if byte == range.start {
                state.primary = state.starts.len();
            }
            prev.ch += text[prev.byte..byte].chars().count();
            prev.byte = byte;
            state.starts.push(prev);
        }
    } else {
        if continuing {
            state = std::mem::take(&mut file.editor_state.multi);
        } else {
            state.starts.push(origin);
        }
        if !implicit {
            let mut next = None;
            for i in (state.primary..state.starts.len()).chain(0..state.primary) {
                let start = state.starts[i].byte + len.byte;
                let end = state.starts.get(i + 1).map_or(text.len(), |p| p.byte);
                if let Some(byte) = text[start..end]
                    .match_indices(needle)
                    .map(|(j, _)| start + j)
                    .find(|&b| boundary(b))
                {
                    next = Some((i + 1, byte));
                    break;
                }
                if i + 1 == state.starts.len()
                    && let Some(byte) = text[..state.starts[0].byte]
                        .match_indices(needle)
                        .map(|(j, _)| j)
                        .find(|&b| boundary(b))
                {
                    next = Some((0, byte));
                    break;
                }
            }
            if let Some((i, byte)) = next {
                if state.starts.len() >= LIMIT {
                    file.editor_state.multi = state;
                    return Err(());
                }
                state.starts.insert(
                    i,
                    Pos {
                        byte,
                        ch: text[..byte].chars().count(),
                    },
                );
                state.primary = i;
            }
        }
    }
    state.install(file);
    Ok(())
}
