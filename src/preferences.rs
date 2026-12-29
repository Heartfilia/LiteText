//! Installation-independent user preferences; never stores document content.
use crate::{LiteTextApp, config, recovery};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    lang: crate::Lang,
    workspace_theme: crate::workspace_theme::WorkspaceTheme,
    workspace_font_size: f32,
    text_spacing: crate::typography::Spacing,
    line_spacing: crate::typography::LineSpacing,
    /// `None` in files written before this setting existed: keep the mode
    /// already restored from the application state instead of resetting it.
    /// The field-level default is important: the container default would
    /// supply `Some(Source)` and would reset that state.
    #[serde(default)]
    markdown_mode: Option<crate::markdown::Mode>,
    #[serde(default)]
    markdown_remote_images: bool,
    scratch_dir: Option<PathBuf>,
    tab_mode: crate::whitespace::TabMode,
    tab_close_mode: crate::TabCloseMode,
    #[serde(default)]
    vertical_tabs: bool,
    #[serde(default)]
    multiline_tabs: bool,
    #[serde(default)]
    draft_first_line_titles: bool,
    undo_limit: usize,
    #[serde(default, alias = "minimap_persistent")]
    minimap_mode: crate::minimap::Mode,
    #[serde(default = "restore_default")]
    restore_session_on_startup: bool,
    #[serde(default)]
    auto_save_seconds: u32,
    #[serde(default)]
    history_settings: crate::local_history::Settings,
    #[serde(default)]
    typing_effects: bool,
    #[serde(default)]
    typing_feel: crate::caret_motion::Feel,
    scrolling: crate::scroll_motion::Settings,
    ui_motion: bool,
    font_roles: crate::fonts::Profile,
    terminal: crate::terminal::Settings,
    updates: crate::updater::Settings,
    shortcut_keys: crate::shortcuts::Keymap,
    hex_case_upper: bool,
    dim_zeros: bool,
    show_ascii: bool,
    show_invisible: bool,
    inspector_width: f32,
}

fn restore_default() -> bool {
    crate::restore_session_default()
}

pub(crate) fn startup_restore_enabled(files: &config::Files) -> bool {
    match files.read(config::PREFERENCES) {
        Ok(bytes) => Preferences::decode(&bytes)
            .is_ok_and(|preferences| preferences.restore_session_on_startup),
        Err(error) => error.kind() == io::ErrorKind::NotFound && restore_default(),
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self::capture(&LiteTextApp::default())
    }
}

impl Preferences {
    /// Normalize the previous font fields before both loading and merging.
    /// A reset must not bring back a stale single-font selection on restart.
    fn decode(bytes: &[u8]) -> serde_json::Result<Self> {
        let mut json: serde_json::Value = serde_json::from_slice(bytes)?;
        Self::from_json(&mut json)
    }

    fn from_json(json: &mut serde_json::Value) -> serde_json::Result<Self> {
        if let Some(fields) = json.as_object_mut()
            && !fields.contains_key("font_roles")
        {
            let mut roles = fields
                .remove("claude_fonts")
                .unwrap_or_else(|| serde_json::json!({}));
            if roles.get("active").and_then(|v| v.as_bool()) != Some(true)
                && roles.get("prose").is_none_or(serde_json::Value::is_null)
                && let Some(choice) = fields.remove("workspace_font").filter(|v| !v.is_null())
                && let Some(roles) = roles.as_object_mut()
            {
                roles.insert("prose".into(), serde_json::json!({"Installed": choice}));
            }
            fields.insert("font_roles".into(), roles);
        }
        serde_json::from_value(json.take())
    }

    fn from_disk(path: &Path, bytes: &[u8]) -> serde_json::Result<Self> {
        let mut json: serde_json::Value = serde_json::from_slice(bytes)?;
        // Only v0.5.2's complete writer shape can use this fallback. Partial
        // preferences, explicit resets and newer fields remain authoritative.
        if let Some(fields) = json.as_object_mut()
            && [
                "workspace_font",
                "workspace_font_size",
                "restore_session_on_startup",
                "typing_effects",
                "shortcut_keys",
            ]
            .iter()
            .all(|k| fields.contains_key(*k))
            && [
                "font_roles",
                "claude_fonts",
                "typing_feel",
                "scrolling",
                "line_spacing",
                "ui_motion",
                "markdown_remote_images",
            ]
            .iter()
            .all(|k| !fields.contains_key(*k))
            && let Ok(data) = config::read_file(&path.with_extension("compat.json"))
            && let Ok(saved) = serde_json::from_slice::<ExtraPreferences>(&data)
        {
            let mut roles = serde_json::to_value(saved.font_roles)?;
            if let Some(choice) = fields.get("workspace_font").filter(|v| !v.is_null()) {
                roles["prose"] = serde_json::json!({"Installed":choice});
            }
            fields.insert("font_roles".into(), roles);
            fields.insert("scrolling".into(), serde_json::to_value(saved.scrolling)?);
            fields.insert("ui_motion".into(), saved.ui_motion.into());
            fields.insert("line_spacing".into(), serde_json::to_value(saved.line_spacing)?);
            fields.insert(
                "typing_feel".into(),
                serde_json::to_value(saved.typing_feel)?,
            );
            fields.insert(
                "markdown_remote_images".into(),
                saved.markdown_remote_images.into(),
            );
        }
        Self::from_json(&mut json)
    }

