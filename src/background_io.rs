//! Cancellable file reads and version-checked, staged periodic recovery.
use crate::recent_closed::DiskView;
use crate::{LiteTextApp, LoadedFile, RecoveryKey, ViewMode, editor, i18n::tr, linkage, recovery};
use eframe::egui;
use std::{
    collections::VecDeque,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        mpsc,
    },
};

type RestoredSession = io::Result<Restored>;

/// Session tabs plus the untitled drafts mirrored in the scratch directory.
pub(crate) struct Restored {
    deferred: recovery::Deferred,
    pub(crate) warnings: Vec<String>,
    pub(crate) imports: crate::scratch::Imports,
    pub(crate) rewrites: crate::scratch::PendingRewrites,
    pub(crate) leases: std::collections::HashMap<PathBuf, std::fs::File>,
    pub(crate) files: Vec<LoadedFile>,
    pub(crate) active: Option<u64>,
    pub(crate) scratch_active: Option<String>,
    /// Pin flag and language choice for drafts whose content lives in the
    /// scratch directory.
    pub(crate) scratch_meta: Vec<recovery::ScratchMeta>,
    pub(crate) drafts: Vec<crate::scratch::Draft>,
}

#[derive(Default)]
pub(crate) struct State {
    queue: VecDeque<(PathBuf, Option<DiskView>)>,
    opening: Option<Opening>,
    failed_views: std::collections::HashMap<PathBuf, DiskView>,
    pub(crate) recovery: Option<Recovering>,
    capturing: Option<Capturing>,
    disk: Option<mpsc::Receiver<Vec<DiskResult>>>,
    force_disk_recheck: bool,
    restoring: Option<mpsc::Receiver<RestoredSession>>,
    queued_total: usize,
    completed: usize,
    focus_owner: Option<u64>,
    allow_focus: bool,
}

struct DiskResult {
    id: u64,
    path: PathBuf,
    revision: (u64, u64, u64),
    stamp: Option<(u64, std::time::SystemTime)>,
    external: Option<linkage::External>,
}

struct Opening {
    path: PathBuf,
    view: Option<DiskView>,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    receiver: mpsc::Receiver<io::Result<LoadedFile>>,
    active_at_start: Option<u64>,
    phase: Arc<AtomicU8>,
    activate: bool,
}

pub(crate) struct Recovering {
    path: PathBuf,
    key: RecoveryKey,
    stamp: Option<(u64, std::time::SystemTime)>,
    receiver: mpsc::Receiver<io::Result<tempfile::NamedTempFile>>,
}

struct Capturing {
    path: PathBuf,
    key: RecoveryKey,
    stamp: Option<(u64, std::time::SystemTime)>,
    capture: recovery::Capture,
}

fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

pub(crate) enum ReadMode {
    Open(Option<recovery::Encoding>),
    Restore(recovery::Encoding),
}

pub(crate) fn load_with_encoding(
    path: &Path,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    total: &AtomicU64,
    explicit: Option<recovery::Encoding>,
) -> io::Result<LoadedFile> {
    load_with_progress(
        path,
        cancel,
        progress,
        total,
        &AtomicU8::new(0),
        ReadMode::Open(explicit),
    )
}

pub(crate) fn load_with_progress(
    path: &Path,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    total: &AtomicU64,
    phase: &AtomicU8,
    mode: ReadMode,
) -> io::Result<LoadedFile> {
    load_inner(path, cancel, progress, total, phase, mode, || {})
}

