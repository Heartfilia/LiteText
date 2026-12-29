use super::*;
use crate::{LiteTextApp, load_window_state};

fn files(home: &Path) -> Files {
    let data = home.join("old data");
    fs::create_dir_all(&data).unwrap();
    Files {
        root: home.join(".litetext"),
        data,
    }
}

#[test]
fn settings_and_locks_are_protected_from_document_saves_and_exports() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let mut app = LiteTextApp::default();
    let root = config.root.clone();
    app.preferences.config = Some(config);
    app.load_preferences().unwrap();
    app.save_preferences(true).unwrap();
    app.new_document();
    for name in [
        PREFERENCES,
        WINDOW,
        LAST_SETTINGS,
        "preferences.compat.json",
        "preferences.lock",
    ] {
        let path = root.join(name);
        let original = fs::read(&path).ok();
        assert!(crate::advanced_search::export(&app, &path, "output").is_err());
        assert!(!app.request_save_to(app.active_id.unwrap(), path.clone()));
        assert!(app.save_failure.is_some() && app.pending_save.is_none());
        app.resolve_save_failure(3);
        assert_eq!(fs::read(&path).ok(), original);
    }
}

#[test]
fn platform_profile_and_data_paths_are_independent() {
    // Only the test harness runs in the child. Never mutate process-wide
    // environment variables while other tests are running.
    const BASE: &str = "LITETEXT_TEST_PROFILE_BASE";
    if let Some(base) = std::env::var_os(BASE) {
        let base = PathBuf::from(base);
        let paths = Files::for_user().unwrap();
        let home = if cfg!(windows) { "profile" } else { "home" };
        assert_eq!(paths.root, base.join(home).join(".litetext"));
        #[cfg(target_os = "macos")]
        assert_eq!(
            paths.data,
            base.join("home/Library/Application Support/LiteText")
        );
        #[cfg(target_os = "linux")]
        assert_eq!(paths.data, base.join("xdg/litetext"));
        // Windows resolves roaming app data through a system API, not HOME.
        #[cfg(windows)]
        assert!(paths.data.ends_with("LiteText/data"));
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "config::tests::platform_profile_and_data_paths_are_independent",
        ])
        .env(BASE, base)
        .env("USERPROFILE", base.join("profile"))
        .env("HOME", base.join("home"))
        .env("XDG_DATA_HOME", base.join("xdg"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn idle_framework_save_leaves_newer_window_metadata_alone_and_retries_errors() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let root = config.root.clone();
    fs::write(&root, "blocked").unwrap();
    let mut app = LiteTextApp {
        window_pos: Some([10., 20.]),
        window_size: Some([800., 600.]),
        ..Default::default()
    };
    app.preferences.config = Some(config);
    app.save_window_metadata();
    fs::remove_file(&root).unwrap();
    app.save_window_metadata();
    for name in [LAST_SETTINGS, WINDOW] {
        assert!(root.join(name).is_file());
        fs::write(root.join(name), "changed by another window").unwrap();
    }
    app.save_window_metadata();
    for name in [LAST_SETTINGS, WINDOW] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"changed by another window");
    }
    app.window_size = Some([1000., 720.]);
    app.save_window_metadata();
    assert_eq!(load_window_state(app.preferences.config.as_ref().unwrap()).unwrap().size, [1000., 720.]);
    assert_eq!(fs::read(root.join(LAST_SETTINGS)).unwrap(), b"changed by another window");
    app.recent_files = vec![PathBuf::from("new.txt")];
    app.save_window_metadata();
    let restored: LiteTextApp = serde_json::from_slice(&fs::read(root.join(LAST_SETTINGS)).unwrap()).unwrap();
    assert_eq!(restored.recent_files, app.recent_files);
}

