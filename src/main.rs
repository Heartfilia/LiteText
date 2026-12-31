#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use eframe::egui;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, RichText, Stroke};
use i18n::{Lang, tr};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

mod advanced_search;
mod auto_save;
mod background_io;
mod block_select;
mod cache_center;
mod cache_cleanup;
mod caret_motion;
mod changes;
mod clipboard_diff;
mod command_palette;
mod config;
mod conflict_ui;
mod curl_plugin;
mod data_tools;
mod diagnostics;
mod draft_labels;
mod editing;
mod editor;
#[cfg(test)]
mod editor_regressions;
mod encoding_ui;
mod external_diff;
mod external_diff_read;
mod external_files;
mod external_merge;
#[cfg(test)]
mod external_save_tests;
mod file_actions;
mod file_open;
mod fonts;
mod hex_search;
mod i18n;
mod ime;
mod indentation;
mod insert_time;
mod json_plugin;
mod json_tools;
mod json_view;
mod large_editor;
mod large_save;
mod line_commands;
mod line_endings;
mod line_tools;
mod linkage;
mod local_history;
mod markdown;
mod markdown_export;
mod markdown_parser;
#[cfg(test)]
mod markdown_spec_tests;
#[cfg(test)]
mod menu_selection_tests;
mod minimap;
#[cfg(test)]
mod minimap_hex_tests;
#[cfg(test)]
mod minimap_text_tests;
mod multi_edit;
mod multiline_tabs;
mod navigation;
mod new_window;
mod notebook;
mod perf;
mod pinned_tabs;
mod plugin_menu;
mod preferences;
mod recent_closed;
mod recovery;
mod reload;
mod rename_draft;
mod save_all;
mod scratch;
mod scroll_motion;
mod search_history;
#[cfg(test)]
#[path = "settings_popup_tests.rs"]
mod settings_popup_tests;
mod shortcuts;
mod smoke;
mod split;
mod sql_plugin;
#[cfg(test)]
mod stability_tests;
#[cfg(test)]
#[path = "status_bar_tests.rs"]
mod status_bar_tests;
mod tab_clicks;
mod tab_close_button;
mod tab_drag;
mod tab_resources;
mod tab_transfer;
mod terminal;
mod text_conversion;
mod text_diff;
mod text_processing;
mod text_tools;
mod timing;
#[cfg(any(target_os = "macos", windows, test))]
mod title_bar;
mod tool_ui;
mod typing_effects;
mod typography;
mod ui_material;
mod ui_motion;
mod undo_settings;
mod update_diagnostics;
mod updater;
mod vertical_tabs;
mod view_picker;
mod web_tools;
mod whitespace;
mod windows;
mod workspace_theme;

const HEX_BYTES_PER_ROW: usize = 16;
const BINARY_SAMPLE_SIZE: usize = 8192;

/// Zoom bounds shared by the keyboard shortcuts and the settings page.
pub(crate) const MIN_WORKSPACE_FONT_SIZE: f32 = 10.0;
pub(crate) const MAX_WORKSPACE_FONT_SIZE: f32 = 32.0;

/// 字体链是否包含控制图片字形（␀ ␊ ␍ 等），决定"显示不可见内容"的降级渲染。
static CONTROL_PICTURES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn control_pictures_ok() -> bool {
    *CONTROL_PICTURES.get().unwrap_or(&false)
}

static OPEN_REQUEST: AtomicBool = AtomicBool::new(false);

fn main() -> eframe::Result {
    let smoke_args: Vec<_> = std::env::args_os().collect();
    if smoke_args
        .get(1)
        .is_some_and(|arg| arg == "--litetext-ci-smoke")
    {
        let Some(report) = smoke_args.get(2) else {
            return Ok(());
        };
        return smoke::run(std::path::Path::new(report));
    }
    diagnostics::install_logger();
    new_window::initialize();
    if updater::run_helper_if_requested() {
        return Ok(());
    }
    let _runtime_lock = match updater::hold_runtime_lock() {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!("Unable to initialize runtime lock: {error}");
            return Ok(());
        }
    };
    let mut paths = file_open::argument_paths(smoke_args.into_iter().skip(1));
    let startup = match new_window::start_runtime(&mut paths) {
        Ok(None) => return Ok(()), // A running editor accepted every file.
        Ok(Some(startup)) => startup,
        Err(error) => {
            eprintln!("Unable to initialize window session: {error}");
            return Ok(());
        }
    };
    #[cfg(target_os = "macos")]
    let _file_open_handler = file_open::macos::install();
    let drop_pos = tab_transfer::startup_position();
    let transfer = drop_pos.map(|_| tab_transfer::State::for_drop());
    #[cfg(not(test))]
    std::thread::spawn(crate::workspace_theme::preload_syntaxes);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LiteText")
        // The tab preview shares the root GL context on macOS.
        .with_transparent(cfg!(target_os = "macos"))
        .with_icon(app_icon())
        .with_min_inner_size([640.0, 420.0])
        .with_inner_size([1080.0, 720.0]);
    // 恢复上次关闭时的窗口大小与位置
    if let Some(ws) = load_window_state(&startup.config) {
        viewport = viewport.with_inner_size(ws.size).with_position(ws.pos);
    }
    if let Some(pos) = drop_pos {
        viewport = viewport.with_position(pos);
    }
    let options = eframe::NativeOptions {
        viewport,
        persistence_path: Some(startup.directory.join("app.ron")),
        ..Default::default()
    };
    eframe::run_native(
        "LiteText",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            ime::install(&cc.egui_ctx);
            typography::install_font_rendering(&cc.egui_ctx);
            #[cfg(target_os = "macos")]
            file_open::macos::bind(&cc.egui_ctx);
            let mut app: LiteTextApp = {
                let _timing = timing::phase("startup.load_state");
                cc.storage
                    .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
                    .or_else(|| startup.seed())
                    .unwrap_or_default()
            };
            app.preferences.config = Some(startup.config);
            app.updater.begin_startup();
            app.migrate_legacy_theme();
            {
                let _timing = timing::phase("startup.preferences");
                if let Err(error) = app.load_preferences() {
                    app.io_error = Some(format!("Unable to load preferences: {error}"));
                }
                {
                    let _timing = timing::phase("startup.workspace_font");
                    app.apply_font_choice(&cc.egui_ctx);
                }
            }
            app.initialize_diagnostics();
            {
                let _timing = timing::phase("startup.restore_session");
                if let Some(transfer) = transfer {
                    app.tab_transfer = transfer;
                } else {
                    app.restore_session_with_wake(Some(cc.egui_ctx.clone()));
                }
            }
            {
                let _timing = timing::phase("startup.queue_open");
                app.open_paths(paths);
            }
            Ok(Box::new(app))
        }),
    )
}

fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("embedded LiteText icon must be a valid PNG")
}

// ---------------------------------------------------------------------------
// 主题与调色板
// ---------------------------------------------------------------------------

pub(crate) fn restore_session_default() -> bool {
    true
}

/// Legacy configuration only; active themes live in workspace_theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

/// Pointer gesture that closes a normal tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) enum TabCloseMode {
    /// Double-click with the primary button (the historical behaviour).
    #[default]
    DoubleClick,
    /// Middle-click only.
    MiddleClick,
    /// Either gesture.
    DoubleOrMiddle,
    Button,
    ButtonOrDouble,
    ButtonOrMiddle,
}

impl TabCloseMode {
    pub(crate) fn allows_double(self) -> bool {
        matches!(
            self,
            Self::DoubleClick | Self::DoubleOrMiddle | Self::ButtonOrDouble
        )
    }

    pub(crate) fn allows_middle(self) -> bool {
        matches!(
            self,
            Self::MiddleClick | Self::DoubleOrMiddle | Self::ButtonOrMiddle
        )
    }

    pub(crate) fn allows_button(self) -> bool {
        matches!(
            self,
            Self::Button | Self::ButtonOrDouble | Self::ButtonOrMiddle
        )
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        let t = tr(lang);
        match self {
            Self::Button => t.close_tab_button,
            Self::ButtonOrDouble => t.close_tab_button_double,
            Self::ButtonOrMiddle => t.close_tab_button_middle,
            Self::DoubleClick => t.close_tab_double,
            Self::MiddleClick => t.close_tab_middle,
            Self::DoubleOrMiddle => t.close_tab_both,
        }
    }
}

/// 一套完整的界面配色。视图函数全部从调色板取色，不使用硬编码颜色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Palette {
    dark: bool,
    accent: Color32,
    accent_hover: Color32,
    danger: Color32,
    recovery_pending: Color32,
    recovery_backed_up: Color32,
    bg_window: Color32,
    bg_panel: Color32,
    bg_elevated: Color32,
    bg_inset: Color32,
    text_main: Color32,
    text_faint: Color32,
}

static DARK: Palette = Palette {
    dark: true,
    accent: Color32::from_rgb(0x5B, 0x9D, 0xFF),
    accent_hover: Color32::from_rgb(0x74, 0xAF, 0xFF),
    danger: Color32::from_rgb(0xE8, 0x6A, 0x5E),
    recovery_pending: Color32::from_rgb(0xBD, 0x9C, 0x52),
    recovery_backed_up: Color32::from_rgb(0x68, 0xA1, 0x7B),
    bg_window: Color32::from_rgb(0x16, 0x18, 0x1D),
    bg_panel: Color32::from_rgb(0x1B, 0x1E, 0x24),
    bg_elevated: Color32::from_rgb(0x25, 0x29, 0x31),
    bg_inset: Color32::from_rgb(0x11, 0x13, 0x18),
    text_main: Color32::from_rgb(0xDE, 0xE3, 0xEC),
    text_faint: Color32::from_rgb(0x77, 0x80, 0x92),
};

static LIGHT: Palette = Palette {
    dark: false,
    accent: Color32::from_rgb(0x3D, 0x7E, 0xEB),
    accent_hover: Color32::from_rgb(0x5B, 0x93, 0xF0),
    danger: Color32::from_rgb(0xD9, 0x50, 0x3F),
    recovery_pending: Color32::from_rgb(0xAC, 0x87, 0x36),
    recovery_backed_up: Color32::from_rgb(0x53, 0x8D, 0x65),
    bg_window: Color32::from_rgb(0xF2, 0xF3, 0xF5),
    bg_panel: Color32::from_rgb(0xFA, 0xFB, 0xFC),
    bg_elevated: Color32::from_rgb(0xE9, 0xEC, 0xF0),
    bg_inset: Color32::from_rgb(0xE4, 0xE7, 0xEB),
    text_main: Color32::from_rgb(0x24, 0x28, 0x2F),
    text_faint: Color32::from_rgb(0x8A, 0x91, 0x9E),
};

fn apply_style(ctx: &egui::Context, pal: &Palette) {
    let mut style = (*ctx.style()).clone();
    // dark_mode alone does not change egui's inherited light widget fills.
    // Rebase all states before applying LiteText's palette on every switch.
    style.visuals = if pal.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let v = &mut style.visuals;
    v.dark_mode = pal.dark;
    v.window_fill = pal.bg_window;
    v.panel_fill = pal.bg_window;
    v.extreme_bg_color = pal.bg_inset;
    v.faint_bg_color = pal.bg_elevated;
    v.override_text_color = Some(pal.text_main);
    v.selection.bg_fill = pal.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0_f32, pal.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_main);
    // 幽灵按钮：常态无底色无边框，悬停淡显，沉浸感
    v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    v.widgets.inactive.weak_bg_fill = pal.bg_elevated;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_main);
    v.widgets.hovered.bg_fill = pal.bg_elevated;
    v.widgets.hovered.weak_bg_fill = pal.bg_elevated;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.hovered.fg_stroke = Stroke::new(
        1.0_f32,
        if pal.dark {
            Color32::WHITE
        } else {
            pal.text_main
        },
    );
    v.widgets.active.bg_fill = pal.accent.gamma_multiply(0.35);
    v.widgets.active.weak_bg_fill = pal.accent.gamma_multiply(0.35);
    v.widgets.active.fg_stroke = Stroke::new(
        1.0_f32,
        if pal.dark {
            Color32::WHITE
        } else {
            pal.text_main
        },
    );
    // 下拉框展开态与弹层描边（两套主题都取调色板）
    v.widgets.open.weak_bg_fill = pal.bg_elevated;
    v.widgets.open.bg_fill = pal.bg_elevated;
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.text_main);
    v.window_stroke = Stroke::new(1.0_f32, pal.bg_elevated);
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
    ctx.set_style(style);
}

/// 加载系统中文字体，保证中文界面在各平台正常渲染。
///
/// 例如 Hiragino 的 hhea.lineGap 高达 0.5em，egui 居中时会把中文基线推高。
/// 在内存中清除回退字体的额外行隙；字形偏移由 typography 按字体及实际缩放计算。
fn setup_fonts(ctx: &egui::Context) {
    typography::install_font_rendering(ctx);
    ctx.set_fonts(build_font_definitions());
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("cjktext_fonts"), true));
}

/// The base font definitions: built-in HarmonyOS Sans, the CJK and symbol
/// fallbacks from the platform. The three workspace roles build on this stack.
fn build_font_definitions() -> egui::FontDefinitions {
    base_fonts(None)
}

fn base_fonts(preferred_cjk: Option<egui::FontData>) -> egui::FontDefinitions {
    use fonts::face::{Slot, shared};
    const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/HarmonyOS_Sans_Regular.ttf");
    const FONT_MEDIUM: &[u8] = include_bytes!("../assets/fonts/HarmonyOS_Sans_Medium.ttf");

    let mut fonts = egui::FontDefinitions::default();

    // 内置 HarmonyOS Sans：Proportional 首位 + 品牌 Medium 单独成族
    fonts.font_data.insert(
        "harmonyos".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(FONT_REGULAR)),
    );
    fonts.font_data.insert(
        "harmonyos-medium".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(FONT_MEDIUM)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "harmonyos".to_owned());
    fonts
        .families
        .entry(FontFamily::Name("brand".into()))
        .or_default()
        .push("harmonyos-medium".to_owned());

    // 系统中文字体回退（egui 默认字体不含 CJK 字形）
    let cjk_candidates = fonts::system_paths(
        fonts::WINDOWS_CJK,
        &[
            "/System/Library/Fonts/Hiragino Sans GB.ttc", // macOS 简体中文
            "/System/Library/Fonts/STHeiti Light.ttc",    // macOS 旧版
            "/System/Library/Fonts/STHeiti Medium.ttc",
            "/System/Library/Fonts/PingFang.ttc", // 部分 macOS 版本
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", // Debian/Ubuntu
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", // Arch
        ],
    );
    static CJK: Slot = Slot::new();
    // Resolve the workspace face first so a successful PingFang selection
    // doesn't also load a temporary Hiragino Regular collection.
    let cjk = preferred_cjk.or_else(|| {
        shared(&CJK, || {
            cjk_candidates
                .iter()
                .find_map(|path| load_validated_cjk(path))
        })
    });
    let cjk_loaded = cjk.is_some();
    if let Some(data) = cjk {
        fonts
            .font_data
            .insert("cjk".to_owned(), std::sync::Arc::new(data));
        for family in [
            FontFamily::Proportional,
            FontFamily::Monospace,
            FontFamily::Name("brand".into()),
        ] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("cjk".to_owned());
        }
    }

    // 符号字体回退：提供控制图片字形（␀ ␊ ␍ 等，用于"显示不可见内容"）
    let symbol_candidates = fonts::system_paths(
        &["seguisym.ttf"],
        &[
            "/System/Library/Fonts/Apple Symbols.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        ],
    );
    static SYMBOLS: Slot = Slot::new();
    let symbols = shared(&SYMBOLS, || {
        symbol_candidates.iter().find_map(|path| {
            let data = fonts::face::read(path, 0)?;
            let font = ab_glyph::FontRef::try_from_slice_and_index(&data.font, data.index).ok()?;
            (ab_glyph::Font::glyph_id(&font, '␀').0 != 0).then_some(data)
        })
    });
    let symbols_ok = symbols.is_some();
    if let Some(data) = symbols {
        fonts
            .font_data
            .insert("symbols".to_owned(), std::sync::Arc::new(data));
        for family in [
            FontFamily::Proportional,
            FontFamily::Monospace,
            FontFamily::Name("brand".into()),
        ] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("symbols".to_owned());
        }
    }
    let _ = CONTROL_PICTURES.set(symbols_ok);
    // Digits and CJK units in one label must share one font's metrics;
    // the mixed proportional fallback makes "3 秒" look vertically misaligned.
    let mut cjk_text = Vec::new();
    if cjk_loaded {
        cjk_text.push("cjk".to_owned());
    }
    cjk_text.push("harmonyos".to_owned());
    if symbols_ok {
        cjk_text.push("symbols".to_owned());
    }
    fonts
        .families
        .insert(FontFamily::Name("cjktext".into()), cjk_text);

    // Markdown strong text needs a real bold face: egui 0.31 has no synthetic
    // weight, and the bundled HarmonyOS assets only contain Regular/Medium.
    // Keep brand/heading metrics unchanged and use a separate strong family.
    let mut bold = Vec::new();
    let bold_latin = fonts::system_paths(
        &["arialbd.ttf", "segoeuib.ttf"],
        &[
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation2/LiberationSans-Bold.ttf",
        ],
    );
    static BOLD_LATIN: Slot = Slot::new();
    if let Some(data) = shared(&BOLD_LATIN, || fonts::installed_bold(&bold_latin, false)) {
        fonts
            .font_data
            .insert("strong-latin".into(), std::sync::Arc::new(data));
        bold.push("strong-latin".into());
    }
    let bold_cjk = fonts::system_paths(
        &["msyhbd.ttc", "msyhbd.ttf", "Dengb.ttf", "msjhbd.ttc"],
        &[
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/PingFang.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
        ],
    );
    static BOLD_CJK: Slot = Slot::new();
    if let Some(data) = shared(&BOLD_CJK, || fonts::installed_bold(&bold_cjk, true)) {
        fonts
            .font_data
            .insert("strong-cjk".into(), std::sync::Arc::new(data));
        bold.push("strong-cjk".into());
    }
    bold.extend(
        fonts.families[&FontFamily::Name("brand".into())]
            .iter()
            .cloned(),
    );
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    fonts
}

/// 读取并校验一个系统字体文件：必须能被 ab_glyph 解析，且真的包含中文字形。
fn load_validated_cjk(path: &std::path::Path) -> Option<egui::FontData> {
    let mut data = fonts::face::read(path, 0)?;
    let font = ab_glyph::FontRef::try_from_slice_and_index(&data.font, data.index).ok()?;
    if ab_glyph::Font::glyph_id(&font, '中').0 == 0 {
        return None;
    }
    patch_cjk_line_gap(data.font.to_mut(), data.index);
    Some(data)
}

/// 将 sfnt/TTC 字体中 hhea 表的 lineGap 置 0。解析失败则原样返回（不影响使用）。
fn patch_cjk_line_gap(data: &mut [u8], index: u32) {
    let Some(base) = sfnt_base(data, index) else {
        return;
    };
    if base + 6 > data.len() {
        return;
    }
    let num_tables = u16::from_be_bytes([data[base + 4], data[base + 5]]) as usize;
    for i in 0..num_tables {
        let rec = base + 12 + i * 16;
        if rec + 16 > data.len() {
            return;
        }
        if &data[rec..rec + 4] == b"hhea" {
            let off =
                u32::from_be_bytes([data[rec + 8], data[rec + 9], data[rec + 10], data[rec + 11]])
                    as usize;
            if off + 10 <= data.len() {
                data[off + 8..off + 10].copy_from_slice(&[0, 0]);
            }
            return;
        }
    }
}

/// 返回 sfnt 或 TTC 中选定字面的表目录起始偏移。
fn sfnt_base(data: &[u8], index: u32) -> Option<usize> {
    if data.len() < 12 {
        return None;
    }
    if &data[0..4] == b"ttcf" {
        if index >= u32::from_be_bytes(data[8..12].try_into().ok()?) {
            return None;
        }
        let at = (index as usize).checked_mul(4)?.checked_add(12)?;
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
    } else {
        (index == 0).then_some(0)
    }
}

// ---------------------------------------------------------------------------
// 窗口几何持久化
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Default)]
struct WindowState {
    size: [f32; 2],
    pos: [f32; 2],
}

fn load_window_state(config: &config::Files) -> Option<WindowState> {
    serde_json::from_slice(&config.read(config::WINDOW).ok()?).ok()
}

// ---------------------------------------------------------------------------
// 状态
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct LiteTextApp {
    lang: Lang,
    #[serde(rename = "theme", skip_serializing)]
    legacy_theme: Option<Theme>,
    workspace_theme: workspace_theme::WorkspaceTheme,
    workspace_font_size: f32,
    text_spacing: typography::Spacing,
    #[serde(skip)]
    line_spacing: typography::LineSpacing,
    /// Last Markdown view chosen from the status bar. New Markdown documents
    /// open in this mode; it is persisted across app launches.
    #[serde(default)]
    markdown_mode: markdown::Mode,
    #[serde(skip)]
    markdown_remote_images: bool,
    /// Directory for untitled draft mirrors; `None` uses the app-data default.
    #[serde(default)]
    scratch_dir: Option<PathBuf>,
    #[serde(skip)]
    scratch: scratch::State,
    tab_mode: whitespace::TabMode,
    /// Pointer gesture that closes a normal tab; pinned tabs stay protected.
    tab_close_mode: TabCloseMode,
    /// Show document tabs in a vertical sidebar instead of the top bar.
    /// Legacy settings without this field keep the original horizontal layout.
    #[serde(default)]
    vertical_tabs: bool,
    #[serde(default)]
    multiline_tabs: bool,
    #[serde(default)]
    draft_first_line_titles: bool,
    /// Maximum retained undo steps; changes take effect only after confirmation.
    undo_limit: usize,
    #[serde(skip)]
    undo_limit_input: Option<String>,
    #[serde(skip)]
    undo_limit_error: Option<String>,
    /// Editor preview: hover-triggered, persistent, or completely disabled.
    #[serde(default, alias = "minimap_persistent")]
    minimap_mode: minimap::Mode,
    /// Restore the tabs of the previous session on launch. Disabling it opens a
    /// blank page and leaves the previous snapshot untouched.
    #[serde(default = "restore_session_default")]
    restore_session_on_startup: bool,
    /// Seconds of idle editing before a real file is written automatically;
    /// zero (the default) keeps manual saving only.
    #[serde(default)]
    auto_save_seconds: u32,
    #[serde(default)]
    history_settings: local_history::Settings,
    #[serde(skip)]
    local_history: local_history::State,
    #[serde(skip)]
    save_all: save_all::State,
    #[serde(skip)]
    json_view: json_view::State,
    #[serde(skip)]
    auto_save_state: std::collections::HashMap<u64, (u64, std::time::Instant)>,
    #[serde(skip)]
    auto_save_blocked: std::collections::HashSet<u64>,
    /// Optional visual feedback in source editors; legacy configurations stay off.
    #[serde(default)]
    typing_effects: bool,
    #[serde(default)]
    typing_feel: caret_motion::Feel,
    #[serde(skip)]
    scrolling: scroll_motion::Settings,
    #[serde(skip)]
    ui_motion: bool,
    #[serde(skip)]
    command_palette: command_palette::State,
    terminal: terminal::Settings,
    updates: updater::Settings,
    #[serde(skip)]
    diagnostics_settings: diagnostics::Settings,
    #[serde(skip)]
    diagnostics: diagnostics::State,
    #[serde(skip)]
    updater: updater::State,
    #[serde(skip)]
    preferences: preferences::State,
    #[serde(skip)]
    terminal_installed: Option<Vec<terminal::Installed>>,
    #[serde(skip)]
    terminal_pending: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    #[serde(skip)]
    workspace_theme_page: bool,
    #[serde(skip)]
    font_page: bool,
    #[serde(skip)]
    about_page: bool,
    #[serde(skip)]
    cache_center_page: bool,
    #[serde(skip)]
    cache_center: cache_center::State,
    #[serde(alias = "claude_fonts")]
    font_roles: fonts::Profile,
    #[serde(skip)]
    font_picker: fonts::Picker,
    #[serde(skip)]
    font_scan: crate::fonts::Scan,
    #[serde(skip)]
    font_previews: crate::fonts::Previews,
    shortcut_keys: shortcuts::Keymap,
    #[serde(skip)]
    shortcut_recording: Option<shortcuts::Action>,
    #[serde(skip)]
    shortcut_error: Option<String>,
    #[serde(skip)]
    shortcut_conflict: Option<(shortcuts::Action, shortcuts::Action)>,
    // HEX 视图偏好（hex_upper 改名以丢弃旧版本可能存错的小写默认值）
    #[serde(rename = "hex_case_upper")]
    hex_upper: bool,
    dim_zeros: bool,
    show_ascii: bool,
    show_invisible: bool,
    /// Data Inspector 面板宽度
    inspector_width: f32,
    /// 最近打开的文件（最多 10 条，最新的在前）
    recent_files: Vec<PathBuf>,
    /// 当前激活的文件 id
    active_id: Option<u64>,
    #[serde(skip)]
    applied: Option<Palette>,
    #[serde(skip)]
    show_settings: bool,
    #[serde(skip)]
    shortcuts_page: bool,
    #[serde(skip)]
    show_menu: bool,
    #[serde(skip)]
    menu_recent_open: bool,
    #[serde(skip)]
    menu_plugins_open: bool,
    #[serde(skip)]
    menu_whitespace_open: bool,
    #[serde(skip)]
    menu_conversion_open: bool,
    #[serde(skip)]
    show_curl_menu: bool,
    #[serde(skip)]
    recent_closed: recent_closed::State,
    #[serde(skip)]
    retired_tabs: Vec<u64>,
    #[serde(skip)]
    rename_draft: Option<rename_draft::Pending>,
    #[serde(skip)]
    text_diff: text_diff::State,
    #[serde(skip)]
    clipboard_diff: clipboard_diff::State,
    #[serde(skip)]
    on_top: bool,
    #[serde(skip)]
    text_processing: text_processing::State,
    #[serde(skip)]
    advanced_search: advanced_search::State,
    #[serde(skip)]
    folder_search: advanced_search::folder::State,
    #[serde(skip)]
    data_tools: data_tools::State,
    #[serde(skip)]
    table_workspace: Option<Box<data_tools::State>>,
    #[serde(skip)]
    navigation: navigation::History,
    #[serde(skip)]
    hex_search: hex_search::State,
    #[serde(skip)]
    external_diff: external_diff::State,
    #[cfg(test)]
    #[serde(skip)]
    new_window_requested: bool,
    #[serde(skip)]
    plugin_error: Option<String>,
    #[serde(skip)]
    focus_editor: Option<u64>,
    /// 选中的字节区间（含端点）
    #[serde(skip)]
    selection: Option<(usize, usize)>,
    /// 拖拽选择的起始锚点
    #[serde(skip)]
    drag_anchor: Option<usize>,
    /// Data Inspector 双击弹窗展示的完整内容
    #[serde(skip)]
    inspector_popup: Option<String>,
    /// 弹窗弹出位置（双击点）
    #[serde(skip)]
    popup_pos: Option<egui::Pos2>,
    /// 弹窗打开时刻（用于"点击外部关闭"的防误触）
    #[serde(skip)]
    popup_opened_at: Option<f64>,
    /// 当前拖动的标签及按下时的抓取位置。
    #[serde(skip)]
    tab_drag: Option<tab_drag::Drag>,
    #[serde(skip)]
    tab_transfer: tab_transfer::State,
    #[serde(skip)]
    reveal_tab: Option<u64>,
    /// 右侧工具栏实测宽度（上一帧），用于标签区自适应
    #[serde(skip)]
    right_controls_w: f32,
    /// 已打开的文件标签页（按打开顺序）
    #[serde(skip)]
    files: Vec<LoadedFile>,
    #[serde(skip)]
    next_file_id: u64,
    /// 最近一帧的窗口尺寸（外框），用于退出时持久化
    #[serde(skip)]
    window_size: Option<[f32; 2]>,
    /// 最近一帧的窗口位置（外框左上角）
    #[serde(skip)]
    window_pos: Option<[f32; 2]>,
    #[serde(skip)]
    last_recovery: Option<std::time::Instant>,
    #[serde(skip)]
    recovery_key: Option<RecoveryKey>,
    #[serde(skip)]
    recovery_stamp: Option<(u64, std::time::SystemTime)>,
    /// Content versions actually included in the last successful local recovery write.
    #[serde(skip)]
    recovery_versions: std::collections::HashMap<u64, (u64, u64)>,
    #[serde(skip)]
    io_error: Option<String>,
    #[serde(skip)]
    open_errors: Vec<file_actions::OpenError>,
    #[serde(skip)]
    background_io: background_io::State,
    #[serde(skip)]
    output_state: new_window::outputs::State,
    #[serde(skip)]
    pending_batch: Option<line_commands::PendingBatch>,
    #[serde(skip)]
    pending_search: Option<text_tools::background_search::PendingSearch>,
    #[serde(skip)]
    encoding_task: Option<encoding_ui::Task>,
    #[serde(skip)]
    reload_task: Option<reload::Task>,
    #[serde(skip)]
    save_failure: Option<file_actions::SaveFailure>,
    #[cfg(test)]
    #[serde(skip)]
    save_as_target_override: Option<Option<PathBuf>>,
    #[serde(skip)]
    pending_close: Option<TabAction>,
    #[serde(skip)]
    pending_window_close: bool,
    #[serde(skip)]
    window_close_ready: bool,
    #[serde(skip)]
    update_restarting: bool,
    #[serde(skip)]
    update_restore: Option<PathBuf>,
    #[serde(skip)]
    pending_save: Option<linkage::PendingSave>,
    #[serde(skip)]
    large_save: Option<large_save::Task>,
    #[serde(skip)]
    saves: large_save::Queue,
    #[serde(skip)]
    last_disk_check: Option<std::time::Instant>,
    #[serde(skip)]
    last_checked_tab: Option<u64>,
    #[serde(skip)]
    had_focus: bool,
    #[cfg(test)]
    #[serde(skip)]
    recovery_path_override: Option<PathBuf>,
}

