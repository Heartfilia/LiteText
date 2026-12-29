//! egui-winit 0.31 uses `IMEOutput::rect` for the native candidate area,
//! although TextEdit also supplies the precise `cursor_rect`. A multiline
//! editor can fill the viewport (or be taller than it), placing candidates at
//! its bottom rather than beside the insertion caret. Normalize at end-pass so
//! every focused TextEdit, including Markdown and dialogs, uses the caret.
use eframe::egui;

/// TextEdit inserts preedit into its buffer and feeds it to the undoer, even
/// when the IME subsequently cancels. Give it a disposable buffer and state
/// for the preview. The real selection (including direction) remains intact
/// until a nonempty commit arrives. Virtual editors pass only their window.
#[derive(Default)]
pub(crate) struct Preview {
    temporary: Option<(String, egui::text_edit::TextEditState)>,
}

#[derive(Clone, Default)]
struct Mark {
    pass: u64,
    text: String,
}

pub(crate) fn forget(data: &mut egui::util::IdTypeMap, id: egui::Id) {
    data.remove::<Mark>(id.with("ime_preview"));
}

/// A click and the first IME update may arrive before TextEdit takes focus.
/// Preview::begin needs the same focus decision so it can isolate preedit.
pub(crate) fn focus_on_composition_click(ui: &egui::Ui, id: egui::Id) {
    if ui.input(|i| {
        i.pointer.button_pressed(egui::PointerButton::Primary)
            && i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))
    }) && let Some(response) = ui.ctx().read_response(id)
        && response.hovered()
    {
        response.request_focus();
    }
}

/// The windowed editor has already painted by the time a click resolves.
/// Carry only the final unconfirmed mark to the next pass, never a commit.
pub(crate) fn defer_preedit(ctx: &egui::Context, id: egui::Id, events: &[egui::Event]) {
    use egui::{Event, ImeEvent};
    if let Some(Event::Ime(ImeEvent::Preedit(value))) = events.iter().rev().find(|e| {
        matches!(
            e,
            Event::Ime(_) | Event::Paste(_) | Event::Cut | Event::Text(_)
        )
    }) && !value.is_empty()
        && value != "\n"
        && value != "\r"
    {
        let mark = Mark {
            pass: ctx.cumulative_pass_nr(),
            text: value.clone(),
        };
        ctx.data_mut(|d| d.insert_temp(id.with("ime_preview"), mark));
        ctx.request_repaint();
    }
}

