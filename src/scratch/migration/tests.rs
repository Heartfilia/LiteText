use super::*;
use serde_json::{Value, json};

const TITLE: &str = "草稿示例";
const BODY: &str = "one\r\n第二行 🙂\n";

fn workspace(root: &Path) -> LiteTextApp {
    LiteTextApp {
        scratch_dir: Some(root.join("drafts")),
        recovery_path_override: Some(root.join("recovery/session.json")),
        ..Default::default()
    }
}

fn store(path: &Path, value: &Value) {
    recovery::atomic_write(path, &serde_json::to_vec(value).unwrap()).unwrap();
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn backups(root: &Path) -> Vec<PathBuf> {
    walkdir::WalkDir::new(root.join("drafts").join(BACKUPS))
        .into_iter()
        .flatten()
        .filter(|entry| entry.file_type().is_file() && entry.file_name() != MANIFEST)
        .map(|entry| entry.into_path())
        .collect()
}

// Affected builds left four imported originals next to four new, fingerprinted
// mirrors. Generate separate, real files so identity checks exercise the FS.
fn multiplied(root: &Path) -> Vec<PathBuf> {
    let mut app = workspace(root);
    let drafts = app.scratch_root().unwrap();
    fs::create_dir_all(&drafts).unwrap();
    let mut meta = json!({});
    for i in 1..=4 {
        let key = if i == 1 {
            format!("{TITLE}.txt")
        } else {
            format!("{TITLE} ({i}).txt")
        };
        fs::write(drafts.join(&key), BODY).unwrap();
        meta[key] = json!({"name":TITLE, "pinned":true, "markdown_mode":"Source", "imported":true});
        app.new_document();
        let f = app.active_mut().unwrap();
        f.name = TITLE.into();
        f.pinned = true;
        f.draft_text = Some(BODY.into());
        f.sync_draft();
    }
    store(&drafts.join(DRAFT_META_FILE), &meta);
    app.active_id = Some(app.files[2].id);
    app.write_recovery().unwrap();
    assert!(app.io_error.is_none());
    app.files
        .iter()
        .map(|f| f.scratch_path.clone().unwrap())
        .collect()
}

// Mirror what the v0.5.2 writer does on a clean exit: replace the content
// inode, serialize only the fields it knows, and drop both sorts of proof.
fn old_writer(root: &Path) {
    let app = workspace(root);
    let path = app.recovery_path().unwrap();
    let index = app.scratch_root().unwrap().join(DRAFT_META_FILE);
    let mut session = read(&path);
    let mut entries = read(&index);
    for record in session["files"].as_array_mut().unwrap() {
        record.as_object_mut().unwrap().remove("mirror_proof");
        if let Some(path) = record["mirror"].as_str().map(Path::new) {
            recovery::atomic_write(path, &fs::read(path).unwrap()).unwrap();
        }
    }
    for entry in entries.as_object_mut().unwrap().values_mut() {
        let entry = entry.as_object_mut().unwrap();
        entry.remove("proof");
        entry.remove("imported");
    }
    store(&index, &entries);
    store(&path, &session);
}

#[test]
fn restores_four_pinned_copies_once_and_reuses_the_verified_backup_across_versions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    for round in 0..4 {
        let mut app = workspace(root);
        let drafts = app.scratch_root().unwrap();
        let index = drafts.join(DRAFT_META_FILE);
        let active = read(&app.recovery_path().unwrap())["active_id"].as_u64();
        app.restore_session();
        assert_eq!(app.io_error, None);
        assert_eq!(app.files.len(), 1);
        let file = app.active().unwrap();
        assert_eq!(app.active_id, active);
        assert_eq!(file.scratch_path.as_ref(), Some(&mirrors[2]));
        assert!(file.pinned && file.is_untitled());
        assert_eq!(file.draft_text.as_deref(), Some(BODY));
        if round == 0 {
            assert!(mirrors.iter().all(|p| p.is_file()));
            assert_eq!(read(&index).as_object().unwrap().len(), 8);
            assert!(backups(root).is_empty());
        }
        app.write_recovery().unwrap();
        assert_eq!(app.io_error, None);
        assert_eq!(read(&index).as_object().unwrap().len(), 1);
        let preserved = backups(root);
        assert_eq!(preserved.len(), 7);
        for path in preserved {
            assert_eq!(fs::read(&path).unwrap(), BODY.as_bytes());
            assert!(app.output_in_use(&path, None));
        }
        drop(app);
        old_writer(root);
    }
}