impl Default for LiteTextApp {
    fn default() -> Self {
        Self {
            lang: Lang::default(),
            legacy_theme: None,
            workspace_theme: Default::default(),
            workspace_font_size: 14.0,
            text_spacing: Default::default(),
            line_spacing: Default::default(),
            markdown_mode: markdown::Mode::Source,
            markdown_remote_images: false,
            scratch_dir: None,
            scratch: scratch::State::default(),
            tab_mode: Default::default(),
            tab_close_mode: Default::default(),
            vertical_tabs: true,
            multiline_tabs: false,
            draft_first_line_titles: false,
            undo_limit: 50,
            undo_limit_input: None,
            undo_limit_error: None,
            minimap_mode: minimap::Mode::default(),
            restore_session_on_startup: true,
            auto_save_seconds: 0,
            history_settings: Default::default(),
            local_history: Default::default(),
            save_all: Default::default(),
            json_view: Default::default(),
            auto_save_state: Default::default(),
            auto_save_blocked: Default::default(),
            typing_effects: false,
            typing_feel: Default::default(),
            scrolling: Default::default(),
            ui_motion: ui_motion::default_enabled(),
            command_palette: Default::default(),
            terminal: Default::default(),
            updates: Default::default(),
            diagnostics_settings: Default::default(),
            diagnostics: Default::default(),
            updater: Default::default(),
            preferences: Default::default(),
            terminal_installed: None,
            terminal_pending: None,
            workspace_theme_page: false,
            font_page: false,
            about_page: false,
            cache_center_page: false,
            cache_center: cache_center::State::default(),
            font_roles: Default::default(),
            font_picker: Default::default(),
            font_scan: Default::default(),
            font_previews: Default::default(),
            shortcut_keys: Default::default(),
            shortcut_recording: None,
            shortcut_error: None,
            shortcut_conflict: None,
            hex_upper: true,
            dim_zeros: false,
            show_ascii: true,
            show_invisible: false,
            applied: None,
            show_settings: false,
            shortcuts_page: false,
            show_menu: false,
            menu_recent_open: false,
            menu_plugins_open: false,
            menu_whitespace_open: false,
            menu_conversion_open: false,
            show_curl_menu: false,
            recent_closed: Default::default(),
            retired_tabs: Vec::new(),
            rename_draft: None,
            text_diff: Default::default(),
            clipboard_diff: Default::default(),
            on_top: false,
            text_processing: Default::default(),
            advanced_search: Default::default(),
            folder_search: Default::default(),
            data_tools: Default::default(),
            table_workspace: None,
            navigation: Default::default(),
            hex_search: Default::default(),
            external_diff: Default::default(),
            #[cfg(test)]
            new_window_requested: false,
            plugin_error: None,
            focus_editor: None,
            selection: None,
            drag_anchor: None,
            inspector_popup: None,
            inspector_width: 190.0,
            recent_files: Vec::new(),
            active_id: None,
            popup_opened_at: None,
            tab_drag: None,
            tab_transfer: Default::default(),
            reveal_tab: None,
            right_controls_w: 105.0,
            popup_pos: None,
            files: Vec::new(),
            next_file_id: 0,
            window_size: None,
            window_pos: None,
            last_recovery: None,
            recovery_key: None,
            recovery_stamp: None,
            recovery_versions: Default::default(),
            io_error: None,
            open_errors: Vec::new(),
            background_io: Default::default(),
            output_state: Default::default(),
            pending_batch: None,
            pending_search: None,
            encoding_task: None,
            reload_task: None,
            save_failure: None,
            #[cfg(test)]
            save_as_target_override: None,
            pending_close: None,
            pending_window_close: false,
            window_close_ready: false,
            update_restarting: false,
            update_restore: None,
            pending_save: None,
            large_save: None,
            saves: Default::default(),
            last_disk_check: None,
            last_checked_tab: None,
            had_focus: false,
            #[cfg(test)]
            recovery_path_override: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct LoadedFile {
    #[serde(default)]
    pinned: bool,
    id: u64,
    path: PathBuf,
    name: String,
    // 内容不入持久化存储：恢复会话时从磁盘重读
    #[serde(skip)]
    bytes: bytes::Bytes,
    is_binary: bool,
    view: ViewMode,
    #[serde(default)]
    language_override: Option<String>,
    /// 所有可编辑文本的工作缓冲区。新建文件的 path 为空。
    #[serde(skip)]
    draft_text: Option<String>,
    #[serde(skip)]
    editor_state: editor::EditorState,
    #[serde(skip)]
    encoding: recovery::Encoding,
    /// 上次从原文件读取或成功保存的字节，用于修改判断和外部变更保护。
    #[serde(skip)]
    saved_bytes: bytes::Bytes,
    #[serde(skip)]
    character_count: usize,
    #[serde(skip)]
    saved_large_revision: Option<u64>,
    #[serde(skip)]
    bytes_dirty: bool,
    /// A failed encoding has no valid HEX preview; never substitute another encoding.
    #[serde(skip)]
    pub(crate) hex_preview_error: Option<String>,
    #[serde(skip)]
    content_revision: u64,
    #[serde(skip)]
    saved_encoding: recovery::Encoding,
    #[serde(skip)]
    source_path: Option<PathBuf>,
    #[serde(skip)]
    disk: linkage::DiskState,
    #[serde(default)]
    line_ending: line_endings::LineEnding,
    /// Markdown workspace mode. Text languages keep using the ordinary editor.
    #[serde(default)]
    markdown_mode: markdown::Mode,
    #[serde(skip)]
    markdown: markdown::State,
    /// Plain-text mirror for an untitled draft. This is never the user's file.
    #[serde(skip)]
    scratch_path: Option<PathBuf>,
    #[serde(skip)]
    mirror_proof: Option<scratch::Proof>,
    #[serde(skip)]
    saved_generation: u64,
}

impl LoadedFile {
    /// A fresh HEX view and the disk baseline share immutable storage. Edits
    /// replace the view, leaving all outstanding readers on the old version.
    fn shares_saved_bytes(&self) -> bool {
        std::ptr::eq::<[u8]>(self.bytes.as_ref(), self.saved_bytes.as_ref())
    }

    fn newline_counts(&self) -> line_endings::Counts {
        if self.editor_state.large.active && self.editor_state.large.indexed_len.is_some() {
            self.editor_state.large.newlines
        } else {
            self.draft_text
                .as_deref()
                .map_or(line_endings::Counts::default(), line_endings::Counts::of)
        }
    }

    fn activate_large(&mut self, ctx: &egui::Context) {
        if self.editor_state.large.active {
            return;
        }
        let text = self.draft_text.as_deref().expect("text document");
        let saved = self.saved_encoding.saved_text(&self.saved_bytes);
        self.saved_large_revision = self.editor_state.large.import_history(
            ctx,
            self.editor_key(),
            text,
            self.editor_state.cursor,
            saved.as_deref(),
        );
        self.editor_state.large.active = true;
        // The two editors have independent revision counters.
        self.editor_state.changes.revision = None;
        self.editor_state.large.set_encoding(text, self.encoding);
        // Transfer focus without changing the document cursor or selection.
        let key = self.editor_key();
        let old = egui::Id::new("draft_editor").with(key);
        if ctx.memory(|m| m.has_focus(old)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("large_editor").with(key)));
        }
    }
    /// Only for text freshly decoded from the saved bytes. Recovered edits
    /// must derive their comparison baseline from the original disk version.
    fn prepare_loaded_changes(&mut self) {
        let Some(text) = &self.draft_text else {
            return;
        };
        if self.path.as_os_str().is_empty() && self.source_path.is_none() {
            self.prepare_changes();
            return;
        }
        let large = &self.editor_state.large;
        let (baseline, revision) = if large.active {
            (large.line_fingerprints().to_vec(), large.revision)
        } else {
            (changes::lines(text), self.content_revision)
        };
        self.editor_state.changes = changes::Changes {
            marked: vec![false; baseline.len()],
            baseline: Some(baseline),
            revision: Some(revision),
        };
    }

    fn prepare_changes(&mut self) {
        if self.editor_state.changes.baseline.is_none()
            && (!self.path.as_os_str().is_empty() || self.source_path.is_some())
            && self.draft_text.is_some()
        {
            let text = self
                .saved_encoding
                .saved_text(&self.saved_bytes)
                .unwrap_or_else(|| recovery::Encoding::decode(&self.saved_bytes).1.into());
            self.editor_state.changes.baseline = Some(changes::lines(&text));
            self.editor_state.changes.revision = None;
        }
        if !self.editor_state.large.active
            && self.editor_state.changes.revision != Some(self.content_revision)
            && let Some(text) = &self.draft_text
        {
            let current = changes::lines(text);
            self.editor_state
                .changes
                .update(&current, self.content_revision);
        }
    }

    fn sync_draft(&mut self) {
        if let Some(text) = &self.draft_text {
            match self.encoding.encode(text) {
                Ok(bytes) => {
                    self.bytes = bytes.into();
                    self.hex_preview_error = None;
                }
                Err(error) => {
                    self.bytes = Default::default();
                    self.hex_preview_error = Some(error.to_string());
                }
            }
            self.character_count = text.chars().count();
            if self.editor_state.large.active {
                let tools = self.editor_state.tools.clone();
                self.editor_state = editor::EditorState::default();
                self.editor_state.tools = tools;
            } else {
                self.editor_state.invalidate();
                self.editor_state
                    .large
                    .set_encoding(text, recovery::Encoding::Utf8);
            }
            self.saved_large_revision = None;
            self.bytes_dirty = false;
            self.content_revision += 1;
        }
        self.prepare_changes();
    }

    fn is_modified(&self) -> bool {
        self.draft_text.is_some()
            && (self.path.as_os_str().is_empty()
                || self.disk.retained
                || self.disk.reload_error.is_some()
                || matches!(
                    self.disk.pending,
                    Some(linkage::External::Missing | linkage::External::Unreadable(_))
                )
                || self.encoding != self.saved_encoding
                || (!self.editor_state.large.active && self.hex_preview_error.is_some())
                || if self.editor_state.large.active {
                    self.saved_large_revision != Some(self.editor_state.large.revision)
                } else {
                    !self.shares_saved_bytes() && self.bytes != self.saved_bytes
                })
    }

    /// User-visible unsaved changes, shared by tab tinting and close prompts.
    /// Empty scratch tabs still need recovery, but have no user content to lose.
    /// A detached file is not a scratch tab: clearing it is an unsaved change.
    fn has_unsaved_changes(&self) -> bool {
        let empty_scratch = self.path.as_os_str().is_empty()
            && self.source_path.is_none()
            && self.draft_text.as_ref().is_some_and(|text| text.is_empty());
        !empty_scratch && self.is_modified()
    }

    fn byte_len(&self) -> usize {
        if self.hex_preview_error.is_some() {
            // Buffer accounting still needs a size for recovery/performance limits.
            // This is not a preview or an assertion about the encoded output size.
            return self.draft_text.as_ref().map_or(0, String::len);
        }
        if !self.bytes_dirty {
            return self.bytes.len();
        }
        let text = self.draft_text.as_ref().expect("text buffer");
        match self.encoding {
            recovery::Encoding::Utf16Le | recovery::Encoding::Utf16Be => {
                2 + self.editor_state.large.utf16_units * 2
            }
            recovery::Encoding::Utf8Bom => 3 + text.len(),
            encoding if encoding.is_legacy() && self.editor_state.large.legacy_invalid == 0 => {
                self.editor_state.large.legacy_bytes
            }
            _ => text.len(),
        }
    }

    fn ensure_bytes(&mut self) {
        if self.bytes_dirty {
            let text = self.draft_text.as_ref().expect("text buffer");
            match self.encoding.encode(text) {
                Ok(bytes) => {
                    self.bytes = bytes.into();
                    self.hex_preview_error = None;
                }
                Err(error) => {
                    self.bytes = Default::default();
                    self.hex_preview_error = Some(error.to_string());
                }
            }
            self.bytes_dirty = false;
        }
    }

    fn line_count(&self) -> usize {
        if self.editor_state.large.active {
            self.editor_state.large.line_count()
        } else if let Some(text) = &self.draft_text {
            text.bytes().filter(|&b| b == b'\n').count() + 1
        } else {
            0
        }
    }

    #[cfg(test)]
    fn change_encoding(&mut self, encoding: recovery::Encoding) -> std::io::Result<()> {
        if encoding == self.encoding {
            return Ok(());
        }
        let text = self
            .draft_text
            .as_ref()
            .ok_or_else(|| std::io::Error::other("Binary files have no text encoding"))?;
        if self.encoding == recovery::Encoding::Lossy {
            return Err(std::io::Error::other(
                "The source encoding is unknown or contains decoding errors; refusing to convert replacement characters",
            ));
        }
        // Validate before touching any buffer, history, baseline or recovery metadata.
        let bytes = encoding.encode(text)?;
        if !self.editor_state.large.active && self.saved_large_revision.is_none() {
            self.saved_large_revision = (!self.is_modified()).then_some(0);
        }
        self.editor_state.large.set_encoding(text, encoding);
        self.encoding = encoding;
        self.bytes = bytes.into();
        self.bytes_dirty = false;
        self.hex_preview_error = None;
        self.content_revision += 1;
        Ok(())
    }
}

#[derive(PartialEq, Clone, Copy, Serialize, Deserialize)]
enum ViewMode {
    Text,
    Hex,
}

/// 标签页右键菜单动作。
enum TabAction {
    Editing(u64, editing::Command, egui::Context),
    Split(u64, Option<split::Direction>, egui::Context),
    Close(u64),
    CloseOthers(u64),
    CloseLeft(u64),
    CloseRight(u64),
    OpenFolder(u64),
    Reload(u64),
    Pin(u64),
    Rename(u64),
}

enum MenuAction {
    Open,
    SaveAs,
    SaveAll,
    LocalHistory,
    ExportHtml,
    NewWindow,
    ReopenClosed,
    TextProcessing,
    CompareText,
    Recent(PathBuf),
    Settings,
    FormatJson,
    FormatSql,
    Whitespace(whitespace::Action),
    Conversion(text_conversion::Action),
    WebTool(web_tools::Action),
    CurlMenu,
}

type RecoveryKey = (
    Option<u64>,
    Vec<(
        u64,
        PathBuf,
        String,
        ViewMode,
        u64,
        u64,
        Option<String>,
        bool,
        Option<PathBuf>,
        markdown::Mode,
        Option<scratch::Proof>,
    )>,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecoveryIndicator {
    Idle,
    Pending,
    BackedUp,
}

impl RecoveryIndicator {
    fn color(self, pal: &Palette) -> Color32 {
        match self {
            Self::Idle => pal.text_faint.gamma_multiply(0.45),
            Self::Pending => pal.recovery_pending,
            Self::BackedUp => pal.recovery_backed_up,
        }
    }
}

impl LiteTextApp {
    fn recovery_indicator(&self, file: &LoadedFile) -> RecoveryIndicator {
        // Untitled buffers need recovery even before their first edit, but their
        // empty initial state should not look like an unsaved user change.
        let untouched_blank = file.path.as_os_str().is_empty()
            && file.source_path.is_none()
            && file.draft_text.as_deref() == Some("")
            && file.encoding == file.saved_encoding;
        if !file.is_modified() || untouched_blank {
            RecoveryIndicator::Idle
        } else if !self.restore_session_on_startup {
            if self.has_current_draft(file) {
                RecoveryIndicator::BackedUp
            } else {
                RecoveryIndicator::Pending
            }
        } else if self.recovery_versions.get(&file.id)
            == Some(&(file.content_revision, file.editor_state.large.revision))
        {
            RecoveryIndicator::BackedUp
        } else {
            RecoveryIndicator::Pending
        }
    }

    /// Opening an extra file must not rewrite the modes of tabs already open.
    #[cfg(test)]
    fn apply_markdown_default_to_last(&mut self) {
        if let Some(file) = self.files.last_mut()
            && markdown::is_markdown(file)
        {
            file.markdown_mode = self.markdown_mode;
        }
    }

    fn remember_recovered_versions(&mut self) {
        self.scratch.remember_session(&self.files);
        self.recovery_versions = self
            .files
            .iter()
            .map(|file| {
                (
                    file.id,
                    (file.content_revision, file.editor_state.large.revision),
                )
            })
            .collect();
    }

    fn write_recovery(&mut self) -> std::io::Result<()> {
        self.finish_restore();
        if new_window::finished() {
            return Ok(());
        }
        // Draft mirrors are authoritative for untitled tabs; flush them before
        // the session snapshot so a crash right after this write loses nothing.
        self.scratch_flush(None, true);
        self.publish_open_paths();
        // Background workers only stage private temporary files. They can never
        // publish an older snapshot after this synchronous lifecycle barrier.
        self.invalidate_recovery_worker();
        if self.scratch_stale() {
            self.recovery_versions.clear();
            self.recovery_key = None;
            return Err(std::io::Error::other(tr(self.lang).scratch_write_failed));
        }
        // With startup restore disabled, keep the previous snapshot intact so
        // re-enabling the setting resumes where the user left off. Draft
        // mirrors were already flushed above and remain authoritative.
        if !self.restore_session_on_startup {
            if self.files.iter().any(|f| {
                f.path.as_os_str().is_empty()
                    && f.has_unsaved_changes()
                    && !self.has_current_draft(f)
            }) {
                return Err(std::io::Error::other(tr(self.lang).scratch_write_failed));
            }
            return Ok(());
        }
        let path = self
            .recovery_path()
            .ok_or_else(|| std::io::Error::other("Application storage directory unavailable"))?;
        let key = self.recovery_version_key();
        let stamp = |path: &std::path::Path| {
            std::fs::metadata(path)
                .ok()
                .and_then(|m| m.modified().ok().map(|t| (m.len(), t)))
        };
        let external_change = stamp(&path) != self.recovery_stamp;
        if self.recovery_key.as_ref() != Some(&key) || external_change {
            // Never show green for a failed write (including a damaged/deleted record).
            self.recovery_versions.clear();
            let validate = self.recovery_key.is_none() || external_change;
            self.recovery_key = None;
            recovery::store_workspace(
                &path,
                &self.files,
                self.active_id,
                validate,
                &self.scratch.deferred,
            )?;
            self.scratch_snapshot_committed();
            self.recovery_key = Some(key);
            self.recovery_stamp = stamp(&path);
            self.remember_recovered_versions();
        } else if !self.scratch.imports.is_empty() {
            // A second window or a busy directory may have deferred migration
            // after this exact snapshot was successfully written.
            self.scratch_snapshot_committed();
        }
        self.last_recovery = Some(std::time::Instant::now());
        Ok(())
    }

    fn export_markdown_html(&mut self) {
        let Some(file) = self.active() else { return };
        let Some(text) = file.draft_text.as_deref() else {
            return;
        };
        let title = file.name.clone();
        let mut dialog = rfd::FileDialog::new().add_filter("HTML", &["html", "htm"]);
        let stem = std::path::Path::new(&file.name)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "export".into());
        dialog = dialog.set_file_name(format!("{stem}.html"));
        if !file.path.as_os_str().is_empty()
            && let Some(parent) = file.path.parent()
        {
            dialog = dialog.set_directory(parent);
        }
        let Some(target) = dialog.save_file() else {
            return;
        };
        match advanced_search::export(self, &target, &markdown_export::to_html(text, &title)) {
            Ok(()) => {
                self.io_error = None;
            }
            Err(error) => self.io_error = Some(format!("{}: {error}", tr(self.lang).save_failed)),
        }
    }

    fn recovery_path(&self) -> Option<PathBuf> {
        #[cfg(test)]
        {
            self.recovery_path_override.clone()
        }
        #[cfg(not(test))]
        {
            recovery::session_path()
        }
    }

    fn backup_or_report(&mut self) -> bool {
        match self.write_recovery() {
            Ok(()) => true,
            Err(error) => {
                self.diagnostic_event(
                    "ERROR",
                    "recovery",
                    &format!(
                        "Recovery write failed: kind={:?}; os_code={:?}",
                        error.kind(),
                        error.raw_os_error()
                    ),
                );
                self.io_error = Some(format!("{}: {error}", tr(self.lang).recovery_failed));
                // Avoid retrying a failed write every frame.
                self.last_recovery = Some(std::time::Instant::now());
                false
            }
        }
    }

    fn reject_locked_save(&mut self, id: u64) -> bool {
        let Some(file) = self.files.iter().find(|f| f.id == id) else {
            return false;
        };
        let zh = self.lang == Lang::ZhCn;
        let message = match (
            file.disk.unavailable.is_some(),
            file.editor_state.read_only,
            zh,
        ) {
            (true, _, true) => "文件暂不可用，请先重新加载。",
            (true, _, false) => "File unavailable. Reload it before saving.",
            (_, true, true) => "请先取消只读模式再保存",
            (_, true, false) => "Turn off read-only mode before saving",
            _ => return false,
        };
        self.io_error = Some(format!("{}: {message}", file.name));
        true
    }

    fn save_file(&mut self, id: u64) -> bool {
        if self.reject_locked_save(id) {
            return false;
        }
        if self.queue_repeat_save(id) {
            return false;
        }
        if let Some(file) = self
            .files
            .iter()
            .find(|f| f.id == id && large_save::needed(f))
            && !file.path.as_os_str().is_empty()
        {
            return self.request_save_to(id, file.path.clone());
        }
        if let Some(file) = self.files.iter_mut().find(|f| f.id == id) {
            linkage::check(file, true);
            if file.disk.pending.is_some() {
                file.disk.notice_dismissed = false;
                // Text saves must reach the checked overwrite confirmation.
                // Keeping a working copy is not itself permission to overwrite.
                if file.draft_text.is_none() {
                    return false;
                }
            }
        }
        let Some(file) = self.files.iter().find(|f| f.id == id) else {
            return false;
        };
        if file.draft_text.is_none() {
            return true;
        }
        let target = if file.path.as_os_str().is_empty() {
            let Some(path) = self.choose_save_target(id) else {
                return false;
            };
            path
        } else {
            file.path.clone()
        };
        self.request_save_to(id, target)
    }

    fn commit_save(&mut self, id: u64, target: &std::path::Path, expected: Option<&[u8]>) -> bool {
        self.commit_save_with_intent(id, target, expected, false)
    }

    fn commit_save_with_intent(
        &mut self,
        id: u64,
        target: &std::path::Path,
        expected: Option<&[u8]>,
        idle: bool,
    ) -> bool {
        if self.reject_locked_save(id) {
            return false;
        }
        if self.output_blocked(target, Some(id), idle) {
            if idle {
                return false;
            }
            self.report_save_failure(
                id,
                target.to_path_buf(),
                std::io::Error::new(std::io::ErrorKind::AlreadyExists, tr(self.lang).target_open),
            );
            return false;
        }
        if self.start_large_save(id, target, large_save::Intent::Commit(expected)) {
            return false;
        }
        let Some(file) = self.files.iter_mut().find(|f| f.id == id) else {
            return false;
        };
        let capture =
            local_history::Capture::before(&self.history_settings, file, target, expected);
        match recovery::save_document_checked(file, target, expected) {
            Ok(()) => {
                self.after_save(id, capture);
                true
            }
            Err(error) => {
                linkage::check(file, true);
                self.report_save_failure(id, target.to_path_buf(), error);
                false
            }
        }
    }

    fn after_save(&mut self, id: u64, capture: Option<local_history::Capture>) {
        self.auto_save_blocked.remove(&id);
        if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
            file.disk.auto_save_blocked = false;
        }
        let Some(file) = self.files.iter().find(|file| file.id == id) else {
            return;
        };
        if self
            .save_failure
            .as_ref()
            .is_some_and(|failure| failure.document_id() == id)
        {
            self.save_failure = None;
            self.io_error = None;
        }
        let path = file.path.clone();
        if let Some(capture) = capture {
            self.local_history
                .record(self.history_root(), &self.history_settings, file, capture);
        }
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path.clone());
        self.recent_files.truncate(10);
        if file.has_unsaved_changes() {
            // A newer revision still needs its own recovery copy. Keep the old
            // mirror until a replacement has been written and committed.
            self.invalidate_recovery_worker();
            self.last_recovery = None;
            self.publish_open_paths();
        } else {
            self.retire_mirror_after_save(id, file.scratch_path.clone(), &path);
            self.backup_or_report();
        }
    }

    fn closing_ids(&self, action: &TabAction) -> Vec<u64> {
        let target = match action {
            TabAction::Close(id)
            | TabAction::CloseOthers(id)
            | TabAction::CloseLeft(id)
            | TabAction::CloseRight(id) => *id,
            TabAction::Editing(..)
            | TabAction::Split(..)
            | TabAction::OpenFolder(_)
            | TabAction::Reload(_)
            | TabAction::Pin(_)
            | TabAction::Rename(_) => return Vec::new(),
        };
        let Some(pos) = self.files.iter().position(|f| f.id == target) else {
            return Vec::new();
        };
        self.files
            .iter()
            .enumerate()
            .filter(|(i, f)| {
                !f.pinned
                    && match action {
                        TabAction::Close(_) => f.id == target,
                        TabAction::CloseOthers(_) => f.id != target,
                        TabAction::CloseLeft(_) => *i < pos,
                        TabAction::CloseRight(_) => *i > pos,
                        TabAction::Editing(..)
                        | TabAction::Split(..)
                        | TabAction::OpenFolder(_)
                        | TabAction::Reload(_)
                        | TabAction::Pin(_)
                        | TabAction::Rename(_) => false,
                    }
            })
            .map(|(_, f)| f.id)
            .collect()
    }

    fn apply_tab_action(&mut self, action: TabAction) {
        match action {
            TabAction::Editing(id, cmd, ctx) => return self.editing_command(&ctx, id, cmd),
            TabAction::Split(id, direction, ctx) => {
                if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
                    file.set_split(&ctx, direction);
                    if self.active_id == Some(id) {
                        self.focus_editor = Some(id);
                    }
                    ctx.request_repaint();
                }
            }
            TabAction::Pin(id) => {
                self.toggle_pin(id);
                self.backup_or_report();
                return;
            }
            TabAction::Rename(id) => {
                self.request_rename_draft(id);
                return;
            }
            TabAction::Reload(id) => {
                self.request_reload(id, false);
                return;
            }
            TabAction::Close(id) => self.close_tab(id),
            TabAction::CloseOthers(id) => self.close_others(id),
            TabAction::CloseLeft(id) => self.close_left(id),
            TabAction::CloseRight(id) => self.close_right(id),
            TabAction::OpenFolder(id) => {
                if let Some(file) = self.files.iter().find(|f| f.id == id)
                    && let Err(error) = open_file_folder(&file.path)
                {
                    self.io_error = Some(format!("{}: {error}", tr(self.lang).open_folder));
                }
                return;
            }
        }
        self.backup_or_report();
    }

    fn request_tab_action(&mut self, action: TabAction) {
        let ids = self.closing_ids(&action);
        if self
            .files
            .iter()
            .any(|f| ids.contains(&f.id) && f.has_unsaved_changes())
        {
            self.pending_close = Some(action);
        } else {
            self.apply_tab_action(action);
        }
    }

    fn close_summary(&self, ui: &mut egui::Ui, ids: &[u64]) {
        ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
        ui.set_max_width((ui.ctx().screen_rect().width() - 52.0).clamp(260.0, 520.0));
        ui.label(tr(self.lang).close_unsaved);
        ui.strong(if self.lang == Lang::ZhCn {
            format!("未保存的文档（{}）", ids.len())
        } else {
            format!("Unsaved documents ({})", ids.len())
        });
        egui::ScrollArea::vertical()
            .max_height((ui.ctx().screen_rect().height() * 0.4).min(260.0))
            .show(ui, |ui| {
                for file in self.files.iter().filter(|file| ids.contains(&file.id)) {
                    let label = if file.path.as_os_str().is_empty() {
                        file.name.clone()
                    } else {
                        file.path.to_string_lossy().into_owned()
                    };
                    ui.add(egui::Label::new(label).wrap());
                }
            });
    }

    fn file_dialogs(&mut self, ctx: &egui::Context) {
        let t = tr(self.lang);
        if self.pending_save.is_none() && self.large_save.is_none() {
            self.external_file_notifications(ctx);
        }
        self.overwrite_dialog(ctx);
        self.resume_close_saves(ctx);
        if self.pending_close.is_some()
            && self.large_save.is_none()
            && self.pending_save.is_none()
            && self.save_failure.is_none()
            && !self.reload_blocks_ui()
        {
            let mut choice = 0;
            let ids = self.closing_ids(self.pending_close.as_ref().unwrap());
            let dirty: Vec<_> = self
                .files
                .iter()
                .filter(|f| ids.contains(&f.id) && f.has_unsaved_changes())
                .map(|f| f.id)
                .collect();
            egui::Window::new(t.save)
                .id(egui::Id::new("unsaved_close"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    self.close_summary(ui, &dirty);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t.save_and_close).clicked() {
                            choice = 1;
                        }
                        let pal = self.workspace_theme.palette(ctx.system_theme());
                        if ui
                            .button(RichText::new(t.discard).color(pal.danger))
                            .clicked()
                        {
                            choice = 2;
                        }
                        if ui.button(t.cancel).clicked() {
                            choice = 3;
                        }
                    });
                });
            if choice != 0 {
                let action = self.pending_close.take().unwrap();
                if choice == 1 {
                    if self.save_before_close(&dirty) {
                        self.apply_tab_action(action);
                    } else {
                        self.pending_close = Some(action);
                    }
                } else if choice == 2 {
                    self.apply_tab_action(action);
                }
            }
        }
        if self.save_failure.is_none()
            && let Some(error) = self.io_error.clone()
        {
            egui::Window::new(t.file_error)
                .id(egui::Id::new("io_error"))
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(error);
                    if ui.button(t.done).clicked() {
                        self.io_error = None;
                    }
                });
        }
        self.open_error_dialog(ctx);
        self.save_failure_dialog(ctx);
        self.window_close_dialog(ctx);
    }

    fn new_document(&mut self) {
        let id = self.next_file_id;
        self.next_file_id += 1;
        // Widget identity remains monotonic; display numbers also reserve
        // cached drafts belonging to restoring or other windows.
        let number = self.next_untitled_number();
        let mut file = LoadedFile {
            pinned: false,
            id,
            path: PathBuf::new(),
            name: format!("{} {}", tr(self.lang).untitled, number),
            bytes: Default::default(),
            is_binary: false,
            view: ViewMode::Text,
            language_override: None,
            draft_text: Some(String::new()),
            editor_state: editor::EditorState::default(),
            encoding: recovery::Encoding::default(),
            saved_bytes: Default::default(),
            character_count: 0,
            saved_large_revision: None,
            bytes_dirty: false,
            hex_preview_error: None,
            content_revision: 0,
            saved_encoding: recovery::Encoding::default(),
            source_path: None,
            disk: linkage::DiskState::default(),
            line_ending: line_endings::LineEnding::default(),
            markdown_mode: markdown::Mode::Source,
            markdown: markdown::State::default(),
            scratch_path: None,
            mirror_proof: None,
            saved_generation: 0,
        };
        file.sync_draft();
        self.files.push(file);
        self.active_id = Some(id);
        self.selection = None;
        self.drag_anchor = None;
        self.inspector_popup = None;
        self.focus_editor = Some(id);
    }

    /// 打开文件（多选）：已存在的只激活，其余追加为新标签并激活。
    pub(crate) fn open_paths(&mut self, paths: Vec<PathBuf>) {
        #[cfg(not(test))]
        {
            self.queue_open(paths);
        }
        #[cfg(test)]
        self.open_paths_now(paths);
    }

    #[cfg(test)]
    fn open_paths_now(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            if let Some(existing) = self.files.iter().find(|f| {
                f.path == path
                    || f.scratch_path
                        .as_deref()
                        .is_some_and(|scratch| linkage::resolved(scratch) == path)
            }) {
                self.active_id = Some(existing.id);
            } else {
                let bytes = match std::fs::read(&path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        self.open_errors.push(file_actions::OpenError {
                            path,
                            reason: error.to_string(),
                        });
                        continue;
                    }
                };
                let is_binary = detect_binary(&bytes);
                let (encoding, text) = if is_binary {
                    (recovery::Encoding::default(), String::new())
                } else {
                    recovery::Encoding::decode(&bytes)
                };
                let id = self.next_file_id;
                self.next_file_id += 1;
                let character_count = text.chars().count();
                let line_ending =
                    line_endings::Counts::of(&text).preferred(line_endings::LineEnding::default());
                let bytes = bytes::Bytes::from(bytes);
                self.files.push(LoadedFile {
                    pinned: false,
                    id,
                    path: path.clone(),
                    name: path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    saved_bytes: bytes.clone(),
                    bytes,
                    is_binary,
                    view: if is_binary {
                        ViewMode::Hex
                    } else {
                        ViewMode::Text
                    },
                    language_override: None,
                    draft_text: (!is_binary).then_some(text),
                    editor_state: editor::EditorState::default(),
                    encoding,
                    character_count,
                    saved_large_revision: None,
                    bytes_dirty: false,
                    hex_preview_error: None,
                    content_revision: 0,
                    saved_encoding: encoding,
                    source_path: None,
                    disk: linkage::DiskState::default(),
                    line_ending,
                    markdown_mode: markdown::Mode::Source,
                    markdown: markdown::State::default(),
                    scratch_path: None,
                    mirror_proof: None,
                    saved_generation: 0,
                });
                self.apply_markdown_default_to_last();
                self.active_id = Some(id);
                self.selection = None;
                self.drag_anchor = None;
                self.inspector_popup = None;
            }
            // 最近打开：去重置顶，最多 10 条
            self.recent_files.retain(|p| p != &path);
            self.recent_files.insert(0, path.clone());
            self.recent_files.truncate(10);
        }
    }

    // An update keeps its window ID, including on rollback. Ordinary launches
    // use a fresh ID and never consume another window's handoff.
    fn update_snapshot_path(&self) -> Option<PathBuf> {
        Some(self.recovery_path()?.with_file_name("update-session.json"))
    }

    fn backup_for_update(&mut self) -> std::io::Result<()> {
        if self.saves_busy() {
            return Err(std::io::Error::other("Save in progress"));
        }
        if self.restore_session_on_startup {
            self.write_recovery()?;
            // A failed installation may have left an earlier handoff behind.
            // Preserve it for inspection instead of preferring it to a newer session.
            if let Some(path) = self.update_snapshot_path().filter(|path| path.is_file()) {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                std::fs::rename(
                    &path,
                    path.with_file_name(format!("unresolved-update-{stamp}.json")),
                )?;
            }
            return Ok(());
        }
        self.finish_restore();
        self.invalidate_recovery_worker();
        self.scratch_flush(None, true);
        let path = self
            .update_snapshot_path()
            .ok_or_else(|| std::io::Error::other("No recovery directory"))?;
        recovery::store_handoff(&path, &self.files, self.active_id)
    }

    #[cfg(test)]
    fn restore_session(&mut self) {
        self.restore_session_with_wake(None);
    }

    fn restore_session_with_wake(&mut self, wake: Option<egui::Context>) {
        if let Some(path) = self.update_snapshot_path().filter(|p| p.is_file()) {
            self.updater.restored_snapshot = linkage::ReadStamp::path(&path)
                .ok()
                .map(|stamp| (path.clone(), stamp));
            self.update_restore = Some(path.clone());
            self.start_restore_with_wake(path, None, wake);
            #[cfg(test)]
            self.finish_restore();
            return;
        }
        if !self.restore_session_on_startup {
            // Explicit files from the command line still open; only the
            // automatic snapshot is skipped, and it stays on disk untouched.
            if self.files.is_empty() {
                self.new_document();
            }
            return;
        }
        #[cfg(not(test))]
        let source = new_window::restore_path();
        #[cfg(test)]
        let source = self.recovery_path_override.clone();
        if let Some(path) = source {
            self.start_restore_with_wake(path, self.scratch_root(), wake);
            #[cfg(test)]
            {
                self.finish_restore();
                self.recent_files.retain(|p| p.exists());
            }
            return;
        }
        self.open_scratch_files();
        self.scratch_maintenance();
        self.next_file_id = self.files.iter().map(|f| f.id).max().unwrap_or(0) + 1;
        self.recent_files.retain(|p| p.exists());
        if !self.files.iter().any(|f| Some(f.id) == self.active_id) {
            self.active_id = self.files.first().map(|f| f.id);
        }
        self.last_recovery = Some(std::time::Instant::now());
    }

    fn open_dialog(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            self.open_paths(paths);
        }
    }

    fn active(&self) -> Option<&LoadedFile> {
        self.files.iter().find(|f| Some(f.id) == self.active_id)
    }

    fn active_mut(&mut self) -> Option<&mut LoadedFile> {
        self.files.iter_mut().find(|f| Some(f.id) == self.active_id)
    }

    /// 若激活的文件已不存在，回退到 fallback 并清空临时状态。
    fn ensure_active_exists(&mut self, fallback: u64) {
        let exists = self
            .active_id
            .is_some_and(|a| self.files.iter().any(|f| f.id == a));
        if !exists {
            self.active_id = Some(fallback);
            self.selection = None;
            self.drag_anchor = None;
            self.inspector_popup = None;
        }
    }

    fn close_tab(&mut self, id: u64) {
        if let Some(pos) = self.files.iter().position(|f| f.id == id && !f.pinned) {
            let file = self.files.remove(pos);
            self.remember_closed(&file);
            self.retire_file(file);
            if self.active_id == Some(id) {
                // 优先激活右侧邻位，否则最后一个（左侧）
                self.active_id = self
                    .files
                    .get(pos)
                    .or_else(|| self.files.last())
                    .map(|f| f.id);
            }
            self.selection = None;
            self.drag_anchor = None;
            self.inspector_popup = None;
        }
    }

    fn close_others(&mut self, id: u64) {
        let mut kept = Vec::with_capacity(self.files.len());
        for file in std::mem::take(&mut self.files) {
            if file.id == id || file.pinned {
                kept.push(file);
            } else {
                self.remember_closed(&file);
                self.retire_file(file);
            }
        }
        self.files = kept;
        self.active_id = Some(id);
        self.selection = None;
        self.drag_anchor = None;
        self.inspector_popup = None;
    }

    fn close_left(&mut self, id: u64) {
        if let Some(pos) = self.files.iter().position(|f| f.id == id) {
            let mut kept = Vec::with_capacity(self.files.len());
            for (index, file) in std::mem::take(&mut self.files).into_iter().enumerate() {
                if index >= pos || file.id == id || file.pinned {
                    kept.push(file);
                } else {
                    self.remember_closed(&file);
                    self.retire_file(file);
                }
            }
            self.files = kept;
            self.ensure_active_exists(id);
        }
    }

    fn close_right(&mut self, id: u64) {
        if let Some(pos) = self.files.iter().position(|f| f.id == id) {
            let mut kept = Vec::with_capacity(self.files.len());
            for (index, file) in std::mem::take(&mut self.files).into_iter().enumerate() {
                if index <= pos || file.id == id || file.pinned {
                    kept.push(file);
                } else {
                    self.remember_closed(&file);
                    self.retire_file(file);
                }
            }
            self.files = kept;
            self.ensure_active_exists(id);
        }
    }

    /// 标签标题：存在同名文件时用左起第一个不同的目录组件消歧（如 a/../d.txt）。
    fn tab_title(&self, id: u64) -> String {
        let Some(file) = self.files.iter().find(|f| f.id == id) else {
            return String::new();
        };
        let title = self.document_title(file);
        if file.disk.unavailable.is_some() {
            format!("! {title}")
        } else {
            title
        }
    }

    fn document_title(&self, file: &LoadedFile) -> String {
        if let Some(title) = self.draft_display_title(file) {
            return title;
        }
        let name = &file.name;
        if file.source_path.is_some() {
            return format!("{} · {}", name, tr(self.lang).temporary_copy);
        }
        let same_name_count = self.files.iter().filter(|f| f.name == *name).count();
        if same_name_count <= 1 {
            return name.clone();
        }
        let comps = |f: &LoadedFile| -> Vec<String> {
            f.path
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        };
        if let Some(other) = self
            .files
            .iter()
            .find(|f| f.name == *name && f.id != file.id)
        {
            let a = comps(file);
            let b = comps(other);
            let dirs = a.len().saturating_sub(1).min(b.len().saturating_sub(1));
            for i in 0..dirs {
                if a[i] != b[i] {
                    return format!("{}/../{name}", a[i]);
                }
            }
        }
        // 深层路径才不同：退回用直接父目录名
        let parent = file
            .path
            .parent()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if parent.is_empty() {
            name.clone()
        } else {
            format!("{parent}/../{name}")
        }
    }
}

