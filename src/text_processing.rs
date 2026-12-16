//! Interactive tools always read the current working copy, never the on-disk file.
use crate::line_tools::Operation::{self, *};
use crate::{Lang, LiteTextApp, ViewMode, egui, line_endings::LineEnding};

#[derive(Default)]
pub(crate) struct State {
    pub(crate) open: bool,
    argument: String,
}

pub(crate) fn title(lang: Lang) -> &'static str {
    if lang == Lang::ZhCn {
        "文本处理"
    } else {
        "Text processing"
    }
}

pub(crate) fn check_encoding(file: &crate::LoadedFile, output: &str) -> Result<(), String> {
    if file.encoding.is_legacy() || file.encoding == crate::recovery::Encoding::Lossy {
        file.encoding
            .encode(output)
            .map_err(|e| format!("无法按当前编码无损写入，原文未改。 / {e}"))?;
    }
    Ok(())
}

pub(crate) fn selected(file: &crate::LoadedFile) -> bool {
    file.editor_state.selection.is_some()
        || file
            .editor_state
            .cursor
            .is_some_and(|c| c.primary.index != c.secondary.index)
}

/// Avoid turning a pasted paragraph into a multi-gigabyte repeated affix.
fn excessive_growth(text: &str, operation: Operation<'_>) -> bool {
    let (copies, arg) = match operation {
        Prefix(arg) | Suffix(arg) => (text.lines().count(), arg),
        Join(arg) => (text.lines().count().saturating_sub(1), arg),
        _ => return false,
    };
    let max_bytes = arg.len().saturating_add(arg.matches('\n').count());
    copies.saturating_mul(max_bytes) > 128 * 1024 * 1024
}

impl LiteTextApp {
    pub(crate) fn apply_line_tool(&mut self, ctx: &egui::Context, operation: Operation<'_>) {
        if self.shortcuts_blocked() {
            return;
        }
        let Some(file) = self
            .active_mut()
            .filter(|f| !f.editor_state.read_only && !f.is_binary && f.view == ViewMode::Text)
        else {
            return;
        };
        let Some(text) = file.draft_text.as_deref() else {
            return;
        };
        let range = match crate::web_tools::tool_input_range(file, text) {
            Ok(range) => range,
            Err(error) => {
                self.plugin_error = Some(error);
                return;
            }
        };
        let input = &text[range.clone()];
        if input.is_empty() {
            return;
        }
        if excessive_growth(input, operation) {
            self.plugin_error = Some("前后缀或分隔符总量超过 128 MiB，请缩小选区或参数。 / Repeated text exceeds 128 MiB. Shorten the argument or selection.".into());
            return;
        }
        let eol = match file.newline_counts().preferred(file.line_ending) {
            LineEnding::Crlf => "\r\n",
            LineEnding::Lf => "\n",
        };
        let output = crate::line_tools::transform(input, operation, eol);
        if input != output {
            if let Err(error) = check_encoding(file, &output) {
                self.plugin_error = Some(error);
                return;
            }
            // Keep a transformed selection selected, so chaining two actions
            // cannot accidentally apply the second one to the whole file.
            let start = text[..range.start].chars().count();
            let end = if selected(file) {
                start + output.chars().count()
            } else {
                start
            };
            let cursor = egui::text::CCursorRange::two(
                egui::text::CCursor::new(start),
                egui::text::CCursor::new(end),
            );
            crate::text_tools::replace_range_with_cursor(file, ctx, range, output, Some(cursor));
            file.editor_state.cursor = Some(cursor);
            file.editor_state.pending_selection = Some(start..end);
        }
        self.focus_editor = self.active_id;
        ctx.request_repaint();
    }

