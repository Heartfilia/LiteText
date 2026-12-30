//! Explorer starts another process for each Open. Ask the live windows in
//! this user's registry to reveal matching tabs before registering a new one.
//! Only path fingerprints cross the inbox: a request can never open a file,
//! run a command, or replace a working copy in the receiving process.
use crate::{LiteTextApp, linkage, new_window};
use eframe::egui::{Context, ViewportCommand};
use fs2::FileExt;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) const PREFIX: &str = "activate-v1-";
type Key = [u8; 32];

// Both the loader and Save As store resolved paths. On Windows canonicalize
// resolves aliases and obtains the case-preserving final name from the OS.
fn key(resolved: &Path) -> Key {
    Sha256::digest(resolved.as_os_str().as_encoded_bytes()).into()
}

/// Keep the launch lock until Runtime::start has registered any remaining
/// paths. Never wait for the UI while holding the window registry lock.
pub(crate) fn route(root: &Path, paths: &mut Vec<PathBuf>) -> io::Result<fs::File> {
    fs::create_dir_all(root)?;
    let guard = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("file-open.lock"))?;
    crate::config::lock_for(&guard, Duration::from_secs(10))?;
    let windows = {
        let _registry = new_window::registry_lock_for(root, Duration::from_secs(10))?;
        new_window::live_windows(root)?
    };
    if windows.is_empty() {
        return Ok(guard);
    }

    let resolved: Vec<_> = paths.iter().map(|path| linkage::resolved(path)).collect();
    let keys: Vec<_> = resolved.iter().map(|path| key(path)).collect();
    let mut handled = vec![false; keys.len()];
    // A sleeping or busy window must not delay replies from other windows.
    let mut dirs: Vec<_> = windows
        .iter()
        .map(|id| root.join("windows").join(id))
        .collect::<Vec<_>>();
    dirs.sort_by_key(|dir| !dir.join(new_window::ACTIVE).is_file());
    let mut pending: Vec<_> = dirs
        .into_iter()
        .filter_map(|dir| {
            let active = dir.join(new_window::ACTIVE).is_file();
            dir.join(new_window::ACTIVATION)
                .is_file()
                .then_some((active, dir))
        })
        .filter_map(|(active, dir)| query(&dir, &keys, Some(&resolved), active).ok())
        .collect();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !pending.is_empty() && Instant::now() < deadline {
        pending.retain(|(_, offer)| {
            let path = offer.path().join("reply");
            let Ok(file) = fs::File::open(path) else {
                return true;
            };
            let mut bytes = Vec::new();
            if file
                .take(keys.len() as u64 + 1)
                .read_to_end(&mut bytes)
                .is_ok()
                && bytes.len() == keys.len()
                && bytes.iter().all(|&b| b <= 2)
            {
                #[cfg(all(windows, not(test)))]
                if bytes.contains(&1)
                    && let Some(dir) = offer.path().parent()
                {
                    foreground(dir);
                }
                for (flag, answer) in handled.iter_mut().zip(bytes) {
                    *flag |= answer != 0;
                }
            }
            false
        });
        if pending.is_empty() || handled.iter().all(|&flag| flag) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Closed, incompatible or unresponsive windows never swallow a path.
    let mut flags = handled.into_iter();
    paths.retain(|_| flags.next() != Some(true));
    Ok(guard)
}

fn query(
    dir: &Path,
    keys: &[Key],
    paths: Option<&[PathBuf]>,
    accept_new: bool,
) -> io::Result<(fs::File, tempfile::TempDir)> {
    let offer = tempfile::Builder::new().prefix(PREFIX).tempdir_in(dir)?;
    let dir = offer.path();
    let lease = fs::File::create_new(dir.join("lease"))?;
    lease.try_lock_exclusive()?;
    fs::write(dir.join("keys"), keys.as_flattened())?;
    if let Some(paths) = paths {
        fs::write(dir.join("paths"), serde_json::to_vec(paths).map_err(io::Error::other)?)?;
    }
    if accept_new { fs::File::create_new(dir.join("accept-new"))?; }
    fs::File::create_new(dir.join("ready"))?;
    Ok((lease, offer))
}

// The new Explorer process has foreground permission. Windows may deny a
// focus request made by the old background process alone.
#[cfg(all(windows, not(test)))]
fn foreground(dir: &Path) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    };
    let Some(hwnd) = crate::tab_transfer::registered_window(dir) else {
        return;
    };
    // SAFETY: USER32 validates this opaque HWND. No cross-process pointers.
    unsafe {
        if IsIconic(hwnd as _) != 0 {
            ShowWindowAsync(hwnd as _, SW_RESTORE);
        }
        SetForegroundWindow(hwnd as _);
    }
}