// ---------------------------------------------------------------------------
// 文件检测
// ---------------------------------------------------------------------------

/// 启发式判断是否为二进制文件：开头 8KB 内出现 NUL 字节即视为二进制。
fn detect_binary(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    let sample = &bytes[..bytes.len().min(BINARY_SAMPLE_SIZE)];
    sample.contains(&0)
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

const TAB_GAP: f32 = 8.0;
const TAB_TITLE_PADDING: f32 = 12.0;

/// 标签宽度：扣除间距后均分，上限 160px、下限 90px（超出则横向滚动）。
fn tab_width_for(file_count: usize, area_w: f32) -> f32 {
    let n = file_count.max(1) as f32;
    ((area_w - (n - 1.0) * TAB_GAP) / n).clamp(90.0, 160.0)
}

/// 指针所在的目标槽位（0..=others_len），超出部分收拢到边界。
fn tab_slot_for_pointer(pointer_x: f32, origin_x: f32, tab_step: f32, others_len: usize) -> usize {
    (((pointer_x - origin_x) / tab_step).floor() as isize).clamp(0, others_len as isize) as usize
}

/// 非拖拽标签的槽位 x 坐标：在预览落点腾出一个槽位。
fn layout_tab_xs(others_len: usize, origin_x: f32, tab_step: f32, gap_x: Option<f32>) -> Vec<f32> {
    let mut xs = Vec::with_capacity(others_len);
    let mut x = origin_x;
    let mut gap_drawn = false;
    for _ in 0..others_len {
        if let Some(gx) = gap_x
            && !gap_drawn
            && x + tab_step * 0.5 > gx
        {
            x += tab_step;
            gap_drawn = true;
        }
        xs.push(x);
        x += tab_step;
    }
    xs
}

/// 超宽标题保留开头，按实际排版宽度在末尾追加三个点。
fn elide_tab_title(title: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(title) <= max_width {
        return title.to_owned();
    }
    if measure("...") > max_width {
        return String::new();
    }
    let starts: Vec<usize> = title
        .char_indices()
        .map(|(i, _)| i)
        .chain([title.len()])
        .collect();
    let mut lo = 0;
    let mut hi = starts.len() - 1;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if measure(&format!("{}...", &title[..starts[mid]])) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}...", &title[..starts[lo]])
}

fn paint_tab_title(
    painter: &egui::Painter,
    tab: egui::Rect,
    available: egui::Rect,
    title: &str,
    color: Color32,
) {
    // Padding belongs to the tab edges, not to the inside of the split button.
    let padded = tab.shrink2(egui::vec2(TAB_TITLE_PADDING, 0.0));
    paint_tab_label(painter, tab, padded.intersect(available), title, color);
}

fn paint_tab_label(
    painter: &egui::Painter,
    tab: egui::Rect,
    text_rect: egui::Rect,
    title: &str,
    color: Color32,
) {
    if text_rect.width() <= 0.0 {
        return;
    }
    let font = FontId::proportional(12.0);
    let spacing = typography::Spacing::current(painter.ctx());
    let layout = |text: &str| painter.layout_job(spacing.caption(text, font.clone(), color));
    let title = elide_tab_title(title, text_rect.width(), |text| layout(text).size().x);
    let galley = layout(&title);
    // Center on the whole tab. Only move as far as a control requires.
    let mut pos = tab.center() - galley.size() * 0.5;
    pos.x = pos
        .x
        .min(text_rect.right() - galley.size().x)
        .max(text_rect.left());
    painter.with_clip_rect(text_rect).galley(pos, galley, color);
}

fn paint_recovery_marker(painter: &egui::Painter, rect: egui::Rect, retained: bool) {
    if retained {
        painter.text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            egui::Align2::CENTER_CENTER,
            "*",
            FontId::proportional(13.0),
            Color32::from_rgb(235, 165, 52),
        );
    }
}

/// 落位：把拖拽标签插入目标槽位。
fn insert_id(others: &[u64], id: u64, slot: usize) -> Vec<u64> {
    let slot = slot.min(others.len());
    let mut out = Vec::with_capacity(others.len() + 1);
    out.extend_from_slice(&others[..slot]);
    out.push(id);
    out.extend_from_slice(&others[slot..]);
    out
}

/// 激活标签两侧外弯圆弧半径。
const TAB_FILLET_RADIUS: f32 = 8.0;

/// 激活标签两侧外弯圆弧的形状：[(填充矩形, 打底圆), ...] 左右各一。
fn tab_fillet_shapes(rect: &egui::Rect) -> [(egui::Rect, egui::Pos2); 2] {
    let r = TAB_FILLET_RADIUS;
    let fy = rect.bottom() - r;
    [
        (
            egui::Rect::from_min_max(
                egui::pos2(rect.left() - r, fy),
                egui::pos2(rect.left(), rect.bottom()),
            ),
            egui::pos2(rect.left() - r, fy),
        ),
        (
            egui::Rect::from_min_max(
                egui::pos2(rect.right(), fy),
                egui::pos2(rect.right() + r, rect.bottom()),
            ),
            egui::pos2(rect.right() + r, fy),
        ),
    ]
}

fn open_file_folder(path: &std::path::Path) -> std::io::Result<()> {
    launch_in_file_manager(&file_parent_folder(path)?)
}

/// Open a directory itself (for example the configured scratch folder).
fn open_directory(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    launch_in_file_manager(path)
}

/// Unit tests exercise the settings UI without launching Finder/Explorer.
#[cfg(test)]
fn launch_in_file_manager(path: &std::path::Path) -> std::io::Result<()> {
    let _ = path;
    Ok(())
}

#[cfg(not(test))]
fn launch_in_file_manager(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(path).spawn()?;
    Ok(())
}

fn file_parent_folder(path: &std::path::Path) -> std::io::Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(std::io::Error::other("Untitled document has no folder"));
    }
    let absolute = std::path::absolute(path)?;
    let parent = absolute
        .parent()
        .ok_or_else(|| std::io::Error::other("File has no parent folder"))?;
    Ok(parent.to_path_buf())
}

/// Windows may use an extended-length prefix internally for long paths. Keep
/// that form for filesystem operations, while showing the familiar spelling
/// in the status bar and copied path.
fn strip_windows_extended_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return rest.to_owned();
    }
    path.to_owned()
}

fn display_path(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = absolute.to_string_lossy();
    strip_windows_extended_prefix(&text)
}

fn path_copy_label(ui: &mut egui::Ui, path: &str, pal: &Palette, hint: &str) -> egui::Response {
    let font = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(path.to_owned(), font.clone(), pal.text_faint);
    let width = galley.size().x.min(ui.available_width()).max(0.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(width, galley.size().y), egui::Sense::hover());
    // Same as the status-bar pickers: expand the hit area vertically so the
    // label is easy to click without making the bar taller.
    let response = ui.interact(
        rect.expand2(egui::vec2(2.0, 5.0)).intersect(ui.clip_rect()),
        egui::Id::new(("copy_path", path)),
        egui::Sense::click(),
    );
    let display = elide_tab_title(path, width, |text| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), pal.text_faint)
            .size()
            .x
    });
    ui.painter_at(rect).text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        display,
        font,
        pal.text_faint,
    );
    let response = response
        .on_hover_text(format!("{path}\n{hint}"))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let toast_id = egui::Id::new(("copied_path_toast", path));
    let now = ui.input(|i| i.time);
    if response.clicked() {
        ui.ctx().copy_text(path.to_owned());
        ui.ctx().data_mut(|d| d.insert_temp(toast_id, now));
    }
    if let Some(start) = ui.ctx().data(|d| d.get_temp::<f64>(toast_id)) {
        let age = now - start;
        if (0.0..1.05).contains(&age) {
            let text = if hint == tr(Lang::ZhCn).copy_path {
                "已复制文件地址"
            } else {
                "File path copied"
            };
            egui::Area::new(toast_id.with("bubble"))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(rect.right_top() - egui::vec2(0.0, 10.0 + (age as f32 * 10.0)))
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_elevated)
                        .stroke(Stroke::new(1.0_f32, pal.accent))
                        .corner_radius(7.0)
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.label(RichText::new(text).color(pal.text_main).size(13.0));
                        });
                });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            ui.ctx().data_mut(|d| d.remove::<f64>(toast_id));
        }
    }
    response
}

fn format_size(size: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

// ---------------------------------------------------------------------------
// UI 主循环
// ---------------------------------------------------------------------------

impl eframe::App for LiteTextApp {
    #[cfg(target_os = "macos")]
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // Only the immediate drag viewport needs a transparent background.
        visuals.panel_fill.to_opaque().to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.updater.unconfirmed_candidate() {
            // The installer may still roll back this process. Do not let a
            // queued input event edit a buffer before its first complete frame.
            raw.events.clear();
            raw.dropped_files.clear();
            return;
        }
        #[cfg(target_os = "macos")]
        title_bar::sync_system_theme(raw, &self.workspace_theme);
        self.tab_drag_input(ctx, raw);
        self.scrolling.input(ctx, raw);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.updater.unconfirmed_candidate() {
            return;
        }
        #[cfg(test)]
        self.backup_or_report();
        #[cfg(not(test))]
        self.start_background_recovery();
        if let Err(error) = self.save_preferences(true) {
            self.io_error = Some(format!("Unable to save preferences: {error}"));
        }
        eframe::set_value(storage, eframe::APP_KEY, self);
        self.save_window_metadata();
    }

    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(5)
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.updater.unconfirmed_candidate() {
            return;
        }
        self.diagnostic_event("INFO", "session", "Window exiting");
        self.cancel_open();
        let backup = if self.update_restarting {
            self.backup_for_update()
        } else {
            self.write_recovery()
        };
        if let Err(error) = backup {
            self.diagnostic_event(
                "ERROR",
                "recovery",
                &format!("Exit recovery failed: kind={:?}", error.kind()),
            );
            eprintln!("Recovery save on exit failed: {error}");
            // Do not publish an unchecked final session over the last good one.
            return;
        }
        if !self.update_restarting
            && let Err(error) = new_window::finish(self)
        {
            eprintln!("Unable to finalize window session: {error}");
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let perf_started = std::time::Instant::now();
        let diagnostic_started = self
            .diagnostics_settings
            .enabled
            .then(std::time::Instant::now);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        self.text_spacing.publish(ctx);
        self.line_spacing.publish(ctx);
        ui_motion::publish(ctx, self.ui_motion);
        self.typing_feel.publish(ctx);
        // Sizes are whole points: the shortcuts step by 1 and the settings
        // control has no half-point precision.
        self.workspace_font_size = if self.workspace_font_size.is_finite() {
            self.workspace_font_size
                .round()
                .clamp(MIN_WORKSPACE_FONT_SIZE, MAX_WORKSPACE_FONT_SIZE)
        } else {
            14.0
        };
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("workspace_undo_limit"),
                self.undo_limit.clamp(20, 500),
            )
        });
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("editor_preview_mode"), self.minimap_mode));
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("typing_effects_enabled"), self.typing_effects)
        });
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("markdown_remote_images"),
                self.markdown_remote_images,
            )
        });
        for file in &mut self.files {
            if Some(file.id) != self.active_id || file.markdown_mode == markdown::Mode::Source {
                file.markdown.release_images();
            }
        }
        self.poll_terminal();
        self.poll_updates();
        #[cfg(not(test))]
        self.schedule_update_check(ctx);
        self.poll_background_io(ctx);
        if self.updater.candidate_failed() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.updater.unconfirmed_candidate() && self.restoring() {
            self.background_io_panel(ctx);
            self.acknowledge_startup();
            return;
        }
        self.poll_large_save(ctx);
        self.poll_tab_transfer(ctx, frame);
        self.poll_search(ctx);
        // 跟踪窗口几何（外框），供退出时持久化
        if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
            self.window_size = Some([rect.width(), rect.height()]);
            self.window_pos = Some([rect.left(), rect.top()]);
        }

        self.poll_clipboard_diff(ctx);
        let pending_shortcut = self.handle_shortcuts(ctx);
        #[cfg(target_os = "macos")]
        {
            if file_open::macos::poll_about() {
                self.show_settings = true;
                self.shortcuts_page = false;
                self.workspace_theme_page = false;
                self.font_page = false;
                self.diagnostics.page = false;
                self.cache_center_page = false;
                self.about_page = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            let paths = file_open::macos::take();
            if !paths.is_empty() {
                self.open_paths(paths);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if OPEN_REQUEST.swap(false, Ordering::Relaxed) {
            self.open_dialog();
        }
        let dropped_paths: Vec<PathBuf> = dropped.iter().filter_map(|f| f.path.clone()).collect();
        if !dropped_paths.is_empty() {
            self.open_paths(dropped_paths);
        }

        // 主题：仅在生效配色变化时重设样式（跟随系统时可自动切换）
        let system_theme = ctx.system_theme();
        self.migrate_legacy_theme();
        let palette = self.workspace_theme.palette(system_theme);
        let pal = &palette;
        #[cfg(any(target_os = "macos", windows))]
        title_bar::sync(ctx, frame, &self.workspace_theme, pal);
        if self.applied.as_ref() != Some(pal) {
            apply_style(ctx, pal);
            self.applied = Some(palette);
        }

        self.top_bar(ctx, pal);
        self.poll_batch(ctx);
        let focused = ctx.input(|i| i.focused);
        let force = (focused && !self.had_focus) || self.last_checked_tab != self.active_id;
        if force
            || self
                .last_disk_check
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2))
        {
            self.start_disk_checks(ctx, force);
            self.last_disk_check = Some(std::time::Instant::now());
            self.last_checked_tab = self.active_id;
        }
        self.had_focus = focused;
        self.observe_diagnostics();

        // Reserve the left tab list before capturing the active document so a
        // sidebar click switches the editor and its tools in this same frame.
        self.vertical_tab_panel(ctx, pal);
        if let Some(file) = self.active_mut()
            && file.view == ViewMode::Hex
        {
            file.ensure_bytes();
        }
        let in_hex = self.active().is_some_and(|f| {
            f.view == ViewMode::Hex && f.hex_preview_error.is_none() && !f.bytes.is_empty()
        });
        let active_id = self.active_id;
        let shortcuts_blocked = self.shortcuts_blocked();
        for file in &mut self.files {
            if Some(file.id) != self.active_id
                && (file.editor_state.block.is_some() || file.editor_state.caret_active)
            {
                file.editor_state.block = None;
                file.editor_state.block_carets.clear();
                file.editor_state.caret_active = false;
            }
        }
        if let Some(file) = self.files.iter_mut().find(|f| Some(f.id) == active_id) {
            file.editor_state.font_size = self.workspace_font_size;
            let configure_timing = timing::phase("theme.configure");
            workspace_theme::configure(file, &self.workspace_theme, pal.dark);
            drop(configure_timing);
        }

        // Reserve bottom panels before the central editor; otherwise they cover its horizontal scrollbar.
        self.status_bar(ctx, pal);
        if in_hex {
            self.hex_toolbar(ctx, pal);
        } else {
            self.hex_search.reset();
        }

        // 右侧 Data Inspector：在顶栏之后添加，标题与 Address 表头同一水平线对齐
        if in_hex {
            self.data_inspector(ctx, pal);
        }

        let explicit_jump = self
            .active()
            .is_some_and(|file| file.editor_state.pending_selection.is_some());
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_window)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                if shortcuts_blocked {
                    ui.disable();
                }
                if self.unavailable_file_panel(ui, pal) || self.show_table_workspace(ui, pal) {
                    return;
                }
                let file = active_id.and_then(|id| self.files.iter_mut().find(|f| f.id == id));
                match file {
                    None => welcome_screen(ui, self, pal),
                    Some(file) => match file.view {
                        ViewMode::Text if file.draft_text.is_some() => {
                            let focus = self.focus_editor == Some(file.id);
                            draft_editor(ui, file, pal, focus, self.lang);
                            if focus {
                                self.focus_editor = None;
                            }
                        }
                        ViewMode::Text => {
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    RichText::new(tr(self.lang).empty_file).color(pal.text_faint),
                                );
                            });
                        }
                        ViewMode::Hex => hex_view(
                            ui,
                            file,
                            pal,
                            &mut self.selection,
                            &mut self.drag_anchor,
                            &HexViewOpts {
                                font_size: self.workspace_font_size,
                                upper: self.hex_upper,
                                dim_zero: self.dim_zeros,
                                show_ascii: self.show_ascii,
                                show_invisible: self.show_invisible,
                            },
                            self.lang,
                        ),
                    },
                }
            });

        self.record_location(explicit_jump || ctx.input(|i| i.pointer.primary_pressed()));
        self.execute_context_plugin(ctx);
        self.observe_diagnostics();
        self.command_palette(ctx, pal);
        self.settings_window(ctx, pal);
        self.text_processing_window(ctx, pal);
        self.advanced_search_window(ctx, pal);
        self.folder_search_window(ctx, pal);
        self.data_window(ctx, pal);
        self.json_view_window(ctx, pal);
        self.local_history_window(ctx, pal);
        self.plugin_error_window(ctx, pal);
        self.curl_target_menu(ctx, pal);
        self.text_diff_window(ctx, pal);
        self.external_diff_window(ctx, pal);
        self.rename_draft_window(ctx, pal);
        self.inspector_popup_window(ctx, pal);
        // Handle save after TextEdit so this frame's input is included.
        self.finish_shortcut_save(ctx, pending_shortcut);
        if self.updater.unconfirmed_candidate() {
            // Render once before confirming, but leave recovery and automatic
            // writes to a subsequent frame where rollback has been ruled out.
            self.acknowledge_startup();
            if self.updater.candidate_failed() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint();
            }
            return;
        }
        self.save_all_tick(ctx, pal);
        // Let edits, Save As and tab-close requests reset or suspend idle save
        // before a timer that expired in this frame can write the original.
        self.auto_save_tick(ctx);
        self.large_save_notice(ctx);
        // Flush mirrors first: a recovery snapshot may only reference a
        // mirror after it contains the current revision.
        self.scratch_flush(Some(ctx), false);
        self.publish_open_paths();
        if self
            .last_recovery
            .is_none_or(|last| last.elapsed() >= std::time::Duration::from_secs(5))
            && self.start_background_recovery()
        {
            ctx.request_repaint();
        }
        self.background_io_panel(ctx);
        self.encoding_dialog(ctx);
        self.reload_dialog(ctx);
        // File checks and update confirmation need the shorter interval.
        // Draft-only windows can sleep until the recovery tick. Other work
        // (including the caret, autosave and IPC) requests its own wakeups.
        let watch_disk = self.files.iter().any(|f| !f.path.as_os_str().is_empty());
        let interval =
            std::time::Duration::from_secs(if watch_disk || self.updater.awaiting_receipt() {
                2
            } else {
                5
            });
        // Do not restart the recovery timer on each user interaction. If a
        // capture is already overdue, its worker/debounce owns the next wake.
        let delay = self
            .last_recovery
            .and_then(|last| std::time::Duration::from_secs(5).checked_sub(last.elapsed()))
            .map_or(interval, |left| left.min(interval));
        let early = ctx
            .input(|i| std::time::Duration::try_from_secs_f32(i.predicted_dt).unwrap_or_default());
        ctx.request_repaint_after(delay.saturating_add(early));
        if ctx.input(|i| i.viewport().close_requested()) {
            self.request_window_close(ctx);
        }
        self.file_dialogs(ctx);
        self.release_retired_tabs(ctx);
        self.acknowledge_startup();
        self.finish_update_restart(ctx, frame);
        if let Err(error) = self.save_preferences(false) {
            self.io_error = Some(format!("Unable to save preferences: {error}"));
        }
        if let Some(delay) = self.preferences_repaint_after() {
            ctx.request_repaint_after(delay);
        }
        self.observe_diagnostics();
        self.capture_gui_diagnostics(ctx);
        if let Some(started) = diagnostic_started {
            self.diagnostic_frame(started.elapsed());
        }
        crate::perf::record_frame(perf_started.elapsed());
    }
}

