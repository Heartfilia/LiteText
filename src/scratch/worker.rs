//! Serialize periodic mirror writes, leaving final publication to the window.
use super::*;
use std::sync::mpsc;

struct Prepared {
    temp: tempfile::NamedTempFile,
    hash: [u8; 32],
    baseline: Option<[u8; 32]>,
}

pub(super) struct Job {
    id: u64,
    revision: (u64, u64, u64),
    name: String,
    source: PathBuf,
    root: PathBuf,
    previous: Option<PathBuf>,
    target: PathBuf,
    markdown: bool,
    receiver: mpsc::Receiver<io::Result<Prepared>>,
}

fn version(file: &LoadedFile) -> (u64, u64, u64) {
    (
        file.content_revision,
        file.editor_state.large.revision,
        file.saved_generation,
    )
}

impl Job {
    pub(super) fn start(
        ctx: &egui::Context,
        file: &LoadedFile,
        root: PathBuf,
        target: PathBuf,
        text: String,
    ) -> io::Result<Self> {
        let (tx, receiver) = mpsc::channel();
        let destination = target.clone();
        let untitled = file.is_untitled();
        let encoding = file.encoding;
        let saved = (!untitled && !file.disk.unverified && file.disk.baseline_hash.get().is_none())
            .then(|| file.saved_bytes.clone());
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("draft-backup".into())
            .spawn(move || {
                let result = (|| {
                    let bytes = if untitled || encoding == recovery::Encoding::Utf8 {
                        text.into_bytes()
                    } else {
                        encoding.encode(&text)?
                    };
                    if !untitled && bytes.len() > MAX_EDIT_MIRROR_BYTES {
                        return Err(io::Error::other("Edit mirror exceeds size limit"));
                    }
                    let hash = Sha256::digest(&bytes).into();
                    let baseline = saved.map(|bytes| Sha256::digest(bytes).into());
                    let temp = recovery::stage_output(&destination, |w| w.write_all(&bytes))?;
                    Ok(Prepared {
                        temp,
                        hash,
                        baseline,
                    })
                })();
                let _ = tx.send(result);
                wake.request_repaint();
            })?;
        Ok(Self {
            id: file.id,
            revision: version(file),
            name: file.name.clone(),
            source: file.path.clone(),
            root,
            previous: file.scratch_path.clone(),
            target,
            markdown: wants_markdown(file),
            receiver,
        })
    }

    fn publish(&self, state: &mut State, file: &mut LoadedFile, data: Prepared) -> io::Result<()> {
        let _lock = root_lock(&self.root)?;
        let dest = &self.target;
        let key = crate::linkage::resolved(dest);
        let replace = self.previous.as_ref() == Some(dest);
        let mut lease = None;
        let stamp = if replace {
            state.replace_mirror(file, dest, data.temp, data.hash)?
        } else {
            lease = Some(claim(dest)?);
            let handle = data.temp.persist_noclobber(dest).map_err(|e| e.error)?;
            let identity = crate::linkage::ReadStamp::file(&handle)?.identity();
            drop(handle); // Windows finalizes write time when the last writer closes.
            mirror_stamp(dest)
                .filter(|s| s.identity() == identity)
                .ok_or_else(|| io::Error::other("Draft replaced during backup"))?
        };
        if let Some(lease) = lease {
            state.leases.insert(key, lease);
        }
        if let Some(hash) = data.baseline {
            let _ = file.disk.baseline_hash.set(hash);
        }
        if !replace
            && file.is_untitled()
            && !state.imports.contains(file.id)
            && untitled_number(&file.name).is_some()
            && let Some(name) = dest.file_name().and_then(|n| n.to_str())
        {
            file.name = draft_stem(name).to_owned();
        }
        if !replace && let Some(path) = file.scratch_path.take() {
            state.pending_retire.push(path);
        }
        file.scratch_path = Some(dest.clone());
        state.indexed.remove(dest);
        let proof = Proof {
            stamp,
            hash: data.hash,
        };
        file.mirror_proof = Some(proof.clone());
        state.owned.insert(dest.clone(), proof);
        state
            .written
            .insert(file.id, (self.revision.0, self.revision.1));
        Ok(())
    }
}

