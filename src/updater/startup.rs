//! Startup handoff between the installer and its candidate. All waits are on
//! the helper side. A restore signal buys time but never commits an update.
use super::{Duration, Instant, Plan, Result, State, VERSION, fs};
use crate::linkage::ReadStamp;
use std::{
    io,
    path::{Path, PathBuf},
    process::Child,
};

pub(super) const STARTUP_TIMEOUT: Duration = Duration::from_secs(45);
const RESTORE_TIMEOUT: Duration = Duration::from_secs(180);
const RECEIPT_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const LOCAL_RECEIPT: &str = "--litetext-local-receipt";
pub(super) const RESULT: &str = "startup-result";
pub(super) const RESTORING: &str = "startup-restoring";

pub(super) fn ack_argument() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    (args.next()? == "--litetext-update-ack")
        .then(|| PathBuf::from(args.next().unwrap_or_default()))
}

pub(super) fn local_receipt() -> bool {
    std::env::args_os().any(|a| a == LOCAL_RECEIPT)
}

pub(super) fn valid_ack(path: &Path) -> bool {
    path.is_absolute() && path.file_name().is_some_and(|name| name == "startup-ack")
}

pub(super) fn publish_once(path: &Path, message: &str) -> io::Result<()> {
    crate::recovery::stage_output(path, |w| w.write_all(message.as_bytes()))?
        .persist_noclobber(path)
        .map_err(|e| e.error)?;
    Ok(())
}

pub(super) fn signal_restoring(ack: &Path) {
    if valid_ack(ack) {
        let _ = publish_once(&ack.with_file_name(RESTORING), VERSION);
    }
}

fn matches_version(path: &Path, version: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == version.len() as u64)
        && fs::read_to_string(path).is_ok_and(|s| s == version)
}

fn deadline(plan: &Plan, timeout: Duration) -> Duration {
    if timeout == STARTUP_TIMEOUT
        && matches_version(&plan.ack.with_file_name(RESTORING), &plan.version)
    {
        RESTORE_TIMEOUT
    } else {
        timeout
    }
}

pub(super) fn wait(plan: &Plan, child: &mut Option<Child>, timeout: Duration) -> Result<()> {
    let start = Instant::now();
    let mut limit = timeout;
    loop {
        if matches_version(&plan.ack, &plan.version) {
            return Ok(());
        }
        if let Some(process) = child
            && let Some(status) = process.try_wait()?
        {
            if matches_version(&plan.ack, &plan.version) {
                return Ok(());
            }
            return Err(format!("New version exited before startup: {status}").into());
        }
        let elapsed = start.elapsed();
        if elapsed >= limit {
            limit = deadline(plan, timeout);
            if elapsed >= limit {
                // Race a last-moment client publication using the same no-clobber
                // primitive. Never overwrite a valid ack that arrived on the boundary.
                let _ = publish_once(&plan.ack, "timeout");
                if matches_version(&plan.ack, &plan.version) {
                    return Ok(());
                }
                return Err("Startup acknowledgement timed out".into());
            }
        }
        std::thread::sleep((limit - elapsed).min(Duration::from_millis(100)));
    }
}

#[cfg(test)]
mod tests;

pub(super) fn write_result(plan: &Plan, message: &str, success: bool) -> io::Result<()> {
    if plan.status != plan.ack.with_file_name(RESULT) {
        return crate::recovery::atomic_write(&plan.status, message.as_bytes());
    }
    // Rollback opens the old editor without an ack argument. It can only
    // discover the original status location. Never share a success receipt.
    if !success && let Some(path) = super::status_path() {
        let _ = crate::recovery::atomic_write(&path, message.as_bytes());
    }
    publish_once(&plan.status, message)
}

pub(super) struct Receipt {
    path: Option<PathBuf>,
    previous: Option<ReadStamp>,
    started: Instant,
}

impl Receipt {
    pub(super) fn new(ack: &Path, local: bool, legacy: Option<PathBuf>) -> Self {
        let path = if local {
            Some(ack.with_file_name(RESULT))
        } else {
            legacy
        };
        let previous = path.as_deref().and_then(|p| ReadStamp::path(p).ok());
        Self {
            path,
            previous,
            started: Instant::now(),
        }
    }
}

impl State {
    pub(super) fn read_receipt(&mut self, ordinary: Option<PathBuf>) -> Option<(PathBuf, String)> {
        let pending = self.receipt.as_ref();
        let path = match pending {
            Some(r) => r.path.as_ref(),
            None => ordinary.as_ref(),
        };
        if let Some(path) = path
            && fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024)
            && let Ok(stamp) = ReadStamp::path(path)
            && pending.is_none_or(|r| r.previous.as_ref() != Some(&stamp))
            && let Ok(message) = fs::read_to_string(path)
            && !message.is_empty()
            && (pending.is_none()
                || message == format!("更新完成 / Updated to {VERSION}")
                || message.starts_with("更新未完成 / Update failed: "))
            && ReadStamp::path(path).ok() == Some(stamp)
        {
            return Some((path.clone(), message));
        }
        if pending.is_some_and(|r| r.started.elapsed() >= RECEIPT_TIMEOUT) {
            self.receipt = None;
            self.status_loaded = true;
            self.message_failed = true;
            self.message =
                "未收到安装确认，已保留恢复资料 / No install receipt; recovery data retained"
                    .into();
        }
        None
    }
}
