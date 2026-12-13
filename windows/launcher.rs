//! Stable shortcut target. Keep the caller's working directory and OS strings.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod layout;
use std::{
    env, io,
    process::{Command, ExitCode},
};

fn run() -> io::Result<ExitCode> {
    let me = env::current_exe()?;
    let root = me
        .parent()
        .ok_or_else(|| io::Error::other("Missing installation directory"))?;
    let mut args = env::args_os().skip(1).peekable();
    let wait = args
        .peek()
        .is_some_and(|arg| arg == "--litetext-print-version" || arg == "--litetext-ci-smoke");
    let mut child = Command::new(layout::selected(root)?).args(args).spawn()?;
    if wait && !child.wait()?.success() {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        let message = format!("无法启动 LiteText，请重新安装。\nUnable to start LiteText. Please reinstall.\n\n{error}");
        #[cfg(windows)]
        {
            #[link(name="user32")]
            unsafe extern "system" {
                fn MessageBoxW(hwnd: *mut std::ffi::c_void, text: *const u16, caption: *const u16, flags: u32) -> i32;
            }
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
            // Both nul-terminated buffers live through the synchronous call.
            unsafe { MessageBoxW(std::ptr::null_mut(), wide(&message).as_ptr(), wide("LiteText").as_ptr(), 0x10); }
        }
        #[cfg(not(windows))]
        eprintln!("{message}");
        ExitCode::FAILURE
    })
}
