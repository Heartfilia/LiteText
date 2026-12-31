//! Disk association: an empty writable path means a detached/untitled working copy.
use crate::LoadedFile;
#[cfg(test)]
use crate::{editor, recovery};
use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum External {
    Changed,
    Missing,
    Unreadable(String),
}

#[derive(Clone, Default)]
pub(crate) struct DiskState {
    /// A pinned path restored without a buffer. No disk baseline exists until
    /// a successful read; never save or compare the empty storage as content.
    pub unavailable: Option<String>,
    /// Cached for the lifetime of this saved baseline. Reset on save/reload.
    pub baseline_hash: std::sync::OnceLock<[u8; 32]>,
    /// Recovered edits whose original disk contents could not be verified.
    pub unverified: bool,
    pub checked: bool,
    pub stamp: Option<(u64, SystemTime)>,
    pub pending: Option<External>,
    pub loaded: Option<ReadStamp>,
    /// Keep the association and the old saved baseline: neither manual nor auto
    /// save may silently overwrite the external version after this choice.
    pub retained: bool,
    /// Hide this notification until explicitly revisited (never a modal loop).
    pub notice_dismissed: bool,
    pub auto_save_blocked: bool,
    /// An automatic read failure is reported once, not automatically retried.
    pub reload_error: Option<String>,
}

/// A best-effort stable read token, not a cross-process filesystem lock.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ReadStamp {
    len: u64,
    modified: SystemTime,
    created: Option<SystemTime>,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    identity: windows_identity::Identity,
}

impl ReadStamp {
    pub(crate) fn identity(&self) -> (u64, u64) {
        #[cfg(unix)]
        {
            (self.device, self.inode)
        }
        #[cfg(windows)]
        {
            self.identity.parts()
        }
    }

    pub(crate) fn file(file: &std::fs::File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            created: metadata.created().ok(),
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(windows)]
            identity: windows_identity::of(file)?,
        })
    }
    pub(crate) fn path(path: &Path) -> io::Result<Self> {
        // Windows identity must come from an open handle, not path attributes alone.
        Self::file(&std::fs::File::open(path)?)
    }
}

#[cfg(windows)]
mod windows_identity {
    use std::{ffi::c_void, fs::File, io, os::windows::io::AsRawHandle};

    #[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    pub(super) struct Identity {
        volume: u32,
        index: u64,
    }

    impl Identity {
        pub(super) fn parts(&self) -> (u64, u64) {
            (u64::from(self.volume), self.index)
        }
    }

    // Win32 BY_HANDLE_FILE_INFORMATION, including all fields required by the ABI.
    #[repr(C)]
    struct FileInformation {
        attributes: u32,
        creation_time: [u32; 2],
        access_time: [u32; 2],
        write_time: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut FileInformation) -> i32;
    }

    pub(super) fn of(file: &File) -> io::Result<Identity> {
        let mut info = std::mem::MaybeUninit::<FileInformation>::uninit();
        // SAFETY: file owns a live handle for this call; info is writable, correctly
        // aligned storage for the full Win32 structure. Only read it on success.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a successful call initialized the complete output structure.
        let info = unsafe { info.assume_init() };
        Ok(Identity {
            volume: info.volume,
            index: (u64::from(info.index_high) << 32) | u64::from(info.index_low),
        })
    }
}

pub(crate) fn changed_during_load() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "File changed, moved or was replaced while loading; result discarded. Retry to read the latest version; working copy retained.",
    )
}

pub(crate) fn validate_loaded(file: &LoadedFile) -> io::Result<()> {
    if file
        .disk
        .loaded
        .as_ref()
        .is_some_and(|expected| ReadStamp::path(&file.path).as_ref().ok() == Some(expected))
    {
        Ok(())
    } else {
        Err(changed_during_load())
    }
}

pub(crate) fn stamp(path: &Path) -> io::Result<(u64, SystemTime)> {
    let metadata = std::fs::metadata(path)?;
    Ok((metadata.len(), metadata.modified()?))
}

/// Compare every byte, including EOF, without allocating another document.
/// Treat short reads as progress and propagate errors to the conflict guard.
pub(crate) fn matches_bytes(path: &Path, mut expected: &[u8]) -> io::Result<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0; expected.len().clamp(1, 128 * 1024)];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(expected.is_empty()),
            Ok(n) => match expected.strip_prefix(&buffer[..n]) {
                Some(rest) => expected = rest,
                None => return Ok(false),
            },
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

pub(crate) fn resolved(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        match (absolute.parent(), absolute.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent)
                .map(|p| p.join(name))
                .unwrap_or(absolute),
            _ => absolute,
        }
    })
}

