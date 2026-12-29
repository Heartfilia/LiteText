//! Logical-line indentation, separate from pasted whitespace and search inputs.
use crate::{LoadedFile, ViewMode, line_commands, whitespace::TabMode};
use eframe::egui;

pub(crate) fn handle_tab(file: &mut LoadedFile, ctx: &egui::Context, mode: TabMode) {
    if file.is_binary || file.view != ViewMode::Text || file.editor_state.caret_active || file.editor_state.block.is_some() {
        return;
    }
    let id = egui::Id::new(if file.editor_state.large.active {
        "large_editor"
    } else {
        "draft_editor"
    })
    .with(file.editor_key());
    if !ctx.memory(|memory| memory.has_focus(id)) || file.editor_state.composing {
        return;
    }
    // Resolving a selection can visit the entire buffer. Only do it for an
    // actual indentation command, never for a repaint, scroll or IME event.
    if !ctx.input(|i| {
        i.key_pressed(egui::Key::Tab) && !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))
    }) {
        return;
    }
    let Some(text) = file.draft_text.as_deref() else {
        return;
    };
    let selected = line_commands::selected_bytes(file, text);
    let multiline = text[selected.clone()].contains('\n');
    let mut commands = Vec::new();
    ctx.input_mut(|input| {
        input.events.retain(|event| {
            if let egui::Event::Key {
                key: egui::Key::Tab,
                pressed: true,
                modifiers,
                ..
            } = event
                && !modifiers.alt
                && !modifiers.ctrl
                && !modifiers.command
                && (modifiers.shift || multiline)
            {
                commands.push(modifiers.shift);
                return false;
            }
            true
        })
    });
    for unindent in commands {
        let text = file.draft_text.as_deref().unwrap();
        let selected = line_commands::selected_bytes(file, text);
        let span = line_commands::line_span(text, selected.clone());
        let unit = if mode == TabMode::Default {
            "\t".to_owned()
        } else {
            " ".repeat(mode.width())
        };
        let mut edits = Vec::new();
        let mut offset = span.start;
        for line in text[span.clone()].split_inclusive('\n') {
            if unindent {
                let removed = if line.starts_with('\t') {
                    1
                } else {
                    line.bytes()
                        .take(mode.width())
                        .take_while(|&b| b == b' ')
                        .count()
                };
                if removed > 0 {
                    edits.push((offset..offset + removed, String::new()));
                }
            } else {
                edits.push((offset..offset, unit.clone()));
            }
            offset += line.len();
        }
        if span.is_empty() && !unindent {
            edits.push((span, unit));
        }
        line_commands::commit_edits(file, ctx, edits, Some(selected));
        ctx.request_repaint();
    }
}

/// Only ASCII spaces and tabs can be inherited, so their byte and character
/// counts are identical, even if the rest of this line contains Unicode.
pub(crate) fn inherited(line: &str, column: usize) -> &str {
    let len = line
        .bytes()
        .take(column)
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count();
    &line[..len]
}
