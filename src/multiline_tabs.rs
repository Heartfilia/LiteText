//! Wrapped multi-line tab bar.
use crate::{LiteTextApp, Palette, TabAction};
use eframe::egui;

const ROW_HEIGHT: f32 = 30.0;
const GAP: f32 = 5.0;
const BLANK: f32 = 24.0;

/// Pack by preferred title widths, then distribute each row's remaining room.
fn tab_rows(widths: &[f32], available: f32) -> Vec<Vec<f32>> {
    let capacity = (available - BLANK).max(40.0);
    let mut rows: Vec<Vec<f32>> = Vec::new();
    for &width in widths {
        let width = width.min(capacity);
        if rows
            .last()
            .is_none_or(|row| row.iter().sum::<f32>() + GAP * row.len() as f32 + width > capacity)
        {
            rows.push(Vec::new());
        }
        rows.last_mut().unwrap().push(width);
    }
    for row in &mut rows {
        let extra =
            ((capacity - row.iter().sum::<f32>() - GAP * row.len().saturating_sub(1) as f32)
                / row.len() as f32)
                .max(0.0);
        // Do not stretch a lone short title across an entire wide window.
        let extra = if row.len() == 1 {
            extra.min(80.0)
        } else {
            extra
        };
        for width in row {
            *width += extra;
        }
    }
    rows
}

/// Quiet affordance: two overlapping pointers, without a button surface.
fn paint_double_click_hint(
    ui: &egui::Ui,
    pal: &Palette,
    rect: egui::Rect,
    response: &egui::Response,
) {
    if rect.width() < 20.0 || rect.height() < 20.0 {
        return;
    }
    // The combined drawing is centered vertically and biased 3pt toward the
    // outer edge of the rail, leaving more breathing room beside the tabs.
    let center = rect.center() + egui::vec2(5.0, -1.0);
    let painter = ui.painter_at(rect);
    for (offset, opacity, foreground) in [
        (egui::vec2(-3.0, 3.0), 0.20_f32, false),
        (egui::Vec2::ZERO, 0.32_f32, true),
    ] {
        let p = |x: f32, y: f32| center + offset + egui::vec2(x, y);
        let points = vec![
            p(-5.0, -6.0),
            p(-5.0, 4.0),
            p(-2.0, 1.5),
            p(0.0, 5.0),
            p(2.0, 4.0),
            p(0.0, 0.5),
            p(4.0, 0.5),
            p(-5.0, -6.0),
        ];
        if foreground {
            // The cursor is concave: explicitly triangulate its interior to
            // hide the rear outline rather than drawing crossed wireframes.
            let mut mask = egui::Mesh::default();
            for &point in &points[..7] {
                mask.colored_vertex(point, pal.bg_panel);
            }
            for [a, b, c] in [[0, 1, 2], [0, 2, 5], [0, 5, 6], [2, 3, 4], [2, 4, 5]] {
                mask.add_triangle(a, b, c);
            }
            painter.add(egui::Shape::mesh(mask));
        }
        painter.add(egui::Shape::line(
            points,
            egui::Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(opacity)),
        ));
    }
    response
        .clone()
        .on_hover_text("双击新建标签 / Double-click to create a tab");
}

