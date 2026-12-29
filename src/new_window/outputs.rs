//! Live window output guards. Store fingerprints only, never document text or paths.
use crate::{LiteTextApp, linkage};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(super) const INDEX: &str = "open-paths-v1";
pub(super) const REQUIRED: &str = "open-paths-required";
type Key = [u8; 32];

#[derive(Default)]
pub(crate) struct State {
    published: Option<Vec<(PathBuf, u64)>>,
}

fn keys(path: &Path) -> impl Iterator<Item = Key> {
    let path = linkage::resolved(path);
    let name: Key = Sha256::digest(path.as_os_str().as_encoded_bytes()).into();
    let identity = linkage::ReadStamp::path(&path).ok().map(|stamp| {
        let (volume, index) = stamp.identity();
        Sha256::digest(format!("identity:{volume}:{index}")).into()
    });
    std::iter::once(name).chain(identity)
}

impl LiteTextApp {
    fn window_directory(&self) -> Option<PathBuf> {
        #[cfg(test)]
        {
            let root = &self.preferences.config.as_ref()?.data;
            let dir = self.recovery_path_override.as_ref()?.parent()?.parent()?;
            dir.starts_with(root.join("windows"))
                .then(|| dir.to_path_buf())
        }
        #[cfg(not(test))]
        super::directory()
    }