pub(crate) fn check(file: &mut LoadedFile, force: bool) {
    if file.path.as_os_str().is_empty()
        || file.disk.pending.is_some()
        || file.disk.unavailable.is_some()
    {
        return;
    }
    let result = stamp(&file.path);
    if !force
        && file.disk.checked
        && result.as_ref().ok() == file.disk.stamp.as_ref()
        && result.is_ok()
    {
        return;
    }
    file.disk.checked = true;
    file.disk.stamp = result.ok();
    let pending = match matches_bytes(&file.path, &file.saved_bytes) {
        Ok(false) => Some(External::Changed),
        Ok(true) => None,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(External::Missing),
        Err(error) => Some(External::Unreadable(error.to_string())),
    };
    if pending != file.disk.pending {
        // Recovery snapshots must now include any endangered working copy,
        // even when its text itself has not changed since the last snapshot.
        file.content_revision += 1;
    }
    file.disk.pending = pending;
}

/// Acknowledging a conflict is not saving it or accepting a new disk baseline.
pub(crate) fn retain(file: &mut LoadedFile) {
    if file.disk.pending.is_some() {
        file.disk.retained = true;
        file.disk.notice_dismissed = true;
        // Invalidate any read transaction captured before this explicit choice.
        file.content_revision += 1;
    }
}

#[cfg(test)]
pub(crate) fn detach(file: &mut LoadedFile) {
    if file.path.as_os_str().is_empty() {
        return;
    }
    file.source_path = Some(std::mem::take(&mut file.path));
    file.disk = DiskState::default();
    file.content_revision += 1;
}

#[cfg(test)]
pub(crate) fn reload(file: &mut LoadedFile) -> io::Result<()> {
    // Read and decode completely before replacing any working state.
    let bytes = std::fs::read(&file.path)?;
    let binary = crate::detect_binary(&bytes);
    let (encoding, text) = if binary {
        (recovery::Encoding::default(), String::new())
    } else {
        file.saved_encoding.decode_as(&bytes).map_or_else(
            || recovery::Encoding::decode(&bytes),
            |t| (file.saved_encoding, t),
        )
    };
    if !binary && encoding == recovery::Encoding::Lossy {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Latest disk content cannot be decoded without loss; working copy retained",
        ));
    }
    let tools = file.editor_state.tools.clone();
    file.is_binary = binary;
    file.encoding = encoding;
    file.saved_encoding = encoding;
    file.character_count = text.chars().count();
    file.draft_text = (!binary).then_some(text);
    let bytes = bytes::Bytes::from(bytes);
    file.bytes = bytes.clone();
    file.saved_bytes = bytes;
    file.saved_generation += 1;
    file.bytes_dirty = false;
    file.hex_preview_error = None;
    file.saved_large_revision = None;
    file.editor_state = editor::EditorState::default();
    file.editor_state.tools = tools;
    file.editor_state.tools.marks.clear();
    file.editor_state.tools.current = None;
    if binary {
        file.view = crate::ViewMode::Hex;
    }
    file.disk = DiskState::default();
    file.source_path = None;
    file.content_revision += 1;
    Ok(())
}

