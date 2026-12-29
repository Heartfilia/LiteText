//! Editing tools use working copies. Disk search and log tracking have separate views.
use crate::line_tools::Operation::{self, *};
use crate::tool_ui::{self, Icon, Panel};
use crate::{Lang, LiteTextApp, Palette, ViewMode, egui, line_endings::LineEnding};

mod launcher;
pub(crate) use launcher::Page;
#[cfg(test)]
mod captures;

#[derive(Default)]
pub(crate) struct State {
    view: View,
    argument: String,
    page: Page,
    changed_at: Option<f64>,
}

#[derive(Default, PartialEq, Eq)]
enum View {
    #[default]
    Closed,
    Panel,
    Floating,
}

impl State {
    pub(crate) fn is_open(&self) -> bool {
        self.view != View::Closed
    }

    pub(crate) fn open(&mut self) {
        self.view = View::Panel;
        self.changed_at = None;
    }

    pub(crate) fn return_to(&mut self, page: Page) {
        self.open();
        self.page = page;
    }
}

pub(crate) fn title(lang: Lang) -> &'static str {
    if lang == Lang::ZhCn {
        "内容处理工具"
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

/// Both editors install the new cursor as part of the undoable replacement.
/// A pending selection is a navigation request, which would scroll to the
/// endpoint and then center it again on the next frame.
pub(crate) fn replace_in_place(
    file: &mut crate::LoadedFile,
    ctx: &egui::Context,
    range: std::ops::Range<usize>,
    output: String,
) {
    let state = &file.editor_state;
    if state.read_only {
        return;
    }
    let text = file.draft_text.as_deref().expect("text tool input");
    let keep_range = selected(file);
    let start = state.large.char_for_byte(text, range.start);
    let end = if keep_range {
        start + output.chars().count()
    } else {
        start
    };
    let mut cursor = egui::text::CCursorRange::two(
        egui::text::CCursor::new(start),
        egui::text::CCursor::new(end),
    );
    if state.selection.is_none()
        && state
            .cursor
            .is_some_and(|c| c.primary.index < c.secondary.index)
    {
        std::mem::swap(&mut cursor.primary, &mut cursor.secondary);
    }
    crate::text_tools::replace_range_with_cursor(file, ctx, range, output, Some(cursor));
    file.editor_state.cursor = Some(cursor);
    // With no selection, keep the existing whole-document operation's jump to its start.
    file.editor_state.pending_selection = (!keep_range).then_some(start..start);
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
        let eol = match operation {
            Prefix(s) | Suffix(s) | Join(s)
                if s.contains('\n')
                    && file.newline_counts().preferred(file.line_ending) == LineEnding::Crlf =>
            {
                "\r\n"
            }
            _ => "\n",
        };
        let output = crate::line_tools::transform(input, operation, eol);
        if input != output {
            if let Err(error) = check_encoding(file, &output) {
                self.plugin_error = Some(error);
                return;
            }
            replace_in_place(file, ctx, range, output);
        }
        self.focus_editor = self.active_id;
        ctx.request_repaint();
    }

    pub(crate) fn text_processing_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.text_processing.is_open() || self.shortcuts_blocked() {
            return;
        }
        if self.text_processing.view == View::Floating {
            if floating_button(ctx, pal, self.lang, self.minimap_mode) {
                self.text_processing.open();
                ctx.request_repaint();
            }
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let label = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let file = self.active().filter(|f| crate::json_view::available(f));
        let editable = file.is_some_and(|f| {
            !f.in_table()
                && (!crate::markdown::is_markdown(f)
                    || f.markdown_mode != crate::markdown::Mode::Live)
        });
        let single = editable && !file.is_some_and(crate::multi_edit::active);
        let writable = single && !file.is_some_and(|f| f.editor_state.read_only);
        let scope = match file {
            None => label(
                "请打开文本或切换到 TXT 视图",
                "Open a text tab or switch to TXT view",
            )
            .into(),
            Some(f) => {
                let range = if f.in_table() {
                    label(
                        "表格视图 · 切换到原文后可处理文本",
                        "Table view · Switch to source for text tools",
                    )
                } else if !editable {
                    label("请切换到源码或对比视图", "Switch to Source or Split")
                } else if !single {
                    label("多选中，按 Esc 退出", "Multiple selections · Esc to exit")
                } else if selected(f) {
                    label("当前选区", "Selection")
                } else {
                    label("全文", "Entire document")
                };
                let lock = if f.editor_state.read_only {
                    label("只读 · ", "Read only · ")
                } else {
                    ""
                };
                format!("{lock}{range}  ·  {}", f.name)
            }
        };
        let mut dismiss = false;
        let exit = Panel::new(
            egui::Id::new("text_processing"),
            title(self.lang),
            Icon::Tools,
            [if zh { 712. } else { 824. }, 486.],
        )
        .launcher()
        .subtitle(&scope)
        .show(ctx, pal, zh, |ui| {
            dismiss = self.tool_launcher(ui, pal, single, writable);
        });
        if exit.closed || dismiss {
            self.text_processing.view = View::Closed;
        } else if exit.minimized {
            self.text_processing.view = View::Floating;
            self.focus_editor = self.active_id;
        }
    }
}

