use super::*;

fn compare(left: &str, right: &str) -> text_diff::Diff {
    text_diff::diff(left, right, text_diff::Options::default()).unwrap()
}

#[test]
fn numeric_ranges_use_source_line_numbers_and_skip_unchanged_context() {
    let diff = compare(
        "head\nold1\ncontext\nold2\ntail\n",
        "head\nnew1\ncontext\nnew2\ntail\n",
    );
    let mut plan = Plan::new(&diff);
    let mut selection = LineSelection {
        side: Side::Right,
        start: 2,
        end: 4,
        ..Default::default()
    };
    assert!(selection.apply_numbers(&diff, &mut plan, true));
    assert_eq!(plan.unresolved(), 0);
    assert_eq!(
        plan.result(&diff).unwrap(),
        "head\nold1\nnew1\ncontext\nold2\nnew2\ntail\n"
    );
    selection.side = Side::Left;
    assert!(selection.apply_numbers(&diff, &mut plan, false));
    assert_eq!(plan.result(&diff).unwrap(), diff.right.join("\n"));
    assert!(selection.message.is_none());
}

#[test]
fn numeric_offscreen_ranges_handle_unequal_sides_and_missing_rows_across_hunks() {
    let context = (0..150)
        .map(|line| format!("context {line}\n"))
        .collect::<String>();
    let left = format!("head\nleft extra1\nleft extra2\nleft extra3\n{context}old\nanchor\n");
    let right = format!("head\n{context}new1\nnew2\nanchor\ninserted\n");
    let diff = compare(&left, &right);
    let mut plan = Plan::new(&diff);
    plan.choose_all(Side::Left);
    let mut selection = LineSelection {
        side: Side::Right,
        start: 152,
        end: 156,
        ..Default::default()
    };
    assert!(selection.apply_numbers(&diff, &mut plan, true));
    assert_eq!(
        plan.result(&diff).unwrap(),
        format!(
            "head\nleft extra1\nleft extra2\nleft extra3\n{context}old\nnew1\nnew2\nanchor\ninserted\n"
        )
    );
    // Whole source ranges cross context and absent-side rows without treating
    // one-based source numbers as display indexes.
    selection.side = Side::Left;
    selection.start = 2;
    selection.end = diff.left.len();
    assert!(selection.apply_numbers(&diff, &mut plan, false));
    assert_eq!(plan.result(&diff).unwrap(), right);
}

#[test]
fn custom_line_choices_reject_stale_disk_and_working_copy() {
    for disk in [false, true] {
        let (_dir, mut app, ctx, path) = fixture();
        {
            let snapshot = app.external_diff.snapshot.as_mut().unwrap();
            snapshot
                .plan
                .as_mut()
                .unwrap()
                .choose_range(1..=2, Side::Right, true)
                .unwrap();
            assert_eq!(snapshot.plan.as_ref().unwrap().choices, [None]);
        }
        if disk {
            std::fs::write(&path, "newer disk").unwrap();
        } else {
            crate::text_tools::replace_range(
                app.active_mut().unwrap(),
                &ctx,
                0..0,
                "newer local\n".into(),
            );
        }
        let before = app.active().unwrap().draft_text.clone();
        app.start_external_apply(&ctx);
        drain(&mut app, &ctx);
        assert!(app.external_diff.error.is_some());
        assert_eq!(app.active().unwrap().draft_text, before);
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            if disk {
                "newer disk"
            } else {
                "head\nnew1\nnew2\nnew3\ntail\n"
            }
        );
    }
}

#[test]
fn invalid_or_context_only_ranges_preserve_choices_and_preview_inputs() {
    let diff = compare("head\nold\ntail\n", "head\nnew\ntail\n");
    let mut plan = Plan::new(&diff);
    plan.choose_all(Side::Left);
    for (start, end) in [(0, 2), (3, 2), (1, 99), (1, 1), (3, 4)] {
        let mut selection = LineSelection {
            start,
            end,
            ..Default::default()
        };
        assert!(
            !selection.apply_numbers(&diff, &mut plan, false),
            "{start}..{end}"
        );
        assert!(selection.message.is_some());
        assert_eq!(plan.result(&diff).unwrap(), diff.left.join("\n"));
        assert_eq!(plan.choices, [Some(Side::Left)]);
    }
}