fn load_inner(
    path: &Path,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    total: &AtomicU64,
    phase: &AtomicU8,
    mode: ReadMode,
    after_read: impl FnOnce(),
) -> io::Result<LoadedFile> {
    let _timing = crate::timing::phase("open.read_decode_index");
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Not a regular file",
        ));
    }
    let mut source = std::fs::File::open(path)?;
    let metadata = source.metadata()?;
    let before = linkage::ReadStamp::file(&source)?;
    if linkage::ReadStamp::path(path)? != before {
        return Err(linkage::changed_during_load());
    }
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Not a regular file",
        ));
    }
    total.store(metadata.len(), Ordering::Relaxed);
    let mut bytes = Vec::new();
    let mut chunk = vec![0; 256 * 1024];
    let read_timing = crate::timing::phase("open.read");
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Loading cancelled",
            ));
        }
        let count = source.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        progress.store(bytes.len() as u64, Ordering::Relaxed);
    }
    drop(read_timing);
    after_read();
    if linkage::ReadStamp::file(&source)? != before
        || linkage::ReadStamp::path(path).ok().as_ref() != Some(&before)
        || bytes.len() as u64 != metadata.len()
    {
        return Err(linkage::changed_during_load());
    }
    phase.store(1, Ordering::Relaxed);
    let decode_timing = crate::timing::phase("open.decode");
    let (binary, encoding, text) = match mode {
        ReadMode::Open(Some(encoding)) => (false, encoding, encoding.decode_explicit(&bytes)?),
        ReadMode::Open(None) => recovery::Encoding::default().decode_restored(&bytes),
        ReadMode::Restore(encoding) => encoding.decode_restored(&bytes),
    };
    drop(decode_timing);
    phase.store(2, Ordering::Relaxed);
    let _index_timing = crate::timing::phase("open.index_baseline");
    let mut editor_state = editor::EditorState::default();
    let (character_count, newlines) = if crate::large_editor::needs_windowing(&text) {
        let mut large =
            crate::large_editor::State::for_open(&text, || cancel.load(Ordering::Relaxed))
                .ok_or_else(|| io::Error::new(io::ErrorKind::Interrupted, "Loading cancelled"))?;
        large.set_encoding(&text, encoding);
        let counts = (large.characters, large.newlines);
        editor_state.large = large;
        counts
    } else {
        (text.chars().count(), crate::line_endings::Counts::of(&text))
    };
    let bytes = bytes::Bytes::from(bytes);
    let mut file = LoadedFile {
        pinned: false,
        id: 0,
        path: linkage::resolved(path),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        saved_bytes: bytes.clone(),
        bytes,
        is_binary: binary,
        view: if binary {
            ViewMode::Hex
        } else {
            ViewMode::Text
        },
        language_override: None,
        character_count,
        line_ending: newlines.preferred(Default::default()),
        draft_text: (!binary).then_some(text),
        saved_large_revision: editor_state.large.active.then_some(0),
        editor_state,
        encoding,
        saved_encoding: encoding,
        bytes_dirty: false,
        hex_preview_error: None,
        content_revision: 0,
        source_path: None,
        markdown_mode: crate::markdown::Mode::Source,
        markdown: crate::markdown::State::default(),
        scratch_path: None,
        mirror_proof: None,
        saved_generation: 0,
        disk: linkage::DiskState {
            checked: false,
            stamp: stamp(path),
            pending: None,
            loaded: Some(before),
            ..Default::default()
        },
    };
    file.prepare_loaded_changes();
    linkage::validate_loaded(&file)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Loading cancelled",
        ));
    }
    Ok(file)
}

impl LiteTextApp {
    pub(crate) fn restoring(&self) -> bool {
        self.background_io.restoring.is_some()
    }

    #[cfg(test)]
    pub(crate) fn start_restore(&mut self, path: PathBuf, scratch_root: Option<PathBuf>) {
        self.start_restore_with_wake(path, scratch_root, None);
    }

