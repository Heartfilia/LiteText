//! Workers can only stage a private file. Only the owning window may publish it.
use crate::{Lang, LiteTextApp, LoadedFile, changes, egui, linkage, local_history, recovery};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

const THRESHOLD: usize = 4 * 1024 * 1024;

pub(crate) fn needed(file: &LoadedFile) -> bool {
    file.draft_text
        .as_ref()
        .is_some_and(|text| text.len().max(file.saved_bytes.len()) >= THRESHOLD)
}

pub(crate) enum Intent<'a> {
    Manual,
    Idle,
    Commit(Option<&'a [u8]>),
}

#[derive(Default)]
pub(crate) struct Queue {
    requests: std::collections::VecDeque<Request>,
    pub(crate) close_requested: bool,
    pub(crate) closing: Option<CloseBatch>,
}

pub(crate) struct CloseBatch {
    id: u64,
    generation: u64,
    remaining: Vec<(u64, u64, u64)>,
}

struct Request {
    id: u64,
    path: PathBuf,
    target: PathBuf,
    revision: (u64, u64, u64, recovery::Encoding),
}

pub(crate) struct Task {
    id: u64,
    path: PathBuf,
    pub(crate) target: PathBuf,
    version: (u64, u64, u64, recovery::Encoding),
    capture: Option<local_history::Capture>,
    idle: bool,
    large_editor: bool,
    receiver: mpsc::Receiver<io::Result<Outcome>>,
}

fn version(file: &LoadedFile) -> (u64, u64, u64, recovery::Encoding) {
    (
        file.content_revision,
        file.editor_state.large.revision,
        file.saved_generation,
        file.encoding,
    )
}

enum Outcome {
    Conflict(Vec<u8>),
    Ready(Staged),
}

struct Staged {
    temp: tempfile::NamedTempFile,
    destination: PathBuf,
    // Keep the exact baseline approved for this request, including Save As.
    // Ordinary saves share the existing immutable buffer with the editor.
    checked: Option<(linkage::ReadStamp, bytes::Bytes)>,
    bytes: bytes::Bytes,
    baseline: Vec<u64>,
}

fn changed() -> io::Error {
    io::Error::other("保存期间目标文件已变化 / Target changed while saving")
}

#[test]
fn replacement_after_worker_finishes_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("late.txt");
    fs::write(&target, "base").unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![target.clone()]);
    let file = app.active_mut().unwrap();
    file.draft_text = Some("ours".into());
    file.sync_draft();
    let Outcome::Ready(staged) = stage(
        linkage::resolved(&target),
        file.draft_text.clone().unwrap(),
        file.encoding,
        Some(file.saved_bytes.clone()),
        false,
        false,
    )
    .unwrap() else {
        panic!("unchanged original must be staged");
    };
    recovery::atomic_write(&target, b"late").unwrap();
    assert!(staged.publish(file, &target).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"late");
    assert!(file.has_unsaved_changes());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

fn stage(
    destination: PathBuf,
    text: String,
    encoding: recovery::Encoding,
    expected: Option<bytes::Bytes>,
    unverified: bool,
    allow_conflict: bool,
) -> io::Result<Outcome> {
    // Do not even write a temporary copy into a Save As directory until
    // the user has approved an existing target. Never recreate a missing
    // document's parent while checking its association.
    match fs::metadata(&destination) {
        Ok(_) if unverified || expected.is_none() => {
            if !allow_conflict {
                return Err(changed());
            }
            return Ok(Outcome::Conflict(fs::read(&destination)?));
        }
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound && expected.is_none() => {}
        Err(err) => return Err(err),
    }
    // Detect conflicts after staging. A second check at publication covers
    // changes while this result is queued for the owning window.
    let baseline = changes::lines(&text);
    let bytes = if encoding == recovery::Encoding::Utf8 {
        text.into_bytes()
    } else {
        encoding.encode(&text)?
    };
    let temp = recovery::stage_output(&destination, |w| w.write_all(&bytes))?;
    let checked = match linkage::ReadStamp::path(&destination) {
        Ok(stamp) => {
            let matches = match expected.as_deref() {
                Some(bytes) => linkage::matches_bytes(&destination, bytes)?,
                None => false,
            };
            if !matches && !allow_conflict {
                return Err(changed());
            }
            // Only a real conflict needs an owned snapshot for confirmation.
            let conflict = (!matches).then(|| fs::read(&destination)).transpose()?;
            if linkage::ReadStamp::path(&destination)? != stamp {
                return Err(changed());
            }
            if let Some(current) = conflict {
                return Ok(Outcome::Conflict(current));
            }
            Some((stamp, expected.ok_or_else(changed)?))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && expected.is_none() => None,
        Err(e) => return Err(e),
    };
    Ok(Outcome::Ready(Staged {
        temp,
        destination,
        checked,
        bytes: bytes.into(),
        baseline,
    }))
}

impl Staged {
    fn publish(self, file: &mut LoadedFile, target: &Path) -> io::Result<()> {
        if linkage::resolved(target) != self.destination {
            return Err(changed());
        }
        if let Some((stamp, expected)) = self.checked {
            let permissions = fs::metadata(&self.destination)?.permissions();
            if permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "File is read-only",
                ));
            }
            self.temp.as_file().set_permissions(permissions)?;
            if linkage::ReadStamp::path(&self.destination)? != stamp
                || !linkage::matches_bytes(&self.destination, &expected)?
                || linkage::ReadStamp::path(&self.destination)? != stamp
                || linkage::resolved(target) != self.destination
            {
                return Err(changed());
            }
            self.temp.persist(&self.destination).map_err(|e| e.error)?;
        } else {
            self.temp
                .persist_noclobber(&self.destination)
                .map_err(|e| e.error)?;
        }
        recovery::mark_saved(file, self.destination, self.bytes);
        file.editor_state.changes = changes::Changes {
            marked: vec![false; self.baseline.len()],
            baseline: Some(self.baseline),
            // The viewport editor has its own undo revision. The next edit
            // can otherwise match content_revision and skip the gutter update.
            revision: Some(if file.editor_state.large.active {
                file.editor_state.large.revision
            } else {
                file.content_revision
            }),
        };
        Ok(())
    }
}

