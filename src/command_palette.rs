//! Searchable command palette (⌘⇧P): one entry point for the app's existing
//! commands, plugins, themes and recent files.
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
    New,
    Open,
    Save,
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
        push(&l("保存", "Save"), "save 保存", Command::Save);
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
            &l("快捷键设置", "Keyboard shortcuts"),
            "shortcuts 快捷键",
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
        entries
    }

    fn filtered_commands(&self, zh: bool) -> Vec<Command> {
        let query = self.command_palette.query.trim().to_lowercase();
        self.command_entries(zh)
            .into_iter()
            .filter(|entry| {
                query.is_empty()
                    || entry.label.to_lowercase().contains(&query)
                    || entry.keywords.to_lowercase().contains(&query)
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
                                    "输入命令名称…"
                                } else {
                                    "Type a command…"
                                })
                                .desired_width(f32::INFINITY)
                                .margin(egui::Margin::symmetric(6, 4)),
                        );
                        if state.focus {
                            edit.request_focus();
                            state.focus = false;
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
                                            "没有匹配的命令"
                                        } else {
                                            "No matching command"
                                        })
                                        .size(12.0)
                                        .color(pal.text_faint),
                                    );
                                    return;
                                }
                                for (index, _) in commands.iter().enumerate() {
                                    let label = &labels[index];
                                    let selected = index == state.selected;
                                    let (rect, response) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 24.0),
                                        egui::Sense::click(),
                                    );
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
                                        painter.text(
                                            egui::pos2(rect.left() + 8.0, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            label,
                                            egui::FontId::proportional(13.0),
                                            if selected {
                                                pal.text_main
                                            } else {
                                                pal.text_faint
                                            },
                                        );
                                        if selected && step != 0 {
                                            ui.scroll_to_rect(
                                                rect.expand2(egui::vec2(0.0, 24.0)),
                                                Some(egui::Align::Center),
                                            );
                                        }
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                egui::Id::new(("command_palette_row", index)),
                                                rect,
                                            )
                                        });
                                    }
                                    if response.clicked() {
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
        if let Some(command) = picked {
            self.run_palette_command(ctx, command);
            close = true;
        }
        if close {
            self.command_palette.open = false;
            self.command_palette.query.clear();
            self.command_palette.selected = 0;
            ctx.request_repaint();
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
            Command::New => l("新建文件", "New file"),
            Command::Open => l("打开文件…", "Open file…"),
            Command::Save => l("保存", "Save"),
            Command::CloseTab => l("关闭标签", "Close tab"),
            Command::ReopenClosed => l("恢复最近关闭的标签", "Reopen closed tab"),
            Command::ExportHtml => l("Markdown导出HTML", "Export Markdown as HTML"),
            Command::Settings => l("系统设置", "Settings"),
            Command::Shortcuts => l("快捷键设置", "Keyboard shortcuts"),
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
            Command::New => self.new_document(),
            Command::Open => self.open_dialog(),
            Command::Save => {
                if let Some(id) = self.active_id {
                    self.save_file(id);
                }
            }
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