    pub(crate) fn start_restore_with_wake(
        &mut self,
        path: PathBuf,
        scratch_root: Option<PathBuf>,
        wake: Option<egui::Context>,
    ) {
        let (sender, receiver) = mpsc::channel();
        let lang = self.lang;
        std::thread::spawn(move || {
            let _timing = crate::timing::phase("restore.load_decode_index");
            let loaded = {
                let _t = crate::timing::phase("restore.read_json");
                crate::new_window::load_claim(&path)
            };
            let result = loaded.and_then(|session| {
                let mut warnings = Vec::new();
                let mut index = crate::scratch::DraftIndex::new(scratch_root.as_deref());
                let (active, scratch_active, scratch_meta, mut files, mut leases) = match session {
                    Some(session) => {
                        let active = session.active_id;
                        let scratch_active = session.scratch_active().map(str::to_owned);
                        let scratch_meta = session.scratch_meta();
                        let files = {
                            let _t = crate::timing::phase("restore.build_files");
                            session.restore_claimed(&mut warnings, &mut index, lang)?
                        };
                        (active, scratch_active, scratch_meta, files.0, files.1)
                    }
                    None => (None, None, Vec::new(), Vec::new(), Default::default()),
                };
                recovery::preserve_unresolved(&path, &mut warnings, lang);
                if !index.deferred.is_empty() {
                    warnings.push(match (lang == crate::Lang::ZhCn, index.directory_busy) {
                        (true, true) => "草稿目录忙，已保留未恢复的记录。请稍后重启。",
                        (false, true) => "Draft directory busy. Unrestored records were retained. Restart later to retry.",
                        (true, false) => "部分恢复文件仍被占用，已保留记录。请在其他窗口退出后重新启动。",
                        (false, false) => "Some recovery files are busy. Their records were retained. Restart after closing other windows.",
                    }.into());
                }
                let mut drafts = index.scan();
                index.reconcile(&mut files, active, &mut leases, &mut drafts, warnings.is_empty());
                {
                    let _t = crate::timing::phase("restore.index_files");
                    // Only the tab that will be drawn needs its large-buffer
                    // index and line baseline now. Indexing every inactive
                    // tab made restore wait on hundreds of kilobytes of text
                    // that nobody is looking at; activation prepares it on
                    // demand in `draft_editor`.
                    let visible = active
                        .filter(|id| files.iter().any(|file| file.id == *id))
                        .or_else(|| files.first().map(|file| file.id));
                    for file in &mut files {
                        if visible != Some(file.id) {
                            continue;
                        }
                        let modified = file.is_modified();
                        if let Some(text) = &file.draft_text
                            && crate::large_editor::needs_windowing(text)
                        {
                            file.editor_state.large.prepare_loaded(text);
                            file.editor_state.large.set_encoding(text, file.encoding);
                            file.saved_large_revision = (!modified).then_some(0);
                        }
                        if !modified && file.shares_saved_bytes() {
                            file.prepare_loaded_changes();
                        } else {
                            file.prepare_changes();
                        }
                    }
                }
                Ok(Restored {
                    deferred: index.deferred,
                    warnings,
                    imports: index.imports,
                    rewrites: index.rewrites,
                    files,
                    active,
                    scratch_active,
                    scratch_meta,
                    drafts,
                    leases,
                })
            });
            if sender.send(result).is_ok()
                && let Some(ctx) = wake
            {
                ctx.request_repaint();
            }
        });
        self.background_io.restoring = Some(receiver);
    }

