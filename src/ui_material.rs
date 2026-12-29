//! Opaque, theme-aware surfaces shared by system windows and conflict cards.
use crate::{Palette, opaque_tint};
use eframe::egui::{self, Color32, RichText, Stroke};

pub(crate) fn accent(pal: &Palette) -> Color32 {
    pal.accent.lerp_to_gamma(
        if pal.dark {
            crate::DARK.accent
        } else {
            crate::LIGHT.accent
        },
        0.65,
    )
}

pub(crate) fn floating(pal: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.bg_panel)
        .stroke(Stroke::new(1.0_f32, pal.bg_elevated))
        .corner_radius(14)
        .inner_margin(20)
        .shadow(egui::epaint::Shadow {
            offset: [0, 6],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if pal.dark { 65 } else { 24 }),
        })
}

pub(crate) fn card(pal: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.bg_window)
        .stroke(Stroke::new(
            1.0_f32,
            opaque_tint(pal.bg_window, pal.text_faint, 0.16),
        ))
        .corner_radius(10)
        .inner_margin(14)
}

pub(crate) fn control(ui: &egui::Ui, rect: egui::Rect, pal: &Palette, active: bool, hovered: bool) {
    let accent = accent(pal);
    let fill = if active {
        opaque_tint(pal.bg_window, accent, 0.09)
    } else if hovered {
        opaque_tint(pal.bg_window, pal.text_faint, 0.06)
    } else {
        pal.bg_panel
    };
    let border = if active || hovered {
        opaque_tint(pal.bg_window, accent, 0.65)
    } else {
        opaque_tint(pal.bg_window, pal.text_faint, 0.22)
    };
    ui.painter().rect(
        rect,
        7,
        fill,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
}

#[derive(Clone, Copy)]
pub(crate) enum SettingsIcon {
    Theme,
    Font,
    Shortcuts,
    Diagnostics,
}

/// A navigation destination, not a form action. Keep the entire row focusable.
pub(crate) fn navigation(
    ui: &mut egui::Ui,
    pal: &Palette,
    label: &str,
    icon: SettingsIcon,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let color = accent(pal);
    let hover = crate::ui_motion::hover(ui, &response);
    if hover > 0. {
        ui.painter()
            .rect_filled(rect, 7, opaque_tint(pal.bg_window, color, 0.07 * hover));
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            7,
            Stroke::new(1.5_f32, color),
            egui::StrokeKind::Inside,
        );
    }
    let center = egui::pos2(rect.left() + 17.0, rect.center().y);
    let painter = ui.painter();
    let ink = opaque_tint(pal.bg_window, pal.text_main, 0.65);
    let stroke = Stroke::new(1.4_f32, ink);
    match icon {
        SettingsIcon::Theme => {
            painter.circle_stroke(center, 7.0, stroke);
            painter.circle_filled(center + egui::vec2(2.5, -2.5), 2.0, color);
            painter.line_segment(
                [
                    center + egui::vec2(-4.0, 3.0),
                    center + egui::vec2(3.0, 3.0),
                ],
                stroke,
            );
        }
        SettingsIcon::Font => {
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                "A",
                egui::FontId::proportional(18.0),
                ink,
            );
        }
        SettingsIcon::Shortcuts => {
            painter.rect_stroke(
                egui::Rect::from_center_size(center, egui::vec2(18.0, 12.0)),
                3,
                stroke,
                egui::StrokeKind::Inside,
            );
            for x in [-5.0, 0.0, 5.0] {
                painter.circle_filled(center + egui::vec2(x, -2.0), 1.0, ink);
            }
            painter.line_segment(
                [
                    center + egui::vec2(-4.0, 3.0),
                    center + egui::vec2(4.0, 3.0),
                ],
                stroke,
            );
        }
        SettingsIcon::Diagnostics => {
            for (x, h) in [(-5.0, 4.0), (0.0, 8.0), (5.0, 12.0)] {
                painter.line_segment(
                    [center + egui::vec2(x, 6.0), center + egui::vec2(x, 6.0 - h)],
                    stroke,
                );
            }
        }
    }
    let text = crate::tool_ui::caption_galley(
        ui,
        label,
        egui::FontId::proportional(13.),
        pal.text_main,
        rect.width() - 62.,
    );
    painter.galley(
        egui::pos2(rect.left() + 36., rect.center().y - text.size().y * 0.5),
        text,
        pal.text_main,
    );
    let arrow = egui::pos2(rect.right() - 13.0, rect.center().y);
    painter.line_segment(
        [arrow + egui::vec2(-2.0, -4.0), arrow + egui::vec2(2.0, 0.0)],
        stroke,
    );
    painter.line_segment(
        [arrow + egui::vec2(2.0, 0.0), arrow + egui::vec2(-2.0, 4.0)],
        stroke,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Paint the boundary and continuation cue within the footer's existing row.
pub(crate) fn scroll_boundary(
    ui: &mut egui::Ui,
    pal: &Palette,
    rect: egui::Rect,
    below: bool,
    zh: bool,
) {
    ui.painter().line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0_f32, opaque_tint(pal.bg_panel, pal.text_faint, 0.18)),
    );
    if below {
        let cue = egui::Rect::from_center_size(rect.center(), egui::vec2(24.0, 24.0));
        let center = cue.center();
        ui.painter().line_segment(
            [
                center + egui::vec2(-3.0, -1.5),
                center + egui::vec2(0.0, 1.5),
            ],
            Stroke::new(1.2_f32, pal.text_faint),
        );
        ui.painter().line_segment(
            [
                center + egui::vec2(0.0, 1.5),
                center + egui::vec2(3.0, -1.5),
            ],
            Stroke::new(1.2_f32, pal.text_faint),
        );
        ui.interact(
            cue,
            ui.id().with("settings_more_hint"),
            egui::Sense::hover(),
        )
        .on_hover_text(if zh {
            "向下滚动查看更多设置"
        } else {
            "Scroll for more settings"
        });
    }
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("settings_scroll_boundary"), (rect, below)));
}

