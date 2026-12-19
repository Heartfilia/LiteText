//! Shared icon and upward-opening menu for workspace views in the status bar.
use crate::{Lang, Palette, opaque_tint};
use eframe::egui::{self, Align2, Color32, FontId, Id, Rect, Sense, Ui, pos2, vec2};

pub(crate) struct Picker<M: 'static> {
    pub id: Id,
    pub title: &'static str,
    pub current: M,
    pub choices: &'static [M],
    pub label: fn(M, bool) -> &'static str,
    pub paint: fn(&Ui, Rect, M, Color32),
}

impl<M: Copy + Eq> Picker<M> {
    pub(crate) fn show(self, ui: &mut Ui, lang: Lang, pal: &Palette, enabled: bool) -> Option<M> {
        let Self {
            id,
            title,
            current,
            choices,
            label,
            paint,
        } = self;
        let zh = lang == Lang::ZhCn;
        let name = label(current, zh);
        let hint = if zh {
            format!("{title} 视图：{name}（点击切换）")
        } else {
            format!("{title} view: {name} (click to change)")
        };
        let (rect, _) = ui.allocate_exact_size(vec2(24., 14.), Sense::hover());
        // Match the padded hit target of the neighboring TAB and LF pickers.
        let hit = rect.expand2(vec2(3., 5.)).intersect(ui.clip_rect());
        let response = ui.interact(
            hit,
            id,
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &hint));
        ui.ctx()
            .data_mut(|data| data.insert_temp(id.with("rect"), rect));
        if enabled {
            if response.clicked() {
                ui.memory_mut(|m| m.toggle_popup(id));
            }
            let active = response.hovered() || ui.memory(|m| m.is_popup_open(id));
            ui.painter().rect_filled(
                rect.expand2(vec2(2., 3.)),
                4.,
                opaque_tint(pal.bg_panel, pal.accent, if active { 0.34 } else { 0.18 }),
            );
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(hint);
        } else if ui.memory(|m| m.is_popup_open(id)) {
            ui.memory_mut(|m| m.close_popup());
        }
        paint(
            ui,
            Rect::from_center_size(rect.center(), vec2(15., 13.)),
            current,
            if enabled { pal.accent } else { pal.text_faint },
        );
        if !enabled || !ui.memory(|m| m.is_popup_open(id)) {
            return None;
        }

        let mut picked = None;
        let popup = egui::Area::new(id.with("popup"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(rect.left_top() - vec2(0., 8.))
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(pal.bg_panel)
                    .show(ui, |ui| {
                        let font = FontId::proportional(13.);
                        let label_width = choices
                            .iter()
                            .map(|&mode| {
                                ui.painter()
                                    .layout_no_wrap(
                                        label(mode, zh).into(),
                                        font.clone(),
                                        pal.text_main,
                                    )
                                    .size()
                                    .x
                            })
                            .fold(0.0_f32, f32::max);
                        let width = (48. + label_width).clamp(96., 248.);
                        ui.set_width(width);
                        for &mode in choices {
                            let (row, response) =
                                ui.allocate_exact_size(vec2(width, 28.), Sense::click());
                            let selected = current == mode;
                            let name = label(mode, zh);
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    selected,
                                    name,
                                )
                            });
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(id.with(label(mode, false)), row)
                            });
                            if selected || response.hovered() {
                                ui.painter().rect_filled(
                                    row,
                                    4.,
                                    if selected {
                                        pal.bg_elevated
                                    } else {
                                        pal.bg_inset
                                    },
                                );
                            }
                            paint(
                                ui,
                                Rect::from_center_size(
                                    pos2(row.left() + 16., row.center().y),
                                    vec2(16., 14.),
                                ),
                                mode,
                                if selected { pal.accent } else { pal.text_main },
                            );
                            ui.painter().text(
                                pos2(row.left() + 34., row.center().y),
                                Align2::LEFT_CENTER,
                                name,
                                font.clone(),
                                if selected {
                                    pal.text_main
                                } else {
                                    pal.text_faint
                                },
                            );
                            if response
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                picked = Some(mode);
                            }
                        }
                    });
            });
        let bounds = popup.response.rect;
        ui.ctx()
            .data_mut(|data| data.insert_temp(id.with("popup_rect"), bounds));
        if picked.is_some()
            || ui.input(|i| {
                i.key_pressed(egui::Key::Escape)
                    || i.pointer.any_click()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|pos| !hit.contains(pos) && !bounds.contains(pos))
            })
        {
            ui.memory_mut(|m| m.close_popup());
        }
        picked
    }
}
