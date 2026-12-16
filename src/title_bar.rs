//! Color only the editor's native title bar. The floating tab preview shares
//! the GL pixel format, but has its own transparent, undecorated window.
use crate::workspace_theme::{Preset, WorkspaceTheme};
use eframe::egui::{self, Color32};
#[cfg(any(target_os = "macos", windows))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    background: Color32,
    appearance: egui::SystemTheme,
}

fn follows_system(theme: &WorkspaceTheme) -> bool {
    theme.preset == Preset::Auto && theme.custom.is_none()
}

impl Style {
    fn new(theme: &WorkspaceTheme, pal: &crate::Palette) -> Self {
        let appearance = if follows_system(theme) {
            egui::SystemTheme::SystemDefault
        } else if pal.dark {
            egui::SystemTheme::Dark
        } else {
            egui::SystemTheme::Light
        };
        Self {
            background: pal.bg_panel.to_opaque(),
            appearance,
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
pub(crate) fn sync(
    ctx: &egui::Context,
    frame: &eframe::Frame,
    theme: &WorkspaceTheme,
    pal: &crate::Palette,
) {
    let key = egui::Id::new("native_title_bar");
    let style = Style::new(theme, pal);
    let previous = ctx.data(|d| d.get_temp::<Style>(key));
    if previous == Some(style) {
        return;
    }
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    if !apply(handle.as_raw(), style) {
        return;
    }
    if previous.map(|s| s.appearance) != Some(style.appearance) {
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(style.appearance));
    }
    ctx.data_mut(|d| d.insert_temp(key, style));
}

#[cfg(target_os = "macos")]
fn apply(handle: RawWindowHandle, style: Style) -> bool {
    use objc2_app_kit::{NSColor, NSView};
    let RawWindowHandle::AppKit(handle) = handle else {
        return false;
    };
    // SAFETY: eframe owns the content view during update on the main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(window) = view.window() else {
        return false;
    };
    let [r, g, b, _] = style.background.to_array().map(|c| f64::from(c) / 255.0);
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
    // Let the solid window background show through the title bar material.
    window.setBackgroundColor(Some(&color));
    window.setOpaque(true);
    window.setTitlebarAppearsTransparent(true);
    true
}

// winit stops reporting system theme changes while a window has a forced
// appearance. On returning to Auto, read the app appearance, not the window's.
#[cfg(target_os = "macos")]
pub(crate) fn sync_system_theme(raw: &mut egui::RawInput, theme: &WorkspaceTheme) {
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSArray, ns_string};
    if !follows_system(theme) {
        return;
    }
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let appearance = NSApplication::sharedApplication(mtm).effectiveAppearance();
    let dark = ns_string!("NSAppearanceNameDarkAqua");
    let names = NSArray::from_slice(&[ns_string!("NSAppearanceNameAqua"), dark]);
    if let Some(name) = appearance.bestMatchFromAppearancesWithNames(&names) {
        raw.system_theme = Some(if &*name == dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
    }
}

#[cfg(any(windows, test))]
fn colorref(color: Color32) -> u32 {
    u32::from_le_bytes([color.r(), color.g(), color.b(), 0])
}

#[cfg(windows)]
fn apply(handle: RawWindowHandle, style: Style) -> bool {
    use windows_sys::Win32::{
        Graphics::Dwm::{
            DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    };
    let RawWindowHandle::Win32(handle) = handle else {
        return false;
    };
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: SPI_GETHIGHCONTRAST writes a HIGHCONTRASTW of the stated size.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        )
    };
    let (bg, fg) = if ok == 0 || contrast.dwFlags & HCF_HIGHCONTRASTON != 0 {
        (DWMWA_COLOR_DEFAULT, DWMWA_COLOR_DEFAULT)
    } else {
        let text = if egui::Rgba::from(style.background).intensity() < 0.18 {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        (colorref(style.background), colorref(text))
    };
    let set = |attr: i32, value: u32| {
        // SAFETY: these attributes take a COLORREF, borrowed only for this call.
        unsafe {
            DwmSetWindowAttribute(
                handle.hwnd.get() as _,
                attr as u32,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            )
        }
    };
    // Windows 10 rejects custom colors; SetTheme still requests native dark/light chrome.
    if set(DWMWA_CAPTION_COLOR, bg) >= 0 && set(DWMWA_TEXT_COLOR, fg) < 0 {
        set(DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_theme_and_auto_can_share_colors_but_require_distinct_native_appearances() {
        let mut theme = WorkspaceTheme::default();
        for system in [egui::Theme::Dark, egui::Theme::Light] {
            let palette = theme.palette(Some(system));
            let auto = Style::new(&theme, &palette);
            assert_eq!(auto.appearance, egui::SystemTheme::SystemDefault);
            theme.custom = Some(theme.colors(palette.dark));
            let fixed = Style::new(&theme, &theme.palette(None));
            assert_eq!(fixed.background, palette.bg_panel);
            assert_ne!(fixed.appearance, auto.appearance);
            theme.custom = None;
        }
        assert_eq!(colorref(Color32::from_rgb(0x12, 0x34, 0x56)), 0x00563412);
    }
}
