//! Explicit CI-only launch path. Constructs a fresh fixture, never the persisted
//! application. Synthetic egui input stays inside this window, not the desktop.
use eframe::egui;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const NATIVE_TIMEOUT: Duration = Duration::from_secs(45);

fn resized_target(initial: egui::Vec2) -> egui::Vec2 {
    egui::vec2(
        (initial.x - 160.0).max(320.0),
        (initial.y - 120.0).max(240.0),
    )
}

fn size_matches(actual: egui::Vec2, expected: egui::Vec2) -> bool {
    (actual.x - expected.x).abs() <= 2.0 && (actual.y - expected.y).abs() <= 2.0
}

fn progress(report: &Path, value: serde_json::Value) {
    eprintln!("LiteText smoke: {value}");
    if let Err(error) = std::fs::write(report.with_file_name("progress.json"), value.to_string()) {
        eprintln!(
            "Cannot write smoke progress beside {}: {error}",
            report.display()
        );
    }
}

fn checks(ctx: &egui::Context) -> Result<Vec<&'static str>, String> {
    let mut passed = Vec::new();
    let sql = crate::sql_plugin::format_sql("select id from users").map_err(|e| e.to_string())?;
    if !sql.contains("SELECT") || !sql.contains("FROM") {
        return Err("SQL formatter unavailable".into());
    }
    passed.push("format_sql");
    let html = crate::markdown_export::to_html("# Smoke\n\n**content**", "Smoke");
    if !html.contains("<h1") || !html.contains("<strong>content</strong>") {
        return Err("Markdown export unavailable".into());
    }
    passed.push("markdown_export");
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut app = crate::LiteTextApp {
        scratch_dir: Some(temp.path().to_path_buf()),
        ..Default::default()
    };
    app.new_document();
    app.active_mut().unwrap().draft_text = Some("alpha\nbeta\n".into());
    app.active_mut().unwrap().sync_draft();
    app.vertical_tabs = false;
    app.multiline_tabs = true;
    let groups = crate::workspace_theme::language_groups();
    if !groups
        .iter()
        .any(|(letter, names)| *letter == 'M' && names.iter().any(|name| name == "Markdown"))
    {
        return Err("Markdown language group missing".into());
    }
    passed.push("language_groups");
    app.open_command_palette();
    if !app.command_palette.open {
        return Err("Command palette unavailable".into());
    }
    app.command_palette.open = false;
    passed.push("command_palette");
    let mut carets = vec![1, 7];
    crate::block_select::move_carets(
        "alpha\nbeta\n",
        &mut carets,
        crate::block_select::Arrow::Right,
    );
    if carets != [2, 8] {
        return Err("Multi-caret movement failed".into());
    }
    passed.push("multi_caret");
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            ..Default::default()
        },
        |ctx| {
            app.top_bar(ctx, &crate::DARK);
            app.status_bar(ctx, &crate::DARK);
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::draft_editor(
                    ui,
                    app.active_mut().unwrap(),
                    &crate::DARK,
                    false,
                    crate::Lang::En,
                )
            });
        },
    );
    passed.push("editor_and_multiline_tabs_render");
    Ok(passed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    ResizeStart,
    ResizeSmall,
    ResizeSmallSettled,
    ResizeRestore,
    ResizeRestoreSettled,
    Home,
    LanguageOpen,
    LanguagePicked,
    Theme,
    ThemeBack,
    Shortcuts,
    ShortcutsBack,
    Closed,
    Restored,
    Done,
}

struct NativeSmoke {
    frames: usize,
    report: PathBuf,
    checks: Vec<&'static str>,
    app: crate::LiteTextApp,
    // Keep every fixture and eframe's own persistence alive until run_native exits.
    workspace: tempfile::TempDir,
    stage: Stage,
    events: VecDeque<Vec<egui::Event>>,
    settle: usize,
    scroll_inputs: usize,
    finished: bool,
    started: Instant,
    initial_size: egui::Vec2,
    last_logged_stage: Option<Stage>,
}

