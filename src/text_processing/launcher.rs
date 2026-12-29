//! Navigation stays in the launcher; actions use the editor's existing commands.
use super::*;
use crate::{data_tools::Tool, json_tools::Action as Json, opaque_tint as mix};
use egui::emath::GuiRounding;
use egui::{Align2, Rect, Sense, TextStyle, Ui, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub(crate) enum Page {
    #[default]
    Text,
    Search,
    Json,
    Data,
    Selection,
}

impl Page {
    const ALL: [Self; 5] = [
        Self::Text,
        Self::Search,
        Self::Json,
        Self::Data,
        Self::Selection,
    ];

    fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Text => ("行与命名", "Lines & case"),
            Self::Search => ("查找与对比", "Find & compare"),
            Self::Json => ("JSON 工具", "JSON tools"),
            Self::Data => ("日志与表格", "Logs & tables"),
            Self::Selection => ("选区与导航", "Select & navigate"),
        };
        if zh { cn } else { en }
    }

    fn short(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Text => ("文本", "Lines"),
            Self::Search => ("查找", "Find"),
            Self::Json => ("JSON", "JSON"),
            Self::Data => ("数据", "Data"),
            Self::Selection => ("选区", "Select"),
        };
        if zh { cn } else { en }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Text => Icon::Lines,
            Self::Search => Icon::Search,
            Self::Json => Icon::Json,
            Self::Data => Icon::Table,
            Self::Selection => Icon::Selection,
        }
    }
}

/// Measure and truncate in the same layout pass. Snap the final text origin
/// (not the widget center) at the current monitor's physical pixel density.
fn caption(
    ui: &Ui,
    rect: Rect,
    align: Align2,
    label: &str,
    font: egui::FontId,
    color: egui::Color32,
) -> bool {
    let painter = ui.painter_at(rect);
    let galley = tool_ui::caption_galley(ui, label, font, egui::Color32::PLACEHOLDER, rect.width());
    let elided = galley.elided;
    let pos = align.align_size_within_rect(galley.size(), rect).min;
    painter.galley(
        pos.round_to_pixels(painter.pixels_per_point()),
        galley,
        color,
    );
    elided
}

fn navigation(ui: &mut Ui, pal: &Palette, zh: bool, page: &mut Page, compact: bool) {
    let start = ui.cursor().min;
    let pitch = if compact {
        ui.spacing_mut().item_spacing.x = 4.;
        ((ui.available_width() + 4.) / Page::ALL.len() as f32).floor()
    } else {
        40.
    };
    let active = Page::ALL.iter().position(|p| p == page).unwrap_or(0);
    let offset = ui.ctx().animate_value_with_time(
        ui.id().with(("active_bar", compact)),
        active as f32,
        crate::ui_motion::duration(ui, 0.15),
    ) * pitch;
    let width = if compact {
        pitch - 4.
    } else {
        ui.available_width()
    };
    for item in Page::ALL {
        let selected = *page == item;
        let label = item.label(zh);
        let (rect, r) = ui.allocate_exact_size(vec2(width, 36.), Sense::click());
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
        });
        let amount = tool_ui::hover(ui, &r);
        let bg = mix(
            pal.bg_panel,
            pal.accent,
            if selected { 0.14 } else { amount * 0.08 },
        );
        let fg = tool_ui::ink(bg, if selected { pal.accent } else { pal.text_main });
        ui.painter().rect_filled(rect, 8, bg);
        let r = if compact {
            caption(
                ui,
                rect,
                Align2::CENTER_CENTER,
                item.short(zh),
                TextStyle::Button.resolve(ui.style()),
                fg,
            );
            r.on_hover_text(label)
        } else {
            item.icon().paint(
                ui,
                rect.left_center() + vec2(21., 0.),
                if selected { fg } else { tool_ui::muted(pal) },
            );
            let mut text = rect;
            text.min.x += 40.;
            caption(
                ui,
                text,
                Align2::LEFT_CENTER,
                label,
                TextStyle::Button.resolve(ui.style()),
                fg,
            );
            r
        };
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *page = item;
        }
    }
    let rect = if compact {
        Rect::from_min_size(
            start + vec2(offset + (width - 18.) * 0.5, 33.),
            vec2(18., 3.),
        )
    } else {
        Rect::from_min_size(start + vec2(0., offset + 10.), vec2(3., 16.))
    };
    ui.painter().rect_filled(rect, 2, pal.accent);
}

