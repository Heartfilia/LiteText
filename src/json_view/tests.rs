use super::*;

#[test]
fn mixed_script_ink_in_tree_and_structural_diff() {
    use crate::typography::ink_tests::{context, painted};
    let Some(ctx) = context() else { return };
    ctx.set_pixels_per_point(1.5);
    for compare in [false, true] {
        let result = Snapshot::build(
            r#"{"key":"H0中"}"#.into(),
            compare.then(|| r#"{"key":"new"}"#.into()),
        )
        .unwrap();
        let mut state = State {
            compare,
            result: Some(result),
            ..Default::default()
        };
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                state.rows(ui, &crate::LIGHT, true);
            });
        });
        painted(&output, "H0中");
    }
}

fn add(app: &mut LiteTextApp, json: &str) {
    app.new_document();
    let file = app.active_mut().unwrap();
    file.draft_text = Some(json.into());
    file.sync_draft();
}

#[test]
fn preorder_folding_preserves_spans_paths_duplicates_and_number_spellings() {
    let mut tree =
        Tree::parse("\u{feff} {\"a.b\":[{\"x\":1e2000, \"x\":2}],\"猫\":true}".into()).unwrap();
    assert_eq!(tree.visible(), [0, 1, 5]);
    tree.nodes[1].expanded = true;
    assert_eq!(tree.visible(), [0, 1, 2, 5]);
    tree.nodes[2].expanded = true;
    assert_eq!(tree.visible(), [0, 1, 2, 3, 4, 5]);
    assert_eq!(tree.raw(1), r#"[{"x":1e2000, "x":2}]"#);
    assert_eq!(tree.raw(3), "1e2000");
    assert_eq!(tree.path(3, false), r#"$["a.b"][0].x"#);
    assert_eq!(tree.path(4, true), r#"$["a.b"][0].x #2"#);
    assert_eq!(tree.path(5, false), r#"$["猫"]"#);
    tree.nodes[0].expanded = false;
    assert_eq!(tree.visible(), [0]);
}

#[test]
fn structural_diff_ignores_key_order_and_string_escapes_but_not_types_or_duplicate_values() {
    let left = r#"{"a":1,"a":2,"b":{"c":"\u732b","d":false},"x":[3,"4"],"removed":null}"#;
    let right = r#"{"x":[3,4,5],"b":{"d":false,"c":"猫"},"\u0061":7,"a":2,"added":{}}"#;
    let result = Snapshot::build(left.into(), Some(right.into())).unwrap();
    assert_eq!(result.counts, [2, 1, 2]);
    let paths: Vec<_> = result
        .changes
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (tree, id) = result.node(i, c.0.is_none()).unwrap();
            tree.path(id, true)
        })
        .collect();
    assert_eq!(paths, ["$.a", "$.x[1]", "$.x[2]", "$.removed", "$.added"]);
    assert!(result.node(2, false).is_none());
    assert!(result.node(3, true).is_none());
    for (a, b) in [
        ("1", "1.0"),
        ("184467440737095516160", "184467440737095516161"),
        ("[]", "{}"),
        ("null", "false"),
    ] {
        assert_eq!(
            Snapshot::build(a.into(), Some(b.into())).unwrap().counts,
            [0, 0, 1]
        );
    }
    assert_eq!(
        Snapshot::build("[2,1]".into(), Some("[1,2]".into()))
            .unwrap()
            .counts,
        [0, 0, 2]
    );
}

#[test]
fn invalid_or_over_limit_documents_fail_without_partial_output() {
    assert!(Snapshot::build("{}".into(), Some("[1,".into())).is_err());
    assert!(Tree::parse(" ".repeat(model::MAX_BYTES + 1)).is_err());
    assert!(Tree::parse(format!("{}null{}", "[".repeat(140), "]".repeat(140))).is_err());
    assert!(Tree::parse(format!("[{}0]", "0,".repeat(200_000))).is_err());
}

fn wait(state: &mut State) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while state.pending.is_some() {
        state.poll();
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(state.error.is_empty(), "{}", state.error);
}

#[test]
fn comparison_jumps_by_tab_id_and_rejects_stale_working_copies() {
    let mut app = LiteTextApp::default();
    let ctx = egui::Context::default();
    add(&mut app, r#"{"猫🐈":true}"#);
    add(&mut app, r#"{"猫🐈":false}"#);
    let ids = [Some(app.files[0].id), Some(app.files[1].id)];
    let mut state = State {
        ids,
        compare: true,
        ..Default::default()
    };
    state.start(&app, &ctx).unwrap();
    app.files.swap(0, 1);
    wait(&mut state);
    for right in [false, true] {
        state.reveal(&mut app, 0, right).unwrap();
        assert_eq!(app.active_id, ids[usize::from(right)]);
        assert_eq!(
            app.active_mut()
                .unwrap()
                .editor_state
                .pending_selection
                .take(),
            Some(6..if right { 11 } else { 10 })
        );
    }
    app.files[1].draft_text = Some("null".into());
    app.files[1].sync_draft();
    assert!(state.reveal(&mut app, 0, true).is_err());
    assert!(
        app.active()
            .unwrap()
            .editor_state
            .pending_selection
            .is_none()
    );
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some(r#"{"猫🐈":false}"#)
    );
}

#[test]
fn tree_clicks_expand_copy_and_reveal_without_changing_json() {
    let mut app = LiteTextApp {
        lang: Lang::En,
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let json = r#"{"items":["猫",42]}"#;
    add(&mut app, json);
    app.open_json_view(&ctx, false);
    wait(&mut app.json_view);
    let frame = |app: &mut LiteTextApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 760.),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.json_view_window(ctx, &crate::DARK),
        )
    };
    let click = |app: &mut LiteTextApp, label: &str| {
        for _ in 0..3 {
            frame(app, vec![]);
        }
        let pos = frame(app, vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"));
        let event = |pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        frame(app, event(true));
        frame(app, event(false))
    };
    click(&mut app, "+");
    assert_eq!(app.json_view.result.as_ref().unwrap().visible.len(), 4);
    click(&mut app, "[1]: 42");
    assert_eq!(app.json_view.selected, Some(3));
    let output = click(&mut app, "Copy path");
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(s) if s=="$.items[1]"))
    );
    click(&mut app, "Reveal");
    assert_eq!(
        app.active().unwrap().editor_state.pending_selection,
        Some(14..16)
    );
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(json));
}