    pub(crate) fn text_processing_window(&mut self, ctx: &egui::Context) {
        if !self.text_processing.open || self.shortcuts_blocked() {
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let label = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let mut open = true;
        let mut dismiss = false;
        egui::Window::new(title(self.lang))
            .id(egui::Id::new("text_processing"))
            .open(&mut open)
            .default_width(410.0)
            .vscroll(true)
            .show(ctx, |ui| {
                let file = self
                    .active()
                    .filter(|f| !f.is_binary && f.view == ViewMode::Text && f.draft_text.is_some());
                let editable = file.is_some_and(|f| {
                    !crate::markdown::is_markdown(f)
                        || f.markdown_mode != crate::markdown::Mode::Live
                });
                let single = editable && !file.is_some_and(crate::multi_edit::active);
                let writable = single && !file.is_some_and(|f| f.editor_state.read_only);
                if let Some(file) = file {
                    let scope = if !editable {
                        label("请切换到源码或对比视图", "Switch to Source or Split")
                    } else if !single {
                        label("多选中，按 Esc 退出", "Multiple selections · Esc to exit")
                    } else if selected(file) {
                        label("当前选区", "Selection")
                    } else {
                        label("全文", "Entire document")
                    };
                    ui.label(egui::RichText::new(format!("{scope} · {}", file.name)).strong());
                } else {
                    ui.label(label(
                        "请打开文本或切换到 TXT 视图",
                        "Open a text tab or switch to TXT view",
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button(label("高级查找…", "Advanced search…")).clicked() {
                        self.open_advanced_search();
                        dismiss = true;
                    }
                    ui.add_enabled_ui(single, |ui| {
                        if ui
                            .button(label("与剪贴板对比", "Compare with clipboard"))
                            .clicked()
                        {
                            self.compare_clipboard(ctx);
                            dismiss = true;
                        }
                        ui.menu_button("JSON", |ui| self.json_tools_menu(ui));
                    });
                    ui.menu_button(label("选区与行编辑", "Selection and lines"), |ui| {
                        self.multi_edit_menu(ui)
                    });
                });
                ui.separator();
                ui.strong(label("数据与导航", "Data and navigation"));
                ui.horizontal_wrapped(|ui| {
                    for tool in crate::data_tools::TOOLS {
                        if ui
                            .add_enabled(
                                tool.available(self.active()),
                                egui::Button::new(tool.label(zh)),
                            )
                            .clicked()
                        {
                            self.open_data(ctx, tool);
                            dismiss = true;
                        }
                    }
                    for forward in [false, true] {
                        if ui
                            .add_enabled(
                                self.navigation.can_move(forward),
                                egui::Button::new(crate::navigation::label(zh, forward)),
                            )
                            .clicked()
                        {
                            self.navigate(ctx, forward);
                            dismiss = true;
                        }
                    }
                });
                ui.add_enabled_ui(writable, |ui| {
                    ui.separator();
                    ui.strong(label("行工具", "Line tools"));
                    ui.horizontal_wrapped(|ui| {
                        for (op, cn, en) in [
                            (Deduplicate, "保序去重", "Deduplicate"),
                            (Duplicates, "仅重复行", "Duplicates only"),
                            (Unique, "仅唯一行", "Unique only"),
                            (Count, "重复计数", "Count occurrences"),
                            (RemoveEmpty, "清理空行", "Remove blank lines"),
                            (Number, "添加行号", "Number lines"),
                            (Reverse, "反转行序", "Reverse lines"),
                            (NaturalAsc, "自然升序", "Natural ↑"),
                            (NaturalDesc, "自然降序", "Natural ↓"),
                            (NumericAsc, "数字升序", "Numeric ↑"),
                            (NumericDesc, "数字降序", "Numeric ↓"),
                        ] {
                            if ui.button(label(cn, en)).clicked() {
                                self.apply_line_tool(ctx, op);
                            }
                        }
                    });
                    ui.weak(label(
                        "计数按首次出现顺序输出：次数 + Tab + 原行。",
                        "Count keeps first-seen order: count + Tab + line.",
                    ));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.text_processing.argument)
                            .desired_width(f32::INFINITY)
                            .hint_text(label(
                                "前缀、后缀或合并分隔符（可留空）",
                                "Literal prefix, suffix or join separator (optional)",
                            )),
                    );
                    ui.horizontal_wrapped(|ui| {
                        let prefix = ui.button(label("添加前缀", "Add prefix")).clicked();
                        let suffix = ui.button(label("添加后缀", "Add suffix")).clicked();
                        let join = ui.button(label("合并行", "Join lines")).clicked();
                        if prefix || suffix || join {
                            let arg = self.text_processing.argument.clone();
                            self.apply_line_tool(
                                ctx,
                                if prefix {
                                    Prefix(&arg)
                                } else if suffix {
                                    Suffix(&arg)
                                } else {
                                    Join(&arg)
                                },
                            );
                        }
                    });
                    ui.separator();
                    ui.strong(label("大小写与命名", "Case and naming"));
                    ui.horizontal_wrapped(|ui| {
                        for (op, name) in [
                            (Upper, label("大写", "UPPERCASE")),
                            (Lower, label("小写", "lowercase")),
                            (Capitalize, label("单词首字母大写", "Capitalize words")),
                            (Camel, "camelCase"),
                            (Pascal, "PascalCase"),
                            (Snake, "snake_case"),
                            (Kebab, "kebab-case"),
                        ] {
                            if ui.button(name).clicked() {
                                self.apply_line_tool(ctx, op);
                            }
                        }
                    });
                });
            });
        self.text_processing.open = open && !dismiss;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DARK, draft_editor, recovery::Encoding};

