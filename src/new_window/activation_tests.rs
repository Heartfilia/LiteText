//! Run the Windows startup branch against isolated window registries, even
//! on non-Windows test hosts. The child is the test harness, never the GUI.
use super::*;
use crate::{
    LiteTextApp,
    egui::{Context, ViewportCommand, ViewportId},
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

fn document(root: &Path, folder: &str) -> PathBuf {
    let folder = root.join(folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("订单 2026.txt");
    fs::write(&path, "original").unwrap();
    path
}

fn directory(runtime: &Runtime) -> PathBuf {
    runtime.root.join("windows").join(&runtime.id)
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "file activation timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn explorer_repeats_reveal_the_dirty_tab_across_processes_without_a_new_window() {
    const CHILD: &str = "LITETEXT_TEST_FILE_OPEN_ROOT";
    if let Some(root) = std::env::var_os(CHILD) {
        let root = PathBuf::from(root);
        for _ in 0..3 {
            let mut paths = vec![root.join("A/./订单 2026.txt")];
            assert!(
                start_for_paths(root.clone(), None, &mut paths)
                    .unwrap()
                    .is_none()
            );
            assert!(paths.is_empty());
        }
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = document(root, "A");
    let other = document(root, "B");
    let mut paths = vec![path.clone()];
    let owner = start_for_paths(root.to_owned(), None, &mut paths)
        .unwrap()
        .unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(paths);
    let id = app.active_id.unwrap();
    let file = app.active_mut().unwrap();
    file.pinned = true;
    file.draft_text = Some("未保存的修改".into());
    file.sync_draft();
    let revision = file.content_revision;
    app.open_paths(vec![other]);
    let ctx = Context::default();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "new_window::activation_tests::explorer_repeats_reveal_the_dirty_tab_across_processes_without_a_new_window"])
        .env(CHILD, root).spawn().unwrap();
    let mut activations = 0;
    wait_for(|| {
        let output = app.activation_frame(&directory(&owner), &ctx);
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        if commands.contains(&ViewportCommand::Focus) {
            assert!(commands.contains(&ViewportCommand::Minimized(false)));
            activations += 1;
        }
        child.try_wait().unwrap().is_some()
    });
    assert!(child.wait().unwrap().success());
    assert_eq!(activations, 3);
    assert_eq!(app.active_id, Some(id));
    assert_eq!(app.reveal_tab, Some(id));
    assert_eq!(app.files.len(), 2);
    let file = app.active().unwrap();
    assert!(file.pinned && file.is_modified());
    assert_eq!(file.content_revision, revision);
    assert_eq!(file.draft_text.as_deref(), Some("未保存的修改"));
    assert_eq!(fs::read_to_string(path).unwrap(), "original");
    assert_eq!(fs::read_dir(root.join("windows")).unwrap().count(), 1);
    assert!(
        !fs::read_dir(directory(&owner)).unwrap().flatten().any(|e| e
            .file_name()
            .to_string_lossy()
            .starts_with(crate::file_open::activation::PREFIX))
    );
}

#[test]
fn explorer_multi_select_routes_only_matches_and_respects_explicit_windows() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let a = document(&root, "A");
    let b = document(&root, "B");
    let fresh = document(&root, "C");
    let mut left = LiteTextApp::default();
    left.open_paths(vec![a.clone()]);
    let original = left.active_id;
    left.new_document();
    let mut right = LiteTextApp::default();
    right.open_paths(vec![b.clone()]);
    let left_window = Runtime::start(root.clone(), None).unwrap();
    let mut explicit = vec![a.clone()];
    let right_window = start_for_paths(root.clone(), Some("window-right"), &mut explicit)
        .unwrap()
        .unwrap();
    assert_eq!(explicit, std::slice::from_ref(&a));
    let ctx = Context::default();
    let expected = fresh.clone();
    let launch = std::thread::spawn(move || {
        let mut paths = vec![a.clone(), fresh, b, a];
        let window = start_for_paths(root, None, &mut paths).unwrap();
        (window, paths)
    });
    wait_for(|| {
        left.activation_frame(&directory(&left_window), &ctx);
        right.activation_frame(&directory(&right_window), &ctx);
        launch.is_finished()
    });
    let (window, paths) = launch.join().unwrap();
    assert!(window.is_some(), "paths left for new window: {paths:?}");
    assert_eq!(paths, [expected]);
    assert_eq!(left.active_id, original);
    assert_eq!(right.reveal_tab, right.active_id);
    assert_eq!((left.files.len(), right.files.len()), (2, 1));
}

