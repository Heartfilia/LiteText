//! Session-only editor commands. Document flags and anchors live on the shared
//! editor, never on a split pane or in global preferences.
use crate::{
    Lang, LiteTextApp, LoadedFile, TabAction, egui, line_commands, multi_edit, text_tools,
};
use egui::{
    Context, Event, Key,
    text::{CCursor, CCursorRange},
};
use std::{collections::BTreeSet, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    PinWindow,
    ReadOnly,
    CompareSaved,
    LocalHistory,
    SelectionTab,
    AutoPairs,
    Bookmark,
    Previous,
    Next,
    ClearBookmarks,
}

use Command::*;
#[cfg(test)]
mod tests;
pub(crate) const COMMANDS: [Command; 10] = [
    PinWindow,
    ReadOnly,
    CompareSaved,
    LocalHistory,
    SelectionTab,
    AutoPairs,
    Bookmark,
    Previous,
    Next,
    ClearBookmarks,
];

impl Command {
    pub(crate) fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            PinWindow => ("窗口置顶", "Always on top"),
            ReadOnly => ("只读模式", "Read-only mode"),
            CompareSaved => ("与上次保存版本对比", "Compare with last saved"),
            LocalHistory => ("本地历史版本", "Local history"),
            SelectionTab => ("选区新建标签", "New tab from selection"),
            AutoPairs => ("自动配对括号和引号", "Auto-pair brackets and quotes"),
            Bookmark => ("切换行书签", "Toggle line bookmark"),
            Previous => ("上一个书签", "Previous bookmark"),
            Next => ("下一个书签", "Next bookmark"),
            ClearBookmarks => ("清空行书签", "Clear bookmarks"),
        };
        if zh { cn } else { en }
    }

    pub(crate) fn enabled(self, file: &LoadedFile) -> bool {
        match self {
            PinWindow => true,
            ReadOnly => !file.is_binary && file.draft_text.is_some(),
            CompareSaved | LocalHistory => file.draft_text.is_some() && !file.path.as_os_str().is_empty(),
            SelectionTab => {
                multi_edit::available(file)
                    && !multi_edit::active(file)
                    && crate::text_processing::selected(file)
            }
            AutoPairs | Bookmark => multi_edit::available(file),
            _ => multi_edit::available(file) && !file.editor_state.tools.bookmarks.is_empty(),
        }
    }
}