    fn frame(
        app: &mut LiteTextApp,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 660.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.top_bar(ctx, &DARK);
                let focus = app.focus_editor.take().is_some();
                egui::CentralPanel::default().show(ctx, |ui| {
                    draft_editor(ui, app.active_mut().unwrap(), &DARK, focus, Lang::ZhCn);
                });
                app.text_processing_window(ctx);
            },
        )
    }

    fn click(app: &mut LiteTextApp, ctx: &egui::Context, label: &str) {
        frame(app, ctx, vec![]);
        frame(app, ctx, vec![]);
        let output = frame(app, ctx, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing control: {label}"));
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }

    #[test]
    fn processing_menu_preserves_selection_across_actions_and_one_undo_each() {
        for large in [false, true] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = LiteTextApp {
                lang: Lang::ZhCn,
                ..Default::default()
            };
            app.new_document();
            let prefix = "前🙂\r\n";
            let suffix = format!("\r\n后a{}", "\n其他".repeat(if large { 48000 } else { 0 }));
            let input = "请求a\r\n请求a\r\n请求b";
            let original = format!("{prefix}{input}{suffix}");
            let first = format!("{prefix}请求a\r\n请求b{suffix}");
            let second = format!("{prefix}请求A\r\n请求B{suffix}");
            let file = app.active_mut().unwrap();
            file.draft_text = Some(original.clone());
            file.encoding = Encoding::Utf16Le;
            file.sync_draft();
            let start = prefix.chars().count();
            let end = start + input.chars().count();
            file.editor_state.pending_selection = Some(end..start);
            file.editor_state.focus_requested = true;
            for _ in 0..3 {
                frame(&mut app, &ctx, vec![]);
            }
            assert_eq!(app.active().unwrap().editor_state.large.active, large);
            app.show_menu = true;
            click(&mut app, &ctx, "文本处理");
            assert!(app.text_processing.open);
            click(&mut app, &ctx, "保序去重");
            let matches = |app: &LiteTextApp, expected: &str| {
                let file = app.active().unwrap();
                assert_eq!(file.encoding, Encoding::Utf16Le);
                assert!(
                    file.draft_text.as_deref() == Some(expected),
                    "large={large}, actual: {:?}",
                    file.draft_text
                        .as_ref()
                        .unwrap()
                        .chars()
                        .take(30)
                        .collect::<String>()
                );
            };
            matches(&app, &first);
            click(&mut app, &ctx, "大写");
            matches(&app, &second);
            for before in [&first, &original] {
                frame(&mut app, &ctx, vec![]);
                frame(
                    &mut app,
                    &ctx,
                    vec![egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    }],
                );
                matches(&app, before);
            }
        }
    }

    #[test]
    fn gutter_and_argument_tools_respect_scope_and_ignore_noops() {
        let mut app = LiteTextApp::default();
        let ctx = egui::Context::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("前\r\na\r\nb\r\n后".into());
        file.editor_state.selection = Some((1, 2));
        app.apply_line_tool(&ctx, Prefix("• "));
        app.apply_line_tool(&ctx, Join(", "));
        let file = app.active().unwrap();
        assert_eq!(file.draft_text.as_deref(), Some("前\r\n• a, • b\r\n后"));
        let revision = file.content_revision;
        app.apply_line_tool(&ctx, Deduplicate);
        assert_eq!(app.active().unwrap().content_revision, revision);
        app.active_mut().unwrap().view = ViewMode::Hex;
        app.apply_line_tool(&ctx, Upper);
        assert_eq!(app.active().unwrap().content_revision, revision);
    }

    #[test]
    fn unsafe_scope_and_unbounded_repetition_fail_without_touching_text() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let original = "a\n".repeat(4096);
        let file = app.active_mut().unwrap();
        file.draft_text = Some(original.clone());
        file.editor_state.selection = Some((4096, 4096));
        app.apply_line_tool(&ctx, Upper);
        assert!(app.plugin_error.take().is_some());
        app.active_mut().unwrap().editor_state.selection = None;
        app.apply_line_tool(&ctx, Suffix(&"x".repeat(65536)));
        assert!(app.plugin_error.take().is_some());
        app.active_mut().unwrap().encoding = Encoding::Windows1252;
        app.apply_line_tool(&ctx, Prefix("中文"));
        assert!(app.plugin_error.take().is_some());
        let file = app.active_mut().unwrap();
        file.language_override = Some("Markdown".into());
        file.markdown_mode = crate::markdown::Mode::Live;
        app.apply_line_tool(&ctx, Upper);
        assert!(app.plugin_error.is_some());
        assert_eq!(app.active().unwrap().draft_text.as_ref(), Some(&original));
    }
}
