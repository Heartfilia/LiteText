//! Column selection is transient. Only applied filters and sort order belong
//! to the document's view; typing in a menu never changes a result or export.
use super::*;
use crate::{opaque_tint, tool_ui};
use egui::{Id, Rect, Response, Sense, Stroke, Ui, vec2};

#[derive(Default)]
pub(super) struct Columns {
    pub selected: BTreeSet<usize>,
    anchor: Option<usize>,
    popup: Option<Id>,
    menu_visible: bool,
    draft: String,
    copied_until: f64,
}

impl Columns {
    pub(super) fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
        self.copied_until = 0.;
    }

    pub(super) fn select(&mut self, col: usize, keys: egui::Modifiers) {
        self.copied_until = 0.;
        let toggle = keys.command || keys.ctrl;
        if keys.shift
            && let Some(start) = self.anchor
        {
            if !toggle {
                self.selected.clear();
            }
            self.selected.extend(start.min(col)..=start.max(col));
        } else {
            let remove = self.selected.contains(&col) && (toggle || self.selected.len() == 1);
            if !toggle {
                self.selected.clear();
            }
            if remove {
                self.selected.remove(&col);
            } else {
                self.selected.insert(col);
            }
            self.anchor = if remove {
                self.selected.last().copied()
            } else {
                Some(col)
            };
        }
    }

    pub(super) fn dismiss(&self, ctx: &egui::Context) {
        if let Some(id) = self.popup {
            ctx.memory_mut(|m| {
                if m.is_popup_open(id) {
                    m.close_popup();
                }
                m.surrender_focus(id.with("query"));
            });
        }
    }

    pub(super) fn finish_frame(&mut self, ctx: &egui::Context) {
        // A horizontal scroll can take the popup's anchor out of the virtual
        // grid. Release its focus even if the widget itself wasn't drawn.
        if self.popup.is_some() && !self.menu_visible {
            self.dismiss(ctx);
            self.popup = None;
            self.draft.clear();
        }
        self.menu_visible = false;
    }

    fn menu(
        &mut self,
        ui: &Ui,
        pal: &Palette,
        button: &Response,
        initial: &str,
        body: impl FnOnce(&mut Ui, &mut String, Id, bool) -> bool,
    ) {
        let id = button.id.with("popup");
        let opening = button.clicked();
        if opening {
            ui.memory_mut(|m| m.toggle_popup(id));
            self.popup = Some(id);
            self.draft = initial.to_owned();
        }
        let close = egui::popup::popup_below_widget(
            ui,
            id,
            button,
            egui::popup::PopupCloseBehavior::CloseOnClickOutside,
            |menu| {
                tool_ui::style(menu, pal);
                menu.set_width(240.);
                menu.spacing_mut().item_spacing = vec2(6., 6.);
                body(menu, &mut self.draft, id.with("query"), opening)
            },
        );
        if close.is_some() {
            self.menu_visible = true;
        }
        if close == Some(true) {
            self.dismiss(ui.ctx());
        }
        if self.popup == Some(id) && !ui.memory(|m| m.is_popup_open(id)) {
            self.dismiss(ui.ctx());
            self.popup = None;
            self.draft.clear();
        }
    }
}