impl LiteTextApp {
    fn app_menu(&mut self, ctx: &egui::Context, anchor: egui::Rect, pal: &Palette) {
        ctx.data_mut(|d| {
            d.remove::<egui::Rect>(egui::Id::new("app_menu_rect"));
            for name in ["conversion", "whitespace", "plugins", "recent"] {
                for part in ["row", "submenu", "bridge"] {
                    d.remove::<egui::Rect>(egui::Id::new(format!("app_{name}_{part}_rect")));
                }
            }
        });
        if !self.show_menu {
            self.menu_recent_open = false;
            self.menu_plugins_open = false;
            self.menu_whitespace_open = false;
            self.menu_conversion_open = false;
            return;
        }
        let t = tr(self.lang);
        let opens_right = self.vertical_tabs || self.multiline_tabs;
        let menu_pivot = if opens_right {
            egui::Align2::LEFT_TOP
        } else {
            egui::Align2::RIGHT_TOP
        };
        let submenu_label = |label: &str| {
            if opens_right {
                format!("{}  ›", label)
            } else {
                format!("‹  {}", label)
            }
        };
        let submenu_bridge = |row: egui::Rect, submenu: egui::Rect| {
            // Include the row, frame padding and gap on the submenu's opening side.
            if opens_right {
                egui::Rect::from_min_max(
                    row.left_top(),
                    egui::pos2(submenu.left().max(row.right()), row.bottom()),
                )
            } else {
                egui::Rect::from_min_max(
                    egui::pos2(submenu.right().min(row.left()), row.top()),
                    row.right_bottom(),
                )
            }
        };
        let mut action = None;
        let mut recent_row = egui::Rect::NOTHING;
        let mut plugins_row = egui::Rect::NOTHING;
        let mut whitespace_row = egui::Rect::NOTHING;
        let mut conversion_row = egui::Rect::NOTHING;
        let new_window_label = if self.lang == Lang::ZhCn {
            "新窗口"
        } else {
            "New window"
        };
        let conversion_label = submenu_label(if self.lang == Lang::ZhCn {
            "文本转换"
        } else {
            "Text conversion"
        });
        let plugins_label = submenu_label(t.plugins);
        let processing_label = text_processing::title(self.lang);
        let whitespace_label = submenu_label(if self.lang == Lang::ZhCn {
            "空白符处理"
        } else {
            "Whitespace"
        });
        let recent_label = submenu_label(t.open_recent);
        let menu = egui::Area::new(egui::Id::new("app_menu"))
            .order(egui::Order::Foreground)
            .pivot(menu_pivot)
            .fixed_pos(egui::pos2(
                if opens_right {
                    anchor.left()
                } else {
                    anchor.right()
                },
                anchor.bottom() + 6.0,
            ))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .stroke(Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        // Including the frame, longest label + one character on each side.
                        let export_width_label = if self.lang == Lang::ZhCn {
                            "Markdown导出HTML"
                        } else {
                            "Export Markdown as HTML"
                        };
                        let labels = [
                            t.menu_open,
                            t.save_as,
                            export_width_label,
                            new_window_label,
                            &recent_label,
                            processing_label,
                            &plugins_label,
                            t.settings,
                            if self.lang == Lang::ZhCn {
                                "恢复最近关闭的标签"
                            } else {
                                "Reopen closed tab"
                            },
                        ];
                        let width = app_menu_width(ui, &labels, pal);
                        ui.set_width(width);
                        if app_menu_row(ui, t.menu_open, false, pal)
                            .on_hover_text(t.open_file)
                            .clicked()
                        {
                            action = Some(MenuAction::Open);
                        }
                        app_menu_separator(ui, pal);
                        let enabled = self.active().is_some_and(|f| !f.editor_state.read_only)
                            && !self.shortcuts_blocked();
                        let save_as = ui
                            .add_enabled_ui(enabled, |ui| app_menu_row(ui, t.save_as, false, pal))
                            .inner;
                        if save_as.clicked() {
                            action = Some(MenuAction::SaveAs);
                        }
                        let save_all = if self.lang == Lang::ZhCn {
                            "全部保存"
                        } else {
                            "Save all"
                        };
                        if ui
                            .add_enabled_ui(
                                !self.shortcuts_blocked() && self.can_save_all(),
                                |ui| app_menu_row(ui, save_all, false, pal),
                            )
                            .inner
                            .clicked()
                        {
                            action = Some(MenuAction::SaveAll);
                        }
                        let history = if self.lang == Lang::ZhCn {
                            "本地历史版本"
                        } else {
                            "Local history"
                        };
                        if ui
                            .add_enabled_ui(!self.shortcuts_blocked(), |ui| {
                                app_menu_row(ui, history, false, pal)
                            })
                            .inner
                            .clicked()
                        {
                            action = Some(MenuAction::LocalHistory);
                        }
                        let export_enabled = self.active().is_some_and(markdown::is_markdown)
                            && !self.shortcuts_blocked();
                        let export_label = if self.lang == Lang::ZhCn {
                            "Markdown导出HTML"
                        } else {
                            "Export Markdown as HTML"
                        };
                        let export = ui
                            .add_enabled_ui(export_enabled, |ui| {
                                app_menu_row(ui, export_label, false, pal)
                            })
                            .inner;
                        if export.clicked() {
                            action = Some(MenuAction::ExportHtml);
                        }
                        app_menu_separator(ui, pal);
                        if app_menu_row(ui, new_window_label, false, pal).clicked() {
                            action = Some(MenuAction::NewWindow);
                        }
                        let reopen = ui
                            .add_enabled_ui(
                                self.can_reopen_closed() && !self.shortcuts_blocked(),
                                |ui| {
                                    app_menu_row(
                                        ui,
                                        if self.lang == Lang::ZhCn {
                                            "恢复最近关闭的标签"
                                        } else {
                                            "Reopen closed tab"
                                        },
                                        false,
                                        pal,
                                    )
                                },
                            )
                            .inner;
                        if reopen.clicked() {
                            action = Some(MenuAction::ReopenClosed);
                        }
                        app_menu_separator(ui, pal);
                        let recent = app_menu_row(ui, &recent_label, self.menu_recent_open, pal);
                        recent_row = recent.rect;
                        if recent.hovered() && !self.menu_recent_open {
                            self.menu_recent_open = true;
                            self.menu_plugins_open = false;
                            self.menu_whitespace_open = false;
                            self.menu_conversion_open = false;
                            self.recent_files.retain(|p| p.is_file());
                        }
                        app_menu_separator(ui, pal);
                        let processing = ui
                            .add_enabled_ui(!self.shortcuts_blocked(), |ui| {
                                app_menu_row(
                                    ui,
                                    processing_label,
                                    self.text_processing.is_open(),
                                    pal,
                                )
                            })
                            .inner;
                        if processing.clicked() {
                            action = Some(MenuAction::TextProcessing);
                        }
                        let plugins = app_menu_row(ui, &plugins_label, self.menu_plugins_open, pal);
                        plugins_row = plugins.rect;
                        if plugins.hovered() || plugins.clicked() {
                            self.menu_plugins_open = true;
                            self.menu_recent_open = false;
                        }
                        app_menu_separator(ui, pal);
                        if app_menu_row(ui, t.settings, false, pal).clicked() {
                            action = Some(MenuAction::Settings);
                        }
                    });
            });
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("app_menu_rect"), menu.response.rect);
            for (name, rect) in [
                ("conversion", conversion_row),
                ("whitespace", whitespace_row),
                ("plugins", plugins_row),
                ("recent", recent_row),
            ] {
                d.insert_temp(egui::Id::new(format!("app_{name}_row_rect")), rect);
            }
        });
        let submenu_x = if opens_right {
            menu.response.rect.right() + 4.0
        } else {
            menu.response.rect.left() - 4.0
        };
        let mut submenu_rect = None;
        let mut child_rect = None;
        let mut plugins_rect = None;
        if self.menu_plugins_open {
            let submenu = egui::Area::new(egui::Id::new("app_plugins_submenu"))
                .order(egui::Order::Foreground)
                .pivot(menu_pivot)
                .fixed_pos(egui::pos2(submenu_x, plugins_row.top() - 6.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_panel)
                        .stroke(Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            let sql_label = "Format SQL";
                            let curl_label = if self.lang == Lang::ZhCn {
                                "curl解析  ›"
                            } else {
                                "Parse cURL  ›"
                            };
                            let compare_label = if self.lang == Lang::ZhCn {
                                "文本对比…"
                            } else {
                                "Compare text…"
                            };
                            ui.set_width(app_menu_width(
                                ui,
                                &[
                                    "Format JSON",
                                    sql_label,
                                    "Format HTML",
                                    "Format Header",
                                    "Format Cookie",
                                    curl_label,
                                    compare_label,
                                    &conversion_label,
                                    &whitespace_label,
                                ],
                                pal,
                            ));
                            let enabled = !self.shortcuts_blocked()
                                && self.active().is_some_and(|f| {
                                    f.view == ViewMode::Text
                                        && !f.in_table()
                                        && !f.is_binary
                                        && f.draft_text.is_some()
                                });
                            ui.add_enabled_ui(enabled, |ui| {
                                if app_menu_row(ui, "Format JSON", false, pal).clicked() {
                                    action = Some(MenuAction::FormatJson);
                                }
                                if app_menu_row(ui, sql_label, false, pal).clicked() {
                                    action = Some(MenuAction::FormatSql);
                                }
                                for tool in [
                                    web_tools::Action::Html,
                                    web_tools::Action::Header,
                                    web_tools::Action::Cookie,
                                ] {
                                    if app_menu_row(ui, tool.label(), false, pal).clicked() {
                                        action = Some(MenuAction::WebTool(tool));
                                    }
                                }
                                app_menu_separator(ui, pal);
                                if app_menu_row(ui, curl_label, false, pal).clicked() {
                                    action = Some(MenuAction::CurlMenu);
                                }
                            });
                            ui.add_enabled_ui(enabled, |ui| {
                                let conversion = app_menu_row(
                                    ui,
                                    &conversion_label,
                                    self.menu_conversion_open,
                                    pal,
                                );
                                conversion_row = conversion.rect;
                                if conversion.hovered() || conversion.clicked() {
                                    self.menu_conversion_open = true;
                                    self.menu_whitespace_open = false;
                                }
                                let whitespace = app_menu_row(
                                    ui,
                                    &whitespace_label,
                                    self.menu_whitespace_open,
                                    pal,
                                );
                                whitespace_row = whitespace.rect;
                                if whitespace.hovered() || whitespace.clicked() {
                                    self.menu_whitespace_open = true;
                                    self.menu_conversion_open = false;
                                }
                            });
                            ui.add_enabled_ui(!self.shortcuts_blocked(), |ui| {
                                let compare = app_menu_row(ui, compare_label, false, pal);
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(
                                        egui::Id::new("app_compare_text_rect"),
                                        compare.rect,
                                    )
                                });
                                if compare.clicked() {
                                    action = Some(MenuAction::CompareText);
                                }
                            });
                        });
                });
            submenu_rect = Some(submenu.response.rect);
            let bridge = submenu_bridge(plugins_row, submenu.response.rect);
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("app_plugins_submenu_rect"),
                    submenu.response.rect,
                );
                d.insert_temp(egui::Id::new("app_plugins_bridge_rect"), bridge);
            });
            plugins_rect = Some(submenu.response.rect);
        }
        // Nested tools anchor to the plugin panel, not the top-level menu.
        let child_x = plugins_rect.map_or(submenu_x, |rect| {
            if opens_right {
                rect.right() + 4.0
            } else {
                rect.left() - 4.0
            }
        });
        if self.menu_plugins_open && self.menu_conversion_open {
            let submenu = egui::Area::new(egui::Id::new("app_conversion_submenu"))
                .order(egui::Order::Foreground)
                .pivot(menu_pivot)
                .fixed_pos(egui::pos2(child_x, conversion_row.top() - 6.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_panel)
                        .stroke(Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            let labels: Vec<_> = text_conversion::ACTIONS
                                .iter()
                                .map(|action| action.label(self.lang == Lang::ZhCn))
                                .collect();
                            ui.set_width(app_menu_width(ui, &labels, pal));
                            let enabled = !self.shortcuts_blocked()
                                && self.active().is_some_and(|f| {
                                    f.view == ViewMode::Text
                                        && !f.in_table()
                                        && !f.is_binary
                                        && f.draft_text.is_some()
                                });
                            ui.add_enabled_ui(enabled, |ui| {
                                for (index, operation) in
                                    text_conversion::ACTIONS.into_iter().enumerate()
                                {
                                    if app_menu_row(ui, labels[index], false, pal).clicked() {
                                        action = Some(MenuAction::Conversion(operation));
                                    }
                                }
                            });
                        });
                });
            child_rect = Some(submenu.response.rect);
            let bridge = submenu_bridge(conversion_row, submenu.response.rect);
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("app_conversion_submenu_rect"),
                    submenu.response.rect,
                );
                d.insert_temp(egui::Id::new("app_conversion_bridge_rect"), bridge);
            });
            if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| {
                !conversion_row.contains(p)
                    && !submenu.response.rect.contains(p)
                    && !bridge.contains(p)
            }) {
                self.menu_conversion_open = false;
            }
        }
        if self.menu_plugins_open && self.menu_whitespace_open {
            let submenu = egui::Area::new(egui::Id::new("app_whitespace_submenu"))
                .order(egui::Order::Foreground)
                .pivot(menu_pivot)
                .fixed_pos(egui::pos2(child_x, whitespace_row.top() - 6.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_panel)
                        .stroke(Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            let labels: Vec<_> = whitespace::ACTIONS
                                .iter()
                                .map(|action| action.label(self.lang == Lang::ZhCn))
                                .collect();
                            ui.set_width(app_menu_width(ui, &labels, pal));
                            let enabled = !self.shortcuts_blocked()
                                && self.active().is_some_and(|f| {
                                    f.view == ViewMode::Text
                                        && !f.in_table()
                                        && !f.is_binary
                                        && f.draft_text.is_some()
                                });
                            ui.add_enabled_ui(enabled, |ui| {
                                for (index, operation) in
                                    whitespace::ACTIONS.into_iter().enumerate()
                                {
                                    if app_menu_row(ui, labels[index], false, pal).clicked() {
                                        action = Some(MenuAction::Whitespace(operation));
                                    }
                                }
                            });
                        });
                });
            child_rect = Some(submenu.response.rect);
            let bridge = submenu_bridge(whitespace_row, submenu.response.rect);
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("app_whitespace_submenu_rect"),
                    submenu.response.rect,
                );
                d.insert_temp(egui::Id::new("app_whitespace_bridge_rect"), bridge);
            });
            if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| {
                !whitespace_row.contains(p)
                    && !submenu.response.rect.contains(p)
                    && !bridge.contains(p)
            }) {
                self.menu_whitespace_open = false;
            }
        }
        if let Some(rect) = plugins_rect {
            let bridge = submenu_bridge(plugins_row, rect);
            let child_bridge = child_rect.map(|child| {
                submenu_bridge(
                    if self.menu_conversion_open {
                        conversion_row
                    } else {
                        whitespace_row
                    },
                    child,
                )
            });
            if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| {
                !plugins_row.contains(p)
                    && !rect.contains(p)
                    && !bridge.contains(p)
                    && !child_rect.is_some_and(|child| child.contains(p))
                    && !child_bridge.is_some_and(|bridge| bridge.contains(p))
            }) {
                self.menu_plugins_open = false;
                self.menu_conversion_open = false;
                self.menu_whitespace_open = false;
            }
        }
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("app_conversion_row_rect"), conversion_row);
            d.insert_temp(egui::Id::new("app_whitespace_row_rect"), whitespace_row);
        });
        if self.menu_recent_open {
            let submenu = egui::Area::new(egui::Id::new("app_recent_submenu"))
                .order(egui::Order::Foreground)
                .pivot(menu_pivot)
                .fixed_pos(egui::pos2(submenu_x, recent_row.top() - 6.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_panel)
                        .stroke(Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)))
                        .corner_radius(8.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(260.0);
                            egui::ScrollArea::vertical()
                                .id_salt("menu_recent_files")
                                .max_height(300.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    if self.recent_files.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(t.recent_empty)
                                                    .size(12.0)
                                                    .color(pal.text_faint),
                                            )
                                            .selectable(false),
                                        );
                                    }
                                    for (index, path) in self.recent_files.iter().enumerate() {
                                        if index > 0 {
                                            app_menu_separator(ui, pal);
                                        }
                                        let name =
                                            path.file_name().unwrap_or_default().to_string_lossy();
                                        if app_menu_row(ui, &name, false, pal)
                                            .on_hover_text(path.to_string_lossy())
                                            .clicked()
                                        {
                                            action = Some(MenuAction::Recent(path.clone()));
                                        }
                                    }
                                });
                        });
                });
            submenu_rect = Some(submenu.response.rect);
            // 将两菜单间的空隙纳入安全区，指针横移时不会提前收起子菜单。
            let bridge = submenu_bridge(recent_row, submenu.response.rect);
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("app_recent_submenu_rect"),
                    submenu.response.rect,
                );
                d.insert_temp(egui::Id::new("app_recent_bridge_rect"), bridge);
            });
            if ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| {
                !recent_row.contains(p) && !submenu.response.rect.contains(p) && !bridge.contains(p)
            }) {
                self.menu_recent_open = false;
            }
        }
        let dismiss = ctx.input(|i| {
            i.key_pressed(egui::Key::Escape)
                || (i.pointer.any_click()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !anchor.contains(p)
                            && !menu.response.rect.contains(p)
                            && !submenu_rect.is_some_and(|rect| rect.contains(p))
                            && !child_rect.is_some_and(|rect| rect.contains(p))
                    }))
        });
        if action.is_some() || dismiss {
            self.show_menu = false;
            self.menu_recent_open = false;
            self.menu_plugins_open = false;
            self.menu_whitespace_open = false;
            self.menu_conversion_open = false;
        }
        match action {
            Some(MenuAction::Open) => OPEN_REQUEST.store(true, Ordering::Relaxed),
            Some(MenuAction::SaveAs) => {
                self.save_as();
            }
            Some(MenuAction::SaveAll) => self.request_save_all(),
            Some(MenuAction::LocalHistory) => self.open_local_history(self.active_id),
            Some(MenuAction::ExportHtml) => self.export_markdown_html(),
            Some(MenuAction::NewWindow) => self.open_new_window(),
            Some(MenuAction::ReopenClosed) => self.reopen_closed_tab(),
            Some(MenuAction::TextProcessing) => self.text_processing.open(),
            Some(MenuAction::CompareText) => self.text_diff.open = true,
            Some(MenuAction::Recent(path)) => self.open_paths(vec![path]),
            Some(MenuAction::Settings) => {
                self.show_settings = true;
                self.shortcuts_page = false;
                self.workspace_theme_page = false;
                self.font_page = false;
                self.font_previews.clear();
            }
            Some(MenuAction::FormatJson) if !self.shortcuts_blocked() => {
                self.format_active_json(ctx)
            }
            Some(MenuAction::FormatJson) => {}
            Some(MenuAction::FormatSql) if !self.shortcuts_blocked() => self.format_active_sql(ctx),
            Some(MenuAction::FormatSql) => {}
            Some(MenuAction::Whitespace(operation)) if !self.shortcuts_blocked() => {
                let mode = self.tab_mode;
                if let Some(file) = self.active_mut() {
                    whitespace::apply(file, ctx, operation, mode);
                }
            }
            Some(MenuAction::Whitespace(_)) => {}
            Some(MenuAction::Conversion(operation)) => self.convert_active_text(ctx, operation),
            Some(MenuAction::WebTool(operation)) => self.apply_web_tool(ctx, operation),
            Some(MenuAction::CurlMenu) => self.show_curl_menu = true,
            None => {}
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context, pal: &Palette) {
        for file in &mut self.files {
            file.check_split(ctx);
        }
        self.update_tab_drag(ctx, pal);
        if !self.vertical_tabs && self.multiline_tabs {
            self.multiline_tab_bar(ctx, pal);
            return;
        }
        // Both strips must see the same tab partition for this entire pass.
        // Applying Unpin inside the first strip would register the same widget
        // again at a different rectangle when the normal strip renders later.
        let mut pending_tab_action = None;
        ctx.data_mut(|d| {
            d.remove::<egui::Rect>(egui::Id::new("tab_blank_new_rect"));
            d.remove::<egui::Rect>(egui::Id::new("terminal_button_rect"));
        });
        egui::TopBottomPanel::top("top_bar")
            .exact_height(38.0)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin {
                        left: if self.files.iter().any(|file| file.pinned) {
                            4
                        } else {
                            14
                        },
                        right: 14,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // ── 左：文件标签页（均分宽度 + 最小宽 + 悬停滚轮查看被遮标签）──
                    let mut area_w =
                        (ui.available_width() - self.right_controls_w - 10.0).max(60.0);
                    if self.vertical_tabs {
                        ui.scope(|ui| {
                            ui.set_width(ui.available_width());
                            self.top_toolbar(ui, pal);
                            ui.separator();
                            let (blank, response) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 38.0),
                                egui::Sense::click(),
                            );
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(egui::Id::new("tab_blank_new_rect"), blank)
                            });
                            if tab_clicks::new_tab_double_click(
                                &response,
                                !self.shortcuts_blocked(),
                            ) {
                                self.new_document();
                            }
                        });
                    } else {
                        let pinned = self.files.iter().filter(|file| file.pinned).count();
                        if pinned > 0 {
                            let width = pinned_tabs::area_width(pinned, area_w);
                            pending_tab_action = self.pinned_tab_strip(ui, pal, width);
                            area_w = (area_w - width - 17.0).max(40.0);
                        }
                        let tab_w = tab_width_for(
                            self.files.iter().filter(|file| !file.pinned).count(),
                            area_w,
                        );
                        let tab_step = tab_w + TAB_GAP;
                        let tabs_width = area_w;
                        ui.scope(|ui| {
                            // 仅标签区将纵向滚轮映射为横向滚动，不影响正文或右侧控件。
                            ui.style_mut().always_scroll_the_only_direction = true;
                            let normal_tabs = egui::ScrollArea::horizontal()
                                .id_salt("file_tabs")
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .auto_shrink([false, true])
                                .max_width(tabs_width)
                                .show(ui, |ui| {
                                    ui.set_min_height(38.0);
                                    let origin_x = ui.cursor().left();
                                    let content_top = ui.cursor().top();
                                    let pointer = ui.input(|i| i.pointer.interact_pos());
                                    let dragging_id = self.tab_drag.map(|drag| drag.id);

                                    let ids: Vec<u64> = self
                                        .files
                                        .iter()
                                        .filter(|f| !f.pinned)
                                        .map(|f| f.id)
                                        .collect();
                                    // 拖拽中的标签不占槽位，其余按顺序排布
                                    let others: Vec<u64> = ids
                                        .iter()
                                        .filter(|&&id| Some(id) != dragging_id)
                                        .copied()
                                        .collect();

                                    // 以浮动标签中心计算落点，预览和松手使用同一个槽位。
                                    let hover_slot = self.tab_drag.and_then(|drag| {
                                        let pos =
                                            pointer.filter(|p| ui.clip_rect().contains(*p))?;
                                        Some(tab_slot_for_pointer(
                                            drag.rect(pos).center().x,
                                            origin_x,
                                            tab_step,
                                            others.len(),
                                        ))
                                    });
                                    let gap_x = hover_slot
                                        .or_else(|| {
                                            ids.iter().position(|&id| Some(id) == dragging_id)
                                        })
                                        .map(|slot| origin_x + slot as f32 * tab_step);

                                    // 非拖拽标签：跳过落点槽位
                                    let xs = layout_tab_xs(others.len(), origin_x, tab_step, gap_x);

                                    // 间隙槽位可视化（含末尾间隙）
                                    if let (Some(gx), Some(drag)) = (gap_x, self.tab_drag) {
                                        let gap_rect = egui::Rect::from_min_size(
                                            egui::pos2(gx, content_top + 6.0),
                                            egui::vec2(tab_w, drag.size.y),
                                        );
                                        ui.interact(
                                            gap_rect,
                                            self.tab_widget_id(drag.id),
                                            egui::Sense::click_and_drag(),
                                        );
                                        tab_drag::placeholder(ui, gap_rect, pal);
                                    }

                                    // 非拖拽标签
                                    for (i, &id) in others.iter().enumerate() {
                                        let active = self.active_id == Some(id);
                                        let dirty = self
                                            .files
                                            .iter()
                                            .any(|f| f.id == id && f.has_unsaved_changes());
                                        let title = self.tab_title(id);
                                        // 激活标签贯通到底部，与内容区"流下来"衔接
                                        let rect = if active {
                                            egui::Rect::from_min_max(
                                                egui::pos2(xs[i], content_top + 6.0),
                                                egui::pos2(xs[i] + tab_w, content_top + 38.0),
                                            )
                                        } else {
                                            egui::Rect::from_min_max(
                                                egui::pos2(xs[i], content_top + 6.0),
                                                egui::pos2(xs[i] + tab_w, content_top + 32.0),
                                            )
                                        };
                                        let resp = ui
                                            .interact(
                                                rect,
                                                self.tab_widget_id(id),
                                                egui::Sense::click_and_drag(),
                                            )
                                            .on_hover_ui(|ui| self.tab_hover_ui(ui, id));
                                        ui.ctx().data_mut(|data| {
                                            data.insert_temp(
                                                egui::Id::new(("normal_tab_rect", id)),
                                                rect,
                                            )
                                        });
                                        if self.reveal_tab == Some(id) {
                                            ui.scroll_to_rect(rect, None);
                                            self.reveal_tab = None;
                                        }
                                        let p = ui.painter_at(
                                            rect.expand2(egui::vec2(TAB_FILLET_RADIUS, 0.0)),
                                        );
                                        let (face, fill) = ui_motion::tab(
                                            ui,
                                            &resp,
                                            active,
                                            pal,
                                            false,
                                            xs[i] - origin_x,
                                        );

                                        if active {
                                            // 贯通底部的激活标签 + 两侧外弯圆弧
                                            p.rect_filled(
                                                face,
                                                egui::CornerRadius {
                                                    nw: 6,
                                                    ne: 6,
                                                    sw: 0,
                                                    se: 0,
                                                },
                                                fill,
                                            );
                                            for (fill_rect, circle_center) in
                                                tab_fillet_shapes(&face)
                                            {
                                                p.rect_filled(fill_rect, 0.0, fill);
                                                p.circle_filled(
                                                    circle_center,
                                                    TAB_FILLET_RADIUS,
                                                    pal.bg_panel,
                                                );
                                            }
                                        } else {
                                            // 非激活：独立圆角与轻描边，避免相邻标签粘连。
                                            p.rect_filled(face, 6.0, fill);
                                            p.rect_stroke(
                                                face,
                                                6.0,
                                                Stroke::new(
                                                    1.0_f32,
                                                    pal.text_faint.gamma_multiply(0.25),
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if dirty {
                                            p.rect_filled(
                                                rect.shrink(1.0),
                                                6.0,
                                                pal.accent.gamma_multiply(if active {
                                                    0.15
                                                } else {
                                                    0.05
                                                }),
                                            );
                                        }
                                        let button_close = self.tab_close_mode.allows_button()
                                            && tab_close_button::show(ui, rect, id, pal).clicked();
                                        let title_rect = if self.tab_close_mode.allows_button() {
                                            egui::Rect::from_min_max(
                                                rect.min,
                                                rect.max - egui::vec2(23.0, 0.0),
                                            )
                                        } else {
                                            rect
                                        };
                                        let (title_rect, split_action) =
                                            self.split_icon(ui, id, title_rect, pal);
                                        paint_tab_title(
                                            &p,
                                            rect,
                                            title_rect,
                                            &title,
                                            if active {
                                                pal.text_main
                                            } else {
                                                pal.text_faint
                                            },
                                        );
                                        if let Some(file) =
                                            self.files.iter().find(|file| file.id == id)
                                        {
                                            paint_recovery_marker(
                                                &p,
                                                rect,
                                                file.disk.auto_save_blocked,
                                            );
                                        }

                                        let mut switch = false;
                                        let mut action = split_action;
                                        if resp.clicked() && !active && action.is_none() {
                                            switch = true;
                                        }
                                        let close_by_double = self.tab_close_mode.allows_double()
                                            && split::double_close(&resp, id);
                                        let close_by_middle = self.tab_close_mode.allows_middle()
                                            && resp.clicked_by(egui::PointerButton::Middle);
                                        if action.is_none()
                                            && (button_close || close_by_double || close_by_middle)
                                        {
                                            action = Some(TabAction::Close(id));
                                        }
                                        resp.context_menu(|menu| {
                                            if let Some(picked) = self.tab_context_menu(menu, id) {
                                                action = Some(picked);
                                            }
                                        });
                                        if switch {
                                            self.active_id = Some(id);
                                            self.selection = None;
                                            self.drag_anchor = None;
                                            self.inspector_popup = None;
                                        }

                                        if let Some(action) = action {
                                            pending_tab_action = Some(action);
                                        }
                                    }

                                    if let (Some(drag_id), Some(slot)) = (dragging_id, hover_slot)
                                        && ui.input(|i| i.pointer.primary_released())
                                    {
                                        self.reorder_normal_tabs(&insert_id(
                                            &others, drag_id, slot,
                                        ));
                                    }
                                    // 手动绘制也要声明内容宽度，标签超出视口时才能横向滚动。
                                    let content_w =
                                        (ids.len() as f32 * tab_step - TAB_GAP).max(0.0);
                                    // Only trailing unused tab-strip space is interactive:
                                    // never tab gaps, overflow, toolbar or a drag target.
                                    let blank_left = origin_x
                                        + content_w
                                        + if ids.is_empty() {
                                            0.0
                                        } else {
                                            TAB_FILLET_RADIUS
                                        };
                                    let blank_right =
                                        (origin_x + tabs_width).min(ui.clip_rect().right());
                                    if blank_right - blank_left >= 24.0
                                        && self.tab_drag.is_none()
                                        && !self.shortcuts_blocked()
                                    {
                                        let blank = egui::Rect::from_min_max(
                                            egui::pos2(blank_left, content_top),
                                            egui::pos2(blank_right, content_top + 38.0),
                                        )
                                        .intersect(ui.clip_rect());
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                egui::Id::new("tab_blank_new_rect"),
                                                blank,
                                            )
                                        });
                                        let response = ui.interact(
                                            blank,
                                            egui::Id::new("tab_blank_new"),
                                            egui::Sense::click(),
                                        );
                                        if tab_clicks::new_tab_double_click(&response, true) {
                                            self.new_document();
                                        }
                                    }
                                    ui.allocate_space(egui::vec2(content_w, 38.0));
                                });
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::new("normal_tabs_viewport"),
                                    (normal_tabs.inner_rect, normal_tabs.state.offset.x),
                                )
                            });
                        });
                    }

                    if !self.vertical_tabs {
                        ui.separator();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.top_toolbar(ui, pal);
                            self.right_controls_w = ui.min_rect().width() + 12.0;
                        });
                    }
                });
            });
        if !self.vertical_tabs {
            self.finish_tab_drag(ctx);
        }
        if let Some(action) = pending_tab_action {
            self.request_tab_action(action);
            ctx.request_repaint();
        }
    }

    /// Inherits direction: horizontal mode is right-to-left, vertical mode
    /// mirrors the same tools left-to-right before the empty new-tab strip.
    fn top_toolbar(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let t = tr(self.lang);
        let menu_button = settings_icon_button(ui, &mut self.show_menu, t.menu, pal);
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("toolbar_menu_rect"), menu_button.rect));
        self.app_menu(ui.ctx(), menu_button.rect, pal);

        if new_file_icon_button(ui, t.new_file, pal).clicked() {
            self.new_document();
        }

        // 单状态图标切换：TXT / 010，无背景融入界面。
        // 可切换时外圈有强调色描边；二进制固定 010，灰显、无描边、点击无效。
        if let Some(file) = self.active() {
            let is_binary = file.is_binary;
            let enabled = !is_binary && file.disk.unavailable.is_none();
            let show_hex = is_binary || file.view == ViewMode::Hex;
            let mut toggled = false;

            let (rect, mut resp) =
                ui.allocate_exact_size(egui::vec2(26.0, 24.0), egui::Sense::click());
            resp = resp.on_hover_text(t.view_toggle);
            let hovered = enabled && resp.hovered();
            if enabled {
                resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            let p = ui.painter();
            if enabled {
                // 外圈高亮描边
                p.rect_stroke(
                    rect,
                    6.0,
                    Stroke::new(
                        if hovered { 1.6_f32 } else { 1.2_f32 },
                        if hovered {
                            pal.accent_hover
                        } else {
                            pal.accent
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                if hovered {
                    p.rect_filled(rect, 6.0, pal.accent.gamma_multiply(0.15));
                }
            }
            let color = if enabled {
                if hovered {
                    pal.accent_hover
                } else {
                    pal.text_main
                }
            } else {
                pal.text_faint
            };
            let label = if show_hex { "010" } else { "TXT" };
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                FontId::monospace(10.5),
                color,
            );
            if resp.clicked() && enabled {
                toggled = true;
            }

            if toggled {
                if let Some(f) = self.active_mut() {
                    f.view = if f.view == ViewMode::Text {
                        ViewMode::Hex
                    } else {
                        ViewMode::Text
                    };
                    f.check_split(ui.ctx());
                }
                self.selection = None;
                self.drag_anchor = None;
            }
        }

        if self.terminal.show_toolbar_button
            && self.active().is_some()
            && terminal::button(ui, pal, self.lang).clicked()
        {
            self.open_terminal(ui.ctx());
        }

        if let Some(file) = self.active_mut()
            && file.view == ViewMode::Text
            && file.draft_text.is_some()
            && !file.in_table()
        {
            // Rendered Markdown has no source TextEdit to wrap,
            // reveal whitespace in or paint marks on. Huge
            // documents fall back to the source editor even in
            // rendered modes, so the controls stay usable then.
            let rendered = markdown::is_markdown(file)
                && file.markdown_mode != markdown::Mode::Source
                && !(file.editor_state.large.active
                    || file
                        .draft_text
                        .as_ref()
                        .is_some_and(|text| large_editor::needs_windowing(text)));
            text_tools::toolbar(ui, file, pal, t, rendered);
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(file) = self.active() else { return };
        if file.disk.unavailable.is_some() {
            return;
        }
        let t = tr(self.lang);
        let info = if file.is_binary {
            t.binary_info(file.bytes.len())
        } else {
            t.characters_info
                .replace("{n}", &file.character_count.to_string())
        };
        let size_label = if file.hex_preview_error.is_some() && !file.bytes_dirty {
            if self.lang == Lang::ZhCn {
                "字节大小不可用".to_owned()
            } else {
                "Byte size unavailable".to_owned()
            }
        } else {
            format_size(file.byte_len() as u64)
        };
        let indicator = self.recovery_indicator(file);
        let path = if !file.path.as_os_str().is_empty() {
            display_path(&file.path)
        } else if let Some(scratch) = &file.scratch_path {
            display_path(scratch)
        } else {
            String::new()
        };
        let path = (!path.is_empty()).then_some(path);
        // Do not reuse the keyboard-shortcut gate here: a running background search
        // or the value popup must not turn the status menus into dead zones.
        let language_enabled = !self.status_controls_blocked() && !file.is_binary;
        let markdown_picker = file.view == ViewMode::Text && markdown::is_markdown(file);
        let table_format = file.table_format();
        let preview = file.in_table();
        let source_enabled = language_enabled && !preview;
        let mut language_change = None;
        let mut tab_change = None;
        let mut ending_change = None;
        let mut encoding_change = None;
        let mut markdown_change = None;
        let mut table_change = None;
        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(14, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Reserve the end of the metadata strip for LF and the view icon,
                    // even with a vertical tab bar in a narrow window.
                    let compact = table_format.is_some() && ui.available_width() < 640.;
                    if file.editor_state.read_only {
                        let label = if self.lang == Lang::ZhCn {
                            "只读"
                        } else {
                            "Read only"
                        };
                        ui.colored_label(pal.accent, label);
                    }
                    if !compact || ui.available_width() >= 400. {
                        language_change = workspace_theme::language_picker(
                            ui,
                            file,
                            self.lang,
                            pal,
                            source_enabled,
                        );
                        ui.separator();
                    }
                    ui.label(RichText::new(&size_label).color(pal.accent).size(12.0));
                    if !compact {
                        ui.separator();
                        ui.label(RichText::new(&info).color(pal.text_faint).size(12.0));
                    }
                    ui.separator();
                    let writable = source_enabled && !file.editor_state.read_only;
                    if file.draft_text.is_some() {
                        encoding_change = encoding_ui::picker(ui, file, self.lang, pal, writable);
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new(t.encoding_binary)
                                    .color(pal.text_faint)
                                    .size(12.0),
                            )
                            .selectable(false),
                        );
                    }
                    if !compact {
                        ui.separator();
                        let cursor_info = if file.editor_state.selected_characters == 0 {
                            t.cursor_line
                                .replace("{n}", &(file.editor_state.cursor_line + 1).to_string())
                        } else {
                            t.selected_characters
                                .replace("{n}", &file.editor_state.selected_characters.to_string())
                        };
                        if table_format.is_some() {
                            // Keep the view icon in place when the cursor label changes to a preview notice.
                            let notice = if self.lang == Lang::ZhCn {
                                "表格视图"
                            } else {
                                "Table view"
                            };
                            let layout = |text| {
                                ui.painter().layout_no_wrap(
                                    text,
                                    FontId::proportional(12.),
                                    pal.text_faint,
                                )
                            };
                            let cursor = layout(cursor_info);
                            let notice = layout(notice.into());
                            let size = cursor.size().max(notice.size());
                            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            let text = if preview { notice } else { cursor };
                            ui.painter().galley(
                                rect.center() - text.size() * 0.5,
                                text,
                                pal.text_faint,
                            );
                        } else {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(cursor_info).color(pal.text_faint).size(12.0),
                                )
                                .selectable(false),
                            );
                        }
                    }
                    if table_format.is_none() || ui.available_width() >= 285. {
                        ui.separator();
                        tab_change =
                            whitespace::picker(ui, self.tab_mode, self.lang, pal, source_enabled);
                    }
                    if file.view == ViewMode::Text && !file.is_binary {
                        ui.separator();
                        ending_change = line_endings::picker(ui, file, self.lang, pal, writable);
                    }
                    if markdown_picker {
                        ui.separator();
                        markdown_change =
                            markdown::picker(ui, file, self.lang, pal, language_enabled);
                    } else if let Some(format) = table_format {
                        ui.separator();
                        table_change =
                            file.table_picker(ui, pal, self.lang, language_enabled, format);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
                        // A quiet 8-point dot: no glow, animation, label or tooltip.
                        ui.painter()
                            .circle_filled(rect.center(), 4.0, indicator.color(pal));
                        if let Some(path) = &path {
                            path_copy_label(ui, path, pal, t.copy_path);
                        } else if let Some(source) = &file.source_path {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(t.temporary_copy)
                                        .color(pal.text_faint)
                                        .size(12.0),
                                )
                                .selectable(false),
                            )
                            .on_hover_text(format!(
                                "{}: {}",
                                t.temporary_copy,
                                source.display()
                            ));
                        }
                    });
                });
            })
            .response
            .on_hover_text(t.lines_info(file.line_count()));
        if let Some(table) = table_change {
            self.set_table_view(ctx, table);
        }
        if let Some(language) = language_change {
            let theme = self.workspace_theme.clone();
            if let Some(file) = self.active_mut() {
                file.language_override = language;
                file.check_split(ctx);
                workspace_theme::configure(file, &theme, pal.dark);
            }
            ctx.request_repaint();
        }
        if let Some(mode) = tab_change {
            self.tab_mode = mode;
        }
        if let Some((reopen, encoding)) = encoding_change {
            self.request_encoding(reopen, encoding);
        }
        if let Some(ending) = ending_change
            && let Some(file) = self.active_mut()
        {
            line_endings::convert(file, ctx, ending);
        }
        if let Some(mode) = markdown_change {
            // Remember the choice for future Markdown files and the next launch.
            self.markdown_mode = mode;
            if let Some(file) = self.active_mut() {
                file.markdown_mode = mode;
                file.markdown.editing = None;
                file.markdown.split_offset = 0.0;
            }
            ctx.request_repaint();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.diagnostics_settings.unlocked {
            self.cache_center_page = false;
            self.updater.diagnostics.open = false;
        }
        if !self.show_settings {
            return;
        }
        let recording = self.shortcut_recording.is_some();
        if recording {
            self.capture_shortcut(ctx);
        }
        let t = tr(self.lang);
        let mut open = self.show_settings;
        let mut done_clicked = false;
        egui::Window::new(RichText::new(t.settings).size(15.0).strong())
            .id(egui::Id::new("system_settings"))
            .fade_in(self.ui_motion && ctx.style().animation_time > 0.)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size(if self.shortcuts_page {
                // The shortcut groups sit two per row; a narrower page keeps the
                // label and its control in one card from drifting apart.
                egui::vec2(
                    (ctx.screen_rect().width() - 56.0).clamp(320.0, 900.0),
                    (ctx.screen_rect().height() - 64.0).max(300.0),
                )
            } else if self.diagnostics.page {
                egui::vec2((ctx.screen_rect().width() - 56.0).clamp(320.0, 1000.0), (ctx.screen_rect().height() - 80.0).clamp(240.0, 620.0))
            } else if self.workspace_theme_page {
                egui::vec2((ctx.screen_rect().width() - 56.0).clamp(320.0, 720.0), (ctx.screen_rect().height() - 100.0).clamp(260.0, 620.0))
            } else if self.about_page {
                egui::vec2((ctx.screen_rect().width() - 56.0).clamp(320.0, 600.0), (ctx.screen_rect().height() - 100.0).clamp(260.0, 520.0))
            } else if self.updater.diagnostics.open {
                egui::vec2((ctx.screen_rect().width() - 56.0).clamp(320.0, 700.0), (ctx.screen_rect().height() - 80.0).clamp(260.0, 620.0))
            } else if self.cache_center_page {
                egui::vec2((ctx.screen_rect().width() - 56.0).clamp(320.0, 780.0), (ctx.screen_rect().height() - 80.0).clamp(260.0, 700.0))
            } else if self.font_page {
                egui::vec2(
                    (ctx.screen_rect().width() - 64.0).clamp(320.0, 660.0),
                    (ctx.screen_rect().height() - 56.0).clamp(260.0, 680.0),
                )
            } else { egui::vec2((ctx.screen_rect().width() - 80.0).clamp(280.0, 540.0), (ctx.screen_rect().height() - 100.0).clamp(180.0, 660.0)) })
            .frame(if !self.shortcuts_page && !self.diagnostics.page && !self.workspace_theme_page && !self.about_page && !self.updater.diagnostics.open && !self.cache_center_page && !self.font_page {
                // The footer owns its symmetric vertical padding; do not add
                // another bottom margin outside it.
                ui_material::floating(pal).inner_margin(egui::Margin { left: 20, right: 20, top: 12, bottom: 0 })
            } else { ui_material::floating(pal).inner_margin(egui::Margin { left: 20, right: 20, top: 12, bottom: 20 }) })
            .show(ctx, |ui| {
                ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
                settings_control_style(ui, pal);
                let zh = self.lang == Lang::ZhCn;
                let subpage = if self.shortcuts_page {
                    Some((t.controls, "shortcuts_back_rect"))
                } else if self.diagnostics.page {
                    Some((if zh { "诊断日志" } else { "Diagnostic logs" }, "diagnostics_back_rect"))
                } else if self.workspace_theme_page {
                    Some((if zh { "全局主题" } else { "Global theme" }, "theme_back_rect"))
                } else if self.font_page {
                    Some((t.workspace_font, "font_back_rect"))
                } else if self.about_page {
                    Some((if zh { "关于 LiteText" } else { "About LiteText" }, "settings_about_back_rect"))
                } else if self.updater.diagnostics.open {
                    Some((if zh { "更新与发布诊断" } else { "Update & release diagnostics" }, "update_diagnostics_back_rect"))
                } else if self.cache_center_page {
                    Some((if zh { "缓存与恢复数据" } else { "Cache & recovery" }, "cache_back_rect"))
                } else { None };
                if let Some((title, back_id)) = subpage {
                    let (back, close) = ui_material::settings_subpage_header(ui, pal, title, zh);
                    // Preserve stable accessibility/test locations across the navigation cleanup.
                    ui.ctx().data_mut(|d| {
                        if let Some(rect) = d.get_temp::<egui::Rect>(egui::Id::new("settings_back_rect")) {
                            d.insert_temp(egui::Id::new(back_id), rect);
                        }
                    });
                    if close { open = false; }
                    if back { self.settings_back(); return; }
                } else if ui_material::settings_header(ui, pal, t.settings,
                    if zh { "打造顺手的编辑环境" } else { "Make your workspace feel right" },
                    if zh { "关闭设置" } else { "Close settings" }) {
                    open = false;
                }
                if self.shortcuts_page {
                    self.shortcuts_ui(ui, pal);
                } else if self.diagnostics.page {
                    self.diagnostics_ui(ui, pal);
                } else if self.workspace_theme_page {
                    self.workspace_theme_ui(ui, pal);
                } else if self.font_page {
                    self.font_ui(ui, pal);
                } else if self.about_page {
                    self.about_ui(ui, pal);
                } else if self.updater.diagnostics.open {
                    self.update_diagnostics_ui(ui, pal);
                } else if self.cache_center_page {
                    self.cache_center_ui(ui, pal);
                } else {
                    let footer_height = 46.0; // 24pt controls + symmetric 8pt padding + 6pt gap
                    // Reserve a thin, always-readable track outside the cards.
                    ui.spacing_mut().scroll = egui::style::ScrollStyle {
                        floating: false, foreground_color: true, bar_width: 5.0, bar_inner_margin: 6.0,
                        ..egui::style::ScrollStyle::solid()
                    };
                    let content_visuals = ui.visuals().clone();
                    let track_ink = opaque_tint(pal.bg_panel, pal.text_faint, 0.52);
                    let widgets = &mut ui.visuals_mut().widgets;
                    for widget in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
                        widget.fg_stroke.color = track_ink;
                    }
                    ui.visuals_mut().extreme_bg_color = opaque_tint(pal.bg_panel, pal.text_faint, 0.07);
                    let scroll = egui::ScrollArea::vertical().id_salt("settings_home_scroll")
                        .max_height((ui.available_height() - footer_height).max(80.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            *ui.visuals_mut() = content_visuals.clone();
                            ui.set_width(ui.available_width());
                            settings_card(ui, pal, |ui| {
                                // Rows already carry the full rhythm; the default
                                // 6pt item spacing would double the gap.
                                ui.spacing_mut().item_spacing.y = SETTINGS_ROW_GAP;
                                section_header(ui, pal, t.general);
                                ui.add_space(4.0);
                                // 标签与控件两端对齐，明暗主题共用自研下拉组件。
                                settings_row(ui, |ui| {
                                    ui.label(RichText::new(t.language).size(13.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let options = Lang::ALL.iter()
                                            .map(|l| (l.native_name().to_owned(), *l)).collect();
                                        if let Some(lang) = dropdown(
                                            ui, pal, egui::Id::new("settings_lang"),
                                            self.lang.native_name().to_owned(), options, SETTINGS_SELECT_WIDTH,
                                        ) {
                                            self.lang = lang;
                                            // Redraw immediately with the new strings; popups
                                            // with fade disabled no longer schedule repaints.
                                            ui.ctx().request_repaint();
                                        }
                                    });
                                });
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "标签栏排布" } else { "Tab bar layout" }).size(13.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let horizontal = if zh { "水平" } else { "Horizontal" };
                                        let vertical = if zh { "垂直" } else { "Vertical" };
                                        let multiline = if zh { "水平动态展开" } else { "Horizontal auto-expand" };
                                        let current = if self.vertical_tabs { vertical } else if self.multiline_tabs { multiline } else { horizontal };
                                        if let Some(value) = dropdown(
                                            ui, pal, egui::Id::new("settings_tab_layout"), current.to_owned(),
                                            vec![(horizontal.to_owned(), 0u8), (vertical.to_owned(), 1u8), (multiline.to_owned(), 2u8)], SETTINGS_SELECT_WIDTH,
                                        ) {
                                            self.vertical_tabs = value == 1;
                                            self.multiline_tabs = value == 2;
                                            self.tab_drag = None;
                                            self.reveal_tab = self.active_id;
                                            ui.ctx().request_repaint();
                                        }
                                    });
                                });
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "草稿首行作为标签标题" } else { "Draft first-line titles" }).size(13.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let options = vec![(if zh { "否" } else { "No" }.to_owned(), false), (if zh { "是" } else { "Yes" }.to_owned(), true)];
                                        if let Some(value) = dropdown(ui, pal, egui::Id::new("settings_draft_first_line_titles"),
                                            if self.draft_first_line_titles { options[1].0.clone() } else { options[0].0.clone() }, options, SETTINGS_SELECT_WIDTH) {
                                            self.draft_first_line_titles = value; ui.ctx().request_repaint();
                                        }
                                    });
                                });
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "编辑器预览视图" } else { "Editor preview" }).size(13.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let options = vec![
                                            (if zh { "动态" } else { "Dynamic" }.to_owned(), minimap::Mode::Dynamic),
                                            (if zh { "常驻" } else { "Persistent" }.to_owned(), minimap::Mode::Persistent),
                                            (if zh { "关闭" } else { "Off" }.to_owned(), minimap::Mode::Off),
                                        ];
                                        let selected = options.iter().find(|(_, mode)| *mode == self.minimap_mode).unwrap().0.clone();
                                        if let Some(value) = dropdown(ui, pal, egui::Id::new("settings_minimap_mode"),
                                            selected, options, SETTINGS_SELECT_WIDTH) {
                                            self.minimap_mode = value; ui.ctx().request_repaint();
                                        }
                                    });
                                });
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "启动时恢复上次会话" } else { "Restore last session" }).size(13.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let options = vec![(if zh { "否" } else { "No" }.to_owned(), false), (if zh { "是" } else { "Yes" }.to_owned(), true)];
                                        if let Some(value) = dropdown(ui, pal, egui::Id::new("settings_restore_session"),
                                            if self.restore_session_on_startup { options[1].0.clone() } else { options[0].0.clone() }, options, SETTINGS_SELECT_WIDTH) {
                                            self.restore_session_on_startup = value;
                                            self.invalidate_recovery_worker();
                                            self.last_recovery = None;
                                            self.recovery_key = None;
                                            ui.ctx().request_repaint();
                                        }
                                    });
                                });
                                if !self.restore_session_on_startup {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh {
                                        "关闭恢复后不会自动打开上次标签；关闭窗口前会提示保存未保存的修改。"
                                    } else {
                                        "With restore off, the previous tabs stay closed and closing the window asks before dropping edits."
                                    }).size(11.0).color(pal.text_faint));
                                }
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "本地文件改动自动保存" } else { "Auto-save local file changes" }).size(13.0))
                                        .on_hover_text(if zh {
                                            "开启后，停止编辑达到指定时间会写回原文件。未命名草稿不会自动另存为；发现外部修改时暂停写入。"
                                        } else {
                                            "When enabled, writes changes to the original file after the idle delay. Skips untitled drafts and files with external changes."
                                        });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let options = vec![
                                            ((if zh { "关闭" } else { "Off" }).to_owned(), 0u32),
                                            ((if zh { "1 秒" } else { "1 second" }).to_owned(), 1u32),
                                            ((if zh { "3 秒" } else { "3 seconds" }).to_owned(), 3u32),
                                            ((if zh { "10 秒" } else { "10 seconds" }).to_owned(), 10u32),
                                        ];
                                        let current = options.iter().find(|(_, value)| *value == self.auto_save_seconds)
                                            .map(|(label, _)| label.clone()).unwrap_or_else(|| options[0].0.clone());
                                        if let Some(value) = dropdown_with_font(ui, pal, egui::Id::new("settings_auto_save"), current, options, SETTINGS_SELECT_WIDTH, cjk_text_font(ui, 13.0)) {
                                            self.auto_save_seconds = value;
                                            self.auto_save_state.clear();
                                            ui.ctx().request_repaint();
                                        }
                                    });
                                });
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "撤销步数" } else { "Undo steps" }).size(13.0));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let input = self.undo_limit_input.get_or_insert_with(|| self.undo_limit.to_string());
                                        let (control, _) = ui.allocate_exact_size(egui::vec2(SETTINGS_SELECT_WIDTH, SETTINGS_ROW_HEIGHT), egui::Sense::hover());
                                        ui_material::control(ui, control, pal, false, ui.rect_contains_pointer(control));
                                        // Symmetric inset keeps the number centered in the
                                        // entire 190-point control even while icons are visible.
                                        let input_rect = control.shrink2(egui::vec2(50.0, 2.0));
                                        let response = ui.put(input_rect,
                                            egui::TextEdit::singleline(input)
                                                .font(FontId::proportional(13.0))
                                                .horizontal_align(egui::Align::Center)
                                                .vertical_align(egui::Align::Center)
                                                .frame(false).margin(egui::Margin::ZERO)
                                                .hint_text("50"))
                                            .on_hover_text(if zh { "20–500 步 · 输入后确认生效" } else { "20–500 steps · Confirm to apply" });
                                        let changed = input.trim().parse::<usize>().ok() != Some(self.undo_limit);
                                        let mut apply = false;
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(egui::Id::new("undo_limit_control_rect"), control);
                                            d.insert_temp(egui::Id::new("undo_limit_input_rect"), response.rect);
                                            d.remove::<egui::Rect>(egui::Id::new("undo_limit_confirm_rect"));
                                            d.remove::<egui::Rect>(egui::Id::new("undo_limit_cancel_rect"));
                                        });
                                        if changed {
                                            for (confirm, offset) in [(false, 36.0), (true, 14.0)] {
                                                let rect = egui::Rect::from_center_size(
                                                    egui::pos2(control.right() - offset, control.center().y), egui::vec2(20.0, 22.0));
                                                let button = ui.interact(rect, egui::Id::new(("undo_limit_action", confirm)), egui::Sense::click())
                                                    .on_hover_text(match (confirm, zh) {
                                                        (true, true) => "确认修改", (false, true) => "取消修改",
                                                        (true, false) => "Apply", (false, false) => "Cancel",
                                                    }).on_hover_cursor(egui::CursorIcon::PointingHand);
                                                let color = if confirm { pal.accent } else if button.hovered() { pal.danger } else { pal.text_faint };
                                                if button.hovered() { ui.painter().rect_filled(rect.shrink(1.0), 4.0, color.gamma_multiply(0.12)); }
                                                let center = rect.center();
                                                let stroke = Stroke::new(1.5_f32, color);
                                                if confirm {
                                                    ui.painter().line_segment([center + egui::vec2(-4.5, 0.0), center + egui::vec2(-1.0, 3.5)], stroke);
                                                    ui.painter().line_segment([center + egui::vec2(-1.0, 3.5), center + egui::vec2(5.0, -3.5)], stroke);
                                                } else {
                                                    ui.painter().line_segment([center - egui::vec2(3.5, 3.5), center + egui::vec2(3.5, 3.5)], stroke);
                                                    ui.painter().line_segment([center + egui::vec2(-3.5, 3.5), center + egui::vec2(3.5, -3.5)], stroke);
                                                }
                                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(if confirm { "undo_limit_confirm_rect" } else { "undo_limit_cancel_rect" }), rect));
                                                if button.clicked() {
                                                    if confirm { apply = true; }
                                                    else { *input = self.undo_limit.to_string(); self.undo_limit_error = None; }
                                                }
                                            }
                                        } else { self.undo_limit_error = None; }
                                        if apply {
                                            match input.trim().parse::<usize>() {
                                                Ok(value) if (20..=500).contains(&value) => {
                                                    self.undo_limit = value;
                                                    *input = value.to_string();
                                                    self.undo_limit_error = None;
                                                }
                                                _ => self.undo_limit_error = Some(if zh {
                                                    "请输入 20 到 500 之间的整数"
                                                } else {
                                                    "Enter an integer from 20 to 500"
                                                }.to_owned()),
                                            }
                                        }
                                    });
                                });
                                if let Some(error) = &self.undo_limit_error {
                                    ui.label(RichText::new(error).size(11.0).color(pal.danger));
                                }
                                settings_row(ui, |ui| {
                                    let zh = self.lang == Lang::ZhCn;
                                    ui.label(RichText::new(if zh { "本地历史版本" } else { "Local history" }).size(13.0))
                                        .on_hover_text(if zh { "保存时在本机保留未加密快照。通过菜单 → 本地历史版本管理和清理。" } else { "Keep unencrypted local snapshots on save. Manage them via Menu → Local history." });
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let options = vec![(if zh { "关闭" } else { "Off" }.to_owned(), false), (if zh { "开启" } else { "On" }.to_owned(), true)];
                                        let current = options[usize::from(self.history_settings.enabled)].0.clone();
                                        if let Some(enabled) = dropdown(ui, pal, egui::Id::new("settings_local_history"), current, options, SETTINGS_SELECT_WIDTH) {
                                            self.history_settings.enabled = enabled;
                                        }
                                    });
                                });
                            });
                            ui.add_space(8.0);
                            settings_card(ui, pal, |ui| {
                                let workspace = ui_material::navigation(ui, pal, t.workspace_theme, ui_material::SettingsIcon::Theme);
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("settings_workspace_theme_rect"), workspace.rect));
                                if workspace.clicked() { self.workspace_theme_page = true; }
                                ui.add_space(4.0);
                                let font = ui_material::navigation(ui, pal, t.workspace_font, ui_material::SettingsIcon::Font);
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("settings_font_rect"), font.rect));
                                if font.clicked() {
                                    self.font_page = true;
                                    self.font_picker = Default::default();
                                    self.font_scan.start();
                                }
                                ui.add_space(4.0);
                                let controls = ui_material::navigation(ui, pal, t.controls, ui_material::SettingsIcon::Shortcuts);
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("settings_shortcuts_rect"), controls.rect));
                                if controls.clicked() { self.shortcuts_page = true; }
                                if self.diagnostics_settings.unlocked {
                                    ui.add_space(4.0);
                                    let diagnostics = ui_material::navigation(ui, pal, if zh { "诊断日志" } else { "Diagnostic logs" }, ui_material::SettingsIcon::Diagnostics);
                                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("settings_diagnostics_rect"), diagnostics.rect));
                                    if diagnostics.clicked() { self.diagnostics.page = true; }
                                }
                            });
                            ui.add_space(SETTINGS_ROW_GAP);
                            settings_card(ui, pal, |ui| {
                                section_header(ui, pal, "Markdown");
                                settings_row(ui, |ui| {
                                    ui.checkbox(&mut self.markdown_remote_images, if self.lang == Lang::ZhCn {
                                        "允许加载 Markdown 网络图片"
                                    } else {
                                        "Allow remote Markdown images"
                                    }).on_hover_text(if self.lang == Lang::ZhCn {
                                        "开启后，预览会向图片所在网站发送请求。"
                                    } else {
                                        "When enabled, previews send requests to image hosts."
                                    });
                                });
                                section_header(ui, pal, if self.lang == Lang::ZhCn { "终端" } else { "Terminal" });
                                self.terminal_settings_ui(ui, pal);
                            });
                            ui.add_space(8.0);
                            settings_card(ui, pal, |ui| {
                                section_header(ui, pal, t.scratch_title);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(t.scratch_desc).size(11.0).color(pal.text_faint),
                                    )
                                    .wrap(),
                                );
                                if let Some(root) = self.scratch_display_root() {
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(root.display().to_string())
                                                .size(11.0)
                                                .color(pal.text_main)
                                                .monospace(),
                                        )
                                        .wrap(),
                                    );
                                }
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button(t.scratch_choose).clicked() {
                                        let mut dialog = rfd::FileDialog::new().set_title(t.scratch_title);
                                        if let Some(root) = self.scratch_display_root() {
                                            dialog = dialog.set_directory(root);
                                        }
                                        if let Some(directory) = dialog.pick_folder() {
                                            self.scratch_dir = Some(directory);
                                            // Move existing mirrors into the new directory.
                                            self.scratch_flush(None, true);
                                        }
                                    }
                                    if self.diagnostics_settings.unlocked {
                                        let cache = ui.button(if self.lang == Lang::ZhCn { "缓存与恢复数据…" } else { "Cache & recovery…" });
                                        ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("settings_cache_center_rect"),cache.rect));
                                        if cache.clicked() {self.cache_center_page=true;}
                                    } else {
                                        ui.ctx().data_mut(|d|d.remove::<egui::Rect>(egui::Id::new("settings_cache_center_rect")));
                                    }
                                    let open_folder = ui.button(t.open_folder);
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::new("scratch_open_folder_rect"),
                                            open_folder.rect,
                                        );
                                    });
                                    if open_folder.clicked()
                                        && let Some(root) = self.scratch_display_root()
                                        && let Err(error) = open_directory(&root)
                                    {
                                        self.io_error = Some(format!(
                                            "{}: {error}",
                                            tr(self.lang).open_folder
                                        ));
                                    }
                                    if self.scratch_dir.is_some() && ui.button(t.scratch_reset).clicked() {
                                        self.scratch_dir = None;
                                        self.scratch_flush(None, true);
                                    }
                                });
                            });
                            ui.add_space(8.0);
                            ui.add_space(8.0);
                            settings_card(ui, pal, |ui| {
                                section_header(ui, pal, if self.lang == Lang::ZhCn { "应用更新" } else { "App updates" });
                                self.update_settings_ui(ui, pal);
                            });
                        });
                    *ui.visuals_mut() = content_visuals;
                    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("settings_home_scroll_rect"), scroll.inner_rect));
                    let more_below = scroll.state.offset.y + scroll.inner_rect.height() + 1.0 < scroll.content_size.y;
                    self.settings_footer(ui, pal, more_below);
                }
            });
        if !recording
            && shortcuts::take_binding(ctx, self.shortcut_keys.binding(shortcuts::Action::Settings))
        {
            done_clicked = true;
        }
        if !recording
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            && !self.settings_back()
        {
            done_clicked = true;
        }
        self.show_settings = open && !done_clicked;
        if !self.show_settings
            && let Err(error) = self.save_preferences(true)
        {
            self.io_error = Some(format!("Unable to save preferences: {error}"));
        }
        if !self.show_settings {
            self.shortcut_recording = None;
            self.shortcut_error = None;
            if self.font_page {
                self.font_picker = Default::default();
                self.font_previews.clear();
            }
            self.diagnostics.reset_clicks();
        }
        if self.applied.as_ref() != Some(&self.workspace_theme.palette(ctx.system_theme())) {
            ctx.request_repaint();
        }
    }

    /// Return from the active settings page without closing or saving the modal.
    fn settings_back(&mut self) -> bool {
        if self.shortcuts_page {
            self.shortcuts_page = false;
            self.shortcut_recording = None;
            self.shortcut_error = None;
            self.shortcut_conflict = None;
        } else if self.diagnostics.page {
            self.diagnostics.page = false;
        } else if self.workspace_theme_page {
            self.workspace_theme_page = false;
        } else if self.font_page {
            if std::mem::take(&mut self.font_picker.license) {
                return true;
            }
            self.font_page = false;
            self.font_previews.clear();
        } else if self.about_page {
            self.about_page = false;
        } else if self.updater.diagnostics.open {
            self.updater.diagnostics.open = false;
        } else if self.cache_center_page {
            self.cache_center_page = false;
        } else {
            return false;
        }
        true
    }

    fn apply_font_choice(&self, ctx: &egui::Context) {
        self.font_roles.apply(ctx);
        ctx.request_repaint();
    }

    /// 系统设置 → 工作区字体：直接按用途选择和预览字体。
    fn font_ui(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let zh = self.lang == Lang::ZhCn;
        let t = tr(self.lang);
        if self.font_picker.license {
            self.font_license(ui);
            return;
        }
        let compact = ui.available_height() < 450.;
        settings_card(ui, pal, |ui| {
            if compact {
                ui.spacing_mut().item_spacing.y = 3.;
            }
            self.font_role_cards(ui, pal, compact);
            if !compact {
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(t.font_size).size(13.0))
                    .on_hover_text(t.font_size_desc);
                if compact {
                    self.font_size_control(ui, pal, false);
                    ui.add_space(14.);
                    self.text_spacing.picker(ui, zh);
                } else {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.font_size_control(ui, pal, true);
                    });
                }
            });
            if !compact {
                self.text_spacing.picker(ui, zh);
            }
            self.line_spacing.picker(ui, zh);
            self.font_input_controls(ui, pal);
            let font = self.font_preview_id(ui);
            self.text_spacing
                .preview(ui, zh, font, pal, self.typing_feel);
        });
        self.font_list(ui, pal);
    }

    fn font_size_control(&mut self, ui: &mut egui::Ui, pal: &Palette, show_shortcut: bool) {
        let reverse = ui.layout().main_dir() == egui::Direction::RightToLeft;
        let adjust = |ui: &mut egui::Ui, increase: bool| {
            let (label, id) = if increase {
                ("+", "font_size_plus_rect")
            } else {
                ("−", "font_size_minus_rect")
            };
            let response = ui.add(egui::Button::new(label).min_size(egui::vec2(26.0, 22.0)));
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(id), response.rect));
            response.clicked()
        };
        let first = adjust(ui, reverse);
        let value = ui.add(
            egui::DragValue::new(&mut self.workspace_font_size)
                .speed(1.0)
                .range(MIN_WORKSPACE_FONT_SIZE..=MAX_WORKSPACE_FONT_SIZE)
                .fixed_decimals(0),
        );
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("font_size_value_rect"), value.rect));
        let second = adjust(ui, !reverse);
        if first || second {
            let step = if first == reverse { 1. } else { -1. };
            self.workspace_font_size = (self.workspace_font_size + step)
                .clamp(MIN_WORKSPACE_FONT_SIZE, MAX_WORKSPACE_FONT_SIZE);
        }
        if first || second || value.changed() {
            ui.ctx().request_repaint();
        }
        if !show_shortcut {
            return;
        }
        let mac = ui.ctx().os() == egui::os::OperatingSystem::Mac;
        ui.label(
            RichText::new(if mac {
                "\u{2318} + / \u{2318} \u{2212}"
            } else {
                "Ctrl + / Ctrl \u{2212}"
            })
            .size(11.0)
            .color(pal.text_faint),
        );
    }

    fn font_input_controls(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let zh = self.lang == Lang::ZhCn;
        settings_row(ui, |ui| {
            let label = if zh {
                "文字删除特效"
            } else {
                "Text deletion effects"
            };
            ui.label(RichText::new(label).size(13.0)).on_hover_text(if zh {
                    "删除文字时从右向左擦除；输入保持正常，编辑立即生效。仅源文本编辑区。"
                } else {
                    "Wipe deleted text from right to left; normal typing and immediate editing. Source editors only."
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let options = vec![
                    (if zh { "否" } else { "No" }.to_owned(), false),
                    (if zh { "是" } else { "Yes" }.to_owned(), true),
                ];
                let current = options[usize::from(self.typing_effects)].0.clone();
                if let Some(value) = dropdown(
                    ui,
                    pal,
                    egui::Id::new("settings_typing_effects"),
                    current,
                    options,
                    SETTINGS_SELECT_WIDTH,
                ) {
                    self.typing_effects = value;
                    ui.ctx().request_repaint();
                }
            });
        });
        self.typing_feel.picker(ui, zh, pal);
    }

    fn font_list(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let t = tr(self.lang);
        self.font_scan.poll();
        let Some(fonts) = self.font_scan.list() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(t.font_scanning)
                        .size(13.0)
                        .color(pal.text_faint),
                );
            });
            ui.ctx().request_repaint();
            return;
        };
        let visible = self.installed_browser(ui, &fonts, pal);
        let choice = self.selected_installed();
        self.font_scroll()
            .show_rows(ui, 26., visible.len().max(1), |ui, rows| {
                ui.set_min_width(ui.available_width());
                if visible.is_empty() {
                    ui.label(
                        RichText::new(self.empty_fonts())
                            .size(12.0)
                            .color(pal.text_faint),
                    );
                    return;
                }
                let sample_groups = ["【简中 繁體】", "[Eng 01]", "[良い]", "[한국인]"];
                for &index in &visible[rows] {
                    let font = &fonts[index];
                    let selected = choice.as_ref().is_some_and(|choice| {
                        choice.family == font.family
                            && choice.path == font.path
                            && choice.index == font.index
                    });
                    // Both the name and the sample are painted with the font
                    // itself (rasterized once, cached, tinted by theme), so the
                    // row is a real preview. Fonts that cannot render their own
                    // name fall back to a plain label.
                    let (rect, row) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 26.0),
                        egui::Sense::click(),
                    );
                    let row = row
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_ui_at_pointer(|ui| {
                            ui.label(font.path.display().to_string());
                        });
                    // Rasterizing reads the font file; only do it for rows
                    // that are actually on screen.
                    if ui.is_rect_visible(rect) {
                        let painter = ui.painter_at(rect);
                        if selected {
                            painter.rect_filled(
                                rect,
                                4.0,
                                crate::opaque_tint(pal.bg_panel, pal.accent, 0.28),
                            );
                        } else if row.hovered() {
                            painter.rect_filled(rect, 4.0, pal.bg_elevated);
                        }
                        const HEIGHT: f32 = 15.0;
                        const LEFT: f32 = 10.0;
                        const GAP: f32 = 14.0;
                        let max_width = (rect.width() - LEFT * 2.0).max(40.0);
                        let name = self.font_previews.texture(
                            ui.ctx(),
                            &font.family,
                            &font.path,
                            font.index,
                        );
                        let left = rect.left() + LEFT;
                        let name_width = if let Some(handle) = &name {
                            let mut size = egui::vec2(handle.aspect_ratio() * HEIGHT, HEIGHT);
                            if size.x > max_width {
                                size *= max_width / size.x;
                            }
                            let image = egui::Rect::from_min_size(
                                egui::pos2(left, rect.center().y - size.y * 0.5),
                                size,
                            );
                            painter.image(
                                handle.id(),
                                image,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                pal.text_main,
                            );
                            size.x
                        } else {
                            let galley = painter.layout_no_wrap(
                                font.family.clone(),
                                egui::FontId::proportional(13.0),
                                pal.text_main,
                            );
                            let width = galley.size().x.min(max_width);
                            painter.galley(
                                egui::pos2(left, rect.center().y - galley.size().y * 0.5),
                                galley,
                                pal.text_main,
                            );
                            width
                        };
                        // The sample sits after the name, in the same font. It is
                        // dropped only when there is no room or the font lacks the
                        // sample glyphs (the name alone still identifies the row).
                        let sample_left = left + name_width + GAP;
                        let mut cursor = sample_left;
                        let sample_room = rect.right() - LEFT - sample_left;
                        if sample_room > 30.0 {
                            let gap = 6.0;
                            let mut remaining = sample_room;
                            for sample in sample_groups {
                                let Some(handle) = self.font_previews.texture(
                                    ui.ctx(),
                                    sample,
                                    &font.path,
                                    font.index,
                                ) else {
                                    continue;
                                };
                                if remaining <= 20.0 {
                                    break;
                                }
                                let mut size = egui::vec2(handle.aspect_ratio() * HEIGHT, HEIGHT);
                                if size.x > remaining {
                                    size *= remaining / size.x;
                                }
                                let image = egui::Rect::from_min_size(
                                    egui::pos2(cursor, rect.center().y - size.y * 0.5),
                                    size,
                                );
                                painter.image(
                                    handle.id(),
                                    image,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    pal.text_main,
                                );
                                cursor += size.x + gap;
                                remaining -= size.x + gap;
                            }
                        }
                    }
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new(("font_row", font.family.clone())), rect)
                    });
                    if row.clicked() && !selected {
                        self.select_installed(ui.ctx(), font);
                    }
                }
            });
    }
}

