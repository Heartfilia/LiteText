//! Selection-aware JSON commands. Keep source spans throughout: parsing into
//! serde_json::Value would merge duplicate fields and round or reject numbers.
use crate::json_plugin::{format_json, validate_json};
use crate::{Lang, LiteTextApp, LoadedFile, ViewMode};
use eframe::egui;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Format,
    Minify,
    Escape,
    Unescape,
    Validate,
    CopyValue,
    CopyPath,
}

impl Action {
    pub(crate) fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Format => ("格式化 JSON", "Format JSON"),
            Self::Minify => ("压缩 JSON", "Minify JSON"),
            Self::Escape => ("转义为 JSON 字符串", "Escape as JSON string"),
            Self::Unescape => ("反转义 JSON 字符串", "Unescape JSON string"),
            Self::Validate => ("校验并定位错误", "Validate and locate error"),
            Self::CopyValue => ("复制字段值", "Copy field value"),
            Self::CopyPath => ("复制字段路径", "Copy field path"),
        };
        if zh { cn } else { en }
    }
}

/// Only used after validation. Split on structural punctuation and whitespace,
/// retaining quotes and escapes. Offsets always refer to the original UTF-8.
pub(crate) fn tokens(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let bytes = text.as_bytes();
    let mut at = if text.starts_with('\u{feff}') { 3 } else { 0 };
    std::iter::from_fn(move || {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let start = at;
        match bytes.get(at)? {
            b'"' => {
                at += 1;
                while bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
            }
            b'{' | b'[' | b'}' | b']' | b':' | b',' => at += 1,
            _ => {
                while bytes
                    .get(at)
                    .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b',' | b']' | b'}'))
                {
                    at += 1;
                }
            }
        }
        Some(start..at)
    })
}

fn minify(text: &str) -> Result<String, serde_json::Error> {
    validate_json(text)?;
    let mut out = String::with_capacity(text.len());
    if text.starts_with('\u{feff}') {
        out.push('\u{feff}');
    }
    for token in tokens(text) {
        out.push_str(&text[token]);
    }
    // Don't join the following line when invoked on a gutter selection.
    if text.ends_with('\n') {
        out.push_str(if text.ends_with("\r\n") { "\r\n" } else { "\n" });
    }
    Ok(out)
}

struct Container {
    start: usize,
    key: Option<Range<usize>>,
    index: usize,
}

fn path(text: &str, parents: &[Container]) -> String {
    use std::fmt::Write;
    let mut result = String::from("$");
    for parent in parents {
        let Some(key) = parent.key.clone() else {
            let _ = write!(result, "[{}]", parent.index);
            continue;
        };
        let raw = &text[key];
        if let Ok(decoded) = serde_json::from_str::<String>(raw)
            && decoded.starts_with(|ch: char| ch == '_' || ch.is_ascii_alphabetic())
            && decoded
                .chars()
                .all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
        {
            result.push('.');
            result.push_str(&decoded);
        } else {
            // The source already includes valid JSON quotes and escapes.
            let _ = write!(result, "[{raw}]");
        }
    }
    result
}

/// Visit finished values innermost-first, retaining only the current ancestry.
/// A key, colon and the associated value all point to the same field. We never
/// look up a key by name, even when its siblings have the same spelling.
fn field(text: &str, target: Range<usize>, copy_path: bool) -> Option<String> {
    // Gutter selections can include indentation, a trailing comma, and LF.
    let selected = &text[target.clone()];
    let trimmed = selected.trim_start_matches('\u{feff}').trim_start();
    let start = target.end - trimmed.len();
    let end = start + trimmed.trim_end().trim_end_matches(',').trim_end().len();
    let target = start..end;
    let mut parents: Vec<Container> = Vec::new();
    for token in tokens(text) {
        let start = match text.as_bytes()[token.start] {
            b'{' | b'[' => {
                parents.push(Container {
                    start: token.start,
                    key: None,
                    index: 0,
                });
                continue;
            }
            b'}' | b']' => parents.pop()?.start,
            b',' => {
                let parent = parents.last_mut()?;
                parent.index += 1;
                parent.key = None;
                continue;
            }
            b':' => continue,
            b'"' if parents
                .last()
                .is_some_and(|p| text.as_bytes()[p.start] == b'{' && p.key.is_none()) =>
            {
                parents.last_mut()?.key = Some(token);
                continue;
            }
            _ => token.start,
        };
        let field_start = parents
            .last()
            .and_then(|p| p.key.as_ref())
            .map_or(start, |k| k.start);
        if (field_start <= target.start && target.end <= token.end)
            || (target.is_empty() && parents.is_empty())
        {
            if copy_path {
                return Some(path(text, &parents));
            }
            let value = &text[start..token.end];
            return Some(if value.starts_with('"') {
                serde_json::from_str::<String>(value).unwrap_or_else(|_| value.to_owned())
            } else {
                value.to_owned()
            });
        }
    }
    None
}