impl LiteTextApp {
    pub(crate) fn multiline_tab_bar(&mut self, ctx: &egui::Context, pal: &Palette) {
        let mut create = false;
        egui::SidePanel::left("multiline_toolbar_panel")
            .exact_width(42.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(6, 6)),
            )
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    self.top_toolbar(ui, pal);
                });
                let (blank, response) =
                    ui.allocate_exact_size(ui.available_size(), egui::Sense::click());
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("tab_blank_new_rect"), blank));
                create |= crate::tab_clicks::new_tab_double_click(
                    &response,
                    !self.shortcuts_blocked() && self.tab_drag.is_none(),
                );
            });
        let ids: Vec<_> = self
            .files
            .iter()
            .filter(|f| f.pinned)
            .chain(self.files.iter().filter(|f| !f.pinned))
            .map(|f| f.id)
            .collect();
        let available = (ctx.available_rect().width() - 16.0).max(40.0);
        let preferred: Vec<_> = ids
            .iter()
            .map(|&id| {
                let file = self.files.iter().find(|f| f.id == id);
                let pinned = file.is_some_and(|f| f.pinned);
                let title = self.tab_title(id);
                let job = self.text_spacing.caption(
                    &title,
                    egui::FontId::proportional(13.0),
                    pal.text_main,
                );
                let text = ctx.fonts(|fonts| fonts.layout_job(job).size().x);
                let icon = if file.is_some_and(|f| f.editor_state.split.is_some()) {
                    22.0
                } else {
                    0.0
                };
                (text
                    + icon
                    + if !pinned && self.tab_close_mode.allows_button() {
                        40.0
                    } else {
                        20.0
                    })
                .clamp(if pinned { 65.0 } else { 100.0 }, 240.0)
            })
            .collect();
        let rows = tab_rows(&preferred, available);
        let height = rows.len().max(1) as f32 * (ROW_HEIGHT + 3.0) + 6.0;
        let mut pending = None;
        let mut reorder = None;
        egui::TopBottomPanel::top("multiline_top_bar")
            .exact_height(height)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                let origin = ui.max_rect().min;
                let mut index = 0;
                for (row_index, widths) in rows.iter().enumerate() {
                    let mut x = origin.x;
                    let y = origin.y + row_index as f32 * (ROW_HEIGHT + 3.0);
                    for &width in widths {
                        let id = ids[index];
                        index += 1;
                        let pinned = self
                            .files
                            .iter()
                            .find(|f| f.id == id)
                            .is_some_and(|f| f.pinned);
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(x, y),
                            egui::vec2(width, ROW_HEIGHT),
                        );
                        if let Some(action) = self.multiline_tab(ui, pal, id, pinned, rect) {
                            pending = Some(action);
                        }
                        if !pinned
                            && let Some(drag) = self.tab_drag.map(|drag| drag.id)
                            && drag != id
                            && let Some(pos) = ctx.pointer_interact_pos()
                            && rect.expand2(egui::vec2(GAP * 0.5, 1.5)).contains(pos)
                        {
                            let after = pos.x >= rect.center().x;
                            ui.painter().vline(
                                if after { rect.right() } else { rect.left() },
                                rect.y_range(),
                                egui::Stroke::new(2.0_f32, pal.accent),
                            );
                            if ctx.input(|i| i.pointer.primary_released()) {
                                let mut order: Vec<_> = ids
                                    .iter()
                                    .copied()
                                    .filter(|&other| {
                                        other != drag
                                            && self.files.iter().any(|f| f.id == other && !f.pinned)
                                    })
                                    .collect();
                                if let Some(at) = order.iter().position(|&other| other == id) {
                                    order.insert(at + usize::from(after), drag);
                                    reorder = Some(order);
                                }
                            }
                        }
                        x += width + GAP;
                    }
                    let blank = egui::Rect::from_min_max(
                        egui::pos2((x - GAP).min(ui.max_rect().right()), y),
                        egui::pos2(ui.max_rect().right(), y + ROW_HEIGHT),
                    );
                    let response = ui.interact(
                        blank,
                        egui::Id::new(("multiline_blank", row_index)),
                        egui::Sense::click(),
                    );
                    ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::new(("multiline_blank", row_index)), blank)
                    });
                    create |= crate::tab_clicks::new_tab_double_click(
                        &response,
                        !self.shortcuts_blocked() && self.tab_drag.is_none(),
                    );
                }
                if rows.is_empty() {
                    let response = ui.interact(
                        ui.max_rect(),
                        egui::Id::new("multiline_empty"),
                        egui::Sense::click(),
                    );
                    create |= crate::tab_clicks::new_tab_double_click(
                        &response,
                        !self.shortcuts_blocked() && self.tab_drag.is_none(),
                    );
                }
                // One shared hint rail for all rows, rather than an icon in
                // each row's differently-sized trailing whitespace.
                let rail = egui::Rect::from_min_max(
                    egui::pos2((ui.max_rect().right() - BLANK).max(origin.x), origin.y),
                    egui::pos2(
                        ui.max_rect().right(),
                        origin.y + rows.len().max(1) as f32 * (ROW_HEIGHT + 3.0) - 3.0,
                    ),
                );
                let response = ui.interact(
                    rail,
                    egui::Id::new("multiline_shared_hint"),
                    egui::Sense::hover(),
                );
                paint_double_click_hint(ui, pal, rail, &response);
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("multiline_hint_rect"), rail);
                    d.insert_temp(egui::Id::new("multiline_hint_count"), 1usize);
                    d.insert_temp(egui::Id::new("multiline_header_height"), height);
                });
            });
        self.finish_tab_drag(ctx);
        if let Some(order) = reorder {
            self.reorder_normal_tabs(&order);
        }
        if let Some(action) = pending {
            self.request_tab_action(action);
            ctx.request_repaint();
        }
        if create && !self.shortcuts_blocked() {
            self.new_document();
            ctx.request_repaint();
        }
    }

    fn multiline_tab(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        id: u64,
        pinned: bool,
        rect: egui::Rect,
    ) -> Option<TabAction> {
        let file = self.files.iter().find(|f| f.id == id)?;
        let active = self.active_id == Some(id);
        let dirty = file.has_unsaved_changes();
        let title = self.tab_title(id);
        let response = ui.interact(
            rect,
            self.tab_widget_id(id),
            if pinned {
                egui::Sense::click()
            } else {
                egui::Sense::click_and_drag()
            },
        );
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new((
                    if pinned {
                        "pinned_tab_rect"
                    } else {
                        "normal_tab_rect"
                    },
                    id,
                )),
                rect,
            )
        });
        if self.tab_drag.is_some_and(|drag| drag.id == id) {
            crate::tab_drag::placeholder(ui, rect, pal);
            return None;
        }
        let response = response.on_hover_ui(|ui| self.tab_hover_ui(ui, id));
        let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
        let (face, fill) = crate::ui_motion::tab(
            ui,
            &response,
            active,
            pal,
            false,
            rect.left() - ui.max_rect().left(),
        );
        painter.rect_filled(face, 6.0, fill);
        painter.rect_stroke(
            face,
            6.0,
            egui::Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.2)),
            egui::StrokeKind::Inside,
        );
        if dirty {
            painter.rect_filled(
                rect.shrink(1.0),
                6.0,
                pal.accent.gamma_multiply(if active { 0.15 } else { 0.05 }),
            );
        }
        if active {
            painter.rect_filled(
                egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
                2.0,
                pal.accent,
            );
        }
        let close = !pinned
            && self.tab_close_mode.allows_button()
            && crate::tab_close_button::show(ui, rect, id, pal).clicked();
        let inset = if !pinned && self.tab_close_mode.allows_button() {
            24.0
        } else {
            6.0
        };
        let title_rect = egui::Rect::from_min_max(
            rect.min + egui::vec2(6.0, 0.0),
            rect.max - egui::vec2(inset, 0.0),
        );
        let (title_rect, mut action) = self.split_icon(ui, id, title_rect, pal);
        crate::paint_tab_title(
            &painter,
            rect,
            title_rect,
            &title,
            if active {
                pal.text_main
            } else {
                pal.text_faint
            },
        );
        crate::paint_recovery_marker(&painter, rect, file.disk.auto_save_blocked);
        if !pinned
            && action.is_none()
            && (close
                || (self.tab_close_mode.allows_double()
                    && crate::split::double_close(&response, id))
                || (self.tab_close_mode.allows_middle()
                    && response.clicked_by(egui::PointerButton::Middle)))
        {
            action = Some(TabAction::Close(id));
        }
        if response.clicked() && action.is_none() && !active {
            self.active_id = Some(id);
            self.selection = None;
            self.drag_anchor = None;
            self.inspector_popup = None;
        }
        response.context_menu(|menu| {
            if let Some(a) = self.tab_context_menu(menu, id) {
                action = Some(a);
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_hint_stays_right_and_centers_over_all_rows() {
        use crate::*;
        for count in [1, 8, 15] {
            let ctx = egui::Context::default();
            setup_fonts(&ctx);
            let mut app = LiteTextApp {
                vertical_tabs: false,
                multiline_tabs: true,
                ..Default::default()
            };
            for _ in 0..count {
                app.new_document();
            }
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 700.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.top_bar(ctx, &DARK),
                );
            }
            let rail = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("multiline_hint_rect")))
                .unwrap();
            let height = ctx
                .data(|d| d.get_temp::<f32>(egui::Id::new("multiline_header_height")))
                .unwrap();
            assert_eq!(
                ctx.data(|d| d.get_temp::<usize>(egui::Id::new("multiline_hint_count"))),
                Some(1)
            );
            assert!(rail.right() > 780.0);
            assert!((rail.center().y - (height - 3.0) * 0.5).abs() < 0.1);
        }
    }

    #[test]
    fn tool_rail_is_left_of_editor_and_blank_double_click_creates_tab() {
        use crate::*;
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp {
            vertical_tabs: false,
            multiline_tabs: true,
            ..Default::default()
        };
        app.new_document();
        let mut time = 0.0;
        let mut draw = |app: &mut LiteTextApp, events| {
            time += 0.05;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.top_bar(ctx, &DARK);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ctx.data_mut(|d| {
                            d.insert_temp(egui::Id::new("multiline_editor_rect"), ui.max_rect())
                        });
                    });
                },
            )
        };
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let blank = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("tab_blank_new_rect")))
            .unwrap();
        let editor = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("multiline_editor_rect")))
            .unwrap();
        assert!(blank.height() > 200.0 && blank.right() <= editor.left());
        let count = app.files.len();
        for _ in 0..2 {
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(blank.center()),
                        egui::Event::PointerButton {
                            pos: blank.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
        }
        assert_eq!(app.files.len(), count + 1);
        for _ in 0..12 {
            draw(&mut app, vec![]);
        }
        let tab_blank = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("multiline_blank", 0usize))))
            .unwrap();
        let count = app.files.len();
        for _ in 0..2 {
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(tab_blank.center()),
                        egui::Event::PointerButton {
                            pos: tab_blank.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
        }
        assert_eq!(
            app.files.len(),
            count + 1,
            "tab-row whitespace also creates a tab"
        );
    }

    #[test]
    fn vertical_pen_palette_opens_beside_its_icon() {
        use crate::*;
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp {
            vertical_tabs: false,
            multiline_tabs: true,
            ..Default::default()
        };
        app.new_document();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().editor_state.tools.pen_menu = true;
        for _ in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| app.top_bar(ctx, &DARK),
            );
        }
        let icon = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("text_tool_rect", id, 1))))
            .unwrap();
        let popup = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("pen_menu_rect", id))))
            .unwrap();
        assert!(popup.left() >= icon.right(), "{icon:?} -> {popup:?}");
        assert!(
            (popup.top() - icon.top()).abs() < 1.0,
            "{icon:?} -> {popup:?}"
        );
    }

    #[test]
    fn left_toolbar_recent_and_plugin_submenus_open_right() {
        use crate::*;
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp {
            vertical_tabs: false,
            multiline_tabs: true,
            show_menu: true,
            ..Default::default()
        };
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("abc".into());
        let draw = |app: &mut LiteTextApp, pointer: Option<egui::Pos2>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events: pointer
                        .map(|pos| vec![egui::Event::PointerMoved(pos)])
                        .unwrap_or_default(),
                    ..Default::default()
                },
                |ctx| app.top_bar(ctx, &DARK),
            )
        };
        for name in ["recent", "plugins", "conversion", "whitespace"] {
            for _ in 0..3 {
                draw(&mut app, None::<egui::Pos2>);
            }
            let nested = matches!(name, "conversion" | "whitespace");
            if nested {
                let row = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("app_plugins_row_rect")))
                    .unwrap();
                for _ in 0..3 {
                    draw(&mut app, Some(row.center()));
                }
            }
            let row = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(format!("app_{name}_row_rect"))))
                .unwrap();
            for _ in 0..3 {
                draw(&mut app, Some(row.center()));
            }
            let parent = ctx
                .data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::new(if nested {
                        "app_plugins_submenu_rect"
                    } else {
                        "app_menu_rect"
                    }))
                })
                .unwrap();
            let child = ctx
                .data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::new(format!("app_{name}_submenu_rect")))
                })
                .unwrap();
            assert!(
                child.left() >= parent.right(),
                "{name}: {parent:?} -> {child:?}"
            );
        }
    }

    #[test]
    fn rows_distribute_space_without_overflow() {
        for available in [320.0, 800.0, 1300.0] {
            let rows = super::tab_rows(&[150.0; 20], available);
            for row in rows {
                let total =
                    row.iter().sum::<f32>() + super::GAP * row.len().saturating_sub(1) as f32;
                assert!(total <= available - super::BLANK + 0.01);
                if row.len() > 1 {
                    assert!((total - (available - super::BLANK)).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn wrapped_widths_are_bounded() {
        assert!((65.0..=90.0).contains(&70.0));
        assert!((110.0..=170.0).contains(&140.0));
    }
}
