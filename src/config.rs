//! Shared settings live exclusively in ~/.litetext. Window registration,
//! document recovery and local history use the separate data root.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(crate) const PREFERENCES: &str = "preferences.json";
pub(crate) const WINDOW: &str = "window.json";
pub(crate) const LAST_SETTINGS: &str = "last-settings.json";

/// Bound cross-process contention. Callers retain pending state on timeout.
pub(crate) fn lock_for(file: &fs::File, wait: std::time::Duration) -> io::Result<()> {
    use fs2::FileExt;
    let deadline = std::time::Instant::now() + wait;
    loop {
        match file.try_lock_exclusive() {
            Err(e) if e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "文件锁繁忙，请重试 / File lock busy; please retry",
                    ));
                }
                std::thread::sleep(left.min(std::time::Duration::from_millis(3)));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn profile_dir() -> Option<PathBuf> {
    let names = if cfg!(windows) {
        ["USERPROFILE", "HOME"]
    } else {
        ["HOME", "USERPROFILE"]
    };
    names
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .find(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().filter(|home| home.is_absolute()))
        .map(|home| home.join(".litetext"))
}

pub(crate) struct Files {
    pub(crate) root: PathBuf,
    pub(crate) data: PathBuf,
}

impl Files {
    pub(crate) fn for_user() -> Option<Self> {
        Some(Self {
            root: profile_dir()?,
            data: eframe::storage_dir("LiteText")?,
        })
    }

    pub(crate) fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        read_file(&self.root.join(name))
    }
}

// An existing but broken link must not look like an empty profile.
pub(crate) fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::other("Expected a regular settings file"));
    }
    fs::read(path)
}

pub(crate) fn publish(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| io::Error::other("Missing settings directory"))?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(dest).map_err(|err| err.error)?;
    Ok(())
}