#[test]
fn profile_settings_survive_framework_save_without_touching_old_files_or_history() {
    struct Storage;
    impl eframe::Storage for Storage {
        fn get_string(&self, _: &str) -> Option<String> {
            None
        }
        fn set_string(&mut self, _: &str, _: String) {}
        fn flush(&mut self) {}
    }

    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    fs::create_dir(&config.root).unwrap();
    let settings = [
        (PREFERENCES, r#"{"workspace_font_size":19,"lang":"en"}"#),
        (WINDOW, r#"{"size":[901,702],"pos":[21,32]}"#),
        (LAST_SETTINGS, r#"{"recent_files":["before.txt"]}"#),
    ];
    for (name, value) in settings {
        fs::write(config.root.join(name), value).unwrap();
        fs::write(config.data.join(name), "old").unwrap();
    }
    let history = config.data.join("local-history");
    fs::create_dir(&history).unwrap();
    fs::write(history.join("snapshot"), "original").unwrap();
    assert_eq!(load_window_state(&config).unwrap().pos, [21.0, 32.0]);
    let mut app: LiteTextApp =
        serde_json::from_slice(&config.read(LAST_SETTINGS).unwrap()).unwrap();
    app.recovery_path_override = Some(config.data.join("windows/test/recovery/session.json"));
    app.preferences.config = Some(config);
    app.load_preferences().unwrap();
    assert_eq!(app.workspace_font_size, 19.0);
    assert_eq!(app.recent_files, [PathBuf::from("before.txt")]);
    assert_eq!(app.history_root().unwrap(), history);
    let paths = files(home.path());

    app.workspace_font_size = 22.0;
    app.window_size = Some([920.0, 730.0]);
    app.window_pos = Some([51.0, 62.0]);
    app.recent_files = vec![PathBuf::from("after.txt")];
    eframe::App::save(&mut app, &mut Storage);
    assert!(app.io_error.is_none(), "{:?}", app.io_error);
    for (name, _) in settings {
        assert_eq!(fs::read(paths.data.join(name)).unwrap(), b"old");
    }
    assert_eq!(fs::read(history.join("snapshot")).unwrap(), b"original");
    assert!(!paths.root.join("local-history").exists());
    assert!(!paths.root.join("windows").exists());
    assert_eq!(load_window_state(&paths).unwrap().size, [920.0, 730.0]);
    let mut next: LiteTextApp =
        serde_json::from_slice(&paths.read(LAST_SETTINGS).unwrap()).unwrap();
    assert_eq!(next.recent_files, [PathBuf::from("after.txt")]);
    next.preferences.config = Some(paths);
    next.workspace_font_size = 11.0;
    next.load_preferences().unwrap();
    assert_eq!(next.workspace_font_size, 22.0);
}

#[test]
fn old_settings_are_ignored_even_when_the_profile_is_missing() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let old = [
        (PREFERENCES, r#"{"workspace_font_size":23}"#),
        (WINDOW, r#"{"size":[901,702],"pos":[21,32]}"#),
        (LAST_SETTINGS, r#"{"recent_files":["old.txt"]}"#),
    ];
    for (name, value) in old {
        fs::write(config.data.join(name), value).unwrap();
    }
    let startup = crate::new_window::Startup {
        directory: config.data.join("windows/fresh"),
        config,
    };
    assert!(load_window_state(&startup.config).is_none());
    assert!(startup.seed().is_none());
    let root = startup.config.root.clone();
    let mut app = LiteTextApp::default();
    app.preferences.config = Some(startup.config);
    app.load_preferences().unwrap();
    assert_eq!(
        app.workspace_font_size,
        LiteTextApp::default().workspace_font_size
    );
    assert!(!root.exists());
    app.save_preferences(true).unwrap();
    assert!(root.join(PREFERENCES).is_file());
    assert!(!root.join(WINDOW).exists());
    assert!(!root.join(LAST_SETTINGS).exists());
    for (name, value) in old {
        assert_eq!(
            fs::read_to_string(home.path().join("old data").join(name)).unwrap(),
            value
        );
    }
}

#[test]
fn invalid_or_unreadable_profile_is_not_reset_or_reimported() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let path = config.root.join(PREFERENCES);
    fs::create_dir(&config.root).unwrap();
    fs::write(
        config.data.join(PREFERENCES),
        r#"{"workspace_font_size":23}"#,
    )
    .unwrap();
    fs::write(&path, b"{unfinished").unwrap();
    let mut app = LiteTextApp::default();
    app.preferences.config = Some(config);
    assert!(app.load_preferences().is_err());
    app.save_preferences(true).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"{unfinished");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(app.load_preferences().is_err());
    assert!(app.preferences_repaint_after().is_none());
    assert_ne!(app.workspace_font_size, 23.0);
}

#[test]
fn deleted_preferences_are_not_restored_from_either_settings_snapshot() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    fs::create_dir(&config.root).unwrap();
    let snapshot = br#"{"workspace_font_size":26,"recent_files":["current.txt"]}"#;
    fs::write(config.root.join(LAST_SETTINGS), snapshot).unwrap();
    fs::write(
        config.data.join(PREFERENCES),
        br#"{"workspace_font_size":23}"#,
    )
    .unwrap();
    let path = config.root.join(PREFERENCES);
    fs::write(&path, br#"{"workspace_font_size":20}"#).unwrap();
    fs::remove_file(&path).unwrap();
    let mut app: LiteTextApp =
        serde_json::from_slice(&config.read(LAST_SETTINGS).unwrap()).unwrap();
    app.preferences.config = Some(config);
    assert_eq!(app.workspace_font_size, 26.0);
    app.load_preferences().unwrap();
    assert_eq!(app.recent_files, [PathBuf::from("current.txt")]);
    app.save_preferences(true).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(
        saved["workspace_font_size"],
        LiteTextApp::default().workspace_font_size
    );
}

#[test]
fn unavailable_profile_never_writes_to_the_data_directory() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let source = config.data.join(PREFERENCES);
    let bytes = br#"{"workspace_font_size":19}"#;
    fs::write(&source, bytes).unwrap();
    fs::write(&config.root, "not a directory").unwrap();
    let mut app = LiteTextApp::default();
    app.preferences.config = Some(config);
    let _ = app.load_preferences();
    assert_eq!(
        app.workspace_font_size,
        LiteTextApp::default().workspace_font_size
    );
    app.workspace_font_size = 24.0;
    assert!(app.save_preferences(true).is_err());
    assert_eq!(fs::read(&source).unwrap(), bytes);
}

#[test]
fn late_initialization_never_replaces_another_windows_preferences() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let mut first = LiteTextApp::default();
    let path = config.root.join(PREFERENCES);
    first.preferences.config = Some(config);
    first.load_preferences().unwrap();
    let bytes = br#"{"workspace_font_size":21}"#;
    crate::recovery::atomic_write(&path, bytes).unwrap();
    first.save_preferences(true).unwrap();
    assert_eq!(fs::read(path).unwrap(), bytes);
}