    fn capture(app: &LiteTextApp) -> Self {
        Self {
            lang: app.lang,
            workspace_theme: app.workspace_theme.clone(),
            workspace_font_size: app.workspace_font_size,
            text_spacing: app.text_spacing,
            line_spacing: app.line_spacing,
            markdown_mode: Some(app.markdown_mode),
            markdown_remote_images: app.markdown_remote_images,
            scratch_dir: app.scratch_dir.clone(),
            tab_mode: app.tab_mode,
            tab_close_mode: app.tab_close_mode,
            vertical_tabs: app.vertical_tabs,
            multiline_tabs: app.multiline_tabs,
            draft_first_line_titles: app.draft_first_line_titles,
            undo_limit: app.undo_limit.clamp(20, 500),
            minimap_mode: app.minimap_mode,
            restore_session_on_startup: app.restore_session_on_startup,
            auto_save_seconds: app.auto_save_seconds,
            history_settings: app.history_settings.clone(),
            typing_effects: app.typing_effects,
            typing_feel: app.typing_feel,
            scrolling: app.scrolling,
            ui_motion: app.ui_motion,
            font_roles: app.font_roles.clone(),
            terminal: app.terminal.clone(),
            updates: app.updates.clone(),
            shortcut_keys: app.shortcut_keys.clone(),
            hex_case_upper: app.hex_upper,
            dim_zeros: app.dim_zeros,
            show_ascii: app.show_ascii,
            show_invisible: app.show_invisible,
            inspector_width: app.inspector_width,
        }
    }

    fn apply(self, app: &mut LiteTextApp) {
        app.lang = self.lang;
        app.workspace_theme = self.workspace_theme;
        app.workspace_font_size = self.workspace_font_size;
        app.text_spacing = self.text_spacing;
        app.line_spacing = self.line_spacing;
        if let Some(mode) = self.markdown_mode {
            app.markdown_mode = mode;
        }
        app.markdown_remote_images = self.markdown_remote_images;
        app.scratch_dir = self.scratch_dir;
        app.tab_mode = self.tab_mode;
        app.tab_close_mode = self.tab_close_mode;
        app.vertical_tabs = self.vertical_tabs;
        app.multiline_tabs = self.multiline_tabs;
        app.draft_first_line_titles = self.draft_first_line_titles;
        app.undo_limit = self.undo_limit.clamp(20, 500);
        app.minimap_mode = self.minimap_mode;
        app.restore_session_on_startup = self.restore_session_on_startup;
        app.auto_save_seconds = self.auto_save_seconds;
        app.history_settings = self.history_settings;
        app.auto_save_state.clear();
        app.typing_effects = self.typing_effects;
        app.typing_feel = self.typing_feel;
        app.scrolling = self.scrolling.normalized();
        app.ui_motion = self.ui_motion;
        app.undo_limit_input = None;
        app.undo_limit_error = None;
        app.font_roles = self.font_roles;
        app.terminal = self.terminal;
        app.updates = self.updates;
        app.shortcut_keys = self.shortcut_keys;
        app.hex_upper = self.hex_case_upper;
        app.dim_zeros = self.dim_zeros;
        app.show_ascii = self.show_ascii;
        app.show_invisible = self.show_invisible;
        app.inspector_width = self.inspector_width;
    }
}

// The old writer serializes a fixed schema. Keep only the settings it
// drops, alongside the shared preferences, never documents or proxy settings.
#[derive(Serialize, Deserialize)]
struct ExtraPreferences {
    font_roles: crate::fonts::Profile,
    typing_feel: crate::caret_motion::Feel,
    #[serde(default)]
    scrolling: crate::scroll_motion::Settings,
    #[serde(default)]
    line_spacing: crate::typography::LineSpacing,
    #[serde(default = "crate::ui_motion::default_enabled")]
    ui_motion: bool,
    markdown_remote_images: bool,
}

fn preserve_extras(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let extra: ExtraPreferences = serde_json::from_slice(bytes)?;
    let dest = path.with_extension("compat.json");
    let data = serde_json::to_vec(&extra)?;
    match config::read_file(&dest) {
        Ok(old) if old == data => Ok(()),
        Ok(_) => recovery::atomic_write(&dest, &data),
        Err(e) if e.kind() == io::ErrorKind::NotFound => config::publish(&dest, &data),
        Err(e) => Err(e),
    }
}

#[derive(Default)]
pub(crate) struct State {
    last_settings: Option<Vec<u8>>,
    last_geometry: Option<Vec<u8>>,
    observed: Option<Vec<u8>>,
    // Last successfully flushed state of *this window*, independent of edits
    // another window may have made since our last save.
    baseline: Option<Vec<u8>>,
    pending_since: Option<Instant>,
    initialize_only: bool,
    seed_extras: bool,
    pub(crate) config: Option<config::Files>,
    /// Explicit isolated store for tests and the opt-in native smoke runner.
    pub(crate) path_override: Option<PathBuf>,
}

fn merge_changes(
    base: &serde_json::Value,
    local: &serde_json::Value,
    disk: &mut serde_json::Value,
) {
    use serde_json::Value;
    if base == local {
        return;
    }
    if let (Value::Object(before), Value::Object(after), Value::Object(current)) =
        (base, local, &mut *disk)
    {
        for key in before.keys().filter(|key| !after.contains_key(*key)) {
            current.remove(key);
        }
        for (key, value) in after {
            if before.get(key) == Some(value) {
                continue;
            }
            // A shortcut chord and a font choice each describe one selection.
            // Combining their individual fields can create a choice nobody made.
            if value.get("logical_key").is_some() || value.get("Installed").is_some() {
                current.insert(key.clone(), value.clone());
            } else if let (Some(old), Some(latest)) = (before.get(key), current.get_mut(key)) {
                merge_changes(old, value, latest);
            } else {
                current.insert(key.clone(), value.clone());
            }
        }
        // These fields encode a single mutually exclusive tab layout.
        let layout = ["vertical_tabs", "multiline_tabs"];
        if layout.iter().any(|k| before.get(*k) != after.get(*k)) {
            for key in layout {
                current.insert(key.to_owned(), after[key].clone());
            }
        }
    } else {
        *disk = local.clone();
    }
}

fn load(app: &mut LiteTextApp) -> io::Result<bool> {
    let Some(path) = app.preferences_path() else {
        return Ok(false);
    };
    match config::read_file(&path) {
        Ok(bytes) => {
            Preferences::from_disk(&path, &bytes)
                .map_err(io::Error::other)?
                .apply(app);
            // Profiles from the previous dev build already have these fields.
            // Seed their backup even if this window never edits a preference.
            app.preferences.seed_extras =
                serde_json::from_slice::<ExtraPreferences>(&bytes).is_ok();
            Ok(false)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A removed preferences file means defaults, even if a window
            // snapshot or last-settings.json still contains previous values.
            Preferences::default().apply(app);
            Ok(true)
        }
        Err(error) => Err(error),
    }
}

