//! Native hit testing distinguishes the frontmost window from windows hidden
//! behind it. No screen capture or application-wide mouse hook is needed.
use eframe::egui::{self, Pos2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) fn id(frame: &eframe::Frame) -> Option<u64> {
    match frame.window_handle().ok()?.as_raw() {
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(handle) => {
            // SAFETY: eframe owns this view for the duration of update on the main thread.
            let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
            let number = view.window()?.windowNumber();
            (number > 0).then_some(number as u64)
        }
        #[cfg(windows)]
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as u64),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(handle) => Some(u64::from(handle.window as u32)),
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xcb(handle) => Some(u64::from(handle.window.get())),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub(super) fn drop_position(size: egui::Vec2) -> Option<Pos2> {
    use objc2_app_kit::{NSEvent, NSScreen};
    let screens = NSScreen::screens(objc2::MainThreadMarker::new()?);
    let height = screens.firstObject()?.frame().size.height;
    let p = NSEvent::mouseLocation();
    for index in 0..screens.count() {
        let screen = screens.objectAtIndex(index);
        let frame = screen.frame();
        if p.x < frame.origin.x
            || p.x >= frame.origin.x + frame.size.width
            || p.y < frame.origin.y
            || p.y >= frame.origin.y + frame.size.height
        {
            continue;
        }
        // AppKit uses bottom-left screen coordinates, winit uses top-left.
        let area = screen.visibleFrame();
        let left = area.origin.x as f32;
        let top = (height - area.origin.y - area.size.height) as f32;
        return Some(egui::pos2(
            (p.x as f32 - 80.0).clamp(left, left + (area.size.width as f32 - size.x).max(0.0)),
            ((height - p.y) as f32 - 40.0).clamp(
                top,
                top + (area.size.height as f32 - size.y - 28.0).max(0.0),
            ),
        ));
    }
    None
}

#[cfg(target_os = "macos")]
pub(super) fn hit() -> Option<u64> {
    use objc2_app_kit::{NSApplication, NSEvent, NSWindow};
    let mtm = objc2::MainThreadMarker::new()?;
    let point = NSEvent::mouseLocation();
    let at = |below| NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(point, below, mtm);
    let mut hit = at(0);
    // The previous frame's preview still exists when the release is handled.
    if hit > 0
        && NSApplication::sharedApplication(mtm)
            .windowWithWindowNumber(hit)
            .is_some_and(|w| w.ignoresMouseEvents())
    {
        hit = at(hit);
    }
    Some(hit as u64)
}

#[cfg(target_os = "macos")]
pub(super) fn pointer(id: u64, ctx: &egui::Context) -> Option<(Pos2, bool)> {
    use objc2_app_kit::{NSApplication, NSEvent};
    let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new()?);
    let window = app.windowWithWindowNumber(id as isize)?;
    let view = window.contentView()?;
    let p = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    let y = if view.isFlipped() {
        p.y
    } else {
        view.bounds().size.height - p.y
    };
    Some((
        egui::pos2(p.x as f32, y as f32) / ctx.zoom_factor(),
        NSEvent::pressedMouseButtons() & 1 != 0,
    ))
}

#[cfg(windows)]
mod win {
    use super::*;
    #[derive(Clone, Copy, Default)]
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(p: *mut Point) -> i32;
        fn ScreenToClient(hwnd: isize, p: *mut Point) -> i32;
        fn WindowFromPoint(p: Point) -> isize;
        fn GetAncestor(hwnd: isize, flags: u32) -> isize;
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    pub(crate) fn hit() -> Option<u64> {
        let mut p = Point::default();
        // SAFETY: p is writable and the window handle comes from USER32.
        unsafe { (GetCursorPos(&mut p) != 0).then(|| GetAncestor(WindowFromPoint(p), 2) as u64) }
    }
    pub(crate) fn pointer(id: u64, ctx: &egui::Context) -> Option<(Pos2, bool)> {
        let mut p = Point::default();
        // SAFETY: p is writable; ScreenToClient rejects an invalid handle.
        unsafe {
            if GetCursorPos(&mut p) == 0 || ScreenToClient(id as isize, &mut p) == 0 {
                return None;
            }
            Some((
                egui::pos2(p.x as f32, p.y as f32) / ctx.pixels_per_point(),
                GetAsyncKeyState(1) < 0,
            ))
        }
    }
}
#[cfg(windows)]
pub(super) use win::{hit, pointer};

#[cfg(target_os = "linux")]
pub(super) fn hit() -> Option<u64> {
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
    let (conn, screen) = x11rb::connect(None).ok()?;
    let mut window = conn.setup().roots[screen].root;
    // Follow the WM's decoration frame down to the actual winit client.
    for _ in 0..16 {
        let child = conn.query_pointer(window).ok()?.reply().ok()?.child;
        if child == 0 {
            return Some(u64::from(window));
        }
        window = child;
    }
    None
}

#[cfg(target_os = "linux")]
pub(super) fn pointer(id: u64, ctx: &egui::Context) -> Option<(Pos2, bool)> {
    use x11rb::protocol::xproto::{ConnectionExt, KeyButMask};
    let (conn, _) = x11rb::connect(None).ok()?;
    let p = conn.query_pointer(id as u32).ok()?.reply().ok()?;
    Some((
        egui::pos2(f32::from(p.win_x), f32::from(p.win_y)) / ctx.pixels_per_point(),
        p.mask.contains(KeyButMask::BUTTON1),
    ))
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub(super) fn hit() -> Option<u64> {
    None
}
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub(super) fn pointer(_: u64, _: &egui::Context) -> Option<(Pos2, bool)> {
    None
}
