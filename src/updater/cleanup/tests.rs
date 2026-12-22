use super::*;
use std::path::PathBuf;

fn bundle(stage: &Path, old: &str) {
    let contents = stage.join("previous/Contents");
    for file in [
        "MacOS/litetext",
        "Resources/app-icon.icns",
        "_CodeSignature/CodeResources",
    ] {
        let path = contents.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"\xcf\xfa\xed\xfefixture").unwrap();
    }
    fs::write(
        contents.join("Info.plist"),
        format!(
            r#"<plist version="1.0"><dict>
        <key>CFBundleIdentifier</key><string>com.heartfilia.litetext</string>
        <key>CFBundleExecutable</key><string>litetext</string>
        <key>CFBundlePackageType</key><string>APPL</string>
        <key>CFBundleShortVersionString</key><string>{old}</string>
        </dict></plist>"#
        ),
    )
    .unwrap();
}

fn fixture(root: &Path) -> (PathBuf, PathBuf, Plan) {
    let work = root.join(".litetext");
    let dir = root.join("litetext-update-Up1234");
    let stage = work.join(".litetext-stage-Ok1234");
    fs::create_dir_all(&dir).unwrap();
    bundle(&stage, "0.5.1");
    let plan = Plan {
        target: root.join("Applications/LiteText.app"),
        staged: stage.join("LiteText.app"),
        backup: stage.join("previous"),
        lock: work.join(LOCK),
        ack: dir.join("startup-ack"),
        version: "v0.5.2".into(),
        status: root.join("update-result.txt"),
        runtime_lock: None,
        managed: false,
    };
    fs::write(&plan.lock, []).unwrap();
    fs::write(&plan.ack, &plan.version).unwrap();
    fs::write(dir.join("package-version"), &plan.version).unwrap();
    fs::write(dir.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(
        dir.join(if cfg!(windows) {
            "updater.exe"
        } else {
            "updater"
        }),
        "helper",
    )
    .unwrap();
    fs::write(dir.join(&asset_names(&plan.version).unwrap()[0]), "package").unwrap();
    (work, dir, plan)
}

#[test]
fn confirmed_legacy_handoff_clears_known_mac_backups_only() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (work, helper, plan) = fixture(root);
    let old = work.join(".litetext-stage-aBC456");
    bundle(&old, "0.2.0");
    fs::write(old.join(".DS_Store"), []).unwrap();
    fs::write(old.join("previous/Contents/.DS_Store"), []).unwrap();
    let protected = ["bad123", "new123", "err123", "usr123", "other", "run123"]
        .map(|suffix| work.join(format!("{STAGE}{suffix}")));
    for dir in &protected {
        bundle(dir, "0.4.0");
    }
    fs::write(protected[0].join("previous/Contents/Info.plist"), "foreign").unwrap();
    bundle(&protected[1], "2.0.0");
    fs::write(protected[2].join("failed-update"), "failed").unwrap();
    fs::write(protected[3].join("previous/Contents/notes.txt"), "personal").unwrap();
    fs::create_dir(protected[5].join("LiteText.app")).unwrap();
    fs::write(work.join("update-install.log"), "log").unwrap();
    let settings = [
        crate::config::PREFERENCES,
        crate::config::WINDOW,
        crate::config::LAST_SETTINGS,
    ];
    for name in settings {
        fs::write(work.join(name), "keep").unwrap();
    }
    finish(&work, root, &plan.ack, &plan.version, &plan.target).unwrap();
    assert!(!plan.backup.parent().unwrap().exists());
    assert!(!old.exists() && !helper.exists());
    for dir in &protected {
        assert!(
            dir.join("previous/Contents/MacOS/litetext").is_file(),
            "{dir:?}"
        );
    }
    assert!(plan.lock.is_file());
    for name in settings {
        assert_eq!(fs::read(work.join(name)).unwrap(), b"keep");
    }
    assert_eq!(fs::read(work.join("update-install.log")).unwrap(), b"log");
}

#[test]
fn busy_wrong_version_failed_and_out_of_scope_transactions_are_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (work, helper, mut plan) = fixture(root);
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&plan.lock)
        .unwrap();
    lock.try_lock_exclusive().unwrap();
    let finish_as = |tag: &str, running: &Path| finish(&work, root, &plan.ack, tag, running);
    assert!(finish_as(&plan.version, &plan.target).is_err());
    drop(lock);
    finish_as("v0.5.3", &plan.target).unwrap();
    finish_as(&plan.version, &root.join("other.app")).unwrap();
    fs::write(helper.join("install-error.txt"), "failed").unwrap();
    finish_as(&plan.version, &plan.target).unwrap();
    fs::remove_file(helper.join("install-error.txt")).unwrap();
    plan.backup = root.join("previous");
    fs::write(&plan.backup, "personal").unwrap();
    fs::write(helper.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
    finish_as(&plan.version, &plan.target).unwrap();
    assert!(plan.ack.exists() && plan.staged.with_file_name("previous").exists());
    assert_eq!(fs::read(plan.backup).unwrap(), b"personal");
}

#[cfg(unix)]
#[test]
fn linked_stages_and_nested_links_are_not_followed() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (work, _, plan) = fixture(root);
    let outside = root.join("outside");
    bundle(&outside, "0.2.0");
    symlink(&outside, work.join(".litetext-stage-Li1234")).unwrap();
    fs::remove_dir_all(plan.backup.join("Contents/MacOS")).unwrap();
    symlink(
        outside.join("previous/Contents/MacOS"),
        plan.backup.join("Contents/MacOS"),
    )
    .unwrap();
    finish(&work, root, &plan.ack, &plan.version, &plan.target).unwrap();
    assert!(plan.backup.join("Contents/Info.plist").is_file());
    assert!(outside.join("previous/Contents/MacOS/litetext").is_file());
}