fn heading(ui: &mut Ui, pal: &Palette, label: &str) {
    let galley = tool_ui::caption_galley(
        ui,
        label,
        TextStyle::Body.resolve(ui.style()),
        tool_ui::muted(pal),
        ui.available_width(),
    );
    ui.add(egui::Label::new(galley).selectable(false));
}

/// Equal-width rows keep a command in the same place when changing scope.
fn grid<T: Copy>(ui: &mut Ui, items: &[(T, &str)], columns: usize, min_width: f32) -> Option<T> {
    let gap = ui.spacing().item_spacing.x;
    let count = columns
        .min(((ui.available_width() + gap) / (min_width + gap)) as usize)
        .max(1);
    let mut chosen = None;
    for row in items.chunks(count) {
        let width = ((ui.available_width() + gap) / row.len() as f32 - gap).floor();
        ui.horizontal(|ui| {
            for &(cmd, label) in row {
                let (rect, r) = ui.allocate_exact_size(vec2(width, 32.), Sense::click());
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
                });
                let widgets = &ui.visuals().widgets;
                let fill = if r.is_pointer_button_down_on() {
                    widgets.active.weak_bg_fill
                } else {
                    mix(
                        widgets.inactive.weak_bg_fill,
                        widgets.hovered.weak_bg_fill,
                        tool_ui::hover(ui, &r),
                    )
                };
                ui.painter().rect_filled(rect, 7, fill);
                let fg = tool_ui::ink(fill, ui.visuals().text_color());
                let elided = caption(
                    ui,
                    rect.shrink2(vec2(5., 0.)),
                    Align2::CENTER_CENTER,
                    label,
                    TextStyle::Button.resolve(ui.style()),
                    fg,
                );
                let r = if elided { r.on_hover_text(label) } else { r };
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(cmd);
                }
            }
        });
    }
    chosen
}

fn link(ui: &mut Ui, pal: &Palette, icon: Icon, title: &str, detail: &str, enabled: bool) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, title));
        let a = tool_ui::hover(ui, &r);
        let bg = mix(pal.bg_panel, pal.accent, a * 0.10);
        ui.painter().rect_filled(rect, 9, bg);
        let center = rect.left_center() + vec2(23., 0.);
        let icon_bg = mix(bg, pal.accent, 0.11);
        ui.painter()
            .rect_filled(Rect::from_center_size(center, vec2(32., 32.)), 8, icon_bg);
        icon.paint(ui, center, tool_ui::ink(icon_bg, pal.accent));
        let mut text = rect;
        text.min.x += 50.;
        text.max.x -= 33.;
        let title_elided = caption(
            ui,
            text.translate(vec2(0., -10.)),
            Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(15.),
            tool_ui::ink(bg, pal.text_main),
        );
        let elided = caption(
            ui,
            text.translate(vec2(0., 11.)),
            Align2::LEFT_CENTER,
            detail,
            TextStyle::Small.resolve(ui.style()),
            tool_ui::ink(bg, pal.text_faint),
        );
        Icon::Next.paint(
            ui,
            rect.right_center() - vec2(17. - a * 3., 0.),
            tool_ui::muted(pal),
        );
        let r = r
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_disabled_hover_text(detail);
        if title_elided {
            r.on_hover_text(format!("{title}\n{detail}")).clicked()
        } else if elided {
            r.on_hover_text(detail).clicked()
        } else {
            r.clicked()
        }
    })
    .inner
}

