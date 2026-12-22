//! Windows installation transactions. Tests exercise these on all hosts.
use super::{Plan, Result, install_log, version};
use crate::updater::layout::{self, CURRENT, EXE, MARKER, plain, tag};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug)]
pub(super) enum Installation {
    Portable,
    Managed { root: PathBuf, old: String },
}

impl Installation {
    pub(super) fn detect(target: &Path) -> Result<Self> {
        let Some(dir) = target.parent() else {
            return Err("Missing install directory".into());
        };
        let Some(versions) = dir.parent() else {
            return Ok(Self::Portable);
        };
        let Some(root) = versions.parent() else {
            return Ok(Self::Portable);
        };
        if versions.file_name().is_none_or(|s| s != "versions")
            || (!dir.join(MARKER).exists() && !root.join(CURRENT).exists())
        {
            return Ok(Self::Portable);
        }
        let old = tag(&root.join(CURRENT))?;
        version(&old)?;
        if !plain(&root.join(EXE), false) || layout::selected(root)? != target {
            return Err("请通过开始菜单重新启动 LiteText / Not the active installation; relaunch from Start".into());
        }
        Ok(Self::Managed {
            root: root.into(),
            old,
        })
    }

    pub(super) fn preflight(&self, plan: &Plan) -> Result<()> {
        if plan.managed != matches!(self, Self::Managed { .. }) {
            return Err("Installation layout changed; please restart".into());
        }
        let probe = |dir: &Path| -> Result<()> {
            tempfile::NamedTempFile::new_in(dir)?.close()?;
            Ok(())
        };
        match self {
            Self::Portable => {
                if fs::metadata(&plan.target)?.permissions().readonly() {
                    return Err("程序为只读 / Read-only application".into());
                }
                probe(plan.target.parent().ok_or("Missing application folder")?)
            }
            Self::Managed { root, old } => {
                if version(&plan.version)? <= version(old)? || plan.version.len() > 240 {
                    return Err("Invalid update version".into());
                }
                if fs::metadata(root.join(CURRENT))?.permissions().readonly() {
                    return Err("版本指针为只读 / Read-only version file".into());
                }
                probe(root)?;
                probe(&root.join("versions"))
            }
        }
    }

    // Copy beside the destination before publishing. In particular a desktop
    // on another volume must never lose its original EXE during a failed copy.
    pub(super) fn stage(&self, plan: &Plan) -> Result<PathBuf> {
        self.preflight(plan)?;
        match self {
            Self::Portable => {
                install_log(plan, "backup portable executable");
                fs::copy(&plan.target, &plan.backup)?;
                install_log(plan, "replace portable executable");
                replace(&plan.staged, &plan.target)?;
                Ok(plan.target.clone())
            }
            Self::Managed { root, .. } => {
                install_log(plan, "stage side-by-side version");
                let versions = root.join("versions");
                let dir = versions.join(&plan.version);
                if dir.try_exists()? {
                    // Retry after an interrupted install. Never overwrite an
                    // unrelated directory, even if its name looks like a tag.
                    if !plain(&dir, true)
                        || tag(&dir.join(MARKER))? != plan.version
                        || !plain(&dir.join(EXE), false)
                    {
                        return Err("Version directory already in use".into());
                    }
                    replace(&plan.staged, &dir.join(EXE))?;
                } else {
                    let tmp = tempfile::tempdir_in(&versions)?;
                    fs::write(tmp.path().join(MARKER), &plan.version)?;
                    fs::copy(&plan.staged, tmp.path().join(EXE))?;
                    retry(|| fs::rename(tmp.path(), &dir))?;
                    let _ = tmp.keep();
                }
                Ok(dir.join(EXE))
            }
        }
    }

    pub(super) fn confirm(&self, plan: &Plan) -> Result<()> {
        if let Self::Managed { root, .. } = self {
            install_log(plan, "commit version pointer");
            if layout::selected(root)? != plan.target {
                return Err("Installation changed during update".into());
            }
            let mut file = tempfile::NamedTempFile::new_in(root)?;
            file.write_all(plan.version.as_bytes())?;
            file.as_file().sync_all()?;
            publish(file, &root.join(CURRENT))?;
            prune_previous(root, &plan.version);
        }
        Ok(())
    }

    pub(super) fn rollback(&self, plan: &Plan) -> Result<()> {
        match self {
            Self::Portable => replace(&plan.backup, &plan.target)?,
            Self::Managed { root, .. } => {
                // The default pointer still selects the previous version.
                if layout::selected(root)? != plan.target {
                    return Err("Installation changed; rollback cancelled".into());
                }
                remove_owned(&root.join("versions").join(&plan.version), &plan.version);
            }
        }
        Ok(())
    }
}

// Also called by the new editor after an older helper has switched current.txt.
// Only remove marked, older editors from this installation. A busy file or an
// unexpected layout must not turn a successful update into a rollback.
pub(super) fn prune_previous(root: &Path, current: &str) {
    let versions = root.join("versions");
    let Ok(active) = version(current) else { return };
    if !plain(root, true)
        || !plain(&root.join(EXE), false)
        || layout::selected(root).ok().as_ref() != Some(&versions.join(current).join(EXE))
    {
        return;
    }
    let Ok(entries) = fs::read_dir(&versions) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if version(&name).is_ok_and(|v| v < active)
            && tag(&root.join(CURRENT)).is_ok_and(|tag| tag == current)
        {
            remove_owned(&entry.path(), &name);
        }
    }
}

fn remove_owned(dir: &Path, expected: &str) {
    if plain(dir, true)
        && tag(&dir.join(MARKER)).is_ok_and(|name| name == expected)
        && plain(&dir.join(EXE), false)
        && fs::remove_file(dir.join(EXE)).is_ok()
    {
        let _ = fs::remove_file(dir.join(MARKER));
        let _ = fs::remove_dir(dir);
    }
}

fn replace(source: &Path, target: &Path) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(
        target
            .parent()
            .ok_or_else(|| io::Error::other("Missing folder"))?,
    )?;
    io::copy(&mut fs::File::open(source)?, &mut tmp)?;
    tmp.as_file().sync_all()?;
    publish(tmp, target)
}

fn publish(file: tempfile::NamedTempFile, target: &Path) -> io::Result<()> {
    let mut pending = Some(file.into_temp_path());
    retry(|| {
        pending.take().unwrap().persist(target).map_err(|err| {
            pending = Some(err.path);
            err.error
        })
    })
}

fn retry(mut action: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..30 {
        match action() {
            Err(err) if matches!(err.raw_os_error(), Some(5 | 32 | 33)) => {
                std::thread::sleep(Duration::from_millis(200))
            }
            result => return result,
        }
    }
    action()
}
