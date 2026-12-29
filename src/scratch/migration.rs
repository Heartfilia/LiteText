//! v0.5.2 rewrites the index without `proof` or `imported` and scans numbered
//! files even without an index entry. Keep migration backups outside that scan.
use super::*;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
};

#[cfg(test)]
mod tests;

pub(super) const BACKUPS: &str = "LiteText Draft Backups";
const MANIFEST: &str = ".litetext-migration.json";

// v0.5.2 also rewrites an unchanged mirror on exit. Keep the working name
// alongside its independent backup, out of reach of the old index writer.
#[derive(Serialize, Deserialize)]
struct Receipt {
    title: String,
    working: String,
    archived: String,
    proof: Proof,
}

fn plain_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

#[derive(Default)]
pub(super) struct Receipts(HashMap<String, Vec<(PathBuf, Receipt)>>);

impl Receipts {
    pub(super) fn load(root: &Path) -> Self {
        let mut result = Self::default();
        let parent = root.join(BACKUPS);
        if !plain_directory(&parent) {
            return result;
        }
        let Ok(batches) = fs::read_dir(parent) else {
            return result;
        };
        for batch in batches.flatten() {
            if !batch
                .file_name()
                .to_string_lossy()
                .starts_with("migration-")
                || !plain_directory(&batch.path())
            {
                continue;
            }
            let manifest = batch.path().join(MANIFEST);
            if !fs::symlink_metadata(&manifest)
                .is_ok_and(|m| m.is_file() && m.len() <= 8 * 1024 * 1024)
            {
                continue;
            }
            let Some(receipts) = fs::read(manifest)
                .ok()
                .and_then(|b| serde_json::from_slice::<Vec<Receipt>>(&b).ok())
            else {
                continue;
            };
            for receipt in receipts {
                if draft_file_name(&receipt.archived) && draft_file_name(&receipt.working) {
                    result
                        .0
                        .entry(receipt.working.clone())
                        .or_default()
                        .push((batch.path().join(&receipt.archived), receipt));
                }
            }
        }
        result
    }

    pub(super) fn matches(&self, name: &str, title: &str, proof: &Proof, text: &str) -> bool {
        self.0
            .get(name)
            .into_iter()
            .flatten()
            .any(|(backup, receipt)| {
                receipt.title == title
                    && receipt.proof.hash == proof.hash
                    && backup.parent().is_some_and(plain_directory)
                    && mirror_stamp(backup).as_ref() == Some(&receipt.proof.stamp)
                    && receipt.proof.stamp.identity() != proof.stamp.identity()
                    && crate::linkage::matches_bytes(backup, text.as_bytes()).unwrap_or(false)
                    && mirror_stamp(backup).as_ref() == Some(&receipt.proof.stamp)
            })
    }
}

pub(super) struct Backup {
    owner: u64,
    entry: DraftMeta,
    proof: Proof,
}

impl Imports {
    pub(super) fn plan(&mut self, owner: u64, path: &Path, entry: &DraftMeta, proof: Proof) {
        self.backups.insert(
            path.to_owned(),
            Backup {
                owner,
                entry: entry.clone(),
                proof,
            },
        );
    }
}

impl DraftMeta {
    fn matches_tab(&self, file: &LoadedFile) -> bool {
        self.name.as_deref() == Some(file.name.as_str())
            && self.pinned == file.pinned
            && self.language == file.language_override
            && self
                .markdown_mode
                .is_none_or(|mode| mode == file.markdown_mode)
    }
}

// Recognize the exact names produced by allocate(), including the original
// unsuffixed filename. Never strip a number from the tab's display title.
fn collision_name(file: &LoadedFile, path: &Path) -> bool {
    let base = mirror_file_name(&file.name, wants_markdown(file));
    allocated_name(Path::new(&base), path)
}

pub(super) fn allocated_name(base: &Path, path: &Path) -> bool {
    if path.file_name() == base.file_name() {
        return true;
    }
    let Some(stem) = base.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    path.extension() == base.extension()
        && path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix(stem))
            .and_then(|s| s.strip_prefix(" ("))
            .and_then(|s| s.strip_suffix(')'))
            .is_some_and(|n| {
                !n.starts_with(['0', '+'])
                    && n.parse::<u32>().is_ok_and(|v| (2..10_000).contains(&v))
            })
}