    pub(crate) fn apply_restored(&mut self, result: RestoredSession) {
        let handoff = self.update_restore.take();
        match result {
            Ok(restored) => {
                self.scratch.leases = restored.leases;
                self.scratch.imports = restored.imports;
                self.scratch.rewrites = restored.rewrites;
                self.scratch.deferred = restored.deferred;
                self.files = restored.files;
                self.next_file_id = self.files.iter().map(|file| file.id).max().unwrap_or(0)
                    .max(self.scratch.deferred.max_id()) + 1;
                self.add_scratch_drafts(restored.drafts);
                self.restore_scratch_meta(&restored.scratch_meta);
                // Restored tabs keep the Markdown view recorded with them;
                // only newly opened files follow the global last-used mode.
                let active = restored
                    .active
                    .filter(|id| self.files.iter().any(|file| file.id == *id))
                    .or_else(|| {
                        restored.scratch_active.and_then(|name| {
                            self.files
                                .iter()
                                .find(|file| {
                                    file.scratch_path
                                        .as_ref()
                                        .and_then(|path| path.file_name())
                                        .is_some_and(|file_name| {
                                            file_name.to_string_lossy() == name
                                        })
                                })
                                .map(|file| file.id)
                        })
                    });
                self.active_id = active.or_else(|| self.files.first().map(|file| file.id));
                if handoff.is_none() {
                    self.remember_recovered_versions();
                }
                if handoff.is_some() || !restored.warnings.is_empty() {
                    self.recovery_versions.clear();
                }
                self.recovery_versions
                    .retain(|id, _| !self.scratch.imports.contains(*id));
                self.last_recovery = Some(std::time::Instant::now());
                self.scratch_maintenance();
                if !restored.warnings.is_empty() {
                    self.updater.restored_snapshot = None;
                    self.io_error = Some(format!(
                        "{}:\n{}",
                        tr(self.lang).recovery_review,
                        restored.warnings.join("\n")
                    ));
                }
            }
            Err(error) => {
                self.updater.restored_snapshot = None;
                self.updater.restore_failed();
                // An unreadable handoff must not acknowledge this candidate.
                self.update_restore = handoff;
                self.io_error = Some(format!("{}: {error}", tr(self.lang).recovery_failed));
                if self.updater.candidate_failed() {
                    // The original process must recover the untouched workspace.
                    return;
                }
                // A damaged session must not hide drafts that are safely on disk.
                self.open_scratch_files();
                self.active_id = self
                    .active_id
                    .or_else(|| self.files.first().map(|file| file.id));
                self.scratch_maintenance();
            }
        }
        // An explicit open may be queued before session restore finishes.
        // Recheck restored copies before starting another read. Compare the
        // already resolved paths here; don't re-probe every tab on the UI thread.
        if !self.background_io.queue.is_empty() {
            let mut selected = None;
            self.background_io.queue.retain(|(path, _)| {
                if let Some(file) = self
                    .files
                    .iter()
                    .find(|file| file.path == *path || file.scratch_path.as_ref() == Some(path))
                {
                    selected = Some(file.id);
                    false
                } else {
                    true
                }
            });
            if self.background_io.allow_focus
                && let Some(id) = selected
            {
                self.focus_opened(id, true);
            }
            self.background_io.queued_total = self.background_io.queue.len();
            self.background_io.focus_owner = self.active_id;
        }
    }

    /// Closing/saving during startup must never publish an empty placeholder session.
    pub(crate) fn finish_restore(&mut self) {
        if let Some(receiver) = self.background_io.restoring.take() {
            let result = receiver
                .recv()
                .unwrap_or_else(|_| Err(io::Error::other("Session restore worker stopped")));
            self.apply_restored(result);
        }
    }
    pub(crate) fn cancel_open(&mut self) {
        // Restore cancelled disk entries in reverse request order so the next
        // reopen still picks the most recently closed file first.
        while let Some((path, view)) = self.background_io.queue.pop_back() {
            if let Some(view) = view {
                self.remember_disk_view(path, view);
            }
        }
        self.skip_open();
    }
    pub(crate) fn skip_open(&mut self) {
        if let Some(job) = self.background_io.opening.take() {
            job.cancel.store(true, Ordering::Relaxed);
            if let Some(view) = job.view {
                self.remember_disk_view(job.path, view);
            }
            self.background_io.completed += 1;
        }
    }
    pub(crate) fn opening_files(&self) -> bool {
        self.background_io.opening.is_some() || !self.background_io.queue.is_empty()
    }
    pub(crate) fn pending_open_paths(&self) -> impl Iterator<Item = &Path> + Clone {
        let state = &self.background_io;
        state
            .opening
            .iter()
            .map(|job| job.path.as_path())
            .chain(state.queue.iter().map(|(path, _)| path.as_path()))
    }
    pub(crate) fn queue_open(&mut self, paths: Vec<PathBuf>) {
        self.queue_open_inner(paths.into_iter().map(|path| (path, None)), true);
    }
    pub(crate) fn queue_reopen(&mut self, path: PathBuf, view: DiskView) {
        self.queue_open_inner([(path, Some(view))], true);
    }
    pub(crate) fn focus_opened(&mut self, id: u64, reveal: bool) {
        self.active_id = Some(id);
        self.selection = None;
        self.drag_anchor = None;
        self.inspector_popup = None;
        self.focus_editor = Some(id);
        if reveal {
            self.reveal_tab = Some(id);
        }
    }
    pub(crate) fn retry_open_errors(&mut self) {
        let mut failed = std::mem::take(&mut self.background_io.failed_views);
        let paths = std::mem::take(&mut self.open_errors)
            .into_iter()
            .map(|error| {
                let view = failed.remove(&error.path);
                (error.path, view)
            });
        self.queue_open_inner(paths, false);
    }
    fn queue_open_inner(
        &mut self,
        paths: impl IntoIterator<Item = (PathBuf, Option<DiskView>)>,
        activate_existing: bool,
    ) {
        if !self.opening_files() {
            self.background_io.completed = 0;
            self.background_io.queued_total = 0;
            self.background_io.focus_owner = self.active_id;
            self.background_io.allow_focus = activate_existing;
        }
        for (path, view) in paths {
            let path = linkage::resolved(&path);
            if let Some(file) = self.files.iter().find(|file| {
                !file.path.as_os_str().is_empty() && linkage::resolved(&file.path) == path
                    || file
                        .scratch_path
                        .as_deref()
                        .is_some_and(|scratch| linkage::resolved(scratch) == path)
            }) {
                if activate_existing {
                    if view.is_some() {
                        self.focus_opened(file.id, true);
                    } else {
                        self.active_id = Some(file.id);
                    }
                }
            } else if !self
                .background_io
                .queue
                .iter()
                .any(|(other, _)| other == &path)
                && self
                    .background_io
                    .opening
                    .as_ref()
                    .is_none_or(|job| job.path != path)
            {
                self.background_io.queue.push_back((path, view));
                self.background_io.queued_total += 1;
            }
        }
        self.publish_open_paths();
    }