pub(crate) struct Request {
    dir: PathBuf,
    keys: Vec<Key>,
    paths: Option<Vec<PathBuf>>,
    accept_new: bool,
}

impl Request {
    pub(crate) fn read(dir: &Path) -> io::Result<Self> {
        // Bounded by the Windows command-line length (32,767 UTF-16 units).
        const MAX: u64 = 32 * 16_384;
        let mut data = Vec::new();
        fs::File::open(dir.join("keys"))?
            .take(MAX + 1)
            .read_to_end(&mut data)?;
        let (keys, tail) = data.as_chunks::<32>();
        if keys.is_empty() || !tail.is_empty() {
            return Err(io::Error::other("Invalid activation request"));
        }
        let paths = match fs::symlink_metadata(dir.join("paths")) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX => {
                let bytes = fs::read(dir.join("paths"))?;
                let paths: Vec<PathBuf> = serde_json::from_slice(&bytes)
                    .map_err(|_| io::Error::other("Invalid activation paths"))?;
                if paths.len() != keys.len() || paths.iter().any(|path| !path.is_absolute()) {
                    return Err(io::Error::other("Invalid activation paths"));
                }
                let valid = paths.iter().zip(keys).all(|(path, fingerprint)| key(path) == *fingerprint);
                if !valid { return Err(io::Error::other("Activation path fingerprint mismatch")); }
                Some(paths)
            }
            Ok(_) => return Err(io::Error::other("Invalid activation paths")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            dir: dir.to_owned(),
            keys: keys.to_owned(),
            paths,
            accept_new: fs::symlink_metadata(dir.join("accept-new")).is_ok_and(|meta| meta.is_file()),
        })
    }

    fn reply(&self, flags: &[u8]) -> io::Result<()> {
        let mut out = tempfile::NamedTempFile::new_in(&self.dir)?;
        out.write_all(flags)?;
        out.persist(self.dir.join("reply"))?;
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct State {
    requests: Vec<Request>,
    reveal: Option<Key>,
}

impl State {
    pub(crate) fn push(&mut self, request: Request) {
        self.requests.push(request);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.reveal.is_none()
    }

    pub(crate) fn poll(&mut self, app: &mut LiteTextApp, ctx: &Context) {
        let closing = app.update_restarting
            || new_window::finished()
            || ctx.input(|i| i.viewport().close_requested());
        let mut tabs = HashMap::new();
        if !closing {
            for file in &app.files {
                if !file.path.as_os_str().is_empty() {
                    tabs.insert(key(&file.path), Some(file.id));
                }
                if let Some(path) = &file.scratch_path {
                    tabs.insert(key(path), Some(file.id));
                }
            }
            for path in app.pending_open_paths() {
                tabs.entry(key(path)).or_insert(None);
            }
        }
        let focused = ctx.input(|input| input.focused);
        self.requests.retain(|request| {
            let flags: Vec<_> = request
                .keys
                .iter()
                .map(|k| {
                    if tabs.contains_key(k) { 1 }
                    else if request.accept_new && focused { 2 }
                    else { 0 }
                })
                .collect();
            // A queued explicit open can be acknowledged immediately, even
            // while a large session is restoring. Other tabs aren't known yet.
            if !closing && app.restoring() && flags.contains(&0) {
                return true;
            }
            if request.reply(&flags).is_ok()
                && let Some(&matched) = request.keys.iter().rev().find(|k| tabs.contains_key(*k))
            {
                self.reveal = Some(matched);
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            if request.accept_new && let Some(paths) = &request.paths {
                let paths: Vec<_> = paths
                    .iter()
                    .zip(&flags)
                    .filter_map(|(path, flag)| (*flag == 2).then_some(path.clone()))
                    .collect();
                if !paths.is_empty() {
                    app.open_paths(paths);
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
            }
            false
        });
        let Some(target) = self.reveal else { return };
        match tabs.get(&target).copied() {
            None => self.reveal = None, // Closed, cancelled, failed or saved under another name.
            Some(None) => {}            // The existing background read will wake us.
            Some(Some(id)) => {
                if app.active_id != Some(id) {
                    if app.shortcuts_blocked()
                        || app.tab_drag.is_some()
                        || !app.finish_table_cell(ctx, true)
                    {
                        return;
                    }
                    app.focus_opened(id, true);
                } else {
                    app.reveal_tab = Some(id);
                }
                self.reveal = None;
            }
        }
    }
}