#[test]
fn first_edit_after_staged_save_refreshes_large_line_marks() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("marks.log");
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    let text = "row\n".repeat(crate::large_editor::THRESHOLD / 4);
    file.editor_state.large.prepare_loaded(&text);
    file.draft_text = Some(text.clone());
    file.content_revision = 0;
    let Outcome::Ready(staged) = stage(
        linkage::resolved(&target),
        text,
        file.encoding,
        None,
        false,
        false,
    )
    .unwrap() else {
        panic!("new output should be ready")
    };
    staged.publish(file, &target).unwrap();
    let large = &mut file.editor_state.large;
    large.external_replace(file.draft_text.as_mut().unwrap(), 4..4, "中".into());
    assert_eq!(file.content_revision, large.revision);
    file.editor_state
        .changes
        .update(large.line_fingerprints(), large.revision);
    assert!(file.editor_state.changes.is_marked(1));
    assert!(!file.editor_state.changes.is_marked(0));
    assert!(large.undo(file.draft_text.as_mut().unwrap(), false));
    file.editor_state
        .changes
        .update(large.line_fingerprints(), large.revision);
    assert!(!file.editor_state.changes.is_marked(1));
}

#[test]
fn same_size_in_place_edit_with_restored_mtime_cancels_publication() {
    for save_as in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.log");
        let target = if save_as {
            dir.path().join("copy.log")
        } else {
            source.clone()
        };
        fs::write(&source, b"base").unwrap();
        let mut app = LiteTextApp::default();
        app.open_paths(vec![source.clone()]);
        let file = app.active_mut().unwrap();
        file.draft_text = Some("x".repeat(THRESHOLD));
        file.sync_draft();
        let expected = if save_as {
            fs::write(&target, b"copy").unwrap();
            bytes::Bytes::from_static(b"copy")
        } else {
            file.saved_bytes.clone()
        };
        let Outcome::Ready(staged) = stage(
            linkage::resolved(&target),
            file.draft_text.clone().unwrap(),
            file.encoding,
            Some(expected),
            false,
            false,
        )
        .unwrap() else {
            panic!("initial baseline matches")
        };
        let time = fs::metadata(&target).unwrap().modified().unwrap();
        fs::write(&target, b"late").unwrap();
        fs::File::options()
            .write(true)
            .open(&target)
            .unwrap()
            .set_modified(time)
            .unwrap();
        assert!(staged.publish(file, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"late");
        assert!(file.has_unsaved_changes());
        assert_eq!(file.path, linkage::resolved(&source));
        assert_eq!(file.saved_generation, 0);
    }
}

impl LiteTextApp {
    pub(crate) fn saves_busy(&self) -> bool {
        self.large_save.is_some() || !self.saves.requests.is_empty()
    }

    pub(crate) fn save_before_close(&mut self, ids: &[u64]) -> bool {
        for (index, &id) in ids.iter().enumerate() {
            let Some(file) = self.files.iter().find(|f| f.id == id) else {
                return false;
            };
            let generation = file.saved_generation;
            if !self.save_file(id) {
                if self.large_save.is_some()
                    || self.pending_save.is_some()
                    || self.save_failure.is_some()
                {
                    let remaining = self
                        .files
                        .iter()
                        .filter(|f| ids[index + 1..].contains(&f.id))
                        .map(|f| (f.id, f.content_revision, f.editor_state.large.revision))
                        .collect();
                    self.saves.closing = Some(CloseBatch {
                        id,
                        generation,
                        remaining,
                    });
                }
                return false;
            }
        }
        true
    }

