//! Shared by the small, std-only Windows launcher and the application updater.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const EXE: &str = "LiteText.exe";
pub const MARKER: &str = ".litetext-version";
pub const CURRENT: &str = "current.txt";

pub fn plain(path: &Path, directory: bool) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        } // reparse point
    }
    if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    }
}

// A pointer is a single release tag, never a relative path or command line.
pub fn tag(path: &Path) -> io::Result<String> {
    if !plain(path, false) || fs::metadata(path)?.len() > 256 {
        return Err(io::Error::other("Missing or invalid LiteText version file"));
    }
    let raw = fs::read_to_string(path)?;
    let value = raw.trim_end_matches(['\r', '\n']);
    if !value
        .strip_prefix('v')
        .unwrap_or(value)
        .starts_with(|c: char| c.is_ascii_digit())
        || value.ends_with('.')
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
    {
        return Err(io::Error::other("Invalid LiteText version tag"));
    }
    Ok(value.to_owned())
}

pub fn selected(root: &Path) -> io::Result<PathBuf> {
    let version = tag(&root.join(CURRENT))?;
    let versions = root.join("versions");
    let dir = versions.join(&version);
    let exe = dir.join(EXE);
    if !plain(&versions, true)
        || !plain(&dir, true)
        || tag(&dir.join(MARKER))? != version
        || !plain(&exe, false)
    {
        return Err(io::Error::other("Incomplete LiteText installation"));
    }
    Ok(exe)
}