impl LiteTextApp {
    pub(crate) fn editing_command(&mut self, ctx: &Context, id: u64, cmd: Command) {
        if self.shortcuts_blocked() {
            return;
        }
        if cmd == PinWindow {
            self.on_top = !self.on_top;
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            }));
            return;
        }
        if self.reload_in_progress(id) {
            return;
        }
        let Some(file) = self.files.iter_mut().find(|f| f.id == id && cmd.enabled(f)) else {
            return;
        };
        match cmd {
            PinWindow => unreachable!(),
            ReadOnly => {
                file.editor_state.read_only = !file.editor_state.read_only;
                file.editor_state.composing = false;
                file.editor_state.multi = Default::default();
                file.editor_state.block = None;
                file.editor_state.block_carets.clear();
                file.editor_state.caret_active = false;
                self.auto_save_state.remove(&id);
            }
            AutoPairs => file.editor_state.no_pairs ^= true,
            CompareSaved => self.compare_saved(ctx, id),
            LocalHistory => self.open_local_history(Some(id)),
            SelectionTab => {
                let text = file.draft_text.as_deref().unwrap();
                let range = line_commands::selected_bytes(file, text);
                if range.is_empty() {
                    return;
                }
                let body = text[range].to_owned();
                self.new_document();
                text_tools::replace_range(self.active_mut().unwrap(), ctx, 0..0, body);
                self.focus_editor = self.active_id;
            }
            ClearBookmarks => file.editor_state.tools.bookmarks.clear(),
            Bookmark | Previous | Next => {
                let line = file
                    .editor_state
                    .selection
                    .map_or(file.editor_state.cursor_line, |(a, _)| a);
                let text = file.draft_text.as_deref().unwrap();
                let (start, end) = line_bounds(file, text, line);
                let bookmarks = &mut file.editor_state.tools.bookmarks;
                if cmd == Bookmark {
                    toggle(bookmarks, start..end);
                } else {
                    let pos = if cmd == Previous {
                        bookmarks
                            .range(..start)
                            .next_back()
                            .or_else(|| bookmarks.last())
                    } else {
                        bookmarks.range(end..).next().or_else(|| bookmarks.first())
                    };
                    let Some(&pos) = pos else { return };
                    let large = &file.editor_state.large;
                    let line = if large.active && large.indexed_len == Some(text.len()) {
                        large.line_for_byte(pos)
                    } else {
                        text.as_bytes()[..pos.min(text.len())]
                            .iter()
                            .filter(|&&b| b == b'\n')
                            .count()
                    };
                    text_tools::reveal_line(file, ctx, line + 1);
                    self.active_id = Some(id);
                    self.focus_editor = Some(id);
                }
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn editing_tab_menu(
        &self,
        ui: &mut egui::Ui,
        file: &LoadedFile,
    ) -> Option<TabAction> {
        let zh = self.lang == Lang::ZhCn;
        let mut picked = None;
        let mut row = |ui: &mut egui::Ui, cmd: Command, selected: bool| {
            let button = egui::Button::new(cmd.label(zh)).selected(selected);
            if ui.add_enabled(cmd.enabled(file), button).clicked() {
                picked = Some(TabAction::Editing(file.id, cmd, ui.ctx().clone()));
                ui.close_menu();
            }
        };
        row(ui, ReadOnly, file.editor_state.read_only);
        row(ui, CompareSaved, false);
        row(ui, LocalHistory, false);
        row(ui, SelectionTab, false);
        ui.menu_button(
            if zh {
                "编辑选项"
            } else {
                "Editing options"
            },
            |ui| {
                row(ui, PinWindow, self.on_top);
                row(ui, AutoPairs, !file.editor_state.no_pairs);
                ui.separator();
                for cmd in [Bookmark, Previous, Next, ClearBookmarks] {
                    row(ui, cmd, false);
                }
            },
        );
        ui.menu_button(if zh { "复制信息" } else { "Copy info" }, |ui| {
            let path = (!file.path.as_os_str().is_empty())
                .then(|| std::path::absolute(&file.path).ok())
                .flatten();
            for (label, value) in [
                (
                    if zh { "文件名" } else { "File name" },
                    Some(file.name.clone()),
                ),
                (
                    if zh { "完整路径" } else { "Full path" },
                    path.as_ref().map(|p| p.display().to_string()),
                ),
                (
                    if zh {
                        "所在目录"
                    } else {
                        "Parent directory"
                    },
                    path.as_ref()
                        .and_then(|p| p.parent())
                        .map(|p| p.display().to_string()),
                ),
            ] {
                if ui
                    .add_enabled(value.is_some(), egui::Button::new(label))
                    .clicked()
                    && let Some(value) = value
                {
                    ui.ctx().copy_text(value);
                    ui.close_menu();
                }
            }
        });
        picked
    }
}

fn line_bounds(file: &LoadedFile, text: &str, line: usize) -> (usize, usize) {
    let large = &file.editor_state.large;
    if large.active && large.indexed_len == Some(text.len()) {
        return large.bookmark_bounds(line, text.len());
    }
    let start = if line == 0 {
        0
    } else {
        text.match_indices('\n')
            .nth(line - 1)
            .map_or(text.len(), |(i, _)| i + 1)
    };
    let end = text[start..]
        .find('\n')
        .map_or(text.len() + 1, |i| start + i + 1);
    (start, end)
}

fn toggle(points: &mut BTreeSet<usize>, line: Range<usize>) {
    if points.range(line.clone()).next().is_some() {
        points.retain(|p| !line.contains(p));
    } else {
        points.insert(line.start);
    }
}

pub(crate) fn gutter_click(response: &egui::Response) -> bool {
    response.clicked()
        && response
            .interact_pointer_pos()
            .is_some_and(|p| p.x < response.rect.left() + crate::editor::BOOKMARK_WIDTH)
}

pub(crate) fn bookmark_row(
    points: &mut BTreeSet<usize>,
    bytes: Range<usize>,
    clicked: bool,
    painter: &egui::Painter,
    rect: egui::Rect,
    color: egui::Color32,
) {
    if clicked {
        toggle(points, bytes.clone());
    }
    if points.range(bytes).next().is_some() {
        painter.circle_filled(egui::pos2(rect.left() + 5., rect.center().y), 3., color);
    }
}

// Keep copy, cursor motion, selection and scrolling available. Filter only
// while the document owns input; a focused Find field remains editable.
pub(crate) fn protect_input(ctx: &Context, id: egui::Id, focus: bool) {
    if !focus && !ctx.memory(|m| m.has_focus(id)) {
        return;
    }
    ctx.input_mut(|i| {
        i.events.retain(|e| match e {
            Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) => false,
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                !matches!(key, Key::Tab | Key::Enter | Key::Backspace | Key::Delete)
                    && !((modifiers.command || modifiers.ctrl)
                        && matches!(
                            key,
                            Key::Z
                                | Key::Y
                                | Key::K
                                | Key::U
                                | Key::W
                                | Key::H
                                | Key::D
                                | Key::X
                                | Key::V
                        ))
            }
            _ => true,
        })
    });
}

