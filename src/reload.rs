//! Reload is a cancellable read transaction; only a current, stable result may publish.
use crate::{Lang, LiteTextApp, LoadedFile, background_io, linkage, recovery};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        mpsc,
    },
};

pub(crate) struct Task {
    id: u64,
    path: PathBuf,
    revision: (u64, u64, u64),
    confirm: bool,
    /// External changes use the same transaction, without a modal or focus request.
    background: bool,
    error: Option<String>,
    receiver: Option<mpsc::Receiver<std::io::Result<LoadedFile>>>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    phase: Arc<AtomicU8>,
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn revision(file: &LoadedFile) -> (u64, u64, u64) {
    (
        file.content_revision,
        file.editor_state.large.revision,
        file.saved_generation,
    )
}

/// Map each selection endpoint by logical line and Unicode column. Changed or
/// removed lines clamp safely; an untouched prefix keeps the exact caret.
fn relocated_cursor(old: &LoadedFile, new: &LoadedFile) -> Option<egui::text::CCursorRange> {
    let text = new.draft_text.as_deref()?;
    let old_text = old.draft_text.as_deref().unwrap_or_default();
    let position = |index: usize| {
        let (mut line, mut column) = (0usize, 0usize);
        for ch in old_text.chars().take(index) {
            if ch == '\n' {
                line += 1;
                column = 0;
            } else {
                column += 1;
            }
        }
        (line, column)
    };
    let locate = |line: usize, column: usize| {
        let mut start = 0;
        let mut lines = text.split_inclusive('\n').peekable();
        for _ in 0..line {
            match lines.peek() {
                Some(value) if value.ends_with('\n') => {
                    start += lines.next().unwrap().chars().count();
                }
                _ => break,
            }
        }
        let width = lines
            .next()
            .unwrap_or_default()
            .trim_end_matches(['\r', '\n'])
            .chars()
            .count();
        start + column.min(width)
    };
    let cursor = old
        .editor_state
        .cursor
        .or_else(|| old.editor_state.large.tool_cursor());
    let (secondary, primary) = cursor.map_or_else(
        || {
            let at = (old.editor_state.cursor_line, 0);
            (at, at)
        },
        |cursor| {
            (
                position(cursor.secondary.index),
                position(cursor.primary.index),
            )
        },
    );
    Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(locate(secondary.0, secondary.1)),
        egui::text::CCursor::new(locate(primary.0, primary.1)),
    ))
}

impl LiteTextApp {
    pub(crate) fn request_reload(&mut self, id: u64, confirmed: bool) {
        self.request_reload_mode(id, confirmed, false);
    }

    pub(crate) fn reload_blocks_ui(&self) -> bool {
        self.reload_task
            .as_ref()
            .is_some_and(|task| !task.background)
    }

    pub(crate) fn reload_in_progress(&self, id: u64) -> bool {
        self.reload_task.as_ref().is_some_and(|task| task.id == id)
    }

    pub(crate) fn request_external_reload(&mut self, id: u64, confirmed: bool) {
        self.request_reload_mode(id, confirmed, true);
    }

    fn request_reload_mode(&mut self, id: u64, confirmed: bool, background: bool) {
        if self.reload_task.is_some()
            || self.encoding_task.is_some()
            || self.pending_search.is_some()
            || self.pending_batch.is_some()
            || self.pending_save.is_some()
            || self.save_failure.is_some()
            || self.pending_close.is_some()
            || self.pending_window_close
            || self.restoring()
        {
            return;
        }
        let Some(file) = self.files.iter().find(|file| {
            file.id == id
                && (!file.editor_state.read_only || file.disk.unavailable.is_some())
                && !file.path.as_os_str().is_empty()
        }) else {
            return;
        };
        // An automatic request can never discard local edits or an explicit
        // keep choice; a notification's Reload button passes confirmed=true.
        if background && !confirmed && (file.has_unsaved_changes() || file.disk.retained) {
            return;
        }
        self.reload_task = Some(Task {
            id,
            path: file.path.clone(),
            revision: revision(file),
            confirm: file.has_unsaved_changes() && !confirmed,
            background,
            error: None,
            receiver: None,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(AtomicU64::new(0)),
            total: Arc::new(AtomicU64::new(0)),
            phase: Arc::new(AtomicU8::new(0)),
        });
        if self.reload_task.as_ref().is_some_and(|task| !task.confirm) {
            self.begin_reload();
        }
    }