    pub(crate) fn publish_open_paths(&mut self) {
        if self.preferences.config.is_none() || self.restoring() || super::finished() {
            return;
        }
        let Some(dir) = self.window_directory() else {
            return;
        };
        let paths = self
            .files
            .iter()
            .flat_map(|f| {
                std::iter::once(&f.path)
                    .chain(f.scratch_path.iter())
                    .chain(f.source_path.iter())
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| (p.as_path(), f.saved_generation))
            })
            .chain(self.scratch.deferred.paths().map(|p| (p, 0)))
            .chain(self.pending_open_paths().map(|p| (p, 0)))
            .chain(self.large_save.iter().map(|t| (t.target.as_path(), 0)));
        if let Some(previous) = &self.output_state.published
            && paths
                .clone()
                .eq(previous.iter().map(|(p, g)| (p.as_path(), *g)))
        {
            return;
        }
        let paths: Vec<_> = paths.map(|(p, g)| (p.to_path_buf(), g)).collect();
        let mut list: Vec<_> = paths.iter().flat_map(|(path, _)| keys(path)).collect();
        list.sort_unstable();
        list.dedup();
        let index = dir.join(INDEX);
        match crate::recovery::atomic_write(&index, list.as_flattened()) {
            Ok(()) => self.output_state.published = Some(paths),
            Err(err) => {
                let _ = fs::write(index, b"loading");
                self.output_state.published = None;
                self.io_error = Some(format!(
                    "无法登记打开的文件 / Cannot register open files: {err}"
                ));
            }
        }
    }

    pub(crate) fn other_window_uses(
        &self,
        target: &Path,
        manual_original: bool,
    ) -> io::Result<bool> {
        let Some(config) = &self.preferences.config else {
            return Ok(false);
        };
        let Some(own) = self.window_directory() else {
            return Ok(false);
        };
        let _guard = super::registry_lock(&config.data)?;
        let wanted: Vec<_> = keys(target).collect();
        for id in super::live_windows(&config.data)? {
            let dir = config.data.join("windows").join(id);
            if dir == own {
                continue;
            }
            let index = dir.join(INDEX);
            let bytes = match fs::symlink_metadata(&index) {
                Ok(meta) if meta.is_file() => fs::read(&index)?,
                Err(err)
                    if err.kind() == io::ErrorKind::NotFound
                        && matches!(fs::symlink_metadata(dir.join(REQUIRED)), Err(e) if e.kind()==io::ErrorKind::NotFound) =>
                {
                    if legacy_busy(&dir, target, manual_original)? {
                        return Ok(true);
                    }
                    continue;
                }
                _ => return Ok(true),
            };
            let (entries, rest) = bytes.as_chunks::<32>();
            if !rest.is_empty()
                || !entries.is_sorted()
                || wanted.iter().any(|key| entries.binary_search(key).is_ok())
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// v0.5.2 predates open-path registration. Its last session supplies positive
/// evidence of use, never overwrite permission. Only allow a fresh path or an
/// explicit save against the caller's own checked disk baseline.
fn legacy_busy(dir: &Path, target: &Path, manual_original: bool) -> io::Result<bool> {
    if !manual_original && target.try_exists()? {
        return Ok(true);
    }
    for name in ["session.json", "update-session.json"] {
        let path = dir.join("recovery").join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Ok(m) if m.is_file() && m.len() <= 8 * 1024 * 1024 => {}
            _ => return Ok(true),
        }
        let Some(session) = crate::recovery::load(&path)? else {
            return Ok(true);
        };
        if session.references_output(target) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn legacy_peer_allows_manual_checked_save_and_fresh_exports_only() {
    use fs2::FileExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let current = super::Runtime::start(root.into(), Some("newer")).unwrap();
    let mut app = LiteTextApp {
        recovery_path_override: Some(
            root.join("windows")
                .join(&current.id)
                .join("recovery/session.json"),
        ),
        scratch_dir: Some(root.join("drafts")),
        auto_save_seconds: 1,
        ..Default::default()
    };
    app.preferences.config = Some(crate::config::Files {
        root: root.join("settings"),
        data: root.into(),
    });
    let legacy = root.join("windows/older");
    fs::create_dir_all(legacy.join("recovery")).unwrap();
    let lease = fs::File::create_new(legacy.join("window.lock")).unwrap();
    lease.try_lock_exclusive().unwrap();
    let source = root.join("source.txt");
    fs::write(&source, b"base").unwrap();
    app.open_paths(vec![source.clone()]);
    let id = app.active_id.unwrap();
    let file = app.active_mut().unwrap();
    file.draft_text = Some("new".into());
    file.sync_draft();
    let ctx = crate::egui::Context::default();
    app.auto_save_tick(&ctx);
    app.auto_save_state.get_mut(&id).unwrap().1 -= std::time::Duration::from_secs(2);
    app.auto_save_tick(&ctx);
    assert_eq!(fs::read(&source).unwrap(), b"base");
    assert!(app.save_failure.is_none());
    assert!(app.save_file(id));
    assert_eq!(fs::read(&source).unwrap(), b"new");
    let copy = root.join("copy.txt");
    crate::advanced_search::export(&app, &copy, "first").unwrap();
    assert!(crate::advanced_search::export(&app, &copy, "second").is_err());
    assert_eq!(fs::read(&copy).unwrap(), b"first");
    let snapshot = legacy.join("recovery/session.json");
    crate::recovery::store_buffers(&snapshot, &app.files, Some(id), false).unwrap();
    assert!(app.output_in_use(&source, Some(id)));
    fs::write(&snapshot, b"broken").unwrap();
    assert!(app.output_in_use(&source, Some(id)));
    fs::remove_file(&snapshot).unwrap();
    fs::write(legacy.join(REQUIRED), []).unwrap();
    assert!(app.output_in_use(&source, Some(id)));
    fs::write(legacy.join(INDEX), b"loading").unwrap();
    assert!(app.output_in_use(&source, Some(id)));
    drop(lease);
    assert!(!app.output_in_use(&source, Some(id)));
}

#[test]
fn another_live_window_protects_documents_aliases_and_custom_mirrors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = root.join("source.html");
    fs::write(&original, "source").unwrap();
    let first = super::Runtime::start(root.into(), Some("first")).unwrap();
    let second = super::Runtime::start(root.into(), Some("second")).unwrap();
    let open = |runtime: &super::Runtime| {
        let mut app = LiteTextApp {
            recovery_path_override: Some(
                root.join("windows")
                    .join(&runtime.id)
                    .join("recovery/session.json"),
            ),
            scratch_dir: Some(root.join(&runtime.id)),
            ..Default::default()
        };
        app.preferences.config = Some(crate::config::Files {
            root: root.join("settings"),
            data: root.into(),
        });
        app
    };
    let mut a = open(&first);
    let mut b = open(&second);
    a.open_paths(vec![original.clone()]);
    let file = a.active_mut().unwrap();
    file.draft_text = Some("work".into());
    file.sync_draft();
    a.write_recovery().unwrap();
    a.publish_open_paths();
    let alias = root.join("alias.html");
    fs::hard_link(&original, &alias).unwrap();
    b.new_document();
    b.publish_open_paths();
    for path in [
        &original,
        &alias,
        a.active().unwrap().scratch_path.as_ref().unwrap(),
    ] {
        assert!(crate::advanced_search::export(&b, path, "export").is_err());
        assert!(!b.request_save_to(b.active_id.unwrap(), path.clone()));
        assert!(b.pending_save.is_none() && b.save_failure.is_some());
        b.resolve_save_failure(3);
    }
    assert_eq!(fs::read(&original).unwrap(), b"source");
    drop(a);
    drop(first);
    assert!(!b.output_in_use(&original, None));
}