// v0.5.2 resolved a title collision by assigning a new untitled number, but
// left the old mirror filename unchanged. Only an already-imported index
// entry can link that filename to a verified tab with the new title.
fn renumbered_original(file: &LoadedFile, path: &Path) -> bool {
    fn numbered(title: &str) -> bool {
        untitled_number(title).is_some_and(|n| {
            [crate::Lang::ZhCn, crate::Lang::En]
                .into_iter()
                .any(|lang| title == format!("{} {n}", tr(lang).untitled))
        })
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let original = stem.split_once(" (").map_or(stem, |(name, _)| name);
    numbered(&file.name)
        && numbered(original)
        && allocated_name(
            Path::new(&mirror_file_name(original, wants_markdown(file))),
            path,
        )
}

fn same_draft(a: &LoadedFile, b: &LoadedFile) -> bool {
    a.name == b.name
        && a.pinned == b.pinned
        && a.language_override == b.language_override
        && a.markdown_mode == b.markdown_mode
        && a.view == b.view
        && a.encoding == b.encoding
        && a.saved_encoding == b.saved_encoding
        && a.line_ending == b.line_ending
        && a.draft_text == b.draft_text
}

impl DraftIndex<'_> {
    /// A proofless file is eligible only when we have just imported that
    /// exact session record under lease. A modern one needs both proofs.
    fn candidate(&self, file: &LoadedFile) -> Option<(PathBuf, DraftMeta, Proof)> {
        if !file.is_untitled()
            || file.is_binary
            || file.disk.unverified
            || file.draft_text.as_deref().is_none_or(str::is_empty)
        {
            return None;
        }
        let (path, proof) = if let Some((path, _)) = self.imports.sources.get(&file.id) {
            (path, &self.imports.backups.get(path)?.proof)
        } else {
            (file.scratch_path.as_ref()?, file.mirror_proof.as_ref()?)
        };
        let entry = self.meta.get(path.file_name()?.to_str()?)?;
        (path.parent() == self.root
            && entry.matches_tab(file)
            && !entry.imported
            && entry.proof == file.mirror_proof
            && collision_name(file, path))
        .then(|| (path.clone(), entry.clone(), proof.clone()))
    }

    /// Run on the restore worker, while the session's mirror locks are held.
    /// The active copy wins; all other documents retain their order and ids.
    pub(crate) fn reconcile(
        &mut self,
        files: &mut Vec<LoadedFile>,
        active: Option<u64>,
        leases: &mut HashMap<PathBuf, fs::File>,
        drafts: &mut Vec<Draft>,
        complete: bool,
    ) {
        let Some(root) = self.root else { return };
        let mut ids = HashSet::new();
        // Even if retaining an unresolved snapshot failed, leave all of its
        // original paths available. Ambiguous ids cannot establish ownership.
        if !complete || !files.iter().all(|f| ids.insert(f.id)) {
            self.imports.backups.clear();
            return;
        }
        let mut candidates = Vec::new();
        for (i, file) in files.iter().enumerate() {
            // Renaming a tab may leave its original numbered mirror in place.
            // Keep any other ambiguous source at its original path. Never use
            // an old display title alone to relocate an arbitrary file.
            if let Some((path, _)) = self.imports.sources.get(&file.id)
                && let Some(item) = self.imports.backups.get(path)
                && (!item.entry.matches_tab(file)
                    || (!collision_name(file, path)
                        && path
                            .file_name()
                            .and_then(|n| untitled_number(n.to_str()?))
                            .is_none()))
            {
                self.imports.backups.remove(path);
            }
            if let Some((path, entry, proof)) = self.candidate(file)
                && leases.contains_key(&crate::linkage::resolved(&path))
            {
                candidates.push((i, path, entry, proof));
            }
        }
        if candidates.is_empty() {
            return;
        }
        candidates.sort_by_key(|(i, ..)| Some(files[*i].id) != active);
        let mut migration = HashSet::new();
        // Earlier builds left imported originals beside their replacements.
        // Only an exact, stable byte match with a verified session copy is evidence.
        for (name, entry) in &self.meta {
            if !entry.imported || entry.proof.is_some() || !draft_file_name(name) {
                continue;
            }
            let path = root.join(name);
            let Some(stamp) = mirror_stamp(&path) else {
                continue;
            };
            let key = crate::linkage::resolved(&path);
            if leases.contains_key(&key) {
                continue;
            }
            let Ok(lease) = claim(&path) else { continue };
            if let Some((i, _, _, proof)) = candidates.iter().find(|(i, _, meta, _)| {
                let file = &files[*i];
                meta.proof.is_some()
                    && entry.matches_tab(file)
                    && (collision_name(file, &path) || renumbered_original(file, &path))
                    && crate::linkage::matches_bytes(
                        &path,
                        file.draft_text.as_deref().unwrap().as_bytes(),
                    )
                    .unwrap_or(false)
            }) && mirror_stamp(&path).as_ref() == Some(&stamp)
            {
                leases.insert(key, lease);
                let file = &files[*i];
                self.imports.plan(
                    file.id,
                    &path,
                    entry,
                    Proof {
                        stamp,
                        hash: proof.hash,
                    },
                );
                // A renumbered original is evidence for archiving this one
                // file only. Never use it to collapse other session tabs.
                if collision_name(file, &path) {
                    migration.insert(*i);
                }
            }
        }
        // If a previous run stopped between committing the session and moving
        // the files, some copies are now present only in the directory index.
        // Retain the lease until the retried commit, just as for session tabs.
        drafts.retain(|draft| {
            let Some(name) = draft.path.file_name().and_then(|s| s.to_str()) else {
                return true;
            };
            let Some(entry) = self.meta.get(name) else {
                return true;
            };
            let Some((i, _, _, proof)) = candidates.iter().find(|(i, _, meta, proof)| {
                let file = &files[*i];
                entry.matches_tab(file)
                    && collision_name(file, &draft.path)
                    && file.draft_text.as_ref() == Some(&draft.text)
                    && ((draft.legacy_stamp.is_some() && draft.matches_tab(file))
                        || (meta.proof.is_some()
                            && migration.contains(i)
                            && draft.proof.as_ref().is_some_and(|p| p.hash == proof.hash)))
            }) else {
                return true;
            };
            let Some(stamp) = draft
                .legacy_stamp
                .clone()
                .or_else(|| draft.proof.as_ref().map(|p| p.stamp.clone()))
            else {
                return true;
            };
            if mirror_stamp(&draft.path).as_ref() != Some(&stamp) {
                return true;
            }
            let Ok(lease) = draft.lease.try_clone() else {
                return true;
            };
            leases.insert(crate::linkage::resolved(&draft.path), lease);
            self.imports.plan(
                files[*i].id,
                &draft.path,
                entry,
                Proof {
                    stamp,
                    hash: proof.hash,
                },
            );
            false
        });
        let mut keep: Vec<(usize, [u8; 32])> = Vec::new();
        let mut duplicates = HashMap::new();
        // Separate windows can independently choose the same title and body.
        // The shared snapshot and the last window's private snapshot have
        // already been reconciled by mirror path, before this migration.
        let same_origin = |a: &LoadedFile, b: &LoadedFile| {
            self.origins.get(&a.id) == self.origins.get(&b.id) && same_draft(a, b)
        };
        for (i, path, entry, proof) in candidates {
            let file = &files[i];
            if entry.proof.is_some() && !migration.iter().any(|&j| same_origin(&files[j], file)) {
                continue;
            }
            if let Some(&(first, _)) = keep
                .iter()
                .find(|&&(j, hash)| hash == proof.hash && same_origin(&files[j], file))
            {
                self.imports.plan(files[first].id, &path, &entry, proof);
                // The backup still holds the lease. A later New Tab may
                // reuse the discarded id and must not inherit its migration.
                self.imports.sources.remove(&file.id);
                duplicates.insert(file.id, files[first].id);
            } else {
                keep.push((i, proof.hash));
            }
        }
        for plan in self.imports.backups.values_mut() {
            if let Some(&keeper) = duplicates.get(&plan.owner) {
                plan.owner = keeper;
            }
        }
        files.retain(|file| !duplicates.contains_key(&file.id));
    }
}

