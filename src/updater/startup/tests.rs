use super::*;
use crate::LiteTextApp;

fn plan(root: &Path) -> Plan {
    Plan {
        target: root.join("installed"),
        staged: root.join("staged"),
        backup: root.join("backup"),
        lock: root.join("lock"),
        ack: root.join("startup-ack"),
        status: root.join(RESULT),
        version: VERSION.into(),
        runtime_lock: None,
        managed: false,
    }
}

fn candidate(root: &Path, local: bool) -> LiteTextApp {
    let mut app = LiteTextApp::default();
    let snapshot = root.join("update-session.json");
    fs::write(&snapshot, "unsaved draft").unwrap();
    let stamp = ReadStamp::path(&snapshot).unwrap();
    app.updater.restored_snapshot = Some((snapshot, stamp));
    app.updater.startup_checked = true;
    app.updater.receipt = Some(Receipt::new(
        &plan(root).ack,
        local,
        Some(root.join("shared")),
    ));
    app
}

#[test]
fn only_a_matching_restore_signal_extends_the_bounded_startup_wait() {
    let dir = tempfile::tempdir().unwrap();
    let plan = plan(dir.path());
    assert_eq!(deadline(&plan, STARTUP_TIMEOUT), Duration::from_secs(45));
    let marker = dir.path().join(RESTORING);
    fs::write(&marker, "wrong-version").unwrap();
    signal_restoring(&plan.ack);
    assert_eq!(deadline(&plan, STARTUP_TIMEOUT), STARTUP_TIMEOUT);
    fs::remove_file(marker).unwrap();
    signal_restoring(&plan.ack);
    assert_eq!(deadline(&plan, STARTUP_TIMEOUT), Duration::from_secs(180));
    assert!(!plan.ack.exists());
    assert!(wait(&plan, &mut None, Duration::ZERO).is_err());
    assert!(
        LiteTextApp::default()
            .publish_startup_ack(&plan.ack)
            .is_err()
    );
    assert_eq!(fs::read(&plan.ack).unwrap(), b"timeout");
}

#[test]
fn ack_at_deadline_wins_without_overwriting_it_or_reopening_the_old_editor() {
    let dir = tempfile::tempdir().unwrap();
    let plan = plan(dir.path());
    signal_restoring(&plan.ack);
    LiteTextApp::default()
        .publish_startup_ack(&plan.ack)
        .unwrap();
    wait(&plan, &mut None, Duration::ZERO).unwrap();
    assert_eq!(fs::read_to_string(&plan.ack).unwrap(), VERSION);
}

#[test]
fn shared_status_cannot_confirm_a_local_transaction_or_consume_its_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let plan = plan(root);
    let mut app = candidate(root, true);
    let message = format!("更新完成 / Updated to {VERSION}");
    let shared = root.join("shared");
    fs::write(&shared, &message).unwrap();
    assert!(app.updater.read_receipt(Some(shared.clone())).is_none());
    assert!(root.join("update-session.json").exists());
    write_result(&plan, &message, true).unwrap();
    let (path, _) = State::default().read_receipt(Some(shared.clone())).unwrap();
    assert_eq!(path, shared);
    assert!(write_result(&plan, "replacement", true).is_err());
    app.read_update_result();
    assert!(!root.join("update-session.json").exists());
    assert!(!plan.status.exists());
    assert!(shared.exists());
    assert!(!app.updater.awaiting_receipt());
}

#[test]
fn missing_receipt_stops_polling_and_retains_snapshot_even_if_success_arrives_later() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = candidate(root, true);
    app.updater.receipt.as_mut().unwrap().started -= RECEIPT_TIMEOUT;
    app.read_update_result();
    assert!(!app.updater.awaiting_receipt());
    assert!(app.updater.status_loaded && app.updater.message_failed);
    write_result(
        &plan(root),
        &format!("更新完成 / Updated to {VERSION}"),
        true,
    )
    .unwrap();
    app.poll_updates();
    assert_eq!(
        fs::read(root.join("update-session.json")).unwrap(),
        b"unsaved draft"
    );
}

#[test]
fn legacy_receipt_must_be_fresh_complete_and_for_this_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let shared = root.join("shared");
    let message = format!("更新完成 / Updated to {VERSION}");
    fs::write(&shared, &message).unwrap();
    let mut app = candidate(root, false);
    for status in [
        None,
        Some(""),
        Some("更新完成 / Updated to "),
        Some("更新完成 / Updated to other"),
    ] {
        if let Some(status) = status {
            crate::recovery::atomic_write(&shared, status.as_bytes()).unwrap();
        }
        app.read_update_result();
        assert!(app.updater.awaiting_receipt());
        assert!(root.join("update-session.json").exists());
    }
    crate::recovery::atomic_write(&shared, message.as_bytes()).unwrap();
    app.read_update_result();
    assert!(!app.updater.awaiting_receipt());
    assert!(!root.join("update-session.json").exists());
}

#[test]
fn failed_version_pointer_commit_keeps_recovery_material() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut app = candidate(root, true);
    publish_once(
        &plan(root).status,
        "更新未完成 / Update failed: Could not select new version",
    )
    .unwrap();
    app.read_update_result();
    assert!(app.updater.message_failed && !app.updater.awaiting_receipt());
    assert!(root.join("update-session.json").exists());
}

#[test]
fn unconfirmed_update_cannot_edit_or_save_a_failed_restore() {
    use eframe::{App, egui};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ack = plan(root).ack;
    let session = root.join("session.json");
    fs::write(&session, b"damaged snapshot").unwrap();
    let mut app = LiteTextApp {
        scratch_dir: Some(root.join("drafts")),
        recovery_path_override: Some(session.clone()),
        ..Default::default()
    };
    app.updater.pending_ack = Some(ack.clone());
    app.start_restore(session.clone(), None);
    app.acknowledge_startup();
    assert!(app.updater.unconfirmed_candidate() && !ack.exists());
    app.finish_restore();
    assert!(app.updater.candidate_failed());
    let mut input = egui::RawInput {
        events: vec![egui::Event::Paste("late input".into())],
        ..Default::default()
    };
    app.raw_input_hook(&egui::Context::default(), &mut input);
    assert!(input.events.is_empty());
    app.acknowledge_startup();
    app.on_exit(None);
    assert!(!ack.exists());
    assert_eq!(fs::read(session).unwrap(), b"damaged snapshot");
}

#[test]
fn successful_restore_allows_input_only_after_publishing_ack() {
    use eframe::{App, egui};
    let dir = tempfile::tempdir().unwrap();
    let ack = plan(dir.path()).ack;
    let session = dir.path().join("session.json");
    fs::write(&session, br#"{"version":2,"active_id":null,"files":[]}"#).unwrap();
    let mut app = LiteTextApp {
        scratch_dir: Some(dir.path().join("drafts")),
        recovery_path_override: Some(session.clone()),
        ..Default::default()
    };
    app.updater.pending_ack = Some(ack.clone());
    app.start_restore(session, None);
    app.acknowledge_startup();
    assert!(!ack.exists());
    app.finish_restore();
    app.acknowledge_startup();
    assert!(app.updater.awaiting_receipt() && !app.updater.unconfirmed_candidate());
    assert_eq!(fs::read_to_string(ack).unwrap(), VERSION);
    let mut input = egui::RawInput {
        events: vec![egui::Event::Text("accepted".into())],
        ..Default::default()
    };
    app.raw_input_hook(&egui::Context::default(), &mut input);
    assert_eq!(input.events.len(), 1);
}
