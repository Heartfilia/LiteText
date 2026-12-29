//! Sleep on changes to this window's inbox. A bounded timeout also covers
//! lost notifications, old senders and directory replacement. The worker
//! creates, uses and drops the watch on the same thread.
use std::{io, path::Path, time::Duration};

#[cfg(target_os = "macos")]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

#[cfg(target_os = "macos")]
pub(super) struct Watch {
    queue: OwnedFd,
    _directory: std::fs::File,
}

#[cfg(target_os = "macos")]
impl Watch {
    pub(super) fn new(path: &Path) -> io::Result<Self> {
        let directory = std::fs::File::open(path)?;
        // SAFETY: kqueue returns a fresh descriptor on success.
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: this is the sole owner of the descriptor.
        let queue = unsafe { OwnedFd::from_raw_fd(fd) };
        let change = libc::kevent {
            ident: directory.as_raw_fd() as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE | libc::NOTE_DELETE | libc::NOTE_RENAME,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: both descriptors stay open, the single change is initialized
        // and no output buffer is requested during registration.
        unsafe {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
                || libc::kevent(fd, &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) < 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(Self {
            queue,
            _directory: directory,
        })
    }

    pub(super) fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        let limit = libc::timespec {
            tv_sec: timeout.as_secs() as _,
            tv_nsec: timeout.subsec_nanos() as _,
        };
        let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
        // SAFETY: the output has room for one event; read only on success.
        unsafe {
            match libc::kevent(
                self.queue.as_raw_fd(),
                std::ptr::null(),
                0,
                event.as_mut_ptr(),
                1,
                &limit,
            ) {
                0 => Ok(()),
                1 if event.assume_init().fflags & (libc::NOTE_RENAME | libc::NOTE_DELETE) == 0 => {
                    Ok(())
                }
                _ => Err(io::Error::other("Inbox watch stopped")),
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Watch(std::fs::File);

#[cfg(target_os = "linux")]
impl Watch {
    pub(super) fn new(path: &Path) -> io::Result<Self> {
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: take ownership of a fresh descriptor; path remains a valid
        // NUL-terminated string until inotify_add_watch returns.
        unsafe {
            let fd = libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let watch = Self(std::fs::File::from_raw_fd(fd));
            if libc::inotify_add_watch(
                fd,
                path.as_ptr(),
                libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_ONLYDIR,
            ) < 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(watch)
        }
    }

    pub(super) fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        use std::io::Read;
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one initialized pollfd with a live descriptor.
        match unsafe { libc::poll(&mut poll, 1, timeout.as_millis() as i32) } {
            0 => Ok(()),
            1 if poll.revents & libc::POLLIN != 0 => {
                // Drain notifications together. Only the actual leased offers
                // determine which data to deliver.
                self.0.read(&mut [0; 4096]).map(|_| ())
            }
            _ => Err(io::Error::other("Inbox watch stopped")),
        }
    }
}

#[cfg(windows)]
pub(super) struct Watch(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Watch {
    pub(super) fn new(path: &Path) -> io::Result<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::*};
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: wide is NUL-terminated and lives through this call.
        let handle =
            unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, FILE_NOTIFY_CHANGE_DIR_NAME) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    pub(super) fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        use windows_sys::Win32::{
            Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            Storage::FileSystem::FindNextChangeNotification,
            System::Threading::WaitForSingleObject,
        };
        // SAFETY: the handle is owned by this worker, rearmed before scanning.
        unsafe {
            match WaitForSingleObject(self.0, timeout.as_millis() as u32) {
                WAIT_TIMEOUT => Ok(()),
                WAIT_OBJECT_0 if FindNextChangeNotification(self.0) != 0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: this is the final use of this change notification handle.
        unsafe {
            windows_sys::Win32::Storage::FileSystem::FindCloseChangeNotification(self.0);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(super) struct Watch;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
impl Watch {
    pub(super) fn new(_: &Path) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(super) fn wait(&mut self, _: Duration) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
