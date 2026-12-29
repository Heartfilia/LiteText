//! Bounded, session-only undo for explicit tab closes. No document text is
//! written to preferences; restoring always allocates a fresh widget identity.
use crate::{LiteTextApp, LoadedFile, ViewMode, large_editor, markdown, recovery};
use eframe::egui::text::{CCursor, CCursorRange};
use std::{collections::VecDeque, ops::Range, path::PathBuf};

const MAX_TABS: usize = 20;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct State {
    entries: VecDeque<(Entry, usize)>,
    bytes: usize,
}

enum Entry {
    Snapshot(Box<LoadedFile>),
    Disk(PathBuf, DiskView),
}

/// No text, undo stack, line index or disk baseline survives a large tab close.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct DiskView {
    pub(crate) encoding: Option<recovery::Encoding>,
    view: ViewMode,
    language: Option<String>,
    markdown_mode: markdown::Mode,
    selection: Option<Range<usize>>,
    font_size: f32,
    wrap: bool,
    whitespace: bool,
    highlight_selection: bool,
    #[serde(default)]
    indent_guides: bool,
}

impl DiskView {
    pub(crate) fn capture(file: &LoadedFile) -> Self {
        let editor = &file.editor_state;
        Self {
            encoding: (!file.is_binary
                && file.encoding != recovery::Encoding::Lossy
                && (file.disk.unavailable.is_none() || file.encoding.is_legacy()))
            .then_some(file.encoding),
            view: file.view,
            language: file.language_override.clone(),
            markdown_mode: file.markdown_mode,
            selection: editor.pending_selection.clone().or_else(|| {
                editor
                    .cursor
                    .or_else(|| editor.large.tool_cursor())
                    .map(|c| c.secondary.index..c.primary.index)
            }),
            font_size: editor.font_size,
            wrap: editor.tools.wrap,
            whitespace: editor.tools.whitespace,
            highlight_selection: editor.tools.highlight_selection,
            indent_guides: editor.tools.indent_guides,
        }
    }

    /// Called on the loader thread, never on an existing working copy.
    pub(crate) fn restore(self, file: &mut LoadedFile) {
        let Some(text) = file.draft_text.as_deref() else {
            return;
        };
        file.view = self.view;
        file.language_override = self.language;
        file.markdown_mode = self.markdown_mode;
        let editor = &mut file.editor_state;
        editor.font_size = self.font_size;
        editor.tools.wrap = self.wrap;
        editor.tools.whitespace = self.whitespace;
        editor.tools.highlight_selection = self.highlight_selection;
        editor.tools.indent_guides = self.indent_guides;
        if let Some(range) = self.selection {
            let start = range.start.min(file.character_count);
            let end = range.end.min(file.character_count);
            editor.cursor = Some(CCursorRange::two(CCursor::new(start), CCursor::new(end)));
            editor.cursor_line = text.chars().take(end).filter(|&ch| ch == '\n').count();
            editor.pending_selection = Some(start..end);
        }
    }
}

fn memory_cost(file: &LoadedFile) -> usize {
    file.draft_text
        .as_ref()
        .map_or(0, String::len)
        .saturating_add(file.bytes.len())
        .saturating_add(file.saved_bytes.len())
}

impl LiteTextApp {
    pub(crate) fn remember_closed(&mut self, file: &LoadedFile) {
        // Inactive tabs restored at startup may not have an editor index yet.
        if file.disk.unavailable.is_some()
            || file.editor_state.large.active
            || (file.is_binary && file.bytes.len() >= large_editor::THRESHOLD)
            || file
                .draft_text
                .as_deref()
                .is_some_and(large_editor::needs_windowing)
        {
            if !file.path.as_os_str().is_empty() && !file.is_modified() {
                self.remember_disk_view(file.path.clone(), DiskView::capture(file));
            }
            return;
        }
        let cost = memory_cost(file);
        if cost > MAX_BYTES {
            return;
        }
        // Construct the snapshot without cloning undo histories, line caches
        // or image state merely to discard them immediately afterwards.
        let mut editor = crate::editor::EditorState {
            cursor: file.editor_state.cursor,
            cursor_line: file.editor_state.cursor_line,
            font_size: file.editor_state.font_size,
            line_ending: file.editor_state.line_ending,
            ..Default::default()
        };
        editor.tools.wrap = file.editor_state.tools.wrap;
        editor.tools.whitespace = file.editor_state.tools.whitespace;
        editor.tools.highlight_selection = file.editor_state.tools.highlight_selection;
        editor.tools.indent_guides = file.editor_state.tools.indent_guides;
        let snapshot = LoadedFile {
            pinned: false,
            id: file.id,
            path: file.path.clone(),
            name: file.name.clone(),
            bytes: file.bytes.clone(),
            is_binary: file.is_binary,
            view: file.view,
            language_override: file.language_override.clone(),
            draft_text: file.draft_text.clone(),
            editor_state: editor,
            encoding: file.encoding,
            saved_bytes: file.saved_bytes.clone(),
            character_count: file.character_count,
            saved_large_revision: None,
            bytes_dirty: file.bytes_dirty,
            hex_preview_error: file.hex_preview_error.clone(),
            content_revision: file.content_revision,
            saved_encoding: file.saved_encoding,
            source_path: file.source_path.clone(),
            disk: file.disk.clone(),
            line_ending: file.line_ending,
            markdown_mode: file.markdown_mode,
            markdown: Default::default(),
            scratch_path: None,
            mirror_proof: None,
            saved_generation: file.saved_generation,
        };
        self.push_closed(Entry::Snapshot(Box::new(snapshot)), cost);
    }

