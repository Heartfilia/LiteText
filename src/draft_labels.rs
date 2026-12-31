//! Display-only hints for drafts. Never rename a cache file or a save target.
use crate::{Lang, LiteTextApp, LoadedFile};
use eframe::egui;

fn default_draft_name(name: &str) -> bool {
    ["未命名 ", "Untitled "].into_iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
    })
}

// Bound work even when a draft starts with megabytes of whitespace or a single
// enormous line. This is only a hint, not a second document renderer.
fn first_content_line(text: &str) -> Option<String> {
    let prefix: String = text.chars().take(4096).collect();
    let line = prefix
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut chars = line.chars().filter(|c| !c.is_control());
    let mut title: String = chars.by_ref().take(48).collect();
    if chars.next().is_some() {
        title.push('…');
    }
    (!title.is_empty()).then_some(title)
}

fn preview(text: &str) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(640).collect();
    let more_chars = chars.next().is_some();
    let mut lines = prefix.lines();
    let mut value = lines.by_ref().take(5).collect::<Vec<_>>().join("\n");
    if more_chars || lines.next().is_some() {
        value.push_str("\n…");
    }
    value
}

impl LiteTextApp {
    pub(crate) fn draft_display_title(&self, file: &LoadedFile) -> Option<String> {
        if !self.draft_first_line_titles || !file.is_untitled() || !default_draft_name(&file.name) {
            return None;
        }
        let title = first_content_line(file.draft_text.as_deref()?)?;
        // Retain the original draft number to distinguish identical first lines.
        Some(format!("{title} · {}", file.name))
    }

    pub(crate) fn tab_hover_ui(&self, ui: &mut egui::Ui, id: u64) {
        let Some(file) = self.files.iter().find(|file| file.id == id) else {
            return;
        };
        ui.set_max_width(420.0);
        ui.label(egui::RichText::new(self.tab_title(id)).strong());
        if !file.path.as_os_str().is_empty() {
            ui.label(file.path.display().to_string());
        } else if let Some(source) = &file.source_path {
            ui.label(source.display().to_string());
        } else {
            ui.label(crate::i18n::tr(self.lang).unsaved);
        }
        if let Some(path) = &file.scratch_path {
            ui.small(path.display().to_string());
        }
        if file.disk.auto_save_blocked {
            ui.separator();
            ui.label(if self.lang == Lang::ZhCn {
                if file.scratch_path.is_some() { "原文件无法覆盖保存；当前修改已保存为恢复副本，自动保存已暂停。" }
                else { "原文件无法覆盖保存；当前修改已保留在会话恢复记录中，自动保存已暂停。" }
            } else {
                if file.scratch_path.is_some() { "The original file could not be replaced. Current changes are saved as a recovery copy; auto-save is paused." }
                else { "The original file could not be replaced. Current changes are retained in session recovery; auto-save is paused." }
            });
        }
        if file.is_untitled() {
            let text = file.draft_text.as_deref().unwrap_or_default();
            ui.separator();
            let excerpt = preview(text);
            if excerpt.trim().is_empty() {
                ui.weak(if self.lang == Lang::ZhCn {
                    "空白草稿"
                } else {
                    "Empty draft"
                });
            } else {
                ui.label(egui::RichText::new(excerpt).monospace());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_first_line_is_display_only_and_manual_names_win() {
        let mut app = LiteTextApp::default();
        app.new_document();
        let id = app.active_id.unwrap();
        let original = app.active().unwrap().name.clone();
        app.active_mut().unwrap().draft_text = Some("\n  工作笔记 📝  \n正文".into());
        assert_eq!(app.tab_title(id), original);
        app.draft_first_line_titles = true;
        assert_eq!(app.tab_title(id), format!("工作笔记 📝 · {original}"));
        assert_eq!(app.active().unwrap().name, original);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("\n  工作笔记 📝  \n正文")
        );
        assert!(app.active().unwrap().path.as_os_str().is_empty());
        app.rename_draft_to(id, "手动标题").unwrap();
        assert_eq!(app.tab_title(id), "手动标题");
        app.active_mut().unwrap().path = "saved.txt".into();
        assert_eq!(app.tab_title(id), "手动标题");
    }
    #[test]
    fn empty_binary_saved_and_detached_documents_keep_their_names() {
        let mut app = LiteTextApp {
            draft_first_line_titles: true,
            ..Default::default()
        };
        app.new_document();
        let id = app.active_id.unwrap();
        let name = app.active().unwrap().name.clone();
        assert_eq!(app.tab_title(id), name);
        app.active_mut().unwrap().draft_text = None;
        assert_eq!(app.tab_title(id), name);
        app.active_mut().unwrap().draft_text = Some("标题".into());
        app.active_mut().unwrap().path = "saved.txt".into();
        assert_eq!(app.tab_title(id), name);
        app.active_mut().unwrap().path.clear();
        app.active_mut().unwrap().source_path = Some("saved.txt".into());
        assert!(app.draft_display_title(app.active().unwrap()).is_none());
    }

    #[test]
    fn hover_renders_draft_excerpt_but_not_saved_document_body() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp::default();
        app.new_document();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().draft_text = Some("草稿预览内容".into());
        for saved in [false, true] {
            if saved {
                app.active_mut().unwrap().path = "saved.txt".into();
            }
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.tab_hover_ui(ui, id));
            });
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            assert_eq!(labels.contains(&"草稿预览内容"), !saved);
        }
    }

    #[test]
    fn unicode_hints_are_bounded_and_preview_has_at_most_five_lines() {
        let title = first_content_line(&"文".repeat(1000)).unwrap();
        assert_eq!(title.chars().count(), 49);
        assert!(title.ends_with('…'));
        assert!(first_content_line(&" ".repeat(10000)).is_none());
        assert_eq!(preview("a\nb\nc\nd\ne\nf"), "a\nb\nc\nd\ne\n…");
        assert_eq!(preview("a\nb"), "a\nb");
        assert!(preview(&"文".repeat(2000)).chars().count() <= 642);
    }
}
