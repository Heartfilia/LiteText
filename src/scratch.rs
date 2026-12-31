//! On-disk mirrors for untitled drafts and unsaved edits of real files.
//!
//! Untitled documents are written to a plain-text file in a user-configurable
//! directory so their content survives a crash and can be found with any file
//! manager. Unsaved real-file edits are copied below `edits/<window>/`; the
//! original is only replaced by an explicit Save.
//!
//! A mirror is removed when its tab is explicitly closed, saved, or returned
//! to the saved content. Normal application exit deliberately keeps every
//! mirror so the drafts are reopened on the next launch.

use crate::{LiteTextApp, LoadedFile, ViewMode, i18n::tr, recovery};
use eframe::egui;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
mod legacy;
mod migration;
mod rewrite;
mod worker;
pub(crate) use legacy::{DraftIndex, Import, Imports};
pub(crate) use rewrite::Pending as PendingRewrites;
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Bound directory-only recovery; session-backed mirrors can be larger.
const MAX_SCAN_BYTES: u64 = 64 * 1024 * 1024;
/// Unsaved edits to real files are mirrored too, but above this size the
/// inline session snapshot is smaller than another full copy on disk.
const MAX_EDIT_MIRROR_BYTES: usize = 8 * 1024 * 1024;
/// Coalesce keystrokes so mirroring does not write on every character.
const DEBOUNCE: Duration = Duration::from_millis(600);

/// Bound to the actual file created by this writer, not just its name.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Proof {
    stamp: crate::linkage::ReadStamp,
    hash: [u8; 32],
}

impl Proof {
    pub(crate) fn verifies(&self, path: &Path, bytes: &[u8]) -> bool {
        mirror_stamp(path).as_ref() == Some(&self.stamp)
            && Sha256::digest(bytes).as_slice() == self.hash
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) deferred: recovery::Deferred,
    pending: Option<worker::Job>,
    pub(crate) imports: Imports,
    pub(crate) leases: HashMap<PathBuf, std::fs::File>,
    pending_retire: Vec<PathBuf>,
    /// References in the last committed session. Disabling restore freezes
    /// both the JSON and its dependencies, even across Save As and reload.
    published: HashMap<PathBuf, Proof>,
    pub(crate) rewrites: PendingRewrites,
    last_flush: Option<Instant>,
    /// Content versions already present in each mirror.
    written: HashMap<u64, (u64, u64)>,
    owned: HashMap<PathBuf, Proof>,
    last_verified: Option<Instant>,
    /// Last `.litetext-drafts.json` bytes written, to avoid rewriting it every
    /// frame when no metadata changed.
    meta_written: Option<Vec<u8>>,
    indexed: std::collections::HashSet<PathBuf>,
    last_error: Option<String>,
}

impl State {
    pub(crate) fn remember_session(&mut self, files: &[LoadedFile]) {
        self.published = files
            .iter()
            .filter_map(|f| Some((f.scratch_path.clone()?, f.mirror_proof.clone()?)))
            .collect();
    }

    fn frozen(&self, path: &Path, enabled: bool) -> bool {
        !enabled && self.published.contains_key(path)
    }

    pub(crate) fn defer_mirror(&mut self, id: u64, path: PathBuf) {
        self.pending_retire.push(path);
        self.written.remove(&id);
    }

    fn defer(&mut self, id: u64, path: PathBuf) {
        self.defer_mirror(id, path);
    }

    pub(crate) fn mirror_is_current(&self, id: u64, path: &Path, revision: (u64, u64)) -> bool {
        self.written.get(&id) == Some(&revision) && path.exists()
    }
    pub(crate) fn forget_written(&mut self, id: u64) {
        self.written.remove(&id);
    }

    pub(crate) fn retire_reloaded(&mut self, id: u64, path: &Path) {
        if self.published.contains_key(path) {
            self.defer_mirror(id, path.to_path_buf());
            return;
        }
        let key = crate::linkage::resolved(path);
        if self.leases.contains_key(&key) && self.matches_proof(path) {
            let _ = remove(path);
        }
        self.leases.remove(&key);
        self.owned.remove(path);
        self.written.remove(&id);
        remove_sidecar(path);
    }

    fn still_owned(&self, path: &Path) -> bool {
        self.owned
            .get(path)
            .is_some_and(|known| mirror_stamp(path).as_ref() == Some(&known.stamp))
    }

    // Used for retirement, replacement and synchronous recovery barriers.
    // Keep the periodic ownership probe inexpensive.
    fn matches_proof(&self, path: &Path) -> bool {
        let Some(proof) = self.owned.get(path) else {
            return false;
        };
        if !self.still_owned(path) {
            return false;
        }
        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let mut hash = Sha256::new();
        crate::linkage::ReadStamp::file(&file).as_ref().ok() == Some(&proof.stamp)
            && io::copy(&mut file, &mut hash).is_ok()
            && hash.finalize().as_slice() == proof.hash
            && crate::linkage::ReadStamp::file(&file).as_ref().ok() == Some(&proof.stamp)
            && self.still_owned(path)
    }

    pub(crate) fn pending_removal(&self, target: &Path) -> bool {
        self.pending_retire
            .iter()
            .any(|p| crate::linkage::resolved(p) == target)
    }
}

fn mirror_stamp(path: &Path) -> Option<crate::linkage::ReadStamp> {
    if !std::fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    crate::linkage::ReadStamp::path(path).ok()
}

/// One file found in the scratch directory.
pub(crate) struct Draft {
    lease: std::fs::File,
    proof: Option<Proof>,
    legacy_stamp: Option<crate::linkage::ReadStamp>,
    pub path: PathBuf,
    pub name: String,
    pub text: String,
    pub language_override: Option<String>,
    pub pinned: bool,
    pub markdown_mode: Option<crate::markdown::Mode>,
}

/// Hidden metadata beside the drafts. The session still carries the same
/// fields, but a lost/overwritten session must not reset a draft's pin,
/// language or Markdown view.
const DRAFT_META_FILE: &str = ".litetext-drafts.json";

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct DraftMeta {
    #[serde(default)]
    proof: Option<Proof>,
    /// The unowned original was copied to a new, durable session. Never
    /// promote it to a writable mirror or scan it again on every launch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    imported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default)]
    pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    markdown_mode: Option<crate::markdown::Mode>,
}

fn read_draft_meta(root: &Path) -> HashMap<String, DraftMeta> {
    std::fs::read(root.join(DRAFT_META_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Sidecars are never removed: unlinking a locked inode would split ownership.
pub(crate) fn claim(path: &Path) -> io::Result<std::fs::File> {
    use fs2::FileExt;
    let path = crate::linkage::resolved(path);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Mirror has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let _namespace_gate = edit_claim_gate(parent).map_err(|err| {
        if err.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
            io::Error::new(io::ErrorKind::WouldBlock, "Draft directory busy")
        } else {
            err
        }
    })?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("Mirror has no name"))?;
    let mut sidecar = std::ffi::OsString::from(".");
    sidecar.push(name);
    sidecar.push(".litetext-lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(parent.join(sidecar))?;
    file.try_lock_exclusive()?;
    Ok(file)
}

fn create_mirror(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Mirror has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|error| error.error)?;
    Ok(())
}

pub(crate) fn root_lock(root: &Path) -> io::Result<std::fs::File> {
    use fs2::FileExt;
    std::fs::create_dir_all(root)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".litetext-scratch.lock"))?;
    // Bound contention waits: a subprocess can briefly inherit a root lock
    // during spawn, while another window may be committing metadata. Never
    // enter an unbounded blocking lock on the GUI thread.
    let deadline = Instant::now() + Duration::from_millis(25);
    loop {
        match file.try_lock_exclusive() {
            Ok(()) => break,
            Err(error)
                if error.raw_os_error() == fs2::lock_contended_error().raw_os_error()
                    && Instant::now() < deadline =>
            {
                std::thread::yield_now()
            }
            Err(error) => return Err(error),
        }
    }
    Ok(file)
}

/// Persistent default: an app-data subdirectory rather than an OS temporary
/// directory, so a normal exit or reboot never removes drafts.
pub(crate) fn default_root() -> Option<PathBuf> {
    #[cfg(not(test))]
    {
        eframe::storage_dir("LiteText").map(|root| root.join("drafts"))
    }
    #[cfg(test)]
    {
        None
    }
}

pub(crate) fn scan(root: Option<&Path>) -> Vec<Draft> {
    DraftIndex::new(root).scan()
}

fn scannable_size(len: u64) -> bool {
    (1..=MAX_SCAN_BYTES).contains(&len)
}

// Session and index keys must obey the same boundaries as a directory scan.
fn draft_file_name(name: &str) -> bool {
    if name.starts_with('.')
        || name.contains(['/', '\\', ':'])
        || Path::new(name).file_name() != Some(name.as_ref())
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    !lower.ends_with(".tmp")
        && !lower.ends_with(".litetext-lock")
        && !lower.starts_with("before-reload-")
        && !lower.starts_with("unresolved-")
        && !matches!(
            lower.as_str(),
            "session.json"
                | "update-session.json"
                | "preferences.json"
                | "preferences.compat.json"
                | "preferences.lock"
                | "initial-settings.json"
                | "last-settings.json"
                | "window.json"
                | "window.lock"
                | "windows.lock"
                | "file-open.lock"
        )
}

impl DraftMeta {
    // A previous writer could allocate a name that its own scan excluded.
    // Accept only an indexed, fingerprinted match for that exact allocation.
    // Import the text separately; these paths never become writable mirrors.
    fn excluded_original(&self, name: &str) -> bool {
        let Some(title) = self.name.as_deref() else {
            return false;
        };
        let lower = name.to_ascii_lowercase();
        if self.proof.is_none()
            || draft_file_name(name)
            || name.contains(['/', '\\', ':'])
            || lower.starts_with(".litetext-")
            || lower.ends_with(".litetext-lock")
            || lower == ".ds_store"
            || lower.ends_with(".lock")
        {
            return false;
        }
        let markdown = self
            .language
            .as_deref()
            .is_some_and(|s| s.to_ascii_lowercase().contains("markdown"));
        let old = original_mirror_name(title, markdown);
        migration::allocated_name(Path::new(&old), Path::new(name))
    }
}