// ---------------------------------------------------------------------------
// 通用组件
// ---------------------------------------------------------------------------

/// Settings need visible form controls, unlike the transparent editor toolbar.
fn settings_control_style(ui: &mut egui::Ui, pal: &Palette) {
    let style = ui.style_mut();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.interact_size.y = 32.0;
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.icon_width = 14.0;
    style.spacing.icon_width_inner = 9.0;
    style.spacing.icon_spacing = 6.0;
    style.visuals.override_text_color = Some(pal.text_main);
    style.visuals.extreme_bg_color = pal.bg_inset;
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.noninteractive,
    ] {
        widget.bg_fill = pal.bg_panel;
        widget.weak_bg_fill = pal.bg_panel;
        widget.corner_radius = egui::CornerRadius::same(7);
        widget.bg_stroke = Stroke::new(1.0_f32, opaque_tint(pal.bg_window, pal.text_faint, 0.22));
        widget.fg_stroke = Stroke::new(1.4_f32, pal.text_main);
    }
    for widget in [
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        widget.bg_fill = opaque_tint(pal.bg_window, ui_material::accent(pal), 0.09);
        widget.weak_bg_fill = widget.bg_fill;
        widget.corner_radius = egui::CornerRadius::same(7);
        widget.bg_stroke = Stroke::new(
            1.0_f32,
            opaque_tint(pal.bg_window, ui_material::accent(pal), 0.65),
        );
        widget.fg_stroke = Stroke::new(1.5_f32, pal.text_main);
    }
}

