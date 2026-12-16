use super::*;
use egui::{Event, ImeEvent, Key};

enum Input {
    Insert(String),
    Delete(bool),    // backwards
    Clipboard(bool), // cut
    Cancel,
    Exit,
}

pub(crate) fn handle_input(file: &mut LoadedFile, ctx: &egui::Context, focus: bool) {
    let state = &file.editor_state.multi;
    if state.starts.is_empty() {
        return;
    }
    let focused = focused(file, ctx) || (focus && ctx.memory(|m| m.focused().is_none()));
    let clicked_editor = ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .read_response(editor_id(file))
            .is_some_and(|r| r.contains_pointer());
    if !available(file)
        || !state.valid(file)
        || file.editor_state.folds.has_collapsed()
        || clicked_editor
    {
        file.editor_state.multi = State::default();
        return;
    }
    if !state.active() {
        return;
    }
    if !focused {
        // egui clears focus at begin_pass before delivering Escape. Reclaim it
        // only when it was this document, not another text field, that lost it.
        if ctx.memory(|m| m.focused().is_none() && !m.any_popup_open())
            && ctx.input(|i| i.key_pressed(Key::Escape))
            && ctx
                .read_response(editor_id(file))
                .is_some_and(|r| r.lost_focus())
        {
            ctx.memory_mut(|m| m.request_focus(editor_id(file)));
        } else {
            return;
        }
    }
    let mut composing = state.composing;
    let mut actions = Vec::new();
    let mut done = false;
    ctx.input_mut(|i| {
        let ime = composing || i.events.iter().any(|e| matches!(e, Event::Ime(_)));
        i.events.retain(|event| {
            if done {
                return true;
            }
            match event {
                Event::Ime(ImeEvent::Enabled | ImeEvent::Preedit(_)) => composing = true,
                Event::Ime(ImeEvent::Disabled) => composing = false,
                Event::Ime(ImeEvent::Commit(value)) => {
                    composing = false;
                    if !value.is_empty() {
                        actions.push(Input::Insert(value.clone()));
                    }
                }
                Event::Text(value) | Event::Paste(value) => {
                    if !value.is_empty() {
                        actions.push(Input::Insert(value.clone()));
                    }
                }
                Event::Copy | Event::Cut => {
                    actions.push(Input::Clipboard(matches!(event, Event::Cut)))
                }
                Event::Key {
                    pressed: true,
                    key,
                    modifiers,
                    ..
                } => match key {
                    Key::Enter | Key::Backspace | Key::Delete | Key::Escape if ime => {}
                    Key::Enter => actions.push(Input::Insert(newline(file).into())),
                    Key::Backspace | Key::Delete => {
                        actions.push(Input::Delete(*key == Key::Backspace))
                    }
                    Key::Escape => {
                        actions.push(Input::Cancel);
                        done = true;
                    }
                    Key::ArrowLeft
                    | Key::ArrowRight
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::Home
                    | Key::End
                    | Key::PageUp
                    | Key::PageDown
                    | Key::Tab => {
                        actions.push(Input::Exit);
                        done = true;
                        return true;
                    }
                    Key::Z | Key::Y | Key::A if modifiers.command => {
                        actions.push(Input::Exit);
                        done = true;
                        return true;
                    }
                    _ => return true,
                },
                _ => return true,
            }
            false
        });
    });
    file.editor_state.multi.composing = composing;
    for action in actions {
        match action {
            Input::Insert(value) => replace(file, ctx, &value, false),
            Input::Delete(backward) => replace(file, ctx, "", backward),
            Input::Clipboard(cut) => {
                let state = &file.editor_state.multi;
                if state.len.byte == 0 {
                    continue;
                }
                let text = file.draft_text.as_deref().unwrap();
                let mut copied = String::new();
                for (i, p) in state.starts.iter().enumerate() {
                    if i > 0 {
                        copied.push('\n');
                    }
                    copied.push_str(&text[p.byte..p.byte + state.len.byte]);
                }
                ctx.copy_text(copied);
                if cut {
                    replace(file, ctx, "", false);
                }
            }
            Input::Cancel => {
                let cursor = file.editor_state.multi.cursor().primary;
                file.editor_state.multi = State::default();
                set_primary(file, CCursorRange::one(cursor));
                ctx.request_repaint();
            }
            Input::Exit => file.editor_state.multi = State::default(),
        }
    }
}

