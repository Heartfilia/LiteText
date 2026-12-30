//! One independent process per window. The sender owns the temporary offer
//! until the receiver has installed the buffer and committed its recovery data.
mod native;
mod packet;
#[cfg(test)]
mod tests;
mod watch;

use crate::{Lang, LiteTextApp, LoadedFile, new_window};
use eframe::egui::{self, Context, Event, PointerButton, Pos2};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, mpsc},
    time::{Duration, Instant},
};

const WINDOW: &str = "tab-window-v1";
const OFFER: &str = "tab-offer-v1-";
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct State {
    native_id: Option<u64>,
    directory: Option<PathBuf>,
    inbox: Option<Inbox>,
    deferred_release: Option<Event>,
    sending: Option<mpsc::Receiver<io::Result<Pending>>>,
    pending: Option<Pending>,
    #[cfg(any(unix, windows, test))]
    activation: crate::file_open::activation::State,
    #[cfg(test)]
    pub(crate) outside: Option<(u64, Pos2)>,
}

// A sleeping window should not have to redraw the editor to check for tabs.
// A disconnected stop channel prevents further claims after shutdown.
struct Inbox {
    _stop: mpsc::Sender<()>,
    wake: Arc<OnceLock<Context>>,
    ready: mpsc::Receiver<Incoming>,
}

struct Incoming {
    path: PathBuf,
    payload: Payload,
}

enum Payload {
    Tab(io::Result<Box<packet::Prepared>>),
    #[cfg(any(unix, windows, test))]
    Activate(crate::file_open::activation::Request),
}

impl Inbox {
    fn start(dir: PathBuf, expecting_drop: bool) -> io::Result<Self> {
        let (stop, lifetime) = mpsc::channel();
        let (send, ready) = mpsc::sync_channel(1);
        let wake = Arc::new(OnceLock::<Context>::new());
        let ui = Arc::downgrade(&wake);
        std::thread::Builder::new()
            .name("tab-inbox".into())
            .spawn(move || {
                let start = Instant::now();
                // Arm before the first scan so an offer racing registration
                // cannot slip between the scan and the wait.
                let mut watch = watch::Watch::new(&dir).ok();
                let mut waiting = expecting_drop;
                let mut writing_since = None;
                loop {
                    if lifetime.try_recv() != Err(mpsc::TryRecvError::Empty) {
                        return;
                    }
                    let mut writing = false;
                    for offer in scan_offers(&dir, &mut writing) {
                        waiting = false;
                        if send.send(offer).is_err() {
                            return;
                        }
                        if let Some(ui) = ui.upgrade()
                            && let Some(ctx) = ui.get()
                        {
                            ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                    }
                    // The notification reports the new *directory*. Its nested
                    // ready marker may arrive later, including from v0.5.2.
                    // Bound retries so an abandoned directory can't keep us busy.
                    if !writing {
                        writing_since = None;
                    }
                    let preparing = writing
                        && writing_since.get_or_insert_with(Instant::now).elapsed() < TIMEOUT;
                    let fast = waiting && start.elapsed() < Duration::from_secs(2);
                    if !fast
                        && !preparing
                        && let Some(listener) = &mut watch
                    {
                        if listener.wait(Duration::from_secs(2)).is_ok() {
                            continue;
                        }
                        watch = None;
                    }
                    // Unsupported filesystem or failed watcher: retain the
                    // previous polling protocol, independent of UI redraws.
                    if lifetime.recv_timeout(Duration::from_millis(if fast { 8 } else { 120 }))
                        != Err(mpsc::RecvTimeoutError::Timeout)
                    {
                        return;
                    }
                }
            })?;
        Ok(Self {
            _stop: stop,
            wake,
            ready,
        })
    }
}

impl State {
    // A detached window can index its document while the OS creates the window
    // and GL context. The first update drains results queued before a UI existed.
    pub(crate) fn for_drop() -> Self {
        let directory = new_window::directory();
        let inbox = directory
            .clone()
            .and_then(|dir| Inbox::start(dir, true).ok());
        Self {
            directory,
            inbox,
            ..Self::default()
        }
    }
}

fn scan_offers<'a>(dir: &'a Path, writing: &'a mut bool) -> impl Iterator<Item = Incoming> + 'a {
    use fs2::FileExt;
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(move |entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let tab = name.starts_with(OFFER);
            #[cfg(any(unix, windows, test))]
            let supported = tab || name.starts_with(crate::file_open::activation::PREFIX);
            if !supported || !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let path = entry.path();
            let ready = path.join("ready");
            if !ready.is_file() {
                *writing |= !path.join("claimed").exists();
                return None;
            }
            // Never replay a leftover offer after a sender crash or restart.
            let lease = fs::File::open(path.join("lease")).ok()?;
            let error = lease.try_lock_exclusive().err()?;
            if error.raw_os_error() != fs2::lock_contended_error().raw_os_error() {
                return None;
            }
            fs::rename(ready, path.join("claimed")).ok()?;
            #[cfg(any(unix, windows, test))]
            if !tab {
                let request = crate::file_open::activation::Request::read(&path).ok()?;
                return Some(Incoming {
                    path,
                    payload: Payload::Activate(request),
                });
            }
            let payload = Payload::Tab(packet::read(&path).map(Box::new));
            Some(Incoming { path, payload })
        })
}