/// An independent hit target at the right edge leaves the title available
/// for selecting columns, even on a sorted or filtered header.
pub(super) fn header_menu(
    ui: &Ui,
    pal: &Palette,
    rect: Rect,
    i: usize,
    columns: &mut Columns,
    opt: &mut Options,
    zh: bool,
) -> bool {
    let t = |cn, en| if zh { cn } else { en };
    let active = opt.filters.contains_key(&i);
    let button = ui
        .interact(rect, ui.id().with(("column_filter", i)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hint = t("筛选与排序", "Filter and sort");
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint));
    let open = ui.memory(|m| m.is_popup_open(button.id.with("popup")));
    let color = if active || open || button.hovered() {
        tool_ui::ink(pal.bg_panel, pal.accent)
    } else {
        tool_ui::muted(pal)
    };
    let c = rect.center();
    let p = ui.painter_at(rect);
    if open || button.hovered() || active {
        p.rect_filled(
            Rect::from_center_size(c, vec2(23., 23.)),
            5,
            opaque_tint(pal.bg_panel, pal.accent, 0.15),
        );
    }
    let stroke = Stroke::new(1.5_f32, color);
    if active {
        p.add(egui::Shape::closed_line(
            vec![
                c + vec2(-6., -5.),
                c + vec2(6., -5.),
                c + vec2(1., 1.),
                c + vec2(1., 5.),
                c + vec2(-1., 6.),
                c + vec2(-1., 1.),
            ],
            stroke,
        ));
    } else {
        p.add(egui::Shape::line(
            vec![c + vec2(-4., -2.), c + vec2(0., 2.), c + vec2(4., -2.)],
            stroke,
        ));
    }
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new(("column_trigger", i)), rect));
    let button = if open {
        button
    } else {
        button.on_hover_text(opt.filters.get(&i).map_or_else(
            || hint.to_owned(),
            |s| format!("{hint}: {}", view::short(s, 80)),
        ))
    };
    let initial = opt.filters.get(&i).map_or("", String::as_str);
    let mut filter = None;
    let mut sort = None;
    columns.menu(ui, pal, &button, initial, |menu, draft, id, opening| {
        tool_ui::hint(menu, pal, t("筛选此列", "Filter this column"));
        let input = menu.add(
            tool_ui::field(draft)
                .id(id)
                .hint_text(t("包含关键词…", "Contains…")),
        );
        if opening {
            input.request_focus();
        }
        let enter = input.lost_focus()
            && menu.input(|i| {
                i.key_pressed(egui::Key::Enter)
                    && !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))
            });
        menu.horizontal(|ui| {
            if tool_ui::primary(ui, pal, true, t("应用", "Apply")).clicked() || enter {
                filter = Some(draft.clone());
            }
            if ui
                .add_enabled(
                    active || !draft.is_empty(),
                    egui::Button::new(t("清除筛选", "Clear filter")),
                )
                .clicked()
            {
                filter = Some(String::new());
            }
        });
        menu.separator();
        for (value, name) in [
            (Some((i, false)), t("升序", "Ascending")),
            (Some((i, true)), t("降序", "Descending")),
            (None, t("原始顺序", "Original order")),
        ] {
            if menu.selectable_label(value == opt.sort, name).clicked() {
                sort = Some(value);
            }
        }
        filter.is_some() || sort.is_some()
    });
    if let Some(value) = filter {
        if value.is_empty() {
            opt.filters.remove(&i);
        } else {
            opt.filters.insert(i, value);
        }
        return true;
    }
    if let Some(value) = sort
        && opt.sort != value
    {
        opt.sort = value;
        return true;
    }
    false
}

impl State {
    pub(super) fn copy_selection(&mut self, ctx: &egui::Context) {
        if self.table.rows.is_empty()
            || self.job.is_some()
            || self.applied.as_ref() != Some(&self.opt)
        {
            return;
        }
        let text = match self.value() {
            Some(cell) => Ok(cell.to_owned()),
            None => self.extract_results(),
        };
        match text {
            Ok(text) => {
                ctx.copy_text(text);
                self.columns.copied_until = ctx.input(|i| i.time) + 1.2;
                ctx.request_repaint();
                ctx.request_repaint_after(Duration::from_millis(1250));
            }
            Err(e) => self.error = e,
        }
    }

    fn table_status(&self, ui: &mut Ui, pal: &Palette, zh: bool, compact: bool, filters: usize) {
        let t = |cn, en| if zh { cn } else { en };
        let rows = self.table.rows.len();
        let cols = self.table.headers.len();
        let selected = self.columns.selected.len();
        let count = if filters > 0 {
            format!("{rows}/{}", self.table.total)
        } else {
            rows.to_string()
        };
        let stats = if zh {
            format!("{count} 行  ·  {cols} 列")
        } else {
            format!("{count} rows  ·  {cols} columns")
        };
        let status = if self.editing() {
            t(
                "Enter 确认  ·  Tab 下一格  ·  Esc 取消",
                "Enter to confirm  ·  Tab for next cell  ·  Esc to cancel",
            )
            .into()
        } else if self.columns.copied_until > ui.input(|i| i.time) {
            t("已复制", "Copied").into()
        } else if selected > 0 {
            if zh {
                format!("已选 {selected} 列")
            } else {
                format!("{selected} selected")
            }
        } else if let Some(value) = self.value() {
            view::short(value, 256)
        } else if filters > 0 {
            if zh {
                format!("已应用 {filters} 个筛选")
            } else {
                format!("{filters} active filters")
            }
        } else if self.grid_ui.writable {
            t(
                "点列名选列  ·  点箭头筛选  ·  双击单元格编辑",
                "Click a title to select  ·  Arrow to filter  ·  Double-click to edit",
            )
            .into()
        } else {
            t(
                "只读  ·  点列名选列",
                "Read only  ·  Click a title to select",
            )
            .into()
        };
        if compact && selected > 0 {
            ui.add(egui::Label::new(status).truncate())
                .on_hover_text(stats);
            return;
        }
        ui.add(egui::Label::new(&stats).truncate())
            .on_hover_text(&stats);
        if ui.available_width() > 80. {
            ui.separator();
            let label = egui::RichText::new(&status)
                .size(13.)
                .color(tool_ui::muted(pal));
            let response = ui.add(egui::Label::new(label).truncate());
            if response.hovered() {
                response.on_hover_text(self.value().map_or(status, |s| view::short(s, 2048)));
            }
        }
    }