/// Shared accessible header action. Icons keep the same hit area on every page.
fn header_action(ui: &mut egui::Ui, pal: &Palette, label: &str, back: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    let hover = crate::ui_motion::hover(ui, &response);
    if hover > 0. {
        ui.painter().rect_filled(rect, 7, pal.bg_elevated.gamma_multiply(hover));
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            7,
            Stroke::new(1.5_f32, accent(pal)),
            egui::StrokeKind::Inside,
        );
    }
    let center = rect.center();
    let segments = if back {
        [
            [egui::vec2(3.0, -5.0), egui::vec2(-2.0, 0.0)],
            [egui::vec2(-2.0, 0.0), egui::vec2(3.0, 5.0)],
        ]
    } else {
        [
            [egui::vec2(-4.0, -4.0), egui::vec2(4.0, 4.0)],
            [egui::vec2(-4.0, 4.0), egui::vec2(4.0, -4.0)],
        ]
    };
    for [a, b] in segments {
        ui.painter().line_segment(
            [center + a, center + b],
            Stroke::new(1.4_f32, pal.text_faint),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response.on_hover_text(label)
}

/// Subpages use one navigation row instead of repeating the home title and a
/// second back button. The parent owns page transitions and preference saving.
pub(crate) fn settings_subpage_header(
    ui: &mut egui::Ui,
    pal: &Palette,
    title: &str,
    zh: bool,
) -> (bool, bool) {
    let mut back_clicked = false;
    let mut close_clicked = false;
    let header = ui.horizontal(|ui| {
        let back = header_action(
            ui,
            pal,
            if zh {
                "返回系统设置"
            } else {
                "Back to settings"
            },
            true,
        );
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("settings_back_rect"), back.rect));
        back_clicked = back.clicked();
        let title_width = (ui.available_width() - 40.0).max(0.0);
        ui.allocate_ui_with_layout(
            egui::vec2(title_width, 32.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(title_width);
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .size(18.0)
                            .strong()
                            .color(pal.text_main),
                    )
                    .truncate(),
                );
            },
        );
        let close = header_action(
            ui,
            pal,
            if zh { "关闭设置" } else { "Close settings" },
            false,
        );
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("settings_close_rect"), close.rect));
        close_clicked = close.clicked();
    });
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("settings_header_rect"), header.response.rect));
    ui.add_space(6.0);
    (back_clicked, close_clicked)
}

/// One compact header for every settings subpage; no platform title bar mixed
/// with the custom material. Close still follows the existing preference flow.
pub(crate) fn settings_header(
    ui: &mut egui::Ui,
    pal: &Palette,
    title: &str,
    subtitle: &str,
    close: &str,
) -> bool {
    let mut dismissed = false;
    let header = ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
        let color = accent(pal);
        ui.painter()
            .rect_filled(rect, 10, opaque_tint(pal.bg_panel, color, 0.10));
        for (i, knob) in [0.65, 0.35, 0.6].into_iter().enumerate() {
            let y = rect.center().y - 6.0 + i as f32 * 6.0;
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left() + 9.0, y),
                    egui::pos2(rect.right() - 9.0, y),
                ],
                Stroke::new(1.4_f32, color),
            );
            ui.painter().circle_filled(
                egui::pos2(rect.left() + 9.0 + (rect.width() - 18.0) * knob, y),
                2.5,
                color,
            );
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(
                RichText::new(title)
                    .size(18.0)
                    .strong()
                    .color(pal.text_main),
            );
            ui.label(RichText::new(subtitle).size(11.0).color(pal.text_faint));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
            let hover = crate::ui_motion::hover(ui, &response);
            if hover > 0. {
                ui.painter().rect_filled(rect, 7, pal.bg_elevated.gamma_multiply(hover));
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect.shrink(1.0),
                    7,
                    Stroke::new(1.5_f32, accent(pal)),
                    egui::StrokeKind::Inside,
                );
            }
            let center = rect.center();
            for sign in [-1.0, 1.0] {
                ui.painter().line_segment(
                    [
                        center + egui::vec2(-4.0, -4.0 * sign),
                        center + egui::vec2(4.0, 4.0 * sign),
                    ],
                    Stroke::new(1.4_f32, pal.text_faint),
                );
            }
            ui.ctx()
                .data_mut(|data| data.insert_temp(egui::Id::new("settings_close_rect"), rect));
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, close));
            dismissed = response.on_hover_text(close).clicked();
        });
    });
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("settings_header_rect"), header.response.rect));
    ui.add_space(6.0);
    dismissed
}