#[cfg(test)]
fn claim_offers(dir: &Path) -> Vec<Incoming> {
    scan_offers(dir, &mut false).collect()
}

struct Pending {
    id: u64,
    version: (u64, u64, u64),
    start: Instant,
    _lease: fs::File,
    offer: tempfile::TempDir,
}

impl Pending {
    fn publish(
        target: &Path,
        id: u64,
        version: (u64, u64, u64),
        snapshot: packet::Snapshot,
    ) -> io::Result<Self> {
        use fs2::FileExt;
        let _timing = crate::timing::phase("tab.write_offer");
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let offer = builder.prefix(OFFER).tempdir_in(target)?;
        let path = offer.path();
        snapshot.write(path)?;
        let lease = fs::File::create_new(path.join("lease"))?;
        lease.try_lock_exclusive()?;
        fs::File::create_new(path.join("ready"))?;
        Ok(Self {
            id,
            version,
            start: Instant::now(),
            _lease: lease,
            offer,
        })
    }
}

fn version(file: &LoadedFile) -> (u64, u64, u64) {
    (
        file.content_revision,
        file.editor_state.large.revision,
        file.saved_generation,
    )
}

pub(crate) fn startup_position() -> Option<[f32; 2]> {
    let (id, pos): (String, [f32; 2]) =
        serde_json::from_str(&std::env::var("LITETEXT_TAB_DROP").ok()?).ok()?;
    (id == new_window::window_key()?
        && pos.iter().all(|p| p.is_finite())
        && new_window::restore_path().is_none())
    .then_some(pos)
}

fn live_target(root: &Path, hit: u64) -> io::Result<Option<PathBuf>> {
    let _lock = new_window::registry_lock(root)?;
    for id in new_window::live_windows(root)? {
        let dir = root.join("windows").join(id);
        if registered_window(&dir) == Some(hit) {
            return Ok(Some(dir));
        }
    }
    Ok(None)
}

pub(crate) fn registered_window(dir: &Path) -> Option<u64> {
    fs::read_to_string(dir.join(WINDOW)).ok()?.parse().ok()
}

// This is a live window number, not recovery data. Publish atomically for
// other instances, without waiting for a durable disk sync on the first frame.
fn register_window(dir: &Path, id: u64) -> io::Result<()> {
    use std::io::Write;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    write!(temp, "{id}")?;
    temp.persist(dir.join(WINDOW)).map_err(|err| err.error)?;
    Ok(())
}