    pub(super) fn table_bar(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        zh: bool,
        format: &str,
        output: &mut Option<Output>,
    ) -> bool {
        let t = |cn, en| if zh { cn } else { en };
        let compact = ui.available_width() < 550.;
        let filters = self.opt.filters.len() + usize::from(!self.opt.include.is_empty());
        let ready = !self.table.rows.is_empty()
            && self.job.is_none()
            && !self.editing()
            && self.applied.as_ref() == Some(&self.opt);
        let mut run = false;
        ui.horizontal(|ui| {
            ui.set_height(30.);
            ui.spacing_mut().button_padding.x = if compact { 6. } else { 10. };
            if self.job.is_some() {
                ui.spinner();
                ui.label(t("正在解析…", "Parsing…"));
                if ui.button(t("取消", "Cancel")).clicked() {
                    self.job = None;
                    self.error =
                        t("已取消，可在「更多」中刷新。", "Canceled. Refresh in More.").into();
                }
                return;
            }
            if !compact {
                ui.colored_label(tool_ui::ink(pal.bg_panel, pal.accent), format);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let more = ui.add_enabled(!self.editing(), egui::Button::new(t("更多", "More")));
                run |= self.more_options(ui, pal, zh, &more, ready, output);
                let copy = if compact {
                    t("复制", "Copy")
                } else if !self.columns.selected.is_empty() {
                    t("复制所选列", "Copy columns")
                } else if self.selected.is_some() {
                    t("复制单元格", "Copy cell")
                } else {
                    t("复制全部", "Copy all")
                };
                if tool_ui::primary(ui, pal, ready, copy).clicked() {
                    self.copy_selection(ui.ctx());
                    ui.memory_mut(|m| m.request_focus(cells::focus_id(self.source)));
                }
                let clear = if compact {
                    t("清除", "Clear")
                } else {
                    t("清除筛选", "Clear filters")
                };
                if filters > 0
                    && ui
                        .add_enabled(!self.editing(), egui::Button::new(clear))
                        .on_hover_text(t("清除所有筛选条件", "Clear all filters"))
                        .clicked()
                {
                    self.opt.filters.clear();
                    self.opt.include.clear();
                    run = true;
                }
                ui.allocate_ui_with_layout(
                    ui.available_size(),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| self.table_status(ui, pal, zh, compact, filters),
                );
            });
        });
        if !self.export_status.is_empty() {
            ui.add(egui::Label::new(&self.export_status).truncate())
                .on_hover_text(&self.export_status);
        }
        run
    }

    fn more_options(
        &mut self,
        ui: &Ui,
        pal: &Palette,
        zh: bool,
        button: &Response,
        ready: bool,
        output: &mut Option<Output>,
    ) -> bool {
        let t = |cn, en| if zh { cn } else { en };
        let mut run = false;
        let mut extract = false;
        let mut query = None;
        let all = self.columns.selected.is_empty();
        let opt = &mut self.opt;
        self.columns
            .menu(ui, pal, button, &opt.include, |menu, draft, id, _| {
                tool_ui::hint(menu, pal, t("筛选所有列", "Search all columns"));
                let input = menu.add(
                    tool_ui::field(draft)
                        .id(id)
                        .hint_text(t("包含关键词…", "Contains…")),
                );
                if menu.button(t("应用筛选", "Apply filter")).clicked()
                    || input.lost_focus()
                        && menu.input(|i| {
                            i.key_pressed(egui::Key::Enter)
                                && !i.events.iter().any(|e| matches!(e, egui::Event::Ime(_)))
                        })
                {
                    query = Some(draft.clone());
                }
                menu.separator();
                tool_ui::hint(menu, pal, t("分隔符", "Delimiter"));
                menu.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 6.;
                    for (sep, label) in [
                        (None, t("自动", "Auto")),
                        (Some(b','), "CSV"),
                        (Some(b'\t'), "TSV"),
                        (Some(b';'), ";"),
                        (Some(b'|'), "|"),
                    ] {
                        if ui
                            .selectable_value(&mut opt.delimiter, sep, label)
                            .changed()
                        {
                            opt.filters.clear();
                            opt.sort = None;
                            run = true;
                        }
                    }
                });
                run |= tool_ui::check(menu, pal, &mut opt.header, t("首行作表头", "Header row"))
                    .changed();
                run |= menu.button(t("刷新", "Refresh")).clicked();
                menu.separator();
                tool_ui::hint(
                    menu,
                    pal,
                    if all {
                        t("输出全部列", "All columns")
                    } else {
                        t("输出所选列", "Selected columns")
                    },
                );
                extract = menu
                    .add_enabled(
                        ready,
                        egui::Button::new(t("提取到新标签", "Extract to tab")),
                    )
                    .clicked();
                if menu
                    .add_enabled(ready, egui::Button::new(t("导出…", "Export…")))
                    .clicked()
                {
                    *output = Some(Output::Export);
                }
                run || extract || output.is_some() || query.is_some()
            });
        if let Some(query) = query {
            opt.include = query;
            run = true;
        }
        if extract {
            match self.extract_results() {
                Ok(s) => *output = Some(Output::Tab(s)),
                Err(e) => self.error = e,
            }
        }
        run
    }
}