#[test]
fn closing_source_releases_json_tree_but_closing_other_tabs_keeps_it() {
    let mut app = LiteTextApp::default();
    add(&mut app, r#"{"value":42}"#);
    let id = app.active_id.unwrap();
    app.open_json_view(&egui::Context::default(), false);
    wait(&mut app.json_view);
    app.new_document();
    app.close_tab(app.active_id.unwrap());
    assert!(app.json_view.result.is_some());
    app.close_tab(id);
    assert!(app.json_view.result.is_none() && app.json_view.pending.is_none());
}

#[test]
fn large_tree_uses_visible_rows_and_handles_working_copy_changes() {
    let mut app = LiteTextApp::default();
    let ctx = egui::Context::default();
    let text = format!("[{}123]", "123456,".repeat(50_000));
    add(&mut app, &text);
    app.open_json_view(&ctx, false);
    wait(&mut app.json_view);
    assert_eq!(app.json_view.result.as_ref().unwrap().visible.len(), 50_002);
    for _ in 0..3 {
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            app.json_view_window(ctx, &crate::DARK)
        });
        assert!(output.shapes.len() < 1000);
    }
    let state = std::mem::take(&mut app.json_view);
    state.reveal(&mut app, 50_001, false).unwrap();
    assert_eq!(
        app.active().unwrap().editor_state.pending_selection,
        Some(350001..350004)
    );
    app.active_mut().unwrap().editor_state.large.revision += 1;
    assert!(!state.valid(&app));
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some(text.as_str())
    );
}