    pub(crate) fn recovery_version_key(&self) -> RecoveryKey {
        (
            self.active_id,
            self.files
                .iter()
                .map(|file| {
                    (
                        file.id,
                        file.path.clone(),
                        file.name.clone(),
                        file.view,
                        file.content_revision,
                        file.editor_state.large.revision,
                        file.language_override.clone(),
                        file.pinned,
                        file.scratch_path.clone(),
                        file.markdown_mode,
                        // An atomic rewrite can keep the same path and editor
                        // revision but invalidate a staged session's proof.
                        file.mirror_proof.clone(),
                    )
                })
                .collect(),
        )
    }

    /// Only a newly scheduled capture needs a frame immediately. In particular,
    /// a pending mirror owns its own debounce timer and completion wakeup.
    pub(crate) fn start_background_recovery(&mut self) -> bool {
        if !self.restore_session_on_startup {
            self.invalidate_recovery_worker();
            self.last_recovery = Some(std::time::Instant::now());
            return false;
        }
        if self.restoring()
            || self.background_io.capturing.is_some()
            || self.background_io.recovery.is_some()
            || crate::new_window::finished()
        {
            return false;
        }
        // Never publish a snapshot that points at a mirror which is still
        // waiting for the debounce; keep the previous snapshot one more frame.
        if self.scratch_stale() {
            return false;
        }
        self.last_recovery = Some(std::time::Instant::now());
        let Some(path) = self.recovery_path() else {
            self.io_error = Some(tr(self.lang).recovery_failed.to_owned());
            return false;
        };
        let key = self.recovery_version_key();
        let stamp = stamp(&path);
        if self.recovery_key.as_ref() == Some(&key) && self.recovery_stamp == stamp {
            return false;
        }
        self.background_io.capturing = Some(Capturing {
            path,
            key,
            stamp,
            capture: recovery::Capture::new(&self.files, self.active_id)
                .with_deferred(&self.scratch.deferred),
        });
        true
    }

    pub(crate) fn invalidate_recovery_worker(&mut self) {
        self.background_io.capturing = None;
        self.background_io.recovery = None;
    }