    pub(crate) fn resume_close_saves(&mut self, ctx: &egui::Context) {
        if self.saves_busy() || self.pending_save.is_some() || self.save_failure.is_some() {
            return;
        }
        let Some(CloseBatch {
            id,
            generation,
            remaining,
        }) = self.saves.closing.take()
        else {
            return;
        };
        // Cancel, failed retry, and new input all require a fresh decision.
        if !self
            .files
            .iter()
            .any(|f| f.id == id && f.saved_generation != generation && !f.has_unsaved_changes())
        {
            return;
        }
        let ids = if self.pending_window_close {
            self.unprotected_ids()
        } else if let Some(action) = &self.pending_close {
            let closing = self.closing_ids(action);
            self.files
                .iter()
                .filter(|f| closing.contains(&f.id) && f.has_unsaved_changes())
                .map(|f| f.id)
                .collect()
        } else {
            return;
        };
        if self.files.iter().filter(|f| ids.contains(&f.id)).any(|f| {
            !remaining.contains(&(f.id, f.content_revision, f.editor_state.large.revision))
        }) {
            return;
        }
        if self.pending_window_close {
            self.resolve_window_close(ctx, 1);
        } else if self.save_before_close(&ids)
            && let Some(action) = self.pending_close.take()
        {
            self.apply_tab_action(action);
        }
    }

    pub(crate) fn queue_repeat_save(&mut self, id: u64) -> bool {
        let Some(task) = self.large_save.as_ref().filter(|t| t.id == id) else {
            return false;
        };
        let target = task.target.clone();
        self.enqueue_save(id, &target);
        true
    }

    fn enqueue_save(&mut self, id: u64, target: &Path) {
        let Some(file) = self.files.iter().find(|f| f.id == id) else {
            return;
        };
        let revision = version(file);
        if self.large_save.as_ref().is_some_and(|t| {
            t.id == id && !t.idle && t.target == target && t.version == version(file)
        }) {
            return;
        }
        self.saves
            .requests
            .retain(|r| r.id != id || r.target != target);
        self.saves.requests.push_back(Request {
            id,
            path: file.path.clone(),
            target: target.into(),
            revision,
        });
    }

    fn advance_saves(&mut self, ctx: &egui::Context) {
        if self.large_save.is_some() || self.pending_save.is_some() || self.save_failure.is_some() {
            return;
        }
        while let Some(request) = self.saves.requests.pop_front() {
            let Some(file) = self.files.iter().find(|f| f.id == request.id) else {
                continue;
            };
            if file.path != request.path
                || version(file) != request.revision
                || self.reload_in_progress(request.id)
                || self.encoding_task.is_some()
                || self.editing_table_cell(request.id)
                || file.editor_state.composing
                || self.data_tools.following(request.id)
            {
                self.io_error = Some(
                    "排队期间文档已变化，请重新保存 / Document changed while queued. Save again."
                        .into(),
                );
                self.saves.close_requested = false;
                continue;
            }
            if !self.request_save_to(request.id, request.target) {
                if self.large_save.is_none() {
                    self.saves.close_requested = false;
                }
                return;
            }
        }
        self.resume_close_saves(ctx);
        if !self.saves_busy() && std::mem::take(&mut self.saves.close_requested) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// True means the request was handled here. Callers must keep the tab open
    /// until the saved generation actually advances.
    pub(crate) fn start_large_save(&mut self, id: u64, target: &Path, intent: Intent<'_>) -> bool {
        if self.large_save.is_some() {
            if !matches!(intent, Intent::Idle) {
                self.enqueue_save(id, target);
            }
            return true;
        }
        let Some(file) = self.files.iter().find(|f| f.id == id && needed(f)) else {
            return false;
        };
        let idle = matches!(intent, Intent::Idle);
        if self.output_blocked(target, Some(id), idle) {
            if idle {
                return true;
            }
            self.report_save_failure(
                id,
                target.into(),
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    crate::tr(self.lang).target_open,
                ),
            );
            return true;
        }
        let destination = linkage::resolved(target);
        let same =
            !file.path.as_os_str().is_empty() && linkage::resolved(&file.path) == destination;
        let approved = if let Intent::Commit(expected) = intent {
            expected
        } else {
            None
        };
        let unverified = same && file.disk.unverified && approved.is_none();
        let expected = if let Some(bytes) = approved {
            Some(bytes::Bytes::copy_from_slice(bytes))
        } else if same {
            Some(file.saved_bytes.clone())
        } else {
            None
        };
        let text = file.draft_text.clone().unwrap();
        let encoding = file.encoding;
        let allow_conflict = !matches!(intent, Intent::Commit(_));
        let (tx, receiver) = mpsc::channel();
        let job = std::thread::Builder::new()
            .name("document-save".into())
            .spawn(move || {
                let _ = tx.send(stage(
                    destination,
                    text,
                    encoding,
                    expected,
                    unverified,
                    allow_conflict,
                ));
            });
        if let Err(e) = job {
            self.report_save_failure(id, target.into(), e);
        } else {
            self.large_save = Some(Task {
                id,
                path: file.path.clone(),
                target: target.into(),
                version: version(file),
                capture: local_history::Capture::before(
                    &self.history_settings,
                    file,
                    target,
                    approved,
                ),
                idle,
                large_editor: file.editor_state.large.active,
                receiver,
            });
        }
        true
    }