const FLOATING_ID: &str = "text_processing_floating";

fn floating_button(
    ctx: &egui::Context,
    pal: &Palette,
    lang: Lang,
    minimap: crate::minimap::Mode,
) -> bool {
    use egui::{CursorIcon, Sense, Stroke, Vec2, vec2};
    let size = Vec2::splat(40.);
    let workspace = ctx.available_rect().shrink(8.);
    let bounds = if workspace.width() >= size.x && workspace.height() >= size.y {
        workspace
    } else {
        ctx.screen_rect()
    };
    let inset = if minimap == crate::minimap::Mode::Off {
        0.
    } else {
        crate::minimap::WIDTH
    };
    // The area owns the gesture: a drag must move the shortcut without also
    // restoring the panel. Its position is independent of the full window.
    let response = egui::Area::new(egui::Id::new(FLOATING_ID))
        .order(egui::Order::Foreground)
        .default_size(size)
        .default_pos(bounds.right_bottom() - size - vec2(inset + 16., 16.))
        .constrain_to(bounds)
        .movable(true)
        .sense(Sense::click_and_drag())
        .fade_in(crate::ui_motion::enabled(ctx) && ctx.style().animation_time > 0.)
        .show(ctx, |ui| {
            let (rect, hover) = ui.allocate_exact_size(size, Sense::hover());
            let a = tool_ui::hover(ui, &hover);
            let bg = crate::opaque_tint(pal.bg_panel, pal.accent, 0.12 + 0.12 * a);
            let frame = crate::ui_material::floating(pal)
                .inner_margin(0)
                .corner_radius(13)
                .fill(bg)
                .stroke(Stroke::new(
                    1.0_f32,
                    crate::opaque_tint(bg, pal.accent, 0.36 + 0.3 * a),
                ));
            ui.painter().add(frame.paint(rect.shrink(1.)));
            Icon::Tools.paint(ui, rect.center(), tool_ui::ink(bg, pal.accent));
        })
        .response;
    let label = if lang == Lang::ZhCn {
        "展开内容处理工具 · 拖动可移动"
    } else {
        "Restore text processing · Drag to move"
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let cursor = if response.dragged() {
        CursorIcon::Grabbing
    } else {
        CursorIcon::PointingHand
    };
    response
        .on_hover_and_drag_cursor(cursor)
        .on_hover_text(label)
        .clicked()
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
                app.text_processing_window(ctx, &DARK);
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
        click_at(app, ctx, pos);
    }

    fn click_at(app: &mut LiteTextApp, ctx: &egui::Context, pos: egui::Pos2) {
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
    fn floating_shortcut_moves_without_restoring_or_changing_selection() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp {
            lang: Lang::ZhCn,
            ..Default::default()
        };
        app.new_document();
        let f = app.active_mut().unwrap();
        f.draft_text = Some("一行 test".to_owned());
        f.sync_draft();
        f.editor_state.pending_selection = Some(3..7);
        app.text_processing.return_to(Page::Data);
        app.text_processing.argument = "/".into();
        let header = |label: &str| {
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("tool_header", label))))
                .unwrap()
                .center()
        };
        let button = || {
            ctx.memory(|m| m.area_rect(egui::Id::new(FLOATING_ID)))
                .unwrap()
        };
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        click_at(&mut app, &ctx, header("缩小为悬浮按钮"));
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        let start = button().center();
        let end = start - egui::vec2(156., 130.);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(
            &mut app,
            &ctx,
            vec![egui::Event::PointerMoved(start), press(start, true)],
        );
        frame(&mut app, &ctx, vec![egui::Event::PointerMoved(end)]);
        frame(&mut app, &ctx, vec![press(end, false)]);
        assert!(app.text_processing.view == View::Floating);
        assert!(button().contains(end));
        click_at(&mut app, &ctx, end);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        assert!(app.text_processing.view == View::Panel && app.text_processing.page == Page::Data);
        assert_eq!(app.text_processing.argument, "/");
        assert_eq!(
            app.active()
                .unwrap()
                .editor_state
                .cursor
                .unwrap()
                .sorted()
                .map(|c| c.index),
            [3, 7]
        );
        click_at(&mut app, &ctx, header("缩小为悬浮按钮"));
        frame(&mut app, &ctx, vec![]);
        assert!(button().contains(end));
        app.show_menu = true;
        click(&mut app, &ctx, "内容处理工具");
        assert!(app.text_processing.view == View::Panel);
        for _ in 0..4 {
            frame(&mut app, &ctx, vec![]);
        }
        click_at(&mut app, &ctx, header("关闭"));
        assert!(!app.text_processing.is_open());
    }

    #[test]
    fn selection_transform_keeps_the_scrolled_viewport() {
        for rows in [80_000, 500] {
            let ctx = egui::Context::default();
            let mut app = LiteTextApp {
                lang: Lang::ZhCn,
                ..Default::default()
            };
            app.new_document();
            let f = app.active_mut().unwrap();
            let id = f.id;
            let row = "request_id=1234 测试🙂 response ready\n";
            let start = row.chars().count() * (rows * 3 / 4);
            f.draft_text = Some(row.repeat(rows));
            f.sync_draft();
            f.editor_state.pending_selection = Some(start..start + 7);
            f.editor_state.focus_requested = true;
            app.text_processing.open();
            for _ in 0..5 {
                frame(&mut app, &ctx, vec![]);
            }
            let geometry = || {
                ctx.data(|d| {
                    d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                        "editor_scroll_geometry",
                        id,
                    )))
                })
                .unwrap()
            };
            let (scroll, offset, _) = geometry();
            assert!(offset.y > 500.);
            let mut state = egui::scroll_area::State::load(&ctx, scroll).unwrap();
            state.offset.y += 126.;
            state.store(&ctx, scroll);
            frame(&mut app, &ctx, vec![]);
            let before = geometry().1;
            let mut edit = vec![];
            let mut paint = vec![];
            let mut offsets = vec![];
            for i in 0..7 {
                let timer = std::time::Instant::now();
                app.apply_line_tool(&ctx, if i % 2 == 0 { Upper } else { Lower });
                edit.push(timer.elapsed());
                let timer = std::time::Instant::now();
                frame(&mut app, &ctx, vec![]);
                paint.push(timer.elapsed());
                offsets.push(geometry().1);
                frame(&mut app, &ctx, vec![]);
                offsets.push(geometry().1);
            }
            edit.sort();
            paint.sort();
            let file = app.active().unwrap();
            let large = &file.editor_state.large;
            eprintln!(
                "{rows} rows: median edit {:?}, next frame {:?}",
                edit[3], paint[3]
            );
            assert!(file.draft_text.as_ref().unwrap().contains("REQUEST_id"));
            assert!(
                offsets.iter().all(|&o| o == before),
                "{before:?} -> {offsets:?}"
            );
            if large.active {
                eprintln!("Windowed layout: {} bytes", large.laid_out_bytes);
                assert!(large.laid_out_bytes < 64 * 1024);
            }
            // Exercise the real pointer path with a replacement that changes
            // both byte length and character count, then a multi-line edit.
            click(&mut app, &ctx, "小写");
            let f = app.active_mut().unwrap();
            f.editor_state.selection = Some((rows * 3 / 4, rows * 3 / 4 + 1));
            app.apply_line_tool(&ctx, Prefix("前🙂"));
            app.apply_line_tool(&ctx, Deduplicate);
            for _ in 0..3 {
                frame(&mut app, &ctx, vec![]);
                assert_eq!(geometry().1, before);
            }
            let f = app.active().unwrap();
            let text = f.draft_text.as_deref().unwrap();
            assert_eq!(
                &text[crate::line_commands::selected_bytes(f, text)],
                format!("前🙂{row}")
            );
            if f.editor_state.large.active {
                // Scrolling away must not extend the layout all the way back
                // to a short, still-active selection. Copy needs the real range.
                let mut state = egui::scroll_area::State::load(&ctx, scroll).unwrap();
                state.offset.y = 0.;
                state.store(&ctx, scroll);
                for _ in 0..3 {
                    frame(&mut app, &ctx, vec![]);
                    assert!(app.active().unwrap().editor_state.large.laid_out_bytes < 64 * 1024);
                }
                let output = frame(&mut app, &ctx, vec![egui::Event::Copy]);
                assert!(output.platform_output.commands.iter().any(|cmd| {
                    matches!(cmd, egui::OutputCommand::CopyText(value) if value == &format!("前🙂{row}"))
                }));
            }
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
            click(&mut app, &ctx, "内容处理工具");
            assert!(app.text_processing.is_open());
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
            assert_eq!(
                app.active()
                    .unwrap()
                    .editor_state
                    .cursor
                    .unwrap()
                    .primary
                    .index,
                start
            );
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
    fn category_and_subtool_navigation_keep_read_only_text_and_scope() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp {
            lang: Lang::ZhCn,
            ..Default::default()
        };
        app.new_document();
        let f = app.active_mut().unwrap();
        let text = "{\"flag\":true}";
        f.draft_text = Some(text.into());
        f.sync_draft();
        f.editor_state.read_only = true;
        f.editor_state.pending_selection = Some(2..6);
        f.editor_state.focus_requested = true;
        app.text_processing.open();
        click(&mut app, &ctx, "JSON 工具");
        click(&mut app, &ctx, "格式化 JSON");
        assert!(app.plugin_error.is_none(), "disabled actions must not run");
        click(&mut app, &ctx, "JSON 树形视图");
        assert!(!app.text_processing.is_open());
        let render = |app: &mut LiteTextApp, events| {
            ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| app.json_view_window(ctx, &DARK),
            )
        };
        for _ in 0..4 {
            render(&mut app, vec![]);
        }
        let pos = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("tool_header", "返回内容处理工具"))))
            .unwrap()
            .center();
        for pressed in [true, false] {
            render(
                &mut app,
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
        assert!(app.text_processing.is_open() && app.text_processing.page == Page::Json);
        let f = app.active().unwrap();
        assert_eq!(f.draft_text.as_deref(), Some(text));
        let cursor = f.editor_state.cursor.unwrap();
        assert_eq!(cursor.sorted().map(|c| c.index), [2, 6]);
    }

    #[test]
    fn narrow_launcher_keeps_all_categories_visible_when_commands_scroll() {
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut app = LiteTextApp {
            lang: Lang::En,
            ..Default::default()
        };
        app.new_document();
        app.text_processing.open();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 390.));
        let render = |app: &mut LiteTextApp, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| app.text_processing_window(ctx, &crate::LIGHT),
            )
        };
        let locate = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        let center = t.pos + t.galley.size() * 0.5;
                        (s.clip_rect.contains(center) && screen.contains(center)).then_some(center)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("expected visible {label}"))
        };
        for _ in 0..4 {
            render(&mut app, vec![]);
        }
        let before = render(&mut app, vec![]);
        let pos = locate(&before, "Deduplicate");
        render(
            &mut app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0., -800.),
                    modifiers: Default::default(),
                },
            ],
        );
        for _ in 0..16 {
            render(&mut app, vec![]);
        }
        let after = render(&mut app, vec![]);
        locate(&after, "Join lines");
        for label in ["Lines", "Find", "JSON", "Data", "Select"] {
            assert_eq!(locate(&before, label), locate(&after, label));
        }
        let pos = locate(&after, "Find");
        for pressed in [true, false] {
            render(
                &mut app,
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
        locate(&render(&mut app, vec![]), "Advanced search");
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