impl LiteTextApp {
    /// eframe periodically calls save even when no preferences changed.
    /// Remember only successful writes from this window: an idle window must
    /// not replace a newer window's geometry or recent files every five seconds.
    pub(crate) fn save_window_metadata(&mut self) {
        fn publish(path: &Path, bytes: Vec<u8>, last: &mut Option<Vec<u8>>) {
            if last.as_ref() == Some(&bytes) { return; }
            if recovery::atomic_write(path, &bytes).is_ok() { *last = Some(bytes); }
        }
        let Some(config) = &self.preferences.config else { return; };
        if let Ok(bytes) = serde_json::to_vec(self) {
            publish(&config.root.join(config::LAST_SETTINGS), bytes, &mut self.preferences.last_settings);
        }
        if let (Some(size), Some(pos)) = (self.window_size, self.window_pos)
            && let Ok(bytes) = serde_json::to_vec_pretty(&crate::WindowState { size, pos })
        {
            publish(&config.root.join(config::WINDOW), bytes, &mut self.preferences.last_geometry);
        }
    }

    fn preferences_path(&self) -> Option<PathBuf> {
        if let Some(path) = &self.preferences.path_override {
            return Some(path.clone());
        }
        let config = self.preferences.config.as_ref()?;
        Some(config.root.join(config::PREFERENCES))
    }

    pub(crate) fn load_preferences(&mut self) -> io::Result<()> {
        self.preferences.seed_extras = false;
        let result = load(self);
        // Even a failed load establishes a baseline. Do not replace unreadable
        // or corrupt data just because the first GUI frame is being rendered.
        self.preferences.observed =
            Some(serde_json::to_vec(&Preferences::capture(self)).map_err(io::Error::other)?);
        self.preferences
            .baseline
            .clone_from(&self.preferences.observed);
        self.preferences.pending_since = None;
        self.preferences.initialize_only = false;
        self.preferences.initialize_only = result?;
        self.preferences.pending_since =
            (self.preferences.initialize_only || self.preferences.seed_extras).then(Instant::now);
        Ok(())
    }

    pub(crate) fn preferences_repaint_after(&self) -> Option<Duration> {
        self.preferences
            .pending_since
            .map(|since| Duration::from_millis(500).saturating_sub(since.elapsed()))
    }