impl Preview {
    pub(crate) fn begin(ctx: &egui::Context, id: egui::Id, source: &str) -> Self {
        use egui::{Event, ImeEvent};
        let key = id.with("ime_preview");
        let pass = ctx.cumulative_pass_nr();
        let previous = ctx.data_mut(|d| d.remove_temp::<Mark>(key));
        if !ctx.memory(|m| m.has_focus(id)) {
            return Self::default();
        }
        if !ctx.input(|i| i.focused) {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, Event::Ime(ImeEvent::Preedit(_))))
            });
            return Self::default();
        }
        let mut mark = previous.filter(|m| pass <= m.pass + 1).map(|m| m.text);
        let preview = ctx.input_mut(|input| {
            if mark.is_none() && !input.events.iter().any(|e| matches!(e, Event::Ime(_))) {
                return false;
            }
            let mut mixed = false;
            let mut composing = mark.is_some();
            input.events.retain_mut(|event| {
                match event {
                    Event::Ime(ImeEvent::Enabled) => composing = true,
                    Event::Ime(ImeEvent::Preedit(value)) => {
                        composing = true;
                        mark = (!value.is_empty() && value != "\n" && value != "\r")
                            .then(|| std::mem::take(value));
                    }
                    Event::Ime(ImeEvent::Disabled) => mark = None,
                    Event::Ime(ImeEvent::Commit(value)) => {
                        mark = None;
                        // Disabled can precede Commit by a frame. Apply it to
                        // the real selection even without egui's IME state.
                        if !value.is_empty() && value != "\n" && value != "\r" {
                            *event = Event::Text(std::mem::take(value));
                            mixed = true;
                            return true;
                        }
                    }
                    Event::Key {
                        key:
                            egui::Key::Enter
                            | egui::Key::Backspace
                            | egui::Key::Delete
                            | egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                            | egui::Key::ArrowLeft
                            | egui::Key::ArrowRight,
                        pressed: true,
                        ..
                    } if composing => {}
                    Event::PointerButton { pressed: true, .. }
                    | Event::Paste(_)
                    | Event::Cut
                    | Event::Text(_)
                    | Event::Key { pressed: true, .. } => {
                        mark = None;
                        mixed = true;
                        return true;
                    }
                    _ => return true,
                }
                false
            });
            if let Some(value) = &mark
                && !mixed
            {
                input
                    .events
                    .push(Event::Ime(ImeEvent::Preedit(value.clone())));
                return true;
            }
            false
        });
        if let Some(text) = mark {
            ctx.data_mut(|d| d.insert_temp(key, Mark { pass, text }));
            if !preview {
                // Partial commit followed by a new mark: finish the edit first.
                ctx.request_repaint();
            }
        }
        Self {
            temporary: preview.then(|| {
                let original = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
                let mut disposable = egui::text_edit::TextEditState::default();
                disposable.cursor = original.cursor;
                disposable.store(ctx, id);
                (source.to_owned(), original)
            }),
        }
    }

    pub(crate) fn buffer<'a>(&'a mut self, source: &'a mut String) -> &'a mut String {
        self.temporary.as_mut().map_or(source, |(text, _)| text)
    }

    /// Keep the painted galley and native candidate rectangle. Consumers of
    /// the editor state see only the committed cursor and change flag.
    pub(crate) fn finish(self, ctx: &egui::Context, output: &mut egui::text_edit::TextEditOutput) {
        if let Some((_, original)) = self.temporary {
            original.clone().store(ctx, output.response.id);
            output.state = original;
            output.response.flags.remove(egui::response::Flags::CHANGED);
        }
    }
}

pub(crate) fn install(ctx: &egui::Context) {
    ctx.on_end_pass(
        "litetext_ime_caret_anchor",
        std::sync::Arc::new(|ctx| {
            ctx.output_mut(|output| {
                if let Some(ime) = &mut output.ime {
                    // TextEdit already supplies global egui-point coordinates,
                    // including scroll/layer transforms. egui-winit applies DPI;
                    // do not translate or scale a second time here.
                    ime.rect = ime.cursor_rect;
                }
            });
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_anchor_preserves_global_caret_and_absent_output() {
        for scale in [1.0, 1.5, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            install(&ctx);
            let caret = egui::Rect::from_min_size(egui::pos2(145.5, 83.0), egui::vec2(1.0, 22.0));
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                ctx.output_mut(|output| {
                    output.ime = Some(egui::output::IMEOutput {
                        rect: egui::Rect::from_min_size(
                            egui::pos2(100.0, -500.0),
                            egui::vec2(700.0, 4000.0),
                        ),
                        cursor_rect: caret,
                    })
                });
            });
            let ime = output.platform_output.ime.unwrap();
            assert_eq!(ime.rect, caret);
            assert_eq!(ime.cursor_rect, caret);
            // No focused TextEdit on the next frame must still disable native IME.
            let output = ctx.run(egui::RawInput::default(), |_| {});
            assert!(output.platform_output.ime.is_none());
        }
    }

    #[test]
    fn focused_multiline_textedit_candidates_follow_caret_not_editor_bottom() {
        let ctx = egui::Context::default();
        install(&ctx);
        let id = egui::Id::new("ime_multiline_regression");
        let mut text = "first line\nsecond line\nthird line".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::TextEdit::multiline(&mut text)
                        .id(id)
                        .desired_rows(25)
                        .show(ui);
                });
            },
        );
        let ime = output.platform_output.ime.unwrap();
        assert_eq!(ime.rect, ime.cursor_rect);
        assert!(
            ime.rect.height() < 40.0,
            "candidate exclusion area must be one text row"
        );
        assert!(
            ime.rect.bottom() < 100.0,
            "candidate window should be beside text, not at the editor bottom"
        );
    }
}
