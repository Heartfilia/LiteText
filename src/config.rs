//! Shared settings live in the user's profile. Only these three files are copied:
//! window registration, document recovery and local history use the data root.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(crate) const PREFERENCES: &str = "preferences.json";
pub(crate) const WINDOW: &str = "window.json";
pub(crate) const LAST_SETTINGS: &str = "last-settings.json";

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
        let data = eframe::storage_dir("LiteText")?;
        let root = profile_dir().unwrap_or_else(|| data.clone());
        Some(Self { root, data })
    }

    // A populated update directory does not imply any settings were migrated.
    // Check each file independently, including when another window is starting.
    pub(crate) fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let dest = self.root.join(name);
        match read_file(&dest) {
            Err(err) if err.kind() == io::ErrorKind::NotFound && self.root != self.data => {}
            result => return result,
        }
        let bytes = read_file(&self.data.join(name))?;
        if let Err(err) = publish(&dest, &bytes) {
            // Another process may have published a newer value. If the
            // profile is read-only, use the original and retry next launch.
            match read_file(&dest) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    log::warn!("Unable to migrate {name}: {err}");
                }
                current => return current,
            }
        }
        Ok(bytes)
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
