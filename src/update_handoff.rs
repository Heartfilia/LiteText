//! On Windows, a released file lock does not prove the old EXE has been unmapped.
//! The helper must first open the live GUI process, then get explicit permission
//! to install, then observe process termination. No GUI-thread blocking waits.
use std::{ffi::OsString, io, process::Command};

#[cfg(not(windows))]
pub(super) struct Pending;

#[cfg(not(windows))]
pub(super) fn spawn(command: &mut Command) -> io::Result<Pending> {
    // Unix can rename a running executable. Keep the original detached launch.
    drop(command.spawn()?);
    Ok(Pending)
}

#[cfg(not(windows))]
impl Pending {
    pub(super) fn poll(&mut self) -> io::Result<bool> {
        Ok(true)
    }

    pub(super) fn commit(self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(not(windows))]
pub(super) fn wait_for_parent(_args: &[OsString]) -> io::Result<()> {
    Ok(())
}

#[cfg(any(windows, test))]
const PARENT: &str = "--litetext-update-parent";

// The previous helper protocol has no trailing handoff arguments. Never treat a
// malformed new request as legacy: that would bypass the GUI's commit decision.
#[cfg(any(windows, test))]
fn request(args: &[OsString]) -> io::Result<Option<(u32, u128)>> {
    let mut tail = args.iter().skip(3).skip_while(|arg| *arg != PARENT);
    if tail.next().is_none() {
        return Ok(None);
    }
    let pid = tail.next().and_then(|s| s.to_str()?.parse().ok());
    let nonce = tail.next().and_then(|s| s.to_str()?.parse().ok());
    match (pid, nonce, tail.next()) {
        (Some(pid), Some(nonce), None) if pid != 0 => Ok(Some((pid, nonce))),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid update parent handshake",
        )),
    }
}

#[cfg(windows)]
pub(super) use win::{Pending, spawn, wait_for_parent};

#[cfg(windows)]
mod win {
    use super::*;
    use std::{
        process::Child,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    const SYNCHRONIZE: u32 = 0x0010_0000;
    const EVENT_MODIFY_STATE: u32 = 0x0002;
    const ERROR_ALREADY_EXISTS: i32 = 183;
    const WAIT_TIMEOUT: u32 = 258;
    const READY_TIMEOUT: Duration = Duration::from_secs(15);
    const WAIT_MS: u32 = 120_000;

    // HANDLE is pointer-sized. All handles here are private, non-inheritable
    // kernel handles, closed once by Handle, and may be used on any thread.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(attrs: usize, manual_reset: i32, initial: i32, name: *const u16) -> usize;
        fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> usize;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> usize;
        fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
        fn SetEvent(handle: usize) -> i32;
        fn CloseHandle(handle: usize) -> i32;
    }