    pub(crate) fn poll_background_io(&mut self, ctx: &egui::Context) {
        if !self.restore_session_on_startup {
            self.invalidate_recovery_worker();
        }
        if let Some(receiver) = self.background_io.restoring.take() {
            match receiver.try_recv() {
                Ok(result) => self.apply_restored(result),
                Err(mpsc::TryRecvError::Empty) => {
                    self.background_io.restoring = Some(receiver);
                    // Completion wakes the UI. Keep a fallback for a stopped worker.
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.apply_restored(Err(io::Error::other("Session restore worker stopped")));
                }
            }
            if self.updater.candidate_failed() {
                return;
            }
        }
        if crate::new_window::finished() {
            self.cancel_open();
            self.invalidate_recovery_worker();
            return;
        }
        if let Some(mut pending) = self.background_io.capturing.take() {
            if pending.key != self.recovery_version_key() || pending.stamp != stamp(&pending.path) {
                self.last_recovery = None;
            } else if pending.capture.step(&self.files, 1024 * 1024) {
                let session = pending.capture.finish();
                let (sender, receiver) = mpsc::channel();
                let target = pending.path.clone();
                let wake = ctx.clone();
                std::thread::spawn(move || {
                    if sender.send(recovery::stage(&target, &session)).is_ok() {
                        wake.request_repaint();
                    }
                });
                self.background_io.recovery = Some(Recovering {
                    path: pending.path,
                    key: pending.key,
                    stamp: pending.stamp,
                    receiver,
                });
            } else {
                self.background_io.capturing = Some(pending);
            }
        }
        if let Some(receiver) = self.background_io.disk.take() {
            match receiver.try_recv() {
                Ok(results) => {
                    for result in results {
                        if self.data_tools.following(result.id) {
                            continue;
                        }
                        if let Some(file) = self.files.iter_mut().find(|file| {
                            file.id == result.id
                                && file.path == result.path
                                && (
                                    file.content_revision,
                                    file.editor_state.large.revision,
                                    file.saved_generation,
                                ) == result.revision
                                && file.disk.pending.is_none()
                        }) {
                            file.disk.checked = true;
                            if file.disk.unavailable.is_some() {
                                // A path-only tab has no baseline to compare. Retry once
                                // when it becomes readable or changes after a failed read.
                                if file.disk.stamp != result.stamp {
                                    file.disk.reload_error = None;
                                }
                                file.disk.stamp = result.stamp;
                                continue;
                            }
                            file.disk.stamp = result.stamp;
                            if file.disk.pending != result.external {
                                // A missing/unreadable or retained binary copy
                                // now needs inline recovery despite unchanged bytes.
                                file.content_revision += 1;
                            }
                            file.disk.pending = result.external;
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => self.background_io.disk = Some(receiver),
                Err(mpsc::TryRecvError::Disconnected) => {}
            }
            if self.background_io.disk.is_none()
                && std::mem::take(&mut self.background_io.force_disk_recheck)
            {
                self.start_disk_checks(ctx, true);
            }
        }
        if let Some(job) = self.background_io.recovery.take() {
            match job.receiver.try_recv() {
                Ok(result)
                    if job.key == self.recovery_version_key()
                        && job.stamp == stamp(&job.path)
                        && !crate::new_window::finished() =>
                {
                    match result.and_then(|temp| {
                        recovery::publish(
                            &job.path,
                            temp,
                            self.recovery_key.is_none() || self.recovery_stamp != job.stamp,
                        )
                    }) {
                        Ok(()) => {
                            self.scratch_snapshot_committed();
                            self.recovery_key = Some(job.key);
                            self.recovery_stamp = stamp(&job.path);
                            self.remember_recovered_versions();
                        }
                        Err(error) => {
                            self.recovery_versions.clear();
                            self.io_error =
                                Some(format!("{}: {error}", tr(self.lang).recovery_failed));
                        }
                    }
                }
                Ok(_) => {
                    self.last_recovery = None;
                }
                Err(mpsc::TryRecvError::Empty) => self.background_io.recovery = Some(job),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.last_recovery = None;
                }
            }
        }
        if self.open_errors.is_empty() {
            self.background_io.failed_views.clear();
        }
        if let Some(job) = self.background_io.opening.take() {
            match job.receiver.try_recv() {
                Ok(result) if !job.cancel.load(Ordering::Relaxed) => {
                    self.background_io.completed += 1;
                    let result = result.and_then(|file| {
                        linkage::validate_loaded(&file)?;
                        Ok(file)
                    });
                    match result {
                        Ok(mut file) => {
                            // Recheck identity: another operation may have opened/saved this target meanwhile.
                            // A scratch draft may already represent the same file.
                            let existing = self
                                .files
                                .iter()
                                .find(|other| {
                                    other.path == file.path
                                        || other.scratch_path.as_deref().is_some_and(|scratch| {
                                            linkage::resolved(scratch) == file.path
                                        })
                                })
                                .map(|other| other.id);
                            let id = if let Some(existing) = existing {
                                existing
                            } else {
                                file.id = self.next_file_id;
                                self.next_file_id += 1;
                                if job.view.is_none() && crate::markdown::is_markdown(&file) {
                                    file.markdown_mode = self.markdown_mode;
                                }
                                self.recent_files.retain(|path| path != &file.path);
                                self.recent_files.insert(0, file.path.clone());
                                self.recent_files.truncate(10);
                                let id = file.id;
                                self.files.push(file);
                                id
                            };
                            if job.activate && self.active_id == job.active_at_start {
                                self.background_io.focus_owner = Some(id);
                                self.focus_opened(id, job.view.is_some());
                            }
                        }
                        Err(error) => self.open_failed(job, error.to_string()),
                    }
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Empty) => self.background_io.opening = Some(job),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.background_io.completed += 1;
                    self.open_failed(job, "File loading worker stopped".into());
                }
            }
        }
        if self.background_io.opening.is_none()
            && let Some((path, view)) = self.background_io.queue.pop_front()
        {
            let cancel = Arc::new(AtomicBool::new(false));
            let progress = Arc::new(AtomicU64::new(0));
            let total = Arc::new(AtomicU64::new(0));
            let phase = Arc::new(AtomicU8::new(0));
            let (sender, receiver) = mpsc::channel();
            let (target, cancelled, read, size) = (
                path.clone(),
                cancel.clone(),
                progress.clone(),
                total.clone(),
            );
            let stage = phase.clone();
            let wake = ctx.clone();
            let restore = view.clone();
            std::thread::spawn(move || {
                let encoding = restore.as_ref().and_then(|v| v.encoding);
                let mut result = load_with_progress(
                    &target,
                    &cancelled,
                    &read,
                    &size,
                    &stage,
                    ReadMode::Open(encoding),
                );
                if let (Ok(file), Some(view)) = (&mut result, restore) {
                    view.restore(file);
                }
                let _ = sender.send(result);
                // The poller only runs on a frame. Wake it as soon as the file
                // is ready instead of waiting for the 30 ms fallback repaint;
                // small files then become visible almost immediately.
                wake.request_repaint();
            });
            // Retrying a failed reopen with no other tab should leave a usable
            // editor, without taking focus from a tab chosen during the read.
            let activate =
                self.background_io.allow_focus || (view.is_some() && self.active_id.is_none());
            self.background_io.opening = Some(Opening {
                path,
                view,
                cancel,
                progress,
                total,
                receiver,
                active_at_start: self.active_id,
                phase,
                activate: activate && self.active_id == self.background_io.focus_owner,
            });
        }
        if self.background_io.opening.is_some() || self.background_io.capturing.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        } else if self.background_io.recovery.is_some() || self.background_io.force_disk_recheck {
            // A queued focus check must run promptly even if an unchanged
            // metadata pass completes quietly. Ordinary passes use the next tick.
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn open_failed(&mut self, job: Opening, reason: String) {
        if let Some(view) = job.view {
            self.background_io
                .failed_views
                .insert(job.path.clone(), view);
        }
        self.open_errors.push(crate::file_actions::OpenError {
            path: job.path,
            reason,
        });
    }

    pub(crate) fn start_disk_checks(&mut self, ctx: &egui::Context, force: bool) {
        if self.background_io.disk.is_some() {
            // Coalesce focus and tab changes instead of losing a forced byte
            // comparison while a metadata-only pass is still running.
            self.background_io.force_disk_recheck |= force;
            if force {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            return;
        }
        let mut files = Vec::new();
        for file in self.files.iter().filter(|file| {
            !file.path.as_os_str().is_empty()
                && file.disk.pending.is_none()
                && !self.data_tools.following(file.id)
        }) {
            files.push((
                file.id,
                file.path.clone(),
                (
                    file.content_revision,
                    file.editor_state.large.revision,
                    file.saved_generation,
                ),
                file.disk.checked.then_some(file.disk.stamp).flatten(),
                file.disk
                    .unavailable
                    .is_none()
                    .then(|| file.saved_bytes.clone()),
            ));
        }
        if files.is_empty() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let mut changed = false;
            let results = files
                .into_iter()
                .map(|(id, path, revision, previous, baseline)| {
                    let Some(baseline) = baseline else {
                        // Do not open devices, directories or pipes, or read an
                        // entire returning file on the periodic check thread.
                        let stamp = std::fs::metadata(&path)
                            .ok()
                            .filter(|m| m.is_file())
                            .and_then(|m| Some((m.len(), m.modified().ok()?)))
                            .filter(|_| std::fs::File::open(&path).is_ok());
                        changed |= stamp != previous;
                        return DiskResult {
                            id,
                            path,
                            revision,
                            stamp,
                            external: None,
                        };
                    };
                    let stamp = stamp(&path);
                    let external = if !force && stamp.is_some() && stamp == previous {
                        None
                    } else {
                        match linkage::matches_bytes(&path, &baseline) {
                            Ok(false) => Some(linkage::External::Changed),
                            Ok(true) => None,
                            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                                Some(linkage::External::Missing)
                            }
                            Err(error) => Some(linkage::External::Unreadable(error.to_string())),
                        }
                    };
                    changed |= external.is_some();
                    DiskResult {
                        id,
                        path,
                        revision,
                        stamp,
                        external,
                    }
                })
                .collect();
            // Updating checked/stamp alone has no visible effect. Deliver the
            // result before deciding whether a frame is necessary.
            if sender.send(results).is_ok() && changed {
                wake.request_repaint();
            }
        });
        self.background_io.disk = Some(receiver);
    }

