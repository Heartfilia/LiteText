use super::*;
use crate::tool_ui;

pub(super) fn short(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut s: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s.replace('\r', "␍").replace('\n', "↵").replace('\t', "⇥")
}

fn column_menu(
    ui: &mut egui::Ui,
    id: &str,
    column: &mut Option<usize>,
    headers: &[String],
    all: &str,
    width: f32,
) {
    let name = |i: usize| format!("{} · {}", i + 1, short(&headers[i], 20));
    let label = column
        .filter(|&i| i < headers.len())
        .map_or_else(|| all.to_owned(), name);
    ui.allocate_ui(egui::vec2(width, 28.), |ui| {
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .truncate()
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(column, None, all);
                for i in 0..headers.len() {
                    ui.selectable_value(column, Some(i), name(i));
                }
            });
    });
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        zh: bool,
        file: &LoadedFile,
        line: &mut Option<usize>,
        output: &mut Option<Output>,
    ) {
        let run = self.controls(ui, pal, zh, file, output);
        if run {
            self.start(file, ui.ctx());
            return;
        }
        let tool = self.opt.tool;
        let live = tool == Tail;
        let ready = self.valid(file) && self.applied.as_ref() == Some(&self.opt);
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        if self.applied.is_some() {
            ui.horizontal_wrapped(|ui| self.summary(ui, pal, zh));
        }
        if !self.table.rows.is_empty() {
            self.cell_detail(ui, pal, zh, ready);
        }
        ui.separator();
        if !self.table.rows.is_empty() {
            if self.grid(ui, pal, !live && ready, line, false) {
                self.start(file, ui.ctx());
            }
        } else if (live || self.job.is_none()) && self.error.is_empty() {
            let prompt = match tool {
                Json | JsonLines if self.applied.is_none() => t(
                    "输入 JSONPath，点击「查询」查看结果",
                    "Enter a JSONPath and select Query",
                ),
                Bookmarks => t("当前文档还没有书签", "No bookmarks in this document"),
                Tail if self.job.is_some() => {
                    t("正在等待匹配的日志行", "Waiting for matching log lines")
                }
                _ => t("没有匹配的记录", "No matching records"),
            };
            tool_ui::empty(ui, pal, tool.icon(), prompt);
        }
    }

    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        zh: bool,
        file: &LoadedFile,
        output: &mut Option<Output>,
    ) -> bool {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let tool = self.opt.tool;
        let live = tool == Tail;
        let busy = !live && self.job.is_some();
        let stale = self.applied.is_some() && !self.valid(file);
        let column_width = (ui.available_width() * 0.38).clamp(92., 156.);
        let mut run = false;
        match tool {
            Logs | Tail => {
                ui.columns(2, |cols| {
                    cols[0].add(
                        tool_ui::field(&mut self.opt.include)
                            .hint_text(t("包含关键词", "Include keywords")),
                    );
                    cols[1].add(
                        tool_ui::field(&mut self.opt.exclude)
                            .hint_text(t("排除关键词", "Exclude keywords")),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    for (i, label) in scan::LEVELS.iter().enumerate() {
                        ui.toggle_value(
                            &mut self.opt.levels[i],
                            format!("{} {}", label, self.table.levels[i]),
                        );
                    }
                    if ui.small_button(t("全部", "All")).clicked() {
                        self.opt.levels = [true; 5];
                    }
                    tool_ui::check(ui, pal, &mut self.opt.regex, t("正则", "Regex"));
                    tool_ui::check(
                        ui,
                        pal,
                        &mut self.opt.ignore_case,
                        t("忽略大小写", "Ignore case"),
                    );
                });
                self.highlights.controls(ui, pal, zh);
            }
            Json | JsonLines => {
                tool_ui::hint(
                    ui,
                    pal,
                    t(
                        "每行一条 JSONPath，例如 $.id 和 $.name。单条路径的多次命中逐行输出。",
                        "One JSONPath per line, e.g. $.id and $.name. A single path yields one row per match.",
                    ),
                );
                egui::ScrollArea::vertical()
                    .id_salt("path_input")
                    .max_height(115.)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.opt.paths)
                                .margin(egui::Margin::symmetric(12, 9))
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .code_editor(),
                        );
                    });
                if tool == Json {
                    tool_ui::check(
                        ui,
                        pal,
                        &mut self.opt.array_rows,
                        t(
                            "对根数组的每个元素分别查询",
                            "Query each root array element",
                        ),
                    );
                }
            }
            Csv => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("分隔符", "Delimiter"));
                    for (sep, label) in [
                        (None, t("自动", "Auto")),
                        (Some(b','), "CSV"),
                        (Some(b'\t'), "TSV"),
                        (Some(b';'), ";"),
                        (Some(b'|'), "|"),
                    ] {
                        if ui
                            .selectable_value(&mut self.opt.delimiter, sep, label)
                            .changed()
                        {
                            self.opt.column = None;
                            self.opt.sort = None;
                            self.column = None;
                        }
                    }
                    tool_ui::check(ui, pal, &mut self.opt.header, t("首行作表头", "Header row"));
                });
                ui.horizontal(|ui| {
                    column_menu(
                        ui,
                        "filter_col",
                        &mut self.opt.column,
                        &self.table.headers,
                        t("所有列", "All columns"),
                        column_width,
                    );
                    let field =
                        tool_ui::field(&mut self.opt.include).hint_text(t("列包含…", "Contains…"));
                    let filter = ui.add(field);
                    run = filter.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
            }
            _ => {}
        }
        let pending = self.applied.as_ref() != Some(&self.opt);
        let mut copy = false;
        let mut tab = false;
        let mut export = false;
        ui.horizontal_wrapped(|ui| {
            let action = if matches!(tool, Json | JsonLines) {
                t("查询", "Query")
            } else if live {
                t("应用并重新追踪", "Apply and restart")
            } else {
                t("应用 / 刷新", "Apply / refresh")
            };
            if tool_ui::primary(ui, pal, tool.available(Some(file)), action).clicked() {
                run = true;
            }
            if busy {
                ui.spinner();
            }
            if self.job.is_some()
                && ui
                    .button(if live {
                        t("停止追踪", "Stop")
                    } else {
                        t("取消", "Cancel")
                    })
                    .clicked()
            {
                self.job = None;
            }
            if live {
                tool_ui::check(ui, pal, &mut self.follow, t("跟随末尾", "Follow end"));
                if !self.follow
                    && ui
                        .button(format!("{} +{}", t("回到底部", "Latest"), self.live.unseen))
                        .clicked()
                {
                    self.follow = true;
                }
            }
            if !self.table.headers.is_empty() {
                column_menu(
                    ui,
                    "output_col",
                    &mut self.column,
                    &self.table.headers,
                    t("全部列", "All columns"),
                    column_width,
                );
            }
            let ready = !stale && !pending && self.table.rows.len() > self.table.errors;
            copy = ui
                .add_enabled(ready, egui::Button::new(t("复制结果", "Copy results")))
                .clicked();
            tab = ui
                .add_enabled(
                    ready,
                    egui::Button::new(if tool == Bookmarks {
                        t("提取书签行", "Extract bookmarked lines")
                    } else {
                        t("提取到新标签", "Extract to tab")
                    }),
                )
                .clicked();
            export = ui
                .add_enabled(ready, egui::Button::new(t("导出…", "Export…")))
                .clicked();
        });
        if export {
            *output = Some(Output::Export);
        } else if tab || copy {
            match self.table.extract(self.column) {
                Ok(s) if copy => ui.ctx().copy_text(s),
                Ok(s) => *output = Some(Output::Tab(s)),
                Err(e) => self.error = e,
            }
        }
        if !self.export_status.is_empty() {
            ui.add(egui::Label::new(&self.export_status).truncate())
                .on_hover_text(&self.export_status);
        }
        if stale {
            ui.colored_label(
                tool_ui::ink(pal.bg_panel, pal.recovery_pending),
                t(
                    "来源已变更，请刷新后再定位或提取。",
                    "Source changed. Refresh before jumping or extracting.",
                ),
            );
        } else if pending && self.applied.is_some() {
            tool_ui::hint(
                ui,
                pal,
                t(
                    "条件尚未应用，当前显示上次结果。",
                    "Filters changed. Showing previous results.",
                ),
            );
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if live && self.live.rotated {
            ui.weak(t(
                "文件已替换或截断，已重新追踪。",
                "File replaced or truncated; tracking restarted.",
            ));
        }
        if live && self.live.skipped {
            ui.weak(t(
                "仅保留最近匹配（起始读取末尾 2 MiB，最多 2 万行 / 8 MiB）。",
                "Recent matches only: starts at last 2 MiB, keeps 20,000 rows / 8 MiB.",
            ));
        }
        run
    }

    fn summary(&mut self, ui: &mut egui::Ui, pal: &Palette, zh: bool) {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let hits = self.table.rows.len() - self.table.errors;
        tool_ui::emphasis(ui, format!("{} {hits}", t("结果", "Results")));
        tool_ui::hint(
            ui,
            pal,
            format!("/  {} {}", self.table.total, t("条记录", "records")),
        );
        if self.table.errors > 0 {
            ui.colored_label(
                pal.danger,
                format!(
                    "{} {}",
                    t("错误（提取时跳过）", "Errors (skipped on extraction)"),
                    self.table.errors
                ),
            );
            if tool_ui::check(ui, pal, &mut self.errors_only, t("只看错误", "Errors only"))
                .changed()
            {
                self.scroll = Some(0.);
            }
        }
        if let Some(sep) = self.table.delimiter {
            tool_ui::hint(
                ui,
                pal,
                format!(
                    "{} {} · {}",
                    t("分隔符", "Delimiter"),
                    if sep == b'\t' {
                        "TAB".to_string()
                    } else {
                        (sep as char).to_string()
                    },
                    t("点表头排序", "Click header to sort")
                ),
            );
        }
        if self.opt.tool != Tail {
            tool_ui::hint(ui, pal, t("双击定位原文", "Double-click to reveal"));
        }
    }

    pub(super) fn cell_detail(&self, ui: &mut egui::Ui, pal: &Palette, zh: bool, ready: bool) {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        // Keep the detail strip at a fixed height: selecting a row must not
        // move it away from the second click of a double-click.
        if let Some(row) = self.selected.and_then(|s| self.table.rows.get(s)) {
            let detail = if row.error {
                &row.cells[0]
            } else {
                row.cells.get(self.selected_cell).map_or("", String::as_str)
            };
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(t("复制单元格", "Copy cell")).small(),
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(detail.to_owned());
                }
                ui.add(egui::Label::new(short(detail, 256)).truncate())
                    .on_hover_text(short(detail, 2048));
            });
        } else if !self.table.rows.is_empty() {
            ui.horizontal(|ui| {
                tool_ui::hint(ui, pal, t("单击查看单元格内容", "Click to inspect a cell"));
            });
        }
    }

    pub(super) fn grid(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        can_jump: bool,
        line: &mut Option<usize>,
        workspace: bool,
    ) -> bool {
        let mut run = false;
        let live = self.opt.tool == Tail;
        let tabular = !self.table.headers.is_empty();
        let font_size = egui::TextStyle::Monospace.resolve(ui.style()).size;
        let spacing = crate::typography::Spacing::current(ui.ctx());
        let font = egui::FontId::monospace(font_size);
        let metrics = spacing.metrics(ui, &font);
        let number = if workspace {
            (font_size * 4.8).max(58.)
        } else {
            74.
        };
        let padding = if workspace { 10. } else { 4. };
        let count = self.table.headers.len().max(1);
        let row_height = (ui.text_style_height(&egui::TextStyle::Monospace).max(17.)
            + if workspace { 15. } else { 11. })
        .ceil();
        let width = if workspace {
            ((ui.available_width() - number - 2.) / count as f32).max(9. * font_size)
        } else if tabular {
            172.
        } else {
            (ui.available_width() - 95.).max(180.)
        };
        let bottom = ui.available_height().max(80.);
        let selected = &mut self.selected;
        let grid = &mut self.grid_ui;
        grid.rect = None;
        let height = (bottom - if tabular { row_height } else { 0. } - 12.).max(50.);
        let mut horizontal = egui::ScrollArea::horizontal();
        if workspace
            && std::mem::take(&mut grid.reveal)
            && let Some(n) = *selected
        {
            let x = number + width * self.selected_cell as f32;
            let y = row_height * n as f32;
            let left = grid
                .offset
                .x
                .clamp((x + width - ui.available_width() + 2.).min(x), x);
            horizontal = horizontal.horizontal_scroll_offset(left.max(0.));
            self.scroll = Some(grid.offset.y.clamp((y + row_height - height).min(y), y));
        }
        // Keep CSV/TSV cell gestures separate from wheel and scrollbar scrolling.
        let drag_to_scroll = self.opt.tool != Csv;
        let outer = horizontal
            .id_salt("data_horizontal")
            .drag_to_scroll(drag_to_scroll)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.set_min_width(number + width * count as f32);
                let visible = ui.clip_rect();
                let first = (((visible.left() - ui.cursor().left() - number) / width).max(0.)
                    as usize)
                    .min(count);
                let last = (first + (visible.width() / width).ceil() as usize + 2).min(count);
                if tabular {
                    let (header, _) = ui.allocate_exact_size(
                        egui::vec2(number + width * count as f32, row_height),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        header,
                        5,
                        crate::opaque_tint(pal.bg_panel, pal.text_main, 0.065),
                    );
                    ui.painter_at(header).text(
                        header.left_center() + egui::vec2(padding, 0.),
                        egui::Align2::LEFT_CENTER,
                        "#",
                        egui::FontId::monospace(13.),
                        tool_ui::muted(pal),
                    );
                    for i in first..last {
                        let rect = egui::Rect::from_min_size(
                            header.min + egui::vec2(number + width * i as f32, 0.),
                            egui::vec2(width - 2., row_height),
                        );
                        let suffix = match self.opt.sort {
                            Some((col, desc)) if col == i => {
                                if desc {
                                    " ↓"
                                } else {
                                    " ↑"
                                }
                            }
                            _ => "",
                        };
                        let interactive = self.opt.tool == Csv && (!workspace || can_jump);
                        let mut title_rect = rect;
                        if workspace {
                            title_rect.max.x -= 28.;
                        }
                        let r = ui.interact(
                            title_rect,
                            ui.id().with(("column", i)),
                            if interactive {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            },
                        );
                        let chosen = workspace && self.columns.selected.contains(&i);
                        if chosen || interactive && r.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                5,
                                crate::opaque_tint(
                                    pal.bg_panel,
                                    pal.accent,
                                    if chosen { 0.28 } else { 0.14 },
                                ),
                            );
                        }
                        let mut title = short(&self.table.headers[i], 100);
                        if workspace && title.is_empty() {
                            title = format!("#{}", i + 1);
                        }
                        let font = if workspace {
                            egui::FontId::proportional(14.)
                        } else {
                            egui::FontId::monospace(13.)
                        };
                        let ink = tool_ui::ink(pal.bg_panel, pal.text_main);
                        let layout = |s: &str| {
                            ui.painter()
                                .layout_job(spacing.caption(s, font.clone(), ink))
                        };
                        let label = crate::elide_tab_title(&title, title_rect.width() - 28., |s| {
                            layout(s).size().x
                        });
                        if interactive {
                            r.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    chosen,
                                    &title,
                                )
                            });
                        }
                        let r = if workspace {
                            let tip = if grid.zh {
                                "点击选列，Cmd/Ctrl 多选，Shift 连选"
                            } else {
                                "Click to select, Cmd/Ctrl to toggle, Shift for a range"
                            };
                            r.on_hover_text(format!("{title}\n{tip}"))
                        } else if label != title {
                            r.on_hover_text(title)
                        } else {
                            r
                        };
                        let galley = layout(&format!("{label}{suffix}"));
                        ui.painter_at(title_rect).galley(
                            rect.left_center() + egui::vec2(padding, -galley.size().y * 0.5),
                            galley,
                            ink,
                        );
                        if workspace && can_jump {
                            let trigger =
                                egui::Rect::from_min_max(title_rect.right_top(), rect.max);
                            run |= columns::header_menu(
                                ui,
                                pal,
                                trigger,
                                i,
                                &mut self.columns,
                                &mut self.opt,
                                grid.zh,
                            );
                        }
                        if interactive
                            && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                        {
                            if workspace {
                                self.columns.select(i, ui.input(|input| input.modifiers));
                                *selected = None;
                                ui.memory_mut(|m| m.request_focus(cells::focus_id(self.source)));
                                ui.ctx().request_repaint();
                                continue;
                            }
                            self.opt.sort = match self.opt.sort {
                                Some((col, true)) if col == i => None,
                                Some((col, false)) if col == i => Some((i, true)),
                                _ => Some((i, false)),
                            };
                            run = true;
                        }
                    }
                }
                let total = if self.errors_only {
                    self.table.errors
                } else {
                    self.table.rows.len()
                };
                let mut area = egui::ScrollArea::vertical()
                    .id_salt("data_rows")
                    .drag_to_scroll(drag_to_scroll)
                    .max_height(height)
                    .auto_shrink([false, false]);
                if live && self.follow {
                    if ui.rect_contains_pointer(ui.available_rect_before_wrap())
                        && ui.input(|i| i.raw_scroll_delta.y > 0.)
                    {
                        self.follow = false;
                    } else {
                        area = area
                            .vertical_scroll_offset((total as f32 * row_height - height).max(0.));
                        self.live.unseen = 0;
                    }
                } else if let Some(y) = self.scroll.take() {
                    area = area.vertical_scroll_offset(
                        (y - self.live.removed as f32 * row_height).max(0.),
                    );
                }
                self.live.removed = 0;
                let result = area.show_rows(ui, row_height, total, |ui, range| {
                    for n in range {
                        let index = if self.errors_only {
                            self.table.error_rows[n]
                        } else {
                            n
                        };
                        let row = &self.table.rows[index];
                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(number + width * count as f32, row_height),
                            egui::Sense::click(),
                        );
                        // Click counts are global; sorting then clicking another
                        // record quickly should select it, not leave the table.
                        if (response.clicked() || workspace && response.secondary_clicked())
                            && grid.edit.is_none()
                        {
                            let x = response
                                .interact_pointer_pos()
                                .map_or(0., |p| p.x - rect.left() - number);
                            let column = ((x / width) as usize).min(count - 1);
                            if can_jump && *selected == Some(index) && response.double_clicked() {
                                if !workspace || x < 0. || !grid.writable {
                                    *line = Some(row.line);
                                } else if self.selected_cell == column {
                                    grid.start_edit = true;
                                }
                            }
                            *selected = Some(index);
                            self.selected_cell = column;
                            if workspace {
                                self.columns.clear();
                                ui.memory_mut(|m| m.request_focus(cells::focus_id(self.source)));
                            }
                        }
                        if *selected == Some(index) || response.hovered() || n % 2 == 1 {
                            ui.painter().rect_filled(
                                rect,
                                0.,
                                if *selected == Some(index) {
                                    crate::opaque_tint(pal.bg_panel, pal.accent, 0.19)
                                } else if response.hovered() {
                                    pal.bg_elevated
                                } else {
                                    crate::opaque_tint(pal.bg_panel, pal.text_main, 0.03)
                                },
                            );
                        }
                        if workspace {
                            for &i in self.columns.selected.range(first..last) {
                                let column = egui::Rect::from_min_size(
                                    rect.min + egui::vec2(number + width * i as f32, 0.),
                                    egui::vec2(width, row_height),
                                );
                                ui.painter().rect_filled(
                                    column,
                                    0.,
                                    pal.accent.gamma_multiply(0.13),
                                );
                            }
                        }
                        if workspace && *selected == Some(index) {
                            let cell = egui::Rect::from_min_size(
                                rect.min
                                    + egui::vec2(number + width * self.selected_cell as f32, 0.),
                                egui::vec2(width, row_height),
                            );
                            grid.rect = Some(cell);
                            ui.painter().rect_stroke(
                                cell,
                                3,
                                egui::Stroke::new(1.5_f32, pal.accent),
                                egui::StrokeKind::Inside,
                            );
                            if can_jump {
                                response.context_menu(|menu| grid.menu(menu));
                            }
                        }
                        let color = if row.error || row.level == 0 {
                            tool_ui::ink(pal.bg_panel, pal.danger)
                        } else if row.level == 1 {
                            tool_ui::ink(pal.bg_panel, pal.recovery_pending)
                        } else {
                            tool_ui::ink(pal.bg_panel, pal.text_main)
                        };
                        let paint = |x: f32, w: f32, s: &str, c: egui::Color32| {
                            let r = egui::Rect::from_min_size(
                                rect.min + egui::vec2(x, 0.),
                                egui::vec2(w, row_height),
                            );
                            if ui.is_rect_visible(r) {
                                let painter = ui.painter_at(r);
                                let pos = r.left_center() + egui::vec2(padding, 0.);
                                if workspace {
                                    ui.painter().vline(
                                        r.right(),
                                        r.y_range(),
                                        egui::Stroke::new(
                                            1.0_f32,
                                            crate::opaque_tint(pal.bg_panel, pal.text_main, 0.085),
                                        ),
                                    );
                                }
                                let job = if workspace && x >= number {
                                    Some(metrics.single_line(s, font.clone(), c))
                                } else if x >= number {
                                    self.highlights.layout(s, c, pal)
                                } else {
                                    None
                                };
                                if let Some(job) = job {
                                    let galley = painter.layout_job(job);
                                    painter.galley(
                                        pos - egui::vec2(0., galley.size().y / 2.),
                                        galley,
                                        c,
                                    );
                                } else {
                                    painter.text(
                                        pos,
                                        egui::Align2::LEFT_CENTER,
                                        s,
                                        egui::FontId::monospace(font_size),
                                        c,
                                    );
                                }
                            }
                        };
                        paint(0., number, &row.line.to_string(), tool_ui::muted(pal));
                        for i in first..last {
                            if let Some(cell) = row.cells.get(i) {
                                let value = short(
                                    if tabular {
                                        cell
                                    } else {
                                        cell.trim_end_matches(['\n', '\r'])
                                    },
                                    if tabular { 40 } else { 300 },
                                );
                                paint(number + width * i as f32, width, &value, color);
                            }
                        }
                    }
                });
                grid.offset.y = result.state.offset.y;
                if live {
                    let max = (result.content_size.y - result.inner_rect.height()).max(0.);
                    if self.follow
                        && result.state.offset.y + 2. < max
                        && ui.input(|i| i.pointer.primary_down())
                    {
                        self.follow = false;
                    }
                    self.scroll = Some(result.state.offset.y);
                }
            });
        grid.offset.x = outer.state.offset.x;
        run
    }
}