    pub(crate) fn begin_reload(&mut self) {
        let Some(task) = &mut self.reload_task else {
            return;
        };
        if task.receiver.is_some() {
            return;
        }
        let Some(file) = self.files.iter().find(|file| {
            file.id == task.id && file.path == task.path && revision(file) == task.revision
        }) else {
            self.reload_task = None;
            return;
        };
        let mode = if file.disk.unavailable.is_some() {
            background_io::ReadMode::Restore(file.saved_encoding)
        } else {
            background_io::ReadMode::Open((!file.is_binary).then_some(file.saved_encoding))
        };
        let path = task.path.clone();
        let (cancel, progress, total, phase) = (
            task.cancel.clone(),
            task.progress.clone(),
            task.total.clone(),
            task.phase.clone(),
        );
        let (sender, receiver) = mpsc::channel();
        task.phase.store(0, Ordering::Relaxed);
        task.progress.store(0, Ordering::Relaxed);
        task.total.store(0, Ordering::Relaxed);
        std::thread::spawn(move || {
            let result = if matches!(
                mode,
                background_io::ReadMode::Open(Some(recovery::Encoding::Lossy))
            ) {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Unknown/lossy encoding: use Reopen with encoding to choose the correct encoding; working copy retained",
                ))
            } else {
                background_io::load_with_progress(&path, &cancel, &progress, &total, &phase, mode)
            };
            let _ = sender.send(result);
        });
        task.confirm = false;
        task.error = None;
        task.receiver = Some(receiver);
    }

    pub(crate) fn reload_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut task) = self.reload_task.take() else {
            return;
        };
        if crate::new_window::finished()
            || task.background && (self.encoding_task.is_some() || self.pending_save.is_some())
        {
            // A user-initiated encoding/save transaction has priority. Dropping
            // this task cancels its worker; pending disk state stays protected.
            return;
        }
        if let Some(receiver) = &task.receiver {
            match receiver.try_recv() {
                Ok(result) => {
                    if !self.files.iter().any(|file| {
                        file.id == task.id
                            && (!file.editor_state.read_only || file.disk.unavailable.is_some())
                            && file.path == task.path
                            && revision(file) == task.revision
                    }) {
                        return;
                    }
                    match result.and_then(|file| {
                        linkage::validate_loaded(&file)?;
                        if self.files.iter().any(|other| {
                            other.id != task.id
                                && (other.path == file.path
                                    || other.scratch_path.as_ref() == Some(&file.path))
                        }) {
                            return Err(std::io::Error::other(crate::tr(self.lang).target_open));
                        }
                        Ok(file)
                    }) {
                        Ok(mut loaded) => {
                            let file = self
                                .files
                                .iter_mut()
                                .find(|file| file.id == task.id)
                                .unwrap();
                            let cursor = relocated_cursor(file, &loaded);
                            loaded.id = file.id;
                            loaded.pinned = file.pinned;
                            if file.disk.unavailable.is_some() {
                                loaded.line_ending = file.line_ending;
                            }
                            // A reload replaces the working copy; the old edit
                            // mirror no longer describes this tab.
                            if let Some(mirror) = file.scratch_path.take() {
                                self.scratch.retire_reloaded(file.id, &mirror);
                            }
                            loaded.content_revision = file.content_revision + 1;
                            loaded.saved_generation = file.saved_generation + 1;
                            let mut tools = file.editor_state.tools.clone();
                            // Invalidate content-derived search and mark state, not
                            // query/replace/regex/wrap/whitespace/pen preferences.
                            tools.apply_edit(0..file.byte_len(), loaded.byte_len());
                            tools.marks.clear();
                            tools.bookmarks.clear();
                            tools.focus_find = None;
                            tools.pending_action = None;
                            tools.search_error = None;
                            tools.not_found = false;
                            loaded.editor_state.tools = tools;
                            loaded.editor_state.table_view = file.editor_state.table_view.take();
                            loaded.editor_state.no_pairs = file.editor_state.no_pairs;
                            loaded.editor_state.font_size = file.editor_state.font_size;
                            loaded.language_override = file.language_override.clone();
                            // Reload content, not the tab's Markdown presentation.
                            // Keep only view state: block/cell edit buffers and parsed
                            // ranges refer to the old content and must stay reset.
                            loaded.markdown_mode = file.markdown_mode;
                            loaded.markdown.split_offset = file.markdown.split_offset;
                            if !loaded.is_binary {
                                loaded.view = file.view;
                            }
                            if let Some(cursor) = cursor {
                                loaded.editor_state.cursor = Some(cursor);
                                loaded.editor_state.cursor_line = loaded
                                    .draft_text
                                    .as_deref()
                                    .unwrap_or_default()
                                    .chars()
                                    .take(cursor.primary.index)
                                    .filter(|ch| *ch == '\n')
                                    .count();
                                if task.background {
                                    // Seed the native/global cursor directly: pending_selection
                                    // intentionally reveals and scrolls to the caret.
                                    loaded.editor_state.large.set_tool_cursor(cursor);
                                } else {
                                    loaded.editor_state.pending_selection =
                                        Some(cursor.secondary.index..cursor.primary.index);
                                }
                            }
                            *file = loaded;
                            for name in ["draft_editor", "large_editor"] {
                                let id = egui::Id::new(name).with(file.id);
                                let mut state = if task.background {
                                    egui::TextEdit::load_state(ctx, id).unwrap_or_default()
                                } else {
                                    egui::text_edit::TextEditState::default()
                                };
                                state.clear_undoer();
                                // Large native coordinates are window-relative;
                                // its global cursor was installed above instead.
                                state.cursor.set_char_range(if name == "draft_editor" {
                                    cursor
                                } else {
                                    None
                                });
                                state.store(ctx, id);
                            }
                            if self.active_id == Some(file.id) {
                                self.selection = None;
                                self.drag_anchor = None;
                                self.inspector_popup = None;
                                if !task.background {
                                    self.focus_editor = Some(file.id);
                                }
                            }
                            self.backup_or_report();
                            ctx.request_repaint();
                            return;
                        }
                        Err(error) => {
                            self.diagnostic_event(
                                "ERROR",
                                "reload",
                                &format!(
                                    "Reload failed: tab_id={}; kind={:?}; os_code={:?}",
                                    task.id,
                                    error.kind(),
                                    error.raw_os_error()
                                ),
                            );
                            task.error =
                                Some(format!("{}: {error}", crate::tr(self.lang).reload_failed));
                            task.receiver = None;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.diagnostic_event(
                        "ERROR",
                        "reload",
                        "Reload worker disconnected; working copy retained",
                    );
                    task.error = Some(format!(
                        "{}: Reload worker stopped; working copy retained",
                        crate::tr(self.lang).reload_failed
                    ));
                    task.receiver = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if task.background {
            if let Some(error) = task.error.take() {
                if let Some(file) = self.files.iter_mut().find(|file| file.id == task.id) {
                    file.disk.reload_error = Some(error);
                    file.disk.notice_dismissed = false;
                    // A previously clean working copy now needs inline recovery.
                    // A path-only tab still has no content to snapshot.
                    if file.disk.unavailable.is_none() {
                        file.content_revision += 1;
                    }
                }
            } else {
                self.reload_task = Some(task);
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let mut retry = false;
        let mut cancel = false;
        egui::Window::new(if zh {
            "从磁盘重新加载"
        } else {
            "Reload from disk"
        })
        .id(egui::Id::new("reload_file"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
            ui.set_max_width(460.0);
            ui.add(egui::Label::new(task.path.to_string_lossy()).wrap());
            if let Some(error) = &task.error {
                ui.add(egui::Label::new(error).wrap().selectable(true));
            } else if task.confirm {
                ui.add(
                    egui::Label::new(if zh {
                        "重新加载会丢弃当前未保存改动、标记和撤销历史，是否继续？"
                    } else {
                        "Reload discards unsaved changes, marks and undo history. Continue?"
                    })
                    .wrap(),
                );
            } else {
                let phase = task.phase.load(Ordering::Relaxed);
                if phase == 0 {
                    let total = task.total.load(Ordering::Relaxed);
                    let done = task.progress.load(Ordering::Relaxed);
                    ui.add(
                        egui::ProgressBar::new(if total == 0 {
                            0.0
                        } else {
                            done as f32 / total as f32
                        })
                        .text(format!(
                            "{} / {}",
                            crate::format_size(done),
                            crate::format_size(total)
                        )),
                    );
                } else {
                    ui.spinner();
                    ui.label(if phase == 1 {
                        if zh { "正在解码" } else { "Decoding" }
                    } else if zh {
                        "正在建立索引"
                    } else {
                        "Indexing"
                    });
                }
            }
            ui.horizontal(|ui| {
                if task.receiver.is_none() {
                    retry = ui
                        .button(if task.error.is_some() {
                            if zh { "重新读取" } else { "Retry" }
                        } else if zh {
                            "确认重新加载"
                        } else {
                            "Reload"
                        })
                        .clicked();
                }
                cancel = ui.button(crate::tr(self.lang).cancel).clicked();
            });
        });
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if !cancel {
            let waiting = task.receiver.is_some();
            self.reload_task = Some(task);
            if retry {
                self.begin_reload();
            }
            if waiting || retry {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
        }
    }
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