#[test]
fn shift_click_only_uses_same_side_anchor_and_unset_first_click_keeps_line() {
    let diff = compare("head\na\nb\nc\ntail\n", "head\nx\ny\nz\ntail\n");
    let mut plan = Plan::new(&diff);
    let mut selection = LineSelection::default();
    assert!(selection.toggle(&mut plan, 1, Side::Right, false));
    assert_eq!(plan.line_choice(1, Side::Right), Some(true));
    assert_eq!(plan.line_choice(2, Side::Right), Some(false));
    assert!(selection.toggle(&mut plan, 3, Side::Right, true));
    for row in 1..=3 {
        assert_eq!(plan.line_choice(row, Side::Right), Some(true));
    }
    // A cross-pane Shift click must not reuse the right-side anchor.
    assert!(selection.toggle(&mut plan, 3, Side::Left, true));
    assert_eq!(plan.line_choice(1, Side::Left), Some(true));
    assert_eq!(plan.line_choice(2, Side::Left), Some(true));
    assert_eq!(plan.line_choice(3, Side::Left), Some(false));
}

fn fixture() -> (tempfile::TempDir, LiteTextApp, egui::Context, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lines.md");
    std::fs::write(&path, "head\nold1\nold2\nold3\ntail\n").unwrap();
    let mut app = super::tests::app(dir.path());
    app.open_paths(vec![path.clone()]);
    std::fs::write(&path, "head\nnew1\nnew2\nnew3\ntail\n").unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    let ctx = egui::Context::default();
    app.open_external_diff(&ctx, app.active_id.unwrap());
    super::tests::poll(&mut app);
    app.external_diff
        .snapshot
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .choose_all(Side::Left);
    for _ in 0..4 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    (dir, app, ctx, path)
}

fn click(app: &mut LiteTextApp, ctx: &egui::Context, id: egui::Id, shift: bool) {
    for _ in 0..3 {
        super::tests::draw(app, ctx, &crate::DARK);
    }
    let rect = ctx.data(|data| data.get_temp::<egui::Rect>(id)).unwrap();
    assert!(rect.center().y < 800.0, "button outside viewport: {rect:?}");
    let modifiers = egui::Modifiers {
        shift,
        ..Default::default()
    };
    for pressed in [true, false] {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                modifiers,
                events: vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers,
                    },
                ],
                ..Default::default()
            },
            |ctx| app.external_diff_window(ctx, &crate::DARK),
        );
    }
}

fn drain(app: &mut LiteTextApp, ctx: &egui::Context) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.external_diff.applying.is_some() {
        app.poll_external_apply(ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
}

#[test]
fn actual_row_and_shift_range_buttons_mix_one_block_then_apply_with_undo() {
    let (_dir, mut app, ctx, path) = fixture();
    let saved = app.active().unwrap().saved_bytes.clone();
    for (row, side, shift) in [
        (1usize, 0usize, false),
        (3, 0, true),
        (1, 1, false),
        (2, 1, true),
    ] {
        click(
            &mut app,
            &ctx,
            egui::Id::new(("external_diff_line", row, side)),
            shift,
        );
    }
    let snapshot = app.external_diff.snapshot.as_ref().unwrap();
    let Content::Lines(diff) = &snapshot.content else {
        panic!()
    };
    let plan = snapshot.plan.as_ref().unwrap();
    assert_eq!(plan.unresolved(), 0);
    assert_eq!(plan.choices, [None]); // custom, but fully resolved
    let expected = "head\nnew1\nnew2\ntail\n";
    assert_eq!(plan.result(diff).unwrap(), expected);
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("head\nold1\nold2\nold3\ntail\n")
    );
    for _ in 0..3 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    assert_eq!(center(&app), expected);
    for _ in 0..3 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    click(&mut app, &ctx, egui::Id::new("external_diff_apply"), false);
    drain(&mut app, &ctx);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(expected));
    assert_eq!(app.active().unwrap().saved_bytes, saved);
    assert!(app.active().unwrap().disk.retained);
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "head\nnew1\nnew2\nnew3\ntail\n"
    );
    let file = app.active().unwrap();
    let state =
        egui::TextEdit::load_state(&ctx, egui::Id::new("draft_editor").with(file.id)).unwrap();
    assert_eq!(
        state
            .undoer()
            .undo(&(
                state.cursor.char_range().unwrap_or_default(),
                expected.into()
            ))
            .unwrap()
            .1,
        "head\nold1\nold2\nold3\ntail\n"
    );
}