#[test]
fn imported_numbered_sources_can_keep_their_old_filename_after_a_title_collision() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = workspace(root);
    let drafts = app.scratch_root().unwrap();
    let index = drafts.join(DRAFT_META_FILE);
    // v0.5.2 assigned fresh tab numbers but kept the original filenames. An
    // affected development build then copied each draft under its new title.
    let sources = [
        ("Untitled 5 (2).txt", "未命名 3"),
        ("未命名 4.txt", "Untitled 8"),
    ];
    for (_, title) in sources {
        app.new_document();
        let file = app.active_mut().unwrap();
        file.name = title.into();
        file.draft_text = Some(BODY.into());
        file.sync_draft();
    }
    app.write_recovery().unwrap();
    drop(app);
    let mut entries = read(&index);
    for (name, title) in sources {
        fs::write(drafts.join(name), BODY).unwrap();
        entries[name] = json!({"imported":true,"name":title,"markdown_mode":"Source"});
    }
    store(&index, &entries);
    for round in 0..3 {
        let mut next = workspace(root);
        next.restore_session();
        assert_eq!(next.files.len(), 2);
        for (name, title) in sources {
            assert!(
                next.files
                    .iter()
                    .any(|f| f.name == title && f.draft_text.as_deref() == Some(BODY))
            );
            assert_eq!(drafts.join(name).exists(), round == 0);
        }
        next.write_recovery().unwrap();
        assert_eq!(next.io_error, None);
        assert_eq!(read(&index).as_object().unwrap().len(), 2);
        assert_eq!(backups(root).len(), 2);
        for (name, _) in sources {
            assert!(
                !drafts.join(name).exists(),
                "v0.5.2 scans even unindexed numbered files"
            );
        }
        drop(next);
        old_writer(root);
    }
}

#[test]
fn a_numbered_filename_alone_does_not_establish_migration_lineage() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = workspace(root);
    let drafts = app.scratch_root().unwrap();
    let index = drafts.join(DRAFT_META_FILE);
    app.new_document();
    let file = app.active_mut().unwrap();
    file.name = "未命名 3".into();
    file.draft_text = Some(BODY.into());
    file.sync_draft();
    app.write_recovery().unwrap();
    drop(app);
    let mut entries = read(&index);
    for (name, title, body, pinned) in [
        ("未命名 1.txt", "未命名 2", BODY, false),
        ("未命名 4.txt", "未命名 3", "changed", false),
        ("未命名 5.txt", "未命名 3", BODY, true),
        ("未命名 6 (0).txt", "未命名 3", BODY, false),
        ("未命名 7.md", "未命名 3", BODY, false),
        ("other.txt", "未命名 3", BODY, false),
    ] {
        fs::write(drafts.join(name), body).unwrap();
        entries[name] =
            json!({"imported":true,"name":title,"pinned":pinned,"markdown_mode":"Source"});
    }
    store(&index, &entries);
    let mut next = workspace(root);
    next.restore_session();
    next.write_recovery().unwrap();
    assert_eq!(next.files.len(), 1);
    assert!(backups(root).is_empty());
    assert!(
        entries
            .as_object()
            .unwrap()
            .keys()
            .all(|name| drafts.join(name).is_file())
    );
}