    pub(crate) fn background_io_panel(&mut self, ctx: &egui::Context) {
        if self.restoring() {
            egui::Window::new(if self.lang == crate::Lang::ZhCn {
                "正在恢复工作区"
            } else {
                "Restoring workspace"
            })
            .id(egui::Id::new("restore_progress"))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.spinner();
            });
        }
        if let Some(job) = &self.background_io.opening {
            let zh = self.lang == crate::Lang::ZhCn;
            let mut cancel = false;
            let mut skip = false;
            egui::Window::new(if zh {
                "正在打开文件"
            } else {
                "Opening file"
            })
            .id(egui::Id::new("loading_file"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -40.0])
            .show(ctx, |ui| {
                ui.set_max_width(300.0);
                ui.add(egui::Label::new(job.path.to_string_lossy()).wrap());
                ui.label(if zh {
                    format!(
                        "第 {} / {} 个 · 还有 {} 个等待",
                        self.background_io.completed + 1,
                        self.background_io.queued_total,
                        self.background_io.queue.len()
                    )
                } else {
                    format!(
                        "File {} / {} · {} queued",
                        self.background_io.completed + 1,
                        self.background_io.queued_total,
                        self.background_io.queue.len()
                    )
                });
                let total = job.total.load(Ordering::Relaxed);
                let done = job.progress.load(Ordering::Relaxed);
                if job.phase.load(Ordering::Relaxed) == 0 {
                    ui.add(
                        egui::ProgressBar::new(if total == 0 {
                            0.0
                        } else {
                            done as f32 / total as f32
                        })
                        .text(format!(
                            "{}: {} / {}",
                            if zh { "读取中" } else { "Reading" },
                            crate::format_size(done),
                            crate::format_size(total)
                        )),
                    );
                } else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(match (job.phase.load(Ordering::Relaxed), zh) {
                            (1, true) => "正在解码",
                            (1, false) => "Decoding",
                            (_, true) => "正在建立索引",
                            _ => "Indexing",
                        });
                    });
                }
                ui.horizontal(|ui| {
                    skip = ui
                        .button(if zh {
                            "跳过当前文件"
                        } else {
                            "Skip current"
                        })
                        .clicked();
                    cancel = ui
                        .button(if zh { "取消全部" } else { "Cancel all" })
                        .clicked();
                });
            });
            if cancel {
                self.cancel_open();
            } else if skip {
                self.skip_open();
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
#[path = "background_io_tests.rs"]
mod tests;