fn close(c: char) -> Option<char> {
    Some(match c {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '\'' | '"' => c,
        _ => return None,
    })
}

pub(crate) fn pair_input(file: &mut LoadedFile, ctx: &Context) {
    let state = &file.editor_state;
    if state.no_pairs
        || state.read_only
        || state.composing
        || state.pending_selection.is_some()
        || state.selection.is_some()
        || multi_edit::active(file)
        || !multi_edit::focused(file, ctx)
    {
        return;
    }
    // Only intercept a single typed delimiter. Never reinterpret paste, IME
    // commits, key repeats mixed with navigation, or typing into a dialog.
    let typed = ctx.input(|i| {
        let mut typed = None;
        for e in &i.events {
            match e {
                Event::Text(s) if typed.is_none() && s.len() == 1 => {
                    typed = s.chars().next().map(Some)
                }
                Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    modifiers,
                    repeat: false,
                    ..
                } if typed.is_none() && modifiers.is_none() => typed = Some(None),
                Event::Text(_)
                | Event::Paste(_)
                | Event::Ime(_)
                | Event::Cut
                | Event::PointerButton { .. } => return None,
                Event::Key {
                    key:
                        Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::Backspace
                        | Key::Delete
                        | Key::Enter,
                    pressed: true,
                    ..
                } => return None,
                _ => {}
            }
        }
        typed
    });
    let Some(typed) = typed.filter(|c| c.is_none_or(|c| "()[]{}\"'".contains(c))) else {
        return;
    };
    let Some(cursor) = state.cursor else { return };
    let start = cursor.primary.index.min(cursor.secondary.index);
    let range = line_commands::selected_bytes(file, file.draft_text.as_deref().unwrap());
    let text = file.draft_text.as_deref().unwrap();
    let next = text[range.end..].chars().next();
    let Some(c) = typed else {
        if !range.is_empty() || start == 0 {
            return;
        }
        let Some(left) = text[..range.start].chars().next_back() else {
            return;
        };
        if next.is_none() || close(left) != next {
            return;
        }
        // All supported delimiters are ASCII. Delete both bytes as one edit.
        let at = start - 1;
        text_tools::replace_range_with_cursor(
            file,
            ctx,
            range.start - 1..range.end + 1,
            String::new(),
            Some(CCursorRange::one(CCursor::new(at))),
        );
        file.editor_state.pending_selection = Some(at..at);
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                !matches!(
                    e,
                    Event::Key {
                        key: Key::Backspace,
                        pressed: true,
                        ..
                    }
                )
            })
        });
        ctx.request_repaint();
        return;
    };
    let quote = matches!(c, '\'' | '"');
    if quote
        && text[..range.start]
            .bytes()
            .rev()
            .take_while(|b| *b == b'\\')
            .count()
            % 2
            == 1
    {
        return;
    }
    if range.is_empty() && next == Some(c) && (quote || close(c).is_none()) {
        file.editor_state.pending_selection = Some(start + 1..start + 1);
    } else {
        let Some(end) = close(c) else { return };
        if range.is_empty()
            && (next.is_some_and(|n| n.is_alphanumeric() || n == '_')
                || quote
                    && text[..range.start]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_alphanumeric))
        {
            return;
        }
        let replacement = format!("{c}{}{end}", &text[range.clone()]);
        let after = CCursorRange::two(
            CCursor::new(cursor.secondary.index + 1),
            CCursor::new(cursor.primary.index + 1),
        );
        text_tools::replace_range_with_cursor(file, ctx, range, replacement, Some(after));
        file.editor_state.pending_selection = Some(after.secondary.index..after.primary.index);
    }
    ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(_))));
    ctx.request_repaint();
}