#[test]
fn same_title_and_bytes_in_separate_legacy_windows_keep_both_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = workspace(root);
    let drafts = app.scratch_root().unwrap();
    fs::create_dir_all(&drafts).unwrap();
    let mut entries = json!({});
    let mut sessions = Vec::new();
    for name in [format!("{TITLE}.txt"), format!("{TITLE} (2).txt")] {
        let path = drafts.join(&name);
        fs::write(&path, BODY).unwrap();
        entries[name] = json!({"name":TITLE, "markdown_mode":"Source"});
        sessions.push(
            serde_json::from_value(json!({
                "version":2,"active_id":1,"files":[{"id":1,"name":TITLE,"path":"",
                "mirror":path,"view":"Text","encoding":"Utf8"}]
            }))
            .unwrap(),
        );
    }
    store(&drafts.join(DRAFT_META_FILE), &entries);
    let path = app.recovery_path().unwrap();
    recovery::write_session(&path, &recovery::merge(sessions).unwrap()).unwrap();
    // A crash after the private claim must not erase the window boundary.
    let claimed = recovery::load(&path).unwrap().unwrap();
    recovery::write_session(&path, &recovery::merge([claimed]).unwrap()).unwrap();
    for _ in 0..3 {
        app.restore_session();
        assert_eq!(app.files.len(), 2);
        assert!(
            app.files
                .iter()
                .all(|f| f.name == TITLE && f.draft_text.as_deref() == Some(BODY))
        );
        app.write_recovery().unwrap();
        assert_ne!(app.files[0].scratch_path, app.files[1].scratch_path);
        drop(app);
        old_writer(root);
        app = workspace(root);
    }
    assert_eq!(backups(root).len(), 2);
}

#[test]
fn no_migration_evidence_keeps_independent_verified_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let mut app = workspace(root);
    let index = app.scratch_root().unwrap().join(DRAFT_META_FILE);
    let mut entries = read(&index);
    entries
        .as_object_mut()
        .unwrap()
        .retain(|_, entry| entry["imported"] != true);
    store(&index, &entries);
    app.restore_session();
    assert_eq!(app.files.len(), 4);
    app.write_recovery().unwrap();
    assert!(backups(root).is_empty());
    assert!(mirrors.iter().all(|p| p.is_file()));
}

#[test]
fn different_contents_properties_and_linked_files_survive_migration() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    old_writer(root);
    fs::write(&mirrors[0], "a different version").unwrap();
    let mut app = workspace(root);
    let path = app.recovery_path().unwrap();
    let mut session = read(&path);
    session["files"][1]["view"] = json!("Hex");
    let disk = root.join(format!("{TITLE}.txt"));
    fs::write(&disk, BODY).unwrap();
    session["files"].as_array_mut().unwrap().push(json!({
        "id": 100, "path":disk, "name":TITLE, "pinned":true, "view":"Text", "encoding":"Utf8"
    }));
    store(&path, &session);
    app.restore_session();
    assert_eq!(app.io_error, None);
    assert_eq!(app.files.len(), 4);
    assert_eq!(app.files.iter().filter(|f| f.is_untitled()).count(), 3);
    assert!(app.files.iter().any(|f| f.view == ViewMode::Hex));
    assert!(
        app.files
            .iter()
            .any(|f| f.draft_text.as_deref() == Some("a different version"))
    );
    app.write_recovery().unwrap();
    assert_eq!(fs::read_to_string(&disk).unwrap(), BODY);
    drop(app);
    let mut next = workspace(root);
    next.restore_session();
    assert_eq!(next.files.len(), 4);
    assert_eq!(next.active().unwrap().draft_text.as_deref(), Some(BODY));
}

#[test]
fn failed_snapshot_or_archive_never_loses_the_sources_and_retry_is_safe() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let mut app = workspace(root);
    app.restore_session();
    let session = app.recovery_path_override.clone();
    let blocker = root.join("blocker");
    fs::write(&blocker, "busy").unwrap();
    app.recovery_path_override = Some(blocker.join("session.json"));
    assert!(app.write_recovery().is_err());
    assert!(mirrors.iter().all(|p| p.exists()));
    assert!(backups(root).is_empty());
    app.recovery_path_override = session;
    let target = app.scratch_root().unwrap().join(BACKUPS);
    fs::write(&target, "reserved by another file").unwrap();
    app.write_recovery().unwrap();
    assert!(app.io_error.is_some());
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "reserved by another file"
    );
    assert!(mirrors.iter().all(|p| p.exists()));
    drop(app);
    fs::remove_file(target).unwrap();
    let mut retry = workspace(root);
    retry.restore_session();
    assert_eq!(retry.files.len(), 1);
    retry.write_recovery().unwrap();
    assert_eq!(backups(root).len(), 7);
}