    struct Handle(usize);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Handle {
        fn new(raw: usize) -> io::Result<Self> {
            if raw == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self(raw))
            }
        }

        fn event(name: &[u16], access: Option<u32>) -> io::Result<Self> {
            if let Some(access) = access {
                return Self::new(unsafe { OpenEventW(access, 0, name.as_ptr()) });
            }
            // Manual reset: a fast signal cannot be lost between GUI frames.
            let event = Self::new(unsafe { CreateEventW(0, 1, 0, name.as_ptr()) })?;
            if io::Error::last_os_error().raw_os_error() == Some(ERROR_ALREADY_EXISTS) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Update event already exists",
                ));
            }
            Ok(event)
        }

        fn signal(&self) -> io::Result<()> {
            if unsafe { SetEvent(self.0) } == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        }

        fn wait(&self, ms: u32) -> io::Result<bool> {
            match unsafe { WaitForSingleObject(self.0, ms) } {
                0 => Ok(true),
                WAIT_TIMEOUT => Ok(false),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    fn name(pid: u32, nonce: u128, event: &str) -> Vec<u16> {
        format!("Local\\LiteText.Update.{pid}.{nonce}.{event}\0")
            .encode_utf16()
            .collect()
    }

    pub(crate) struct Pending {
        child: Option<Child>,
        ready: Handle,
        commit: Handle,
        started: Instant,
        confirmed: bool,
    }

    pub(crate) fn spawn(command: &mut Command) -> io::Result<Pending> {
        let pid = std::process::id();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let ready = Handle::event(&name(pid, nonce, "ready"), None)?;
        let commit = Handle::event(&name(pid, nonce, "commit"), None)?;
        let child = command
            .arg(PARENT)
            .arg(pid.to_string())
            .arg(nonce.to_string())
            .spawn()?;
        Ok(Pending {
            child: Some(child),
            ready,
            commit,
            started: Instant::now(),
            confirmed: false,
        })
    }

    impl Drop for Pending {
        fn drop(&mut self) {
            // Never wait on the GUI thread. Even if termination fails, without
            // the commit event the helper cannot pass its installation gate.
            if let Some(child) = &mut self.child {
                let _ = child.kill();
            }
        }
    }

    impl Pending {
        pub(crate) fn poll(&mut self) -> io::Result<bool> {
            let child = self
                .child
                .as_mut()
                .ok_or_else(|| io::Error::other("Update cancelled"))?;
            if let Some(status) = child.try_wait()? {
                return Err(io::Error::other(format!(
                    "Update helper exited before handoff: {status}"
                )));
            }
            if !self.confirmed {
                if self.started.elapsed() >= READY_TIMEOUT {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Update helper did not become ready",
                    ));
                }
                self.confirmed = self.ready.wait(0)?;
            }
            Ok(self.confirmed)
        }

        pub(crate) fn commit(mut self) -> io::Result<()> {
            if !self.confirmed || !self.poll()? {
                return Err(io::Error::other("Update helper readiness not confirmed"));
            }
            self.commit.signal()?;
            self.child.take(); // detach only after authorization succeeds
            Ok(())
        }
    }

    pub(crate) fn wait_for_parent(args: &[OsString]) -> io::Result<()> {
        let Some((pid, nonce)) = request(args)? else {
            return Ok(());
        };
        wait_for_exit(pid, nonce, WAIT_MS)
    }

    fn wait_for_exit(pid: u32, nonce: u128, timeout_ms: u32) -> io::Result<()> {
        let parent = Handle::new(unsafe { OpenProcess(SYNCHRONIZE, 0, pid) })?;
        let ready = Handle::event(&name(pid, nonce, "ready"), Some(EVENT_MODIFY_STATE))?;
        let commit = Handle::event(&name(pid, nonce, "commit"), Some(SYNCHRONIZE))?;
        ready.signal()?;
        if !commit.wait(timeout_ms)? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Update not authorized by parent",
            ));
        }
        if !parent.wait(timeout_ms)? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Timed out waiting for application exit",
            ));
        }
        Ok(())
    }

    #[test]
    fn readiness_is_not_consent_and_consent_is_not_process_exit() {
        let pid = std::process::id();
        let ready = Handle::event(&name(pid, 1, "ready"), None).unwrap();
        let commit = Handle::event(&name(pid, 1, "commit"), None).unwrap();
        assert!(!ready.wait(0).unwrap());
        let error = wait_for_exit(pid, 1, 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("not authorized"));
        assert!(ready.wait(0).unwrap());
        assert!(!commit.wait(0).unwrap());
        commit.signal().unwrap();
        let error = wait_for_exit(pid, 1, 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("application exit"));
    }

    #[test]
    fn helper_waits_for_actual_process_exit_after_commit() {
        // A pipe keeps this stand-in parent alive until the test releases it.
        use std::process::Stdio;
        let mut child = Command::new("cmd.exe")
            .args(["/D", "/Q", "/C", "set /p EXIT_NOW="])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let ready = Handle::event(&name(pid, 2, "ready"), None).unwrap();
        let commit = Handle::event(&name(pid, 2, "commit"), None).unwrap();
        let helper = std::thread::spawn(move || wait_for_exit(pid, 2, 5000));
        assert!(ready.wait(5000).unwrap());
        commit.signal().unwrap();
        assert!(child.try_wait().unwrap().is_none());
        // Child::wait closes the input pipe before waiting for process exit.
        child.wait().unwrap();
        helper.join().unwrap().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_and_window_arguments_do_not_enable_the_handshake() {
        let mut args = vec![
            "helper".into(),
            "--litetext-install-update".into(),
            "plan.json".into(),
        ];
        assert_eq!(request(&args).unwrap(), None);
        args.extend(["--litetext-window".into(), "id".into()]);
        assert_eq!(request(&args).unwrap(), None);
        args.extend([PARENT.into(), "43".into(), "123456789012345678901".into()]);
        assert_eq!(request(&args).unwrap(), Some((43, 123456789012345678901)));
    }

    #[test]
    fn malformed_handoff_never_falls_back_to_legacy_install() {
        for suffix in ["", "0 123", "42", "abc 123", "42 abc", "42 123 extra"] {
            let args: Vec<_> = format!("helper install plan {PARENT} {suffix}")
                .split_whitespace()
                .map(OsString::from)
                .collect();
            assert_eq!(
                request(&args).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn immediate_handoff_does_not_change_the_command() {
        let mut cmd = Command::new("true");
        let mut pending = spawn(&mut cmd).unwrap();
        assert!(pending.poll().unwrap());
        pending.commit().unwrap();
        assert_eq!(cmd.get_args().len(), 0);
        wait_for_parent(&[]).unwrap();
    }
}