pub(crate) struct PendingSave {
    pub id: u64,
    pub target: PathBuf,
    pub expected: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_disk_comparison_checks_prefix_boundaries_and_eof() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comparison.bin");
        assert_eq!(
            matches_bytes(&path, &[]).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let mut bytes = vec![0; 2 * 128 * 1024 + 3];
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches_bytes(&path, &bytes).unwrap());
        for at in [0, 131_071, 131_072, bytes.len() - 1] {
            bytes[at] = 1;
            assert!(!matches_bytes(&path, &bytes).unwrap());
            bytes[at] = 0;
        }
        assert!(!matches_bytes(&path, &bytes[..bytes.len() - 1]).unwrap());
        bytes.push(0);
        assert!(!matches_bytes(&path, &bytes).unwrap());
        std::fs::write(&path, []).unwrap();
        assert!(matches_bytes(&path, &[]).unwrap());
        assert!(!matches_bytes(&path, &[0]).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn windows_read_stamp_uses_handle_identity_for_same_size_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.txt");
        std::fs::write(&path, "original").unwrap();
        let source = std::fs::File::open(&path).unwrap();
        let before = ReadStamp::file(&source).unwrap();
        assert_eq!(ReadStamp::path(&path).unwrap(), before);
        std::fs::rename(&path, dir.path().join("old.txt")).unwrap();
        std::fs::write(&path, "replaced").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(before.modified))
            .unwrap();
        let after = ReadStamp::path(&path).unwrap();
        assert_eq!(before.len, after.len);
        assert_eq!(before.modified, after.modified);
        assert_ne!(before.identity, after.identity);
        assert_eq!(ReadStamp::file(&source).unwrap().identity, before.identity);
    }

    #[test]
    fn detached_binary_copy_is_recoverable_without_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("binary.bin");
        let snapshot = dir.path().join("session.json");
        let original = [0, 1, 2, 255];
        std::fs::write(&path, original).unwrap();
        let mut app = crate::LiteTextApp::default();
        app.open_paths(vec![path.clone()]);
        detach(app.active_mut().unwrap());
        std::fs::remove_file(&path).unwrap();
        recovery::store_buffers(&snapshot, &app.files, app.active_id, false).unwrap();
        let restored = recovery::load(&snapshot).unwrap().unwrap().restore();
        assert_eq!(&restored[0].bytes[..], original);
        assert!(restored[0].path.as_os_str().is_empty());
        assert!(restored[0].source_path.is_some());
    }

    #[test]
    fn detach_survives_restart_ignores_source_and_requires_confirmed_reassociation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.txt");
        let snapshot = dir.path().join("session.json");
        std::fs::write(&path, b"original\r\n").unwrap();
        let mut app = crate::LiteTextApp {
            recovery_path_override: Some(snapshot.clone()),
            ..Default::default()
        };
        app.open_paths(vec![path.clone()]);
        let file = app.active_mut().unwrap();
        file.draft_text = Some("workspace edits\r\n".to_owned());
        file.sync_draft();
        std::fs::write(&path, b"external").unwrap();
        check(file, true);
        assert_eq!(file.disk.pending, Some(External::Changed));
        detach(file);
        assert!(file.path.as_os_str().is_empty());
        assert!(file.source_path.is_some());
        app.write_recovery().unwrap();
        let mut restored = recovery::load(&snapshot).unwrap().unwrap().restore();
        let file = &mut restored[0];
        assert!(file.path.as_os_str().is_empty());
        assert_eq!(file.draft_text.as_deref(), Some("workspace edits\r\n"));
        assert!(file.editor_state.changes.is_marked(0));
        check(file, true);
        assert!(file.disk.pending.is_none());
        assert!(recovery::save_document(file, &path).is_err());
        let expected = std::fs::read(&path).unwrap();
        std::fs::write(&path, b"changed after dialog").unwrap();
        assert!(recovery::save_document_checked(file, &path, Some(&expected)).is_err());
        let expected = std::fs::read(&path).unwrap();
        recovery::save_document_checked(file, &path, Some(&expected)).unwrap();
        assert!(!file.path.as_os_str().is_empty());
        assert!(file.source_path.is_none());
        assert!(!file.is_modified());
        assert_eq!(std::fs::read(&path).unwrap(), b"workspace edits\r\n");
    }

    #[test]
    fn reload_reads_latest_version_preserves_buffer_on_failure_and_clears_history_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.txt");
        std::fs::write(&path, b"original").unwrap();
        let mut app = crate::LiteTextApp::default();
        app.open_paths(vec![path.clone()]);
        let file = app.active_mut().unwrap();
        file.draft_text = Some("workspace".to_owned());
        file.sync_draft();
        std::fs::write(&path, b"version B").unwrap();
        check(file, true);
        std::fs::write(&path, b"version C").unwrap();
        reload(file).unwrap();
        assert_eq!(file.draft_text.as_deref(), Some("version C"));
        assert!(!file.is_modified());
        assert!(file.disk.pending.is_none());
        std::fs::remove_file(&path).unwrap();
        check(file, true);
        assert_eq!(file.disk.pending, Some(External::Missing));
        assert!(reload(file).is_err());
        assert!(recovery::save_document(file, &path).is_err());
        assert!(!path.exists());
        assert_eq!(file.draft_text.as_deref(), Some("version C"));
        std::fs::write(&path, [b'a', 0xff, b'b']).unwrap();
        assert!(reload(file).is_err());
        assert_eq!(file.draft_text.as_deref(), Some("version C"));
    }

    #[test]
    fn clean_working_copy_is_kept_on_detach_and_reopening_source_is_a_separate_tab() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.txt");
        std::fs::write(&path, b"original").unwrap();
        let mut app = crate::LiteTextApp::default();
        app.open_paths(vec![path.clone()]);
        detach(app.active_mut().unwrap());
        app.open_paths(vec![path.clone()]);
        assert_eq!(app.files.len(), 2);
        assert!(app.files[0].is_modified());
        assert!(app.files[0].path.as_os_str().is_empty());
        assert_eq!(app.files[0].draft_text.as_deref(), Some("original"));
        assert!(!app.files[1].is_modified());
    }

    #[test]
    fn modified_line_numbers_clear_on_undo_and_save_for_small_and_large_text() {
        for large in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("lines.txt");
            let original = format!(
                "first\r\n中文🙂\r\n{}last",
                "unchanged\r\n".repeat(if large { 30_000 } else { 2 })
            );
            std::fs::write(&path, original.as_bytes()).unwrap();
            let mut app = crate::LiteTextApp::default();
            app.open_paths(vec![path.clone()]);
            let ctx = eframe::egui::Context::default();
            let file = app.active_mut().unwrap();
            crate::text_tools::replace_range(file, &ctx, 7..13, "改动".to_owned());
            let render = |file: &mut LoadedFile, events, focus| {
                ctx.run(
                    eframe::egui::RawInput {
                        screen_rect: Some(eframe::egui::Rect::from_min_size(
                            eframe::egui::Pos2::ZERO,
                            eframe::egui::vec2(800.0, 600.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        eframe::egui::CentralPanel::default().show(ctx, |ui| {
                            crate::draft_editor(ui, file, &crate::DARK, focus, crate::Lang::En)
                        });
                    },
                )
            };
            render(file, vec![], true);
            let output = render(file, vec![], false);
            assert!(file.editor_state.changes.is_marked(1));
            assert!(!file.editor_state.changes.is_marked(0));
            assert!(!file.editor_state.changes.is_marked(2));
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, eframe::egui::Shape::Text(t) if t.galley.text() == "2" && t.fallback_color == crate::DARK.accent)));
            render(
                file,
                vec![eframe::egui::Event::Key {
                    key: eframe::egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: eframe::egui::Modifiers::COMMAND,
                }],
                false,
            );
            render(file, vec![], false);
            assert_eq!(file.draft_text.as_deref(), Some(original.as_str()));
            assert!(file.editor_state.changes.marked.iter().all(|m| !m));
            crate::text_tools::replace_range(file, &ctx, 7..13, "修改".to_owned());
            render(file, vec![], false);
            recovery::save_document(file, &path).unwrap();
            render(file, vec![], false);
            assert!(!file.is_modified());
            assert!(file.editor_state.changes.marked.iter().all(|m| !m));
        }
    }

    #[test]
    fn checking_unchanged_content_does_not_prompt_and_archives_preserve_clean_old_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.txt");
        let archive = dir.path().join("before-reload.json");
        std::fs::write(&path, b"old version").unwrap();
        let mut app = crate::LiteTextApp::default();
        app.open_paths(vec![path.clone()]);
        check(app.active_mut().unwrap(), true);
        assert!(app.active().unwrap().disk.pending.is_none());
        std::fs::write(&path, b"old version").unwrap();
        check(app.active_mut().unwrap(), true);
        assert!(app.active().unwrap().disk.pending.is_none());
        std::fs::write(&path, b"new version").unwrap();
        check(app.active_mut().unwrap(), true);
        recovery::archive_buffers(&archive, &app.files, app.active_id).unwrap();
        reload(app.active_mut().unwrap()).unwrap();
        let restored = recovery::load(&archive).unwrap().unwrap().restore();
        assert_eq!(restored[0].draft_text.as_deref(), Some("old version"));
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("new version")
        );
    }

    #[test]
    fn external_notice_keep_button_retains_association_content_and_save_guard() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.txt");
        std::fs::write(&path, b"original").unwrap();
        let mut app = crate::LiteTextApp {
            recovery_path_override: Some(dir.path().join("session.json")),
            ..Default::default()
        };
        app.open_paths(vec![path.clone()]);
        app.lang = crate::Lang::En;
        app.active_mut().unwrap().draft_text = Some("local edits".into());
        app.active_mut().unwrap().sync_draft();
        std::fs::write(&path, b"external").unwrap();
        check(app.active_mut().unwrap(), true);
        let ctx = eframe::egui::Context::default();
        let mut click = None;
        for frame in 0..8 {
            let events = if (4..=6).contains(&frame) {
                let pos = click.unwrap();
                let mut events = vec![eframe::egui::Event::PointerMoved(pos)];
                if frame != 4 {
                    events.push(eframe::egui::Event::PointerButton {
                        pos,
                        button: eframe::egui::PointerButton::Primary,
                        pressed: frame == 5,
                        modifiers: Default::default(),
                    });
                }
                events
            } else {
                vec![]
            };
            let output = ctx.run(
                eframe::egui::RawInput {
                    events,
                    screen_rect: Some(eframe::egui::Rect::from_min_size(
                        eframe::egui::Pos2::ZERO,
                        eframe::egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| app.file_dialogs(ctx),
            );
            for shape in output.shapes {
                if let eframe::egui::Shape::Text(text) = shape.shape
                    && text.galley.text() == "Keep working copy"
                {
                    click = Some(text.pos + text.galley.size() * 0.5);
                }
            }
        }
        assert_eq!(app.active().unwrap().path, resolved(&path));
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("local edits")
        );
        assert!(app.active().unwrap().disk.retained);
        assert!(app.active().unwrap().disk.notice_dismissed);
        check(app.active_mut().unwrap(), true);
        assert_eq!(app.active().unwrap().disk.pending, Some(External::Changed));
        assert!(recovery::save_document(app.active_mut().unwrap(), &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"external");
    }
}
