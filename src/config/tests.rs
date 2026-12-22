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
fn migrated_settings_survive_framework_save_without_touching_old_files_or_history() {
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
    let old = [
        (PREFERENCES, r#"{"workspace_font_size":19,"lang":"en"}"#),
        (WINDOW, r#"{"size":[901,702],"pos":[21,32]}"#),
        (LAST_SETTINGS, r#"{"recent_files":["before.txt"]}"#),
    ];
    for (name, value) in old {
        fs::write(config.data.join(name), value).unwrap();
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
    for (name, value) in old {
        assert_eq!(fs::read_to_string(paths.root.join(name)).unwrap(), value);
    }

    app.workspace_font_size = 22.0;
    app.window_size = Some([920.0, 730.0]);
    app.window_pos = Some([51.0, 62.0]);
    app.recent_files = vec![PathBuf::from("after.txt")];
    eframe::App::save(&mut app, &mut Storage);
    assert!(app.io_error.is_none(), "{:?}", app.io_error);
    for (name, value) in old {
        assert_eq!(fs::read_to_string(paths.data.join(name)).unwrap(), value);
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
fn partially_populated_profile_only_imports_missing_files() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    fs::create_dir(&config.root).unwrap();
    fs::write(config.root.join("update-check.json"), "check").unwrap();
    fs::write(config.root.join(PREFERENCES), "new").unwrap();
    fs::write(config.data.join(PREFERENCES), "old").unwrap();
    fs::write(config.data.join(WINDOW), "geometry").unwrap();
    fs::write(config.data.join("session.json"), "private").unwrap();
    assert_eq!(config.read(PREFERENCES).unwrap(), b"new");
    assert_eq!(config.read(WINDOW).unwrap(), b"geometry");
    fs::write(config.data.join(WINDOW), "changed by old version").unwrap();
    assert_eq!(config.read(WINDOW).unwrap(), b"geometry");
    assert_eq!(
        config.read(LAST_SETTINGS).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(!config.root.join("session.json").exists());
    assert_eq!(
        fs::read(config.root.join("update-check.json")).unwrap(),
        b"check"
    );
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
fn failed_import_is_not_treated_as_a_fresh_install() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    fs::create_dir(config.data.join(PREFERENCES)).unwrap();
    let dest = config.root.join(PREFERENCES);
    let mut app = LiteTextApp::default();
    app.preferences.config = Some(config);
    assert!(app.load_preferences().is_err());
    app.save_preferences(true).unwrap();
    assert!(!dest.exists());
}

#[cfg(unix)]
#[test]
fn unavailable_profile_keeps_legacy_settings_readable_and_retries_copy() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let source = config.data.join(PREFERENCES);
    let dest = config.root.join(PREFERENCES);
    let bytes = br#"{"workspace_font_size":19}"#;
    fs::write(&source, bytes).unwrap();
    // A dangling parent link lets us simulate a failed publish even as root.
    std::os::unix::fs::symlink(home.path().join("unmounted"), &config.root).unwrap();
    let mut app = LiteTextApp::default();
    app.preferences.config = Some(config);
    app.load_preferences().unwrap();
    assert_eq!(app.workspace_font_size, 19.0);
    assert!(app.preferences_repaint_after().is_none());
    app.workspace_font_size = 24.0;
    assert!(app.save_preferences(true).is_err());
    assert_eq!(fs::read(&source).unwrap(), bytes);
    fs::remove_file(home.path().join(".litetext")).unwrap();
    assert_eq!(files(home.path()).read(PREFERENCES).unwrap(), bytes);
    assert_eq!(fs::read(dest).unwrap(), bytes);
}

#[test]
fn concurrent_migration_and_late_initialization_never_replace_another_window() {
    let home = tempfile::tempdir().unwrap();
    let config = files(home.path());
    let mut first = LiteTextApp::default();
    first.preferences.config = Some(files(home.path()));
    first.load_preferences().unwrap();
    let bytes = br#"{"workspace_font_size":21}"#;
    fs::write(config.data.join(PREFERENCES), bytes).unwrap();
    let barrier = std::sync::Barrier::new(6);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                barrier.wait();
                assert_eq!(config.read(PREFERENCES).unwrap(), bytes);
            });
        }
    });
    first.save_preferences(true).unwrap();
    assert_eq!(fs::read(config.root.join(PREFERENCES)).unwrap(), bytes);
    assert_eq!(fs::read(config.data.join(PREFERENCES)).unwrap(), bytes);
}