#[test]
fn changed_or_claimed_sources_are_never_archived() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let mut app = workspace(root);
    let claimed = app.scratch_root().unwrap().join(format!("{TITLE}.txt"));
    let _lease = claim(&claimed).unwrap();
    app.restore_session();
    assert_eq!(app.files.len(), 1);
    recovery::atomic_write(&mirrors[0], b"independent edit").unwrap();
    app.write_recovery().unwrap();
    assert_eq!(fs::read_to_string(&claimed).unwrap(), BODY);
    assert_eq!(fs::read_to_string(&mirrors[0]).unwrap(), "independent edit");
    assert_eq!(backups(root).len(), 5);
}

#[test]
fn another_window_defers_archiving_and_an_unchanged_snapshot_can_retry() {
    use fs2::FileExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let window = root.join("windows/window-other");
    fs::create_dir_all(&window).unwrap();
    let lock = fs::File::create_new(window.join("window.lock")).unwrap();
    lock.try_lock_exclusive().unwrap();
    let mut app = workspace(root);
    app.restore_session();
    app.write_recovery().unwrap();
    assert_eq!(app.files.len(), 1);
    assert!(mirrors.iter().all(|p| p.exists()));
    assert!(backups(root).is_empty());
    assert!(claim(&mirrors[0]).is_err());
    drop(lock);
    app.write_recovery().unwrap();
    assert_eq!(backups(root).len(), 7);
    assert!(app.scratch.imports.is_empty());
}

#[test]
fn old_snapshots_and_handoffs_keep_their_original_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let mut app = workspace(root);
    let session = read(&app.recovery_path().unwrap());
    let other = root.join("windows/window-closed/recovery");
    fs::create_dir_all(&other).unwrap();
    for (name, i) in [
        ("unresolved-1.json", 0),
        ("update-session.json", 1),
        ("session.json", 3),
    ] {
        store(
            &other.join(name),
            &json!({"version":2, "files":[session["files"][i]]}),
        );
    }
    app.restore_session();
    app.write_recovery().unwrap();
    assert!(
        mirrors
            .iter()
            .all(|p| fs::read(p).unwrap() == BODY.as_bytes())
    );
    assert_eq!(backups(root).len(), 4);
}

#[test]
fn an_unrelated_indexed_file_and_changed_metadata_stay_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let mut app = workspace(root);
    let drafts = app.scratch_root().unwrap();
    let index = drafts.join(DRAFT_META_FILE);
    let mut meta = read(&index);
    let ordinary = drafts.join("other.txt");
    fs::write(&ordinary, BODY).unwrap();
    meta["other.txt"] = meta[format!("{TITLE}.txt")].clone();
    store(&index, &meta);
    app.restore_session();
    meta[mirrors[0].file_name().unwrap().to_str().unwrap()]["pinned"] = json!(false);
    store(&index, &meta);
    app.write_recovery().unwrap();
    assert_eq!(fs::read(&ordinary).unwrap(), BODY.as_bytes());
    assert_eq!(fs::read(&mirrors[0]).unwrap(), BODY.as_bytes());
    assert_eq!(backups(root).len(), 6);
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_redirect_migration_or_substitute_for_a_source() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mirrors = multiplied(root);
    let mut app = workspace(root);
    app.restore_session();
    let outside = root.join("outside");
    fs::create_dir(&outside).unwrap();
    let link = root.join("drafts").join(BACKUPS);
    symlink(&outside, &link).unwrap();
    app.write_recovery().unwrap();
    assert!(app.io_error.is_some());
    assert!(mirrors.iter().all(|p| p.exists()));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    fs::remove_file(&link).unwrap();
    let target = outside.join("saved.txt");
    fs::rename(&mirrors[0], &target).unwrap();
    symlink(&target, &mirrors[0]).unwrap();
    app.write_recovery().unwrap();
    assert!(mirrors[0].is_symlink());
    assert_eq!(fs::read(target).unwrap(), BODY.as_bytes());
    assert_eq!(backups(root).len(), 6);
}
