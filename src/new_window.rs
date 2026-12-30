//! Independent live buffers, serialized window membership and last-window restore.
//! Normal closes retain private snapshots until a cold launch merges them.
use crate::config;
use std::{path::PathBuf, sync::OnceLock};
pub(crate) mod outputs;

static WINDOW: OnceLock<String> = OnceLock::new();
static RUNTIME: OnceLock<std::sync::Mutex<Runtime>> = OnceLock::new();
pub(crate) const ACTIVATION: &str = "file-activation-v1";
pub(crate) const ACTIVE: &str = "active-window-v1";

pub(crate) fn mark_active(active: bool) {
    let Some(dir) = directory() else { return; };
    if active {
        let _ = std::fs::File::create(dir.join(ACTIVE));
    } else {
        let _ = std::fs::remove_file(dir.join(ACTIVE));
    }
}

struct Runtime {
    root: PathBuf,
    id: String,
    lock: Option<std::fs::File>,
    restore: Option<PathBuf>,
    claim: Option<Claim>,
    finished: bool,
}

type Claim = std::thread::JoinHandle<std::io::Result<Option<crate::recovery::Session>>>;

pub(crate) fn registry_lock(root: &std::path::Path) -> std::io::Result<std::fs::File> {
    registry_lock_for(root, std::time::Duration::from_millis(75))
}

pub(crate) fn registry_lock_for(root: &std::path::Path, wait: std::time::Duration) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(root)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("windows.lock"))?;
    config::lock_for(&file, wait)?;
    Ok(file)
}

pub(crate) fn live_windows(root: &std::path::Path) -> std::io::Result<Vec<String>> {
    use fs2::FileExt;
    let mut live = Vec::new();
    let windows = root.join("windows");
    std::fs::create_dir_all(&windows)?;
    for entry in std::fs::read_dir(windows)? {
        let entry = entry?;
        let Some(id) = entry
            .file_name()
            .to_str()
            .filter(|id| valid_id(id))
            .map(str::to_owned)
        else {
            continue;
        };
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(entry.path().join("window.lock"))?;
        match file.try_lock_exclusive() {
            Ok(()) => {}
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                live.push(id)
            }
            Err(error) => return Err(error),
        }
    }
    Ok(live)
}

/// Retire only recognized snapshots of non-running windows. Keep settings,
/// unknown files and malformed recovery data untouched; never follow symlinks.
fn retire_inactive_snapshots(root: &std::path::Path, keep: &[String]) -> std::io::Result<()> {
    for entry in std::fs::read_dir(root.join("windows"))? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name.to_str().filter(|id| valid_id(id)) else {
            continue;
        };
        if keep.iter().any(|keep| keep == id) || !entry.file_type()?.is_dir() {
            continue;
        }
        let recovery = entry.path().join("recovery");
        if std::fs::symlink_metadata(&recovery).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        let path = recovery.join("session.json");
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
            && crate::recovery::load(&path).is_ok_and(|s| s.is_some_and(|s| s.has_files()))
        {
            crate::recovery::store_buffers(&path, &[], None, false)?;
        }
        crate::recovery::prune_reload_archives(&path)?;
    }
    Ok(())
}

