//! Discard installer-owned files only after the transaction has committed.
//! Never recursively delete a directory named by a plan or by a prefix match.
use super::{Plan, VERSION, asset_names, install_log, update_work_root, version};
use fs2::FileExt;
use std::{fs, io, path::Path};

pub(super) const LOCK: &str = ".litetext-update.lock";
pub(super) const STAGE: &str = ".litetext-stage-";
pub(super) const HELPER: &str = "litetext-update-";

fn plain(path: &Path, directory: bool) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        } // junction/reparse point
    }
    if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    }
}

fn generated_name(dir: &Path, root: &Path, prefix: &str) -> bool {
    dir.parent() == Some(root)
        && dir
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix(prefix))
            .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn remove_file(path: &Path) -> io::Result<()> {
    if !path.try_exists()? {
        return Ok(());
    }
    if !plain(path, false) {
        return Err(io::Error::other("unexpected installer file"));
    }
    fs::remove_file(path)
}

// Old macOS helpers left just `previous/Contents` without an ownership marker.
// Match the shipped bundle layout, identifier and executable before touching it.
#[cfg(any(target_os = "macos", test))]
fn remove_bundle(stage: &Path, installed: &semver::Version, current: bool) -> io::Result<()> {
    if !plain(stage, true) {
        return Ok(());
    }
    const DIRS: &[&str] = &[
        "previous",
        "previous/Contents",
        "previous/Contents/MacOS",
        "previous/Contents/Resources",
        "previous/Contents/_CodeSignature",
    ];
    const FILES: &[&str] = &[
        "previous/Contents/Info.plist",
        "previous/Contents/MacOS/litetext",
        "previous/Contents/Resources/app-icon.icns",
        "previous/Contents/_CodeSignature/CodeResources",
    ];
    for dir in DIRS {
        if !plain(&stage.join(dir), true) {
            return Ok(());
        }
    }
    for file in FILES {
        if !plain(&stage.join(file), false) {
            return Ok(());
        }
    }
    for dir in std::iter::once("").chain(DIRS.iter().copied()) {
        for entry in fs::read_dir(stage.join(dir))? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_name() == ".DS_Store" && plain(&path, false) {
                continue;
            }
            if !DIRS
                .iter()
                .chain(FILES)
                .any(|name| stage.join(name) == path)
            {
                return Ok(());
            }
        }
    }
    let plist = stage.join(FILES[0]);
    if fs::metadata(&plist)?.len() > 128 * 1024 {
        return Ok(());
    }
    let xml = fs::read_to_string(plist)?;
    let value = |field: &str| {
        xml.split_once(&format!("<key>{field}</key>"))?
            .1
            .trim_start()
            .strip_prefix("<string>")?
            .split_once("</string>")
            .map(|p| p.0)
    };
    let Some(old) = value("CFBundleShortVersionString").and_then(|v| version(v).ok()) else {
        return Ok(());
    };
    if value("CFBundleIdentifier") != Some("com.heartfilia.litetext")
        || value("CFBundleExecutable") != Some("litetext")
        || value("CFBundlePackageType") != Some("APPL")
        // macOS bundle versions omit pre-release suffixes. Equal core
        // versions are safe only for the acknowledged transaction itself.
        || (old.major, old.minor, old.patch) > (installed.major, installed.minor, installed.patch)
        || (!current && old >= *installed)
    {
        return Ok(());
    }
    // The release pipeline ships thin, 64-bit Mach-O executables. Don't
    // treat an unrelated file at the same location as an old installation.
    let mut magic = [0; 4];
    std::io::Read::read_exact(&mut fs::File::open(stage.join(FILES[1]))?, &mut magic)?;
    if magic != [0xcf, 0xfa, 0xed, 0xfe] {
        return Ok(());
    }
    for name in FILES.iter().rev() {
        remove_file(&stage.join(name))?;
    }
    for name in DIRS.iter().rev() {
        let dir = stage.join(name);
        remove_file(&dir.join(".DS_Store"))?;
        fs::remove_dir(dir)?;
    }
    remove_file(&stage.join(".DS_Store"))?;
    fs::remove_dir(stage)
}

fn stage_for<'a>(work: &Path, plan: &'a Plan) -> Option<&'a Path> {
    let dir = plan.staged.parent()?;
    (work.is_absolute()
        && plain(work, true)
        && plan.lock == work.join(LOCK)
        && plain(&plan.lock, false)
        && generated_name(dir, work, STAGE)
        && plan.backup == dir.join("previous")
        && !plan.target.starts_with(dir)
        && matches!(
            plan.staged.file_name()?.to_str()?,
            "LiteText.app" | "litetext.exe" | "litetext"
        ))
    .then_some(dir)
}