// Match only the current layout (a bounded fragment for large documents).
fn pair_at(text: &str, at: usize) -> Option<(usize, usize)> {
    let bracket = |c: char| "()[]{}".contains(c);
    let mut chars = text.chars().enumerate().skip(at.saturating_sub(1));
    let prior = if at > 0 { chars.next() } else { None };
    let (i, c) = chars
        .next()
        .filter(|&(_, c)| bracket(c))
        .or_else(|| prior.filter(|&(_, c)| bracket(c)))?;
    let mut stack = Vec::new();
    if close(c).is_some() {
        for (p, ch) in text
            .chars()
            .enumerate()
            .skip(i)
            .take(65536)
            .filter(|&(_, c)| bracket(c))
        {
            if let Some(end) = close(ch) {
                stack.push(end);
            } else if stack.pop() != Some(ch) {
                return None;
            }
            if stack.is_empty() {
                return Some((i, p));
            }
        }
    } else {
        let end = text_tools::byte_at(text, i + 1);
        for (n, ch) in text[..end]
            .chars()
            .rev()
            .take(65536)
            .enumerate()
            .filter(|&(_, c)| bracket(c))
        {
            if let Some(end) = close(ch) {
                if stack.pop() != Some(end) {
                    return None;
                }
            } else {
                stack.push(ch);
            }
            if stack.is_empty() {
                return Some((i - n, i));
            }
        }
    }
    None
}

pub(crate) fn highlight(
    painter: &egui::Painter,
    output: &egui::text_edit::TextEditOutput,
    color: egui::Color32,
) {
    if !output.response.has_focus() {
        return;
    }
    let Some(cursor) = output
        .state
        .cursor
        .char_range()
        .filter(|c| c.primary.index == c.secondary.index)
    else {
        return;
    };
    let galley = &output.galley;
    let Some((a, b)) = pair_at(galley.text(), cursor.primary.index) else {
        return;
    };
    for idx in [a, b] {
        let cur = galley.from_ccursor(CCursor::new(idx)).rcursor;
        let row = &galley.rows[cur.row];
        if cur.column >= row.glyphs.len() || row.rect.height() <= 0. {
            continue;
        }
        let mut rect = row.rect;
        rect.min.x = row.x_offset(cur.column);
        rect.max.x = row.x_offset(cur.column + 1);
        painter.rect_filled(
            rect.translate(output.galley_pos.to_vec2()),
            2.,
            color.gamma_multiply(0.24),
        );
    }
}