impl LiteTextApp {
    /// The new session and draft index are durable. Move only the exact files
    /// observed during restore; an existing backup is never a rename target.
    pub(super) fn archive_imports(
        &self,
        root: &Path,
        meta: &mut BTreeMap<String, DraftMeta>,
        protected: &HashSet<PathBuf>,
    ) -> io::Result<()> {
        if !plain_directory(root) {
            return Err(io::Error::other("Draft directory changed during migration"));
        }
        let mut batch: Option<PathBuf> = None;
        let mut receipts = Vec::new();
        // Keep the older imported entries as migration evidence until all
        // redundant verified mirrors have been moved, including after a crash.
        let mut plans: Vec<_> = self.scratch.imports.backups.iter().collect();
        plans.sort_by_key(|(_, item)| item.entry.imported);
        for (path, item) in plans {
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let owner = self.files.iter().find(|file| file.id == item.owner);
            let key = crate::linkage::resolved(path);
            if path.parent() != Some(root)
                || !draft_file_name(name)
                || meta.get(name) != Some(&item.entry)
                || mirror_stamp(path).as_ref() != Some(&item.proof.stamp)
                || !self.scratch.leases.contains_key(&key)
                || protected.contains(&key)
                || self.mirror_path_in_use(path)
                || owner.is_some_and(|f| {
                    f.is_untitled()
                        && f.scratch_path
                            .as_ref()
                            .is_none_or(|p| !self.scratch.still_owned(p))
                })
            {
                continue;
            }
            let mut hash = Sha256::new();
            io::copy(&mut fs::File::open(path)?, &mut hash)?;
            if hash.finalize().as_slice() != item.proof.hash
                || mirror_stamp(path).as_ref() != Some(&item.proof.stamp)
            {
                continue;
            }
            if batch.is_none() {
                let parent = root.join(BACKUPS);
                if let Err(error) = fs::create_dir(&parent)
                    && (error.kind() != io::ErrorKind::AlreadyExists || !plain_directory(&parent))
                {
                    return Err(error);
                }
                batch = Some(
                    tempfile::Builder::new()
                        .prefix("migration-")
                        .tempdir_in(parent)?
                        .keep(),
                );
            }
            let dest = batch.as_ref().unwrap().join(name);
            if !matches!(fs::symlink_metadata(&dest), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                return Err(io::Error::other("Draft backup already exists"));
            }
            fs::rename(path, &dest)?;
            meta.remove(name);
            if let Some(file) = owner.filter(|file| file.is_untitled())
                && let Some(working) = file
                    .scratch_path
                    .as_ref()
                    .and_then(|p| p.file_name()?.to_str())
                && file
                    .mirror_proof
                    .as_ref()
                    .is_some_and(|proof| proof.hash == item.proof.hash)
            {
                receipts.push(Receipt {
                    title: file.name.clone(),
                    working: working.to_owned(),
                    archived: name.to_owned(),
                    proof: item.proof.clone(),
                });
            }
        }
        if let Some(batch) = batch {
            create_mirror(&batch.join(MANIFEST), &serde_json::to_vec(&receipts)?)?;
            recovery::atomic_write(&root.join(DRAFT_META_FILE), &serde_json::to_vec(meta)?)?;
        }
        Ok(())
    }

    pub(super) fn mirror_path_in_use(&self, path: &Path) -> bool {
        let matches = |p: &Path| {
            !p.as_os_str().is_empty()
                && (p == path || same_file::is_same_file(p, path).unwrap_or(false))
        };
        self.files.iter().any(|file| {
            matches(&file.path)
                || file.source_path.as_deref().is_some_and(matches)
                || file.scratch_path.as_deref().is_some_and(matches)
        }) || self.pending_open_paths().any(matches)
            || self
                .large_save
                .as_ref()
                .is_some_and(|task| matches(&task.target))
    }
}