fn settings_card(ui: &mut egui::Ui, pal: &Palette, content: impl FnOnce(&mut egui::Ui)) {
    ui_material::card(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
}

/// 设置分组标题。
fn section_header(ui: &mut egui::Ui, pal: &Palette, title: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title)
            .size(13.0)
            .strong()
            .color(pal.text_main),
    );
    ui.add_space(2.0);
}

/// Blend two colors and keep the result fully opaque. `Color32::gamma_multiply`
/// also multiplies alpha, which turns any "tint over text" into a window that
/// lets the text underneath show through.
fn opaque_tint(bg: Color32, fg: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let blend = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(
        blend(bg.r(), fg.r()),
        blend(bg.g(), fg.g()),
        blend(bg.b(), fg.b()),
    )
}

/// 现代胶囊按钮：primary 为强调色实底，secondary 为安静幽灵样式。
fn pill_button(ui: &mut egui::Ui, label: &str, primary: bool, pal: &Palette) -> egui::Response {
    let text_color = if primary {
        Color32::WHITE
    } else {
        pal.text_main
    };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), text_color);
    let size = egui::vec2(galley.size().x + 28.0, (galley.size().y + 10.0).max(26.0));
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let hover = ui_motion::hover(ui, &resp);
    let fill = if primary {
        pal.accent.lerp_to_gamma(pal.accent_hover, hover)
    } else {
        pal.bg_elevated.gamma_multiply(hover)
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, size.y * 0.5, fill);
    }
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, text_color);
    resp
}

/// 极简单页纸图标：细线轮廓与右上折角。
fn new_file_icon_button(ui: &mut egui::Ui, tooltip: &str, pal: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(30.0, 26.0), egui::Sense::click());
    let resp = resp
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover = ui_motion::hover(ui, &resp);
    let color = pal.text_faint.lerp_to_gamma(pal.accent_hover, hover);
    let p = ui.painter();
    if hover > 0. {
        p.rect_filled(rect, 6.0, pal.bg_elevated.gamma_multiply(hover));
    }
    let icon = egui::Rect::from_center_size(rect.center(), egui::vec2(14.0, 18.0));
    let fold = 4.0;
    let stroke = Stroke::new(1.4_f32, color);
    p.add(egui::Shape::closed_line(
        vec![
            icon.left_top(),
            icon.right_top() - egui::vec2(fold, 0.0),
            icon.right_top() + egui::vec2(0.0, fold),
            icon.right_bottom(),
            icon.left_bottom(),
        ],
        stroke,
    ));
    p.add(egui::Shape::line(
        vec![
            icon.right_top() - egui::vec2(fold, 0.0),
            icon.right_top() + egui::vec2(-fold, fold),
            icon.right_top() + egui::vec2(0.0, fold),
        ],
        stroke,
    ));
    resp
}

fn app_menu_separator(ui: &mut egui::Ui, pal: &Palette) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(rect.left() + 4.0, rect.center().y),
            egui::pos2(rect.right() - 4.0, rect.center().y),
        ],
        Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.55)),
    );
}

fn app_menu_row(ui: &mut egui::Ui, label: &str, active: bool, pal: &Palette) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover = ui_motion::hover(ui, &resp);
    if hover > 0. || active {
        ui.painter().rect_filled(
            rect,
            5.0,
            if active {
                pal.bg_elevated
            } else {
                pal.bg_elevated.gamma_multiply(hover)
            },
        );
    }
    let font = FontId::proportional(13.0);
    let color = if !ui.is_enabled() {
        pal.text_faint
    } else if active {
        pal.accent
    } else {
        pal.text_main
    };
    let padding = app_menu_padding(ui, pal);
    let layout = |text: &str| tool_ui::caption_galley(ui, text, font.clone(), color, f32::INFINITY);
    let text = elide_tab_title(label, (rect.width() - 2.0 * padding).max(0.0), |text| {
        layout(text).size().x
    });
    let galley = layout(&text);
    ui.painter_at(rect).galley(
        egui::pos2(
            rect.left() + padding,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
    resp
}

fn app_menu_padding(ui: &egui::Ui, pal: &Palette) -> f32 {
    // Six points are already provided by the menu frame on each side.
    (ui.painter()
        .layout_no_wrap("字".to_owned(), FontId::proportional(13.0), pal.text_main)
        .size()
        .x
        - 6.0)
        .max(0.0)
}

fn app_menu_width(ui: &egui::Ui, labels: &[&str], pal: &Palette) -> f32 {
    labels
        .iter()
        .map(|label| {
            tool_ui::caption_galley(
                ui,
                label,
                FontId::proportional(13.),
                pal.text_main,
                f32::INFINITY,
            )
            .size()
            .x
        })
        .fold(0.0f32, f32::max)
        + 2.0 * app_menu_padding(ui, pal)
}

/// 设置“调节杆”图标按钮。painter 矢量绘制。
fn settings_icon_button(
    ui: &mut egui::Ui,
    open: &mut bool,
    tooltip: &str,
    pal: &Palette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(28.0, 24.0), egui::Sense::click());
    let resp = resp
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    let active = *open;
    let hover = ui_motion::hover(ui, &resp);
    if hover > 0. {
        ui.painter()
            .rect_filled(rect, 6.0, pal.bg_elevated.gamma_multiply(hover));
    }
    if active {
        ui.painter()
            .rect_filled(rect, 6.0, pal.accent.gamma_multiply(0.25));
    }

    let color = if active {
        pal.accent
    } else {
        pal.text_faint.lerp_to_gamma(pal.text_main, hover)
    };
    let stroke = Stroke::new(1.6_f32, color);
    let p = ui.painter();

    // 三条横线 + 错落的圆点，模拟设置滑杆
    for i in 0..3 {
        let y = rect.top() + rect.height() * (0.28 + 0.22 * i as f32);
        let left = egui::pos2(rect.left() + 5.0, y);
        let right = egui::pos2(rect.right() - 5.0, y);
        p.line_segment([left, right], stroke);
        let knob_x = match i {
            0 => rect.left() + rect.width() * 0.62,
            1 => rect.left() + rect.width() * 0.34,
            _ => rect.left() + rect.width() * 0.70,
        };
        p.circle_filled(egui::pos2(knob_x, y), 2.6, color);
    }

    if resp.clicked() {
        *open = !*open;
    }
    resp
}

// ---------------------------------------------------------------------------
// HEX 工具栏与 Data Inspector
// ---------------------------------------------------------------------------

impl LiteTextApp {
    /// HEX 模式底部工具栏：显示选项、只读查找与偏移跳转。
    fn hex_toolbar(&mut self, ctx: &egui::Context, pal: &Palette) {
        let t = tr(self.lang);
        egui::TopBottomPanel::bottom("hex_toolbar")
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let upper = self.hex_upper;
                    if toolbar_toggle(ui, self.hex_upper, t.hex_case, pal, move |p, r, c| {
                        let label = if upper { "AA" } else { "aa" };
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            label,
                            FontId::monospace(12.0),
                            c,
                        );
                    })
                    .clicked()
                    {
                        self.hex_upper = !self.hex_upper;
                    }
                    if toolbar_toggle(ui, self.dim_zeros, t.dim_zeros, pal, |p, r, c| {
                        let dim =
                            Color32::from_rgba_premultiplied(c.r() / 3, c.g() / 3, c.b() / 3, 255);
                        p.text(
                            r.center() - egui::vec2(4.5, 0.0),
                            egui::Align2::CENTER_CENTER,
                            "0",
                            FontId::monospace(12.0),
                            dim,
                        );
                        p.text(
                            r.center() + egui::vec2(4.5, 0.0),
                            egui::Align2::CENTER_CENTER,
                            "0",
                            FontId::monospace(12.0),
                            c,
                        );
                    })
                    .clicked()
                    {
                        self.dim_zeros = !self.dim_zeros;
                    }
                    if toolbar_toggle(ui, !self.show_ascii, t.toggle_ascii, pal, |p, r, c| {
                        p.text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            "A",
                            FontId::proportional(12.0),
                            c,
                        );
                        p.line_segment(
                            [
                                egui::pos2(r.left() + 6.0, r.bottom() - 6.0),
                                egui::pos2(r.right() - 6.0, r.top() + 6.0),
                            ],
                            Stroke::new(1.4_f32, c),
                        );
                    })
                    .clicked()
                    {
                        self.show_ascii = !self.show_ascii;
                    }
                    if toolbar_toggle(ui, self.show_invisible, t.show_invisible, pal, |p, r, c| {
                        let dim =
                            Color32::from_rgba_premultiplied(c.r() / 2, c.g() / 2, c.b() / 2, 255);
                        for (dx, filled) in [(-8.0, true), (0.0, false), (8.0, true)] {
                            let center = r.center() + egui::vec2(dx, 0.0);
                            if filled {
                                p.circle_filled(center, 2.0, dim);
                            } else {
                                p.circle_stroke(center, 3.0, Stroke::new(1.4_f32, c));
                            }
                        }
                    })
                    .clicked()
                    {
                        self.show_invisible = !self.show_invisible;
                    }
                    self.hex_navigation(ui, pal);
                });
            });
    }

    /// HEX 模式右侧 Data Inspector：按选中起始字节的小端序解释。
    /// 面板边距与 HEX 表头一致，标题与 "Address" 表头同行对齐。
    fn data_inspector(&mut self, ctx: &egui::Context, pal: &Palette) {
        let t = tr(self.lang);
        let Some(active_id) = self.active_id else {
            return;
        };
        let Some(file) = self.files.iter().find(|f| f.id == active_id) else {
            return;
        };
        let selection = self.selection;

        // 拖拽调宽上限：面板左缘最多到达 ASCII 列完整显示内容的右缘 + 20px
        // （字符列：10 地址 + 49 十六进制 + 1 中缝 + 16 ASCII = 76）
        let probe = ctx.fonts(|f| {
            f.layout_no_wrap(
                "0000000000".to_owned(),
                FontId::monospace(self.workspace_font_size - 0.5),
                Color32::WHITE,
            )
        });
        let char_w = probe
            .rows
            .first()
            .and_then(|r| {
                let g = &r.glyphs;
                (g.len() >= 2).then(|| g[1].pos.x - g[0].pos.x)
            })
            .unwrap_or(8.0);
        let ascii_right = 14.0 + 76.0 * char_w;
        let min_width = 180.0;
        let max_width = (ctx.screen_rect().width() - ascii_right - 40.0).max(min_width);
        let width = self.inspector_width.clamp(min_width, max_width);

        egui::SidePanel::right("data_inspector")
            .exact_width(width)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .inner_margin(egui::Margin::symmetric(14, 4)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(t.data_inspector)
                        .size(13.0)
                        .strong()
                        .color(pal.text_faint),
                );
                ui.separator();
                ui.add_space(2.0);

                let bytes = &file.bytes;
                let start = selection.map(|(s, _)| s).unwrap_or(0);
                let count = selection.map(|(s, e)| e - s + 1).unwrap_or(0);

                // 小端序读取 n 字节
                let le = |n: usize| -> Option<u128> {
                    (start + n <= bytes.len()).then(|| {
                        (0..n)
                            .rev()
                            .fold(0u128, |acc, i| (acc << 8) | bytes[start + i] as u128)
                    })
                };
                // 纵向滚动兜底：行数较多时面板内可滚动
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // 值行：一行一个类型，超宽省略，双击弹窗，右键复制值
                        macro_rules! row {
                            ($label:expr, $value:expr) => {
                                if let Some((value, pos)) =
                                    inspector_value_row(ui, pal, t, $label, $value, char_w)
                                {
                                    self.inspector_popup = Some(value);
                                    self.popup_pos = Some(pos);
                                }
                            };
                        }

                        row!(
                            "Offset",
                            if bytes.is_empty() {
                                None
                            } else {
                                Some(format!("{start:08X}"))
                            }
                        );
                        row!("u8", le(1).map(|v| (v as u8).to_string()));
                        row!("i8", le(1).map(|v| (v as i8).to_string()));
                        row!("u16", le(2).map(|v| (v as u16).to_string()));
                        row!("i16", le(2).map(|v| (v as i16).to_string()));
                        row!("u32", le(4).map(|v| (v as u32).to_string()));
                        row!("i32", le(4).map(|v| (v as i32).to_string()));
                        row!("f32", le(4).map(|v| f32::from_bits(v as u32).to_string()));
                        row!("u64", le(8).map(|v| (v as u64).to_string()));
                        row!("i64", le(8).map(|v| (v as i64).to_string()));
                        row!("f64", le(8).map(|v| f64::from_bits(v as u64).to_string()));
                        row!("Length", Some(format!("{count}")));

                        // 选中字节的字符串预览
                        ui.add_space(8.0);
                        let full: Option<String> = if count > 0 && start + count <= bytes.len() {
                            Some(String::from_utf8_lossy(&bytes[start..start + count]).into_owned())
                        } else {
                            None
                        };
                        row!("String", full);
                    });

                // 自研宽度调节：面板左缘拖拽条（注册在内容之上，不会被内容抢事件）
                let content_left = ui.min_rect().left();
                let strip = egui::Rect::from_min_max(
                    egui::pos2(content_left - 4.0, ui.min_rect().top()),
                    egui::pos2(content_left + 4.0, ui.max_rect().bottom()),
                );
                let divider = ui.interact(
                    strip,
                    egui::Id::new("inspector_divider"),
                    egui::Sense::drag(),
                );
                if divider.hovered() || divider.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeWest);
                    ui.painter().line_segment(
                        [
                            egui::pos2(content_left, strip.top()),
                            egui::pos2(content_left, strip.bottom()),
                        ],
                        Stroke::new(1.5_f32, pal.accent),
                    );
                }
                if divider.dragged() {
                    // 面板在右侧：向右拖 = 变窄
                    self.inspector_width =
                        (self.inspector_width - divider.drag_delta().x).clamp(min_width, max_width);
                }
            });
    }

    /// Inspector 双击弹出的完整内容窗口：可全选复制，或一键复制。
    /// 点击窗口外部自动关闭。
    fn inspector_popup_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(value) = self.inspector_popup.clone() else {
            self.popup_opened_at = None;
            return;
        };
        // 记录打开时刻：防止打开弹窗的那次双击立即触发"点击外部关闭"
        let now = ctx.input(|i| i.time);
        if self.popup_opened_at.is_none() {
            self.popup_opened_at = Some(now);
        }
        let t = tr(self.lang);
        // 淡入 + 上滑动画：fade ∈ [0,1]
        let fade = self
            .popup_opened_at
            .map(|opened| (((now - opened) / 0.15).clamp(0.0, 1.0)) as f32)
            .unwrap_or(1.0);
        // 弹窗位置跟随双击点（限制在屏幕范围内）
        let screen = ctx.screen_rect();
        let pos = self
            .popup_pos
            .map(|p| {
                egui::pos2(
                    (p.x - 20.0).clamp(screen.left() + 8.0, screen.right() - 368.0),
                    (p.y + 8.0).clamp(screen.top() + 46.0, screen.bottom() - 120.0),
                )
            })
            .unwrap_or(egui::pos2(
                screen.center().x - 180.0,
                screen.bottom() - 160.0,
            ));
        let mut copy = false;
        let slide = (1.0 - fade) * 10.0;
        let window_response = egui::Window::new(RichText::new(t.value_detail).size(14.0).strong())
            .fixed_pos(egui::pos2(pos.x, pos.y + slide))
            .pivot(egui::Align2::LEFT_TOP)
            .collapsible(false)
            .resizable(false)
            .fixed_size([360.0, 0.0])
            .frame(
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .corner_radius(10.0)
                    .stroke(Stroke::new(1.0_f32, pal.bg_elevated))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.set_opacity(fade);
                // 可选中、自动换行的完整内容
                ui.add(
                    egui::Label::new(
                        RichText::new(&value)
                            .size(12.5)
                            .color(pal.text_main)
                            .monospace(),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                if pill_button(ui, t.copy, true, pal).clicked() {
                    ui.ctx().copy_text(value.clone());
                    copy = true;
                }
            });
        let window_rect = window_response.map(|r| r.response.rect);

        // 点击外部关闭（打开后 0.3 秒内不判定，防误触）
        let click_outside = ctx.input(|i| i.pointer.any_click())
            && ctx
                .input(|i| i.pointer.interact_pos())
                .and_then(|p| window_rect.map(|r| !r.contains(p)))
                .unwrap_or(false)
            && self
                .popup_opened_at
                .is_some_and(|opened| now - opened > 0.3);
        if copy || click_outside {
            self.inspector_popup = None;
            self.popup_opened_at = None;
        }
    }
}

/// Inspector 值行：标签与值同行；超宽按面板宽度省略；
/// 双击返回完整值（由调用方弹窗展示）；右键"复制值"复制完整内容。
fn inspector_value_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    t: &i18n::Strings,
    label: &str,
    value: Option<String>,
    char_w: f32,
) -> Option<(String, egui::Pos2)> {
    let mut popup: Option<(String, egui::Pos2)> = None;
    ui.horizontal(|ui| {
        ui.monospace(RichText::new(label).size(12.0).color(pal.text_faint));
        ui.add_space(4.0);
        let Some(full) = value else {
            ui.monospace(RichText::new("—").size(12.0).color(pal.text_faint));
            return;
        };

        // 值显示宽度 ≈ 剩余宽度
        let max_chars = (((ui.available_width() - 8.0) / char_w) as usize).max(6);
        let truncated = full.chars().count() > max_chars;
        let display = if truncated {
            let mut s: String = full.chars().take(max_chars.saturating_sub(1)).collect();
            s.push('…');
            s
        } else {
            full.clone()
        };

        let resp = ui.monospace(RichText::new(display).size(12.0).color(pal.text_main));
        let resp = if truncated {
            resp.on_hover_text(t.value_hint)
        } else {
            resp
        };
        if resp.double_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            popup = Some((full.clone(), pos));
        }
        resp.context_menu(|menu| {
            if menu.button(t.copy_value).clicked() {
                ui.ctx().copy_text(full.clone());
                menu.close_menu();
            }
        });
    });
    popup
}

/// 自研下拉选择框：芯片按钮 + 自绘弹层，颜色全部取自调色板（明暗主题一致）。
/// 返回用户点选的新值。
pub(crate) const SETTINGS_SELECT_WIDTH: f32 = 190.0;
/// Uniform rhythm for every settings row.
const SETTINGS_ROW_HEIGHT: f32 = 32.0;
const SETTINGS_ROW_GAP: f32 = 5.0;

/// Every settings row keeps the same height and label/control alignment, so
/// short and long rows no longer alternate between cramped and airy spacing.
fn settings_row(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    let width = ui.available_width();
    let stacked = width < 450.0;
    ui.allocate_ui_with_layout(
        egui::vec2(width, SETTINGS_ROW_HEIGHT),
        if stacked {
            egui::Layout::top_down(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Center)
        },
        |ui| {
            ui.set_min_width(width);
            body(ui);
        },
    );
}

/// Digits and Chinese units share this family so mixed labels keep one
/// baseline. Falls back to the default proportional stack without a CJK face.
fn cjk_text_font(ui: &egui::Ui, size: f32) -> FontId {
    let registered = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(egui::Id::new("cjktext_fonts")))
        .unwrap_or(false);
    if registered {
        FontId::new(size, egui::FontFamily::Name("cjktext".into()))
    } else {
        FontId::proportional(size)
    }
}

fn dropdown<S: Clone + PartialEq + 'static>(
    ui: &mut egui::Ui,
    pal: &Palette,
    id: egui::Id,
    selected: String,
    options: Vec<(String, S)>,
    width: f32,
) -> Option<S> {
    dropdown_with_font(
        ui,
        pal,
        id,
        selected,
        options,
        width,
        FontId::proportional(13.0),
    )
}

fn dropdown_with_font<S: Clone + PartialEq + 'static>(
    ui: &mut egui::Ui,
    pal: &Palette,
    id: egui::Id,
    selected: String,
    options: Vec<(String, S)>,
    width: f32,
    font: FontId,
) -> Option<S> {
    let mut picked: Option<S> = None;
    let open = ui.memory(|m| m.is_popup_open(id));

    // 芯片按钮：选中值 + 下拉三角
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, SETTINGS_ROW_HEIGHT), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.ctx()
        .data_mut(|d| d.insert_temp(id.with("button_rect"), rect));
    let p = ui.painter();
    // `gamma_multiply` also scales alpha; an "open" chip that is 75% transparent
    // shows the card/document behind it, so use an opaque tint instead.
    ui_material::control(ui, rect, pal, open, resp.hovered());
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        &selected,
        font.clone(),
        pal.text_main,
    );
    let tri = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 14.0, rect.center().y),
        egui::vec2(10.0, 5.0),
    );
    let pts = if open {
        vec![tri.left_bottom(), tri.right_bottom(), tri.center_top()]
    } else {
        vec![tri.left_top(), tri.right_top(), tri.center_bottom()]
    };
    p.add(egui::Shape::convex_polygon(
        pts,
        pal.text_main,
        Stroke::NONE,
    ));

    if resp.clicked() {
        ui.memory_mut(|m| {
            if open {
                m.close_popup()
            } else {
                m.open_popup(id)
            }
        });
    }

    // 弹层列表
    if open {
        let area_id = id.with("popup");
        let long_list = options.len() > 10;
        let popup_height = 300.0_f32.min((ui.ctx().screen_rect().height() - 32.0).max(80.0));
        let popup_y =
            if long_list && rect.bottom() + popup_height + 12.0 > ui.ctx().screen_rect().bottom() {
                (rect.top() - popup_height - 12.0).max(ui.ctx().screen_rect().top() + 8.0)
            } else {
                rect.bottom() + 4.0
            };
        egui::Area::new(area_id)
            .fixed_pos(egui::pos2(rect.left(), popup_y))
            .order(egui::Order::Foreground)
            .default_size([width, if long_list { popup_height + 8.0 } else { 0.0 }])
            // The list floats over settings/document text. egui's fade-in
            // multiplies the frame's opacity, so both texts overlap while it
            // fades; popups here must be opaque from their first visible frame.
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(pal.bg_panel)
                    .corner_radius(10)
                    .stroke(Stroke::new(1.0_f32, pal.bg_elevated))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 16,
                        spread: 0,
                        color: Color32::from_black_alpha(if pal.dark { 55 } else { 20 }),
                    })
                    .inner_margin(egui::Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_min_width(width - 8.0);
                        let mut rows = |ui: &mut egui::Ui| {
                            for (name, value) in &options {
                                let is_selected = *name == selected;
                                let (r, rresp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 24.0),
                                    egui::Sense::click(),
                                );
                                let rresp = rresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                ui.ctx()
                                    .data_mut(|d| d.insert_temp(id.with(("option_rect", name)), r));
                                let pr = ui.painter_at(r);
                                if is_selected || rresp.hovered() {
                                    pr.rect_filled(
                                        r,
                                        4.0,
                                        if is_selected {
                                            opaque_tint(pal.bg_panel, pal.accent, 0.28)
                                        } else {
                                            pal.bg_elevated
                                        },
                                    );
                                }
                                pr.text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    name,
                                    FontId::new(12.5, font.family.clone()),
                                    if is_selected {
                                        pal.accent
                                    } else {
                                        pal.text_main
                                    },
                                );
                                if rresp.clicked() {
                                    picked = Some(value.clone());
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        };
                        if long_list {
                            // Area retains its measured size between frames;
                            // don't let an early tiny measurement constrain the
                            // scroll viewport forever (max_height alone cannot grow it).
                            ui.set_min_height(popup_height);
                            ui.set_height(popup_height);
                            let output = egui::ScrollArea::vertical()
                                .id_salt(id.with("options_scroll"))
                                .max_height(popup_height)
                                .auto_shrink([false, true])
                                .show(ui, &mut rows);
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(id.with("options_viewport"), output.inner_rect)
                            });
                        } else {
                            rows(ui);
                        }
                    });
            });

        // 点击按钮与弹层之外的区域关闭
        if ui.input(|i| i.pointer.any_click()) {
            let pointer = ui.input(|i| i.pointer.interact_pos());
            let in_button = pointer.is_some_and(|p| rect.contains(p));
            let in_popup = pointer.is_some_and(|p| {
                ui.ctx()
                    .read_response(area_id)
                    .is_some_and(|r| r.rect.contains(p))
            });
            if !in_button && !in_popup {
                ui.memory_mut(|m| m.close_popup());
            }
        }
    }

    picked
}

/// 工具栏图标开关：active 高亮底色，图标由 draw 回调以当前颜色绘制。
fn toolbar_toggle(
    ui: &mut egui::Ui,
    active: bool,
    tooltip: &str,
    pal: &Palette,
    draw: impl FnOnce(&egui::Painter, egui::Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    let resp = resp
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    if active || hovered {
        let bg = if active {
            pal.accent.gamma_multiply(0.25)
        } else {
            pal.bg_elevated
        };
        ui.painter().rect_filled(rect, 6.0, bg);
    }
    let color = if active {
        pal.accent
    } else if hovered {
        pal.text_main
    } else {
        pal.text_faint
    };
    draw(ui.painter(), rect, color);
    resp
}

// ---------------------------------------------------------------------------
// 视图
// ---------------------------------------------------------------------------

/// 欢迎页整体位于中部略偏下，兼顾上方留白与底部按钮的空间。
fn welcome_rects(bounds: egui::Rect) -> (egui::Rect, egui::Rect) {
    let width = (bounds.width() - 48.0).clamp(0.0, 880.0);
    let gap = if width < 720.0 { 24.0 } else { 40.0 };
    let recent_w = (width * 0.32).min(240.0);
    let left_w = (width - gap - recent_w).max(0.0);
    let left = bounds.center().x - width * 0.5;
    let top = bounds.center().y - 169.0;
    (
        egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(left_w, 380.0)),
        egui::Rect::from_min_size(
            egui::pos2(left + left_w + gap, top + 30.0),
            egui::vec2(recent_w, 320.0),
        ),
    )
}

fn welcome_screen(ui: &mut egui::Ui, app: &mut LiteTextApp, pal: &Palette) {
    let t = tr(app.lang);

    // 自动清理磁盘上已不存在的最近文件
    let missing = app.recent_files.iter().any(|p| !p.exists());
    if missing {
        app.recent_files.retain(|p| p.exists());
    }

    // 小窗口允许纵向滚动，正常窗口中两栏始终围绕内容区中心布局。
    let height = ui.available_height().max(412.0);
    egui::ScrollArea::vertical()
        .id_salt("welcome_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let (bounds, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), height),
                egui::Sense::hover(),
            );
            let (left_rect, recent_rect) = welcome_rects(bounds);
            // 下移后，小窗口需要为底部按钮和提示保留可滚动的空间。
            ui.set_min_height(height.max(left_rect.bottom() - bounds.top() + 16.0));
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(left_rect)
                    .layout(egui::Layout::top_down(egui::Align::Center)),
                |ui| {
                    ui.vertical_centered(|ui| {
                        // 品牌直接绘制，避免 Label 的文本选区与横向布局导致左上角错位。
                        let brand = FontId::new(42.0, FontFamily::Name("brand".into()));
                        let lite = ui.painter().layout_no_wrap(
                            "Lite".to_owned(),
                            brand.clone(),
                            pal.text_main,
                        );
                        let text =
                            ui.painter()
                                .layout_no_wrap("Text".to_owned(), brand, pal.accent);
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 54.0),
                            egui::Sense::hover(),
                        );
                        let pos = egui::pos2(
                            rect.center().x - (lite.size().x + text.size().x) * 0.5,
                            rect.center().y - lite.size().y * 0.5,
                        );
                        let text_pos = pos + egui::vec2(lite.size().x, 0.0);
                        ui.painter().galley(pos, lite, pal.text_main);
                        ui.painter().galley(text_pos, text, pal.accent);
                        ui.label(RichText::new(t.tagline).color(pal.text_faint).size(14.0));
                        ui.add_space(36.0);

                        // 虚线拖放区域
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width().min(380.0), 110.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_stroke(
                            rect,
                            10.0,
                            Stroke::new(1.2_f32, pal.text_faint.gamma_multiply(0.6)),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            rect.center() - egui::vec2(0.0, 16.0),
                            egui::Align2::CENTER_CENTER,
                            "↓",
                            FontId::proportional(28.0),
                            pal.accent,
                        );
                        ui.painter().text(
                            rect.center() + egui::vec2(0.0, 18.0),
                            egui::Align2::CENTER_CENTER,
                            t.drop_hint,
                            FontId::proportional(14.0),
                            pal.text_main,
                        );

                        ui.add_space(18.0);
                        ui.label(RichText::new(t.or).color(pal.text_faint).size(12.0));
                        ui.add_space(6.0);
                        if pill_button(ui, t.choose_file, true, pal).clicked() {
                            OPEN_REQUEST.store(true, Ordering::Relaxed);
                        }
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new(t.footer_hint)
                                .color(pal.text_faint.gamma_multiply(0.8))
                                .size(11.5),
                        );
                    });
                },
            );

            // ── 右：最近打开的面板，属于居中组合而非贴在窗口右缘 ──
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(recent_rect)
                    .layout(egui::Layout::top_down(egui::Align::LEFT)),
                |ui| {
                    egui::Frame::new()
                        .fill(pal.bg_panel)
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width((recent_rect.width() - 20.0).max(0.0));
                            ui.set_min_height(recent_rect.height() - 20.0);
                            ui.label(
                                RichText::new(t.recent)
                                    .size(12.0)
                                    .strong()
                                    .color(pal.text_faint),
                            );
                            ui.add_space(4.0);

                            egui::ScrollArea::vertical()
                                .id_salt("welcome_recent")
                                .max_height(260.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    if app.recent_files.is_empty() {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new(t.recent_empty)
                                                .size(11.5)
                                                .color(pal.text_faint.gamma_multiply(0.8)),
                                        );
                                    }
                                    let paths: Vec<PathBuf> = app.recent_files.clone();
                                    for path in paths {
                                        let name = path
                                            .file_name()
                                            .map(|s| s.to_string_lossy().into_owned())
                                            .unwrap_or_default();
                                        let dir = path
                                            .parent()
                                            .map(|p| p.to_string_lossy().into_owned())
                                            .unwrap_or_default();
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), 34.0),
                                            egui::Sense::click(),
                                        );
                                        let resp =
                                            resp.on_hover_text(path.to_string_lossy().into_owned());
                                        let p = ui.painter_at(rect);
                                        if resp.hovered() {
                                            p.rect_filled(rect, 6.0, pal.bg_elevated);
                                        }
                                        p.text(
                                            egui::pos2(rect.left() + 8.0, rect.top() + 10.0),
                                            egui::Align2::LEFT_CENTER,
                                            name,
                                            FontId::proportional(12.0),
                                            pal.text_main,
                                        );
                                        p.text(
                                            egui::pos2(rect.left() + 8.0, rect.bottom() - 8.0),
                                            egui::Align2::LEFT_CENTER,
                                            dir,
                                            FontId::proportional(10.0),
                                            pal.text_faint,
                                        );
                                        if resp.clicked() {
                                            app.open_paths(vec![path.clone()]);
                                        }
                                    }
                                });
                        });
                },
            );
        });
}