fn clean_stage(work: &Path, plan: &Plan) -> io::Result<()> {
    let Some(dir) = stage_for(work, plan) else {
        return Ok(());
    };
    if !plain(dir, true) {
        return Ok(());
    }
    #[cfg(any(target_os = "macos", test))]
    if plan.staged == dir.join("LiteText.app") {
        if let Ok(installed) = version(&plan.version) {
            remove_bundle(dir, &installed, true)?;
        }
        return Ok(());
    }
    // Windows copies the candidate; Unix normally moves it. Delete only the
    // specific files from this acknowledged transaction, never arbitrary EXEs.
    for entry in fs::read_dir(dir)? {
        let file = entry?.path();
        if (file != plan.backup && file != plan.staged) || !plain(&file, false) {
            return Ok(());
        }
    }
    remove_file(&plan.backup)?;
    remove_file(&plan.staged)?;
    fs::remove_dir(dir)
}

pub(super) fn committed(plan: &Plan) {
    #[cfg(not(test))]
    let Ok(work) = update_work_root() else { return };
    #[cfg(test)]
    let Some(work) = plan.lock.parent().map(Path::to_owned) else {
        return;
    };
    if let Err(err) = clean_stage(&work, plan) {
        install_log(plan, &format!("stage cleanup skipped: {}", err.kind()));
    }
}

// The helper is a copy of the OLD editor. The first upgrade from a version
// without cleanup support must also work, and Windows cannot unlink a running
// helper. Run from the acknowledged client after receiving the success result.
pub(super) fn after_success() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != "--litetext-update-ack") {
        return;
    }
    let Some(ack) = args.next().map(std::path::PathBuf::from) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("update-cleanup".into())
        .spawn(move || {
            if let Ok(work) = update_work_root()
                && let Ok(exe) = std::env::current_exe().and_then(|p| p.canonicalize())
                && let Ok(target) = super::installed_target(&exe)
            {
                let _ = finish(&work, &std::env::temp_dir(), &ack, VERSION, &target);
            }
        });
}

fn finish(
    work: &Path,
    temp: &Path,
    ack: &Path,
    expected: &str,
    running: &Path,
) -> super::Result<()> {
    version(expected)?;
    let Some(dir) = ack.parent() else {
        return Ok(());
    };
    let manifest = dir.join("plan.json");
    let package_version = dir.join("package-version");
    if !generated_name(dir, temp, HELPER)
        || !plain(dir, true)
        || ack != dir.join("startup-ack")
        || !plain(&manifest, false)
        || fs::metadata(&manifest)?.len() > 128 * 1024
        || !plain(&package_version, false)
        || fs::metadata(&package_version)?.len() > 256
        || fs::read_to_string(&package_version)?.trim() != expected
        || !plain(ack, false)
        || fs::metadata(ack)?.len() > 256
        || fs::read_to_string(ack)? != expected
        || dir.join("install-error.txt").try_exists()?
    {
        return Ok(());
    }
    let plan: Plan = serde_json::from_slice(&fs::read(manifest)?)?;
    if plan.version != expected
        || plan.ack != ack
        || stage_for(work, &plan).is_none()
        || plan.target.starts_with(dir)
    {
        return Ok(());
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&plan.lock)?;
    lock.try_lock_exclusive()?;
    if plan.managed {
        #[cfg(not(any(windows, test)))]
        return Ok(());
        #[cfg(any(windows, test))]
        {
            use super::windows_update::{Installation, prune_previous};
            let Installation::Managed {
                root,
                old: selected,
            } = Installation::detect(running)?
            else {
                return Ok(());
            };
            if selected != expected
                || plan.target.parent().and_then(Path::parent)
                    != Some(root.join("versions").as_path())
            {
                return Ok(());
            }
            prune_previous(&root, expected);
        }
    } else if running != plan.target {
        return Ok(());
    }
    if let Err(err) = clean_stage(work, &plan) {
        install_log(&plan, &format!("stage cleanup skipped: {}", err.kind()));
    }
    #[cfg(any(target_os = "macos", test))]
    if plan
        .staged
        .file_name()
        .is_some_and(|name| name == "LiteText.app")
    {
        let installed = version(expected)?;
        for entry in fs::read_dir(work)?.flatten() {
            let path = entry.path();
            if generated_name(&path, work, STAGE)
                && !plan.target.starts_with(&path)
                && !plan.staged.starts_with(&path)
            {
                let _ = remove_bundle(&path, &installed, false);
            }
        }
    }
    drop(lock);
    for name in asset_names(expected)? {
        remove_file(&dir.join(name))?;
    }
    let helper = dir.join(if cfg!(windows) {
        "updater.exe"
    } else {
        "updater"
    });
    #[cfg(windows)]
    for _ in 0..20 {
        if remove_file(&helper).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    remove_file(&helper)?;
    let restoring = dir.join(super::startup::RESTORING);
    if plain(&restoring, false) && fs::metadata(&restoring)?.len() == expected.len() as u64
        && fs::read_to_string(&restoring)? == expected {
        remove_file(&restoring)?;
    }
    for name in ["package-version", "startup-ack", "plan.json"] {
        remove_file(&dir.join(name))?;
    }
    fs::remove_dir(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests;