#[test]
fn actual_numeric_range_buttons_update_live_result_and_refresh_resets_line_choices() {
    let (_dir, mut app, ctx, _path) = fixture();
    assert_eq!(center(&app), "head\nold1\nold2\nold3\ntail\n");
    click(
        &mut app,
        &ctx,
        egui::Id::new("external_merge_range_header"),
        false,
    );
    {
        let selection = &mut app.external_diff.snapshot.as_mut().unwrap().selection;
        selection.side = Side::Right;
        selection.start = 2;
        selection.end = 3;
    }
    for _ in 0..3 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_range", true)),
        false,
    );
    assert_eq!(center(&app), "head\nold1\nnew1\nold2\nnew2\nold3\ntail\n");
    {
        let selection = &mut app.external_diff.snapshot.as_mut().unwrap().selection;
        selection.side = Side::Left;
        selection.start = 2;
        selection.end = 4;
    }
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_range", false)),
        false,
    );
    let snapshot = app.external_diff.snapshot.as_ref().unwrap();
    let Content::Lines(diff) = &snapshot.content else {
        panic!()
    };
    assert_eq!(
        snapshot.plan.as_ref().unwrap().result(diff).unwrap(),
        "head\nnew1\nnew2\ntail\n"
    );
    app.refresh_external_diff(&ctx);
    super::tests::poll(&mut app);
    let snapshot = app.external_diff.snapshot.as_ref().unwrap();
    assert_eq!(snapshot.plan.as_ref().unwrap().unresolved(), 1);
    assert!(snapshot.selection.anchor.is_none());
    assert_eq!((snapshot.selection.start, snapshot.selection.end), (1, 1));
    assert_eq!(
        snapshot.plan.as_ref().unwrap().line_choice(1, Side::Right),
        None
    );
}

#[test]
fn all_and_block_arrows_update_center_cache_without_replacing_sources() {
    let (_dir, mut app, ctx, _path) = fixture();
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_all", true)),
        false,
    );
    assert_eq!(center(&app), "head\nnew1\nnew2\nnew3\ntail\n");
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_choose", false)),
        false,
    );
    assert_eq!(center(&app), "head\nold1\nold2\nold3\ntail\n");
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_hunk", 0usize, 1usize)),
        false,
    );
    assert_eq!(center(&app), "head\nnew1\nnew2\nnew3\ntail\n");
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("head\nold1\nold2\nold3\ntail\n")
    );
}

fn center(app: &LiteTextApp) -> String {
    app.external_diff
        .snapshot
        .as_ref()
        .unwrap()
        .result_view
        .as_ref()
        .unwrap()
        .projection
        .lines
        .join("\n")
}

#[test]
fn three_panes_start_with_pending_left_draft_and_line_arrows_update_center_without_apply() {
    let (_dir, mut app, ctx, path) = fixture();
    // Reopen to remove fixture's explicit all-left confirmation.
    app.refresh_external_diff(&ctx);
    super::tests::poll(&mut app);
    for _ in 0..4 {
        super::tests::draw(&mut app, &ctx, &crate::DARK);
    }
    assert_eq!(
        app.external_diff
            .snapshot
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .unresolved(),
        1
    );
    assert_eq!(center(&app), "head\nold1\nold2\nold3\ntail\n");
    let headers: Vec<_> = (0..3)
        .map(|column| {
            ctx.data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::new(("external_merge_header", column)))
            })
            .unwrap()
        })
        .collect();
    assert!(headers[0].max.x < headers[1].min.x && headers[1].max.x < headers[2].min.x);
    assert!(headers[2].max.x <= 1200.0);
    // Even though the center already shows a draft, Apply cannot resolve it.
    click(&mut app, &ctx, egui::Id::new("external_diff_apply"), false);
    assert!(app.external_diff.applying.is_none());
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_line", 1usize, 1usize)),
        false,
    );
    assert_eq!(center(&app), "head\nold1\nnew1\nold2\nold3\ntail\n");
    click(
        &mut app,
        &ctx,
        egui::Id::new(("external_diff_line", 1usize, 0usize)),
        false,
    );
    assert_eq!(center(&app), "head\nnew1\nold2\nold3\ntail\n");
    assert_eq!(
        app.active().unwrap().draft_text.as_deref(),
        Some("head\nold1\nold2\nold3\ntail\n")
    );
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "head\nnew1\nnew2\nnew3\ntail\n"
    );
    let snapshot = app.external_diff.snapshot.as_ref().unwrap();
    let Content::Lines(diff) = &snapshot.content else {
        panic!()
    };
    assert_eq!(
        center(&app),
        snapshot.plan.as_ref().unwrap().result(diff).unwrap()
    );
}