    /// Debounce typing, but flush when closing settings, exiting or installing.
    /// An unchanged live window must not overwrite another window's preferences.
    pub(crate) fn save_preferences(&mut self, force: bool) -> io::Result<()> {
        if self.preferences.config.is_none() && self.preferences.path_override.is_none() {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&Preferences::capture(self)).map_err(io::Error::other)?;
        if self.preferences.observed.as_ref() != Some(&bytes) {
            self.preferences.observed = Some(bytes.clone());
            self.preferences.pending_since = Some(Instant::now());
            self.preferences.initialize_only = false;
            self.preferences.seed_extras = false;
        }
        if let Some(since) = self.preferences.pending_since
            && (force || since.elapsed() >= Duration::from_millis(500))
            && let Some(path) = self.preferences_path()
        {
            // Back off all failures, including lock/read/backup failures.
            self.preferences.pending_since = Some(Instant::now());
            std::fs::create_dir_all(
                path.parent()
                    .ok_or_else(|| io::Error::other("Missing preferences directory"))?,
            )?;
            let lock = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(path.with_extension("lock"))?;
            config::lock_for(&lock, Duration::from_millis(50))?;
            if self.preferences.seed_extras {
                // A stale window must never restore its old selections over
                // another window's changes, or recreate a deleted profile.
                if let Ok(disk) = config::read_file(&path)
                    && serde_json::from_slice::<ExtraPreferences>(&disk).is_ok()
                {
                    preserve_extras(&path, &disk)?;
                }
                self.preferences.seed_extras = false;
                self.preferences.pending_since = None;
                return Ok(());
            }
            // Another window may have saved preferences since we started.
            if self.preferences.initialize_only {
                match config::publish(&path, &bytes) {
                    Ok(()) => preserve_extras(&path, &bytes)?,
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(err) => return Err(err),
                }
                self.preferences.pending_since = None;
                self.preferences.initialize_only = false;
                return Ok(());
            }
            let previous = match config::read_file(&path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            // Preserve invalid previous settings before replacing them on an
            // explicit edit; an unreadable file is never overwritten.
            let mut output = bytes.clone();
            if let Some(previous) = previous {
                match Preferences::from_disk(&path, &previous) {
                    Ok(latest) => {
                        if let Some(base) = &self.preferences.baseline {
                            let mut disk = serde_json::to_value(&latest)?;
                            merge_changes(
                                &serde_json::from_slice(base)?,
                                &serde_json::from_slice(&bytes)?,
                                &mut disk,
                            );
                            let merged = serde_json::from_value::<Preferences>(disk)?;
                            if !latest.shortcut_keys.has_conflicts()
                                && merged.shortcut_keys.has_conflicts()
                            {
                                return Err(io::Error::other(
                                    "快捷键与其他窗口的设置冲突，请重新选择 / Shortcut conflict with another window. Choose a different binding.",
                                ));
                            }
                            output = serde_json::to_vec(&merged)?;
                        }
                    }
                    Err(_) => {
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos();
                        std::fs::write(
                            path.with_extension(format!("invalid-{stamp}.json")),
                            previous,
                        )?;
                    }
                }
            }
            recovery::atomic_write(&path, &output)?;
            preserve_extras(&path, &output)?;
            self.preferences.baseline = Some(bytes);
            self.preferences.pending_since = None;
            self.preferences.initialize_only = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v052_rewrite_keeps_new_fields_and_explicit_profile_resets_win() {
        use crate::caret_motion::Feel;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let extra = path.with_extension("compat.json");
        let open = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(path.clone());
            app.load_preferences().unwrap();
            app
        };
        let mut app = open();
        app.typing_feel = Feel::Classic;
        app.scrolling.feel = crate::scroll_motion::Feel::Classic;
        app.scrolling.speed = 140;
        app.line_spacing = crate::typography::LineSpacing::Comfortable;
        app.ui_motion = false;
        app.font_roles = serde_json::from_value(
            serde_json::json!({"prose":"Sans","interface":"Serif","code":"System"}),
        )
        .unwrap();
        app.markdown_remote_images = true;
        app.save_preferences(true).unwrap();
        let fields: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&extra).unwrap()).unwrap();
        assert_eq!(fields.as_object().unwrap().len(), 6);
        std::fs::remove_file(&extra).unwrap();
        open().save_preferences(true).unwrap();
        assert!(extra.exists());
        let mut stale = open();
        let mut old: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for key in ["font_roles", "typing_feel", "scrolling", "line_spacing", "ui_motion", "markdown_remote_images"] {
            old.as_object_mut().unwrap().remove(key);
        }
        old["workspace_font"] = serde_json::Value::Null;
        old["workspace_font_size"] = serde_json::json!(19);
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let restored = open();
        assert_eq!(restored.font_roles, app.font_roles);
        assert_eq!(restored.typing_feel, Feel::Classic);
        assert_eq!(restored.scrolling, app.scrolling);
        assert_eq!(restored.line_spacing, app.line_spacing);
        assert!(!restored.ui_motion);
        assert!(restored.markdown_remote_images);
        stale.undo_limit = 99;
        stale.save_preferences(true).unwrap();
        let merged = open();
        assert_eq!(merged.workspace_font_size, 19.);
        assert_eq!(merged.undo_limit, 99);
        assert_eq!(merged.font_roles, app.font_roles);
        assert_eq!(merged.typing_feel, Feel::Classic);
        assert_eq!(merged.scrolling, app.scrolling);
        assert_eq!(merged.line_spacing, app.line_spacing);
        assert!(!merged.ui_motion);
        assert!(merged.markdown_remote_images);
        std::fs::remove_file(&path).unwrap();
        let mut reset = open();
        assert!(!reset.markdown_remote_images);
        assert_eq!(reset.font_roles, Default::default());
        assert_eq!(reset.typing_feel, Feel::Smooth);
        assert_eq!(reset.scrolling, Default::default());
        assert_eq!(reset.line_spacing, Default::default());
        assert!(reset.ui_motion);
        reset.save_preferences(true).unwrap();
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!open().markdown_remote_images);
        assert_eq!(open().typing_feel, Feel::Smooth);
    }

    #[test]
    fn font_roles_import_a_legacy_face_once_and_keep_resets_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let choice = crate::fonts::Choice {
            family: "Some Face".into(),
            path: dir.path().join("local.ttc"),
            index: 2,
        };
        let legacy = serde_json::json!({
            "workspace_font": choice,
            "workspace_font_builtin": false,
            "claude_fonts": {"active": false, "prose": null, "interface": null, "code": null}
        });
        std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let open = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(path.clone());
            app.load_preferences().unwrap();
            app
        };
        let mut a = open();
        let mut b = open();
        assert_eq!(a.selected_installed(), Some(choice.clone()));
        a.workspace_font_size = 22.;
        a.save_preferences(true).unwrap();
        assert_eq!(open().selected_installed(), Some(choice));
        b.font_roles = Default::default();
        b.save_preferences(true).unwrap();
        let restored = open();
        assert_eq!(restored.font_roles, crate::fonts::Profile::default());
        assert_eq!(restored.workspace_font_size, 22.);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(saved["font_roles"].is_object());
        for key in ["workspace_font", "workspace_font_builtin", "claude_fonts"] {
            assert!(saved.get(key).is_none());
        }
    }

    #[test]
    fn existing_role_choices_take_precedence_over_inactive_single_font() {
        let old = br#"{
            "workspace_font":{"family":"Old","path":"old.ttf"},
            "claude_fonts":{"active":true,"prose":null,"interface":"Serif","code":"System"},
            "typing_feel":"Smooth", "typing_effects":true, "workspace_font_size":16
        }"#;
        let mut app = LiteTextApp::default();
        Preferences::decode(old).unwrap().apply(&mut app);
        let saved = serde_json::to_value(Preferences::capture(&app)).unwrap();
        assert_eq!(
            saved["font_roles"],
            serde_json::json!({
                "prose":null, "interface":"Serif", "code":"System"
            })
        );
        assert_eq!(app.typing_feel, crate::caret_motion::Feel::Smooth);
        assert!(app.typing_effects);
        assert_eq!(app.workspace_font_size, 16.);
    }

    #[test]
    fn conflicting_shortcuts_across_windows_do_not_overwrite_valid_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let open = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(path.clone());
            app.load_preferences().unwrap();
            app
        };
        let shortcut =
            crate::egui::KeyboardShortcut::new(crate::egui::Modifiers::ALT, crate::egui::Key::F8);
        let mut a = open();
        let mut b = open();
        a.shortcut_keys =
            serde_json::from_value(serde_json::json!({"overrides":{"New":shortcut}})).unwrap();
        b.shortcut_keys =
            serde_json::from_value(serde_json::json!({"overrides":{"Open":shortcut}})).unwrap();
        a.save_preferences(true).unwrap();
        let valid = std::fs::read(&path).unwrap();
        assert!(b.save_preferences(true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), valid);
        b.shortcut_keys = Default::default();
        b.undo_limit = 132;
        b.save_preferences(true).unwrap();
        let result = open();
        assert_eq!(
            result.shortcut_keys.binding(crate::shortcuts::Action::New),
            Some(shortcut)
        );
        assert_eq!(result.undo_limit, 132);
    }

    #[test]
    fn preference_lock_timeout_preserves_disk_and_pending_changes_for_retry() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.load_preferences().unwrap();
        app.workspace_font_size = 19.;
        app.save_preferences(true).unwrap();
        let original = std::fs::read(&path).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).write(true).open(path.with_extension("lock")).unwrap();
        fs2::FileExt::try_lock_exclusive(&lock).unwrap();
        app.workspace_font_size = 24.;
        let start = Instant::now();
        assert_eq!(app.save_preferences(true).unwrap_err().kind(),io::ErrorKind::WouldBlock);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(std::fs::read(&path).unwrap(),original);
        assert!(app.preferences.pending_since.is_some());
        drop(lock);
        app.save_preferences(true).unwrap();
        assert_eq!(serde_json::from_slice::<Preferences>(&std::fs::read(path).unwrap()).unwrap().workspace_font_size,24.);
    }

    #[test]
    fn stale_window_writes_only_its_own_edits_across_multiple_flushes() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(dir.path().join("preferences.json"));
            app.load_preferences().unwrap();
            app
        };
        let mut a = open();
        let mut b = open();
        a.workspace_font_size = 27.0;
        a.vertical_tabs = false;
        a.multiline_tabs = true;
        a.markdown_remote_images = true;
        a.save_preferences(true).unwrap();
        b.undo_limit = 123;
        b.save_preferences(true).unwrap();
        b.typing_effects = true;
        b.save_preferences(true).unwrap();
        let result = open();
        assert_eq!(result.workspace_font_size, 27.0);
        assert!(result.markdown_remote_images && result.typing_effects);
        assert!(!result.vertical_tabs && result.multiline_tabs);
        assert_eq!(result.undo_limit, 123);
    }

    #[test]
    fn first_line_titles_round_trip_and_legacy_stays_off() {
        let mut app = LiteTextApp {
            draft_first_line_titles: true,
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&Preferences::capture(&app)).unwrap();
        let mut restored = LiteTextApp::default();
        serde_json::from_slice::<Preferences>(&bytes)
            .unwrap()
            .apply(&mut restored);
        assert!(restored.draft_first_line_titles);
        serde_json::from_str::<Preferences>("{}")
            .unwrap()
            .apply(&mut app);
        assert!(!app.draft_first_line_titles);
    }

    #[test]
    fn preferences_survive_reinstall_and_unchanged_windows_do_not_overwrite() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("data/preferences.json");
        let app = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(path.clone());
            app
        };
        let mut first = app();
        first.load_preferences().unwrap();
        let mut other = app();
        other.load_preferences().unwrap();
        first.lang = crate::Lang::En;
        first.terminal.show_toolbar_button = true;
        first.terminal.custom = true;
        first.terminal.custom_path = "/Applications/Otty.app".into();
        first.workspace_font_size = 18.0;
        first.text_spacing = crate::typography::Spacing::Comfortable;
        first.workspace_theme.preset = crate::workspace_theme::Preset::Nord;
        first.diagnostics_settings = crate::diagnostics::Settings {
            unlocked: true,
            enabled: true,
        };
        first.updates = serde_json::from_value(serde_json::json!({
            "proxy_enabled": true, "proxy_url": "http://127.0.0.1:7890"
        }))
        .unwrap();
        first.tab_mode = crate::whitespace::TabMode::Spaces4;
        first.tab_close_mode = crate::TabCloseMode::MiddleClick;
        first.markdown_mode = crate::markdown::Mode::Split;
        first.hex_upper = false;
        first.dim_zeros = true;
        first.show_ascii = false;
        first.show_invisible = true;
        first.inspector_width = 320.0;
        first.font_roles = crate::fonts::Profile::with_prose(crate::fonts::Choice {
            family: "HarmonyOS Sans".into(),
            path: "/tmp/HarmonyOS_Sans_Regular.ttf".into(),
            index: 2,
        });
        first.new_document();
        first.active_mut().unwrap().draft_text = Some("private document not a setting".into());
        first.save_preferences(true).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("private document"));
        assert!(!String::from_utf8_lossy(&bytes).contains("diagnostics"));
        other.save_preferences(true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let mut reinstalled = app(); // no window app.ron / installation files
        reinstalled.load_preferences().unwrap();
        assert_eq!(reinstalled.lang, crate::Lang::En);
        assert_eq!(reinstalled.font_roles, first.font_roles);
        assert_eq!(reinstalled.terminal, first.terminal);
        assert_eq!(reinstalled.workspace_font_size, 18.0);
        assert_eq!(
            reinstalled.text_spacing,
            crate::typography::Spacing::Comfortable
        );
        assert_eq!(reinstalled.tab_close_mode, crate::TabCloseMode::MiddleClick);
        assert_eq!(
            reinstalled.workspace_theme.preset,
            crate::workspace_theme::Preset::Nord
        );
        assert_eq!(reinstalled.markdown_mode, crate::markdown::Mode::Split);
        assert!(!reinstalled.hex_upper);
        assert!(reinstalled.dim_zeros);
        assert!(!reinstalled.show_ascii);
        assert!(reinstalled.show_invisible);
        assert_eq!(reinstalled.inspector_width, 320.0);
        assert!(
            !reinstalled.diagnostics_settings.unlocked && !reinstalled.diagnostics_settings.enabled
        );
        assert_eq!(
            serde_json::to_value(Preferences::capture(&reinstalled)).unwrap(),
            serde_json::to_value(Preferences::capture(&first)).unwrap()
        );
        assert!(reinstalled.files.is_empty());
    }

    #[test]
    fn vertical_tabs_round_trip_through_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        assert!(app.vertical_tabs);

        for enabled in [true, false] {
            app.vertical_tabs = enabled;
            app.save_preferences(true).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["vertical_tabs"], enabled);

            let mut restored = LiteTextApp::default();
            restored.preferences.path_override = Some(path.clone());
            restored.vertical_tabs = !enabled;
            restored.load_preferences().unwrap();
            assert_eq!(restored.vertical_tabs, enabled);
        }
    }

    #[test]
    fn preview_mode_migrates_legacy_booleans_and_missing_fields() {
        use crate::minimap::Mode;

        assert_eq!(LiteTextApp::default().minimap_mode, Mode::Dynamic);
        for (source, expected) in [
            (r#"{"minimap_persistent":true}"#, Mode::Persistent),
            (r#"{"minimap_persistent":false}"#, Mode::Dynamic),
            ("{}", Mode::Dynamic),
        ] {
            let prefs: Preferences = serde_json::from_str(source).unwrap();
            let mut app = LiteTextApp {
                minimap_mode: Mode::Off,
                ..Default::default()
            };
            prefs.apply(&mut app);
            assert_eq!(app.minimap_mode, expected, "preferences: {source}");

            let restored: LiteTextApp = serde_json::from_str(source).unwrap();
            assert_eq!(restored.minimap_mode, expected, "app state: {source}");
        }
    }

    #[test]
    fn preview_modes_save_and_restore_preferences_and_app_state() {
        use crate::minimap::Mode;

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        for (mode, name) in [
            (Mode::Dynamic, "dynamic"),
            (Mode::Persistent, "persistent"),
            (Mode::Off, "off"),
        ] {
            app.minimap_mode = mode;
            app.save_preferences(true).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(saved["minimap_mode"], name);
            assert!(saved.get("minimap_persistent").is_none());

            let mut restored = LiteTextApp {
                minimap_mode: if mode == Mode::Off {
                    Mode::Dynamic
                } else {
                    Mode::Off
                },
                ..Default::default()
            };
            restored.preferences.path_override = Some(path.clone());
            restored.load_preferences().unwrap();
            assert_eq!(restored.minimap_mode, mode);

            let saved_app = serde_json::to_vec(&app).unwrap();
            let saved: serde_json::Value = serde_json::from_slice(&saved_app).unwrap();
            assert_eq!(saved["minimap_mode"], name);
            assert!(saved.get("minimap_persistent").is_none());
            let restored: LiteTextApp = serde_json::from_slice(&saved_app).unwrap();
            assert_eq!(restored.minimap_mode, mode);
        }
    }

    #[test]
    fn preview_mode_rejects_unknown_names_and_non_boolean_legacy_values() {
        for source in [
            r#"{"minimap_mode":"hidden"}"#,
            r#"{"minimap_mode":1}"#,
            r#"{"minimap_persistent":1}"#,
        ] {
            assert!(
                serde_json::from_str::<Preferences>(source).is_err(),
                "{source}"
            );
            assert!(
                serde_json::from_str::<LiteTextApp>(source).is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn scrolling_defaults_merge_per_field_across_windows_and_limit_speed() {
        use crate::scroll_motion::{Feel, Settings};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let open = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(path.clone());
            app.load_preferences().unwrap();
            app
        };
        std::fs::write(&path, b"{}").unwrap();
        let mut left = open();
        let mut right = open();
        assert_eq!(left.scrolling, Settings::default());
        left.scrolling.speed = 150;
        right.scrolling.feel = Feel::Classic;
        left.save_preferences(true).unwrap();
        right.save_preferences(true).unwrap();
        let merged = open();
        assert_eq!(merged.scrolling.speed, 150);
        assert_eq!(merged.scrolling.feel, Feel::Classic);
        for (input, expected) in [(0, 50), (400, 200)] {
            let json = serde_json::json!({"scrolling": {"speed": input}});
            std::fs::write(&path, json.to_string()).unwrap();
            assert_eq!(open().scrolling.speed, expected);
        }
    }

    #[test]
    fn typing_feel_defaults_to_smooth_and_round_trips_independently() {
        use crate::caret_motion::Feel;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        std::fs::write(&path, br#"{"typing_effects":true}"#).unwrap();
        let open = || {
            let mut app = LiteTextApp::default();
            app.preferences.path_override = Some(path.clone());
            app.load_preferences().unwrap();
            app
        };
        let mut current = open();
        assert_eq!(current.typing_feel, Feel::Smooth);
        assert!(current.typing_effects);
        let mut other = open();
        current.typing_feel = Feel::Classic;
        current.save_preferences(true).unwrap();
        other.typing_effects = false;
        other.save_preferences(true).unwrap();
        let mut next = open();
        assert_eq!(next.typing_feel, Feel::Classic);
        assert!(!next.typing_effects);
        next.typing_feel = Feel::Smooth;
        next.save_preferences(true).unwrap();
        assert_eq!(open().typing_feel, Feel::Smooth);
    }

    #[test]
    fn typing_feel_preserves_explicit_choices_in_older_preferences_and_windows() {
        use crate::caret_motion::Feel;
        for (json, expected) in [
            ("{}", Feel::Smooth),
            (r#"{"typing_feel":"Default"}"#, Feel::Classic),
            (r#"{"typing_feel":"Smooth"}"#, Feel::Smooth),
        ] {
            let window: LiteTextApp = serde_json::from_str(json).unwrap();
            assert_eq!(window.typing_feel, expected);
            assert_eq!(
                Preferences::decode(json.as_bytes()).unwrap().typing_feel,
                expected
            );
        }
        assert_eq!(
            serde_json::to_string(&Feel::Classic).unwrap(),
            r#""Default""#
        );
    }

    #[test]
    fn typing_effects_defaults_off_for_legacy_configs_and_round_trips() {
        assert!(!LiteTextApp::default().typing_effects);
        let legacy_app: LiteTextApp = serde_json::from_str("{}").unwrap();
        assert!(!legacy_app.typing_effects);
        let mut app = LiteTextApp {
            typing_effects: true,
            ..Default::default()
        };
        serde_json::from_str::<Preferences>(r#"{"lang":"en"}"#)
            .unwrap()
            .apply(&mut app);
        assert!(!app.typing_effects, "old preferences must turn effects off");

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        app.preferences.path_override = Some(path.clone());
        for enabled in [true, false] {
            app.typing_effects = enabled;
            app.save_preferences(true).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(saved["typing_effects"], enabled);

            let mut restored = LiteTextApp {
                typing_effects: !enabled,
                ..Default::default()
            };
            restored.preferences.path_override = Some(path.clone());
            restored.load_preferences().unwrap();
            assert_eq!(restored.typing_effects, enabled);

            let saved_app = serde_json::to_vec(&app).unwrap();
            let restored_app: LiteTextApp = serde_json::from_slice(&saved_app).unwrap();
            assert_eq!(restored_app.typing_effects, enabled);
        }
    }

    #[test]
    fn auto_save_interval_defaults_off_and_round_trips() {
        let legacy: Preferences = serde_json::from_str("{}").unwrap();
        let mut app = LiteTextApp::default();
        legacy.apply(&mut app);
        assert_eq!(app.auto_save_seconds, 0);
        for seconds in [1, 3, 10, 0] {
            app.auto_save_seconds = seconds;
            let bytes = serde_json::to_vec(&Preferences::capture(&app)).unwrap();
            let prefs: Preferences = serde_json::from_slice(&bytes).unwrap();
            let mut restored = LiteTextApp::default();
            prefs.apply(&mut restored);
            assert_eq!(restored.auto_save_seconds, seconds);
            assert!(restored.auto_save_state.is_empty());
        }
    }

    #[test]
    fn startup_restore_defaults_on_for_legacy_settings_and_round_trips() {
        let legacy: Preferences = serde_json::from_str("{}").unwrap();
        let mut app = LiteTextApp::default();
        legacy.apply(&mut app);
        assert!(app.restore_session_on_startup);
        for enabled in [false, true] {
            app.restore_session_on_startup = enabled;
            let bytes = serde_json::to_vec(&Preferences::capture(&app)).unwrap();
            let prefs: Preferences = serde_json::from_slice(&bytes).unwrap();
            let mut restored = LiteTextApp::default();
            prefs.apply(&mut restored);
            assert_eq!(restored.restore_session_on_startup, enabled);
        }
    }

    #[test]
    fn fresh_install_defaults_vertical_but_saved_horizontal_is_retained() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.load_preferences().unwrap();
        assert!(app.vertical_tabs);
        app.vertical_tabs = false;
        app.save_preferences(true).unwrap();
        let mut restored = LiteTextApp::default();
        restored.preferences.path_override = Some(path);
        restored.load_preferences().unwrap();
        assert!(!restored.vertical_tabs);
    }

    #[test]
    fn legacy_preferences_default_vertical_tabs_to_off() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        std::fs::write(&path, br#"{"lang":"en"}"#).unwrap();
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path);
        app.vertical_tabs = true;
        app.load_preferences().unwrap();
        assert!(!app.vertical_tabs);

        let legacy_app: LiteTextApp = serde_json::from_str("{}").unwrap();
        assert!(!legacy_app.vertical_tabs);
    }

    #[test]
    fn undo_limit_defaults_round_trips_and_clamps_preferences() {
        let legacy_app: LiteTextApp = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy_app.undo_limit, 50);
        assert!(legacy_app.undo_limit_input.is_none());
        assert!(legacy_app.undo_limit_error.is_none());
        let legacy: Preferences = serde_json::from_str(r#"{"lang":"en"}"#).unwrap();
        let mut app = LiteTextApp {
            undo_limit: 123,
            ..Default::default()
        };
        legacy.apply(&mut app);
        assert_eq!(app.undo_limit, 50);

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        app.preferences.path_override = Some(path.clone());
        for (value, expected) in [
            (0, 20),
            (1, 20),
            (19, 20),
            (20, 20),
            (75, 75),
            (500, 500),
            (501, 500),
            (usize::MAX, 500),
        ] {
            app.undo_limit = value;
            app.save_preferences(true).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["undo_limit"], expected);
            assert!(saved.get("undo_limit_input").is_none());
            assert!(saved.get("undo_limit_error").is_none());
            let mut restored = LiteTextApp::default();
            restored.preferences.path_override = Some(path.clone());
            restored.load_preferences().unwrap();
            assert_eq!(restored.undo_limit, expected);

            let prefs: Preferences =
                serde_json::from_value(serde_json::json!({"undo_limit": value})).unwrap();
            restored.undo_limit_input = Some("unconfirmed".into());
            restored.undo_limit_error = Some("invalid".into());
            prefs.apply(&mut restored);
            assert_eq!(restored.undo_limit, expected);
            assert!(restored.undo_limit_input.is_none());
            assert!(restored.undo_limit_error.is_none());
        }
        app.undo_limit_input = Some("draft".into());
        app.undo_limit_error = Some("error".into());
        let saved_app = serde_json::to_value(&app).unwrap();
        assert!(saved_app.get("undo_limit_input").is_none());
        assert!(saved_app.get("undo_limit_error").is_none());
    }

    #[test]
    fn undo_limit_settings_require_confirmation_and_reject_invalid_input() {
        use eframe::egui;
        for lang in [crate::Lang::ZhCn, crate::Lang::En] {
            let ctx = egui::Context::default();
            let mut app = LiteTextApp {
                lang,
                show_settings: true,
                ..Default::default()
            };
            let mut frame = 0;
            let mut draw = |app: &mut LiteTextApp, events| {
                frame += 1;
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(900.0, 800.0),
                        )),
                        time: Some(frame as f64 * 0.05),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.settings_window(ctx, &crate::DARK),
                );
            };
            for _ in 0..3 {
                draw(&mut app, vec![]);
            }
            assert!(
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("undo_limit_input_rect")))
                    .is_some()
            );
            assert!(
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("undo_limit_confirm_rect")))
                    .is_none()
            );
            app.undo_limit_input = Some("123".into());
            draw(&mut app, vec![]);
            let cancel = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("undo_limit_cancel_rect")))
                .unwrap()
                .center();
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(cancel),
                        egui::Event::PointerButton {
                            pos: cancel,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            draw(&mut app, vec![]);
            assert_eq!(app.undo_limit_input.as_deref(), Some("50"));
            assert_eq!(app.undo_limit, 50);
            assert!(
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("undo_limit_cancel_rect")))
                    .is_none()
            );
            for (input, expected, error) in [
                ("0", 50, true),
                ("501", 50, true),
                ("-1", 50, true),
                ("1.5", 50, true),
                ("", 50, true),
                ("abc", 50, true),
                ("999999999999999999999999999999999999", 50, true),
                ("1", 50, true),
                ("19", 50, true),
                ("20", 20, false),
                ("500", 500, false),
                (" 75 ", 75, false),
            ] {
                let previous = app.undo_limit;
                app.undo_limit_input = Some(input.into());
                draw(&mut app, vec![]);
                assert_eq!(app.undo_limit, previous, "typing must not apply the limit");
                let pos = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("undo_limit_confirm_rect")))
                    .unwrap()
                    .center();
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
                assert_eq!(app.undo_limit, expected, "input: {input}");
                assert_eq!(app.undo_limit_error.is_some(), error, "input: {input}");
                if error {
                    assert_eq!(app.undo_limit_input.as_deref(), Some(input));
                    assert_eq!(
                        app.undo_limit_error.as_deref(),
                        Some(if lang == crate::Lang::ZhCn {
                            "请输入 20 到 500 之间的整数"
                        } else {
                            "Enter an integer from 20 to 500"
                        })
                    );
                }
            }
        }
    }

    #[test]
    fn scratch_directory_round_trips_through_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.scratch_dir = Some(temp.path().join("my drafts"));
        app.save_preferences(true).unwrap();

        let mut restored = LiteTextApp::default();
        restored.preferences.path_override = Some(path);
        restored.load_preferences().unwrap();
        assert_eq!(restored.scratch_dir, app.scratch_dir);
    }

    #[test]
    fn diagnostics_are_session_only_even_with_legacy_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let legacy = br#"{"lang":"en","diagnostics":{"unlocked":true,"enabled":true}}"#;
        std::fs::write(&path, legacy).unwrap();
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.load_preferences().unwrap();
        assert_eq!(app.lang, crate::Lang::En);
        assert!(!app.diagnostics_settings.unlocked && !app.diagnostics_settings.enabled);
        app.diagnostics_settings = crate::diagnostics::Settings {
            unlocked: true,
            enabled: true,
        };
        app.save_preferences(true).unwrap();
        // Unlocking/recording must not count as a preference edit.
        assert_eq!(std::fs::read(&path).unwrap(), legacy);
        app.workspace_font_size = 18.0;
        app.save_preferences(true).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(saved.get("diagnostics").is_none());
        // Reloading ordinary preferences during the run doesn't hide the entry.
        app.load_preferences().unwrap();
        assert!(app.diagnostics_settings.unlocked && app.diagnostics_settings.enabled);
    }

    #[test]
    fn legacy_preferences_and_write_failures_keep_current_choices() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        std::fs::write(&path, br#"{"lang":"en","terminal":{"show_toolbar_button":true},"updates":{"proxy_enabled":true,"proxy_url":"http://127.0.0.1:7890"}}"#).unwrap();
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.markdown_mode = crate::markdown::Mode::Split;
        app.load_preferences().unwrap();
        assert_eq!(app.lang, crate::Lang::En);
        assert!(!app.diagnostics_settings.unlocked && !app.diagnostics_settings.enabled);
        assert!(app.terminal.show_toolbar_button);
        // Legacy files have no Markdown mode; the per-window state wins.
        assert_eq!(app.markdown_mode, crate::markdown::Mode::Split);
        app.save_preferences(true).unwrap();
        let restored: Preferences = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(restored.updates).unwrap()["proxy_url"],
            "http://127.0.0.1:7890"
        );
        let blocker = temp.path().join("blocked");
        std::fs::write(&blocker, "not a directory").unwrap();
        app.preferences.path_override = Some(blocker.join("preferences.json"));
        app.terminal.show_toolbar_button = false;
        assert!(app.save_preferences(true).is_err());
        assert!(!app.terminal.show_toolbar_button);
        assert!(app.preferences.pending_since.is_some());
    }

    #[test]
    fn missing_preferences_use_defaults_and_debounce_edits() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.workspace_font_size = 24.0; // previously restored from a window snapshot
        app.load_preferences().unwrap();
        app.save_preferences(false).unwrap();
        assert!(!path.exists());
        app.save_preferences(true).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<Preferences>(&original)
                .unwrap()
                .workspace_font_size,
            LiteTextApp::default().workspace_font_size
        );
        app.workspace_font_size = 22.0; // status bar / shortcut, outside settings
        app.save_preferences(false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(app.preferences_repaint_after().is_some());
        app.preferences.pending_since = Some(Instant::now() - Duration::from_secs(1));
        app.save_preferences(false).unwrap();
        assert_eq!(
            serde_json::from_slice::<Preferences>(&std::fs::read(&path).unwrap())
                .unwrap()
                .workspace_font_size,
            22.0
        );
        assert!(app.preferences_repaint_after().is_none());
    }

    #[test]
    fn corrupt_or_unreadable_preferences_are_not_silently_replaced() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preferences.json");
        let invalid = b"{incomplete preferences";
        std::fs::write(&path, invalid).unwrap();
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        assert!(app.load_preferences().is_err());
        app.save_preferences(true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), invalid);
        app.lang = crate::Lang::En;
        app.save_preferences(true).unwrap();
        let backup = std::fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().contains("invalid-"))
            .unwrap();
        assert_eq!(std::fs::read(backup.path()).unwrap(), invalid);
        assert_eq!(
            serde_json::from_slice::<Preferences>(&std::fs::read(&path).unwrap())
                .unwrap()
                .lang,
            crate::Lang::En
        );

        let unreadable = temp.path().join("directory.json");
        std::fs::create_dir(&unreadable).unwrap();
        app.preferences.path_override = Some(unreadable.clone());
        assert!(app.load_preferences().is_err());
        app.save_preferences(true).unwrap(); // no edits, no replacement
        app.workspace_font_size = 20.0;
        assert!(app.save_preferences(true).is_err());
        assert!(unreadable.is_dir());
        assert!(app.preferences_repaint_after().unwrap() > Duration::from_millis(100));
    }
}