impl LiteTextApp {
    // egui-winit discards button-up after CursorLeft if there has not been a
    // new CursorMoved. Repair only an already captured tab gesture.
    pub(crate) fn tab_drag_input(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        if let Some(release) = self.tab_transfer.deferred_release.take() {
            raw.events.insert(0, release);
            return;
        }
        if !raw.focused || !ctx.input(|i| i.pointer.primary_down()) {
            return;
        }
        let Some(id) = self.tab_transfer.native_id else {
            return;
        };
        let gone = raw
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                Event::PointerGone => Some(true),
                Event::PointerButton {
                    button: PointerButton::Primary,
                    pressed: false,
                    pos,
                    ..
                } => Some(!ctx.screen_rect().contains(*pos)),
                Event::PointerMoved(pos) => Some(!ctx.screen_rect().contains(*pos)),
                _ => None,
            })
            .unwrap_or_else(|| {
                ctx.input(|i| {
                    i.pointer
                        .latest_pos()
                        .is_none_or(|p| !i.screen_rect().contains(p))
                })
            });
        if !gone {
            return;
        }
        // A fast vertical movement can cross the title bar before egui has
        // seen a single movement beyond its drag threshold.
        let starting = self.tab_drag.is_none();
        if starting
            && !self.files.iter().any(|f| {
                !f.pinned
                    && ctx
                        .read_response(self.tab_widget_id(f.id))
                        .is_some_and(|r| r.is_pointer_button_down_on())
            })
        {
            return;
        }
        if let Some((pos, down)) = native::pointer(id, ctx) {
            repair_input(raw, pos, down);
        }
        if starting && let Some(release) = defer_fast_release(raw, ctx.screen_rect()) {
            self.tab_transfer.deferred_release = Some(release);
            ctx.request_repaint();
        }
    }

    pub(crate) fn drop_tab_outside(&mut self, ctx: &Context, id: u64, pos: Pos2) {
        #[cfg(test)]
        if self.tab_transfer.directory.is_none() {
            self.tab_transfer.outside = Some((id, pos));
            return;
        }
        if self.tab_transfer.sending.is_some()
            || self.tab_transfer.pending.is_some()
            || self.reload_in_progress(id)
            || self.update_restarting
        {
            return;
        }
        let result = self.send_tab(ctx, id, pos);
        if let Err(error) = result {
            self.tab_move_error(&error.to_string());
        }
    }

    fn send_tab(
        &mut self,
        ctx: &Context,
        id: u64,
        pos: Pos2,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = self
            .tab_transfer
            .directory
            .as_ref()
            .ok_or("Missing window directory")?;
        let root = dir
            .parent()
            .and_then(Path::parent)
            .ok_or("Missing window registry")?
            .to_owned();
        let hit = if let Some(own) = self.tab_transfer.native_id {
            let hit = native::hit().ok_or("Cannot identify drop target")?;
            if hit == own {
                return Ok(());
            } // title bar or window border
            Some(hit)
        } else {
            None
        };
        let origin = ctx
            .input(|i| i.viewport().inner_rect.map(|rect| rect.min))
            .unwrap_or_default();
        let point = origin + pos.to_vec2() - egui::vec2(80.0, 18.0);
        #[cfg(target_os = "macos")]
        let point = native::drop_position(ctx.screen_rect().size()).unwrap_or(point);
        let settings = serde_json::to_vec(self)?;
        self.queue_offer(ctx, id, move || {
            if let Some(hit) = hit
                && let Some(dir) = live_target(&root, hit)?
            {
                return Ok(dir);
            }
            #[cfg(not(test))]
            {
                Self::spawn_new_window(settings, Some([point.x, point.y]))
            }
            #[cfg(test)]
            {
                let _ = (point, settings);
                Err(io::Error::other("No native launch in tests"))
            }
        })?;
        Ok(())
    }

    fn queue_offer(
        &mut self,
        ctx: &Context,
        id: u64,
        target: impl FnOnce() -> io::Result<PathBuf> + Send + 'static,
    ) -> io::Result<()> {
        let _timing = crate::timing::phase("tab.capture");
        let file = self
            .files
            .iter()
            .find(|f| f.id == id && !f.pinned)
            .ok_or_else(|| io::Error::other("Missing tab"))?;
        let version = version(file);
        let snapshot = packet::Snapshot::capture(ctx, file)?;
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("tab-outbox".into())
            .spawn(move || {
                let result = target().and_then(|dir| Pending::publish(&dir, id, version, snapshot));
                if send.send(result).is_ok() {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            })?;
        self.tab_transfer.sending = Some(receive);
        Ok(())
    }

    fn tab_move_error(&mut self, reason: &str) {
        let prefix = if self.lang == Lang::ZhCn {
            "未移除原标签"
        } else {
            "Original tab retained"
        };
        self.io_error = Some(format!("{prefix}: {reason}"));
    }

    pub(crate) fn poll_tab_transfer(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.tab_transfer.directory.is_none()
            && let Some(dir) = new_window::directory()
        {
            self.tab_transfer.inbox = Inbox::start(dir.clone(), false).ok();
            self.tab_transfer.directory = Some(dir);
        }
        new_window::mark_active(ctx.input(|input| input.focused));
        // AppKit may not assign a window number until the first presentation.
        if let Some(dir) = &self.tab_transfer.directory
            && let Some(id) = native::id(frame)
            && self.tab_transfer.native_id != Some(id)
        {
            self.tab_transfer.native_id = Some(id);
            if let Err(error) = register_window(dir, id) {
                self.io_error = Some(format!("Tab registration: {error}"));
            }
        }
        // Install any incoming tabs before deciding whether this window is empty.
        if let Some(inbox) = &self.tab_transfer.inbox {
            inbox.wake.get_or_init(|| ctx.clone());
            if let Ok(offer) = inbox.ready.try_recv() {
                self.receive_offers(ctx, [offer]);
            }
        } else if let Some(dir) = self.tab_transfer.directory.clone() {
            self.receive_offers(ctx, scan_offers(&dir, &mut false));
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.finish_offer(ctx);
        #[cfg(any(unix, windows, test))]
        self.poll_file_activation(ctx);
    }

    fn finish_offer(&mut self, ctx: &Context) {
        if let Some(receiver) = &self.tab_transfer.sending {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err(io::Error::other("Tab transfer worker stopped"))
                }
            };
            self.tab_transfer.sending = None;
            match result {
                Ok(pending) => self.tab_transfer.pending = Some(pending),
                Err(error) => self.tab_move_error(&error.to_string()),
            }
        }
        let Some(pending) = &self.tab_transfer.pending else {
            return;
        };
        let path = pending.offer.path();
        let accepted = path.join("accepted").is_file();
        if !accepted && !path.join("rejected").is_file() && pending.start.elapsed() < TIMEOUT {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        let pending = self.tab_transfer.pending.take().unwrap();
        if !accepted {
            let reason =
                fs::read_to_string(pending.offer.path().join("rejected")).unwrap_or_else(|_| {
                    if self.lang == Lang::ZhCn {
                        "目标窗口未响应".into()
                    } else {
                        "Window timed out".into()
                    }
                });
            self.tab_move_error(&reason);
            return;
        }
        let Some(index) = self.files.iter().position(|f| f.id == pending.id) else {
            return;
        };
        let file = &self.files[index];
        if file.pinned
            || version(file) != pending.version
            || self.reload_in_progress(file.id)
            || self.shortcuts_blocked()
        {
            self.tab_move_error(if self.lang == Lang::ZhCn {
                "传输期间源标签已变化或正在使用，目标窗口保留副本"
            } else {
                "Tab changed or busy; destination has a copy"
            });
            return;
        }
        let file = self.files.remove(index);
        let active = self.active_id;
        if active == Some(file.id) {
            self.active_id = self
                .files
                .get(index)
                .or_else(|| self.files.last())
                .map(|f| f.id);
        }
        if !self.backup_or_report() {
            self.active_id = active;
            self.files.insert(index, file);
            return;
        }
        if active == Some(file.id) {
            self.selection = None;
            self.drag_anchor = None;
            self.focus_editor = self.active_id;
        }
        self.retire_file(file);
        if self.files.is_empty()
            && !self.opening_files()
            && !ctx.input(|i| i.viewport().close_requested())
        {
            // Go through the normal close handler and session finalization.
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn receive_offers(&mut self, ctx: &Context, offers: impl IntoIterator<Item = Incoming>) {
        for Incoming { path, payload } in offers {
            if !path.join("claimed").is_file() {
                continue;
            }
            let result = match payload {
                Payload::Tab(tab) => tab.and_then(|tab| self.accept_tab(ctx, *tab)),
                #[cfg(any(unix, windows, test))]
                Payload::Activate(request) => {
                    self.tab_transfer.activation.push(request);
                    continue;
                }
            };
            match result {
                Ok(()) => {
                    let _ = fs::File::create_new(path.join("accepted"));
                }
                Err(error) => {
                    let _ = fs::write(path.join("rejected"), error.to_string());
                }
            }
        }
    }

    #[cfg(any(unix, windows, test))]
    fn poll_file_activation(&mut self, ctx: &Context) {
        if self.tab_transfer.activation.is_empty() {
            return;
        }
        let mut activation = std::mem::take(&mut self.tab_transfer.activation);
        activation.poll(self, ctx);
        self.tab_transfer.activation = activation;
    }

    fn accept_tab(&mut self, ctx: &Context, tab: packet::Prepared) -> io::Result<()> {
        let _timing = crate::timing::phase("tab.install_backup");
        let zh = self.lang == Lang::ZhCn;
        if self.shortcuts_blocked()
            || self.opening_files()
            || self.update_restarting
            || self.tab_drag.is_some()
            || ctx.input(|i| i.viewport().close_requested())
        {
            return Err(io::Error::other(if zh {
                "目标窗口正忙"
            } else {
                "Destination busy"
            }));
        }
        let id = self.next_file_id;
        // Without session restore a linked edit or detached copy only lives
        // in RAM. Refuse the offer before acknowledging/removing the source.
        if !self.restore_session_on_startup
            && ((!tab.file.is_untitled() && tab.file.has_unsaved_changes())
                || crate::recovery::preserve_binary_copy(&tab.file))
        {
            return Err(io::Error::other(if zh {
                "目标窗口未开启会话恢复，请先保存修改或开启恢复后再移动。"
            } else {
                "Destination has session restore off. Save changes or enable restore before moving."
            }));
        }
        if !tab.file.path.as_os_str().is_empty() {
            let incoming = crate::linkage::resolved(&tab.file.path);
            if self.scratch.deferred.reserve(&incoming)
                || self.files.iter().any(|f| {
                    (!f.path.as_os_str().is_empty()
                        && crate::linkage::resolved(&f.path) == incoming)
                        || f.scratch_path
                            .as_ref()
                            .is_some_and(|p| crate::linkage::resolved(p) == incoming)
                })
            {
                return Err(io::Error::other(if zh {
                    "目标窗口已打开该文件"
                } else {
                    "File already open in destination"
                }));
            }
        }
        let file = tab.install(ctx, id);
        self.next_file_id += 1;
        let previous = self.active_id.replace(id);
        self.files.push(file);
        if !self.backup_or_report()
            || self.active().is_some_and(|f| {
                f.is_untitled()
                    && f.has_unsaved_changes()
                    && f.scratch_path.is_none()
                    && !self.restore_session_on_startup
            })
        {
            let file = self.files.pop().unwrap();
            self.active_id = previous;
            self.retire_file(file);
            return Err(io::Error::other(if zh {
                "目标窗口无法备份标签"
            } else {
                "Cannot back up tab"
            }));
        }
        self.selection = None;
        self.drag_anchor = None;
        self.focus_editor = Some(id);
        self.reveal_tab = Some(id);
        self.last_checked_tab = None;
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
        Ok(())
    }
}

// egui cannot start and stop a drag in one pass. Give a captured press one
// movement pass, then deliver the original release at its exact coordinates.
pub(crate) fn defer_fast_release(raw: &mut egui::RawInput, bounds: egui::Rect) -> Option<Event> {
    let index = raw.events.iter().position(|event| {
        matches!(
            event,
            Event::PointerButton {
                button: PointerButton::Primary,
                ..
            }
        )
    })?;
    let Event::PointerButton {
        pressed: false,
        pos,
        ..
    } = raw.events[index]
    else {
        return None;
    };
    if bounds.contains(pos)
        || raw.events[index + 1..]
            .iter()
            .any(|e| matches!(e, Event::PointerButton { .. }))
    {
        return None;
    }
    let release = raw.events.remove(index);
    raw.events.push(Event::PointerMoved(pos));
    Some(release)
}

pub(crate) fn repair_input(raw: &mut egui::RawInput, pos: Pos2, down: bool) {
    if raw.events.iter().any(|event| {
        matches!(
            event,
            Event::PointerButton {
                button: PointerButton::Primary,
                ..
            }
        )
    }) {
        return;
    }
    raw.events.push(Event::PointerMoved(pos));
    if !down {
        raw.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: raw.modifiers,
        });
    }
}