/// serde_json reports byte columns relative to the input. Translate back to
/// document character coordinates before asking either editor to reveal it.
fn locate_error(
    state: &mut crate::editor::EditorState,
    text: &str,
    range: Range<usize>,
    error: serde_json::Error,
    wrapped: bool,
    zh: bool,
) -> String {
    let input = &text[range.clone()];
    let mut at = range.end;
    if !error.is_eof() {
        let line = error.line().saturating_sub(1);
        let preceding: usize = input.split_inclusive('\n').take(line).map(str::len).sum();
        let mut column = error.column().saturating_sub(1);
        if line == 0 {
            if wrapped {
                column = column.saturating_sub(1);
            } else if input.starts_with('\u{feff}') {
                column += '\u{feff}'.len_utf8();
            }
        }
        at = text.floor_char_boundary((range.start + preceding + column).min(range.end));
    }
    let prefix = &text[..at];
    let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
    let column = prefix
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    let start = prefix.chars().count();
    state.folds.expand_all();
    state.selection = None;
    state.anchor = None;
    state.tools.current = None;
    state.pending_selection = Some(start..start + usize::from(at < range.end));
    state.focus_requested = true;
    let reason = error.to_string();
    let reason = reason.split(" at line ").next().unwrap_or_default();
    if zh {
        format!("JSON 错误：第 {line} 行，第 {column} 列\n{reason}\n原内容未更改。")
    } else {
        format!(
            "JSON error at line {line}, column {column}\n{reason}\nThe original content was not changed."
        )
    }
}

fn execute(
    file: &mut LoadedFile,
    ctx: &egui::Context,
    action: Action,
    zh: bool,
) -> Result<Option<&'static str>, String> {
    let Some(text) = file
        .draft_text
        .as_deref()
        .filter(|_| !file.is_binary && file.view == ViewMode::Text)
    else {
        return Err(if zh {
            "请切换到可编辑的文本视图"
        } else {
            "Switch to an editable text workspace"
        }
        .into());
    };
    let mut range = crate::web_tools::tool_input_range(file, text)?;
    let copy = matches!(action, Action::CopyValue | Action::CopyPath);
    let input = &text[range.clone()];
    let literal = input.strip_prefix('\u{feff}').unwrap_or(input);
    let wrapped = action == Action::Unescape
        && !literal.trim_start().starts_with('"')
        && input.contains('\\');
    let result = match action {
        Action::Format
            if !input.contains('\n')
                && file.newline_counts().preferred(file.line_ending)
                    == crate::line_endings::LineEnding::Crlf =>
        {
            crate::json_plugin::format_json_with_eol(input, "\r\n")
        }
        Action::Format => format_json(input),
        Action::Minify => minify(input),
        Action::Escape => serde_json::to_string(input),
        Action::Unescape if wrapped => serde_json::from_str::<String>(&format!("\"{input}\"")),
        Action::Unescape => serde_json::from_str::<String>(literal),
        Action::Validate => validate_json(input).map(|_| String::new()),
        Action::CopyValue | Action::CopyPath => {
            // A selected key or scalar still needs its document ancestors. For
            // JSON embedded in other text, accept a complete selected fragment.
            let mut target = crate::line_commands::selected_bytes(file, text);
            let document = validate_json(text);
            let (source, valid) = if document.is_err() && range != (0..text.len()) {
                target = 0..input.len();
                (input, validate_json(input))
            } else {
                range = 0..text.len();
                (text, document)
            };
            match valid {
                Err(error) => Err(error),
                Ok(_) => {
                    let Some(value) = field(source, target, action == Action::CopyPath) else {
                        return Err(if zh {
                            "请将光标放到 JSON 字段或值上"
                        } else {
                            "Place the cursor on a JSON field or value"
                        }
                        .into());
                    };
                    Ok(value)
                }
            }
        }
    }
    .map_err(|error| {
        locate_error(
            &mut file.editor_state,
            text,
            range.clone(),
            error,
            wrapped,
            zh,
        )
    })?;
    if copy {
        ctx.copy_text(result);
        return Ok(Some(if zh { "已复制" } else { "Copied" }));
    }
    if action == Action::Validate {
        return Ok(Some(if zh {
            "JSON 校验通过"
        } else {
            "Valid JSON"
        }));
    }
    let whole = range == (0..text.len());
    let selected = crate::text_processing::selected(file);
    if result != input {
        crate::text_processing::check_encoding(file, &result)?;
        crate::text_processing::replace_in_place(file, ctx, range, result);
    }
    if whole && matches!(action, Action::Format | Action::Minify) {
        if !selected {
            file.editor_state.pending_selection = Some(0..0);
        }
        file.editor_state.folds.enabled = true;
        file.language_override = Some("JSON".to_owned());
        file.editor_state.folds.invalidate();
    }
    Ok(None)
}