impl LiteTextApp {
    pub(super) fn tool_launcher(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        single: bool,
        writable: bool,
    ) -> bool {
        let zh = self.lang == Lang::ZhCn;
        let compact =
            ui.available_height() < 200. || ui.available_width() < if zh { 572. } else { 690. };
        let mut page = self.text_processing.page;
        if compact {
            ui.horizontal(|ui| navigation(ui, pal, zh, &mut page, true));
            ui.add_space(2.);
        }
        let mut dismiss = false;
        ui.horizontal_top(|ui| {
            if !compact {
                let width = if zh { 148. } else { 180. };
                ui.allocate_ui_with_layout(
                    vec2(width, 196.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = 4.;
                        navigation(ui, pal, zh, &mut page, false);
                    },
                );
                ui.add_space(4.);
                ui.separator();
                ui.add_space(4.);
            }
            if self.text_processing.page != page {
                self.text_processing.page = page;
                self.text_processing.changed_at = Some(ui.input(|i| i.time));
                ui.ctx().request_repaint();
            }
            ui.vertical(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("commands", page))
                    .min_scrolled_height(24.)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some(start) = self.text_processing.changed_at {
                            let duration = crate::ui_motion::duration(ui, 0.14);
                            let elapsed = ui.input(|i| i.time - start) as f32;
                            if elapsed < duration && duration > 0. {
                                ui.multiply_opacity(
                                    0.55 + 0.45
                                        * egui::emath::easing::quadratic_out(
                                            (elapsed / duration).clamp(0., 1.),
                                        ),
                                );
                                ui.ctx().request_repaint();
                            } else {
                                self.text_processing.changed_at = None;
                            }
                        }
                        dismiss = self.tool_page(ui, pal, page, single, writable);
                    });
            });
        });
        dismiss
    }

    fn tool_page(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        page: Page,
        single: bool,
        writable: bool,
    ) -> bool {
        let zh = self.lang == Lang::ZhCn;
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let ctx = ui.ctx().clone();
        let text = self.active().is_some_and(crate::json_view::available);
        let data = |app: &Self, ui: &mut Ui, tool: Tool, detail: &str| {
            let reloading =
                tool == Tool::Tail && app.active_id.is_some_and(|id| app.reload_in_progress(id));
            link(
                ui,
                pal,
                tool.icon(),
                tool.label(zh),
                detail,
                tool.available(app.active()) && !reloading,
            )
        };
        match page {
            Page::Text => {
                ui.horizontal_wrapped(|ui| {
                    heading(ui, pal, t("行整理", "Organize lines"));
                    tool_ui::hint(
                        ui,
                        pal,
                        t(
                            "重复计数按首次出现顺序输出：次数 + Tab + 原行",
                            "Count in first-seen order: count + Tab + line",
                        ),
                    );
                });
                ui.add_enabled_ui(writable, |ui| {
                    let items = [
                        (Deduplicate, t("保序去重", "Deduplicate")),
                        (Duplicates, t("仅重复行", "Duplicates only")),
                        (Unique, t("仅唯一行", "Unique only")),
                        (Count, t("重复计数", "Count occurrences")),
                        (RemoveEmpty, t("清理空行", "Remove blank lines")),
                        (Number, t("添加行号", "Number lines")),
                        (Reverse, t("反转行序", "Reverse lines")),
                    ];
                    if let Some(op) = grid(ui, &items, 4, if zh { 95. } else { 137. }) {
                        self.apply_line_tool(&ctx, op);
                    }
                });
                ui.add_space(5.);
                heading(ui, pal, t("排序", "Sort"));
                ui.add_enabled_ui(writable, |ui| {
                    if let Some(op) = grid(
                        ui,
                        &[
                            (NaturalAsc, t("自然升序", "Natural ↑")),
                            (NaturalDesc, t("自然降序", "Natural ↓")),
                            (NumericAsc, t("数字升序", "Numeric ↑")),
                            (NumericDesc, t("数字降序", "Numeric ↓")),
                        ],
                        4,
                        78.,
                    ) {
                        self.apply_line_tool(&ctx, op);
                    }
                });
                ui.add_space(5.);
                heading(ui, pal, t("大小写与命名", "Case and naming"));
                ui.add_enabled_ui(writable, |ui| {
                    if let Some(op) = grid(
                        ui,
                        &[
                            (Upper, t("大写", "UPPERCASE")),
                            (Lower, t("小写", "lowercase")),
                            (Capitalize, t("单词首字母大写", "Capitalize words")),
                            (Camel, "camelCase"),
                            (Pascal, "PascalCase"),
                            (Snake, "snake_case"),
                            (Kebab, "kebab-case"),
                        ],
                        4,
                        if zh { 110. } else { 130. },
                    ) {
                        self.apply_line_tool(&ctx, op);
                    }
                });
                ui.add_space(5.);
                heading(ui, pal, t("前后缀与合并", "Affixes and joining"));
                ui.add_enabled_ui(writable, |ui| {
                    ui.add(
                        tool_ui::field(&mut self.text_processing.argument).hint_text(t(
                            "前缀、后缀或合并分隔符（可留空）",
                            "Literal prefix, suffix or join separator (optional)",
                        )),
                    );
                    if let Some(i) = grid(
                        ui,
                        &[
                            (0, t("添加前缀", "Add prefix")),
                            (1, t("添加后缀", "Add suffix")),
                            (2, t("合并行", "Join lines")),
                        ],
                        3,
                        95.,
                    ) {
                        let arg = self.text_processing.argument.clone();
                        self.apply_line_tool(
                            &ctx,
                            match i {
                                0 => Prefix(&arg),
                                1 => Suffix(&arg),
                                _ => Join(&arg),
                            },
                        );
                    }
                });
            }
            Page::Search => {
                heading(ui, pal, t("查找", "Search"));
                if link(
                    ui,
                    pal,
                    Icon::Search,
                    t("高级查找", "Advanced search"),
                    t(
                        "在选区、当前文档或多个标签中查找、提取与预览替换",
                        "Search tabs, extract matches or preview replacements",
                    ),
                    true,
                ) {
                    self.open_advanced_search();
                    return true;
                }
                if link(
                    ui,
                    pal,
                    Icon::Folder,
                    t("文件夹搜索", "Find in folder"),
                    t(
                        "按文件名和路径筛选，搜索磁盘上的文本文件",
                        "Search files on disk by name and path",
                    ),
                    true,
                ) {
                    self.open_folder_search();
                    return true;
                }
                ui.add_space(6.);
                heading(ui, pal, t("对比", "Compare"));
                if link(
                    ui,
                    pal,
                    Icon::Compare,
                    t("与剪贴板对比", "Compare with clipboard"),
                    t(
                        "将当前选区或全文与剪贴板内容并排查看",
                        "View selection or text alongside clipboard contents",
                    ),
                    single && !self.clipboard_diff.waiting(),
                ) {
                    self.compare_clipboard(&ctx);
                    return true;
                }
                if link(
                    ui,
                    pal,
                    Icon::Compare,
                    t("文本对比", "Compare text"),
                    t(
                        "对比两个标签的内容，逐处查看差异",
                        "Compare two tabs and step through changes",
                    ),
                    text,
                ) {
                    self.text_diff.open = true;
                    return true;
                }
            }
            Page::Json => {
                heading(ui, pal, t("浏览与提取", "Explore and extract"));
                for (compare, icon, detail) in [
                    (
                        false,
                        Icon::Tree,
                        t(
                            "展开节点，复制字段路径或原值",
                            "Explore nodes, copy paths and raw values",
                        ),
                    ),
                    (
                        true,
                        Icon::Compare,
                        t(
                            "忽略字段顺序，对比两个 JSON 文档",
                            "Compare two JSON documents regardless of key order",
                        ),
                    ),
                ] {
                    if link(
                        ui,
                        pal,
                        icon,
                        crate::json_view::title(zh, compare),
                        detail,
                        text,
                    ) {
                        self.open_json_view(&ctx, compare);
                        return true;
                    }
                }
                for (tool, detail) in [
                    (
                        Tool::Json,
                        t(
                            "用路径表达式查询并提取字段",
                            "Extract fields using path expressions",
                        ),
                    ),
                    (
                        Tool::JsonLines,
                        t(
                            "逐行解析，查看错误并提取多列",
                            "Parse records, locate errors and extract columns",
                        ),
                    ),
                ] {
                    if data(self, ui, tool, detail) {
                        self.open_data(&ctx, tool);
                        return true;
                    }
                }
                ui.add_space(5.);
                heading(ui, pal, t("格式与字段", "Format and fields"));
                for (ops, enabled) in [
                    (
                        &[Json::Format, Json::Minify, Json::Escape, Json::Unescape][..],
                        writable,
                    ),
                    (
                        &[Json::Validate, Json::CopyValue, Json::CopyPath][..],
                        single,
                    ),
                ] {
                    let buttons: Vec<_> = ops.iter().map(|&op| (op, op.label(zh))).collect();
                    if let Some(op) = ui
                        .add_enabled_ui(enabled, |ui| {
                            grid(
                                ui,
                                &buttons,
                                if ops.len() == 4 { 2 } else { 3 },
                                if zh { 135. } else { 181. },
                            )
                        })
                        .inner
                    {
                        self.apply_json_tool(&ctx, op);
                    }
                }
            }
            Page::Data => {
                heading(ui, pal, t("日志分析", "Analyze logs"));
                for (tool, detail) in [
                    (
                        Tool::Logs,
                        t(
                            "按级别、关键词或正则筛选当前文档",
                            "Filter the current document by level, keyword or regex",
                        ),
                    ),
                    (
                        Tool::Tail,
                        t(
                            "跟随磁盘追加内容，适用于已保存的 UTF-8 文件",
                            "Follow new lines in a saved UTF-8 file",
                        ),
                    ),
                    (
                        Tool::Csv,
                        t(
                            "按列筛选、排序与导出分隔文本",
                            "Filter, sort and export delimited text",
                        ),
                    ),
                    (
                        Tool::Time,
                        t(
                            "在时间戳、本地时间和 UTC 之间转换",
                            "Convert Unix timestamps, local dates and UTC",
                        ),
                    ),
                ] {
                    if tool == Tool::Csv {
                        ui.add_space(6.);
                        heading(ui, pal, t("表格与时间", "Tables and time"));
                    }
                    if data(self, ui, tool, detail) {
                        self.open_data(&ctx, tool);
                        return true;
                    }
                }
            }
            Page::Selection => {
                heading(ui, pal, t("选区与行编辑", "Selection and lines"));
                let enabled = self
                    .active()
                    .is_some_and(|f| crate::multi_edit::available(f) && !f.editor_state.read_only);
                for action in crate::multi_edit::ACTIONS {
                    let mut button = egui::Button::new(action.label(self.lang))
                        .truncate()
                        .min_size(vec2(ui.available_width(), 30.));
                    if let Some(binding) = self.shortcut_keys.binding(action) {
                        button = button.shortcut_text(ctx.format_shortcut(&binding));
                    }
                    if ui.add_enabled(enabled, button).clicked() {
                        self.run_multi_edit(&ctx, action);
                    }
                }
                ui.add_space(5.);
                heading(ui, pal, t("书签与导航", "Bookmarks and navigation"));
                if data(
                    self,
                    ui,
                    Tool::Bookmarks,
                    t(
                        "跳转到标记位置，提取或导出书签行",
                        "Jump to a bookmark or extract marked lines",
                    ),
                ) {
                    self.open_data(&ctx, Tool::Bookmarks);
                    return true;
                }
                return ui.columns(2, |columns| {
                    for (i, ui) in columns.iter_mut().enumerate() {
                        let forward = i == 1;
                        let button = egui::Button::new(crate::navigation::label(zh, forward))
                            .min_size(vec2(ui.available_width(), 32.));
                        if ui
                            .add_enabled(self.navigation.can_move(forward), button)
                            .clicked()
                        {
                            self.navigate(&ctx, forward);
                            return true;
                        }
                    }
                    false
                });
            }
        }
        false
    }
}