fn draft_editor(ui: &mut egui::Ui, file: &mut LoadedFile, pal: &Palette, focus: bool, lang: Lang) {
    file.check_split(ui.ctx());
    let preview_mode = ui
        .ctx()
        .data(|d| d.get_temp::<minimap::Mode>(egui::Id::new("editor_preview_mode")))
        .unwrap_or_default();
    file.editor_state.minimap_persistent = preview_mode == minimap::Mode::Persistent;
    file.editor_state.minimap_enabled = preview_mode != minimap::Mode::Off
        && (!markdown::is_markdown(file) || file.markdown_mode == markdown::Mode::Source);
    if !file.editor_state.minimap_enabled {
        file.editor_state
            .minimap
            .hide(ui.ctx(), egui::Id::new(("text_minimap", file.id)));
    }
    if let Some(render) = &file.editor_state.tools.workspace {
        ui.painter().rect_filled(
            ui.available_rect_before_wrap(),
            0.0,
            render.colors.background,
        );
    }
    file.prepare_changes();
    text_tools::find_bar(ui, file, pal, tr(lang));
    let panes = split::layout(ui, file, pal);
    let mut deferred_paste = None;
    if ui.is_enabled() && !file.editor_state.read_only {
        editing::pair_input(file, ui.ctx());
        multi_edit::handle_input(file, ui.ctx(), focus);
        if file.editor_state.large.active
            || !markdown::is_markdown(file)
            || file.markdown_mode == markdown::Mode::Source
        {
            deferred_paste = text_tools::ordered_paste(file, ui.ctx(), focus);
        }
    }
    // The rendered modes parse the whole buffer; huge documents keep the
    // windowed source editor instead of freezing on a full Markdown layout.
    let large = file.editor_state.large.active
        || file
            .draft_text
            .as_ref()
            .is_some_and(|text| large_editor::needs_windowing(text));
    if !large && markdown::is_markdown(file) && file.markdown_mode != markdown::Mode::Source {
        let changed = match file.markdown_mode {
            markdown::Mode::Live => {
                let _timing = timing::phase("markdown.live");
                markdown::live_editor(ui, file, pal, focus, lang)
            }
            markdown::Mode::Split => {
                let _timing = timing::phase("markdown.split");
                markdown::split_editor(ui, file, pal, focus, lang)
            }
            markdown::Mode::Source => false,
        };
        if changed {
            ui.ctx().request_repaint();
            file.sync_draft();
        }
        return;
    }
    let requested_focus = std::mem::take(&mut file.editor_state.focus_requested);
    let focus = focus || requested_focus;
    // Folding follows the selected/detected language, not whether Format JSON ran.
    let json = workspace_theme::effective_language(file) == "JSON";
    file.editor_state.folds.set_enabled(json);
    file.editor_state.folds.sync(
        file.draft_text.as_deref().expect("text buffer"),
        (file.content_revision, file.editor_state.large.revision),
    );
    if !file.editor_state.large.active
        && file
            .draft_text
            .as_ref()
            .is_some_and(|t| large_editor::needs_windowing(t))
    {
        file.activate_large(ui.ctx());
    }
    let ending = file.newline_counts().preferred(file.line_ending);
    file.editor_state.line_ending = ending;
    file.editor_state.large.set_encoding(
        file.draft_text.as_ref().expect("text buffer"),
        file.encoding,
    );
    let before_selection = (
        file.editor_state.selected_characters,
        file.editor_state.cursor_line,
    );
    let editor_timing = timing::phase("editor.show");
    let changed = split::show(ui, file, panes, pal, focus, tr(lang));
    drop(editor_timing);
    if let Some(action) = file.editor_state.block_action.take() {
        use block_select::Command::*;
        let edits = std::mem::take(&mut file.editor_state.block_edits);
        let input = std::mem::take(&mut file.editor_state.block_input);
        let caret_mode = file.editor_state.caret_active
            || file.editor_state.block.is_some_and(block_select::is_caret);
        let current = file.draft_text.clone().unwrap_or_default();
        if matches!(action, Copy | Cut) {
            ui.ctx()
                .copy_text(block_select::copy_edits(&current, &edits));
        }
        if !file.editor_state.read_only && !matches!(action, Copy) {
            let replacement = if action == Insert {
                input.clone()
            } else {
                String::new()
            };
            let mode = ui
                .ctx()
                .data(|d| d.get_temp::<whitespace::TabMode>(egui::Id::new("multicaret_tab_mode")))
                .unwrap_or_default();
            let special = block_select::indent_input(
                &current,
                &file.editor_state.block_carets,
                &edits,
                &replacement,
                action == Unindent,
                mode,
                if ending == line_endings::LineEnding::Crlf {
                    "\r\n"
                } else {
                    "\n"
                },
            );
            let (updated, special_carets) = if let Some((text, carets)) = special {
                (text, Some(carets))
            } else {
                (
                    block_select::apply_edits(&current, &edits, &replacement),
                    None,
                )
            };
            text_tools::replace_range(file, ui.ctx(), 0..current.len(), updated);
            if let Some(carets) = special_carets {
                file.editor_state.block = None;
                file.editor_state.caret_active = !carets.is_empty();
                file.editor_state.block_carets = carets;
            } else if caret_mode {
                // Every earlier row's edit shifts this caret by the same delta;
                // an insertion at the caret itself moves past the new text.
                let inserted = replacement.chars().count() as isize;
                let carets = std::mem::take(&mut file.editor_state.block_carets);
                file.editor_state.block_carets = carets
                    .iter()
                    .map(|&caret| {
                        let shift: isize = edits
                            .iter()
                            .filter(|&&(start, _)| {
                                start < caret || (start == caret && matches!(action, Insert))
                            })
                            .map(|&(start, end)| inserted - (end - start) as isize)
                            .sum();
                        (caret as isize + shift).max(0) as usize
                    })
                    .collect();
            } else {
                // Type or delete over a rectangular selection, then keep one
                // caret per line so multi-line input continues.
                let inserted = replacement.chars().count() as isize;
                let mut shift = 0isize;
                let mut carets = Vec::with_capacity(edits.len());
                for &(start, end) in &edits {
                    let caret =
                        start as isize + shift + if action == Insert { inserted } else { 0 };
                    carets.push(caret.max(0) as usize);
                    shift += inserted - (end - start) as isize;
                }
                file.editor_state.block = None;
                file.editor_state.block_carets = carets;
                file.editor_state.caret_active = !file.editor_state.block_carets.is_empty();
            }
        }
        ui.ctx().request_repaint();
    }
    if changed {
        ui.ctx().request_repaint();
        file.editor_state.tools.current = None;
        if !file.editor_state.large.active
            && file
                .draft_text
                .as_ref()
                .is_some_and(|t| large_editor::needs_windowing(t))
        {
            file.activate_large(ui.ctx());
        }
        if file.editor_state.large.active {
            file.character_count = file.editor_state.large.characters;
            file.bytes_dirty = true;
            // The baseline remains available for conflict checks; do not retain a stale HEX copy.
            file.bytes = Default::default();
        } else {
            file.sync_draft();
        }
    }
    if let Some(payload) = deferred_paste {
        text_tools::bulk_paste(file, ui.ctx(), payload);
    }
    if before_selection
        != (
            file.editor_state.selected_characters,
            file.editor_state.cursor_line,
        )
    {
        ui.ctx().request_repaint();
    }
}

/// HEX 视图选项（由顶部工具栏控制）。
#[derive(Clone, Copy)]
struct HexViewOpts {
    font_size: f32,
    upper: bool,
    dim_zero: bool,
    show_ascii: bool,
    show_invisible: bool,
}

/// 按大小写格式化一个字节。
fn hex_byte(b: u8, upper: bool) -> String {
    if upper {
        format!("{b:02X}")
    } else {
        format!("{b:02x}")
    }
}

/// ASCII 列字符：可打印字符原样；不可见内容由开关决定显示控制图片或占位符。
fn ascii_char(b: u8, show_invisible: bool) -> char {
    match b {
        0x20..=0x7E => b as char,
        0x00..=0x1F if show_invisible && control_pictures_ok() => {
            char::from_u32(0x2400 + b as u32).unwrap_or('·')
        }
        0x7F if show_invisible && control_pictures_ok() => '\u{2421}',
        _ => '·',
    }
}

/// HEX 视图：冻结表头（Address / 00-0F / ASCII）+ 拖拽范围选择 + 两侧联动高亮。
/// 点击地址列选中整行；点击/拖拽内容字节则在两列同步高亮。
#[allow(clippy::too_many_arguments)]
fn hex_view(
    ui: &mut egui::Ui,
    file: &LoadedFile,
    pal: &Palette,
    selection: &mut Option<(usize, usize)>,
    drag_anchor: &mut Option<usize>,
    opts: &HexViewOpts,
    lang: Lang,
) {
    if file.hex_preview_error.is_some() {
        *selection = None;
        *drag_anchor = None;
        let zh = lang == Lang::ZhCn;
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new(if zh {
                    format!(
                        "HEX 预览不可用\n无法按当前编码 {} 生成字节；未改用 UTF-8。\n请返回文本视图修正内容，或显式选择可表示这些字符的编码。\n原文件未因此写入。",
                        file.encoding.name()
                    )
                } else {
                    format!(
                        "HEX preview unavailable\nCannot generate bytes using the current encoding ({}); no UTF-8 fallback was used.\nReturn to Text view to correct the content, or explicitly choose an encoding that supports it.\nThis has not written to the original file.",
                        file.encoding.name()
                    )
                })
                .color(pal.text_faint),
            );
        });
        return;
    }
    if file.bytes.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new(tr(Lang::default()).empty_file).color(pal.text_faint));
        });
        return;
    }

    let font_size = opts.font_size - 0.5;
    let mono = FontId::monospace(font_size);
    let row_height = editor::native_row_height(ui, &mono) + 3.0;
    editor::scroll_style(ui, pal);
    // 字符间距必须取自真实排版的字形位置差（egui 逐字形做物理像素取整），
    // 用单字符 galley 的宽度测量会得到未取整值，导致高亮与字形错位。
    let probe = ui
        .painter()
        .layout_no_wrap("0000000000".to_owned(), mono.clone(), pal.text_main);
    let char_w = probe
        .rows
        .first()
        .and_then(|r| {
            let g = &r.glyphs;
            (g.len() >= 2).then(|| g[1].pos.x - g[0].pos.x)
        })
        .unwrap_or_else(|| probe.size().x);
    const ADDR_CHARS: f32 = 10.0; // 8 位地址 + 2 空格
    const HEX_CHARS: f32 = 49.0; // 16 字节 × 3 字符 + 中缝 1 空格
    let addr_w = ADDR_CHARS * char_w;
    let hex_x = addr_w;
    let ascii_x = (ADDR_CHARS + HEX_CHARS + 1.0) * char_w;

    // ── 冻结表头：不随内容滚动，普通标签不可选择 ──
    let mut header = format!("{:<10}", "Address");
    for i in 0..HEX_BYTES_PER_ROW {
        if i == 8 {
            header.push(' ');
        }
        header.push_str(&hex_byte(i as u8, opts.upper));
        header.push(' ');
    }
    if opts.show_ascii {
        header.push_str(" ASCII");
    }
    egui::Frame::new()
        .fill(pal.bg_panel)
        .inner_margin(egui::Margin::symmetric(14, 4))
        .show(ui, |ui| {
            ui.monospace(RichText::new(header).size(font_size).color(pal.text_faint));
        });
    let span = ui.min_rect().x_range();
    let line_y = ui.min_rect().bottom();
    ui.painter().line_segment(
        [egui::pos2(span.min, line_y), egui::pos2(span.max, line_y)],
        Stroke::new(1.0_f32, pal.bg_inset),
    );

    let total_rows = file.bytes.len().div_ceil(HEX_BYTES_PER_ROW);
    let preview_mode = ui
        .ctx()
        .data(|d| d.get_temp::<minimap::Mode>(egui::Id::new("editor_preview_mode")))
        .unwrap_or_default();
    let minimap_enabled = preview_mode != minimap::Mode::Off
        && (!markdown::is_markdown(file) || file.markdown_mode == markdown::Mode::Source);
    let minimap_id = ui.make_persistent_id(("hex_minimap", file.id));
    if minimap_enabled {
        tab_resources::track_hex(ui.ctx(), file.id, minimap_id);
    }
    if !minimap_enabled {
        let cache_id = minimap_id.with("cache");
        if let Some(mut preview) = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<minimap::Preview>(cache_id))
        {
            preview.hide(ui.ctx(), minimap_id);
            ui.ctx().data_mut(|d| d.insert_temp(cache_id, preview));
        }
    }
    // The overview is navigation only: even its first-frame press must not
    // accidentally select a byte in the rows painted underneath its Area.
    let selection_before = *selection;
    // 右侧留出间距：避免内容滚动条与 Inspector 分隔条重叠导致光标样式抖动
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 0,
            right: 12,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            let salt = ("hex_rows", file.id);
            let mut scroll = egui::ScrollArea::both()
                .id_salt(salt)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
            // Only a successful command requests scrolling. A retained selection
            // must not pin the viewport against manual scrolling or the minimap.
            let reveal = ui
                .ctx()
                .data_mut(|d| d.remove_temp::<usize>(hex_search::reveal_id(file.id)));
            scroll_motion::begin(ui, salt, reveal.is_some());
            if let Some(byte) = reveal {
                let row = byte / HEX_BYTES_PER_ROW;
                let col = hex_col_char_x(byte % HEX_BYTES_PER_ROW);
                let stride = row_height + ui.spacing().item_spacing.y;
                let y = row as f32 * stride - (ui.available_height() - stride) * 0.5;
                let width =
                    ui.available_width() - if minimap_enabled { minimap::WIDTH } else { 0.0 };
                let x = 14.0 + hex_x + (col + 2) as f32 * char_w - (width - 24.0).max(0.0);
                scroll = scroll.scroll_offset(egui::vec2(x.max(0.0), y.max(0.0)));
            }
            let scroll_output = scroll.auto_shrink([false, false]).show_rows(
                ui,
                row_height,
                total_rows,
                |ui, range| {
                    egui::Frame::new()
                        .inner_margin(egui::Margin {
                            left: 14,
                            right: 14,
                            top: 0,
                            bottom: 0,
                        })
                        .show(ui, |ui| {
                            let content_width = if opts.show_ascii {
                                ascii_x + HEX_BYTES_PER_ROW as f32 * char_w
                            } else {
                                (ADDR_CHARS + HEX_CHARS) * char_w
                            };
                            // Only expose horizontal scrolling when the last
                            // byte/ASCII column would sit under the overview.
                            // Padding lets it scroll fully clear of the overlay.
                            let navigation_width =
                                if minimap_enabled { minimap::WIDTH } else { 0.0 };
                            ui.set_min_width(content_width + navigation_width);
                            for row in range {
                                let start = row * HEX_BYTES_PER_ROW;
                                let end = (start + HEX_BYTES_PER_ROW).min(file.bytes.len());
                                let chunk = &file.bytes[start..end];
                                // 本行与选中区间的重叠列 [c0, c1]（含端点）
                                let sel_cols = overlap_cols(*selection, row, chunk.len());

                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), row_height),
                                    egui::Sense::click_and_drag(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let p = ui.painter_at(rect);

                                // 悬停底色
                                if resp.hovered() && sel_cols.is_none() {
                                    p.rect_filled(rect, 3.0, pal.bg_elevated.gamma_multiply(0.5));
                                }

                                // 选中区间的两侧高亮背景（连续区段一次绘制）
                                if let Some((c0, c1)) = sel_cols {
                                    let x0 =
                                        rect.left() + hex_x + hex_col_char_x(c0) as f32 * char_w;
                                    let x1 = rect.left()
                                        + hex_x
                                        + (hex_col_char_x(c1) as f32 + 2.0) * char_w;
                                    p.rect_filled(
                                        egui::Rect::from_min_max(
                                            egui::pos2(x0, rect.top() + 1.0),
                                            egui::pos2(x1, rect.bottom() - 1.0),
                                        ),
                                        2.0,
                                        pal.accent,
                                    );
                                    if opts.show_ascii {
                                        let ax0 = rect.left() + ascii_x + c0 as f32 * char_w;
                                        let ax1 = rect.left() + ascii_x + (c1 + 1) as f32 * char_w;
                                        p.rect_filled(
                                            egui::Rect::from_min_max(
                                                egui::pos2(ax0, rect.top() + 1.0),
                                                egui::pos2(ax1, rect.bottom() - 1.0),
                                            ),
                                            2.0,
                                            pal.accent,
                                        );
                                    }
                                }

                                crate::notebook::paint_hex_row(
                                    &p,
                                    file.editor_state.tools.workspace.as_ref(),
                                    rect,
                                );
                                // 整行内容：单个 LayoutJob 保证列对齐
                                let mut job = LayoutJob::default();
                                job.append(
                                    &format!("{start:08X}  "),
                                    0.0,
                                    TextFormat::simple(
                                        mono.clone(),
                                        pal.accent.gamma_multiply(0.9),
                                    ),
                                );
                                for idx in 0..HEX_BYTES_PER_ROW {
                                    if idx == 8 {
                                        job.append(
                                            " ",
                                            0.0,
                                            TextFormat::simple(mono.clone(), Color32::TRANSPARENT),
                                        );
                                    }
                                    let text = if idx < chunk.len() {
                                        format!("{} ", hex_byte(chunk[idx], opts.upper))
                                    } else {
                                        "   ".to_owned()
                                    };
                                    let mut color = if opts.dim_zero && chunk.get(idx) == Some(&0) {
                                        pal.text_faint.gamma_multiply(0.55)
                                    } else {
                                        pal.text_main
                                    };
                                    if sel_cols.is_some_and(|(c0, c1)| idx >= c0 && idx <= c1) {
                                        color = Color32::WHITE;
                                    }
                                    job.append(&text, 0.0, TextFormat::simple(mono.clone(), color));
                                }
                                if opts.show_ascii {
                                    job.append(
                                        " ",
                                        0.0,
                                        TextFormat::simple(mono.clone(), Color32::TRANSPARENT),
                                    );
                                    for idx in 0..HEX_BYTES_PER_ROW {
                                        let ch = chunk
                                            .get(idx)
                                            .map(|b| ascii_char(*b, opts.show_invisible))
                                            .unwrap_or(' ');
                                        let mut color = pal.text_faint;
                                        if opts.dim_zero && chunk.get(idx) == Some(&0) {
                                            color = pal.text_faint.gamma_multiply(0.55);
                                        }
                                        if sel_cols.is_some_and(|(c0, c1)| idx >= c0 && idx <= c1) {
                                            color = Color32::WHITE;
                                        }
                                        job.append(
                                            &ch.to_string(),
                                            0.0,
                                            TextFormat::simple(mono.clone(), color),
                                        );
                                    }
                                }
                                let galley = ui.painter().layout_job(job);
                                let y_off = (row_height - galley.size().y) * 0.5;
                                p.galley(
                                    egui::pos2(rect.left(), rect.top() + y_off),
                                    galley,
                                    pal.text_main,
                                );

                                // 交互：点击选择，拖拽扩展区间
                                if resp.drag_started()
                                    && let Some(b) = byte_at(
                                        resp.interact_pointer_pos(),
                                        rect.left(),
                                        row,
                                        chunk.len(),
                                        char_w,
                                        hex_x,
                                        ascii_x,
                                        opts.show_ascii,
                                    )
                                {
                                    *drag_anchor = Some(b);
                                    *selection = Some((b, b));
                                }
                                if resp.dragged()
                                    && let (Some(a), Some(b)) = (
                                        *drag_anchor,
                                        byte_at(
                                            resp.interact_pointer_pos(),
                                            rect.left(),
                                            row,
                                            chunk.len(),
                                            char_w,
                                            hex_x,
                                            ascii_x,
                                            opts.show_ascii,
                                        ),
                                    )
                                {
                                    *selection = Some((a.min(b), a.max(b)));
                                }
                                if resp.drag_stopped() {
                                    *drag_anchor = None;
                                }
                                if resp.clicked() {
                                    let px = resp
                                        .interact_pointer_pos()
                                        .unwrap_or(egui::pos2(rect.left(), rect.center().y))
                                        .x
                                        - rect.left();
                                    if px < addr_w {
                                        // 地址列：整行区间
                                        let rs = row * HEX_BYTES_PER_ROW;
                                        let re = rs + chunk.len() - 1;
                                        *selection = if *selection == Some((rs, re)) {
                                            None
                                        } else {
                                            Some((rs, re))
                                        };
                                        *drag_anchor = None;
                                    } else if let Some(b) = byte_at(
                                        resp.interact_pointer_pos(),
                                        rect.left(),
                                        row,
                                        chunk.len(),
                                        char_w,
                                        hex_x,
                                        ascii_x,
                                        opts.show_ascii,
                                    ) {
                                        if *selection == Some((b, b)) && drag_anchor.is_none() {
                                            *selection = None; // 重复点击同一字节取消选中
                                        } else {
                                            *selection = Some((b, b));
                                            *drag_anchor = Some(b);
                                        }
                                    } else {
                                        *selection = None;
                                    }
                                }
                            }
                        });
                },
            );
            scroll_motion::finish(ui, &scroll_output);
            if minimap_enabled {
                // inner_rect excludes the vertical scrollbar; the frozen header
                // lives outside the ScrollArea and therefore outside this rect.
                let viewport = scroll_output.inner_rect;
                let overlay_rect = egui::Rect::from_min_max(
                    egui::pos2(
                        (viewport.right() - minimap::WIDTH).max(viewport.left()),
                        viewport.top(),
                    ),
                    viewport.max,
                );
                let cache_id = minimap_id.with("cache");
                let revision = (
                    file.content_revision,
                    file.editor_state.large.revision,
                    file.bytes.len(),
                    opts.show_ascii,
                );
                let (mut preview, previous_revision) = ui.ctx().data_mut(|data| {
                    (
                        data.remove_temp::<minimap::Preview>(cache_id)
                            .unwrap_or_default(),
                        data.get_temp::<(u64, u64, usize, bool)>(minimap_id.with("revision")),
                    )
                });
                if previous_revision != Some(revision) {
                    preview.invalidate();
                }
                preview.scrollbar = minimap::vertical_scrollbar(ui, &scroll_output);
                let persistent = preview_mode == minimap::Mode::Persistent;
                ui.ctx()
                    .data_mut(|d| d.insert_temp(minimap_id.with("persistent"), persistent));
                let requested_y = preview.show(
                    ui,
                    minimap_id,
                    overlay_rect,
                    total_rows,
                    scroll_output.state.offset.y,
                    scroll_output.content_size.y,
                    viewport.height(),
                    pal,
                    |row| {
                        let bytes = file
                            .bytes
                            .len()
                            .saturating_sub(row * HEX_BYTES_PER_ROW)
                            .min(HEX_BYTES_PER_ROW);
                        let mut text = format!("{:08X} ", row * HEX_BYTES_PER_ROW);
                        for byte in
                            &file.bytes[row * HEX_BYTES_PER_ROW..row * HEX_BYTES_PER_ROW + bytes]
                        {
                            use std::fmt::Write;
                            let _ = write!(text, "{byte:02X} ");
                        }
                        minimap::MiniLine::from_chars(text.chars())
                    },
                );
                ui.ctx().data_mut(|data| {
                    data.insert_temp(cache_id, preview);
                    data.insert_temp(minimap_id.with("revision"), revision);
                });
                let overlay_press = ui.input(|input| {
                    input
                        .pointer
                        .press_origin()
                        .is_some_and(|origin| overlay_rect.contains(origin))
                        && (input.pointer.primary_down()
                            || input.pointer.button_released(egui::PointerButton::Primary))
                });
                let overlay_visible = ui
                    .ctx()
                    .data(|d| d.get_temp::<f32>(minimap_id.with("minimap_visibility")))
                    .unwrap_or(0.0)
                    > 0.001;
                if overlay_press && overlay_visible {
                    *selection = selection_before;
                    *drag_anchor = None;
                }
                if let Some(offset) = requested_y {
                    let mut state = scroll_output.state;
                    state.offset = egui::vec2(state.offset.x, offset);
                    state.store(ui.ctx(), scroll_output.id);
                    ui.ctx().request_repaint();
                }
            }
        });
}

/// 十六进制列中第 col 字节的字符偏移（每字节 3 字符，第 8 字节后多 1 空格）。
fn hex_col_char_x(col: usize) -> usize {
    col * 3 + if col >= 8 { 1 } else { 0 }
}

/// 选中区间在本行的列范围 [c0, c1]，无交集时返回 None。
fn overlap_cols(
    selection: Option<(usize, usize)>,
    row: usize,
    len: usize,
) -> Option<(usize, usize)> {
    let (s, e) = selection?;
    let rs = row * HEX_BYTES_PER_ROW;
    let re = rs + len - 1;
    if e < rs || s > re {
        return None;
    }
    Some((s.saturating_sub(rs), (e - rs).min(len - 1)))
}