#[test]
fn active_window_accepts_new_file_associations_before_a_second_window_is_created() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let existing = document(&root, "existing");
    let incoming = document(&root, "incoming");
    let runtime = Runtime::start(root.clone(), None).unwrap();
    fs::write(directory(&runtime).join(ACTIVE), []).unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![existing]);
    let ctx = Context::default();
    app.activation_frame_focused(&directory(&runtime), &ctx);
    let launch_root = root.clone();
    let launch_path = incoming.clone();
    let launch = std::thread::spawn(move || {
        let mut paths = vec![launch_path];
        let runtime = start_for_paths(launch_root, None, &mut paths).unwrap();
        (runtime, paths)
    });
    let dir = directory(&runtime);
    wait_for(|| {
        app.activation_frame_focused(&dir, &ctx);
        app.poll_background_io(&ctx);
        fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .all(|entry| !entry.file_name().to_string_lossy().starts_with(crate::file_open::activation::PREFIX))
            && launch.is_finished()
    });
    let (new_runtime, paths) = launch.join().unwrap();
    assert!(new_runtime.is_none());
    assert!(paths.is_empty());
    wait_for(|| {
        app.poll_background_io(&ctx);
        app.activation_frame_focused(&dir, &ctx);
        !app.opening_files()
    });
    assert_eq!(app.files.len(), 2);
    assert_eq!(crate::linkage::resolved(&app.active().unwrap().path), crate::linkage::resolved(&incoming));
    assert_eq!(app.active_id, Some(app.files.last().unwrap().id));
}

#[test]
fn explorer_concurrent_cold_launch_and_pending_read_have_one_owner() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = document(root, "A");
    let launch = || {
        let root = root.to_owned();
        let mut paths = vec![path.clone()];
        std::thread::spawn(move || start_for_paths(root, None, &mut paths).unwrap())
    };
    let (one, two) = (launch(), launch());
    wait_for(|| one.is_finished() || two.is_finished());
    let (first, second) = if one.is_finished() {
        (one, two)
    } else {
        (two, one)
    };
    let owner = first.join().unwrap().unwrap();
    let ctx = Context::default();
    let mut app = LiteTextApp::default();
    app.queue_open(vec![path]);
    app.poll_background_io(&ctx);
    assert!(app.opening_files());
    wait_for(|| {
        app.activation_frame(&directory(&owner), &ctx);
        second.is_finished()
    });
    assert!(second.join().unwrap().is_none());
    wait_for(|| {
        app.poll_background_io(&ctx);
        app.activation_frame(&directory(&owner), &ctx);
        !app.opening_files()
    });
    assert_eq!(app.files.len(), 1);
    assert_eq!(app.reveal_tab, app.active_id);
    assert!(app.active_id.is_some());
}

#[test]
fn explorer_reuses_restored_copy_without_a_second_read() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let file = document(&root, "A");
    let other = document(&root, "B");
    let session = root.join("session.json");
    let mut original = LiteTextApp::default();
    original.open_paths(vec![file.clone(), other]);
    let requested = original.files[0].id;
    original.files[0].draft_text = Some("unsaved".into());
    original.files[0].sync_draft();
    crate::recovery::store_buffers(&session, &original.files, original.active_id, true).unwrap();
    let owner = Runtime::start(root.clone(), None).unwrap();
    let mut app = LiteTextApp {
        recovery_path_override: Some(session.clone()),
        scratch_dir: Some(root.join("scratch")),
        ..Default::default()
    };
    app.start_restore(session, None);
    app.queue_open(vec![file.clone()]);
    let ctx = Context::default();
    let launch = std::thread::spawn(move || start_for_paths(root, None, &mut vec![file]).unwrap());
    wait_for(|| {
        app.activation_frame(&directory(&owner), &ctx);
        launch.is_finished()
    });
    assert!(launch.join().unwrap().is_none());
    assert!(app.restoring());
    app.finish_restore();
    app.activation_frame(&directory(&owner), &ctx);
    assert!(!app.opening_files());
    assert_eq!(app.files.len(), 2);
    assert_eq!(app.active_id, Some(requested));
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("unsaved"));
}

#[test]
fn explorer_waits_for_save_decision_and_ignores_closed_windows() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let file = document(&root, "A");
    let owner = Runtime::start(root.clone(), None).unwrap();
    let mut app = LiteTextApp::default();
    app.open_paths(vec![file.clone()]);
    let requested = app.active_id;
    app.new_document();
    let original = app.active_id;
    app.pending_window_close = true;
    let ctx = Context::default();
    let another = root.clone();
    let mut paths = vec![file.clone()];
    let launch = std::thread::spawn(move || start_for_paths(another, None, &mut paths).unwrap());
    wait_for(|| {
        app.activation_frame(&directory(&owner), &ctx);
        launch.is_finished()
    });
    assert!(launch.join().unwrap().is_none());
    assert_eq!(app.active_id, original);
    assert!(app.pending_window_close);
    app.pending_window_close = false;
    app.activation_frame(&directory(&owner), &ctx);
    assert_eq!(app.active_id, requested);
    drop(app);
    drop(owner);
    let mut paths = vec![file];
    assert!(start_for_paths(root, None, &mut paths).unwrap().is_some());
    assert_eq!(paths.len(), 1);
}
