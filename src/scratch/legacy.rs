//! v0.5.2 recorded the mirror path and a separate draft index, but no
//! fingerprint. Keep the source separate unless a previous migration already
//! established this exact working copy and its independent backup.
use super::*;
use crate::linkage::ReadStamp;

pub(crate) enum Import {
    Working(Proof),
    Independent(String),
}

#[derive(Default)]
pub(crate) struct DraftIndex<'a> {
    pub(crate) deferred: recovery::Deferred,
    pub(crate) directory_busy: bool,
    pub(super) root: Option<&'a Path>,
    pub(super) meta: HashMap<String, DraftMeta>,
    pub(crate) origins: HashMap<u64, u64>,
    receipts: std::cell::OnceCell<migration::Receipts>,
    pub(crate) rewrites: PendingRewrites,
    pub(crate) imports: Imports,
}

impl<'a> DraftIndex<'a> {
    pub(crate) fn new(root: Option<&'a Path>) -> Self {
        Self {
            deferred: Default::default(),
            directory_busy: false,
            root,
            meta: root.map(read_draft_meta).unwrap_or_default(),
            origins: Default::default(),
            receipts: Default::default(),
            rewrites: Default::default(),
            imports: Imports::default(),
        }
    }

    pub(crate) fn scan(&self) -> Vec<Draft> {
        let mut drafts = scan_index(self.root, &self.meta);
        // A lease may have just been released. Preserve the session's identity
        // and metadata instead of opening the same mirror as an extra tab.
        drafts.retain(|d| !self.deferred.contains(&d.path));
        drafts
    }

    /// A verified session may still point at a reserved name allocated by an
    /// older build. Keep the original in place, just as for a scan-only import.
    pub(crate) fn separate_excluded(&mut self, file: &mut LoadedFile) {
        if !file.is_untitled() {
            return;
        }
        let (Some(path), Some(proof)) = (&file.scratch_path, &file.mirror_proof) else {
            return;
        };
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            return;
        };
        if draft_file_name(name) {
            return;
        }
        if path.parent() == self.root
            && self.meta.get(name).is_some_and(|entry| {
                entry.proof.as_ref() == Some(proof) && entry.excluded_original(name)
            })
        {
            self.imports.remember(file.id, path, proof.stamp.clone());
        }
        file.scratch_path = None;
        file.mirror_proof = None;
    }

    /// Called only with the session mirror's exclusive lease. This checks
    /// stability during the read; v0.5.2 cannot attest to any earlier bytes.
    pub(crate) fn import(&mut self, id: u64, title: &str, path: &Path) -> Option<Import> {
        let root = self.root?;
        let name = path.file_name()?.to_str()?;
        if path.parent()? != root || !draft_file_name(name) {
            return None;
        }
        let entry = self.meta.get(name)?;
        if entry.proof.is_some() || entry.imported || entry.name.as_deref() != Some(title) {
            return None;
        }
        let stamp = mirror_stamp(path)?;
        let text = std::fs::read_to_string(path).ok()?;
        if text.is_empty() || text.contains('\0') || mirror_stamp(path).as_ref() != Some(&stamp) {
            return None;
        }
        let proof = Proof {
            stamp,
            hash: Sha256::digest(text.as_bytes()).into(),
        };
        let receipts = self
            .receipts
            .get_or_init(|| migration::Receipts::load(root));
        if receipts.matches(name, title, &proof, &text) {
            return Some(Import::Working(proof));
        }
        self.imports.remember(id, path, proof.stamp.clone());
        self.imports.plan(id, path, entry, proof);
        Some(Import::Independent(text))
    }
}

/// Keep the source claimed until the replacement session is durable. These
/// stamps are deliberately separate from the ones that allow write/removal.
#[derive(Default)]
pub(crate) struct Imports {
    pub(super) sources: HashMap<u64, (PathBuf, ReadStamp)>,
    pub(super) backups: HashMap<PathBuf, migration::Backup>,
}

impl Imports {
    pub(super) fn remember(&mut self, id: u64, path: &Path, stamp: ReadStamp) {
        self.sources.insert(id, (path.to_path_buf(), stamp));
    }

    pub(crate) fn contains(&self, id: u64) -> bool {
        self.sources.contains_key(&id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.sources.is_empty() && self.backups.is_empty()
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &Path> {
        self.sources
            .values()
            .map(|(path, _)| path.as_path())
            .chain(self.backups.keys().map(PathBuf::as_path))
    }

    pub(super) fn mark_index(
        &self,
        root: &Path,
        meta: &mut std::collections::BTreeMap<String, DraftMeta>,
    ) {
        for (path, stamp) in self.sources.values() {
            // Planned sources must remain discoverable until the move succeeds.
            if !self.backups.contains_key(path)
                && path.parent() == Some(root)
                && let Some(name) = path.file_name().and_then(|s| s.to_str())
                && let Some(entry) = meta.get_mut(name)
                && (entry.proof.is_none()
                    || (entry.excluded_original(name)
                        && entry
                            .proof
                            .as_ref()
                            .is_some_and(|proof| proof.stamp == *stamp)))
                && mirror_stamp(path).as_ref() == Some(stamp)
            {
                entry.imported = true;
            }
        }
    }

    pub(super) fn release(&mut self, leases: &mut HashMap<PathBuf, std::fs::File>) {
        for path in self.paths() {
            leases.remove(&crate::linkage::resolved(path));
        }
        *self = Self::default();
    }
}

impl LiteTextApp {
    /// No session lineage is available here. Only an exact, unique verified
    /// replacement can stand in for a scanned legacy draft. Two numbers can
    /// represent two intentionally separate tabs containing the same text.
    pub(super) fn legacy_copy(&self, draft: &Draft) -> Option<u64> {
        let mut candidates = self.files.iter().filter(|f| {
            f.is_untitled()
                && f.scratch_path.as_deref().and_then(Path::parent) == draft.path.parent()
                && f.mirror_proof.is_some()
                && !self.scratch.imports.contains(f.id)
                && draft.matches_tab(f)
                && f.draft_text.as_deref() == Some(&draft.text)
        });
        let id = candidates.next()?.id;
        candidates.next().is_none().then_some(id)
    }
}

impl Draft {
    pub(super) fn matches_tab(&self, file: &LoadedFile) -> bool {
        file.name == self.name
            && file.pinned == self.pinned
            && file.language_override == self.language_override
            && self
                .markdown_mode
                .is_none_or(|mode| mode == file.markdown_mode)
            && file.view == ViewMode::Text
            && file.encoding == recovery::Encoding::Utf8
            && file.saved_encoding == recovery::Encoding::Utf8
    }
}