/// 把行内横向位置换算为字节索引；不在内容区返回 None。
#[allow(clippy::too_many_arguments)]
fn byte_at(
    pointer: Option<egui::Pos2>,
    row_left: f32,
    row: usize,
    len: usize,
    char_w: f32,
    hex_x: f32,
    ascii_x: f32,
    show_ascii: bool,
) -> Option<usize> {
    let px = pointer?.x - row_left;
    let col = if px >= hex_x && px < ascii_x - char_w {
        let ci = ((px - hex_x) / char_w) as usize;
        if ci < 24 {
            ci / 3
        } else if ci == 24 {
            7
        } else {
            (8 + (ci - 25) / 3).min(15)
        }
    } else if show_ascii && px >= ascii_x {
        (((px - ascii_x) / char_w) as usize).min(15)
    } else {
        return None;
    };
    (col < len).then(|| row * HEX_BYTES_PER_ROW + col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_executable_contains_icon_group_and_image_resources() {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut c_void;
            fn FindResourceW(
                module: *mut c_void,
                name: *const u16,
                kind: *const u16,
            ) -> *mut c_void;
            fn LoadResource(module: *mut c_void, resource: *mut c_void) -> *mut c_void;
            fn LockResource(resource: *mut c_void) -> *mut c_void;
            fn SizeofResource(module: *mut c_void, resource: *mut c_void) -> u32;
        }
        // Integer resource IDs use MAKEINTRESOURCE's pointer representation.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            assert!(!module.is_null());
            let group = FindResourceW(
                module,
                std::ptr::without_provenance(1),
                std::ptr::without_provenance(14),
            );
            assert!(!group.is_null(), "EXE must embed an RT_GROUP_ICON");
            let size = SizeofResource(module, group) as usize;
            let loaded = LoadResource(module, group);
            assert!(!loaded.is_null());
            let data = LockResource(loaded);
            assert!(!data.is_null());
            assert!(size >= 20);
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size);
            assert_eq!(&bytes[..4], &[0, 0, 1, 0]);
            let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
            assert!(count >= 7, "keep the multi-resolution ICO images");
            assert!(size >= 6 + count * 14);
            for entry in bytes[6..6 + count * 14].as_chunks::<14>().0 {
                let id = u16::from_le_bytes([entry[12], entry[13]]) as usize;
                let image = FindResourceW(
                    module,
                    std::ptr::without_provenance(id),
                    std::ptr::without_provenance(3),
                );
                assert!(!image.is_null(), "each icon image must be embedded");
                assert!(SizeofResource(module, image) > 0);
            }
        }
    }

    #[test]
    fn app_icon_is_valid_and_has_a_bold_centered_t() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
        let pixel = |x: usize, y: usize| &icon.rgba[(y * 512 + x) * 4..][..4];
        assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(256, 100), [14, 17, 22, 255]);
        for (x, y) in [(160, 170), (350, 170), (240, 300), (270, 360)] {
            assert_eq!(pixel(x, y), [248, 250, 252, 255]);
        }
        assert_eq!(pixel(200, 300), pixel(310, 300));
        assert_eq!(pixel(200, 300), pixel(256, 100));
    }

    #[test]
    fn disabled_startup_restore_opens_a_blank_tab_and_keeps_the_old_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("notes.txt");
        std::fs::write(&real, "hello").unwrap();
        let snapshot = dir.path().join("session.json");
        let mut source = LiteTextApp {
            recovery_path_override: Some(snapshot.clone()),
            ..Default::default()
        };
        source.open_paths(vec![real]);
        source.write_recovery().unwrap();
        let before = std::fs::read(&snapshot).unwrap();

        let mut app = LiteTextApp {
            recovery_path_override: Some(snapshot.clone()),
            restore_session_on_startup: false,
            ..Default::default()
        };
        app.restore_session();
        assert_eq!(
            app.files.len(),
            1,
            "a disabled restore opens exactly one blank page"
        );
        assert!(app.active().unwrap().is_untitled());
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(""));
        app.write_recovery().unwrap();
        assert_eq!(
            std::fs::read(&snapshot).unwrap(),
            before,
            "the snapshot must stay untouched while automatic restore is disabled"
        );
    }

    #[test]
    fn recovery_dot_tracks_each_document_and_only_successful_current_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("original.txt");
        let snapshot = dir.path().join("session.json");
        std::fs::write(&path, "original").unwrap();
        let mut app = LiteTextApp {
            recovery_path_override: Some(snapshot.clone()),
            ..Default::default()
        };
        app.new_document();
        let blank_id = app.active_id.unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
        app.open_paths(vec![path.clone()]);
        let file_id = app.active_id.unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
        let ctx = egui::Context::default();
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "edit ".to_owned());
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Pending
        );
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        app.active_id = Some(blank_id);
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "new text".to_owned());
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Pending
        );
        app.active_id = Some(file_id);
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        app.write_recovery().unwrap();
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "more ".to_owned());
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Pending
        );
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        assert!(app.commit_save(file_id, &path, None));
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );

        let mut restored = LiteTextApp {
            recovery_path_override: Some(snapshot),
            ..Default::default()
        };
        restored.restore_session();
        restored.active_id = Some(blank_id);
        assert_eq!(
            restored.recovery_indicator(restored.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        restored.active_id = Some(file_id);
        assert_eq!(
            restored.recovery_indicator(restored.active().unwrap()),
            RecoveryIndicator::Idle
        );

        // Returning to the saved contents also turns the dot off without a disk write.
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "x".to_owned());
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..1, String::new());
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
    }

    #[test]
    fn recovery_dot_does_not_turn_green_after_failed_backup_or_save_and_tracks_large_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.txt");
        let snapshot = dir.path().join("session.json");
        let original = "original line\n".repeat(25_000);
        std::fs::write(&path, &original).unwrap();
        let mut app = LiteTextApp {
            recovery_path_override: Some(snapshot.clone()),
            ..Default::default()
        };
        app.open_paths(vec![path.clone()]);
        let ctx = egui::Context::default();
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "first".to_owned());
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        let revision = app.active().unwrap().content_revision;
        text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..0, "second".to_owned());
        assert_eq!(
            app.active().unwrap().content_revision,
            revision,
            "large edits use a separate revision"
        );
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Pending
        );
        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, b"blocked").unwrap();
        app.recovery_path_override = Some(blocked.join("session.json"));
        assert!(app.write_recovery().is_err());
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Pending
        );
        app.recovery_path_override = Some(snapshot);
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        let id = app.active_id.unwrap();
        std::fs::write(&path, "external change").unwrap();
        assert!(!app.commit_save(id, &path, None));
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Pending,
            "a newly discovered external conflict must invalidate the recovery snapshot"
        );
        app.write_recovery().unwrap();
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::BackedUp
        );
        std::fs::write(&path, &original).unwrap();
        assert!(app.commit_save(id, &path, None));
        assert_eq!(
            app.recovery_indicator(app.active().unwrap()),
            RecoveryIndicator::Idle
        );
    }

    #[test]
    fn recovery_dot_is_small_muted_and_has_no_backup_text_in_either_theme() {
        for pal in [&DARK, &LIGHT] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = LiteTextApp {
                recovery_path_override: Some(dir.path().join("session.json")),
                ..Default::default()
            };
            let ctx = egui::Context::default();
            app.new_document();
            for expected in [
                RecoveryIndicator::Idle,
                RecoveryIndicator::Pending,
                RecoveryIndicator::BackedUp,
            ] {
                match expected {
                    RecoveryIndicator::Idle => {}
                    RecoveryIndicator::Pending => text_tools::replace_range(
                        app.active_mut().unwrap(),
                        &ctx,
                        0..0,
                        "text".to_owned(),
                    ),
                    RecoveryIndicator::BackedUp => app.write_recovery().unwrap(),
                }
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.status_bar(ctx, pal),
                );
                let mut dots = 0;
                for shape in output.shapes {
                    match shape.shape {
                        egui::Shape::Circle(circle) if circle.fill == expected.color(pal) => {
                            dots += 1;
                            assert_eq!(circle.radius, 4.0);
                            assert!(circle.center.x > 1050.0);
                        }
                        egui::Shape::Text(text) => {
                            assert!(!text.galley.text().contains("备份"));
                            assert!(!text.galley.text().contains("backed up"));
                            assert_ne!(text.galley.text(), tr(app.lang).unsaved);
                        }
                        _ => {}
                    }
                }
                assert_eq!(dots, 1);
            }
        }
    }

    #[test]
    fn scratch_tab_tint_tracks_unsaved_content_in_both_themes_and_drag_preview() {
        for pal in [&DARK, &LIGHT] {
            for large in [false, true] {
                for mode in ["active", "inactive", "dragging"] {
                    let dir = tempfile::tempdir().unwrap();
                    let path = dir.path().join("document.txt");
                    let mut app = LiteTextApp {
                        vertical_tabs: false,
                        ..Default::default()
                    };
                    app.new_document();
                    let id = app.active_id.unwrap();
                    app.new_document();
                    if mode != "inactive" {
                        app.active_id = Some(id);
                    }
                    let ctx = egui::Context::default();
                    let tinted = |app: &mut LiteTextApp| {
                        let output = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(1080.0, 720.0),
                                )),
                                events: vec![egui::Event::PointerMoved(egui::pos2(220.0, 24.0))],
                                ..Default::default()
                            },
                            |ctx| {
                                if mode == "dragging" {
                                    let rect = egui::Rect::from_min_size(
                                        egui::pos2(220.0, 24.0),
                                        egui::vec2(160.0, 26.0),
                                    );
                                    app.paint_dragged_tab(ctx, pal, id, rect);
                                } else {
                                    app.top_bar(ctx, pal);
                                }
                            },
                        );
                        output.shapes.iter().any(|shape| matches!(&shape.shape,
                            egui::Shape::Rect(rect) if rect.fill == pal.accent.gamma_multiply(if mode == "inactive" { 0.05 } else { 0.15 })
                                && (mode != "dragging" || (rect.rect.height() - 24.0).abs() < 0.1)))
                    };
                    assert!(!tinted(&mut app), "new empty tab: {mode}");
                    let original = "content\n".repeat(if large { 40_000 } else { 1 });
                    let file = app.files.iter_mut().find(|f| f.id == id).unwrap();
                    text_tools::replace_range(file, &ctx, 0..0, original.clone());
                    assert!(tinted(&mut app), "unsaved content: {mode}");
                    let file = app.files.iter_mut().find(|f| f.id == id).unwrap();
                    text_tools::replace_range(file, &ctx, 0..original.len(), String::new());
                    assert!(!tinted(&mut app), "cleared scratch tab: {mode}");
                    let file = app.files.iter_mut().find(|f| f.id == id).unwrap();
                    text_tools::replace_range(file, &ctx, 0..0, original.clone());
                    recovery::save_document(file, &path).unwrap();
                    assert!(!tinted(&mut app), "saved tab: {mode}");
                    let file = app.files.iter_mut().find(|f| f.id == id).unwrap();
                    text_tools::replace_range(file, &ctx, 0..original.len(), String::new());
                    assert!(
                        tinted(&mut app),
                        "clearing a saved file is still an edit: {mode}"
                    );
                    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
                    recovery::save_document(
                        app.files.iter_mut().find(|f| f.id == id).unwrap(),
                        &path,
                    )
                    .unwrap();
                    assert!(!tinted(&mut app), "saved empty file: {mode}");
                }
            }
        }
    }

    #[test]
    fn unsaved_tab_tints_follow_theme_in_both_layouts_and_pinned_groups() {
        for preset in [
            workspace_theme::Preset::DarkPlus,
            workspace_theme::Preset::LightPlus,
            workspace_theme::Preset::Dracula,
            workspace_theme::Preset::GruvboxDark,
            workspace_theme::Preset::GitHubLight,
        ] {
            let theme = workspace_theme::WorkspaceTheme {
                preset,
                ..Default::default()
            };
            let pal = theme.palette(None);
            for vertical in [false, true] {
                for pinned in [false, true] {
                    let ctx = egui::Context::default();
                    let mut app = LiteTextApp {
                        vertical_tabs: vertical,
                        ..Default::default()
                    };
                    app.new_document();
                    let id = app.active_id.unwrap();
                    app.active_mut().unwrap().draft_text = Some("modified".into());
                    app.active_mut().unwrap().sync_draft();
                    if pinned {
                        app.toggle_pin(id);
                    }
                    let output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1080.0, 720.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            app.top_bar(ctx, &pal);
                            app.vertical_tab_panel(ctx, &pal);
                        },
                    );
                    assert!(
                        output.shapes.iter().any(|shape| matches!(&shape.shape,
                        egui::Shape::Rect(rect) if rect.fill == pal.accent.gamma_multiply(0.15))),
                        "{preset:?}: vertical={vertical} pinned={pinned}"
                    );
                }
            }
        }
    }

    #[test]
    fn saved_file_tab_gains_subtle_background_when_modified_and_clears_after_save() {
        for pal in [&DARK, &LIGHT] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("document.txt");
            std::fs::write(&path, b"original").unwrap();
            let mut app = LiteTextApp {
                vertical_tabs: false,
                ..Default::default()
            };
            app.open_paths(vec![path.clone()]);
            let id = app.active_id.unwrap();
            let ctx = egui::Context::default();
            let render = |app: &mut LiteTextApp| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.top_bar(ctx, pal),
                )
            };
            let tinted = |output: egui::FullOutput, opacity| {
                output.shapes.iter().any(|s| {
                    matches!(&s.shape,
                egui::Shape::Rect(r) if r.fill == pal.accent.gamma_multiply(opacity))
                })
            };
            assert!(!tinted(render(&mut app), 0.15));
            let file = app.active_mut().unwrap();
            file.draft_text = Some("modified".to_owned());
            file.sync_draft();
            assert!(tinted(render(&mut app), 0.15));
            app.new_document();
            assert!(tinted(render(&mut app), 0.05));
            recovery::save_document(app.files.iter_mut().find(|f| f.id == id).unwrap(), &path)
                .unwrap();
            assert!(!tinted(render(&mut app), 0.05));
            app.active_id = Some(id);
            assert!(!tinted(render(&mut app), 0.15));
        }
    }

    #[test]
    fn status_encoding_matches_status_text_height_and_palette_in_both_themes() {
        for pal in [&DARK, &LIGHT] {
            let ctx = egui::Context::default();
            setup_fonts(&ctx);
            apply_style(&ctx, pal);
            let mut app = LiteTextApp::default();
            app.new_document();
            let mut editor_bottom = 0.0;
            for _ in 0..2 {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        app.status_bar(ctx, pal);
                        egui::CentralPanel::default().show(ctx, |ui| {
                            editor_bottom = ui.max_rect().bottom();
                        });
                    },
                );
                let mut encoding_center = None;
                let mut size_center = None;
                let mut encoding_x = None;
                let mut size_x = None;
                let mut count_x = None;
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        if text.galley.text() == "UTF-8" {
                            assert_eq!(text.galley.job.sections[0].format.color, pal.text_faint);
                            encoding_center = Some(text.pos.y + text.galley.size().y * 0.5);
                            encoding_x = Some(text.pos.x);
                        }
                        if text.galley.text() == "0 B" {
                            size_center = Some(text.pos.y + text.galley.size().y * 0.5);
                            size_x = Some(text.pos.x);
                        }
                        if text.galley.text() == "0 字" {
                            count_x = Some(text.pos.x);
                        }
                    }
                }
                assert!((encoding_center.unwrap() - size_center.unwrap()).abs() < 1.0);
                assert!(
                    size_x.unwrap() < count_x.unwrap() && count_x.unwrap() < encoding_x.unwrap()
                );
                assert!(
                    editor_bottom > 675.0,
                    "encoding picker must not inflate the status bar"
                );
            }
        }
    }

    #[test]
    fn status_encoding_opens_picker_without_changing_text_and_selection_count_follows_it() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("中文".to_owned());
        app.active_mut().unwrap().sync_draft();
        app.active_mut().unwrap().editor_state.selected_characters = 2;
        let mut encoding_pos = None;
        for frame in 0..5 {
            let events = if [2, 3].contains(&frame) {
                let pos = encoding_pos.unwrap();
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::default(),
                    },
                ]
            } else {
                vec![]
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.status_bar(ctx, &DARK),
            );
            let mut selected_x = None;
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    if text.galley.text() == "UTF-8" && text.pos.y > 650.0 {
                        encoding_pos = Some(text.pos + text.galley.size() * 0.5);
                    }
                    if text.galley.text() == "选中2字" {
                        selected_x = Some(text.pos.x);
                    }
                }
            }
            assert!(selected_x.unwrap() > encoding_pos.unwrap().x);
        }
        assert_eq!(app.active().unwrap().encoding, recovery::Encoding::Utf8);
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("中文"));
    }

    #[test]
    fn status_switches_between_logical_cursor_line_and_selected_characters() {
        for lang in [Lang::ZhCn, Lang::En] {
            let ctx = egui::Context::default();
            setup_fonts(&ctx);
            let mut app = LiteTextApp {
                lang,
                ..Default::default()
            };
            app.new_document();
            for (line, count) in [(0, 0), (999, 0), (999, 22), (7, 0)] {
                let state = &mut app.active_mut().unwrap().editor_state;
                state.cursor_line = line;
                state.selected_characters = count;
                let expected = if count == 0 {
                    tr(lang).cursor_line.replace("{n}", &(line + 1).to_string())
                } else {
                    tr(lang)
                        .selected_characters
                        .replace("{n}", &count.to_string())
                };
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.status_bar(ctx, &DARK),
                );
                assert!(output.shapes.iter().any(
                    |s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == expected)
                ));
            }
        }
    }

    #[test]
    fn hex_zoom_updates_header_and_body_fonts_without_changing_bytes_or_selection() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("abcdef0123456789".repeat(100));
        file.sync_draft();
        let bytes = file.bytes.clone();
        let mut selection = Some((2, 4));
        let mut anchor = None;
        for size in [10.0, 13.5, 32.0] {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        hex_view(
                            ui,
                            file,
                            &DARK,
                            &mut selection,
                            &mut anchor,
                            &HexViewOpts {
                                font_size: size,
                                upper: true,
                                dim_zero: false,
                                show_ascii: true,
                                show_invisible: false,
                            },
                            Lang::En,
                        );
                    });
                },
            );
            let mut header = false;
            let mut body = false;
            for shape in output.shapes {
                if let egui::Shape::Text(t) = shape.shape
                    && (t.galley.text().starts_with("Address")
                        || t.galley.text().starts_with("00000000"))
                {
                    assert_eq!(t.galley.job.sections[0].format.font_id.size, size - 0.5);
                    header |= t.galley.text().starts_with("Address");
                    body |= t.galley.text().starts_with("00000000");
                }
            }
            assert!(header && body);
            assert_eq!(selection, Some((2, 4)));
            assert_eq!(file.bytes, bytes);
        }
    }

    #[test]
    fn folder_action_resolves_parent_and_does_not_close_tabs() {
        assert!(file_parent_folder(std::path::Path::new("")).is_err());
        let parent = file_parent_folder(std::path::Path::new("docs/PROGRESS.md")).unwrap();
        assert!(parent.is_absolute());
        assert!(parent.ends_with("docs"));
        let mut app = LiteTextApp::default();
        app.new_document();
        assert!(
            app.closing_ids(&TabAction::OpenFolder(app.active_id.unwrap()))
                .is_empty()
        );
        assert_eq!(app.files.len(), 1);
    }

    #[test]
    fn status_bar_hides_filename_and_path_click_copies_without_selection() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.path = PathBuf::from(if cfg!(windows) {
            r"C:\example\directory\document.txt"
        } else {
            "/example/directory/document.txt"
        });
        let displayed_path = display_path(&file.path);
        file.name = "document.txt".to_owned();
        file.draft_text = Some("中文hello".to_owned());
        file.sync_draft();
        let mut click = None;
        let mut copied = false;
        for frame in 0..4 {
            let events = if frame >= 2 {
                let pos = click.expect("文件路径应已在状态栏渲染");
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::default(),
                    },
                ]
            } else {
                vec![]
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.status_bar(ctx, &DARK);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(
                            ui.max_rect().bottom() < 700.0,
                            "状态栏不应遮挡编辑区与横向滚动条"
                        );
                    });
                },
            );
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    assert_ne!(text.galley.text(), "document.txt");
                    if text.galley.text() == displayed_path {
                        click = Some(text.pos + text.galley.size() * 0.5);
                    }
                }
            }
            copied |= output.platform_output.commands.iter().any(
                |cmd| matches!(cmd, egui::OutputCommand::CopyText(text) if text == &displayed_path),
            );
        }
        assert!(copied);
        let start = ctx
            .data(|d| {
                d.get_temp::<f64>(egui::Id::new((
                    "copied_path_toast",
                    displayed_path.as_str(),
                )))
            })
            .unwrap();
        for (age, visible) in [(0.3, true), (1.2, false)] {
            let mut last = None;
            for _ in 0..2 {
                last = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        time: Some(start + age),
                        ..Default::default()
                    },
                    |ctx| app.status_bar(ctx, &DARK),
                ));
            }
            let bubble = last
                .unwrap()
                .shapes
                .into_iter()
                .find_map(|s| match s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "已复制文件地址" => {
                        Some(t.pos)
                    }
                    _ => None,
                });
            assert_eq!(bubble.is_some(), visible);
            if let Some(pos) = bubble {
                assert!(pos.y < click.unwrap().y - 10.0);
            }
        }
        assert_eq!(app.active().unwrap().character_count, 7);
    }

    #[test]
    fn windows_extended_paths_are_normalized_for_display() {
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\D:\code\phones\config\adb-ports.json"),
            r"D:\code\phones\config\adb-ports.json"
        );
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\UNC\server\share\file.txt"),
            r"\\server\share\file.txt"
        );
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\Volume{1234}\file.txt"),
            r"\\?\Volume{1234}\file.txt"
        );
    }

    #[test]
    #[ignore = "manual benchmark using an external user-provided log"]
    fn benchmark_user_log_editor() {
        let path = std::env::var_os("LITETEXT_BENCH_FILE").expect("LITETEXT_BENCH_FILE");
        let original = std::fs::read(&path).unwrap();
        let mut app = LiteTextApp::default();
        let started = std::time::Instant::now();
        app.open_paths(vec![PathBuf::from(&path)]);
        eprintln!("open: {:?}", started.elapsed());
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        for frame in 0..12 {
            workspace_theme::configure(
                app.active_mut().unwrap(),
                &workspace_theme::WorkspaceTheme::default(),
                true,
            );
            let start = std::time::Instant::now();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    time: Some(frame as f64),
                    events: match frame {
                        7 => vec![egui::Event::Text("benchmark edit".to_owned())],
                        9 => vec![
                            egui::Event::PointerMoved(egui::pos2(200.0, 200.0)),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(-100.0, -5000.0),
                                modifiers: egui::Modifiers::default(),
                            },
                        ],
                        _ => vec![],
                    },
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, frame == 6, Lang::ZhCn);
                    });
                },
            );
            let _ = ctx.tessellate(output.shapes, output.pixels_per_point);
            eprintln!("frame {frame}: {:?}", start.elapsed());
        }
        assert!(
            app.active()
                .unwrap()
                .draft_text
                .as_ref()
                .unwrap()
                .contains("benchmark edit")
        );
        assert_eq!(
            std::fs::read(path).unwrap(),
            original,
            "基准测试不允许修改用户日志"
        );
    }

    #[test]
    fn double_click_empty_tab_strip_creates_only_when_space_is_available() {
        for count in [0, 1, 2, 20] {
            let ctx = egui::Context::default();
            let mut app = LiteTextApp {
                vertical_tabs: false,
                ..Default::default()
            };
            for _ in 0..count {
                app.new_document();
            }
            let original_ids: Vec<_> = app.files.iter().map(|f| f.id).collect();
            let mut frame = 0;
            let mut draw = |app: &mut LiteTextApp, events| {
                frame += 1;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        time: Some(frame as f64 * 0.04),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.top_bar(ctx, &DARK),
                );
            };
            for _ in 0..3 {
                draw(&mut app, vec![]);
            }
            let blank = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("tab_blank_new_rect")));
            if count == 20 {
                assert!(
                    blank.is_none(),
                    "overflow must not create a blank-area action"
                );
                continue;
            }
            let pos = blank
                .expect("sparse tabs should leave an interactive blank area")
                .center();
            for click in 0..2 {
                for pressed in [true, false] {
                    draw(
                        &mut app,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                    );
                }
                assert_eq!(app.files.len(), count + usize::from(click == 1));
            }
            assert_eq!(
                app.files[..count].iter().map(|f| f.id).collect::<Vec<_>>(),
                original_ids
            );
            assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(""));
            assert_eq!(app.focus_editor, app.active_id);
            // Reuse the remaining blank area with a modal active: no action.
            app.show_settings = true;
            draw(&mut app, vec![]);
            assert!(
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("tab_blank_new_rect")))
                    .is_none()
            );
        }
    }

    #[test]
    fn tab_close_gestures_follow_the_configured_mode() {
        use egui::PointerButton;
        let modes = [
            (TabCloseMode::DoubleClick, true, false),
            (TabCloseMode::MiddleClick, false, true),
            (TabCloseMode::DoubleOrMiddle, true, true),
            (TabCloseMode::Button, false, false),
            (TabCloseMode::ButtonOrDouble, true, false),
            (TabCloseMode::ButtonOrMiddle, false, true),
        ];
        for (mode, double_closes, middle_closes) in modes {
            for middle in [false, true] {
                let ctx = egui::Context::default();
                setup_fonts(&ctx);
                let mut app = LiteTextApp {
                    vertical_tabs: false,
                    tab_close_mode: mode,
                    ..Default::default()
                };
                app.new_document();
                let id = app.active_id.unwrap();
                let mut frame = 0;
                let mut draw = |app: &mut LiteTextApp, events| {
                    frame += 1;
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(900.0, 600.0),
                            )),
                            time: Some(frame as f64 * 0.05),
                            events,
                            ..Default::default()
                        },
                        |ctx| app.top_bar(ctx, &DARK),
                    );
                };
                for _ in 0..3 {
                    draw(&mut app, vec![]);
                }
                let rect = ctx
                    .data(|data| {
                        data.get_temp::<egui::Rect>(egui::Id::new(("normal_tab_rect", id)))
                    })
                    .expect("the normal tab must be painted");
                let pos = rect.center();
                let mut click = |app: &mut LiteTextApp, button| {
                    for pressed in [true, false] {
                        draw(
                            app,
                            vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button,
                                    pressed,
                                    modifiers: Default::default(),
                                },
                            ],
                        );
                    }
                };
                if middle {
                    click(&mut app, PointerButton::Middle);
                } else {
                    click(&mut app, PointerButton::Primary);
                    click(&mut app, PointerButton::Primary);
                }
                let closed = !app.files.iter().any(|file| file.id == id);
                let expected = if middle { middle_closes } else { double_closes };
                assert_eq!(
                    closed,
                    expected,
                    "mode {mode:?} with {} gesture",
                    if middle {
                        "middle-click"
                    } else {
                        "double-click"
                    }
                );
            }
        }
    }

    #[test]
    fn tab_bar_scrolls_horizontally_with_mouse_wheel_only_when_hovered() {
        let scroll_distance = |pointer: egui::Pos2, delta: egui::Vec2, count: usize| {
            let ctx = egui::Context::default();
            let mut app = LiteTextApp {
                vertical_tabs: false,
                ..Default::default()
            };
            for _ in 0..count {
                app.new_document();
            }
            let first_title = app.files[0].name.clone();
            let mut first_x = None;
            let mut last_x = None;
            for frame in 0..8 {
                let mut events = vec![egui::Event::PointerMoved(pointer)];
                if frame == 2 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta,
                        modifiers: egui::Modifiers::default(),
                    });
                }
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        time: Some(frame as f64 / 60.0),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.top_bar(ctx, &DARK),
                );
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape
                        && text.galley.text() == first_title
                    {
                        if frame == 1 {
                            first_x = Some(text.pos.x);
                        }
                        last_x = Some(text.pos.x);
                    }
                }
            }
            first_x.unwrap() - last_x.unwrap()
        };
        let hover = egui::pos2(100.0, 20.0);
        assert!(scroll_distance(hover, egui::vec2(0.0, -120.0), 20) > 50.0);
        assert!(scroll_distance(hover, egui::vec2(-120.0, 0.0), 20) > 50.0);
        assert_eq!(
            scroll_distance(egui::pos2(100.0, 200.0), egui::vec2(0.0, -120.0), 20),
            0.0
        );
        assert_eq!(
            scroll_distance(egui::pos2(1050.0, 20.0), egui::vec2(0.0, -120.0), 20),
            0.0
        );
        assert_eq!(scroll_distance(hover, egui::vec2(0.0, -120.0), 2), 0.0);
    }

    #[test]
    fn untitled_numbers_reuse_open_slots_without_reusing_widget_ids() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("saved.txt");
        std::fs::write(&path, "saved").unwrap();
        let mut app = LiteTextApp::default();
        app.open_paths(vec![path]);
        app.new_document();
        let first = app.active_id.unwrap();
        assert_eq!(app.active().unwrap().name, "未命名 1");
        app.new_document();
        assert_eq!(app.active().unwrap().name, "未命名 2");
        app.close_tab(first);
        app.lang = Lang::En;
        app.new_document();
        assert_eq!(app.active().unwrap().name, "Untitled 1");
        assert!(app.active_id.unwrap() > first);
        let second = app.files.iter().find(|f| f.name == "未命名 2").unwrap().id;
        app.close_tab(second);
        app.new_document();
        assert_eq!(app.active().unwrap().name, "Untitled 2");
        let saved = app
            .files
            .iter()
            .find(|f| !f.path.as_os_str().is_empty())
            .unwrap()
            .id;
        app.close_others(saved);
        app.new_document();
        assert_eq!(app.active().unwrap().name, "Untitled 1");
    }

    #[test]
    fn new_documents_are_independent_and_not_recent_files() {
        let mut app = LiteTextApp::default();
        app.new_document();
        let first_id = app.active_id.unwrap();
        app.active_mut().unwrap().draft_text = Some("第一份草稿\nhello".to_owned());
        app.active_mut().unwrap().sync_draft();
        app.new_document();
        let second = app.active().unwrap();
        assert_ne!(second.id, first_id);
        assert_ne!(app.files[0].name, second.name);
        assert_eq!(second.draft_text.as_deref(), Some(""));
        assert_eq!(second.line_count(), 1);
        assert!(second.bytes.is_empty());
        assert!(second.path.as_os_str().is_empty());
        assert_eq!(app.focus_editor, Some(second.id));
        assert!(app.recent_files.is_empty());
        assert_eq!(
            app.files[0].draft_text.as_deref(),
            Some("第一份草稿\nhello")
        );
    }

    #[test]
    fn draft_editor_accepts_input_and_keeps_hex_bytes_in_sync() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        for frame in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events: if frame == 2 {
                        vec![egui::Event::Text("hello\nworld\n".to_owned())]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, frame == 0, Lang::ZhCn);
                    });
                },
            );
        }
        let file = app.active().unwrap();
        assert_eq!(file.draft_text.as_deref(), Some("hello\nworld\n"));
        assert_eq!(&file.bytes[..], b"hello\nworld\n");
        assert_eq!(file.line_count(), 3);
    }

    #[test]
    fn recent_files_open_on_hover_in_side_menu_and_accept_clicks() {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let mut app = LiteTextApp {
            vertical_tabs: false,
            show_menu: true,
            recent_files: vec![path.clone()],
            ..Default::default()
        };
        let anchor = egui::Rect::from_min_size(egui::pos2(1030.0, 7.0), egui::vec2(28.0, 24.0));
        let mut recent_pos = None;
        let mut file_pos = None;
        for frame in 0..7 {
            let mut events = Vec::new();
            if frame >= 2 {
                let pos = if frame < 4 {
                    recent_pos.unwrap()
                } else {
                    file_pos.unwrap()
                };
                events.push(egui::Event::PointerMoved(pos));
                if frame >= 5 {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 5,
                        modifiers: egui::Modifiers::default(),
                    });
                }
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.app_menu(ctx, anchor, &DARK),
            );
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    if text.galley.text().contains(tr(app.lang).open_recent) {
                        recent_pos = Some(text.pos + egui::vec2(20.0, 8.0));
                    }
                    if text.galley.text() == "Cargo.toml" {
                        file_pos = Some(text.pos + egui::vec2(12.0, 8.0));
                    }
                }
            }
            if frame == 3 {
                assert!(app.menu_recent_open, "无需点击就应展开最近文件");
                let recent = recent_pos.unwrap();
                let file = file_pos.expect("子菜单应显示最近文件");
                assert!(file.x < recent.x - 200.0, "子菜单应出现在主菜单左侧");
                assert!((file.y - recent.y).abs() < 10.0, "子菜单应与最近文件行对齐");
            }
            if frame == 4 {
                assert!(app.menu_recent_open, "移入子菜单时应保持展开");
            }
        }
        assert!(!app.show_menu);
        assert_eq!(app.active().unwrap().path, path.canonicalize().unwrap());
    }

    #[test]
    fn app_menu_opens_below_button_and_requests_empty_new_window() {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp {
            show_menu: true,
            ..Default::default()
        };
        let anchor = egui::Rect::from_min_size(egui::pos2(1030.0, 7.0), egui::vec2(28.0, 24.0));
        let mut new_pos = None;
        for frame in 0..4 {
            let events = if frame >= 2 {
                let pos = new_pos.expect("新建菜单项应已渲染");
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 2,
                        modifiers: egui::Modifiers::default(),
                    },
                ]
            } else {
                vec![]
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    apply_style(ctx, &DARK);
                    app.app_menu(ctx, anchor, &DARK);
                },
            );
            if frame == 1 {
                for shape in output.shapes {
                    if let egui::Shape::Text(text) = shape.shape {
                        assert!(text.pos.y > anchor.bottom());
                        if text.galley.text() == "新窗口" {
                            new_pos = Some(text.pos + egui::vec2(8.0, 8.0));
                        }
                    }
                }
                assert!(!app.show_settings);
            }
        }
        assert!(!app.show_menu);
        assert!(app.new_window_requested);
        assert!(app.files.is_empty());
    }

    #[test]
    fn welcome_rendered_content_is_vertically_centered() {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp::default();
        // 覆盖连续帧，避免只验证首帧、遗漏滚动区布局稳定后的偏移。
        for frame in 0..5 {
            let mut content_center_y = 0.0;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    apply_style(ctx, &DARK);
                    app.top_bar(ctx, &DARK);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().inner_margin(egui::Margin::ZERO))
                        .show(ctx, |ui| {
                            content_center_y = ui.available_rect_before_wrap().center().y;
                            welcome_screen(ui, &mut app, &DARK);
                        });
                },
            );
            let mut tagline_y = None;
            let mut recent_y = None;
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    if text.galley.text() == tr(app.lang).tagline {
                        tagline_y = Some(text.pos.y + text.galley.size().y * 0.5);
                    }
                    if text.galley.text() == tr(app.lang).recent {
                        recent_y = Some(text.pos.y + text.galley.size().y * 0.5);
                    }
                }
            }
            let tagline_y = tagline_y.expect("欢迎说明应实际渲染");
            let recent_y = recent_y.expect("最近打开标题应实际渲染");
            assert!(
                (tagline_y - (content_center_y - 100.0)).abs() < 5.0,
                "frame {frame}"
            );
            assert!(
                (recent_y - (content_center_y - 122.0)).abs() < 5.0,
                "frame {frame}"
            );
        }
    }

    #[test]
    fn welcome_columns_are_centered_and_inset() {
        for size in [
            egui::vec2(640.0, 412.0),
            egui::vec2(1080.0, 682.0),
            egui::vec2(1600.0, 900.0),
        ] {
            let bounds = egui::Rect::from_min_size(egui::pos2(0.0, 38.0), size);
            let (left, recent) = welcome_rects(bounds);
            assert!((left.left() + recent.right() - 2.0 * bounds.center().x).abs() < 0.001);
            assert!(left.left() >= bounds.left() + 24.0);
            assert!(recent.right() <= bounds.right() - 24.0);
            assert!(recent.left() - left.right() >= 24.0);
            assert!((recent.top() - (bounds.center().y - 139.0)).abs() < 0.001);
            assert!((left.top() - (bounds.center().y - 169.0)).abs() < 0.001);
            assert!(left.top() >= bounds.top());
        }
    }

    #[test]
    fn tab_width_shares_area_with_bounds() {
        assert_eq!(tab_width_for(2, 1000.0), 160.0); // 均分超上限 → 上限
        assert_eq!(tab_width_for(10, 1072.0), 100.0); // 扣除 9 个间距后正好均分
        let width = tab_width_for(10, 1000.0);
        assert!((width * 10.0 + TAB_GAP * 9.0 - 1000.0).abs() < 0.001);
        assert_eq!(tab_width_for(20, 1000.0), 90.0); // 低于下限 → 下限（触发滚动）
    }

    #[test]
    fn tab_titles_keep_prefix_within_width() {
        let measure = |s: &str| s.chars().count() as f32;
        assert_eq!(elide_tab_title("notes.txt", 9.0, measure), "notes.txt");
        assert_eq!(
            elide_tab_title("project/notes.txt", 10.0, measure),
            "project..."
        );
        assert_eq!(
            elide_tab_title("very-long-filename.txt", 8.0, measure),
            "very-..."
        );
        assert_eq!(
            elide_tab_title("目录/中文阅读笔记.txt", 9.0, measure),
            "目录/中文阅..."
        );
        assert_eq!(elide_tab_title("notes.txt", 3.0, measure), "...");
        assert_eq!(elide_tab_title("notes.txt", 2.0, measure), "");
        assert_eq!(elide_tab_title("notes.txt", 0.0, measure), "");
    }

    #[test]
    fn tab_titles_use_measured_width_instead_of_character_count() {
        let measure = |s: &str| {
            s.chars()
                .map(|c| if c.is_ascii() { 1.0 } else { 2.0 })
                .sum()
        };
        let title = elide_tab_title("目录/中文笔记.txt", 10.0, measure);
        assert_eq!(title, "目录/中...");
        assert!(measure(&title) <= 10.0);
    }

    #[test]
    fn tab_spacing_and_drag_gap_share_coordinates() {
        let origin = 14.0;
        let width = 100.0;
        let step = width + TAB_GAP;
        let xs = layout_tab_xs(3, origin, step, None);
        assert_eq!(xs, vec![14.0, 122.0, 230.0]);
        assert_eq!(xs[1] - (xs[0] + width), TAB_GAP);
        let gap = origin + step;
        assert_eq!(
            layout_tab_xs(3, origin, step, Some(gap)),
            vec![14.0, 230.0, 338.0]
        );
        assert_eq!(tab_slot_for_pointer(gap + width / 2.0, origin, step, 3), 1);
    }

    #[test]
    fn hover_slot_clamps_to_bounds() {
        assert_eq!(tab_slot_for_pointer(-50.0, 0.0, 100.0, 3), 0); // 左越界
        assert_eq!(tab_slot_for_pointer(50.0, 0.0, 100.0, 3), 0); // 第 0 格
        assert_eq!(tab_slot_for_pointer(150.0, 0.0, 100.0, 3), 1); // 第 1 格
        assert_eq!(tab_slot_for_pointer(999.0, 0.0, 100.0, 3), 3); // 右越界 → 末尾之后
    }

    #[test]
    fn gap_skips_exactly_one_slot() {
        // 无间隙：紧密排列
        assert_eq!(layout_tab_xs(3, 0.0, 100.0, None), vec![0.0, 100.0, 200.0]);
        // 间隙在第 1 槽：第 0 个不动，后面顺移
        assert_eq!(
            layout_tab_xs(3, 0.0, 100.0, Some(100.0)),
            vec![0.0, 200.0, 300.0]
        );
        // 间隙在最前：全部顺移
        assert_eq!(
            layout_tab_xs(3, 0.0, 100.0, Some(0.0)),
            vec![100.0, 200.0, 300.0]
        );
        // 间隙在最后：顺序不变（末尾留空）
        assert_eq!(
            layout_tab_xs(3, 0.0, 100.0, Some(300.0)),
            vec![0.0, 100.0, 200.0]
        );
        // 动画中间态（间隙滑到半格处）：首个中心越过 gx 的槽位让位
        assert_eq!(
            layout_tab_xs(3, 0.0, 100.0, Some(60.0)),
            vec![0.0, 200.0, 300.0]
        );
    }

    #[test]
    fn insert_id_places_at_slot() {
        assert_eq!(insert_id(&[1, 2, 3], 9, 1), vec![1, 9, 2, 3]);
        assert_eq!(insert_id(&[1, 2, 3], 9, 0), vec![9, 1, 2, 3]);
        assert_eq!(insert_id(&[1, 2, 3], 9, 3), vec![1, 2, 3, 9]);
        // 越界槽位收拢
        assert_eq!(insert_id(&[1, 2, 3], 9, 99), vec![1, 2, 3, 9]);
    }

    #[test]
    fn fillets_hug_bottom_corners() {
        let rect = egui::Rect::from_min_max(egui::pos2(100.0, 6.0), egui::pos2(200.0, 38.0));
        let [(l_rect, l_circle), (r_rect, r_circle)] = tab_fillet_shapes(&rect);
        let r = TAB_FILLET_RADIUS; // 8.0
        // 左：矩形贴在标签左下角外侧，打底圆心在其左上
        assert_eq!(l_rect.min, egui::pos2(100.0 - r, 38.0 - r));
        assert_eq!(l_rect.max, egui::pos2(100.0, 38.0));
        assert_eq!(l_circle, egui::pos2(100.0 - r, 38.0 - r));
        // 右：镜像
        assert_eq!(r_rect.min, egui::pos2(200.0, 38.0 - r));
        assert_eq!(r_rect.max, egui::pos2(200.0 + r, 38.0));
        assert_eq!(r_circle, egui::pos2(200.0 + r, 38.0 - r));
    }
}

#[cfg(test)]
mod hex_encoding_tests;