impl NativeSmoke {
    fn fixture(root: &Path) -> crate::LiteTextApp {
        let mut app = crate::LiteTextApp {
            lang: crate::Lang::ZhCn,
            show_settings: true,
            scratch_dir: Some(root.join("scratch-fixture")),
            terminal_installed: Some(vec![]),
            ..Default::default()
        };
        app.preferences.path_override = Some(root.join("preferences.json"));
        app
    }

    fn click(&mut self, rect: egui::Rect) {
        let pos = rect.center();
        self.events.push_back(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.events.push_back(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        self.settle = 8;
    }

    fn escape(&mut self) {
        for pressed in [true, false] {
            self.events.push_back(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.settle = 8;
    }

    fn rect(ctx: &egui::Context, id: egui::Id) -> Result<egui::Rect, String> {
        ctx.data(|d| d.get_temp::<egui::Rect>(id))
            .ok_or_else(|| format!("Missing production control rect: {id:?}"))
    }

    /// Cached control rects may exist outside the clip. Never click until the
    /// entire hit target is visible inside the actual production scroll viewport.
    fn reveal(&mut self, ctx: &egui::Context, key: &str) -> Result<Option<egui::Rect>, String> {
        let viewport = Self::rect(ctx, egui::Id::new("settings_home_scroll_rect"))?;
        let rect = Self::rect(ctx, egui::Id::new(key))?;
        if viewport.shrink(10.0).contains_rect(rect) {
            return Ok(Some(rect));
        }
        self.events.push_back(vec![
            egui::Event::PointerMoved(viewport.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(
                    0.0,
                    if rect.top() < viewport.top() {
                        60.0
                    } else {
                        -60.0
                    },
                ),
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        self.scroll_inputs += 1;
        self.settle = 8;
        Ok(None)
    }

    fn advance(&mut self, ctx: &egui::Context) -> Result<bool, String> {
        use Stage::*;
        if self.app.io_error.is_some() {
            return Err(format!("Fixture IO error: {:?}", self.app.io_error));
        }
        if !self.app.files.is_empty() {
            return Err("Settings smoke must never open a document".into());
        }
        match self.stage {
            ResizeStart => {
                // AppKit/eframe may constrain the initial window to the runner's
                // desktop. Restore that real content size, not an unreachable
                // hard-coded 1000x760 request. Initial layout has already settled.
                self.initial_size = ctx.screen_rect().size();
                let target = resized_target(self.initial_size);
                if self.initial_size.x - target.x < 80.0 || self.initial_size.y - target.y < 60.0 {
                    return Err(format!(
                        "Desktop too small for native resize coverage: {:?}",
                        self.initial_size
                    ));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target));
                self.stage = ResizeSmall;
            }
            ResizeSmall => {
                let size = ctx.screen_rect().size();
                if size_matches(size, resized_target(self.initial_size)) {
                    // The backend's new screen rect arrives before egui's anchored
                    // window has completed its next layout passes. Assert only
                    // after ten actual native updates, never on the resize frame.
                    self.stage = ResizeSmallSettled;
                    self.settle = 10;
                }
            }
            ResizeSmallSettled => {
                let screen = ctx.screen_rect();
                let close = Self::rect(ctx, egui::Id::new("settings_close_rect"))?;
                if !size_matches(screen.size(), resized_target(self.initial_size))
                    || !screen.contains_rect(close)
                {
                    return Err(format!(
                        "Settings close clipped after ten native resize layout frames: screen={screen:?}, close={close:?}, frame={}",
                        self.frames
                    ));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.initial_size));
                self.stage = ResizeRestore;
            }
            ResizeRestore => {
                if size_matches(ctx.screen_rect().size(), self.initial_size) {
                    self.stage = ResizeRestoreSettled;
                    self.settle = 10;
                }
            }
            ResizeRestoreSettled => {
                let screen = ctx.screen_rect();
                let close = Self::rect(ctx, egui::Id::new("settings_close_rect"))?;
                if !size_matches(screen.size(), self.initial_size) || !screen.contains_rect(close) {
                    return Err(format!(
                        "Settings close clipped after ten native restore layout frames: screen={screen:?}, close={close:?}, frame={}",
                        self.frames
                    ));
                }
                self.checks.push("native_settings_window_resize");
                self.stage = Home;
            }
            Home => {
                self.checks.push("native_settings_render");
                let button = Self::rect(ctx, egui::Id::new("settings_lang").with("button_rect"))?;
                self.click(button);
                self.stage = LanguageOpen;
            }
            LanguageOpen => {
                let option = Self::rect(
                    ctx,
                    egui::Id::new("settings_lang")
                        .with(("option_rect", crate::Lang::En.native_name())),
                )?;
                self.click(option);
                self.stage = LanguagePicked;
            }
            LanguagePicked => {
                if self.app.lang != crate::Lang::En {
                    return Err("Language dropdown did not apply English".into());
                }
                if let Some(rect) = self.reveal(ctx, "settings_workspace_theme_rect")? {
                    self.checks.push("native_settings_dropdown");
                    self.click(rect);
                    self.stage = Theme;
                }
            }
            Theme => {
                if !self.app.workspace_theme_page {
                    return Err("Theme navigation did not open the production subpage".into());
                }
                Self::rect(ctx, egui::Id::new("settings_close_rect"))?;
                self.escape();
                self.stage = ThemeBack;
            }
            ThemeBack => {
                if self.app.workspace_theme_page || !self.app.show_settings {
                    return Err("Escape did not return from theme to settings".into());
                }
                if let Some(rect) = self.reveal(ctx, "settings_shortcuts_rect")? {
                    self.click(rect);
                    self.stage = Shortcuts;
                }
            }
            Shortcuts => {
                if !self.app.shortcuts_page {
                    return Err("Shortcuts navigation did not open the production subpage".into());
                }
                self.escape();
                self.stage = ShortcutsBack;
            }
            ShortcutsBack => {
                if self.app.shortcuts_page || !self.app.show_settings {
                    return Err("Escape did not return from shortcuts to settings".into());
                }
                if self.reveal(ctx, "scratch_open_folder_rect")?.is_some() {
                    // The OS folder picker and Open Folder are deliberately never
                    // invoked. This path is an isolated fixture, not a user choice.
                    if self.app.scratch_dir.as_deref()
                        != Some(self.workspace.path().join("scratch-fixture").as_path())
                    {
                        return Err("Scratch fixture escaped the isolated directory".into());
                    }
                    if self.scroll_inputs == 0 {
                        return Err("Settings smoke failed to exercise scrolling".into());
                    }
                    self.checks.extend([
                        "native_settings_navigation",
                        "native_settings_scroll",
                        "native_settings_keyboard_return",
                    ]);
                    let close = Self::rect(ctx, egui::Id::new("settings_close_rect"))?;
                    self.click(close);
                    self.stage = Closed;
                }
            }
            Closed => {
                if self.app.show_settings {
                    return Err("Settings header close did not dismiss settings".into());
                }
                let mut restored = Self::fixture(self.workspace.path());
                // Remove the fixture values so this checks real production load,
                // not a comparison against values merely present in memory.
                restored.scratch_dir = None;
                restored.lang = crate::Lang::ZhCn;
                restored.load_preferences().map_err(|e| e.to_string())?;
                if restored.scratch_dir != Some(self.workspace.path().join("scratch-fixture"))
                    || restored.lang != crate::Lang::En
                {
                    return Err("Production settings close/save/load did not persist the isolated preferences".into());
                }
                if !self.workspace.path().join("preferences.json").is_file() {
                    return Err("Isolated preferences file missing".into());
                }
                self.app = restored;
                self.checks.push("native_settings_isolated_persistence");
                self.stage = Restored;
                self.settle = 8;
            }
            Restored => {
                self.escape();
                self.stage = Done;
            }
            Done => {
                if self.app.show_settings {
                    return Err("Escape did not close restored settings home".into());
                }
                self.checks.push("native_settings_keyboard_close");
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn finish(&mut self, ctx: &egui::Context, error: Option<String>) {
        self.finished = true;
        let value = serde_json::json!({
            "ok":error.is_none(), "error":error,
            "version":crate::updater::VERSION,"commit":crate::updater::BUILD_COMMIT,
            "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "frames":self.frames,"checks":self.checks,
            "input_mode":"native_eframe_synthetic_egui", "manual_acceptance":false,
            "isolation":{"fresh_app":true,"temporary_preferences":true,"temporary_scratch":true,"documents_opened":0,"global_input":false},
            "settings_scroll_inputs":self.scroll_inputs,
            "diagnostics":{
                "stage":format!("{:?}", self.stage),
                "initial_size":format!("{:?}", self.initial_size),
                "elapsed_seconds":self.started.elapsed().as_secs_f32(),
                "screen_rect":format!("{:?}", ctx.screen_rect()),
                "settings_close_rect":ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("settings_close_rect"))).map(|rect|format!("{rect:?}")),
                "settings_scroll_rect":ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect"))).map(|rect|format!("{rect:?}")),
            },
            "not_covered":["human_visual_review","native_folder_picker","OS_keyboard_and_pointer_delivery","restart_process"],
        });
        // Missing/invalid report fails the Python runner; never silently pass.
        progress(
            &self.report,
            serde_json::json!({"phase":"finished", "report":value}),
        );
        if let Err(error) = std::fs::write(&self.report, serde_json::to_vec_pretty(&value).unwrap())
        {
            eprintln!(
                "Cannot write smoke report {}: {error}",
                self.report.display()
            );
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for NativeSmoke {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // Replace user input for this CI-only window. No OS event injection,
        // clipboard, file drops, directory dialogs, or desktop automation.
        raw_input.events = self.events.pop_front().unwrap_or_default();
        raw_input.dropped_files.clear();
        raw_input.hovered_files.clear();
        raw_input.modifiers = egui::Modifiers::NONE;
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.finished {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.frames += 1;
        if self.last_logged_stage != Some(self.stage) || self.frames.is_multiple_of(120) {
            progress(
                &self.report,
                serde_json::json!({
                    "phase":"native_update", "stage":format!("{:?}", self.stage),
                    "frames":self.frames, "elapsed_seconds":self.started.elapsed().as_secs_f32(),
                    "screen_rect":format!("{:?}", ctx.screen_rect()),
                    "initial_size":format!("{:?}", self.initial_size),
                    "scroll_inputs":self.scroll_inputs,
                }),
            );
            self.last_logged_stage = Some(self.stage);
        }
        if self.started.elapsed() >= NATIVE_TIMEOUT || self.frames > 1600 {
            self.finish(
                ctx,
                Some(format!(
                    "Native settings smoke timed out at {:?} after {:?}",
                    self.stage,
                    self.started.elapsed()
                )),
            );
            return;
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("LiteText isolated native settings smoke");
            ui.label("Synthetic egui input — not human acceptance");
        });
        let pal = self.app.workspace_theme.palette(ctx.system_theme());
        crate::apply_style(ctx, &pal);
        self.app.settings_window(ctx, &pal);
        if self.events.is_empty() {
            if self.settle > 0 {
                self.settle -= 1;
            } else {
                match self.advance(ctx) {
                    Ok(true) => self.finish(ctx, None),
                    Err(error) => self.finish(ctx, Some(error)),
                    Ok(false) => {}
                }
            }
        }
        ctx.request_repaint();
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

pub(crate) fn run(report: &Path) -> eframe::Result {
    progress(report, serde_json::json!({"phase":"bootstrap"}));
    let headless = egui::Context::default();
    crate::setup_fonts(&headless);
    progress(report, serde_json::json!({"phase":"feature_checks"}));
    let passed = match checks(&headless) {
        Ok(passed) => passed,
        Err(error) => {
            progress(
                report,
                serde_json::json!({"phase":"feature_checks_failed","error":error}),
            );
            if let Err(write_error) = std::fs::write(
                report,
                serde_json::json!({"ok":false,"error":error}).to_string(),
            ) {
                eprintln!(
                    "Cannot write smoke failure report {}: {write_error}",
                    report.display()
                );
            }
            return Ok(());
        }
    };
    let workspace = match tempfile::tempdir() {
        Ok(workspace) => workspace,
        Err(error) => {
            progress(
                report,
                serde_json::json!({"phase":"workspace_failed","error":error.to_string()}),
            );
            if let Err(write_error) = std::fs::write(
                report,
                serde_json::json!({"ok":false,"error":error.to_string()}).to_string(),
            ) {
                eprintln!(
                    "Cannot write smoke failure report {}: {write_error}",
                    report.display()
                );
            }
            return Ok(());
        }
    };
    let app = NativeSmoke::fixture(workspace.path());
    let persistence_path = workspace.path().join("eframe-state.ron");
    let report = report.to_path_buf();
    progress(&report, serde_json::json!({"phase":"native_start"}));
    eframe::run_native(
        "LiteText isolated CI smoke",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([800.0, 600.0]),
            persist_window: false,
            persistence_path: Some(persistence_path),
            ..Default::default()
        },
        Box::new(move |cc| {
            crate::ime::install(&cc.egui_ctx);
            crate::setup_fonts(&cc.egui_ctx);
            Ok(Box::new(NativeSmoke {
                frames: 0,
                report,
                checks: passed,
                app,
                workspace,
                stage: Stage::ResizeStart,
                events: VecDeque::new(),
                settle: 8,
                scroll_inputs: 0,
                finished: false,
                started: Instant::now(),
                initial_size: egui::Vec2::ZERO,
                last_logged_stage: None,
            }))
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_resize_restores_observed_size_on_small_desktops() {
        use super::*;
        for initial in [egui::vec2(800.0, 600.0), egui::vec2(800.0, 560.0)] {
            let workspace = tempfile::tempdir().unwrap();
            let mut smoke = NativeSmoke {
                frames: 20,
                report: workspace.path().join("report.json"),
                checks: vec![],
                app: NativeSmoke::fixture(workspace.path()),
                workspace,
                stage: Stage::ResizeStart,
                events: VecDeque::new(),
                settle: 0,
                scroll_inputs: 0,
                finished: false,
                started: Instant::now(),
                initial_size: egui::Vec2::ZERO,
                last_logged_stage: None,
            };
            let ctx = egui::Context::default();
            let mut step = |size: egui::Vec2, expected: Stage| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new("settings_close_rect"),
                                egui::Rect::from_min_size(
                                    egui::pos2(100.0, 100.0),
                                    egui::vec2(32.0, 32.0),
                                ),
                            )
                        });
                        assert!(!smoke.advance(ctx).unwrap());
                    },
                );
                assert_eq!(smoke.stage, expected);
            };
            step(initial, Stage::ResizeSmall);
            step(initial, Stage::ResizeSmall); // old size is not acknowledgement
            step(resized_target(initial), Stage::ResizeSmallSettled);
            step(resized_target(initial), Stage::ResizeRestore);
            step(resized_target(initial), Stage::ResizeRestore); // not restored yet
            step(initial + egui::vec2(1.0, -1.0), Stage::ResizeRestoreSettled);
            step(initial, Stage::Home);
            assert_eq!(smoke.checks, ["native_settings_window_resize"]);
        }
        assert!(!size_matches(
            egui::vec2(640.0, 600.0),
            egui::vec2(800.0, 600.0)
        ));
    }

    #[test]
    fn checks_only_use_fresh_nonpersistent_workspaces() {
        let ctx = eframe::egui::Context::default();
        crate::setup_fonts(&ctx);
        assert_eq!(super::checks(&ctx).unwrap().len(), 6);
    }

    #[test]
    fn native_fixture_never_inherits_preferences_or_documents() {
        let root = tempfile::tempdir().unwrap();
        let app = super::NativeSmoke::fixture(root.path());
        assert!(app.files.is_empty());
        assert_eq!(
            app.preferences.path_override,
            Some(root.path().join("preferences.json"))
        );
        assert_eq!(app.scratch_dir, Some(root.path().join("scratch-fixture")));
        assert!(app.terminal_installed.as_ref().is_some_and(Vec::is_empty));
        assert!(!root.path().join("preferences.json").exists());
    }
}