/// Remove window directories whose snapshots were just retired. Durable
/// settings live in `preferences.json`, `window.json` and `last-settings.json`,
/// so a completed window directory holds nothing that must survive. Anything
/// unrecognized (drafts, archives, damaged snapshots, symlinks) keeps the
/// whole directory.
fn prune_window_directories(root: &std::path::Path, keep: &[String]) -> std::io::Result<()> {
    const ALLOWED: [&str; 9] = [
        outputs::INDEX,
        outputs::REQUIRED,
        ACTIVATION,
        "tab-window-v1",
        ".DS_Store",
        "app.ron",
        "initial-settings.json",
        "window.lock",
        "recovery",
    ];
    for entry in std::fs::read_dir(root.join("windows"))? {
        let entry = entry?;
        let Some(id) = entry
            .file_name()
            .to_str()
            .filter(|id| valid_id(id))
            .map(str::to_owned)
        else {
            continue;
        };
        if keep.contains(&id) || !entry.file_type()?.is_dir() {
            continue;
        }
        let mut removable = true;
        for child in std::fs::read_dir(entry.path())? {
            let child = child?;
            let name = child.file_name();
            let Some(name) = name.to_str() else {
                removable = false;
                break;
            };
            let metadata = std::fs::symlink_metadata(child.path())?;
            if metadata.file_type().is_symlink() {
                removable = false;
                break;
            }
            if name == "recovery" && metadata.is_dir() {
                for snapshot in std::fs::read_dir(child.path())? {
                    let snapshot = snapshot?;
                    if snapshot.file_name()==".DS_Store" && std::fs::symlink_metadata(snapshot.path())?.file_type().is_file() {continue;}
                    if snapshot.file_name() != "session.json" {
                        removable = false;
                        break;
                    }
                    if !std::fs::symlink_metadata(snapshot.path())?.is_file() {
                        removable = false;
                        break;
                    }
                    // A malformed or still-populated snapshot is never deleted.
                    if !crate::recovery::load(&snapshot.path())
                        .is_ok_and(|session| session.is_none_or(|session| !session.has_files()))
                    {
                        removable = false;
                        break;
                    }
                }
                if !removable {
                    break;
                }
            } else if !ALLOWED.contains(&name) || !metadata.is_file() {
                removable = false;
                break;
            }
        }
        if removable {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

impl Runtime {
    #[cfg(test)]
    fn start(root: PathBuf, requested: Option<&str>) -> std::io::Result<Self> {
        Self::start_with_restore(root, requested, true)
    }

    fn start_with_restore(
        root: PathBuf,
        requested: Option<&str>,
        restore_enabled: bool,
    ) -> std::io::Result<Self> {
        Self::register(root, requested, restore_enabled, false)
    }

    fn register(
        root: PathBuf,
        requested: Option<&str>,
        restore_enabled: bool,
        background: bool,
    ) -> std::io::Result<Self> {
        use fs2::FileExt;
        // Launchers may wait longer for a cold-start merge than the GUI.
        let _registry = registry_lock_for(&root, std::time::Duration::from_secs(10))?;
        let live = live_windows(&root)?;
        let id = match requested {
            Some(id) => id.to_owned(),
            None => {
                let dir = tempfile::Builder::new()
                    .prefix("window-")
                    .tempdir_in(root.join("windows"))?;
                let id = dir
                    .path()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                let _ = dir.keep();
                id
            }
        };
        let directory = root.join("windows").join(&id);
        std::fs::create_dir_all(&directory)?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("window.lock"))?;
        lock.try_lock_exclusive()?;
        // Fail closed while the new process is still restoring its tabs.
        std::fs::write(directory.join(outputs::REQUIRED), [])?;
        std::fs::write(directory.join(outputs::INDEX), b"loading")?;
        // Advertise before releasing the registry lock so a concurrent
        // Explorer launch can already queue a request during GUI startup.
        #[cfg(any(unix, windows, test))]
        let _ = std::fs::File::create_new(directory.join(ACTIVATION));
        let own_session = directory.join("recovery/session.json");
        let mut claim = None;
        let restore = if restore_enabled && requested.is_none() && live.is_empty() {
            let work_root = root.clone();
            let work_id = id.clone();
            let work_path = own_session.clone();
            let work = move || {
                // Keep exclusive membership through the durable claim. The
                // first window can render while the previous run is merged.
                let _guard = _registry;
                Self::claim_sessions(&work_root, &work_id, &work_path)
            };
            if background {
                claim = Some(
                    std::thread::Builder::new()
                        .name("session-merge".into())
                        .spawn(work)?,
                );
                Some(own_session)
            } else {
                work()?.map(|_| own_session)
            }
        } else if restore_enabled && requested.is_some() && own_session.is_file() {
            Some(own_session)
        } else {
            None
        };
        Ok(Self {
            root,
            id,
            lock: Some(lock),
            restore,
            claim,
            finished: false,
        })
    }

    fn claim_sessions(
        root: &std::path::Path,
        id: &str,
        own_session: &std::path::Path,
    ) -> std::io::Result<Option<crate::recovery::Session>> {
        let published = root.join("recovery/session.json");
        // A cold launch merges every snapshot left by the previous run
        // instead of trusting only the last window to close. A normal
        // close keeps its private snapshot, so tabs from a window that was
        // not the last one are still restored. The newest source supplies
        // the active tab and the tab order.
        let mut sources = Vec::new();
        if published.is_file() {
            sources.push(published.clone());
        }
        let mut windows: Vec<PathBuf> = std::fs::read_dir(root.join("windows"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("recovery/session.json"))
            .filter(|path| path.is_file() && path != own_session)
            .collect();
        windows.sort_by_key(|path| {
            std::cmp::Reverse(std::fs::metadata(path).and_then(|m| m.modified()).ok())
        });
        sources.extend(windows);
        let merged = crate::recovery::merge(sources.into_iter().filter_map(|path| {
            crate::recovery::load(&path)
                .ok()
                .flatten()
                .filter(|session| session.has_files())
        }));
        let keep = [id.to_owned()];
        if let Some(session) = &merged {
            crate::recovery::write_session(own_session, session)?;
            // After publication a cleanup failure must not hide the claim.
            let _ = retire_inactive_snapshots(root, &keep);
        }
        let _ = prune_window_directories(root, &keep);
        // Only a claimed snapshot may be removed. A second instance launched
        // while another window is live must keep the last published session so
        // the next cold start can still restore it.
        if merged.is_some()
            && std::fs::symlink_metadata(&published).is_ok_and(|m| m.is_file())
            && crate::recovery::load(&published).is_ok_and(|s| s.is_some())
        {
            let _ = std::fs::remove_file(&published);
        }
        let _ = crate::recovery::prune_reload_archives(&published);
        Ok(merged)
    }

    #[cfg(test)]
    fn finish(
        &mut self,
        files: &[crate::LoadedFile],
        active: Option<u64>,
        persist: bool,
    ) -> std::io::Result<()> {
        self.finish_workspace(files, active, persist, &mut Default::default())
    }

    fn finish_workspace(
        &mut self,
        files: &[crate::LoadedFile],
        active: Option<u64>,
        persist: bool,
        scratch: &mut crate::scratch::State,
    ) -> std::io::Result<()> {
        if self.finished {
            return Ok(());
        }
        let _registry = registry_lock(&self.root)?;
        let live = live_windows(&self.root)?;
        let others = live.iter().any(|id| id != &self.id);
        // Publish the final snapshot before releasing membership. Concurrent
        // closes are serialized, so exactly the last window wins.
        if persist && !others {
            crate::recovery::store_workspace(
                &self.root.join("recovery/session.json"),
                files,
                active,
                true,
                &scratch.deferred,
            )?;
        }
        // Keep this window's own snapshot. The next cold launch merges every
        // surviving snapshot, so closing a window before the last one no
        // longer drops its tabs. The merged copy is written before these are
        // retired, so a crash cannot lose them.
        if persist {
            crate::recovery::store_workspace(
                &self
                    .root
                    .join("windows")
                    .join(&self.id)
                    .join("recovery/session.json"),
                files,
                active,
                true,
                &scratch.deferred,
            )?;
        }
        // Complete the ownership handoff under the membership lock. Cold
        // startup must not see this window gone while it still owns mirrors.
        scratch.leases.clear();
        self.finished = true;
        self.lock.take();
        Ok(())
    }
}

pub(crate) struct Startup {
    pub(crate) config: config::Files,
    pub(crate) directory: PathBuf,
}

impl Startup {
    pub(crate) fn seed(&self) -> Option<crate::LiteTextApp> {
        // An explicit new window may inherit state from its parent.
        let bytes = match config::read_file(&self.directory.join("initial-settings.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.config.read(config::LAST_SETTINGS).ok()?
            }
            result => result.ok()?,
        };
        serde_json::from_slice(&bytes).ok()
    }
}

/// Return None when Explorer only requested activation of existing tabs.
/// In that case don't create a window, restore a session or publish a snapshot.
pub(crate) fn start_runtime(paths: &mut Vec<PathBuf>) -> std::io::Result<Option<Startup>> {
    let config = config::Files::for_user()
        .ok_or_else(|| std::io::Error::other("Application storage unavailable"))?;
    let requested = WINDOW.get().map(String::as_str);
    let Some(runtime) = start_configured(config.data.clone(), requested, paths, Some(&config))?
    else {
        return Ok(None);
    };
    let directory = runtime.root.join("windows").join(&runtime.id);
    let _ = RUNTIME.set(std::sync::Mutex::new(runtime));
    Ok(Some(Startup { config, directory }))
}

#[cfg(test)]
fn start_for_paths(
    root: PathBuf,
    requested: Option<&str>,
    paths: &mut Vec<PathBuf>,
) -> std::io::Result<Option<Runtime>> {
    start_configured(root, requested, paths, None)
}

fn start_configured(
    root: PathBuf,
    requested: Option<&str>,
    _paths: &mut Vec<PathBuf>,
    files: Option<&config::Files>,
) -> std::io::Result<Option<Runtime>> {
    // Serialize ordinary file launches through registration. A second launch
    // can then reach the first window's inbox even while its GUI is starting.
    #[cfg(any(unix, windows, test))]
    let _launch = if requested.is_none() && !_paths.is_empty() {
        let guard = crate::file_open::activation::route(&root, _paths).ok();
        if _paths.is_empty() {
            return Ok(None);
        }
        guard
    } else {
        None
    };
    // Decide before taking ownership of snapshots, including the last shared copy.
    let enabled = files.is_none_or(crate::preferences::startup_restore_enabled);
    if files.is_some() {
        Runtime::register(root, requested, enabled, true).map(Some)
    } else {
        Runtime::start_with_restore(root, requested, enabled).map(Some)
    }
}

pub(crate) fn load_claim(
    path: &std::path::Path,
) -> std::io::Result<Option<crate::recovery::Session>> {
    let job = RUNTIME.get().and_then(|runtime| {
        let mut runtime = runtime.lock().unwrap();
        if runtime.restore.as_deref() == Some(path) {
            runtime.claim.take()
        } else {
            None
        }
    });
    if let Some(job) = job {
        return job
            .join()
            .map_err(|_| std::io::Error::other("Session merge stopped"))?;
    }
    crate::recovery::load(path)
}

pub(crate) fn restore_path() -> Option<PathBuf> {
    if let Some(runtime) = RUNTIME.get() {
        return runtime.lock().unwrap().restore.clone();
    }
    crate::recovery::session_path()
}

pub(crate) fn other_windows_running() -> std::io::Result<bool> {
    let Some(runtime) = RUNTIME.get() else {
        return Ok(false);
    };
    let runtime = runtime.lock().unwrap();
    let _registry = registry_lock(&runtime.root)?;
    Ok(live_windows(&runtime.root)?
        .into_iter()
        .any(|id| id != runtime.id))
}

pub(crate) fn finish(
    app: &mut crate::LiteTextApp,
) -> std::io::Result<()> {
    if let Some(runtime) = RUNTIME.get() {
        runtime.lock().unwrap().finish_workspace(
            &app.files, app.active_id, app.restore_session_on_startup, &mut app.scratch,
        )?;
    }
    Ok(())
}

pub(crate) fn finished() -> bool {
    RUNTIME.get().is_some_and(|r| r.lock().unwrap().finished)
}

/// Stable per-window namespace for scratch files that belong to this window.
/// Falls back to the process id before the runtime starts (and in unit tests).
pub(crate) fn window_key() -> Option<String> {
    if let Some(runtime) = RUNTIME.get() {
        return Some(runtime.lock().unwrap().id.clone());
    }
    WINDOW.get().cloned()
}

pub(crate) fn initialize() {
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(index) = args.iter().position(|a| a == "--litetext-window")
        && let Some(id) = args.get(index + 1).and_then(|s| s.to_str())
        && valid_id(id)
    {
        let _ = WINDOW.set(id.to_owned());
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn directory_for(id: &str) -> Option<PathBuf> {
    eframe::storage_dir("LiteText").map(|p| p.join("windows").join(id))
}

pub(crate) fn directory() -> Option<PathBuf> {
    if let Some(runtime) = RUNTIME.get() {
        let runtime = runtime.lock().unwrap();
        return Some(runtime.root.join("windows").join(&runtime.id));
    }
    directory_for(WINDOW.get()?)
}

pub(crate) fn append_arguments(command: &mut std::process::Command) {
    if let Some(runtime) = RUNTIME.get() {
        command
            .arg("--litetext-window")
            .arg(&runtime.lock().unwrap().id);
        return;
    }
    if let Some(id) = WINDOW.get() {
        command.arg("--litetext-window").arg(id);
    }
}

impl crate::LiteTextApp {
    pub(crate) fn unprotected_ids(&self) -> Vec<u64> {
        self.files
            .iter()
            .filter(|f| {
                f.has_unsaved_changes()
                    && (!f.path.as_os_str().is_empty()
                        || (!self.restore_session_on_startup && !self.has_current_draft(f)))
            })
            .map(|f| f.id)
            .collect()
    }

    pub(crate) fn needs_window_confirmation(&self, others: bool) -> bool {
        // With startup restore disabled there is no recovery snapshot to fall
        // back on, so closing the last window must ask before dropping edits.
        (!self.restore_session_on_startup || others) && !self.unprotected_ids().is_empty()
    }

    pub(crate) fn request_window_close(&mut self, ctx: &eframe::egui::Context) {
        self.finish_restore();
        use eframe::egui::ViewportCommand;
        if self.saves_busy() {
            self.saves.close_requested = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if self.pending_save.is_some()
            || self.save_failure.is_some()
            || self.reload_blocks_ui()
            || !self.finish_table_cell(ctx, true)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if self.update_restarting {
            if let Err(error) = self.backup_for_update() {
                self.io_error = Some(error.to_string());
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            return;
        }
        if !self.restore_session_on_startup {
            self.scratch_flush(None, true);
        }
        let others = match other_windows_running() {
            Ok(others) => others,
            Err(error) => {
                self.io_error = Some(format!("Unable to check running windows: {error}"));
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                return;
            }
        };
        if self.pending_window_close || self.needs_window_confirmation(others) {
            self.pending_window_close = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if !self.backup_or_report() {
            self.window_close_ready = false;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        if let Err(error) = finish(self) {
            self.window_close_ready = false;
            self.io_error = Some(format!("Unable to save final window session: {error}"));
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }

    pub(crate) fn window_close_dialog(&mut self, ctx: &eframe::egui::Context) {
        if !self.pending_window_close
            || self.large_save.is_some()
            || self.pending_save.is_some()
            || self.save_failure.is_some()
            || self.reload_blocks_ui()
        {
            return;
        }
        let t = crate::tr(self.lang);
        let mut choice = 0;
        eframe::egui::Window::new(t.save)
            .id(eframe::egui::Id::new("unsaved_window_close"))
            .collapsible(false)
            .resizable(false)
            .anchor(eframe::egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                self.close_summary(ui, &self.unprotected_ids());
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t.save_and_close).clicked() {
                        choice = 1;
                    }
                    if ui.button(t.discard).clicked() {
                        choice = 2;
                    }
                    if ui.button(t.cancel).clicked() {
                        choice = 3;
                    }
                });
            });
        self.resolve_window_close(ctx, choice);
    }

    pub(crate) fn resolve_window_close(&mut self, ctx: &eframe::egui::Context, choice: u8) {
        if choice == 0 {
            return;
        }
        if choice == 3 {
            self.saves.closing = None;
            self.pending_window_close = false;
            self.window_close_ready = false;
            return;
        }
        let ids = self.unprotected_ids();
        if choice == 1 && !self.save_before_close(&ids) {
            return;
        }
        if choice == 2 {
            // Explicit discard must stay discarded even if another window exits
            // while this confirmation is open and this becomes the last window.
            for file in std::mem::take(&mut self.files) {
                if ids.contains(&file.id) {
                    self.retire_file(file);
                } else {
                    self.files.push(file);
                }
            }
            if !self.files.iter().any(|f| Some(f.id) == self.active_id) {
                self.active_id = self.files.first().map(|f| f.id);
            }
        }
        self.pending_window_close = false;
        self.window_close_ready = true;
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
    }

    pub(crate) fn open_new_window(&mut self) {
        #[cfg(test)]
        {
            self.new_window_requested = true;
        }
        #[cfg(not(test))]
        if let Err(error) = serde_json::to_vec(self)
            .map_err(std::io::Error::from)
            .and_then(|settings| Self::spawn_new_window(settings, None))
        {
            self.io_error = Some(format!("Unable to open new window: {error}"));
        }
    }

    #[cfg(not(test))]
    pub(crate) fn spawn_new_window(
        settings: Vec<u8>,
        drop_pos: Option<[f32; 2]>,
    ) -> std::io::Result<PathBuf> {
        let root = eframe::storage_dir("LiteText")
            .ok_or_else(|| std::io::Error::other("Application storage unavailable"))?
            .join("windows");
        std::fs::create_dir_all(&root)?;
        let directory = tempfile::Builder::new()
            .prefix("window-")
            .tempdir_in(root)?;
        let id = directory
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| std::io::Error::other("Invalid window directory"))?;
        std::fs::write(directory.path().join("initial-settings.json"), settings)?;
        let mut command = std::process::Command::new(std::env::current_exe()?);
        if let Some(pos) = drop_pos {
            command.env("LITETEXT_TAB_DROP", serde_json::to_string(&(id, pos))?);
        }
        command
            .arg("--litetext-window")
            .arg(id)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        crate::windows::hide_console(&mut command);
        command.spawn()?;
        Ok(directory.keep())
    }
}

#[cfg(test)]
mod activation_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_claim_returns_only_after_a_private_session_is_durable() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("recovery/session.json");
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("unsaved".into());
        app.active_mut().unwrap().sync_draft();
        crate::recovery::store_buffers(&shared, &app.files, app.active_id, true).unwrap();
        let mut runtime = Runtime::register(dir.path().into(), None, true, true).unwrap();
        let session = runtime
            .claim
            .take()
            .unwrap()
            .join()
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(session.restore()[0].draft_text.as_deref(), Some("unsaved"));
        assert!(runtime.restore.as_ref().unwrap().is_file());
        assert!(!shared.exists());
    }

    #[test]
    fn cold_start_keeps_a_different_working_copy_for_the_same_file() {
        for mirror in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let path = root.join("same.txt");
            std::fs::write(&path, "base").unwrap();
            let mut clean = crate::LiteTextApp::default();
            clean.open_paths(vec![path.clone()]);
            let published = root.join("recovery/session.json");
            crate::recovery::store_buffers(&published, &clean.files, clean.active_id, true)
                .unwrap();
            let other = root.join("windows/other/recovery/session.json");
            let mut dirty = crate::LiteTextApp {
                scratch_dir: mirror.then(|| root.join("drafts")),
                recovery_path_override: Some(other.clone()),
                ..Default::default()
            };
            dirty.open_paths(vec![path.clone()]);
            let file = dirty.active_mut().unwrap();
            file.draft_text = Some("other edit".into());
            file.sync_draft();
            dirty.write_recovery().unwrap();
            drop(dirty);
            let mut off = Runtime::start_with_restore(root.into(), None, false).unwrap();
            assert!(off.restore.is_none() && published.is_file() && other.is_file());
            off.finish(&[], None, false).unwrap();
            let cold = Runtime::start(root.into(), None).unwrap();
            let files = crate::recovery::load(cold.restore.as_ref().unwrap())
                .unwrap()
                .unwrap()
                .restore();
            assert_eq!(files.len(), 2);
            assert_eq!(files[0].draft_text.as_deref(), Some("base"));
            assert_eq!(files[1].draft_text.as_deref(), Some("other edit"));
            assert!(files[1].path.as_os_str().is_empty());
            assert_eq!(
                files[1].source_path.as_ref(),
                Some(&path.canonicalize().unwrap())
            );
            assert!(files[1].has_unsaved_changes());
        }
    }

    #[test]
    fn windows_use_only_their_private_seed_or_the_current_profile() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        let root = temp.path().join(".litetext");
        let config = config::Files {
            data: data.clone(),
            root: root.clone(),
        };
        let private = data.join("windows/restart");
        let fresh = data.join("windows/fresh");
        std::fs::create_dir_all(&private).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(data.join("app.ron"), "legacy").unwrap();
        std::fs::write(private.join("app.ron"), "private").unwrap();
        std::fs::write(
            private.join("initial-settings.json"),
            r#"{"workspace_font_size":18}"#,
        )
        .unwrap();
        let mut startup = Startup {
            config,
            directory: fresh,
        };
        assert!(startup.seed().is_none());
        assert!(!startup.directory.join("app.ron").exists());
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join(config::LAST_SETTINGS),
            r#"{"workspace_font_size":20}"#,
        )
        .unwrap();
        assert_eq!(startup.seed().unwrap().workspace_font_size, 20.0);
        startup.directory = private;
        assert_eq!(startup.seed().unwrap().workspace_font_size, 18.0);
    }

    #[test]
    fn startup_consumes_old_snapshots_without_touching_running_windows() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("recover once".into());
        app.active_mut().unwrap().sync_draft();
        let published = root.join("recovery/session.json");
        let stale = root.join("windows/old/recovery/session.json");
        crate::recovery::store_buffers(&published, &app.files, app.active_id, true).unwrap();
        crate::recovery::store_buffers(&stale, &app.files, app.active_id, true).unwrap();
        let mut first = Runtime::start(root.to_owned(), None).unwrap();
        assert!(!published.exists());
        // The retired window directory is removed instead of left behind.
        assert!(!root.join("windows/old").exists());
        let own = first.restore.as_ref().unwrap().clone();
        assert!(crate::recovery::load(&own).unwrap().unwrap().has_files());
        let mut second = Runtime::start(root.to_owned(), Some("second")).unwrap();
        assert!(crate::recovery::load(&own).unwrap().unwrap().has_files());
        let second_session = root.join("windows/second/recovery/session.json");
        crate::recovery::store_buffers(&second_session, &app.files, app.active_id, true).unwrap();
        first.finish(&[], None, true).unwrap();
        // A non-last close no longer clears another window's snapshot.
        assert!(
            crate::recovery::load(&second_session)
                .unwrap()
                .unwrap()
                .has_files()
        );
        second.finish(&app.files, app.active_id, true).unwrap();
        let cold = Runtime::start(root.to_owned(), None).unwrap();
        let restored = crate::recovery::load(cold.restore.as_ref().unwrap())
            .unwrap()
            .unwrap();
        assert!(restored.has_files());
        assert_eq!(restored.restore().len(), 1);
    }

    #[test]
    fn retiring_snapshots_preserves_unknown_files_and_symlink_targets() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let recovery = root.join("windows/old/recovery");
        std::fs::create_dir_all(&recovery).unwrap();
        let session = recovery.join("session.json");
        std::fs::write(&session, "unrecognized recovery data").unwrap();
        let notes = recovery.join("notes.txt");
        std::fs::write(&notes, "user notes").unwrap();
        retire_inactive_snapshots(root, &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(&session).unwrap(),
            "unrecognized recovery data"
        );
        assert_eq!(std::fs::read_to_string(notes).unwrap(), "user notes");
        #[cfg(unix)]
        {
            let target = root.join("outside.json");
            crate::recovery::store_buffers(&target, &[], None, false).unwrap();
            let bytes = std::fs::read(&target).unwrap();
            let linked = root.join("windows/linked/recovery");
            std::fs::create_dir_all(&linked).unwrap();
            std::os::unix::fs::symlink(&target, linked.join("session.json")).unwrap();
            std::os::unix::fs::symlink(&target, recovery.join("before-reload-1-2.json")).unwrap();
            retire_inactive_snapshots(root, &[]).unwrap();
            assert_eq!(std::fs::read(target).unwrap(), bytes);
            assert!(recovery.join("before-reload-1-2.json").exists());
        }
    }

    #[test]
    fn simultaneous_closes_publish_one_complete_last_session() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let a = Runtime::start(root.clone(), Some("a")).unwrap();
        let b = Runtime::start(root.clone(), Some("b")).unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        std::thread::scope(|scope| {
            for (mut runtime, content) in [(a, "A"), (b, "B")] {
                let barrier = barrier.clone();
                scope.spawn(move || {
                    let mut app = crate::LiteTextApp::default();
                    app.new_document();
                    app.active_mut().unwrap().draft_text = Some(content.into());
                    app.active_mut().unwrap().sync_draft();
                    barrier.wait();
                    runtime.finish(&app.files, app.active_id, true).unwrap();
                });
            }
        });
        assert!(live_windows(&root).unwrap().is_empty());
        let files = crate::recovery::load(&root.join("recovery/session.json"))
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(files.len(), 1);
        assert!(matches!(files[0].draft_text.as_deref(), Some("A" | "B")));
    }

    #[test]
    fn registry_timeout_keeps_membership_and_retry_releases_mirrors_before_restart() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut window = Runtime::start(root.into(), None).unwrap();
        let mut app = crate::LiteTextApp {
            recovery_path_override: Some(root.join("windows").join(&window.id).join("recovery/session.json")),
            scratch_dir: Some(root.join("drafts")),
            ..Default::default()
        };
        let path = root.join("file.txt");
        std::fs::write(&path, "base").unwrap();
        app.open_paths(vec![path.clone()]);
        let file = app.active_mut().unwrap();
        file.draft_text = Some("pending".into());
        file.sync_draft();
        app.write_recovery().unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        let lock = registry_lock(root).unwrap();
        let started = std::time::Instant::now();
        let error = window.finish_workspace(&app.files,app.active_id,true,&mut app.scratch).unwrap_err();
        assert_eq!(error.kind(),std::io::ErrorKind::WouldBlock);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(!window.finished && window.lock.is_some());
        assert!(crate::scratch::claim(&mirror).is_err());
        drop(lock);
        window.finish_workspace(&app.files,app.active_id,true,&mut app.scratch).unwrap();
        assert!(live_windows(root).unwrap().is_empty());
        assert!(crate::scratch::claim(&mirror).is_ok());
        let next = Runtime::start(root.into(),None).unwrap();
        let mut restored = crate::LiteTextApp {
            recovery_path_override: next.restore.clone(),
            scratch_dir: app.scratch_dir.clone(),
            ..Default::default()
        };
        restored.restore_session();
        assert_eq!(restored.files.len(),1);
        assert_eq!(restored.active().unwrap().draft_text.as_deref(),Some("pending"));
        assert_eq!(std::fs::read(path).unwrap(),b"base");
    }

    #[test]
    fn failed_final_snapshot_keeps_membership_and_can_retry() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let mut runtime = Runtime::start(root.clone(), None).unwrap();
        std::fs::write(root.join("recovery"), "blocked").unwrap();
        assert!(runtime.finish(&[], None, true).is_err());
        assert!(!runtime.finished);
        assert_eq!(live_windows(&root).unwrap(), vec![runtime.id.clone()]);
        std::fs::remove_file(root.join("recovery")).unwrap();
        runtime.finish(&[], None, true).unwrap();
        assert!(runtime.finished);
        assert!(live_windows(&root).unwrap().is_empty());
    }

    #[test]
    fn failed_backup_cancels_close_without_discarding_buffers() {
        let temp = tempfile::tempdir().unwrap();
        let blocked = temp.path().join("blocked");
        std::fs::write(&blocked, "not a directory").unwrap();
        let mut app = crate::LiteTextApp {
            recovery_path_override: Some(blocked.join("session.json")),
            window_close_ready: true,
            ..Default::default()
        };
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("keep this".into());
        let ctx = eframe::egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| app.request_window_close(ctx));
        assert!(
            output.viewport_output[&eframe::egui::ViewportId::ROOT]
                .commands
                .contains(&eframe::egui::ViewportCommand::CancelClose)
        );
        assert!(app.io_error.is_some());
        assert!(!app.window_close_ready);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("keep this")
        );
    }

    #[test]
    fn a_crashed_snapshot_is_merged_with_the_clean_close() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("previous session".into());
        let published = root.join("recovery/session.json");
        crate::recovery::store_buffers(&published, &app.files, app.active_id, true).unwrap();
        let mut cold = Runtime::start(root.clone(), None).unwrap();
        let claimed = cold.restore.as_ref().unwrap();
        assert_ne!(claimed, &published);
        assert!(crate::recovery::load(claimed).unwrap().unwrap().has_files());
        // A second window crashes during this run, before the clean close.
        let stale = root.join("windows/stale/recovery/session.json");
        crate::recovery::store_buffers(&stale, &app.files, app.active_id, true).unwrap();
        cold.finish(&[], None, true).unwrap();
        let next = Runtime::start(root, None).unwrap();
        let files = crate::recovery::load(next.restore.as_ref().unwrap())
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].draft_text.as_deref(), Some("previous session"));
    }

    #[test]
    fn clean_close_and_crash_snapshots_merge_without_losing_tabs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_owned();
        let published = root.join("recovery/session.json");
        let mut clean = crate::LiteTextApp::default();
        clean.new_document();
        clean.active_mut().unwrap().draft_text = Some("clean tab".into());
        crate::recovery::store_buffers(&published, &clean.files, clean.active_id, true).unwrap();
        let mut crashed = crate::LiteTextApp::default();
        crashed.new_document();
        crashed.active_mut().unwrap().draft_text = Some("newer unsaved crash content".into());
        crashed.active_mut().unwrap().sync_draft();
        let crashed_session = root.join("windows/crashed/recovery/session.json");
        crate::recovery::store_buffers(&crashed_session, &crashed.files, crashed.active_id, true)
            .unwrap();
        let next = Runtime::start(root, None).unwrap();
        let files = crate::recovery::load(next.restore.as_ref().unwrap())
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(files.len(), 2);
        // The published snapshot is the newest source, so its tab comes first.
        assert_eq!(files[0].draft_text.as_deref(), Some("clean tab"));
        assert!(
            files
                .iter()
                .any(|file| file.draft_text.as_deref() == Some("newer unsaved crash content"))
        );
    }

    #[test]
    fn tabs_from_every_closed_window_are_merged() {
        for first_is_a in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().to_owned();
            let mut a = Runtime::start(root.clone(), None).unwrap();
            let mut b = Runtime::start(root.clone(), Some("window-b")).unwrap();
            assert_eq!(live_windows(&root).unwrap().len(), 2);
            assert!(b.restore.is_none());
            let mut app_a = crate::LiteTextApp::default();
            app_a.new_document();
            app_a.active_mut().unwrap().draft_text = Some("temporary A".into());
            app_a.active_mut().unwrap().sync_draft();
            let mut app_b = crate::LiteTextApp::default();
            app_b.new_document();
            app_b.active_mut().unwrap().draft_text = Some("temporary B".into());
            app_b.active_mut().unwrap().sync_draft();
            if first_is_a {
                a.finish(&app_a.files, app_a.active_id, true).unwrap();
                b.finish(&app_b.files, app_b.active_id, true).unwrap();
            } else {
                b.finish(&app_b.files, app_b.active_id, true).unwrap();
                a.finish(&app_a.files, app_a.active_id, true).unwrap();
            }
            assert!(live_windows(&root).unwrap().is_empty());
            // Every normal close keeps its own snapshot until the next launch.
            for (runtime, app) in [(&a, &app_a), (&b, &app_b)] {
                let session = crate::recovery::load(
                    &root
                        .join("windows")
                        .join(&runtime.id)
                        .join("recovery/session.json"),
                )
                .unwrap()
                .unwrap();
                assert_eq!(session.restore().len(), app.files.len());
            }
            let cold = Runtime::start(root.clone(), None).unwrap();
            let files = crate::recovery::load(cold.restore.as_ref().unwrap())
                .unwrap()
                .unwrap()
                .restore();
            assert_eq!(files.len(), 2);
            let first = if first_is_a {
                "temporary B"
            } else {
                "temporary A"
            };
            assert_eq!(files[0].draft_text.as_deref(), Some(first));
            assert!(
                files
                    .iter()
                    .any(|file| file.draft_text.as_deref() == Some("temporary A"))
            );
            assert!(
                files
                    .iter()
                    .any(|file| file.draft_text.as_deref() == Some("temporary B"))
            );
            let extra = Runtime::start(root, None).unwrap();
            assert!(
                extra.restore.is_none(),
                "a second launch while running must not restore the previous session"
            );
        }
    }

    #[test]
    fn pruning_window_directories_keeps_unknown_content() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let empty = r#"{"version":2,"active_id":null,"files":[]}"#;
        std::fs::create_dir_all(root.join("windows/keepme/recovery")).unwrap();
        std::fs::write(root.join("windows/keepme/recovery/session.json"), empty).unwrap();
        std::fs::write(root.join("windows/keepme/notes.txt"), "user data").unwrap();
        std::fs::create_dir_all(root.join("windows/plain/recovery")).unwrap();
        std::fs::write(root.join("windows/plain/recovery/session.json"), empty).unwrap();
        std::fs::write(root.join("windows/plain/app.ron"), "settings").unwrap();
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("still open".into());
        std::fs::create_dir_all(root.join("windows/crashed/recovery")).unwrap();
        crate::recovery::store_buffers(
            &root.join("windows/crashed/recovery/session.json"),
            &app.files,
            app.active_id,
            true,
        )
        .unwrap();
        std::fs::create_dir_all(root.join("windows/malformed/recovery")).unwrap();
        std::fs::write(
            root.join("windows/malformed/recovery/session.json"),
            "not json",
        )
        .unwrap();
        prune_window_directories(root, &[]).unwrap();
        assert!(
            root.join("windows/keepme").exists(),
            "unknown files keep the directory"
        );
        assert!(!root.join("windows/plain").exists());
        assert!(
            root.join("windows/crashed").exists(),
            "a populated snapshot is never deleted"
        );
        assert!(
            root.join("windows/malformed").exists(),
            "a damaged snapshot is preserved"
        );
    }

    #[test]
    fn window_confirmation_only_for_modified_linked_files_and_choices_are_safe() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("local.txt");
        std::fs::write(&path, "original").unwrap();
        let ctx = eframe::egui::Context::default();
        let mut app = crate::LiteTextApp {
            recovery_path_override: Some(temp.path().join("session.json")),
            ..Default::default()
        };
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("temporary must not prompt".into());
        app.active_mut().unwrap().sync_draft();
        assert!(!app.needs_window_confirmation(true));
        app.open_paths(vec![path.clone()]);
        assert!(!app.needs_window_confirmation(true));
        app.active_mut().unwrap().draft_text = Some("modified".into());
        app.active_mut().unwrap().sync_draft();
        assert!(app.needs_window_confirmation(true));
        assert!(
            !app.needs_window_confirmation(false),
            "recovery still covers the last window"
        );
        app.restore_session_on_startup = false;
        assert!(
            app.needs_window_confirmation(false),
            "without a recovery snapshot the last window must ask before dropping edits"
        );
        app.restore_session_on_startup = true;
        assert!(!app.needs_window_confirmation(false));
        app.pending_window_close = true;
        app.resolve_window_close(&ctx, 3);
        assert!(!app.pending_window_close && !app.window_close_ready);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("modified")
        );
        app.pending_window_close = true;
        app.resolve_window_close(&ctx, 1);
        assert!(app.window_close_ready);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "modified");
        app.window_close_ready = false;
        app.active_mut().unwrap().draft_text = Some("discard this".into());
        app.active_mut().unwrap().sync_draft();
        app.pending_window_close = true;
        app.resolve_window_close(&ctx, 2);
        assert!(app.window_close_ready);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "modified");
        assert_eq!(app.files.len(), 1);
        assert_eq!(
            app.files[0].draft_text.as_deref(),
            Some("temporary must not prompt")
        );
    }

    #[test]
    fn updater_restart_preserves_own_session_and_crash_restores_one_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("unsaved after crash".into());
        app.active_mut().unwrap().sync_draft();
        let runtime = Runtime::start(temp.path().to_owned(), Some("window-restart")).unwrap();
        let snapshot = temp
            .path()
            .join("windows/window-restart/recovery/session.json");
        crate::recovery::store_buffers(&snapshot, &app.files, app.active_id, true).unwrap();
        drop(runtime); // crash/update handoff, not a normal close
        let restarted = Runtime::start(temp.path().to_owned(), Some("window-restart")).unwrap();
        assert_eq!(restarted.restore, Some(snapshot.clone()));
        drop(restarted);
        let cold = Runtime::start(temp.path().to_owned(), None).unwrap();
        assert_ne!(cold.restore.as_ref(), Some(&snapshot));
        let restored = crate::recovery::load(cold.restore.as_ref().unwrap())
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(
            restored[0].draft_text.as_deref(),
            Some("unsaved after crash")
        );
        assert!(restore_path().is_some()); // production entry is also used by test builds
    }
    #[test]
    fn window_ids_cannot_escape_independent_storage() {
        for id in ["../x", "a/b", "a\\b", "", ".", "a b"] {
            assert!(!valid_id(id));
        }
        assert!(valid_id("window-aB09_x"));
        assert_ne!(directory_for("window-a"), directory_for("window-b"));
    }

    #[test]
    fn new_window_settings_seed_has_no_workspaces_and_recovery_is_independent() {
        let temp = tempfile::tempdir().unwrap();
        let original_path = temp.path().join("original.jsonl");
        std::fs::write(&original_path, "original").unwrap();
        let mut original = crate::LiteTextApp {
            recovery_path_override: Some(temp.path().join("first/session.json")),
            ..Default::default()
        };
        original.open_paths(vec![original_path.clone()]);
        original.active_mut().unwrap().draft_text = Some("first unsaved".into());
        original.active_mut().unwrap().sync_draft();
        original.workspace_font_size = 20.0;
        assert!(original.backup_or_report());
        let mut next: crate::LiteTextApp =
            serde_json::from_slice(&serde_json::to_vec(&original).unwrap()).unwrap();
        assert!(next.files.is_empty());
        assert_eq!(next.workspace_font_size, 20.0);
        next.recovery_path_override = Some(temp.path().join("second/session.json"));
        next.restore_session();
        assert!(next.files.is_empty());
        next.new_document();
        next.active_mut().unwrap().draft_text = Some("second unsaved".into());
        next.active_mut().unwrap().sync_draft();
        assert!(next.backup_or_report());
        let first = crate::recovery::load(&original.recovery_path_override.unwrap())
            .unwrap()
            .unwrap()
            .restore();
        let second = crate::recovery::load(&next.recovery_path_override.unwrap())
            .unwrap()
            .unwrap()
            .restore();
        assert_eq!(first[0].draft_text.as_deref(), Some("first unsaved"));
        assert_eq!(second[0].draft_text.as_deref(), Some("second unsaved"));
        assert_eq!(std::fs::read_to_string(original_path).unwrap(), "original");
    }
}
