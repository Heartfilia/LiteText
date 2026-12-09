//! Shared visual language for external-file notices and checked overwrite dialogs.
use crate::{Lang, LiteTextApp, Palette, i18n::tr};
use eframe::egui::{self, Color32, RichText, Stroke};

pub(super) fn frame(pal: &Palette) -> egui::Frame {
    crate::ui_material::floating(pal)
}

/// All text actions share the same height, type size and corner radius.
pub(super) fn action(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    primary: bool,
    danger: bool,
    pal: &Palette,
) -> egui::Response {
    // Editor keyword colors may be fully saturated; soften them for controls.
    let accent = crate::ui_material::accent(pal);
    ui.add_sized(
        [width, 36.0],
        egui::Button::new(RichText::new(label).size(13.0).color(if primary {
            Color32::WHITE
        } else if danger {
            pal.danger
        } else {
            pal.text_main
        }))
        .fill(if primary { accent } else { pal.bg_window })
        .stroke(Stroke::new(
            1.0_f32,
            if primary { accent } else { pal.bg_elevated },
        ))
        .corner_radius(7),
    )
}

pub(super) fn header(ui: &mut egui::Ui, title: &str, close_label: &str, pal: &Palette) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
        ui.painter().circle_filled(
            rect.center(),
            14.0,
            pal.recovery_pending.gamma_multiply(0.13),
        );
        let ink = Stroke::new(1.6_f32, pal.recovery_pending);
        ui.painter().line_segment(
            [
                rect.center() + egui::vec2(0.0, -6.0),
                rect.center() + egui::vec2(0.0, 2.0),
            ],
            ink,
        );
        ui.painter().circle_filled(
            rect.center() + egui::vec2(0.0, 6.0),
            1.0,
            pal.recovery_pending,
        );
        ui.label(
            RichText::new(title)
                .size(16.0)
                .strong()
                .color(pal.text_main),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(rect, 6, pal.bg_elevated);
            }
            let p = rect.center();
            let s = Stroke::new(1.3_f32, pal.text_faint);
            ui.painter()
                .line_segment([p + egui::vec2(-4.0, -4.0), p + egui::vec2(4.0, 4.0)], s);
            ui.painter()
                .line_segment([p + egui::vec2(4.0, -4.0), p + egui::vec2(-4.0, 4.0)], s);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, true, close_label)
            });
            close = response.on_hover_text(close_label).clicked();
        });
    });
    ui.add_space(10.0);
    close
}

pub(super) fn path(ui: &mut egui::Ui, target: &std::path::Path, pal: &Palette) {
    egui::Frame::new()
        .fill(pal.bg_window)
        .corner_radius(7)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 20.0).max(0.0));
            let name = target
                .file_name()
                .unwrap_or(target.as_os_str())
                .to_string_lossy();
            ui.add(
                egui::Label::new(RichText::new(name).size(13.0).strong().color(pal.text_main))
                    .truncate(),
            )
            .on_hover_text(target.to_string_lossy());
            if let Some(parent) = target.parent() {
                ui.add(
                    egui::Label::new(
                        RichText::new(parent.to_string_lossy())
                            .size(11.0)
                            .color(pal.text_faint),
                    )
                    .truncate(),
                )
                .on_hover_text(target.to_string_lossy());
            }
        });
}

impl LiteTextApp {
    pub(crate) fn overwrite_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_save else {
            return;
        };
        let t = tr(self.lang);
        let zh = self.lang == Lang::ZhCn;
        let pal = &self.workspace_theme.palette(ctx.system_theme());
        let width = 420.0_f32.min((ctx.screen_rect().width() - 72.0).max(220.0));
        let mut choice = 0;
        egui::Window::new(t.save)
            .id(egui::Id::new("overwrite_target"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(frame(pal))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
                if header(
                    ui,
                    if zh {
                        "覆盖磁盘文件？"
                    } else {
                        "Overwrite disk file?"
                    },
                    t.cancel,
                    pal,
                ) {
                    choice = 2;
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(if zh {
                            "磁盘现有内容将被替换为当前工作副本。"
                        } else {
                            "Existing disk content will be replaced by your working copy."
                        })
                        .size(13.0)
                        .color(pal.text_main),
                    )
                    .wrap(),
                )
                .on_hover_text(t.overwrite_target);
                path(ui, &pending.target, pal);
                ui.add(
                    egui::Label::new(
                        RichText::new(if zh {
                            "确认前会再次检查磁盘变化。"
                        } else {
                            "Disk changes are checked again before saving."
                        })
                        .size(12.0)
                        .color(pal.text_faint),
                    )
                    .wrap(),
                );
                ui.add_space(6.0);
                let button_width = (ui.available_width() - 10.0) / 2.0;
                ui.horizontal(|ui| {
                    let cancel = action(ui, t.cancel, button_width, false, false, pal);
                    let confirm = action(ui, t.confirm_overwrite, button_width, true, false, pal);
                    #[cfg(test)]
                    ctx.data_mut(|data| {
                        data.insert_temp(egui::Id::new("overwrite_confirm_rect"), confirm.rect);
                        data.insert_temp(egui::Id::new("overwrite_cancel_rect"), cancel.rect);
                    });
                    if cancel.clicked() {
                        choice = 2;
                    }
                    if confirm.clicked() {
                        choice = 1;
                    }
                });
            });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            choice = 2;
        }
        if choice != 0 {
            let pending = self.pending_save.take().unwrap();
            if choice == 1 {
                self.commit_save(pending.id, &pending.target, Some(&pending.expected));
            }
        }
    }
}