    pub(crate) fn remember_disk_view(&mut self, path: PathBuf, view: DiskView) {
        self.push_closed(Entry::Disk(path, view), 0);
    }

    fn push_closed(&mut self, entry: Entry, cost: usize) {
        self.recent_closed.entries.push_back((entry, cost));
        self.recent_closed.bytes = self.recent_closed.bytes.saturating_add(cost);
        while self.recent_closed.entries.len() > MAX_TABS || self.recent_closed.bytes > MAX_BYTES {
            if let Some((_, cost)) = self.recent_closed.entries.pop_front() {
                self.recent_closed.bytes -= cost;
            }
        }
    }

    pub(crate) fn can_reopen_closed(&self) -> bool {
        !self.recent_closed.entries.is_empty()
    }

    pub(crate) fn reopen_closed_tab(&mut self) {
        let Some((entry, cost)) = self.recent_closed.entries.pop_back() else {
            return;
        };
        self.recent_closed.bytes -= cost;
        let mut file = match entry {
            Entry::Snapshot(file) => *file,
            Entry::Disk(path, view) => return self.queue_reopen(path, view),
        };
        // Never replace an already open working copy of the same real file.
        // Preserve the recovered text as an independent temporary copy instead.
        if !file.path.as_os_str().is_empty()
            && self.files.iter().any(|open| {
                !open.path.as_os_str().is_empty()
                    && crate::linkage::resolved(&open.path) == crate::linkage::resolved(&file.path)
            })
        {
            file.source_path = Some(file.path.clone());
            file.path.clear();
        }
        if file.is_untitled() {
            file.name = format!(
                "{} {}",
                crate::tr(self.lang).untitled,
                self.next_untitled_number()
            );
        }
        file.id = self.next_file_id;
        self.next_file_id += 1;
        file.pinned = false;
        let id = file.id;
        if let Some(cursor) = file.editor_state.cursor {
            file.editor_state.pending_selection = Some(
                cursor.secondary.index.min(cursor.primary.index)
                    ..cursor.secondary.index.max(cursor.primary.index),
            );
        }
        if file.draft_text.is_some() {
            file.sync_draft();
        }
        self.files.push(file);
        self.active_id = Some(id);
        self.focus_editor = Some(id);
        self.reveal_tab = Some(id);
        self.selection = None;
        self.drag_anchor = None;
        self.inspector_popup = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reopen_preserves_working_copy_and_uses_new_identity() {
        let mut app = LiteTextApp::default();
        app.new_document();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().draft_text = Some("unsaved 中文".into());
        app.active_mut().unwrap().language_override = Some("JSON".into());
        app.close_tab(id);
        assert!(app.can_reopen_closed());
        app.reopen_closed_tab();
        assert_ne!(app.active_id, Some(id));
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("unsaved 中文")
        );
        assert_eq!(
            app.active().unwrap().language_override.as_deref(),
            Some("JSON")
        );
        assert!(!app.can_reopen_closed());
    }
    #[test]
    fn large_history_only_keeps_clean_local_metadata_even_before_editor_activation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.txt");
        let text = "x".repeat(large_editor::THRESHOLD);
        std::fs::write(&path, &text).unwrap();
        let mut app = LiteTextApp::default();
        app.open_paths_now(vec![path]);
        assert!(!app.active().unwrap().editor_state.large.active);
        app.close_tab(app.active_id.unwrap());
        assert!(matches!(
            app.recent_closed.entries.back(),
            Some((Entry::Disk(..), 0))
        ));
        assert_eq!(app.recent_closed.bytes, 0);

        app.new_document();
        app.active_mut().unwrap().draft_text = Some(text);
        app.close_tab(app.active_id.unwrap());
        assert_eq!(app.recent_closed.entries.len(), 1);
    }

    #[test]
    fn history_is_bounded_and_newest_first() {
        let mut app = LiteTextApp::default();
        for index in 0..25 {
            app.new_document();
            app.active_mut().unwrap().draft_text = Some(index.to_string());
            app.close_tab(app.active_id.unwrap());
        }
        assert_eq!(app.recent_closed.entries.len(), 20);
        app.reopen_closed_tab();
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("24"));
    }
}
