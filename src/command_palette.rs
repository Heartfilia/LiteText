//! Searchable command palette (⌘⇧P): one entry point for the app's existing
//! commands, plugins, themes, recent files and already open tabs.
use crate::{Lang, LiteTextApp, Palette, TabAction};
use eframe::egui;

#[derive(Default)]
pub(crate) struct State {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    pub focus: bool,
}

#[derive(Clone)]
pub(crate) enum Command {
    Data(crate::data_tools::Tool),
    Navigate(bool),
    Editing(crate::editing::Command),
    New,
    Open,
    Save,
    SaveAs,
    SaveAll,
    JsonView(bool),
    GoToLine,
    AdvancedSearch,
    FolderSearch,
    TextProcessing,
    MultiEdit(crate::shortcuts::Action),
    CloseTab,
    ReopenClosed,
    Settings,
    Shortcuts,
    Themes,
    Fonts,
    Diagnostics,
    Zoom(i8),
    ToggleWrap,
    ToggleInvisible,
    Markdown(crate::markdown::Mode),
    Theme(crate::workspace_theme::Preset),
    Recent(std::path::PathBuf),
    SwitchTab(u64),
    ExportHtml,
    Json,
    Sql,
    Web(crate::web_tools::Action),
    Curl(crate::curl_plugin::Target),
    Conversion(crate::text_conversion::Action),
    Whitespace(crate::whitespace::Action),
    Compare,
}

struct Entry {
    label: String,
    keywords: String,
    command: Command,
}

impl LiteTextApp {
    pub(crate) fn open_command_palette(&mut self) {
        self.command_palette.open = true;
        self.command_palette.query.clear();
        self.command_palette.selected = 0;
        self.command_palette.focus = true;
    }

