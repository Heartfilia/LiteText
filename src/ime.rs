//! egui-winit 0.31 uses `IMEOutput::rect` for the native candidate area,
//! although TextEdit also supplies the precise `cursor_rect`. A multiline
//! editor can fill the viewport (or be taller than it), placing candidates at
//! its bottom rather than beside the insertion caret. Normalize at end-pass so
//! every focused TextEdit, including Markdown and dialogs, uses the caret.
use eframe::egui;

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
