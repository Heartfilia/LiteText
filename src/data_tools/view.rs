use super::*;

fn short(text: &str, limit: usize) -> String {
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
) {
    let name = |i: usize| format!("{} · {}", i + 1, short(&headers[i], 20));
    let label = column
        .filter(|&i| i < headers.len())
        .map_or_else(|| all.to_owned(), name);
    egui::ComboBox::from_id_salt(id)
        .selected_text(label)
        .show_ui(ui, |ui| {
            ui.selectable_value(column, None, all);
            for i in 0..headers.len() {
                ui.selectable_value(column, Some(i), name(i));
            }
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
        output: &mut Option<String>,
    ) {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let tool = self.opt.tool;
        let live = tool == Tail;
        let busy = !live && self.job.is_some();
        let stale = self.applied.is_some() && !self.valid(file);
        let mut run = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(&file.name)
                .on_hover_text(file.path.display().to_string());
            ui.weak(if live {
                t(
                    "磁盘 · 只读 · 序号从追踪起点计算",
                    "Disk · read only · relative line numbers",
                )
            } else {
                t("工作副本 · 只读快照", "Working copy · read-only snapshot")
            });
            if busy {
                ui.spinner();
            }
        });
        match tool {
            Logs | Tail => {
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.opt.include)
                            .desired_width(165.)
                            .hint_text(t("包含关键词", "Include")),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.opt.exclude)
                            .desired_width(165.)
                            .hint_text(t("排除关键词", "Exclude")),
                    );
                    ui.checkbox(&mut self.opt.regex, t("正则", "Regex"));
                    ui.checkbox(&mut self.opt.ignore_case, t("忽略大小写", "Ignore case"));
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
                });
            }
            Json | JsonLines => {
                ui.weak(t("每行一条 JSONPath，例如 $.id 和 $.name；单条路径的多次命中逐行输出。","One JSONPath per line, e.g. $.id and $.name. A single path yields one row per match."));
                ui.add(
                    egui::TextEdit::multiline(&mut self.opt.paths)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .code_editor(),
                );
                if tool == Json {
                    ui.checkbox(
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
                    ui.checkbox(&mut self.opt.header, t("首行作表头", "Header row"));
                    column_menu(
                        ui,
                        "filter_col",
                        &mut self.opt.column,
                        &self.table.headers,
                        t("所有列", "All columns"),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.opt.include)
                            .desired_width(130.)
                            .hint_text(t("列包含…", "Contains…")),
                    );
                });
            }
            _ => {}
        }
        let pending = self.applied.as_ref() != Some(&self.opt);
        let mut copy = false;
        let mut tab = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    tool.available(Some(file)),
                    egui::Button::new(if matches!(tool, Json | JsonLines) {
                        t("查询", "Query")
                    } else if live {
                        t("应用并重新追踪", "Apply and restart")
                    } else {
                        t("应用 / 刷新", "Apply / refresh")
                    }),
                )
                .clicked()
            {
                run = true;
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
                ui.checkbox(&mut self.follow, t("跟随末尾", "Follow end"));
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
                );
            }
            ui.add_enabled_ui(
                !stale && !pending && self.table.rows.len() > self.table.errors,
                |ui| {
                    copy = ui.button(t("复制结果", "Copy results")).clicked();
                    tab = ui
                        .button(if tool == Bookmarks {
                            t("提取书签行", "Extract bookmarked lines")
                        } else {
                            t("提取到新标签", "Extract to tab")
                        })
                        .clicked();
                },
            );
        });
        if tab || copy {
            match self.table.extract(self.column) {
                Ok(s) if copy => ui.ctx().copy_text(s),
                Ok(s) => *output = Some(s),
                Err(e) => self.error = e,
            }
        }
        if stale {
            ui.colored_label(
                pal.recovery_pending,
                t(
                    "来源已变更，请刷新后再定位或提取。",
                    "Source changed. Refresh before jumping or extracting.",
                ),
            );
        } else if pending && self.applied.is_some() {
            ui.weak(t(
                "条件尚未应用，下方仍为上次结果。",
                "Filters changed. Showing previous results.",
            ));
        }
        if !self.error.is_empty() {
            ui.colored_label(pal.danger, &self.error);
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
        if self.applied.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} {}   ·   {} {}",
                    t("记录", "Records"),
                    self.table.total,
                    t("结果", "Results"),
                    self.table.rows.len() - self.table.errors
                ));
                if self.table.errors > 0 {
                    ui.colored_label(
                        pal.danger,
                        format!(
                            "{} {}",
                            t("错误（提取时跳过）", "Errors (skipped on extraction)"),
                            self.table.errors
                        ),
                    );
                    if ui
                        .checkbox(&mut self.errors_only, t("只看错误", "Errors only"))
                        .changed()
                    {
                        self.scroll = Some(0.);
                    }
                }
                if let Some(sep) = self.table.delimiter {
                    ui.weak(format!(
                        "{} {} · {}",
                        t("分隔符", "Delimiter"),
                        if sep == b'\t' {
                            "TAB".to_string()
                        } else {
                            (sep as char).to_string()
                        },
                        t("点表头排序", "Click header to sort")
                    ));
                }
                if !live {
                    ui.weak(t("双击定位原文", "Double-click to reveal"));
                }
            });
        }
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
                        !stale && !pending,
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
                ui.weak(t("单击查看单元格内容", "Click to inspect a cell"));
            });
        }
        ui.separator();
        if !run && !self.table.rows.is_empty() {
            let can_jump = !live && !stale && !pending;
            run = self.grid(ui, pal, can_jump, line);
        }
        if run {
            self.start(file, ui.ctx());
        }
    }

    fn grid(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        can_jump: bool,
        line: &mut Option<usize>,
    ) -> bool {
        let mut run = false;
        let live = self.opt.tool == Tail;
        let tabular = !self.table.headers.is_empty();
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace).max(17.) + 6.;
        let width = if tabular {
            172.
        } else {
            (ui.available_width() - 95.).max(180.)
        };
        let number = 74.;
        let count = self.table.headers.len().max(1);
        let bottom = ui.available_height().max(80.);
        let selected = &mut self.selected;
        egui::ScrollArea::horizontal()
            .id_salt("data_horizontal")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                ui.set_min_width(number + width * count as f32);
                let visible = ui.clip_rect();
                let first =
                    ((visible.left() - ui.cursor().left() - number) / width).max(0.) as usize;
                let last = (first + (visible.width() / width).ceil() as usize + 2).min(count);
                if tabular {
                    let (header, _) = ui.allocate_exact_size(
                        egui::vec2(number + width * count as f32, row_height),
                        egui::Sense::hover(),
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
                        if ui
                            .put(
                                rect,
                                egui::Button::new(format!(
                                    "{}{suffix}",
                                    short(&self.table.headers[i], 25)
                                ))
                                .truncate(),
                            )
                            .clicked()
                            && self.opt.tool == Csv
                        {
                            self.opt.sort = match self.opt.sort {
                                Some((col, true)) if col == i => None,
                                Some((col, false)) if col == i => Some((i, true)),
                                _ => Some((i, false)),
                            };
                            run = true;
                        }
                    }
                }
                let height = (bottom - if tabular { row_height } else { 0. } - 12.).max(50.);
                let total = if self.errors_only {
                    self.table.errors
                } else {
                    self.table.rows.len()
                };
                let mut area = egui::ScrollArea::vertical()
                    .id_salt("data_rows")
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
                        if response.clicked() {
                            *selected = Some(index);
                            self.selected_cell = response.interact_pointer_pos().map_or(0, |p| {
                                (((p.x - rect.left() - number) / width) as usize).min(count - 1)
                            });
                        }
                        if can_jump && response.double_clicked() {
                            *line = Some(row.line);
                        }
                        if *selected == Some(index) || response.hovered() || n % 2 == 1 {
                            ui.painter().rect_filled(
                                rect,
                                0.,
                                if *selected == Some(index) {
                                    pal.accent.gamma_multiply(0.2)
                                } else if response.hovered() {
                                    pal.bg_elevated
                                } else {
                                    pal.bg_inset
                                },
                            );
                        }
                        let color = if row.error || row.level == 0 {
                            pal.danger
                        } else if row.level == 1 {
                            pal.recovery_pending
                        } else {
                            pal.text_main
                        };
                        let paint = |x: f32, w: f32, s: &str, c: egui::Color32| {
                            let r = egui::Rect::from_min_size(
                                rect.min + egui::vec2(x, 0.),
                                egui::vec2(w, row_height),
                            );
                            if ui.is_rect_visible(r) {
                                ui.painter_at(r).text(
                                    r.left_center() + egui::vec2(4., 0.),
                                    egui::Align2::LEFT_CENTER,
                                    s,
                                    egui::FontId::monospace(12.),
                                    c,
                                );
                            }
                        };
                        paint(0., number, &row.line.to_string(), pal.text_faint);
                        for i in first..last {
                            if let Some(cell) = row.cells.get(i) {
                                let value = short(
                                    cell.trim_end_matches(['\n', '\r']),
                                    if tabular { 40 } else { 300 },
                                );
                                paint(number + width * i as f32, width, &value, color);
                            }
                        }
                    }
                });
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
        run
    }
}