    fn command_entries(&self, zh: bool) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut push = |label: &str, keywords: &str, command: Command| {
            entries.push(Entry {
                label: label.to_owned(),
                keywords: keywords.to_owned(),
                command,
            });
        };
        let l = |zh_text: &str, en_text: &str| {
            if zh {
                zh_text.to_owned()
            } else {
                en_text.to_owned()
            }
        };
        push(&l("新建文件", "New file"), "new file 新建", Command::New);
        push(
            &l("打开文件…", "Open file…"),
            "open file 打开",
            Command::Open,
        );
        if self
            .active()
            .is_none_or(|file| file.disk.unavailable.is_none())
        {
            push(&l("保存", "Save"), "save 保存", Command::Save);
        }
        if self.can_save_all() {
            push(&l("全部保存", "Save all"), "save all 全部保存 保存全部", Command::SaveAll);
        }
        push(&l("文件夹搜索", "Find in folder"), "folder directory find in files search 文件夹搜索 目录查找", Command::FolderSearch);
        if let Some(file) = self.active().filter(|file| file.disk.unavailable.is_none()) {
            push(&l("另存为…", "Save As…"), "save as 另存为", Command::SaveAs);
            if file.view == crate::ViewMode::Text && file.draft_text.is_some() {
                push(
                    &l("跳转行", "Go to line"),
                    "go to line goto jump 跳转行 行号",
                    Command::GoToLine,
                );
                push(&l("高级查找", "Advanced search"), "advanced search find 高级查找", Command::AdvancedSearch);
                push(
                    crate::text_processing::title(if zh { Lang::ZhCn } else { Lang::En }),
                    "text processing 内容处理工具 文本处理",
                    Command::TextProcessing,
                );
                for compare in [false, true] {
                    push(crate::json_view::title(zh, compare), crate::json_view::title(!zh, compare), Command::JsonView(compare));
                }
                if crate::multi_edit::available(file) {
                    for action in crate::multi_edit::ACTIONS {
                        push(
                            &action.label(if zh { Lang::ZhCn } else { Lang::En }),
                            &format!("{} {} multi cursor 多光标", action.label(Lang::En), action.label(Lang::ZhCn)),
                            Command::MultiEdit(action),
                        );
                    }
                }
            }
        }
        for tool in crate::data_tools::TOOLS {
            if tool.available(self.active()) {
                push(tool.label(zh), tool.label(!zh), Command::Data(tool));
            }
        }
        for forward in [false, true] {
            if self.navigation.can_move(forward) {
                push(
                    crate::navigation::label(zh, forward),
                    crate::navigation::label(!zh, forward),
                    Command::Navigate(forward),
                );
            }
        }
        for cmd in crate::editing::COMMANDS {
            if matches!(cmd, crate::editing::Command::PinWindow | crate::editing::Command::LocalHistory) || self.active().is_some_and(|f| cmd.enabled(f)) {
                push(cmd.label(zh), cmd.label(!zh), Command::Editing(cmd));
            }
        }
        push(
            &l("关闭标签", "Close tab"),
            "close tab 关闭",
            Command::CloseTab,
        );
        push(
            &l("恢复最近关闭的标签", "Reopen closed tab"),
            "reopen closed 恢复",
            Command::ReopenClosed,
        );
        push(
            &l("Markdown导出HTML", "Export Markdown as HTML"),
            "export html markdown 导出",
            Command::ExportHtml,
        );
        push(
            &l("系统设置", "Settings"),
            "settings 设置",
            Command::Settings,
        );
        push(
            crate::tr(if zh { Lang::ZhCn } else { Lang::En }).controls,
            "操控设置 快捷键设置 关闭标签方式 滚动手感 滚动速度 界面动效 controls keyboard shortcuts close tabs scrolling scroll speed interface motion",
            Command::Shortcuts,
        );
        push(
            &l("主题设置", "Theme settings"),
            "theme 主题",
            Command::Themes,
        );
        push(&l("字体设置", "Font settings"), "font 字体", Command::Fonts);
        push(
            &l("诊断", "Diagnostics"),
            "diagnostics 诊断",
            Command::Diagnostics,
        );
        push(
            &l("放大工作区", "Zoom in"),
            "zoom in 放大",
            Command::Zoom(1),
        );
        push(
            &l("缩小工作区", "Zoom out"),
            "zoom out 缩小",
            Command::Zoom(-1),
        );
        push(
            &l("自动换行：开/关", "Toggle word wrap"),
            "wrap 换行",
            Command::ToggleWrap,
        );
        push(
            &l("显示空白字符：开/关", "Toggle invisible characters"),
            "invisible whitespace 空白",
            Command::ToggleInvisible,
        );
        for (mode, zh_text, en_text, keywords) in [
            (
                crate::markdown::Mode::Source,
                "Markdown：源码",
                "Markdown: Source",
                "markdown source 源码",
            ),
            (
                crate::markdown::Mode::Live,
                "Markdown：实时预览",
                "Markdown: Live",
                "markdown live 实时",
            ),
            (
                crate::markdown::Mode::Split,
                "Markdown：分栏",
                "Markdown: Split",
                "markdown split 分栏",
            ),
        ] {
            push(&l(zh_text, en_text), keywords, Command::Markdown(mode));
        }
        for preset in crate::workspace_theme::Preset::ALL {
            push(
                &l(
                    &format!("主题：{}", preset.label(true)),
                    &format!("Theme: {}", preset.label(false)),
                ),
                "theme 主题",
                Command::Theme(preset),
            );
        }
        for path in self.recent_files.iter().take(8) {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            push(
                &l(
                    &format!("打开最近：{name}"),
                    &format!("Open recent: {name}"),
                ),
                "recent 最近",
                Command::Recent(path.clone()),
            );
        }
        push(
            &l("插件：格式化 JSON", "Plugin: Format JSON"),
            "plugin json 格式化",
            Command::Json,
        );
        push(
            &l("插件：格式化 SQL", "Plugin: Format SQL"),
            "plugin sql 格式化",
            Command::Sql,
        );
        for tool in [
            crate::web_tools::Action::Html,
            crate::web_tools::Action::Header,
            crate::web_tools::Action::Cookie,
        ] {
            push(
                &l(&format!("插件：{}", tool.label()), tool.label()),
                "plugin web",
                Command::Web(tool),
            );
        }
        for target in crate::curl_plugin::TARGETS {
            push(
                &l(
                    &format!("插件：curl 解析（{}）", target.name()),
                    &format!("Plugin: cURL to {}", target.name()),
                ),
                "plugin curl 解析",
                Command::Curl(target),
            );
        }
        for action in crate::text_conversion::ACTIONS {
            push(
                &l(
                    &format!("文本转换：{}", action.label(true)),
                    &format!("Convert: {}", action.label(false)),
                ),
                "conversion 转换",
                Command::Conversion(action),
            );
        }
        for action in crate::whitespace::ACTIONS {
            push(
                &l(
                    &format!("空白符：{}", action.label(true)),
                    &format!("Whitespace: {}", action.label(false)),
                ),
                "whitespace 空白",
                Command::Whitespace(action),
            );
        }
        push(
            &l("文本对比…", "Compare text…"),
            "compare diff 对比",
            Command::Compare,
        );
        if self.active().is_some_and(|f| f.in_table()) {
            entries.retain(|entry| !matches!(entry.command,
                Command::Json | Command::Sql | Command::Web(_) | Command::Curl(_)
                | Command::Conversion(_) | Command::Whitespace(_) | Command::ToggleWrap
                | Command::ToggleInvisible | Command::Markdown(_)));
        }
        entries
    }

    fn open_tab_entries(&self, zh: bool) -> Vec<Entry> {
        let mut files: Vec<_> = self.files.iter().collect();
        // Stable ordering: the active tab first, then the visual tab order.
        files.sort_by_key(|file| self.active_id != Some(file.id));
        files
            .into_iter()
            .map(|file| {
                let command = Command::SwitchTab(file.id);
                let path = if !file.path.as_os_str().is_empty() {
                    file.path.as_path()
                } else {
                    file.source_path.as_deref().unwrap_or(&file.path)
                };
                Entry {
                    label: self.command_entry_label(&command, zh),
                    // Include the entire path, not just the displayed directory
                    // or disambiguated tab title. Do not index document contents.
                    keywords: format!(
                        "tab switch opened 标签 切换 已打开 {} {}",
                        file.name,
                        path.display()
                    ),
                    command,
                }
            })
            .collect()
    }

    fn palette_tab_detail(&self, id: u64, zh: bool) -> Option<String> {
        let file = self.files.iter().find(|file| file.id == id)?;
        let path = if !file.path.as_os_str().is_empty() {
            Some(file.path.as_path())
        } else {
            file.source_path.as_deref()
        };
        let directory = path
            .and_then(std::path::Path::parent)
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.display().to_string())
            .unwrap_or_else(|| {
                if zh {
                    "尚未保存到文件"
                } else {
                    "Not saved to a file"
                }
                .into()
            });
        // Keep state badges visible even when the directory is wider than a row.
        let mut parts = Vec::new();
        if file.has_unsaved_changes() {
            parts.push(if zh { "未保存" } else { "Unsaved" }.into());
        }
        if file.pinned {
            parts.push(if zh { "已固定" } else { "Pinned" }.into());
        }
        if self.active_id == Some(id) {
            parts.push(if zh { "当前标签" } else { "Active tab" }.into());
        }
        parts.push(directory);
        Some(parts.join(" · "))
    }

    fn filtered_commands(&self, zh: bool) -> Vec<Command> {
        let query = self.command_palette.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let mut entries = self.command_entries(zh);
        let mut tabs = self.open_tab_entries(zh);
        // Preserve the familiar default command/Enter behavior on an empty
        // query, but prefer open tabs when searching for a title or path.
        if terms.is_empty() {
            entries.append(&mut tabs);
        } else {
            tabs.append(&mut entries);
            entries = tabs;
        }
        entries
            .into_iter()
            .filter(|entry| {
                let haystack = format!("{} {}", entry.label, entry.keywords).to_lowercase();
                terms.iter().all(|term| haystack.contains(*term))
            })
            .map(|entry| entry.command)
            .collect()
    }

    pub(crate) fn command_palette(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.command_palette.open {
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let mut close = false;
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            close = true;
        }
        // A click outside the overlay must dismiss it, otherwise typing would
        // silently continue inside the document behind it.
        let previous_rect =
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("command_palette_rect")));
        if ctx.input(|input| input.pointer.any_pressed())
            && let Some(pos) = ctx.input(|input| input.pointer.interact_pos())
            && previous_rect.is_none_or(|rect| !rect.contains(pos))
        {
            close = true;
        }
        let commands = self.filtered_commands(zh);
        let count = commands.len();
        if self.command_palette.selected >= count {
            self.command_palette.selected = count.saturating_sub(1);
        }
        let mut step = 0i32;
        let mut run = false;
        ctx.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                step = 1;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                step = -1;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                run = true;
            }
        });
        if step != 0 && count > 0 {
            let selected = self.command_palette.selected as i32 + step;
            self.command_palette.selected = selected.rem_euclid(count as i32) as usize;
        }
        let mut picked: Option<Command> = if run {
            commands.get(self.command_palette.selected).cloned()
        } else {
            None
        };
        let labels: Vec<String> = commands
            .iter()
            .map(|command| self.command_entry_label(command, zh))
            .collect();
        let details: Vec<_> = commands
            .iter()
            .map(|command| match command {
                Command::SwitchTab(id) => self.palette_tab_detail(*id, zh),
                _ => None,
            })
            .collect();
        let tooltips: Vec<_> = commands
            .iter()
            .map(|command| match command {
                Command::SwitchTab(id) => {
                    self.files.iter().find(|file| file.id == *id).map(|file| {
                        let path = if file.path.as_os_str().is_empty() {
                            file.source_path.as_deref().unwrap_or(&file.path)
                        } else {
                            &file.path
                        };
                        format!("{}\n{}", self.tab_title(*id), path.display())
                    })
                }
                _ => None,
            })
            .collect();
        let width = (ctx.screen_rect().width() - 80.0).clamp(320.0, 560.0);
        let top = (ctx.screen_rect().height() * 0.18).max(40.0);
        let state = &mut self.command_palette;
        let mut clicked = None;
        let mut frame_rect = egui::Rect::NOTHING;
        egui::Area::new(egui::Id::new("command_palette_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(ctx.screen_rect().center().x - width * 0.5, top))
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    .fill(pal.bg_panel)
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        pal.text_faint.gamma_multiply(0.3),
                    ))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(width - 16.0);
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut state.query)
                                .hint_text(if zh {
                                    "搜索命令或已打开标签（标题 / 路径）…"
                                } else {
                                    "Search commands or open tabs (title / path)…"
                                })
                                .desired_width(f32::INFINITY)
                                .margin(egui::Margin::symmetric(6, 4)),
                        );
                        if state.focus {
                            edit.request_focus();
                            state.focus = false;
                        }
                        if edit.changed() {
                            state.selected = 0;
                            // The list was computed before TextEdit consumed this
                            // frame's input. Never run a stale row for a new query.
                            picked = None;
                            ui.ctx().request_repaint();
                        }
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt("command_palette_rows")
                            .max_height(280.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                if commands.is_empty() {
                                    ui.label(
                                        egui::RichText::new(if zh {
                                            "没有匹配的命令或已打开标签"
                                        } else {
                                            "No matching command or open tab"
                                        })
                                        .size(12.0)
                                        .color(pal.text_faint),
                                    );
                                    return;
                                }
                                for (index, _) in commands.iter().enumerate() {
                                    let label = &labels[index];
                                    let detail = details[index].as_deref();
                                    let selected = index == state.selected;
                                    let (rect, response) = ui.allocate_exact_size(
                                        egui::vec2(
                                            ui.available_width(),
                                            if detail.is_some() { 42.0 } else { 24.0 },
                                        ),
                                        egui::Sense::click(),
                                    );
                                    let response = if let Some(tooltip) = &tooltips[index] {
                                        response.on_hover_text(tooltip)
                                    } else {
                                        response
                                    };
                                    if selected && (step != 0 || edit.changed()) {
                                        ui.scroll_to_rect(
                                            rect.expand2(egui::vec2(0.0, 24.0)),
                                            Some(egui::Align::Center),
                                        );
                                    }
                                    if ui.is_rect_visible(rect) {
                                        let painter = ui.painter_at(rect);
                                        if selected {
                                            painter.rect_filled(
                                                rect,
                                                4.0,
                                                pal.accent.gamma_multiply(0.22),
                                            );
                                        } else if response.hovered() {
                                            painter.rect_filled(rect, 4.0, pal.bg_elevated);
                                        }
                                        let title_color = if selected {
                                            pal.text_main
                                        } else {
                                            pal.text_faint
                                        };
                                        let title = crate::tool_ui::caption_galley(
                                            ui, label, egui::FontId::proportional(13.0),
                                            title_color, rect.width() - 16.0,
                                        );
                                        // Long paths/titles must stay within their row.
                                        let painter = painter.with_clip_rect(
                                            painter
                                                .clip_rect()
                                                .intersect(rect.shrink2(egui::vec2(8.0, 0.0))),
                                        );
                                        painter.galley(
                                            egui::pos2(
                                                rect.left() + 8.0,
                                                if detail.is_some() {
                                                    rect.top() + 3.0
                                                } else {
                                                    rect.center().y - title.size().y * 0.5
                                                },
                                            ),
                                            title,
                                            title_color,
                                        );
                                        if let Some(detail) = detail {
                                            painter.text(
                                                egui::pos2(rect.left() + 8.0, rect.top() + 25.0),
                                                egui::Align2::LEFT_CENTER,
                                                detail,
                                                egui::FontId::proportional(11.0),
                                                pal.text_faint,
                                            );
                                        }
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                egui::Id::new(("command_palette_row", index)),
                                                rect,
                                            )
                                        });
                                    }
                                    if response.clicked() && !edit.changed() {
                                        clicked = Some(index);
                                    }
                                }
                            });
                    });
                frame_rect = frame.response.rect;
            });
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("command_palette_rect"), frame_rect));
        if let Some(index) = clicked {
            picked = commands.get(index).cloned();
        }
        // Close before dispatch: file dialogs and editor focus changes are
        // intentionally blocked while the palette is open.
        if close || picked.is_some() {
            self.command_palette.open = false;
            self.command_palette.query.clear();
            self.command_palette.selected = 0;
            ctx.request_repaint();
        }
        if let Some(command) = picked {
            self.run_palette_command(ctx, command);
        }
    }

    fn command_entry_label(&self, command: &Command, zh: bool) -> String {
        let l = |zh_text: &str, en_text: &str| {
            if zh {
                zh_text.to_owned()
            } else {
                en_text.to_owned()
            }
        };
        match command {
            Command::Editing(cmd) => cmd.label(zh).into(),
            Command::Data(tool) => tool.label(zh).into(),
            Command::Navigate(forward) => crate::navigation::label(zh, *forward).into(),
            Command::New => l("新建文件", "New file"),
            Command::Open => l("打开文件…", "Open file…"),
            Command::Save => l("保存", "Save"),
            Command::SaveAs => l("另存为…", "Save As…"),
            Command::SaveAll => l("全部保存", "Save all"),
            Command::JsonView(compare) => crate::json_view::title(zh, *compare).into(),
            Command::GoToLine => l("跳转行", "Go to line"),
            Command::AdvancedSearch => l("高级查找", "Advanced search"),
            Command::FolderSearch => l("文件夹搜索", "Find in folder"),
            Command::TextProcessing => crate::text_processing::title(if zh { Lang::ZhCn } else { Lang::En }).into(),
            Command::MultiEdit(action) => action.label(if zh { Lang::ZhCn } else { Lang::En }),
            Command::CloseTab => l("关闭标签", "Close tab"),
            Command::ReopenClosed => l("恢复最近关闭的标签", "Reopen closed tab"),
            Command::ExportHtml => l("Markdown导出HTML", "Export Markdown as HTML"),
            Command::Settings => l("系统设置", "Settings"),
            Command::Shortcuts => crate::tr(if zh { Lang::ZhCn } else { Lang::En }).controls.into(),
            Command::Themes => l("主题设置", "Theme settings"),
            Command::Fonts => l("字体设置", "Font settings"),
            Command::Diagnostics => l("诊断", "Diagnostics"),
            Command::Zoom(1) => l("放大工作区", "Zoom in"),
            Command::Zoom(_) => l("缩小工作区", "Zoom out"),
            Command::ToggleWrap => l("自动换行：开/关", "Toggle word wrap"),
            Command::ToggleInvisible => l("显示空白字符：开/关", "Toggle invisible characters"),
            Command::Markdown(mode) => match (mode, zh) {
                (crate::markdown::Mode::Source, true) => "Markdown：源码".into(),
                (crate::markdown::Mode::Live, true) => "Markdown：实时预览".into(),
                (crate::markdown::Mode::Split, true) => "Markdown：分栏".into(),
                (crate::markdown::Mode::Source, false) => "Markdown: Source".into(),
                (crate::markdown::Mode::Live, false) => "Markdown: Live".into(),
                (crate::markdown::Mode::Split, false) => "Markdown: Split".into(),
            },
            Command::Theme(preset) => {
                if zh {
                    format!("主题：{}", preset.label(true))
                } else {
                    format!("Theme: {}", preset.label(false))
                }
            }
            Command::SwitchTab(id) => format!(
                "{}: {}{}",
                if zh { "切换标签" } else { "Switch tab" },
                if self
                    .files
                    .iter()
                    .any(|file| file.id == *id && file.has_unsaved_changes())
                {
                    "● "
                } else {
                    ""
                },
                self.tab_title(*id),
            ),
            Command::Recent(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                if zh {
                    format!("打开最近：{name}")
                } else {
                    format!("Open recent: {name}")
                }
            }
            Command::Json => l("插件：格式化 JSON", "Plugin: Format JSON"),
            Command::Sql => l("插件：格式化 SQL", "Plugin: Format SQL"),
            Command::Web(tool) => {
                format!("{}: {}", if zh { "插件" } else { "Plugin" }, tool.label())
            }
            Command::Curl(target) => {
                if zh {
                    format!("插件：curl 解析（{}）", target.name())
                } else {
                    format!("Plugin: cURL to {}", target.name())
                }
            }
            Command::Conversion(action) => {
                if zh {
                    format!("文本转换：{}", action.label(true))
                } else {
                    format!("Convert: {}", action.label(false))
                }
            }
            Command::Whitespace(action) => {
                if zh {
                    format!("空白符：{}", action.label(true))
                } else {
                    format!("Whitespace: {}", action.label(false))
                }
            }
            Command::Compare => l("文本对比…", "Compare text…"),
        }
    }

    fn run_palette_command(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::Editing(crate::editing::Command::LocalHistory) => self.open_local_history(self.active_id),
            Command::Editing(cmd) => self.editing_command(ctx, self.active_id.unwrap_or_default(), cmd),
            Command::Data(tool) => self.open_data(ctx, tool),
            Command::Navigate(forward) => self.navigate(ctx, forward),
            Command::New => self.new_document(),
            Command::Open => self.open_dialog(),
            Command::Save => {
                if let Some(id) = self.active_id {
                    self.save_file(id);
                }
            }
            Command::SaveAs => {
                self.save_as();
            }
            Command::SaveAll => self.request_save_all(),
            Command::JsonView(compare) => self.open_json_view(ctx, compare),
            Command::GoToLine => self.go_to_line(ctx),
            Command::AdvancedSearch => self.open_advanced_search(),
            Command::FolderSearch => self.open_folder_search(),
            Command::TextProcessing => self.text_processing.open(),
            Command::MultiEdit(action) => self.run_multi_edit(ctx, action),
            Command::CloseTab => {
                if let Some(id) = self.active_id {
                    self.request_tab_action(TabAction::Close(id));
                }
            }
            Command::ReopenClosed => self.reopen_closed_tab(),
            Command::ExportHtml => self.export_markdown_html(),
            Command::Settings => {
                self.show_settings = true;
                self.shortcuts_page = false;
                self.workspace_theme_page = false;
                self.font_page = false;
                self.diagnostics.page = false;
            }
            Command::Shortcuts => {
                self.show_settings = true;
                self.shortcuts_page = true;
                self.workspace_theme_page = false;
                self.font_page = false;
            }
            Command::Themes => {
                self.show_settings = true;
                self.workspace_theme_page = true;
                self.shortcuts_page = false;
                self.font_page = false;
            }
            Command::Fonts => {
                self.show_settings = true;
                self.font_page = true;
                self.shortcuts_page = false;
                self.workspace_theme_page = false;
                self.font_previews.clear();
            }
            Command::Diagnostics => {
                self.show_settings = true;
                self.diagnostics.page = true;
            }
            Command::Zoom(delta) => self.zoom_palette(delta, ctx),
            Command::ToggleWrap => {
                if let Some(file) = self.active_mut() {
                    file.editor_state.tools.wrap = !file.editor_state.tools.wrap;
                }
            }
            Command::ToggleInvisible => self.show_invisible = !self.show_invisible,
            Command::Markdown(mode) => {
                if let Some(file) = self.active_mut() {
                    file.markdown_mode = mode;
                }
            }
            Command::Theme(preset) => {
                self.workspace_theme.preset = preset;
            }
            Command::Recent(path) => self.queue_open(vec![path]),
            Command::SwitchTab(id) => {
                // IDs, not row indices or paths: duplicate names, pinned tabs,
                // reordering and tabs closed while the palette is open are safe.
                if self.files.iter().any(|file| file.id == id) {
                    self.active_id = Some(id);
                    self.reveal_tab = Some(id);
                    self.focus_editor = Some(id);
                    self.selection = None;
                    self.drag_anchor = None;
                    self.inspector_popup = None;
                }
            }
            Command::Json => self.format_active_json(ctx),
            Command::Sql => self.format_active_sql(ctx),
            Command::Web(tool) => self.apply_web_tool(ctx, tool),
            Command::Curl(target) => self.convert_active_curl(ctx, target),
            Command::Conversion(action) => self.convert_active_text(ctx, action),
            Command::Whitespace(action) => {
                let mode = self.tab_mode;
                if let Some(file) = self.active_mut() {
                    crate::whitespace::apply(file, ctx, action, mode);
                }
            }
            Command::Compare => self.text_diff.open = true,
        }
        ctx.request_repaint();
    }

    fn zoom_palette(&mut self, delta: i8, ctx: &egui::Context) {
        self.zoom_workspace(f32::from(delta), ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    fn app() -> LiteTextApp {
        let mut app = LiteTextApp::default();
        app.new_document();
        app
    }

    #[test]
    fn controls_are_searchable_by_previous_name_and_moved_settings() {
        let mut app = app();
        for lang in Lang::ALL {
            let zh = lang == Lang::ZhCn;
            for query in [
                "操控设置", "快捷键设置", "滚动手感", "滚动速度", "界面动效",
                "Controls", "Keyboard shortcuts", "Scroll speed", "Interface motion",
            ] {
                app.command_palette.query = query.into();
                let command = app.filtered_commands(zh).into_iter()
                    .find(|cmd| matches!(cmd, Command::Shortcuts)).unwrap();
                assert_eq!(app.command_entry_label(&command, zh), tr(lang).controls);
            }
        }
        app.run_palette_command(&egui::Context::default(), Command::Shortcuts);
        assert!(app.show_settings && app.shortcuts_page);
    }

    #[test]
    fn multi_edit_and_text_panels_are_searchable_in_both_languages() {
        let mut app = app();
        for zh in [false, true] {
            app.command_palette.query = "高级查找".into();
            assert!(app.filtered_commands(zh).iter().any(|c| matches!(c, Command::AdvancedSearch)));
            app.command_palette.query = "文件夹搜索".into();
            assert!(app.filtered_commands(zh).iter().any(|c| matches!(c, Command::FolderSearch)));
            app.command_palette.query = "text processing".into();
            assert!(app.filtered_commands(zh).iter().any(|c| matches!(c, Command::TextProcessing)));
            for action in crate::multi_edit::ACTIONS {
                app.command_palette.query = action.label(if zh { Lang::En } else { Lang::ZhCn });
                assert!(app.filtered_commands(zh).iter().any(|c| matches!(c, Command::MultiEdit(a) if *a == action)));
            }
        }
    }

    #[test]
    fn palette_filters_bilingual_keywords_and_runs_commands() {
        let mut app = app();
        app.open_command_palette();
        app.command_palette.query = "保存".into();
        let zh = app.filtered_commands(true);
        assert_eq!(zh.len(), 1);
        assert!(matches!(zh[0], Command::Save));
        app.command_palette.query = "sql".into();
        let sql = app.filtered_commands(true);
        assert_eq!(sql.len(), 1);
        assert!(matches!(sql[0], Command::Sql));
        app.command_palette.query = "theme".into();
        assert!(
            app.filtered_commands(true).len() >= 25,
            "every theme stays searchable"
        );
        app.command_palette.query = "zzz".into();
        assert!(app.filtered_commands(true).is_empty());

        let ctx = egui::Context::default();
        let before = app.files.len();
        app.run_palette_command(&ctx, Command::New);
        assert_eq!(app.files.len(), before + 1);
        app.run_palette_command(&ctx, Command::Compare);
        assert!(app.text_diff.open);
    }

    #[test]
    fn palette_save_as_and_go_to_line_run_after_dismissing_the_overlay() {
        let ctx = egui::Context::default();
        let mut app = app();
        let run = |app: &mut LiteTextApp, query: &str| {
            app.open_command_palette();
            app.command_palette.query = query.into();
            let _ = ctx.run(
                egui::RawInput {
                    events: [true, false]
                        .map(|pressed| egui::Event::Key {
                            key: egui::Key::Enter,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .into(),
                    ..Default::default()
                },
                |ctx| app.command_palette(ctx, &DARK),
            );
            assert!(!app.command_palette.open);
        };
        app.save_as_target_override = Some(None);
        run(&mut app, "另存为");
        assert!(app.save_as_target_override.is_none());
        run(&mut app, "go to line");
        assert!(app.active().unwrap().editor_state.tools.find_open);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En);
            });
        });
        assert!(ctx.memory(|m| m.has_focus(egui::Id::new(("jump_line", app.active_id.unwrap())))));
        app.active_mut().unwrap().view = ViewMode::Hex;
        app.command_palette.query = "跳转行".into();
        assert!(app.filtered_commands(true).is_empty());
    }

    #[test]
    fn open_tabs_match_title_and_full_path_with_all_query_words() {
        let mut app = app();
        let first = app.active_id.unwrap();
        app.active_mut().unwrap().name = "Report.md".into();
        app.active_mut().unwrap().path = "/work/Alpha/Report.md".into();
        app.new_document();
        let second = app.active_id.unwrap();
        app.active_mut().unwrap().name = "Report.md".into();
        app.active_mut().unwrap().path = "/work/Beta/Report.md".into();
        app.new_document();
        let draft = app.active_id.unwrap();
        app.active_mut().unwrap().name = "项目笔记".into();
        app.active_mut().unwrap().draft_text = Some("private content is not indexed".into());
        app.toggle_pin(first);

        let tab_ids = |app: &LiteTextApp, zh| {
            app.filtered_commands(zh)
                .into_iter()
                .filter_map(|command| {
                    if let Command::SwitchTab(id) = command {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        for zh in [false, true] {
            app.command_palette.query = "  REPORT   /WORK/BETA  ".into();
            assert_eq!(tab_ids(&app, zh), [second]);
            assert!(matches!(app.filtered_commands(zh)[0], Command::SwitchTab(id) if id == second));
            app.command_palette.query = "/work/alpha/report.md".into();
            assert_eq!(tab_ids(&app, zh), [first], "pinned tabs remain searchable");
            app.command_palette.query = "项目 笔记".into();
            assert_eq!(tab_ids(&app, zh), [draft]);
            app.command_palette.query = "private content".into();
            assert!(
                tab_ids(&app, zh).is_empty(),
                "never search document contents"
            );
            app.command_palette.query = "report nonexistent".into();
            assert!(tab_ids(&app, zh).is_empty(), "every query word must match");
            app.command_palette.query = "  \t ".into();
            assert!(
                matches!(app.filtered_commands(zh)[0], Command::New),
                "empty query preserves command ordering"
            );
            assert_eq!(
                tab_ids(&app, zh),
                [draft, first, second],
                "active first, then stable tab order"
            );
        }
        app.command_palette.query = "plugin sql".into();
        for zh in [false, true] {
            assert!(matches!(
                app.filtered_commands(zh).first(),
                Some(Command::Sql)
            ));
        }
    }

    #[test]
    fn tab_results_show_unsaved_directory_and_detached_source_without_changing_buffers() {
        let mut app = app();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().name = "notes.md".into();
        app.active_mut().unwrap().source_path = Some("/archive/team/notes.md".into());
        app.active_mut().unwrap().draft_text = Some("edited".into());
        let before = app.active().unwrap().content_revision;
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        for (zh, unsaved) in [(true, "未保存"), (false, "Unsaved")] {
            let detail = app.palette_tab_detail(id, zh).unwrap();
            assert!(detail.contains("/archive/team"));
            assert!(detail.contains(unsaved));
            assert!(
                app.command_entry_label(&Command::SwitchTab(id), zh)
                    .contains("●")
            );
            app.command_palette.query = "archive notes.md".into();
            assert!(
                matches!(app.filtered_commands(zh)[0], Command::SwitchTab(target) if target == id)
            );
            app.lang = if zh { Lang::ZhCn } else { Lang::En };
            app.command_palette.open = true;
            let mut output = ctx.run(egui::RawInput::default(), |ctx| {
                app.command_palette(ctx, &DARK)
            });
            for _ in 0..2 {
                output = ctx.run(egui::RawInput::default(), |ctx| {
                    app.command_palette(ctx, &DARK)
                });
            }
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            assert!(
                labels
                    .iter()
                    .any(|text| text.contains(unsaved) && text.contains("/archive/team")),
                "{labels:?}"
            );
        }
        assert_eq!(app.active().unwrap().content_revision, before);
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("edited"));
        app.new_document();
        let empty = app.active_id.unwrap();
        let detail = app.palette_tab_detail(empty, false).unwrap();
        assert!(detail.contains("Not saved to a file"));
        assert!(
            !detail.contains("Unsaved"),
            "empty scratch has no user changes to lose"
        );
    }

    #[test]
    fn enter_on_tab_result_activates_and_reveals_by_id_without_reopening() {
        let ctx = egui::Context::default();
        let mut app = app();
        let target = app.active_id.unwrap();
        app.active_mut().unwrap().name = "palette-target.md".into();
        app.toggle_pin(target);
        app.new_document();
        let other = app.active_id.unwrap();
        app.open_command_palette();
        app.command_palette.query = "palette-target.md".into();
        let before: Vec<_> = app.files.iter().map(|file| file.id).collect();
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| app.command_palette(ctx, &DARK),
        );
        assert!(!app.command_palette.open);
        assert_eq!(app.active_id, Some(target));
        assert_eq!(app.reveal_tab, Some(target));
        assert_eq!(app.focus_editor, Some(target));
        assert_eq!(
            app.files.iter().map(|file| file.id).collect::<Vec<_>>(),
            before
        );
        assert!(app.files[0].pinned);
        app.run_palette_command(&ctx, Command::SwitchTab(u64::MAX));
        assert_eq!(
            app.active_id,
            Some(target),
            "a stale tab ID is a safe no-op"
        );
        app.run_palette_command(&ctx, Command::SwitchTab(other));
        assert_eq!(app.active_id, Some(other));
        assert_eq!(app.reveal_tab, Some(other));
    }

    #[test]
    fn shortcut_is_default_and_rows_are_clickable() {
        let binding = crate::shortcuts::Action::Palette.binding();
        assert_eq!(binding.logical_key, egui::Key::P);
        assert!(binding.modifiers.command && binding.modifiers.shift);

        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = app();
        app.open_command_palette();
        app.command_palette.query = "新建".into();
        for _ in 0..2 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| app.command_palette(ctx, &DARK),
            );
        }
        let row = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("command_palette_row", 0))))
            .unwrap();
        let before = app.files.len();
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events: vec![
                        egui::Event::PointerMoved(row.center()),
                        egui::Event::PointerButton {
                            pos: row.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ctx| app.command_palette(ctx, &DARK),
            );
        }
        assert!(!app.command_palette.open);
        assert_eq!(app.files.len(), before + 1);
    }

    #[test]
    fn escape_closes_and_enter_runs_the_selected_row() {
        let ctx = egui::Context::default();
        let mut app = app();
        app.open_command_palette();
        app.command_palette.query = "新建".into();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1080.0, 720.0),
                )),
                events: vec![
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.command_palette(ctx, &DARK),
        );
        assert!(!app.command_palette.open);
        assert_eq!(app.files.len(), 2, "Enter runs the only match");

        app.open_command_palette();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1080.0, 720.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| app.command_palette(ctx, &DARK),
        );
        assert!(!app.command_palette.open);
    }
}