    pub(crate) fn poll_large_save(&mut self, ctx: &egui::Context) {
        let Some(task) = self.large_save.take() else {
            self.advance_saves(ctx);
            return;
        };
        let result = match task.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                self.large_save = Some(task);
                return;
            }
            Err(_) => Err(io::Error::other("Save worker stopped")),
        };
        let Task {
            id,
            target,
            path,
            idle,
            capture,
            large_editor,
            ..
        } = task;
        let Some(index) = self.files.iter().position(|f| f.id == id) else {
            return;
        };
        let file = &self.files[index];
        // A user save commits the requested snapshot. Subsequent keystrokes
        // have a separate undo revision and must remain dirty and editable.
        let newer = !idle
            && large_editor
            && file.editor_state.large.active
            && task.version.0 == file.content_revision
            && task.version.1 != file.editor_state.large.revision
            && task.version.2 == file.saved_generation
            && task.version.3 == file.encoding
            && file.has_unsaved_changes()
            && matches!(result, Ok(Outcome::Ready(_)));
        if file.path != path
            || (!newer && task.version != version(file))
            || file.editor_state.read_only
            || self.reload_in_progress(id)
            || self.data_tools.following(id)
            || self.editing_table_cell(id)
            || self.encoding_task.is_some()
            || file.editor_state.composing
            || (idle
                && (self.auto_save_seconds == 0
                    || (self.active_id == Some(id) && crate::shortcuts::ime_busy(ctx))
                    || self.pending_window_close
                    || ctx.input(|input| input.viewport().close_requested())
                    || file.disk.pending.is_some()
                    || self.pending_close.is_some()))
        {
            self.saves.close_requested = false;
            if !idle {
                self.io_error = Some(
                    if self.lang == Lang::ZhCn {
                        "保存期间文档已变化，磁盘未写入。请重新保存。"
                    } else {
                        "Document changed during save. Disk was left unchanged. Please save again."
                    }
                    .into(),
                );
            }
            return;
        }
        if self.output_blocked(&target, Some(id), idle) {
            self.saves.close_requested = false;
            if idle {
                return;
            }
            self.report_save_failure(
                id,
                target,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    crate::tr(self.lang).target_open,
                ),
            );
            return;
        }
        let file = &mut self.files[index];
        let before = version(file);
        let result = match result {
            Ok(Outcome::Conflict(expected)) => {
                self.saves.close_requested = false;
                if !path.as_os_str().is_empty()
                    && linkage::resolved(&path) == linkage::resolved(&target)
                {
                    file.disk.pending = Some(linkage::External::Changed);
                    file.content_revision += 1;
                    if !idle {
                        linkage::retain(file);
                    }
                }
                if !idle {
                    self.pending_save = Some(linkage::PendingSave {
                        id,
                        target,
                        expected,
                    });
                }
                return;
            }
            Ok(Outcome::Ready(staged)) => staged.publish(file, &target),
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            self.saves.close_requested = false;
            self.report_save_failure(id, target, error);
            return;
        }
        if newer {
            file.saved_large_revision = Some(task.version.1);
            file.bytes = Default::default();
            file.bytes_dirty = true;
            file.editor_state.changes.revision = None;
            self.saves.close_requested = false;
        }
        // Only a successful write to this tab may advance a queued request.
        // An edit or reload on another tab must never be mistaken for a save.
        for request in &mut self.saves.requests {
            if request.id == id && request.path == path && request.revision == before {
                request.path.clone_from(&file.path);
                request.revision = version(file);
            }
        }
        self.after_save(id, capture);
        self.advance_saves(ctx);
    }

    pub(crate) fn large_save_notice(&self, ctx: &egui::Context) {
        if !self.saves_busy() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(25));
        egui::Area::new(egui::Id::new("saving_document"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, [0., -44.])
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(if self.lang == Lang::ZhCn {
                        "正在保存…"
                    } else {
                        "Saving…"
                    });
                });
            });
    }
}
