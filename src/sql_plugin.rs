//! SQL formatting plugin, powered by the `sqlformat` crate (the library behind
//! sqlformat-rs). Formats the selected SQL or the whole document as one undoable
//! edit and keeps the file's line endings.
use eframe::egui;

pub(crate) fn format_sql(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Err("选中内容为空 / The selection is empty".into());
    }
    if unterminated_quote(input) {
        return Err("存在未闭合的单引号字符串 / Unclosed single-quoted string".into());
    }
    let options = sqlformat::FormatOptions {
        uppercase: Some(true),
        indent: sqlformat::Indent::Spaces(2),
        lines_between_queries: 1,
        joins_as_top_level: true,
        ..Default::default()
    };
    let mut output = sqlformat::format(input, &sqlformat::QueryParams::None, &options);
    if input.contains("\r\n") {
        output = output.replace('\n', "\r\n");
    }
    if input.ends_with('\n') && !output.ends_with('\n') {
        output.push_str(if input.contains("\r\n") { "\r\n" } else { "\n" });
    }
    Ok(output)
}

/// A cheap guard for the most common malformed input. Doubled quotes inside a
/// literal are escapes and do not toggle the state.
fn unterminated_quote(input: &str) -> bool {
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\'' if in_string => {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    in_string = false;
                }
            }
            '\'' => in_string = true,
            '-' if !in_string && chars.peek() == Some(&'-') => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            '/' if !in_string && chars.peek() == Some(&'*') => {
                chars.next();
                let mut star = false;
                for next in chars.by_ref() {
                    if star && next == '/' {
                        break;
                    }
                    star = next == '*';
                }
            }
            _ => {}
        }
    }
    in_string
}

impl crate::LiteTextApp {
    pub(crate) fn format_active_sql(&mut self, ctx: &egui::Context) {
        if self.shortcuts_blocked() {
            return;
        }
        let zh = self.lang == crate::Lang::ZhCn;
        let Some(file) = self.active() else { return };
        if file.is_binary || file.view != crate::ViewMode::Text {
            self.plugin_error = Some(if zh {
                "当前工作区不是可编辑的文本，请切换到文本视图".into()
            } else {
                "Switch to an editable text workspace".into()
            });
            return;
        }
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
        match format_sql(&text[range.clone()]) {
            Ok(result) => self.replace_tool_result(ctx, result, "SQL", Some(range)),
            Err(error) => {
                self.plugin_error = Some(if zh {
                    format!("SQL 格式化失败：{error}\n原内容未更改。")
                } else {
                    format!("SQL formatting failed: {error}\nThe original content was not changed.")
                });
            }
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_keywords_and_layout_without_touching_literals() {
        let input = "select id,name from users where active=1 and name='drop table' order by id";
        let output = format_sql(input).unwrap();
        assert_eq!(
            output,
            "SELECT\n  id,\n  name\nFROM\n  users\nWHERE\n  active = 1\n  AND name = 'drop table'\nORDER BY\n  id"
        );
    }

    #[test]
    fn keeps_crlf_and_trailing_newline() {
        let input = "select a from t\r\n";
        let output = format_sql(input).unwrap();
        assert!(output.starts_with("SELECT"));
        assert!(output.ends_with("\r\n"), "{output:?}");
        assert!(
            !output.replace("\r\n", "").contains('\n'),
            "no bare LF may remain"
        );
    }

    #[test]
    fn rejects_empty_and_unterminated_input() {
        assert!(format_sql("   ").is_err());
        assert!(format_sql("select 'oops from t").is_err());
        assert!(format_sql("select 'it''s fine' from t").is_ok());
    }

    #[test]
    fn selection_is_formatted_as_one_undoable_edit() {
        let ctx = egui::Context::default();
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("before select a,b from t after".into());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().editor_state.cursor = Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(7),
            egui::text::CCursor::new(26),
        ));
        app.format_active_sql(&ctx);
        let text = app.active().unwrap().draft_text.clone().unwrap();
        assert!(text.starts_with("before SELECT"), "{text:?}");
        assert!(text.ends_with(" after"), "{text:?}");
        assert!(text.contains("\n  a,\n  b\nFROM"), "{text:?}");
        assert_eq!(
            app.active().unwrap().language_override,
            None,
            "a selection keeps the language"
        );
        let _ = id;
    }
}
