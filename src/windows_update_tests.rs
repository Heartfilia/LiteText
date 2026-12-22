use super::*;
use layout::{CURRENT, EXE, MARKER, selected};

fn put_version(root: &Path, name: &str) -> PathBuf {
    let dir = root.join("versions").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(MARKER), name).unwrap();
    fs::write(dir.join(EXE), "old").unwrap();
    dir.join(EXE)
}

fn managed(root: &Path) -> Plan {
    let mut plan = plan_for_test(root);
    plan.managed = true;
    plan.target = put_version(root, "v1.0.0");
    fs::write(root.join(EXE), "launcher").unwrap();
    fs::write(root.join(CURRENT), "v1.0.0\r\n").unwrap();
    plan
}

#[test]
fn managed_removes_only_older_owned_versions_after_ack_and_commit() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let plan = managed(root);
    let obsolete = put_version(root, "v0.9.1");
    let note = obsolete.with_file_name("notes.txt");
    fs::write(&note, "personal").unwrap();
    let unknown = put_version(root, "v0.9.2");
    fs::remove_file(unknown.with_file_name(MARKER)).unwrap();
    let newer = put_version(root, "v2.0.0");
    let candidate = root.join("versions").join(&plan.version).join(EXE);
    install_windows(
        &plan,
        None,
        |path, ack| {
            assert_eq!(selected(root)?, plan.target);
            assert_eq!(fs::read(&plan.target)?, b"old");
            assert!(obsolete.is_file());
            assert_eq!(path, candidate);
            assert_eq!(fs::read(path)?, b"new");
            fs::write(ack.unwrap(), &plan.version)?;
            Ok(None)
        },
        Duration::from_secs(1),
    )
    .unwrap();
    assert_eq!(selected(root).unwrap(), candidate);
    assert!(!plan.target.parent().unwrap().exists());
    assert!(newer.is_file());
    assert_eq!(fs::read(root.join(EXE)).unwrap(), b"launcher");
    assert!(unknown.is_file() && !obsolete.exists() && note.is_file());
    assert!(matches!(
        windows_update::Installation::detect(&candidate).unwrap(),
        windows_update::Installation::Managed { .. }
    ));
    assert!(
        fs::read_to_string(root.join("update-install.log"))
            .unwrap()
            .contains("commit version pointer")
    );
}

#[test]
fn both_windows_modes_reopen_original_after_failure() {
    for installed in [true, false] {
        for failure in ["missing", "launch", "timeout", "wrong-version"] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path();
            let plan = if installed {
                managed(root)
            } else {
                plan_for_test(root)
            };
            if failure == "missing" {
                fs::remove_file(&plan.staged).unwrap();
            }
            let reopened = std::cell::Cell::new(false);
            let result = install_windows(
                &plan,
                None,
                |path, ack| {
                    if let Some(ack) = ack {
                        if failure == "launch" {
                            return Err("launch failed".into());
                        }
                        if failure == "wrong-version" {
                            fs::write(ack, "v1.0.0")?;
                        }
                    } else {
                        assert_eq!(path, plan.target);
                        assert_eq!(fs::read(path)?, b"old");
                        reopened.set(true);
                    }
                    Ok(None)
                },
                Duration::from_millis(10),
            );
            assert!(result.is_err() && reopened.get());
            if installed {
                assert_eq!(selected(root).unwrap(), plan.target);
            }
            assert_eq!(fs::read(plan.target).unwrap(), b"old");
        }
    }
}

#[test]
fn portable_keeps_backup_through_startup_and_does_not_create_launcher() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let plan = plan_for_test(root);
    install_windows(
        &plan,
        None,
        |path, ack| {
            assert_eq!(path, plan.target);
            assert_eq!(fs::read(path)?, b"new");
            assert_eq!(fs::read(&plan.backup)?, b"old");
            fs::write(ack.unwrap(), &plan.version)?;
            Ok(None)
        },
        Duration::from_secs(1),
    )
    .unwrap();
    cleanup::committed(&plan);
    assert!(!plan.backup.parent().unwrap().exists());
    assert_eq!(fs::read(&plan.target).unwrap(), b"new");
    assert!(!root.join(CURRENT).exists());
}

#[test]
fn managed_rejects_corrupt_marker_stale_layout_and_unowned_destination() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut plan = managed(root);
    let install = windows_update::Installation::detect(&plan.target).unwrap();
    let other = put_version(root, &plan.version);
    fs::write(other.with_file_name(MARKER), "unrelated").unwrap();
    assert!(install.stage(&plan).is_err());
    assert_eq!(fs::read(other).unwrap(), b"old");
    for invalid in [
        "..",
        "../other",
        "v1.0.0\\other",
        "C:malformed",
        "v1.0.0\nmore",
        "v0.0.1",
    ] {
        plan.version = invalid.into();
        assert!(install.preflight(&plan).is_err());
        fs::write(root.join(CURRENT), invalid).unwrap();
        assert!(selected(root).is_err());
        assert!(windows_update::Installation::detect(&plan.target).is_err());
    }
    fs::remove_file(root.join(CURRENT)).unwrap();
    fs::remove_file(plan.target.with_file_name(MARKER)).unwrap();
    assert!(
        windows_update::Installation::detect(&plan.target)
            .unwrap()
            .preflight(&plan)
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn managed_rejects_linked_version_directories() {
    let root = tempfile::tempdir().unwrap();
    let plan = managed(root.path());
    let other = tempfile::tempdir().unwrap();
    let file = put_version(other.path(), &plan.version);
    std::os::unix::fs::symlink(
        file.parent().unwrap(),
        root.path().join("versions").join(&plan.version),
    )
    .unwrap();
    let install = windows_update::Installation::detect(&plan.target).unwrap();
    assert!(install.stage(&plan).is_err());
    assert_eq!(fs::read(file).unwrap(), b"old");
}