fn deletion(text: &str, at: usize, back: bool) -> Range<usize> {
    if text[..at].ends_with('\r') && text[at..].starts_with('\n') {
        return at - 1..at + 1;
    }
    if back {
        let prev = &text[..at];
        let len = if prev.ends_with("\r\n") {
            2
        } else {
            prev.chars().next_back().map_or(0, char::len_utf8)
        };
        at - len..at
    } else {
        let next = &text[at..];
        let len = if next.starts_with("\r\n") {
            2
        } else {
            next.chars().next().map_or(0, char::len_utf8)
        };
        at..at + len
    }
}

fn replace(file: &mut LoadedFile, ctx: &egui::Context, value: &str, backward: bool) {
    let old = &file.editor_state.multi;
    // A large paste multiplied by every occurrence must not exhaust memory.
    if value.len().saturating_mul(old.starts.len()) > 128 * 1024 * 1024 {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("multi_paste_limit"), true));
        ctx.request_repaint();
        return;
    }
    let text = file.draft_text.as_deref().unwrap();
    let added = value.chars().count();
    let mut after = State {
        composing: old.composing,
        ..Default::default()
    };
    let mut inserted = String::new();
    let preserve_marks = !file.editor_state.tools.marks.is_empty() || !file.editor_state.tools.bookmarks.is_empty();
    let mut ranges = Vec::new();
    let mut first = 0;
    let mut last = 0;
    let mut delta = 0isize;
    for (i, pos) in old.starts.iter().enumerate() {
        let range = if old.len.byte == 0 && value.is_empty() {
            deletion(text, pos.byte, backward)
        } else {
            pos.byte..pos.byte + old.len.byte
        };
        if i == 0 {
            first = range.start;
            last = first;
        } else if range.start < last {
            // Adjacent carets can address the same CRLF from either side.
            // Treat that terminator as one deletion and merge their carets.
            debug_assert!(range.end <= last && value.is_empty());
            if i == old.primary {
                after.primary = after.starts.len() - 1;
            }
            continue;
        }
        inserted.push_str(&text[last..range.start]);
        inserted.push_str(value);
        let deleted = &text[range.clone()];
        let removed = deleted.chars().count();
        let before = text[range.start..pos.byte].chars().count();
        let caret = Pos {
            byte: first + inserted.len(),
            ch: (pos.ch - before).saturating_add_signed(delta) + added,
        };
        if after.starts.last() != Some(&caret) {
            after.starts.push(caret);
        }
        if i == old.primary {
            after.primary = after.starts.len() - 1;
        }
        delta += added as isize - removed as isize;
        last = range.end;
        if preserve_marks {
            ranges.push(range);
        }
    }
    let span = first..last;
    if text[span.clone()] != inserted {
        // Keep marks in untouched gaps; the backend sees just one undoable edit.
        let tools = &mut file.editor_state.tools;
        for r in ranges.into_iter().rev() {
            tools.apply_edit(r, value.len());
        }
        let marks = std::mem::take(&mut tools.marks);
        let bookmarks = std::mem::take(&mut tools.bookmarks);
        crate::text_tools::replace_range_with_cursor(
            file,
            ctx,
            span,
            inserted,
            Some(after.cursor()),
        );
        file.editor_state.tools.marks = marks;
        file.editor_state.tools.bookmarks = bookmarks;
    }
    after.install(file);
    ctx.request_repaint();
}