#[test]
fn staged_rewrite_rechecks_current_mirror_bytes_before_publication() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = LiteTextApp {
        scratch_dir: Some(dir.path().join("drafts")),
        recovery_path_override: Some(dir.path().join("session.json")),
        ..Default::default()
    };
    app.new_document();
    let file = app.active_mut().unwrap();
    file.draft_text = Some("aaa".into());
    file.sync_draft();
    app.write_recovery().unwrap();
    let file = app.active_mut().unwrap();
    let path = file.scratch_path.clone().unwrap();
    file.draft_text = Some("ccc".into());
    file.sync_draft();
    let ctx = egui::Context::default();
    app.scratch.last_flush = None;
    app.scratch_flush(Some(&ctx), false);
    let job = app.scratch.pending.take().unwrap();
    let prepared = job
        .receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    let t = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, "bbb").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(t)
        .unwrap();
    assert!(
        job.publish(&mut app.scratch, &mut app.files[0], prepared)
            .is_err()
    );
    app.write_recovery().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"bbb");
    let session = recovery::load(&app.recovery_path().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(session.restore()[0].draft_text.as_deref(), Some("ccc"));
}

#[test]
fn only_current_mirror_jobs_can_publish_and_exit_supersedes_a_worker() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = LiteTextApp {
        scratch_dir: Some(dir.path().join("drafts")),
        recovery_path_override: Some(dir.path().join("session.json")),
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let edit = |app: &mut LiteTextApp, text: &str| {
        let f = app.active_mut().unwrap();
        f.draft_text = Some(text.into());
        f.sync_draft();
    };
    let drain = |app: &mut LiteTextApp| {
        let until = Instant::now() + Duration::from_secs(10);
        while app.poll_mirror(Some(&ctx)) {
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
    };
    app.new_document();
    edit(&mut app, "draft");
    app.scratch_flush(Some(&ctx), false);
    assert!(app.scratch.pending.is_some());
    drain(&mut app);
    let path = app.active().unwrap().scratch_path.clone().unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"draft");
    edit(&mut app, "obsolete");
    app.scratch_flush(Some(&ctx), false);
    edit(&mut app, "current");
    drain(&mut app);
    assert_eq!(std::fs::read(&path).unwrap(), b"draft");
    app.scratch.last_flush = None;
    app.scratch_flush(Some(&ctx), false);
    assert!(app.scratch.pending.is_some());
    edit(&mut app, "exit");
    app.write_recovery().unwrap();
    assert!(app.scratch.pending.is_none());
    assert_eq!(std::fs::read(&path).unwrap(), b"exit");
}

impl LiteTextApp {
    pub(super) fn poll_mirror(&mut self, ctx: Option<&egui::Context>) -> bool {
        let Some(job) = self.scratch.pending.take() else {
            return false;
        };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                self.scratch.pending = Some(job);
                if let Some(ctx) = ctx {
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                return true;
            }
            Err(_) => Err(io::Error::other("Draft worker stopped")),
        };
        if self.scratch_root().as_ref() != Some(&job.root)
            || (job.previous.as_ref() != Some(&job.target)
                && self.reserved_document_path(&job.target))
        {
            return false;
        }
        let Some(file) = self.files.iter_mut().find(|f| f.id == job.id) else {
            return false;
        };
        if version(file) != job.revision
            || file.path != job.source
            || file.name != job.name
            || wants_markdown(file) != job.markdown
            || file.scratch_path != job.previous
            || (!self.restore_session_on_startup
                && (!file.is_untitled() || self.scratch.published.contains_key(&job.target)))
        {
            return false;
        }
        match result.and_then(|data| job.publish(&mut self.scratch, file, data)) {
            Ok(()) => {
                self.scratch.last_error = None;
                self.scratch.last_flush = None;
            }
            Err(err) => {
                if let Some(path) = file.scratch_path.take() {
                    self.scratch.defer(file.id, path);
                }
                file.mirror_proof = None;
                self.recovery_versions.remove(&file.id);
                self.recovery_key = None;
                self.last_recovery = None;
                self.report_scratch_error(&err);
            }
        }
        false
    }
}