fn scan_index(root: Option<&Path>, meta: &HashMap<String, DraftMeta>) -> Vec<Draft> {
    let Some(root) = root else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut drafts = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(file_name) = name.to_str() else {
            continue;
        };
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        // A generated-looking name alone never proves ownership. Old metadata
        // without a fingerprint may supply text, but no deletion rights.
        let Some(record) = meta.get(file_name) else {
            continue;
        };
        let excluded = !draft_file_name(file_name);
        if record.imported || (excluded && !record.excluded_original(file_name)) {
            continue;
        }
        if record
            .proof
            .as_ref()
            .is_some_and(|proof| mirror_stamp(&entry.path()).as_ref() != Some(&proof.stamp))
        {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !scannable_size(metadata.len()) {
            continue;
        }
        let path = entry.path();
        let Ok(lease) = claim(&path) else { continue };
        let legacy_stamp = if record.proof.is_none() || excluded {
            mirror_stamp(&path)
        } else {
            None
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if record.proof.is_none() && crate::detect_binary(&bytes) {
            continue;
        }
        if record
            .proof
            .as_ref()
            .is_some_and(|proof| !proof.verifies(&path, &bytes))
        {
            continue;
        }
        // LiteText writes untitled drafts as plain UTF-8, with no added BOM.
        let (text, legacy_stamp) = match String::from_utf8(bytes) {
            Ok(text) => (
                text,
                legacy_stamp.filter(|stamp| mirror_stamp(&path).as_ref() == Some(stamp)),
            ),
            // Only a lossless UTF-8 read can mark an old source as imported.
            Err(err) if record.proof.is_none() => {
                (recovery::Encoding::decode(err.as_bytes()).1, None)
            }
            Err(_) => continue,
        };
        drafts.push(Draft {
            lease,
            proof: if excluded { None } else { record.proof.clone() },
            legacy_stamp,
            name: record
                .name
                .clone()
                .unwrap_or_else(|| display_name(file_name)),
            language_override: record.language.clone().or_else(|| markdown_override(&path)),
            pinned: record.pinned,
            markdown_mode: record.markdown_mode,
            path,
            text,
        });
    }
    // Look for a verified replacement before importing a legacy original.
    drafts.sort_by(|a, b| {
        a.proof
            .is_none()
            .cmp(&b.proof.is_none())
            .then_with(|| a.path.cmp(&b.path))
    });
    drafts
}

fn display_name(file_name: &str) -> String {
    file_name
        .strip_suffix(".txt")
        .unwrap_or(file_name)
        .to_owned()
}

fn markdown_override(path: &Path) -> Option<String> {
    const EXTENSIONS: &[&str] = &["md", "mdown", "markdown", "markdn"];
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
        .then(|| "Markdown".to_owned())
}

/// File-system-safe name, keeping CJK titles readable for manual recovery.
fn sanitize(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for (length, character) in name.chars().enumerate() {
        if length >= 80 {
            break;
        }
        if matches!(
            character,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
        ) || character.is_control()
        {
            out.push('_');
        } else {
            out.push(character);
        }
    }
    let trimmed = out.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        "untitled".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn mirror_file_name(name: &str, markdown: bool) -> String {
    let candidate = original_mirror_name(name, markdown);
    // Leave room for allocation suffixes and lease filenames, including on
    // filesystems with a 255-byte component limit. The index keeps the title.
    if candidate.len() <= 220
        && draft_file_name(&candidate)
        && !crate::rename_draft::windows_device_name(&candidate)
    {
        return candidate;
    }
    let extension = if markdown { "md" } else { "txt" };
    format!(
        "LiteText Draft-{:016x}.{extension}",
        path_hash(Path::new(name))
    )
}

fn original_mirror_name(name: &str, markdown: bool) -> String {
    let base = sanitize(name);
    let path = Path::new(&base);
    let extension = path.extension().and_then(|extension| extension.to_str());
    let managed = extension.is_some_and(|extension| {
        extension.eq_ignore_ascii_case("txt") || extension.eq_ignore_ascii_case("md")
    });
    // Files the user placed in the directory keep their own extension; `.txt`
    // and `.md` are managed so a Markdown override can rename the mirror.
    if extension.is_some() && !managed {
        return base;
    }
    let stem = if managed {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(&base)
    } else {
        &base
    };
    if markdown {
        format!("{stem}.md")
    } else {
        format!("{stem}.txt")
    }
}

/// Recognize both locales and legacy collision suffixes such as `1 (2)`.
/// Such suffixes still reserve the original untitled number.
pub(crate) fn untitled_number(name: &str) -> Option<u64> {
    let stem = draft_stem(name);
    [
        crate::tr(crate::Lang::ZhCn).untitled,
        crate::tr(crate::Lang::En).untitled,
    ]
    .into_iter()
    .find_map(|prefix| {
        let rest = stem.strip_prefix(&format!("{prefix} "))?;
        let number = rest.split_once(" (").map_or(rest, |(number, suffix)| {
            if suffix
                .strip_suffix(')')
                .is_some_and(|n| n.parse::<u64>().is_ok())
            {
                number
            } else {
                rest
            }
        });
        number.parse::<u64>().ok().filter(|number| *number > 0)
    })
}

/// An absent path can still be the original of a restored tab. Avoid creating
/// a draft there, which could make the file appear to have returned.
fn allocate(app: &LiteTextApp, root: &Path, name: &str, markdown: bool) -> Option<PathBuf> {
    let available =
        |path: &Path| std::fs::symlink_metadata(path).is_err() && !app.reserved_document_path(path);
    let file_name = mirror_file_name(name, markdown);
    let candidate = root.join(&file_name);
    if available(&candidate) {
        return Some(candidate);
    }
    let path = Path::new(&file_name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("untitled");
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("txt");
    for index in 2..10_000 {
        let candidate = root.join(format!("{stem} ({index}).{extension}"));
        if available(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Unsaved edits of real files live in a window-scoped subdirectory. It is
/// never scanned as drafts; only the session record points at these mirrors.
fn edits_directory(root: &Path) -> PathBuf {
    let namespace = crate::new_window::window_key()
        .unwrap_or_else(|| format!("process-{}", std::process::id()));
    root.join("edits").join(namespace)
}

/// Move mirrors left by windows that are gone into the flat `edits/` directory
/// (keeping the newest copy per mirror name) and remove the now-empty
/// per-window directories. Referenced mirrors stay where they are until the
/// next flush moves them with their tab.
fn maintain_edits(root: &Path, referenced: &std::collections::HashSet<PathBuf>) -> io::Result<()> {
    // An unlocked mirror may still be referenced by another closed window's
    // snapshot. Keep its stable path until global reference-aware GC exists.
    let _ = (root, referenced);
    Ok(())
}

/// Serialize quarantine/namespace retirement with new claims. Flat draft
/// parents share `.litetext-claims.lock`; flat and namespaced edit mirrors share
/// `edits/.namespace-cleanup.lock`. Acquire root_lock before these gates, never
/// the reverse. Existing owners retain sidecar locks after this short gate is
/// released, so cleanup must additionally acquire every selected sidecar.
/// Callers hold the returned file until the sidecar is acquired or moved.
pub(crate) fn edit_claim_gate(parent: &Path) -> io::Result<Option<std::fs::File>> {
    use fs2::FileExt;
    let edits = parent
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == "edits"));
    let gate_path = match edits {
        Some(edits) => edits.join(".namespace-cleanup.lock"),
        None if parent.file_name().is_some_and(|n| n == "edits") => {
            parent.join(".namespace-cleanup.lock")
        }
        None => parent.join(".litetext-claims.lock"),
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(gate_path)?;
    file.try_lock_exclusive()?;
    // A cleanup could have removed this directory before the gate was acquired.
    std::fs::create_dir_all(parent)?;
    Ok(Some(file))
}

/// Retire only empty or lock-only namespaces. Unknown files and all actual
/// mirror content are retained; no recursive deletion is used.
fn remove_empty_edit_dirs(root: &Path) {
    let edits = root.join("edits");
    if !std::fs::symlink_metadata(&edits)
        .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
    {
        return;
    }
    use fs2::FileExt;
    let Ok(gate) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(edits.join(".namespace-cleanup.lock"))
    else {
        return;
    };
    if gate.try_lock_exclusive().is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&edits) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let known_namespace = name
            .to_str()
            .is_some_and(|name| name.starts_with("window-") || name.starts_with("process-"));
        if !known_namespace || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let directory = entry.path();
        // Resolve and check the exact deletion boundary before any removal.
        let Ok(resolved) = std::fs::canonicalize(&directory) else {
            continue;
        };
        let Ok(resolved_edits) = std::fs::canonicalize(&edits) else {
            continue;
        };
        if resolved.parent() != Some(resolved_edits.as_path()) {
            continue;
        }
        let Ok(children) = std::fs::read_dir(&resolved) else {
            continue;
        };
        let mut locks = Vec::new();
        let mut finder_metadata = Vec::new();
        let mut safe = true;
        for child in children {
            let Ok(child) = child else {
                safe = false;
                break;
            };
            let path = child.path();
            if child.file_name() == ".DS_Store"
                && child.file_type().is_ok_and(|kind| kind.is_file())
            {
                finder_metadata.push(path);
                continue;
            }
            let known = child
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with('.') && name.ends_with(".litetext-lock"));
            if !known
                || !child.file_type().is_ok_and(|kind| kind.is_file())
                || !child.metadata().is_ok_and(|meta| meta.len() == 0)
            {
                safe = false;
                break;
            }
            let Ok(file) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
            else {
                safe = false;
                break;
            };
            if file.try_lock_exclusive().is_err() {
                safe = false;
                break;
            }
            locks.push((path, file));
        }
        if !safe {
            continue;
        }
        // Gate excludes new claims. All sidecar locks were acquired together;
        // release handles for Windows before unlinking, while retaining gate.
        let paths: Vec<_> = locks
            .into_iter()
            .map(|(path, file)| {
                drop(file);
                path
            })
            .chain(finder_metadata)
            .collect();
        for path in paths {
            if path.parent() == Some(resolved.as_path()) {
                let _ = std::fs::remove_file(path);
            }
        }
        let _ = std::fs::remove_dir(&resolved);
    }
}

fn path_hash(path: &Path) -> u64 {
    // FNV-1a keeps the mirror name stable across restarts without pulling in
    // a hashing dependency.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Readable, collision-resistant name for a real file's edit mirror.
fn edit_mirror_name(name: &str, path: &Path) -> String {
    let base = sanitize(name);
    let base_path = Path::new(&base);
    let stem = base_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("untitled");
    let extension = base_path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 12
                && extension.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or("txt");
    format!("{stem}-{:016x}.{extension}", path_hash(path))
}

/// Keep a mirror's managed extension in sync with the Markdown override so a
/// draft restored from disk still opens in the Markdown view. Files the user
/// put in the directory keep their own extension.
fn extension_matches(path: &Path, markdown: bool) -> bool {
    let Some(extension) = path.extension().and_then(|extension| extension.to_str()) else {
        return true;
    };
    match extension.to_ascii_lowercase().as_str() {
        "md" => markdown,
        "txt" => !markdown,
        _ => true,
    }
}

pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn remove_sidecar(path: &Path) {
    let Some(name) = path.file_name() else {
        return;
    };
    let mut sidecar = std::ffi::OsString::from(".");
    sidecar.push(name);
    sidecar.push(".litetext-lock");
    let _ = std::fs::remove_file(path.with_file_name(sidecar));
}

impl LoadedFile {
    /// Untitled scratch documents have no user path and no detached source.
    pub(crate) fn is_untitled(&self) -> bool {
        self.path.as_os_str().is_empty() && self.source_path.is_none()
    }

    /// Mirrored untitled drafts are authoritative on disk, so session recovery
    /// must not duplicate them. Used by tests to distinguish draft mirrors from
    /// real-file edit mirrors.
    #[cfg(test)]
    pub(crate) fn is_scratch_mirror(&self) -> bool {
        self.is_untitled() && self.scratch_path.is_some()
    }
}

/// Tab titles for drafts restored from the directory keep a `.txt`/`.md`
/// suffix on some paths; comparing stems matches the same tab either way.
fn draft_stem(name: &str) -> &str {
    let path = Path::new(name);
    let managed = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("txt") || extension.eq_ignore_ascii_case("md")
        });
    if managed {
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(name)
    } else {
        name
    }
}

fn wants_markdown(file: &LoadedFile) -> bool {
    file.language_override
        .as_deref()
        .is_some_and(|language| language.to_ascii_lowercase().contains("markdown"))
}

impl LiteTextApp {
    fn reserved_document_path(&self, path: &Path) -> bool {
        let target = crate::linkage::resolved(path);
        self.scratch.deferred.reserve(&target)
            || self
                .files
                .iter()
                .any(|file| !file.path.as_os_str().is_empty() && file.path == target)
            || self.pending_open_paths().any(|p| p == target)
    }

    /// Mirrors belonging to other windows have a locked sidecar. Do not
    /// create a new sidecar for an ordinary Save As destination.
    pub(crate) fn scratch_target_busy(&self, target: &Path, owner: Option<u64>) -> bool {
        let Some(root) = self.scratch_root() else {
            return false;
        };
        let root = crate::linkage::resolved(&root);
        if !target.starts_with(&root) {
            return false;
        }
        let Some(name) = target.file_name() else {
            return false;
        };
        if name == DRAFT_META_FILE
            || name.to_string_lossy().starts_with(rewrite::PREFIX)
            || target.starts_with(root.join(migration::BACKUPS))
            || name == ".litetext-scratch.lock"
            || name == ".litetext-claims.lock"
            || name.to_string_lossy().ends_with(".litetext-lock")
            || target.starts_with(root.join("edits"))
        {
            return true;
        }
        if self.files.iter().any(|f| {
            Some(f.id) == owner
                && f.scratch_path
                    .as_deref()
                    .is_some_and(|p| crate::linkage::resolved(p) == target)
        }) {
            return !self.restore_session_on_startup
                && self
                    .scratch
                    .published
                    .keys()
                    .any(|p| crate::linkage::resolved(p) == target);
        }
        let mut sidecar = std::ffi::OsString::from(".");
        sidecar.push(name);
        sidecar.push(".litetext-lock");
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(target.with_file_name(sidecar))
        {
            Ok(file) => fs2::FileExt::try_lock_exclusive(&file).is_err(),
            Err(e) => e.kind() != io::ErrorKind::NotFound,
        }
    }

    pub(crate) fn next_untitled_number(&self) -> u64 {
        let mut used: std::collections::HashSet<u64> = self
            .files
            .iter()
            .filter(|file| file.is_untitled())
            .filter_map(|file| untitled_number(&file.name))
            .collect();
        // A cached draft may belong to another window or still be restoring in
        // the background. Its name must be reserved even if not in this window.
        if let Some(root) = self.scratch_root()
            && let Ok(entries) = std::fs::read_dir(root)
        {
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_file())
                    && let Some(number) = entry.file_name().to_str().and_then(untitled_number)
                {
                    used.insert(number);
                }
            }
        }
        (1..).find(|number| !used.contains(number)).unwrap()
    }

    pub(crate) fn scratch_root(&self) -> Option<PathBuf> {
        self.scratch_dir
            .clone()
            .filter(|directory| !directory.as_os_str().is_empty())
            .or_else(default_root)
    }

    fn scratch_needs_write(&self, file: &LoadedFile, root: &Path) -> bool {
        let revision = (file.content_revision, file.editor_state.large.revision);
        if file.is_untitled() {
            let Some(text) = file.draft_text.as_deref() else {
                return false;
            };
            if text.is_empty() {
                return file.scratch_path.is_some();
            }
            return match &file.scratch_path {
                None => true,
                Some(path) => {
                    path.parent() != Some(root)
                        || !extension_matches(path, wants_markdown(file))
                        || self.scratch.written.get(&file.id) != Some(&revision)
                }
            };
        }
        // Detached buffers keep using the inline session fallback; retire any
        // mirror they inherited before the original file was detached.
        if file.path.as_os_str().is_empty() {
            return file.scratch_path.is_some();
        }
        if file.disk.auto_save_blocked {
            return false;
        }
        let wanted = self.restore_session_on_startup
            && file.draft_text.is_some()
            && file.encoding != recovery::Encoding::Lossy
            && file.has_unsaved_changes()
            && file.byte_len() <= MAX_EDIT_MIRROR_BYTES;
        if !wanted {
            return file.scratch_path.is_some();
        }
        match &file.scratch_path {
            None => true,
            Some(path) => {
                path.parent() != Some(edits_directory(root).as_path())
                    || self.scratch.written.get(&file.id) != Some(&revision)
            }
        }
    }

    /// Whether a current mirror still has a pending rewrite. Recovery must wait
    /// for the debounce so a snapshot never points at stale mirror content. A
    /// first-time mirror write has no path yet and can safely fall back to an
    /// inline snapshot instead of blocking recovery.
    pub(crate) fn scratch_stale(&self) -> bool {
        let root = self.scratch_root();
        self.files.iter().any(|file| {
            file.scratch_path.is_some()
                && root
                    .as_deref()
                    .is_none_or(|root| self.scratch_needs_write(file, root))
        })
    }

    /// Persist per-draft pin/language/Markdown state beside the drafts. This is
    /// the fallback when the session snapshot is missing or was written by an
    /// older build; a present session still overrides it.
    pub(crate) fn flush_draft_meta(&mut self) {
        self.write_draft_meta(false);
    }

    fn write_draft_meta(&mut self, committed: bool) {
        let Some(root) = self.scratch_root() else {
            return;
        };
        // Compare only this window's owned metadata before touching disk. An
        // idle GUI frame must not lock/read/serialize the shared metadata file.
        let local: std::collections::BTreeMap<_, _> = self
            .files
            .iter()
            .filter(|file| file.is_untitled())
            .filter_map(|file| {
                let path = file.scratch_path.as_ref()?;
                if path.parent() != Some(root.as_path())
                    || !self.scratch.owned.contains_key(path)
                    || self.scratch.frozen(path, self.restore_session_on_startup)
                {
                    return None;
                }
                Some((
                    path.file_name()?.to_str()?.to_owned(),
                    DraftMeta {
                        proof: file.mirror_proof.clone(),
                        imported: false,
                        name: Some(file.name.clone()),
                        pinned: file.pinned,
                        language: file.language_override.clone(),
                        markdown_mode: Some(file.markdown_mode),
                    },
                ))
            })
            .collect();
        let Ok(local_bytes) = serde_json::to_vec(&(root.clone(), &local)) else {
            return;
        };
        if !committed && self.scratch.meta_written.as_ref() == Some(&local_bytes) {
            return;
        }
        // Acquire membership before the draft directory lock, in the same
        // order as cache cleanup. Never wait for another window to finish.
        let archive = if committed && !self.scratch.imports.backups.is_empty() {
            self.recovery_path()
                .as_deref()
                .and_then(crate::cache_cleanup::migration_guard)
        } else {
            None
        };
        let _lock = match root_lock(&root) {
            Ok(lock) => lock,
            Err(error) => {
                self.report_scratch_error(&error);
                return;
            }
        };
        let mut meta: std::collections::BTreeMap<String, DraftMeta> =
            match std::fs::read(root.join(DRAFT_META_FILE)) {
                Ok(bytes) => match serde_json::from_slice(&bytes) {
                    Ok(meta) => meta,
                    Err(error) => {
                        self.report_scratch_error(&io::Error::other(error));
                        return;
                    }
                },
                Err(error) if error.kind() == io::ErrorKind::NotFound => Default::default(),
                Err(error) => {
                    self.report_scratch_error(&error);
                    return;
                }
            };
        // Record only scan-eligible names. The disabled-restore indicator is
        // queried every frame, so keep filename validation off that path.
        let indexed = local
            .keys()
            .filter(|name| draft_file_name(name))
            .map(|name| root.join(name))
            .collect();
        // Publish the current mirrors before moving any migration sources.
        // A failed write must leave the previous index and files usable.
        if committed {
            self.scratch.imports.mark_index(&root, &mut meta);
        }
        meta.extend(local);
        let Ok(bytes) = serde_json::to_vec(&meta) else {
            return;
        };
        if std::fs::read(root.join(DRAFT_META_FILE)).ok().as_deref() != Some(bytes.as_slice())
            && let Err(error) = recovery::atomic_write(&root.join(DRAFT_META_FILE), &bytes)
        {
            self.report_scratch_error(&error);
            return;
        }
        self.scratch.meta_written = Some(local_bytes);
        self.scratch.indexed = indexed;
        if let Some((_, protected)) = &archive
            && let Err(error) = self.archive_imports(&root, &mut meta, protected)
        {
            self.report_scratch_error(&error);
            return;
        }
        if committed && (archive.is_some() || self.scratch.imports.backups.is_empty()) {
            self.scratch.imports.release(&mut self.scratch.leases);
        }
    }

    /// Startup housekeeping: persist metadata and remove empty edit namespaces.
    /// Nonempty mirrors stay at stable paths for closed-window recovery.
    pub(crate) fn scratch_maintenance(&mut self) {
        for file in &self.files {
            if let (Some(path), Some(proof)) = (&file.scratch_path, &file.mirror_proof) {
                self.scratch.owned.insert(path.clone(), proof.clone());
                self.scratch.written.insert(
                    file.id,
                    (file.content_revision, file.editor_state.large.revision),
                );
            }
        }
        self.flush_draft_meta();
        let Some(root) = self.scratch_root() else {
            return;
        };
        let referenced: std::collections::HashSet<PathBuf> = self
            .files
            .iter()
            .filter_map(|file| file.scratch_path.as_deref())
            .map(crate::linkage::resolved)
            .collect();
        if let Err(error) = maintain_edits(&root, &referenced) {
            self.report_scratch_error(&error);
        }
        remove_empty_edit_dirs(&root);
    }

    // Probe at backup boundaries and periodically, never on every idle frame.
    // A changed path may now belong to another file: leave it alone and create
    // a fresh mirror (or let recovery inline the working text).
    fn verify_mirrors(&mut self, verify_text: bool) {
        self.scratch.last_verified = Some(Instant::now());
        for file in &mut self.files {
            let Some(path) = file.scratch_path.as_ref() else {
                continue;
            };
            // A same-size, in-place write can preserve all stamp fields.
            let intact = if verify_text {
                self.scratch.matches_proof(path)
            } else {
                self.scratch.still_owned(path)
            };
            if intact {
                continue;
            }
            self.scratch.leases.remove(&crate::linkage::resolved(path));
            self.scratch.written.remove(&file.id);
            self.scratch.owned.remove(path);
            self.recovery_versions.remove(&file.id);
            self.recovery_key = None;
            file.scratch_path = None;
            file.mirror_proof = None;
        }
    }

    pub(crate) fn has_current_draft(&self, file: &LoadedFile) -> bool {
        file.is_untitled()
            && file.scratch_path.as_ref().is_some_and(|p| {
                self.scratch.owned.contains_key(p)
                    && (self.restore_session_on_startup
                        || (self.scratch.indexed.contains(p)
                            && file
                                .draft_text
                                .as_ref()
                                .is_some_and(|text| scannable_size(text.len() as u64)))
                        || self.scratch.published.contains_key(p))
            })
            && self.scratch.written.get(&file.id)
                == Some(&(file.content_revision, file.editor_state.large.revision))
    }

    /// Write changed untitled buffers and unsaved real-file edits. A `None`
    /// context is used by exit and synchronous recovery paths; otherwise the
    /// caller gets woken after the debounce interval so the last keystroke is
    /// not delayed to the next unrelated repaint.
    pub(crate) fn scratch_flush(&mut self, ctx: Option<&egui::Context>, force: bool) {
        if crate::new_window::finished() {
            return;
        }
        if force {
            // A worker can only prepare a temporary file. The lifecycle
            // barrier takes over publication with the latest editor text.
            self.scratch.pending = None;
            if !self.restore_session_on_startup {
                self.scratch.meta_written = None;
                self.scratch.indexed.clear();
            }
        } else if self.poll_mirror(ctx) {
            return;
        }
        let verify = force
            || self
                .scratch
                .last_verified
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(5));
        if verify {
            self.verify_mirrors(force);
        }
        self.flush_draft_meta();
        let Some(root) = self.scratch_root() else {
            // The application data directory itself may no longer be available.
            // A previous mirror cannot vouch for newer in-memory edits.
            if force {
                for file in &mut self.files {
                    if let Some(path) = file.scratch_path.take() {
                        self.scratch.defer(file.id, path);
                        file.mirror_proof = None;
                    }
                }
            }
            return;
        };
        if !self
            .files
            .iter()
            .any(|file| self.scratch_needs_write(file, &root))
        {
            return;
        }
        if !force && let Some(last) = self.scratch.last_flush {
            let elapsed = last.elapsed();
            if elapsed < DEBOUNCE {
                if let Some(ctx) = ctx {
                    ctx.request_repaint_after(DEBOUNCE - elapsed);
                }
                return;
            }
        }
        // A change since the last periodic check must not be overwritten by
        // the next keystroke or deleted when the buffer becomes empty.
        if !verify {
            self.verify_mirrors(false);
        }
        self.scratch.last_flush = Some(Instant::now());
        let allocation_lock = match root_lock(&root) {
            Ok(lock) => lock,
            Err(error) => {
                // Synchronous recovery must inline current text, not publish
                // references to mirrors that this flush could not refresh.
                for file in &mut self.files {
                    if let Some(path) = file.scratch_path.take() {
                        self.scratch.pending_retire.push(path);
                        file.mirror_proof = None;
                    }
                }
                self.scratch.written.clear();
                self.report_scratch_error(&error);
                return;
            }
        };
        let mut error = None;
        for index in 0..self.files.len() {
            let (id, name, source, text, revision, existing, markdown, untitled, encoding, wanted) = {
                let file = &self.files[index];
                if !self.scratch_needs_write(file, &root) {
                    continue;
                }
                let untitled = file.is_untitled();
                let wanted = if untitled {
                    file.draft_text
                        .as_ref()
                        .is_some_and(|text| !text.is_empty())
                } else {
                    self.restore_session_on_startup
                        && !file.path.as_os_str().is_empty()
                        && file.draft_text.is_some()
                        && file.encoding != recovery::Encoding::Lossy
                        && file.has_unsaved_changes()
                        && file.byte_len() <= MAX_EDIT_MIRROR_BYTES
                };
                (
                    file.id,
                    file.name.clone(),
                    file.path.clone(),
                    if wanted {
                        file.draft_text.clone().unwrap_or_default()
                    } else {
                        String::new()
                    },
                    (file.content_revision, file.editor_state.large.revision),
                    file.scratch_path.clone(),
                    wants_markdown(file),
                    untitled,
                    file.encoding,
                    wanted,
                )
            };
            let existing = if let Some(path) = existing
                .as_ref()
                .filter(|p| self.scratch.frozen(p, self.restore_session_on_startup))
            {
                self.scratch.defer(id, path.clone());
                self.files[index].scratch_path = None;
                self.files[index].mirror_proof = None;
                None
            } else {
                existing
            };
            if let Some(path) = existing.as_deref() {
                let key = crate::linkage::resolved(path);
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    self.scratch.leases.entry(key)
                {
                    match claim(path) {
                        Ok(lease) => {
                            entry.insert(lease);
                        }
                        Err(failure) => {
                            error = Some(failure);
                            self.files[index].scratch_path = None;
                            self.files[index].mirror_proof = None;
                            self.scratch.written.remove(&id);
                            continue;
                        }
                    }
                }
            }
            if !wanted {
                if let Some(path) = existing {
                    if self.scratch.published.contains_key(&path)
                        || (!untitled && self.files[index].has_unsaved_changes())
                    {
                        // Keep every dependency of the last durable session,
                        // including when undo or clearing text removes a mirror.
                        self.scratch.pending_retire.push(path);
                    } else if self.scratch.matches_proof(&path)
                        && let Err(failure) = remove(&path)
                    {
                        error = Some(failure);
                    } else {
                        self.scratch.owned.remove(&path);
                    }
                }
                self.files[index].scratch_path = None;
                self.files[index].mirror_proof = None;
                self.scratch.written.remove(&id);
                continue;
            }
            let path = if untitled {
                match existing {
                    Some(path)
                        if path.parent() == Some(root.as_path())
                            && extension_matches(&path, markdown) =>
                    {
                        path
                    }
                    _ => {
                        // A different window may have written this number
                        // since this tab was created. Renumber before mirroring
                        // instead of quietly creating `未命名 1 (2).txt`.
                        let target = root.join(mirror_file_name(&name, markdown));
                        let allocation = if untitled_number(&name).is_some()
                            && target.exists()
                            && !self.scratch.imports.contains(id)
                        {
                            let number = self.next_untitled_number();
                            let prefix = if name.starts_with(crate::tr(crate::Lang::En).untitled) {
                                crate::tr(crate::Lang::En).untitled
                            } else {
                                crate::tr(crate::Lang::ZhCn).untitled
                            };
                            let renamed = format!("{prefix} {number}");
                            allocate(self, &root, &renamed, markdown)
                        } else {
                            allocate(self, &root, &name, markdown)
                        };
                        let Some(path) = allocation else {
                            if let Some(previous) = self.files[index].scratch_path.take() {
                                self.scratch.defer(id, previous);
                                self.files[index].mirror_proof = None;
                            }
                            error = Some(io::Error::other("No free draft filename"));
                            continue;
                        };
                        path
                    }
                }
            } else {
                let directory = edits_directory(&root);
                match existing {
                    Some(path) if path.parent() == Some(directory.as_path()) => path,
                    _ => directory.join(edit_mirror_name(&name, &source)),
                }
            };
            if !force && let Some(ctx) = ctx {
                match worker::Job::start(ctx, &self.files[index], root.clone(), path, text) {
                    Ok(job) => self.scratch.pending = Some(job),
                    Err(failure) => error = Some(failure),
                }
                break;
            }
            let bytes = if untitled {
                text.into_bytes()
            } else {
                // Preserve the document encoding so Save writes the same bytes.
                let Ok(bytes) = encoding.encode(&text) else {
                    // An unrepresentable legacy encoding falls back to the
                    // inline session copy instead of a lossy mirror.
                    if let Some(path) = self.files[index].scratch_path.take() {
                        self.scratch.pending_retire.push(path);
                    }
                    self.files[index].scratch_path = None;
                    self.files[index].mirror_proof = None;
                    self.scratch.written.remove(&id);
                    continue;
                };
                if bytes.len() > MAX_EDIT_MIRROR_BYTES {
                    if let Some(path) = self.files[index].scratch_path.take() {
                        self.scratch.pending_retire.push(path);
                    }
                    self.files[index].scratch_path = None;
                    self.files[index].mirror_proof = None;
                    self.scratch.written.remove(&id);
                    continue;
                }
                bytes
            };
            let key = crate::linkage::resolved(&path);
            if !self.scratch.leases.contains_key(&key) {
                match claim(&path) {
                    Ok(lease) => {
                        self.scratch
                            .leases
                            .insert(crate::linkage::resolved(&path), lease);
                    }
                    Err(failure) => {
                        error = Some(failure);
                        // A directory/extension change can leave a *previous*
                        // mirror attached. Never certify it as this revision.
                        if let Some(old) = self.files[index].scratch_path.take() {
                            self.scratch.defer(id, old);
                        }
                        self.files[index].mirror_proof = None;
                        self.recovery_versions.remove(&id);
                        self.recovery_key = None;
                        continue;
                    }
                }
            }
            let previous = self.files[index].scratch_path.clone();
            let hash = Sha256::digest(&bytes).into();
            let write = if previous.as_deref() == Some(path.as_path()) {
                recovery::stage_output(&path, |w| w.write_all(&bytes)).and_then(|temp| {
                    self.scratch
                        .replace_mirror(&self.files[index], &path, temp, hash)
                })
            } else {
                create_mirror(&path, &bytes).and_then(|()| {
                    mirror_stamp(&path).ok_or_else(|| io::Error::other("Cannot verify draft"))
                })
            };
            match write {
                Ok(stamp) => {
                    if untitled
                        && previous.as_deref() != Some(path.as_path())
                        && !self.scratch.imports.contains(id)
                        && untitled_number(&name).is_some()
                        && let Some(file_name) = path.file_name().and_then(|name| name.to_str())
                        && draft_stem(file_name) != draft_stem(&name)
                    {
                        // Publish a changed title only after its mirror exists.
                        self.files[index].name = draft_stem(file_name).to_owned();
                    }
                    self.files[index].scratch_path = Some(path.clone());
                    self.scratch.indexed.remove(&path);
                    let proof = Proof { stamp, hash };
                    self.files[index].mirror_proof = Some(proof.clone());
                    self.scratch.written.insert(id, revision);
                    self.scratch.owned.insert(path.clone(), proof);
                    // Moving a mirror to a new configured directory.
                    if let Some(previous) = previous
                        && previous != path
                    {
                        self.scratch.pending_retire.push(previous);
                    }
                }
                Err(failure) => {
                    error = Some(failure);
                    // Drop the now-stale mirror so recovery falls back to an
                    // inline copy instead of restoring older content.
                    // Keep the old copy claimed until the inline replacement is
                    // durable, preventing a scan from adopting stale content.
                    if let Some(previous) = previous {
                        self.scratch.pending_retire.push(previous);
                    }
                    self.files[index].scratch_path = None;
                    self.files[index].mirror_proof = None;
                    self.scratch.written.remove(&id);
                }
            }
        }
        match error {
            Some(failure) => {
                let message = format!("{}: {failure}", tr(self.lang).scratch_write_failed);
                if self.scratch.last_error.as_deref() != Some(message.as_str()) {
                    self.scratch.last_error = Some(message.clone());
                    self.io_error = Some(message);
                }
            }
            None => self.scratch.last_error = None,
        }
        // Drafts whose mirror was just allocated now have a file name to key
        // the metadata sidecar by.
        let retained: std::collections::HashSet<_> = self
            .files
            .iter()
            .filter_map(|file| file.scratch_path.as_deref())
            .chain(self.scratch.pending_retire.iter().map(PathBuf::as_path))
            .chain(self.scratch.imports.paths())
            .map(crate::linkage::resolved)
            .collect();
        self.scratch
            .leases
            .retain(|path, _| retained.contains(path));
        drop(allocation_lock);
        self.flush_draft_meta();
        if force {
            remove_empty_edit_dirs(&root);
        }
    }

    /// Add every text file currently in the scratch directory as an untitled
    /// tab, skipping anything already open by path.
    pub(crate) fn open_scratch_files(&mut self) {
        let drafts = scan(self.scratch_root().as_deref());
        self.add_scratch_drafts(drafts);
    }

    pub(crate) fn add_scratch_drafts(&mut self, drafts: Vec<Draft>) {
        for draft in drafts {
            let draft_path = crate::linkage::resolved(&draft.path);
            if self.files.iter().any(|file| {
                file.scratch_path
                    .as_deref()
                    .is_some_and(|scratch| crate::linkage::resolved(scratch) == draft_path)
                    || (!file.path.as_os_str().is_empty()
                        && crate::linkage::resolved(&file.path) == draft_path)
            }) {
                continue;
            }
            if let Some(stamp) = &draft.legacy_stamp
                && let Some(id) = self.legacy_copy(&draft)
            {
                self.scratch
                    .imports
                    .remember(id, &draft.path, stamp.clone());
                self.scratch.leases.insert(draft_path, draft.lease);
                continue;
            }
            let owned = draft.proof.is_some();
            // A session snapshot written before this feature existed (or one
            // that raced with a mirror write) may still describe the same
            // untitled tab. Adopt only identical content: matching names are
            // not identity and must never overwrite an independent inline copy.
            // Compare stems because a
            // draft that switched to Markdown carries a `.md` file extension.
            let inline = self.files.iter().position(|file| {
                file.is_untitled()
                    && file.scratch_path.is_none()
                    && (!self.scratch.imports.contains(file.id)
                        || (owned && draft.matches_tab(file)))
                    && file
                        .draft_text
                        .as_deref()
                        .is_some_and(|text| !text.is_empty() && text == draft.text)
                    && draft_stem(&file.name) == draft_stem(&draft.name)
            });
            if owned || draft.legacy_stamp.is_some() {
                self.scratch.leases.insert(draft_path, draft.lease);
            }
            if let Some(proof) = &draft.proof {
                self.scratch.owned.insert(draft.path.clone(), proof.clone());
            }
            if let Some(index) = inline {
                let file = &mut self.files[index];
                if file.language_override.is_none() {
                    file.language_override = draft.language_override;
                }
                file.pinned |= draft.pinned;
                if let Some(mode) = draft.markdown_mode
                    && crate::markdown::is_markdown(file)
                {
                    file.markdown_mode = mode;
                }
                if !owned {
                    if let Some(stamp) = draft.legacy_stamp {
                        self.scratch.imports.remember(file.id, &draft.path, stamp);
                    }
                    continue;
                }
                file.scratch_path = Some(draft.path);
                file.mirror_proof = draft.proof;
                self.scratch.written.insert(
                    file.id,
                    (file.content_revision, file.editor_state.large.revision),
                );
                continue;
            }
            let id = self.next_file_id;
            self.next_file_id += 1;
            if let Some(stamp) = draft.legacy_stamp {
                self.scratch.imports.remember(id, &draft.path, stamp);
            }
            let line_ending = crate::line_endings::Counts::of(&draft.text)
                .preferred(crate::line_endings::LineEnding::default());
            let character_count = draft.text.chars().count();
            let mut file = LoadedFile {
                pinned: draft.pinned,
                id,
                path: PathBuf::new(),
                name: draft.name,
                bytes: Default::default(),
                is_binary: false,
                view: ViewMode::Text,
                language_override: draft.language_override,
                draft_text: Some(draft.text),
                editor_state: crate::editor::EditorState::default(),
                encoding: recovery::Encoding::default(),
                saved_bytes: Default::default(),
                character_count,
                saved_large_revision: None,
                bytes_dirty: false,
                hex_preview_error: None,
                content_revision: 0,
                saved_encoding: recovery::Encoding::default(),
                source_path: None,
                disk: crate::linkage::DiskState::default(),
                line_ending,
                markdown_mode: draft.markdown_mode.unwrap_or(self.markdown_mode),
                markdown: crate::markdown::State::default(),
                saved_generation: 0,
                scratch_path: owned.then_some(draft.path),
                mirror_proof: draft.proof,
            };
            if untitled_number(&file.name).is_some()
                && self.files.iter().any(|open| {
                    open.is_untitled() && draft_stem(&open.name) == draft_stem(&file.name)
                })
            {
                file.name = format!("{} {}", tr(self.lang).untitled, self.next_untitled_number());
            }
            file.sync_draft();
            self.scratch.written.insert(
                id,
                (file.content_revision, file.editor_state.large.revision),
            );
            self.files.push(file);
        }
    }

    /// Apply the metadata stored alongside a session. Version 1 kept untitled
    /// drafts outside the file records; version 2 stores them as records, so this
    /// mainly fills in state for older snapshots. Metadata whose mirror is gone
    /// is ignored rather than reopened as an empty tab.
    pub(crate) fn restore_scratch_meta(&mut self, meta: &[recovery::ScratchMeta]) {
        if meta.is_empty() {
            // v2 already has the exact order, including draft pins interleaved
            // with real files. Only move newly discovered pins to the front.
            self.files.sort_by_key(|file| !file.pinned);
            return;
        }
        for entry in meta {
            let stem = draft_stem(&entry.file_name);
            let found = self.files.iter().position(|file| {
                file.is_untitled()
                    && (draft_stem(&file.name) == stem
                        || file
                            .scratch_path
                            .as_ref()
                            .and_then(|path| path.file_name())
                            .is_some_and(|name| name == entry.file_name.as_str()))
            });
            // A missing mirror must not resurrect a blank tab: older snapshots
            // could leave metadata behind after the draft itself was deleted.
            let Some(index) = found else {
                continue;
            };
            let file = &mut self.files[index];
            file.pinned = entry.pinned;
            if let Some(language) = &entry.language {
                file.language_override = Some(language.clone());
            }
            if let Some(mode) = entry.markdown_mode
                && crate::markdown::is_markdown(file)
            {
                file.markdown_mode = mode;
            }
        }
        // Pinned tabs belong to the leading region. Drafts come back from the
        // directory in path order, so move them into the order the session stored
        // and insert them after any pinned real files.
        let mut pinned_drafts = Vec::new();
        let mut rest = Vec::with_capacity(self.files.len());
        for file in std::mem::take(&mut self.files) {
            if file.pinned && file.is_untitled() {
                pinned_drafts.push(file);
            } else {
                rest.push(file);
            }
        }
        pinned_drafts.sort_by_key(|file| {
            meta.iter()
                .position(|entry| {
                    draft_stem(&entry.file_name) == draft_stem(&file.name)
                        || file
                            .scratch_path
                            .as_ref()
                            .and_then(|path| path.file_name())
                            .is_some_and(|name| name == entry.file_name.as_str())
                })
                .unwrap_or(usize::MAX)
        });
        let insert_at = rest
            .iter()
            .rposition(|file| file.pinned)
            .map_or(0, |index| index + 1);
        rest.splice(insert_at..insert_at, pinned_drafts);
        self.files = rest;
    }

    /// Retire migration sources only after their replacement session is durable.
    pub(crate) fn scratch_snapshot_committed(&mut self) {
        self.scratch.rewrites.committed(&self.scratch.leases);
        if !self.scratch.imports.is_empty() {
            self.write_draft_meta(true);
        }
        for path in std::mem::take(&mut self.scratch.pending_retire) {
            if self
                .files
                .iter()
                .any(|file| file.scratch_path.as_deref() == Some(&path))
            {
                continue;
            }
            let key = crate::linkage::resolved(&path);
            if self.scratch.leases.contains_key(&key) {
                if !self.mirror_path_in_use(&path)
                    && self.scratch.matches_proof(&path)
                    && let Err(error) = remove(&path)
                {
                    self.report_scratch_error(&error);
                    self.scratch.pending_retire.push(path);
                    continue;
                }
                self.scratch.leases.remove(&key);
            }
            self.scratch.owned.remove(&path);
            remove_sidecar(&path);
        }
    }

    /// Remove the mirror belonging to a tab that is being closed on purpose.
    pub(crate) fn retire_file(&mut self, file: LoadedFile) {
        // All final removals, including transfers and batch closes, pass here.
        // Pending closes and failed handoffs must keep the live editor history.
        self.retired_tabs.push(file.id);
        self.json_view.release_source(file.id);
        self.advanced_search.release_source(file.id);
        self.auto_save_state.remove(&file.id);
        if let Some(path) = file
            .scratch_path
            .as_ref()
            .filter(|p| self.scratch.published.contains_key(*p))
        {
            self.scratch.defer(file.id, path.clone());
            return;
        }
        if let Some(path) = &file.scratch_path
            && self.scratch.matches_proof(path)
            && self
                .scratch
                .leases
                .contains_key(&crate::linkage::resolved(path))
            && let Err(error) = remove(path)
        {
            self.report_scratch_error(&error);
        }
        if let Some(path) = &file.scratch_path {
            self.scratch.leases.remove(&crate::linkage::resolved(path));
            self.scratch.owned.remove(path);
        }
        self.scratch.written.remove(&file.id);
        if let Some(path) = file.scratch_path.as_ref() {
            remove_sidecar(path);
        }
    }

    /// A successful Save As turns the draft into a real file; its mirror is no
    /// longer needed. Saving to the mirror path itself keeps that file.
    pub(crate) fn retire_mirror_after_save(
        &mut self,
        id: u64,
        mirror: Option<PathBuf>,
        target: &Path,
    ) {
        if let Some(path) = mirror {
            if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
                file.scratch_path = None;
                file.mirror_proof = None;
            }
            if self.scratch.published.contains_key(&path)
                && crate::linkage::resolved(&path) != crate::linkage::resolved(target)
            {
                self.scratch.defer(id, path);
                return;
            }
            if self
                .scratch
                .leases
                .contains_key(&crate::linkage::resolved(&path))
                && crate::linkage::resolved(&path) != crate::linkage::resolved(target)
                && self.scratch.matches_proof(&path)
                && let Err(error) = remove(&path)
            {
                self.report_scratch_error(&error);
            }
            self.scratch.leases.remove(&crate::linkage::resolved(&path));
            self.scratch.written.remove(&id);
            self.scratch.owned.remove(&path);
            remove_sidecar(&path);
        }
    }

    fn report_scratch_error(&mut self, error: &io::Error) {
        let message = format!("{}: {error}", tr(self.lang).scratch_write_failed);
        if self.scratch.last_error.as_deref() != Some(message.as_str()) {
            self.scratch.last_error = Some(message.clone());
            self.io_error = Some(message);
        }
    }

    /// Human-readable directory shown in settings, including the default.
    pub(crate) fn scratch_display_root(&self) -> Option<PathBuf> {
        self.scratch_root()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_gates_block_flat_and_namespaced_claims_without_root_recursion() {
        let root = tempfile::tempdir().unwrap();
        let edits = root.path().join("edits");
        std::fs::create_dir_all(&edits).unwrap();
        let root_held = root_lock(root.path()).unwrap();
        // A root-held allocation can claim: claim must not reacquire root_lock.
        drop(claim(&root.path().join("untitled.txt")).unwrap());
        let draft_gate = edit_claim_gate(root.path()).unwrap();
        assert!(claim(&root.path().join("another.txt")).is_err());
        drop(draft_gate);
        let edit_gate = edit_claim_gate(&edits).unwrap();
        assert!(claim(&edits.join("flat.txt")).is_err());
        assert!(claim(&edits.join("window-a/namespaced.txt")).is_err());
        drop(edit_gate);
        let lease = claim(&edits.join("window-a/namespaced.txt")).unwrap();
        // Claim releases the gate, but retains independent mirror ownership.
        let available_gate = edit_claim_gate(&edits).unwrap();
        drop(available_gate);
        assert!(claim(&edits.join("window-a/namespaced.txt")).is_err());
        drop(lease);
        drop(root_held);
    }

    #[test]
    fn lock_only_namespaces_are_removed_but_live_locks_and_mirrors_survive() {
        let root = tempfile::tempdir().unwrap();
        let stale = root.path().join("edits/window-stale");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join(".old.txt.litetext-lock"), []).unwrap();
        let live = root.path().join("edits/window-live/mirror.txt");
        let held = claim(&live).unwrap();
        let unknown = root.path().join("edits/window-unknown");
        std::fs::create_dir_all(&unknown).unwrap();
        std::fs::write(unknown.join(".foreign-lock"), []).unwrap();
        let data = root.path().join("edits/window-data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("mirror.txt"), "unsaved").unwrap();
        remove_empty_edit_dirs(root.path());
        assert!(!stale.exists());
        assert!(live.parent().unwrap().exists());
        assert!(unknown.exists());
        assert_eq!(
            std::fs::read_to_string(data.join("mirror.txt")).unwrap(),
            "unsaved"
        );
        drop(held);
        remove_empty_edit_dirs(root.path());
        assert!(!live.parent().unwrap().exists());
        // A future claim recreates the namespace under the same gate.
        let _again = claim(&live).unwrap();
        assert!(live.parent().unwrap().exists());
    }

    #[test]
    fn finder_only_namespace_is_empty_but_real_content_is_retained() {
        let root = tempfile::tempdir().unwrap();
        let empty = root.path().join("edits/window-finder");
        let kept = root.path().join("edits/window-content");
        for dir in [&empty, &kept] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(".DS_Store"), "finder").unwrap();
        }
        std::fs::write(kept.join("content.txt"), "unsaved").unwrap();
        remove_empty_edit_dirs(root.path());
        assert!(!empty.exists());
        assert!(kept.join(".DS_Store").exists());
        assert_eq!(
            std::fs::read_to_string(kept.join("content.txt")).unwrap(),
            "unsaved"
        );
    }

    #[test]
    fn startup_maintenance_removes_only_empty_known_edit_namespaces() {
        let temp = tempfile::tempdir().unwrap();
        let edits = temp.path().join("edits");
        for name in [
            "window-empty",
            "process-123",
            "window-kept",
            "personal-folder",
        ] {
            std::fs::create_dir_all(edits.join(name)).unwrap();
        }
        std::fs::write(edits.join("window-kept/mirror.txt"), "unsaved").unwrap();
        let mut app = test_app(temp.path());
        app.scratch_maintenance();
        assert!(!edits.join("window-empty").exists());
        assert!(!edits.join("process-123").exists());
        assert!(edits.join("personal-folder").is_dir());
        assert_eq!(
            std::fs::read_to_string(edits.join("window-kept/mirror.txt")).unwrap(),
            "unsaved"
        );
        app.scratch_maintenance();
        assert!(edits.join("window-kept").is_dir());
    }

    fn test_app(root: &Path) -> LiteTextApp {
        LiteTextApp {
            scratch_dir: Some(root.to_path_buf()),
            recovery_path_override: Some(root.join("recovery/session.json")),
            ..Default::default()
        }
    }

    fn make_draft(root: &Path, text: &str, markdown: bool) {
        let mut owner = test_app(root);
        owner.new_document();
        let file = owner.active_mut().unwrap();
        file.draft_text = Some(text.into());
        file.language_override = markdown.then(|| "Markdown".into());
        file.sync_draft();
        owner.scratch_flush(None, true);
        assert!(owner.has_current_draft(owner.active().unwrap()));
    }

    fn only_file(root: &Path) -> Option<PathBuf> {
        std::fs::read_dir(root)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name().is_some_and(|name| {
                    !name.to_string_lossy().starts_with('.')
                        && name != "session.json"
                        && name != DRAFT_META_FILE
                })
            })
    }

    #[test]
    fn failed_mirror_update_keeps_old_copy_until_inline_snapshot_commits() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("old durable".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let path = app.active().unwrap().scratch_path.clone().unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        app.active_mut().unwrap().draft_text = Some("latest text".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old durable");
        assert!(app.active().unwrap().scratch_path.is_none());
        assert!(
            claim(&path).is_err(),
            "stale copy cannot be adopted before commit"
        );
        app.write_recovery().unwrap();
        let session = recovery::load(&dir.path().join("recovery/session.json"))
            .unwrap()
            .unwrap();
        assert_eq!(
            session.restore()[0].draft_text.as_deref(),
            Some("latest text")
        );
    }

    #[test]
    fn mirror_claim_is_exclusive_across_processes() {
        const CHILD: &str = "LITETEXT_TEST_LOCK_PATH";
        if let Some(path) = std::env::var_os(CHILD) {
            assert!(claim(Path::new(&path)).is_err());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cross-process.txt");
        std::fs::write(&path, "before").unwrap();
        let lease = claim(&path).unwrap();
        // Replacing the content inode must not release sidecar ownership.
        recovery::atomic_write(&path, b"after").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "scratch::tests::mirror_claim_is_exclusive_across_processes",
            ])
            .env(CHILD, &path)
            .status()
            .unwrap();
        assert!(status.success());
        drop(lease);
        assert!(claim(&path).is_ok());
    }

    #[test]
    fn live_window_drafts_are_not_adopted_and_drop_releases_claim() {
        let dir = tempfile::tempdir().unwrap();
        let mut owner = test_app(dir.path());
        owner.new_document();
        owner.active_mut().unwrap().draft_text = Some("owner body".into());
        owner.active_mut().unwrap().sync_draft();
        owner.scratch_flush(None, true);
        let path = owner.active().unwrap().scratch_path.clone().unwrap();
        assert!(claim(&path).is_err());
        let mut other = test_app(dir.path());
        other.open_scratch_files();
        assert!(other.files.is_empty());
        drop(owner);
        other.open_scratch_files();
        assert_eq!(other.files.len(), 1);
        assert_eq!(other.files[0].draft_text.as_deref(), Some("owner body"));
    }

    #[test]
    fn metadata_updates_preserve_other_windows_entries() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = test_app(dir.path());
        let mut b = test_app(dir.path());
        for (app, text) in [(&mut a, "A"), (&mut b, "B")] {
            app.new_document();
            app.active_mut().unwrap().draft_text = Some(text.into());
            app.active_mut().unwrap().pinned = true;
            app.active_mut().unwrap().sync_draft();
            app.scratch_flush(None, true);
        }
        a.flush_draft_meta();
        b.flush_draft_meta();
        assert_eq!(read_draft_meta(dir.path()).len(), 2);
    }

    #[test]
    fn session_restore_never_inherits_another_windows_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("private".into());
        app.active_mut().unwrap().sync_draft();
        app.write_recovery().unwrap();
        let session = recovery::load(&dir.path().join("recovery/session.json"))
            .unwrap()
            .unwrap();
        let (files, leases) = session
            .restore_claimed(&mut Vec::new(), &mut Default::default(), crate::Lang::En)
            .unwrap();
        assert!(files.is_empty());
        assert!(leases.is_empty());
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("private"));
        let mut other = test_app(dir.path());
        other.start_restore(
            dir.path().join("recovery/session.json"),
            Some(dir.path().to_path_buf()),
        );
        other.finish_restore();
        assert!(
            other.files.is_empty(),
            "background restore must also skip owned mirrors"
        );
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("private"));
    }

    #[test]
    fn unchanged_metadata_does_not_try_shared_root_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("body".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let lock = root_lock(dir.path()).unwrap();
        app.io_error = None;
        app.flush_draft_meta();
        assert!(
            app.io_error.is_none(),
            "unchanged metadata uses only local cached state"
        );
        drop(lock);
    }

    #[test]
    fn newly_allocated_publication_never_clobbers_existing_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collision.txt");
        std::fs::write(&path, "original").unwrap();
        assert!(create_mirror(&path, b"replacement").is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
    }

    #[test]
    fn same_named_inline_and_disk_drafts_with_different_content_are_both_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("new inline".into());
        app.active_mut().unwrap().sync_draft();
        make_draft(dir.path(), "old disk", false);
        app.open_scratch_files();
        assert_eq!(app.files.len(), 2);
        assert!(
            app.files
                .iter()
                .any(|f| f.draft_text.as_deref() == Some("new inline"))
        );
        assert!(
            app.files
                .iter()
                .any(|f| f.draft_text.as_deref() == Some("old disk"))
        );
        assert_ne!(app.files[0].name, app.files[1].name);
    }

    #[test]
    fn new_numbers_reserve_cached_and_legacy_collision_names() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "未命名 1.txt",
            "未命名 1 (2).txt",
            "Untitled 2.md",
            "未命名 3.txt",
        ] {
            std::fs::write(dir.path().join(name), "preserve").unwrap();
        }
        let mut app = test_app(dir.path());
        app.new_document();
        assert_eq!(app.active().unwrap().name, "未命名 4");
        assert_eq!(untitled_number("未命名 1 (2).txt"), Some(1));
        assert_eq!(untitled_number("Untitled 5.md"), Some(5));
        assert_eq!(untitled_number("notes 1.txt"), None);
    }

    #[test]
    fn late_cache_collision_renumbers_tab_without_overwriting_either_draft() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        std::fs::write(dir.path().join("未命名 1.txt"), "another window").unwrap();
        app.active_mut().unwrap().draft_text = Some("new draft".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert_eq!(app.active().unwrap().name, "未命名 2");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("未命名 1.txt")).unwrap(),
            "another window"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("未命名 2.txt")).unwrap(),
            "new draft"
        );
        assert!(!dir.path().join("未命名 1 (2).txt").exists());
    }

    #[test]
    fn untitled_draft_is_mirrored_updated_and_removed_only_when_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("first draft".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);

        let mirror = only_file(dir.path()).expect("mirror created");
        assert_eq!(std::fs::read_to_string(&mirror).unwrap(), "first draft");

        app.active_mut().unwrap().draft_text = Some("second draft".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert_eq!(std::fs::read_to_string(&mirror).unwrap(), "second draft");

        // Normal shutdown keeps the mirror for the next launch.
        app.write_recovery().unwrap();
        assert!(mirror.exists());

        let id = app.active_id.unwrap();
        app.close_tab(id);
        assert!(
            mirror.exists(),
            "the previous snapshot still references this mirror"
        );
        app.write_recovery().unwrap();
        assert!(!mirror.exists(), "committed close removes the mirror");
    }

    #[test]
    fn clearing_an_untitled_draft_removes_its_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("content".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert!(only_file(dir.path()).is_some());

        app.active_mut().unwrap().draft_text = Some(String::new());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert!(only_file(dir.path()).is_none());
        assert!(app.active().unwrap().scratch_path.is_none());
    }

    #[test]
    fn saving_to_a_real_file_removes_the_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("save me".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let mirror = only_file(dir.path()).expect("mirror created");
        let id = app.active_id.unwrap();
        let target = dir.path().join("saved.txt");

        assert!(app.request_save_to(id, target.clone()));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "save me");
        assert!(!mirror.exists(), "Save As retires the untitled mirror");
        assert!(app.files[0].scratch_path.is_none());
        assert!(!app.files[0].is_untitled());
    }

    #[test]
    fn excluded_mirrors_require_proof_and_are_copied_once_without_reusing_the_source() {
        for session in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let mut seed = test_app(root);
            let mut meta = HashMap::new();
            let text = "\u{feff}old draft";
            for title in [".env", "sample.tmp", "session.json"] {
                seed.new_document();
                let file = seed.active_mut().unwrap();
                file.name = title.into();
                file.draft_text = Some(text.into());
                file.sync_draft();
                let name = original_mirror_name(title, false);
                let path = root.join(&name);
                std::fs::write(&path, text).unwrap();
                let proof = Proof {
                    stamp: mirror_stamp(&path).unwrap(),
                    hash: Sha256::digest(text.as_bytes()).into(),
                };
                file.scratch_path = Some(path);
                file.mirror_proof = Some(proof.clone());
                meta.insert(
                    name,
                    DraftMeta {
                        name: Some(title.into()),
                        proof: Some(proof),
                        ..Default::default()
                    },
                );
            }
            for name in [
                ".other.txt",
                "unrelated.tmp",
                "preferences.json",
                ".litetext-scratch.lock",
            ] {
                std::fs::write(root.join(name), "untouched").unwrap();
                meta.insert(
                    name.into(),
                    DraftMeta {
                        name: Some(name.into()),
                        ..Default::default()
                    },
                );
            }
            let changed = root.join("changed.tmp");
            std::fs::write(&changed, "unrelated").unwrap();
            meta.insert(
                "changed.tmp".into(),
                DraftMeta {
                    name: Some("changed.tmp".into()),
                    proof: Some(Proof {
                        stamp: mirror_stamp(&changed).unwrap(),
                        hash: [0; 32],
                    }),
                    ..Default::default()
                },
            );
            std::fs::write(
                root.join(DRAFT_META_FILE),
                serde_json::to_vec(&meta).unwrap(),
            )
            .unwrap();
            if session {
                recovery::store_buffers(
                    &seed.recovery_path().unwrap(),
                    &seed.files,
                    seed.active_id,
                    true,
                )
                .unwrap();
            }
            drop(seed);
            for round in 0..3 {
                let mut restored = test_app(root);
                restored.restore_session();
                assert_eq!(restored.io_error, None);
                assert_eq!(restored.files.len(), 3);
                for f in &mut restored.files {
                    assert!(matches!(
                        f.name.as_str(),
                        ".env" | "sample.tmp" | "session.json"
                    ));
                    assert_eq!(
                        f.draft_text.as_deref(),
                        Some(if round == 0 { text } else { "edited" })
                    );
                    if round == 0 {
                        assert!(f.scratch_path.is_none());
                        f.draft_text = Some("edited".into());
                        f.sync_draft();
                    }
                }
                restored.write_recovery().unwrap();
                for f in &restored.files {
                    let new_path = f.scratch_path.as_ref().unwrap();
                    assert!(draft_file_name(
                        new_path.file_name().unwrap().to_str().unwrap()
                    ));
                    let source = root.join(original_mirror_name(&f.name, false));
                    assert_eq!(std::fs::read_to_string(source).unwrap(), text);
                }
                assert_eq!(std::fs::read_to_string(&changed).unwrap(), "unrelated");
                assert!(!root.join(migration::BACKUPS).exists());
            }
        }
    }

    #[test]
    fn special_title_background_mirror_does_not_clobber_an_existing_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let occupied = root.join(mirror_file_name(".env", false));
        std::fs::write(&occupied, "unrelated").unwrap();
        let mut app = test_app(root);
        app.restore_session_on_startup = false;
        app.new_document();
        let f = app.active_mut().unwrap();
        f.name = ".env".into();
        f.draft_text = Some("\u{feff}".into());
        f.sync_draft();
        let ctx = egui::Context::default();
        app.scratch_flush(Some(&ctx), false);
        assert!(app.scratch.pending.is_some());
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.scratch.pending.is_some() {
            app.scratch_flush(Some(&ctx), false);
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(app.has_current_draft(app.active().unwrap()));
        drop(app);
        let drafts = scan(Some(root));
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].name, ".env");
        assert_eq!(drafts[0].text, "\u{feff}");
        assert_eq!(std::fs::read_to_string(occupied).unwrap(), "unrelated");
    }

    #[test]
    fn oversized_directory_only_mirror_requires_a_close_decision() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.restore_session_on_startup = false;
        app.new_document();
        let f = app.active_mut().unwrap();
        f.draft_text = Some("x".repeat(MAX_SCAN_BYTES as usize + 1));
        f.content_revision += 1;
        assert!(app.write_recovery().is_err());
        assert!(!app.has_current_draft(app.active().unwrap()));
        assert!(app.needs_window_confirmation(false));
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            crate::RecoveryIndicator::Pending
        );
    }

    #[test]
    fn startup_adopts_only_drafts_created_by_this_app() {
        let dir = tempfile::tempdir().unwrap();
        make_draft(dir.path(), "draft body", false);
        std::fs::write(dir.path().join("未命名 3.txt"), "ordinary document").unwrap();
        std::fs::write(dir.path().join("notes.md"), "# Not a draft").unwrap();
        std::fs::write(dir.path().join("笔记.md"), "renamed draft").unwrap();
        let mut meta = read_draft_meta(dir.path());
        meta.insert(
            "笔记.md".into(),
            DraftMeta {
                name: Some("笔记".into()),
                pinned: true,
                ..Default::default()
            },
        );
        std::fs::write(
            dir.path().join(DRAFT_META_FILE),
            serde_json::to_vec(&meta).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.path().join("ignored.bin"), [0u8, 159, 146, 150]).unwrap();
        std::fs::write(dir.path().join(".hidden"), "hidden").unwrap();

        let mut app = test_app(dir.path());
        app.open_scratch_files();
        assert_eq!(
            app.files.len(),
            2,
            "ordinary documents in a cache directory stay closed"
        );
        let draft = app
            .files
            .iter()
            .find(|file| file.name == "未命名 1")
            .unwrap();
        assert!(draft.path.as_os_str().is_empty());
        assert!(draft.source_path.is_none());
        assert_eq!(draft.draft_text.as_deref(), Some("draft body"));
        assert!(draft.scratch_path.is_some());
        let renamed = app.files.iter().find(|file| file.name == "笔记").unwrap();
        assert_eq!(renamed.draft_text.as_deref(), Some("renamed draft"));
        assert!(renamed.pinned);
        assert!(renamed.scratch_path.is_none());
        assert!(!dir.path().join(".未命名 3.txt.litetext-lock").exists());
        assert!(
            !dir.path().join(".notes.md.litetext-lock").exists(),
            "unrelated files must not gain lock sidecars"
        );
    }

    #[test]
    fn session_recovery_does_not_duplicate_mirrored_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("persisted draft".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        app.write_recovery().unwrap();

        let session = recovery::load(&dir.path().join("recovery/session.json"))
            .unwrap()
            .unwrap();
        assert_eq!(
            session.record_count_for_testing(),
            1,
            "the tab is stored once, as metadata plus a mirror path"
        );
        let json = std::fs::read_to_string(dir.path().join("recovery/session.json")).unwrap();
        assert!(
            !json.contains("persisted draft"),
            "the mirrored body must not be duplicated in the session"
        );
        assert!(
            json.contains("\"mirror\""),
            "the session must point at the mirror"
        );
        assert_eq!(session.scratch_active(), None);

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files.len(), 1);
        assert_eq!(
            restored.files[0].draft_text.as_deref(),
            Some("persisted draft")
        );
        assert!(restored.files[0].is_scratch_mirror());
        assert_eq!(restored.active_id, Some(restored.files[0].id));
    }

    #[test]
    fn session_untitled_tab_adopts_its_mirror_instead_of_duplicating() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = LiteTextApp {
            recovery_path_override: Some(dir.path().join("recovery/session.json")),
            ..Default::default()
        };
        first.new_document();
        first.active_mut().unwrap().draft_text = Some("stale session text".into());
        first.active_mut().unwrap().sync_draft();
        first.write_recovery().unwrap();
        // The mirror is newer than the session snapshot.
        make_draft(dir.path(), "newer mirror text", false);

        first.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(
            restored.files.len(),
            2,
            "different content with the same name must not be discarded"
        );
        assert!(
            restored
                .files
                .iter()
                .any(|file| file.draft_text.as_deref() == Some("stale session text"))
        );
        assert!(restored.files.iter().any(|file| file.draft_text.as_deref()
            == Some("newer mirror text")
            && file.is_scratch_mirror()));
    }

    #[test]
    fn scratch_pin_names_restore_the_recorded_pinned_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        let first = app.active_id.unwrap();
        app.active_mut().unwrap().draft_text = Some("first".into());
        app.active_mut().unwrap().sync_draft();
        app.new_document();
        let second = app.active_id.unwrap();
        app.active_mut().unwrap().draft_text = Some("second".into());
        app.active_mut().unwrap().sync_draft();
        app.toggle_pin(second);
        app.toggle_pin(first);
        app.write_recovery().unwrap();

        let session = recovery::load(&dir.path().join("recovery/session.json"))
            .unwrap()
            .unwrap();
        assert_eq!(session.record_count_for_testing(), 2);
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("recovery/session.json")).unwrap(),
        )
        .unwrap();
        let names: Vec<&str> = json["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|record| record["pinned"] == true)
            .map(|record| record["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["未命名 2", "未命名 1"],
            "pin order follows the tab strip"
        );

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        let pinned: Vec<&str> = restored
            .files
            .iter()
            .filter(|file| file.pinned)
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(pinned, ["未命名 2", "未命名 1"]);
    }

    #[test]
    fn scratch_markdown_mode_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        {
            let file = app.active_mut().unwrap();
            file.draft_text = Some("# draft\n\ntext\n".into());
            file.language_override = Some("Markdown".into());
            file.markdown_mode = crate::markdown::Mode::Split;
            file.sync_draft();
        }
        app.scratch_flush(None, true);
        app.write_recovery().unwrap();

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files.len(), 1);
        assert_eq!(
            restored.files[0].markdown_mode,
            crate::markdown::Mode::Split,
            "a mirrored draft keeps its own Markdown view"
        );
    }

    #[test]
    fn scratch_language_override_survives_restart_and_can_be_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("{\"a\": 1}".into());
        app.active_mut().unwrap().sync_draft();
        app.active_mut().unwrap().language_override = Some("JSON".into());
        app.scratch_flush(None, true);
        app.write_recovery().unwrap();

        let session = recovery::load(&dir.path().join("recovery/session.json"))
            .unwrap()
            .unwrap();
        assert_eq!(session.record_count_for_testing(), 1);
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("recovery/session.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            json["files"][0]["language_override"].as_str(),
            Some("JSON"),
            "the manual language choice travels with the tab record"
        );
        assert!(
            json["files"][0]["mirror"]
                .as_str()
                .is_some_and(|path| path.ends_with(".txt")),
            "a language override must not rename the mirror"
        );

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files.len(), 1);
        assert_eq!(
            restored.files[0].language_override.as_deref(),
            Some("JSON"),
            "a restored draft keeps its manual language"
        );
        assert_eq!(
            crate::workspace_theme::effective_language(&restored.files[0]),
            "JSON"
        );

        // Clearing the override (Auto) must not resurrect the stored choice.
        restored.active_mut().unwrap().language_override = None;
        restored.write_recovery().unwrap();
        let session = recovery::load(&dir.path().join("recovery/session.json"))
            .unwrap()
            .unwrap();
        assert!(
            session.record_count_for_testing() == 1,
            "the cleared draft is still represented by its record"
        );
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("recovery/session.json")).unwrap(),
        )
        .unwrap();
        assert!(
            json["files"]
                .as_array()
                .unwrap()
                .iter()
                .all(|record| record["language_override"].is_null()),
            "an Auto draft must not keep writing a language"
        );
        restored.scratch.leases.clear();
        let mut again = test_app(dir.path());
        again.restore_session();
        assert_eq!(again.files[0].language_override, None);
        assert_ne!(
            crate::workspace_theme::effective_language(&again.files[0]),
            "JSON"
        );
    }

    #[test]
    fn explicit_non_markdown_choice_is_not_replaced_by_the_mirror_extension() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("# heading".into());
        app.active_mut().unwrap().sync_draft();
        app.active_mut().unwrap().language_override = Some("Markdown".into());
        app.scratch_flush(None, true);
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(mirror.extension().unwrap(), "md");

        // The picker can still choose a non-Markdown language afterwards. The
        // mirror is renamed to `.txt`, but the explicit choice must come back
        // instead of being replaced by extension-derived language detection.
        app.active_mut().unwrap().language_override = Some("Rust".into());
        app.write_recovery().unwrap();
        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files[0].language_override.as_deref(), Some("Rust"));
        assert_eq!(
            restored.files[0]
                .scratch_path
                .as_ref()
                .unwrap()
                .extension()
                .unwrap(),
            "txt",
            "the mirror extension follows Markdown-ness, not the chosen language"
        );
        assert!(!mirror.exists(), "the old .md mirror is replaced");
    }

    #[test]
    fn session_untitled_markdown_tab_adopts_its_md_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = LiteTextApp {
            recovery_path_override: Some(dir.path().join("recovery/session.json")),
            ..Default::default()
        };
        first.new_document();
        let file = first.active_mut().unwrap();
        file.draft_text = Some("older session text".into());
        file.language_override = Some("Markdown".into());
        file.sync_draft();
        // No mirror yet: the session snapshot still stores this tab.
        first.write_recovery().unwrap();
        assert!(
            recovery::load(&dir.path().join("recovery/session.json"))
                .unwrap()
                .unwrap()
                .has_files()
        );
        make_draft(dir.path(), "# newer mirror text", true);

        first.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(
            restored.files.len(),
            2,
            "independent inline and mirror content both survive"
        );
        assert!(
            restored
                .files
                .iter()
                .any(|file| file.draft_text.as_deref() == Some("older session text"))
        );
        let mirror = restored
            .files
            .iter()
            .find(|file| file.draft_text.as_deref() == Some("# newer mirror text"))
            .unwrap();
        assert!(crate::markdown::is_markdown(mirror));
        assert_eq!(
            mirror
                .scratch_path
                .as_ref()
                .and_then(|path| path.file_name())
                .unwrap(),
            "未命名 1.md"
        );
    }

    #[test]
    fn markdown_override_renames_the_mirror_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("# Heading\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);

        let text_mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(text_mirror.extension().unwrap(), "txt");
        assert_eq!(text_mirror.file_stem().unwrap(), "未命名 1");

        app.active_mut().unwrap().language_override = Some("Markdown".into());
        app.scratch_flush(None, true);
        let markdown_mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(markdown_mirror.extension().unwrap(), "md");
        assert_eq!(markdown_mirror.file_stem(), text_mirror.file_stem());
        app.write_recovery().unwrap();
        assert!(
            !text_mirror.exists(),
            "the old .txt mirror is not left behind"
        );
        assert_eq!(
            std::fs::read_to_string(&markdown_mirror).unwrap(),
            "# Heading\n"
        );

        // A restored draft reads the extension back as the Markdown override.
        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.open_scratch_files();
        assert_eq!(restored.files.len(), 1);
        assert!(crate::markdown::is_markdown(&restored.files[0]));

        restored.active_id = restored.files.first().map(|file| file.id);
        restored.active_mut().unwrap().language_override = None;
        restored.scratch_flush(None, true);
        let back = restored.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(back.extension().unwrap(), "txt");
        restored.write_recovery().unwrap();
        assert!(!markdown_mirror.exists(), "the .md mirror is replaced");
        assert_eq!(std::fs::read_to_string(&back).unwrap(), "# Heading\n");
    }

    #[test]
    fn changing_the_directory_moves_existing_mirrors() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let mut app = test_app(first.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("relocate me".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let old = app.active().unwrap().scratch_path.clone().unwrap();
        assert!(old.exists());

        app.scratch_dir = Some(second.path().to_path_buf());
        app.scratch_flush(None, true);
        let new = app.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(new.parent(), Some(second.path()));
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "relocate me");
        app.write_recovery().unwrap();
        assert!(!old.exists(), "the old mirror is not left behind");
    }

    fn walk_edits(root: &Path) -> Option<PathBuf> {
        let entries = std::fs::read_dir(root).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = walk_edits(&path) {
                    return Some(found);
                }
            } else if path.is_file() {
                return Some(path);
            }
        }
        None
    }

    #[test]
    fn unsaved_real_file_edits_live_in_the_edits_mirror_and_not_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("notes.txt");
        std::fs::write(&real, "original\n").unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        app.active_mut().unwrap().draft_text = Some("edited\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);

        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "original\n",
            "mirroring must never touch the original file"
        );
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert!(
            mirror.starts_with(dir.path().join("edits")),
            "real-file mirrors live in the window-scoped edits directory"
        );
        assert_eq!(std::fs::read_to_string(&mirror).unwrap(), "edited\n");

        app.write_recovery().unwrap();
        let snapshot = std::fs::read_to_string(dir.path().join("recovery/session.json")).unwrap();
        assert!(
            !snapshot.contains("edited"),
            "the session records a path, not the unsaved body"
        );
        let json: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert!(
            json["files"][0]["text"].is_null() && json["files"][0]["baseline"].is_null(),
            "a current mirror also replaces the inline body and baseline"
        );
        assert!(json["files"][0]["mirror"].as_str().is_some());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "original\n",
            "writing the session does not save the document"
        );

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files.len(), 1);
        let file = restored.active().unwrap();
        assert_eq!(file.draft_text.as_deref(), Some("edited\n"));
        assert!(file.is_modified());
        assert_eq!(file.path, std::fs::canonicalize(&real).unwrap());
        assert!(
            file.scratch_path
                .as_ref()
                .is_some_and(|path| path == &mirror)
        );
    }

    #[test]
    fn save_replaces_the_original_and_retires_the_real_file_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("notes.txt");
        std::fs::write(&real, "original\n").unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        app.active_mut().unwrap().draft_text = Some("edited\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let id = app.active_id.unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();

        assert!(app.request_save_to(id, real.clone()));
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "edited\n");
        assert!(!mirror.exists(), "Save removes the edit mirror");
        assert!(app.files[0].scratch_path.is_none());
        app.scratch_flush(None, true);
        assert!(
            app.files[0].scratch_path.is_none(),
            "a clean real file must not recreate a mirror"
        );
    }

    #[test]
    fn returning_to_the_saved_text_removes_the_edit_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("notes.txt");
        std::fs::write(&real, "original\n").unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        app.active_mut().unwrap().draft_text = Some("edited\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert!(mirror.exists());

        app.active_mut().unwrap().draft_text = Some("original\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert!(!mirror.exists(), "undoing all edits retires the mirror");
        assert!(app.files[0].scratch_path.is_none());
        assert!(!app.files[0].is_modified());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "original\n");
    }

    #[test]
    fn closing_a_dirty_real_file_removes_its_edit_mirror() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("notes.txt");
        std::fs::write(&real, "original\n").unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        app.active_mut().unwrap().draft_text = Some("edited\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let id = app.active_id.unwrap();
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert!(walk_edits(&dir.path().join("edits")).is_some());

        app.close_tab(id);
        assert!(!mirror.exists(), "closing the tab discards its edit mirror");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "original\n");
    }

    #[test]
    fn missing_mirrors_do_not_resurrect_blank_tabs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("recovery")).unwrap();
        std::fs::write(
            dir.path().join("recovery/session.json"),
            serde_json::to_vec(&serde_json::json!({
                "version": 1,
                "active_id": null,
                "scratch_active": "未命名 1.txt",
                "scratch_meta": [
                    { "file_name": "未命名 1.txt", "pinned": true },
                    { "file_name": "笔记.md", "pinned": true, "markdown_mode": "Split" }
                ],
                "scratch_pinned": [],
                "files": []
            }))
            .unwrap(),
        )
        .unwrap();
        let mut app = test_app(dir.path());
        app.restore_session();
        assert!(
            app.files.is_empty(),
            "metadata without a mirror must not reopen an empty tab"
        );
    }

    #[test]
    fn unavailable_edit_mirror_falls_back_to_an_inline_session() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("notes.txt");
        std::fs::write(&real, "original\n").unwrap();
        // A regular file where the edits directory should be makes every
        // mirror write fail.
        std::fs::write(dir.path().join("edits"), "not a directory").unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        app.active_mut().unwrap().draft_text = Some("edited\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        assert!(
            app.files[0].scratch_path.is_none(),
            "a failed mirror write must not leave a stale path"
        );
        app.write_recovery().unwrap();
        let snapshot = std::fs::read_to_string(dir.path().join("recovery/session.json")).unwrap();
        assert!(
            snapshot.contains("edited"),
            "the session must retain the text instead of losing it"
        );

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files[0].draft_text.as_deref(), Some("edited\n"));
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "original\n");
    }

    #[test]
    fn edit_mirror_preserves_the_document_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("utf16.txt");
        let original = recovery::Encoding::Utf16Le.encode("original\r\n").unwrap();
        std::fs::write(&real, &original).unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        assert_eq!(app.active().unwrap().encoding, recovery::Encoding::Utf16Le);
        app.active_mut().unwrap().draft_text = Some("edited\r\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);

        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert_eq!(
            std::fs::read(&mirror).unwrap(),
            recovery::Encoding::Utf16Le.encode("edited\r\n").unwrap(),
            "the mirror must not silently transcode the document"
        );
        app.write_recovery().unwrap();
        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files[0].draft_text.as_deref(), Some("edited\r\n"));
        assert_eq!(restored.files[0].encoding, recovery::Encoding::Utf16Le);
        assert_eq!(std::fs::read(&real).unwrap(), original);
    }

    #[test]
    fn detaching_a_real_file_retires_its_mirror_and_keeps_inline_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let real = docs.join("notes.txt");
        std::fs::write(&real, "original\n").unwrap();
        let mut app = test_app(dir.path());
        app.open_paths(vec![real.clone()]);
        app.active_mut().unwrap().draft_text = Some("edited\n".into());
        app.active_mut().unwrap().sync_draft();
        app.scratch_flush(None, true);
        let mirror = app.active().unwrap().scratch_path.clone().unwrap();
        assert!(mirror.exists());

        crate::linkage::detach(app.active_mut().unwrap());
        app.scratch_flush(None, true);
        assert!(
            mirror.exists(),
            "keep the mirror until the inline copy commits"
        );
        assert!(app.files[0].scratch_path.is_none());
        app.write_recovery().unwrap();
        assert!(!mirror.exists());

        app.scratch.leases.clear();
        let mut restored = test_app(dir.path());
        restored.restore_session();
        assert_eq!(restored.files.len(), 1);
        assert_eq!(restored.files[0].draft_text.as_deref(), Some("edited\n"));
        assert!(restored.files[0].path.as_os_str().is_empty());
        assert!(restored.files[0].source_path.is_some());
    }

    #[test]
    fn draft_metadata_survives_a_lost_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("keep my settings".into());
        file.sync_draft();
        file.pinned = true;
        file.language_override = Some("JSON".to_owned());
        app.scratch_flush(None, true);

        // No session is read here: only the hidden sidecar and the mirror exist.
        app.scratch.leases.clear();
        let drafts = scan(Some(dir.path()));
        assert_eq!(drafts.len(), 1);
        assert!(drafts[0].pinned, "a pinned draft stays pinned on rescan");
        assert_eq!(drafts[0].language_override.as_deref(), Some("JSON"));
    }

    #[test]
    fn orphan_edit_directories_keep_stable_snapshot_references() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("edits/window-old");
        let live = dir.path().join("edits/window-live");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&live).unwrap();
        std::fs::write(old.join("note-aaaaaaaaaaaaaaaa.txt"), "abandoned").unwrap();
        std::fs::write(live.join("note-bbbbbbbbbbbbbbbb.txt"), "in use").unwrap();
        let mut referenced = std::collections::HashSet::new();
        referenced.insert(crate::linkage::resolved(
            &live.join("note-bbbbbbbbbbbbbbbb.txt"),
        ));
        maintain_edits(dir.path(), &referenced).unwrap();

        assert!(
            old.exists(),
            "unclaimed snapshots may still reference old mirrors"
        );
        assert!(live.exists(), "a referenced mirror stays with its live tab");
        assert_eq!(
            std::fs::read_to_string(old.join("note-aaaaaaaaaaaaaaaa.txt")).unwrap(),
            "abandoned",
            "an unreferenced mirror is preserved in the flat directory"
        );
    }

    #[test]
    fn startup_without_a_session_still_opens_sidecar_pinned_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(dir.path());
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("draft text".into());
        app.active_mut().unwrap().sync_draft();
        app.active_mut().unwrap().pinned = true;
        app.active_mut().unwrap().language_override = Some("Python".to_owned());
        app.scratch_flush(None, true);

        app.scratch.leases.clear();
        let mut reopened = test_app(dir.path());
        reopened.restore_session();
        assert_eq!(reopened.files.len(), 1);
        assert!(reopened.files[0].pinned);
        assert_eq!(
            reopened.files[0].language_override.as_deref(),
            Some("Python")
        );
        assert_eq!(reopened.files[0].draft_text.as_deref(), Some("draft text"));
    }
}
