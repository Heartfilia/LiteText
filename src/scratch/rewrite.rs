//! An in-place mirror update and a session commit are two separate renames.
//! Record the exact successor before publishing it. A crash on either side of
//! the rename then leaves a verifiable version of the same leased mirror.
use super::*;
use crate::linkage::ReadStamp;
use std::fs;

pub(super) const PREFIX: &str = ".litetext-rewrite-";

#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Version {
    proof: Proof,
    encoding: recovery::Encoding,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Rewrite {
    // Keep the last session proof across several writes between snapshots.
    anchor: Proof,
    previous: Option<Version>,
    next: Version,
}

fn receipt(path: &Path) -> PathBuf {
    path.with_file_name(format!("{PREFIX}{:016x}.json", path_hash(path)))
}

fn read_receipt(path: &Path) -> io::Result<Rewrite> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > 16 * 1024 {
        return Err(io::Error::other("Unexpected mirror rewrite record"));
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

#[derive(Default)]
pub(crate) struct Pending(HashMap<PathBuf, Rewrite>);

impl Pending {
    pub(super) fn committed(&mut self, leases: &HashMap<PathBuf, fs::File>) {
        for (path, record) in self.0.drain() {
            let sidecar = receipt(&path);
            if leases.contains_key(&crate::linkage::resolved(&path))
                && read_receipt(&sidecar).is_ok_and(|current| current == record)
            {
                let _ = fs::remove_file(sidecar);
            }
        }
    }
}

impl State {
    pub(super) fn replace_mirror(
        &mut self,
        file: &LoadedFile,
        path: &Path,
        temp: tempfile::NamedTempFile,
        hash: [u8; 32],
    ) -> io::Result<ReadStamp> {
        let changed = || io::Error::other("Draft changed during backup");
        if !self.leases.contains_key(&crate::linkage::resolved(path))
            || !self.still_owned(path)
            || fs::metadata(path)?.permissions().readonly()
        {
            return Err(changed());
        }
        // Close the writer before taking the stamp (Windows write times).
        let staged = temp.into_temp_path();
        let stamp = mirror_stamp(&staged).ok_or_else(changed)?;
        if let Some(published) = self.published.get(path) {
            let older = self.rewrites.0.get(path);
            let anchor = older.map_or(published, |r| &r.anchor).clone();
            let previous = older.and_then(|r| {
                r.previous
                    .iter()
                    .chain([&r.next])
                    .find(|v| Some(&v.proof) == file.mirror_proof.as_ref())
                    .cloned()
            });
            let record = Rewrite {
                anchor,
                previous,
                next: Version {
                    proof: Proof {
                        stamp: stamp.clone(),
                        hash,
                    },
                    encoding: file.encoding,
                },
            };
            let sidecar = receipt(path);
            let bytes = serde_json::to_vec(&record)?;
            match read_receipt(&sidecar) {
                Ok(r)
                    if Some(&r) == older
                        || r.next.proof == *published
                        || r.anchor == *published =>
                {
                    recovery::atomic_write(&sidecar, &bytes)?;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => create_mirror(&sidecar, &bytes)?,
                _ => return Err(io::Error::other("Mirror rewrite record unavailable")),
            }
            self.rewrites.0.insert(path.to_owned(), record);
        }
        if !self.matches_proof(path) || mirror_stamp(&staged).as_ref() != Some(&stamp) {
            return Err(changed());
        }
        staged.persist(path).map_err(|e| e.error)?;
        mirror_stamp(path)
            .filter(|actual| actual.identity() == stamp.identity())
            .ok_or_else(changed)
    }
}

impl DraftIndex<'_> {
    /// Called under the mirror lease. Only the session supplies a path. The
    /// normal restore reader still verifies all bytes against the chosen proof.
    pub(crate) fn resume_rewrite(
        &mut self,
        path: &Path,
        proof: &mut Proof,
        encoding: &mut recovery::Encoding,
    ) {
        let Some(root) = self.root else { return };
        if path.parent() != Some(root) && !path.starts_with(root.join("edits")) {
            return;
        }
        let Ok(record) = read_receipt(&receipt(path)) else {
            return;
        };
        if record.anchor == *proof {
            let Some(stamp) = mirror_stamp(path) else {
                return;
            };
            if let Some(version) = std::iter::once(&record.next)
                .chain(&record.previous)
                .find(|version| version.proof.stamp == stamp)
            {
                *proof = version.proof.clone();
                *encoding = version.encoding;
            } else if proof.stamp != stamp {
                return;
            }
        } else {
            // The session had committed, but cleanup was interrupted. Future
            // writes must start a new chain with the committed proof.
            return;
        }
        self.rewrites.0.insert(path.to_owned(), record);
    }
}