impl LiteTextApp {
    pub(crate) fn format_active_json(&mut self, ctx: &egui::Context) {
        self.apply_json_tool(ctx, Action::Format);
    }

    pub(crate) fn apply_json_tool(&mut self, ctx: &egui::Context, action: Action) {
        if self.shortcuts_blocked() {
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let Some(file) = self.active_mut() else {
            self.plugin_error = Some(
                if zh {
                    "请先打开一个文本工作区"
                } else {
                    "Open a text workspace first"
                }
                .into(),
            );
            return;
        };
        let id = file.id;
        if file.editor_state.read_only
            && !matches!(
                action,
                Action::Validate | Action::CopyValue | Action::CopyPath
            )
        {
            self.plugin_error = Some(if zh { "只读模式" } else { "Read-only mode" }.into());
            return;
        }
        let result = execute(file, ctx, action, zh);
        ctx.data_mut(|d| d.remove::<Feedback>(feedback_id()));
        match result {
            Ok(message) => {
                self.focus_editor = Some(id);
                if let Some(message) = message {
                    let until = ctx.input(|i| i.time) + 1.5;
                    ctx.data_mut(|d| d.insert_temp(feedback_id(), (id, message, until)));
                }
            }
            Err(error) => self.plugin_error = Some(error),
        }
        ctx.request_repaint();
    }
}

type Feedback = (u64, &'static str, f64);
fn feedback_id() -> egui::Id {
    egui::Id::new("json_tool_feedback")
}

pub(crate) fn show_feedback(ctx: &egui::Context, active: Option<u64>, pal: &crate::Palette) {
    let id = feedback_id();
    let Some((file, message, until)) = ctx.data(|d| d.get_temp::<Feedback>(id)) else {
        return;
    };
    let remaining = until - ctx.input(|i| i.time);
    if active != Some(file) || remaining <= 0.0 {
        ctx.data_mut(|d| d.remove::<Feedback>(id));
        return;
    }
    egui::Area::new(id.with("bubble"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
        .show(ctx, |ui| {
            if ctx.style().animation_time > 0. && remaining < 0.15 {
                ui.multiply_opacity((remaining / 0.15) as f32);
                ctx.request_repaint();
            }
            crate::ui_material::floating(pal)
                .inner_margin(egui::Margin::symmetric(16, 9))
                .show(ui, |ui| {
                    ui.colored_label(crate::tool_ui::ink(pal.bg_panel, pal.text_main), message)
                });
        });
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(if remaining > 0.15 {
        remaining - 0.15
    } else {
        remaining
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(text: &str) -> LiteTextApp {
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some(text.into());
        file.sync_draft();
        app
    }

    fn select(app: &mut LiteTextApp, range: Range<usize>) {
        use egui::text::{CCursor, CCursorRange};
        app.active_mut().unwrap().editor_state.cursor = Some(CCursorRange::two(
            CCursor::new(range.end),
            CCursor::new(range.start),
        ));
    }

    #[test]
    fn lossless_compaction_and_lexical_validation() {
        let compact = r#"{"n":-0.0000e+1234,"n":12345678901234567890123456789,"s":"  \"中🙂 ] } \\ \u000A","empty":[{},[]]}"#;
        let input = format!("\u{feff}  {compact}\r\n");
        let formatted = format_json(&input).unwrap();
        assert_eq!(
            minify(&formatted).unwrap(),
            format!("\u{feff}{compact}\r\n")
        );
        assert_eq!(
            format_json(&minify(&formatted).unwrap()).unwrap(),
            formatted
        );
        for invalid in ["", "[0,]", "[01]", "{}{}", r#"{"bad":"\q"}"#, "[1e]"] {
            assert!(minify(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn locate_nested_values_by_position_not_key_name() {
        let text = r#"{"items":[0,{"a.b":1e9999,"a.b":"a\n中","k\"x": [ 2, 3 ]}]}"#;
        validate_json(text).unwrap();
        for (needle, expected, path) in [
            ("1e9999", "1e9999", r#"$.items[1]["a.b"]"#),
            (r#""a.b":"a"#, "a\n中", r#"$.items[1]["a.b"]"#),
            (r#"k\"x"#, "[ 2, 3 ]", r#"$.items[1]["k\"x"]"#),
            ("3", "3", r#"$.items[1]["k\"x"][1]"#),
        ] {
            let at = text.find(needle).unwrap();
            assert_eq!(field(text, at..at, false).as_deref(), Some(expected));
            assert_eq!(
                field(text, at..at + needle.len(), true).as_deref(),
                Some(path)
            );
        }
        let deep = format!("{}true{}", "[".repeat(1000), "]".repeat(1000));
        validate_json(&deep).unwrap();
        assert_eq!(
            field(&deep, 1000..1000, true).unwrap(),
            format!("${}", "[0]".repeat(1000))
        );
    }

    #[test]
    fn copy_preserves_document_and_uses_ancestors_or_selected_fragment() {
        let ctx = egui::Context::default();
        for (text, target, action, expected) in [
            (
                r#"{"中":[{"k":"foo"}]}"#,
                "k",
                Action::CopyPath,
                r#"$["中"][0].k"#,
            ),
            (
                "{\n  \"k\": 1e900,\n  \"k\": 2\n}",
                "  \"k\": 1e900,\n",
                Action::CopyValue,
                "1e900",
            ),
            ("中 [ 1,2 ] 后", " [ 1,2 ] ", Action::CopyValue, "[ 1,2 ]"),
        ] {
            let mut app = document(text);
            let start = text[..text.find(target).unwrap()].chars().count();
            select(&mut app, start..start + target.chars().count());
            let out = ctx.run(Default::default(), |ctx| app.apply_json_tool(ctx, action));
            assert!(app.plugin_error.is_none());
            assert!(out.platform_output.commands.iter().any(|cmd| {
                matches!(cmd, egui::OutputCommand::CopyText(value) if value == expected)
            }));
            assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(text));
        }
    }

    #[test]
    fn single_line_fragment_inherits_crlf_and_unencodable_output_is_refused() {
        let ctx = egui::Context::default();
        let mut app = document("log\r\n[1]\r\nend");
        select(&mut app, 5..8);
        app.apply_json_tool(&ctx, Action::Format);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("log\r\n[\r\n  1\r\n]\r\nend")
        );

        let original = r#""\u4e2d""#;
        let mut app = document(original);
        app.active_mut().unwrap().encoding = crate::recovery::Encoding::Windows1252;
        app.apply_json_tool(&ctx, Action::Unescape);
        assert!(app.plugin_error.is_some());
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(original));
    }

    #[test]
    fn absolute_error_coordinates_include_bom_crlf_and_selection_prefix() {
        let ctx = egui::Context::default();
        for (input, suffix, eof) in [
            ("\u{feff}{\"中🙂\":?}", "?}", false),
            ("[0,\r\n  ?]", "?]", false),
            ("{\"x\":", "", true),
        ] {
            let prefix = "line\r\n日志：";
            let text = format!("{prefix}{input} 末尾");
            let mut app = document(&text);
            app.lang = Lang::En;
            let start = prefix.chars().count();
            select(&mut app, start..start + input.chars().count());
            app.apply_json_tool(&ctx, Action::Validate);
            let before = &text[..prefix.len() + input.len() - suffix.len()];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
            let error = app.plugin_error.as_deref().unwrap();
            assert!(
                error.contains(&format!("line {line}, column {column}")),
                "{error}"
            );
            let at = before.chars().count();
            assert_eq!(
                app.active().unwrap().editor_state.pending_selection,
                Some(at..at + usize::from(!eof))
            );
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(text.as_str())
            );
        }
    }

    #[test]
    fn invalid_input_does_not_replace_the_selection_or_change_language() {
        let ctx = egui::Context::default();
        for (action, input) in [
            (Action::Unescape, r#""bad\q""#),
            (Action::Unescape, r#"bad\q"#),
            (Action::Minify, "{\"x\": }"),
        ] {
            let text = format!("前{input}后");
            let mut app = document(&text);
            app.active_mut().unwrap().language_override = Some("Python".into());
            select(&mut app, 1..1 + input.chars().count());
            app.apply_json_tool(&ctx, action);
            assert!(app.plugin_error.is_some());
            let file = app.active().unwrap();
            assert_eq!(file.draft_text.as_deref(), Some(text.as_str()));
            assert_eq!(file.language_override.as_deref(), Some("Python"));
            assert!(file.editor_state.pending_selection.is_some());
        }
    }

    #[test]
    fn selected_transforms_make_one_undoable_edit_in_both_editors() {
        for large in [false, true] {
            for (action, input, expected) in [
                (Action::Minify, "{ \"a\": 1, \"a\": 2 }", r#"{"a":1,"a":2}"#),
                (Action::Escape, "中\n\t\"\\", r#""中\n\t\"\\""#),
                (Action::Unescape, r#""中\n\t\"\\""#, "中\n\t\"\\"),
                (Action::Unescape, r#"{\"a\":1}"#, r#"{"a":1}"#),
            ] {
                let ctx = egui::Context::default();
                let suffix = if large {
                    "后\n".repeat(80000)
                } else {
                    "后".into()
                };
                let original = format!("前🙂{input}{suffix}");
                let mut app = document(&original);
                app.active_mut().unwrap().language_override = Some("Python".into());
                let draw = |app: &mut LiteTextApp, events| {
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(800.0, 600.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                crate::draft_editor(
                                    ui,
                                    app.active_mut().unwrap(),
                                    &crate::DARK,
                                    true,
                                    Lang::En,
                                );
                            });
                        },
                    );
                };
                draw(&mut app, vec![]);
                draw(&mut app, vec![]);
                select(&mut app, 2..2 + input.chars().count());
                app.apply_json_tool(&ctx, action);
                assert!(app.plugin_error.is_none(), "{:?}", app.plugin_error);
                let file = app.active().unwrap();
                assert_eq!(file.language_override.as_deref(), Some("Python"));
                assert!(file.editor_state.pending_selection.is_none());
                assert_eq!(
                    file.editor_state.cursor.unwrap().sorted().map(|c| c.index),
                    [2, 2 + expected.chars().count()]
                );
                assert_eq!(
                    file.draft_text.as_deref(),
                    Some(format!("前🙂{expected}{suffix}").as_str())
                );
                draw(&mut app, vec![]);
                draw(
                    &mut app,
                    vec![egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    }],
                );
                assert_eq!(
                    app.active().unwrap().draft_text.as_deref(),
                    Some(original.as_str())
                );
            }
        }
    }
}
