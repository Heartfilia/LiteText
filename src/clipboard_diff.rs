//! One explicit platform paste request, routed to a read-only comparison rather
//! than the editor. No clipboard polling while idle or persistent clipboard log.
use crate::{
    Lang, LiteTextApp, LoadedFile, ViewMode,
    text_diff::{self, label},
};
use eframe::egui;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);

struct Request {
    source: u64,
    name: String,
    left: String,
    deadline: f64,
}

#[derive(Default)]
pub(crate) struct State {
    request: Option<Request>,
}

impl State {
    pub(crate) fn waiting(&self) -> bool {
        self.request.is_some()
    }
}

fn limit(lang: Lang) -> &'static str {
    label(
        lang,
        "文本过长。每侧最多 8 MiB、200,000 行。",
        "Text too large. Each side is limited to 8 MiB and 200,000 lines.",
    )
}

fn capture(file: Option<&LoadedFile>, lang: Lang, deadline: f64) -> Result<Request, &'static str> {
    let Some((file, text)) = file
        .filter(|f| !f.is_binary && f.view == ViewMode::Text)
        .and_then(|f| f.draft_text.as_deref().map(|text| (f, text)))
    else {
        return Err(label(lang, "请选择文本标签。", "Select a text tab."));
    };
    if crate::markdown::is_markdown(file) && file.markdown_mode == crate::markdown::Mode::Live {
        return Err(label(
            lang,
            "请切换到 Markdown 源码或分栏视图。",
            "Switch to Markdown Source or Split view.",
        ));
    }
    if crate::multi_edit::active(file) {
        return Err(label(
            lang,
            "请使用普通文本选区或行号选区。",
            "Use a regular text or line selection.",
        ));
    }
    let range = crate::line_commands::selected_bytes(file, text);
    let (source, suffix) = if range.is_empty() {
        if file.editor_state.selection.is_some()
            || file.editor_state.cursor.is_some_and(|c| c.primary.index != c.secondary.index)
        {
            return Err(label(lang, "选区没有可用文本。", "The selection contains no text."));
        }
        (text, "")
    } else {
        (&text[range], label(lang, "（选区）", " (selection)"))
    };
    text_diff::validate(source).map_err(|_| limit(lang))?;
    Ok(Request {
        source: file.id,
        name: format!("{}{suffix}", file.name),
        left: source.to_owned(),
        deadline,
    })
}

impl LiteTextApp {
    pub(crate) fn compare_clipboard(&mut self, ctx: &egui::Context) {
        if self.clipboard_diff.waiting() || !self.text_diff.begin_clipboard() {
            return;
        }
        // Pin the exact source at click time, not at paste-delivery time.
        let deadline = ctx.input(|i| i.time) + TIMEOUT.as_secs_f64();
        match capture(self.active(), self.lang, deadline) {
            Err(error) => self.text_diff.clipboard_error(error),
            Ok(request) => {
                self.clipboard_diff.request = Some(request);
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ctx.request_repaint();
            }
        }
    }

    /// Run before shortcut dispatch and all editors. eframe can take more than
    /// one frame to deliver Paste, and sends nothing for an empty clipboard.
    pub(crate) fn poll_clipboard_diff(&mut self, ctx: &egui::Context) {
        let Some(request) = &self.clipboard_diff.request else {
            return;
        };
        let expired = ctx.input(|i| i.time >= request.deadline);
        let pasted = ctx.input_mut(|input| {
            let at = input.events.iter().position(|e| matches!(e, egui::Event::Paste(_)))?;
            let egui::Event::Paste(text) = input.events.remove(at) else {
                unreachable!()
            };
            Some(text)
        });
        if pasted.is_none() && !expired {
            // Also drain an outstanding reply after closing or switching tabs:
            // otherwise the synthetic paste would edit the new document.
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        let request = self.clipboard_diff.request.take().unwrap();
        if !self.text_diff.open || !self.text_diff.clipboard {
            return;
        }
        let lang = self.lang;
        if self.active_id != Some(request.source) {
            self.text_diff.clipboard_error(label(
                lang, "标签已切换，请重新比较。", "The active tab changed. Compare again.",
            ));
            return;
        }
        let Some(right) = pasted.filter(|s| !s.is_empty() && !expired) else {
            self.text_diff.clipboard_error(label(
                lang,
                "未读取到剪贴板文本，请复制文本后重试。",
                "No clipboard text received. Copy some text and try again.",
            ));
            return;
        };
        if text_diff::validate(&right).is_err() {
            self.text_diff.clipboard_error(limit(lang));
            return;
        }
        let right_name = label(lang, "剪贴板", "Clipboard").to_owned();
        if self.text_diff
            .start_owned(ctx, request.name, request.left, right_name, right)
            .is_err()
        {
            self.text_diff.clipboard_error(label(
                lang, "无法启动对比任务。", "Could not start the comparison worker.",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_diff_uses_unsaved_text_and_gutter_selection_but_not_empty_final_line() {
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("test\r\n中文🙂\r\n".to_owned());
        let input = |file: &LoadedFile| capture(Some(file), Lang::En, 1.0);
        assert_eq!(input(file).unwrap().left, "test\r\n中文🙂\r\n");
        file.editor_state.selection = Some((1, 1));
        assert_eq!(input(file).unwrap().left, "中文🙂\r\n");
        file.editor_state.selection = Some((2, 2));
        assert!(input(file).is_err());
        file.editor_state.selection = None;
        file.editor_state.caret_active = true;
        assert!(input(file).is_err());
        file.editor_state.caret_active = false;
        file.view = ViewMode::Hex;
        assert!(input(file).is_err());
    }
}
