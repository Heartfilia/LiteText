use super::*;

#[test]
fn aligned_slots_expand_both_kept_and_keep_excluded_rows_out_of_output() {
    let diff = text_diff::diff(
        "old1\nold2\ntail\n",
        "new1\nnew2\ntail\n",
        text_diff::Options::default(),
    )
    .unwrap();
    let mut plan = Plan::new(&diff);
    plan.choose_range(0..=0, Side::Right, true).unwrap();
    plan.choose_range(1..=1, Side::Left, false).unwrap();
    let view = ResultView::new(&diff, &plan);
    assert!(view.error.is_none());
    assert_eq!(view.projection.lines.join("\n"), "old1\nnew1\ntail\n");
    assert_eq!(view.projection.rows[0], 0..2);
    assert_eq!(view.projection.rows[1], 2..2);
    assert_eq!(&view.slots[..4], &[(0, usize::MAX), (0, 0), (0, 1), (1, 0)]);
    assert_eq!(view.starts, [0, 3, 4, 5]);
}

#[test]
fn oversized_center_keeps_source_slots_and_can_recover_by_excluding_lines() {
    let left = "l".repeat(crate::external_merge::MAX_RESULT_BYTES / 2);
    let right = "r".repeat(crate::external_merge::MAX_RESULT_BYTES / 2);
    let diff = text_diff::diff(&left, &right, text_diff::Options::default()).unwrap();
    let mut plan = Plan::new(&diff);
    plan.choose_range(0..=0, Side::Right, true).unwrap();
    let view = ResultView::new(&diff, &plan);
    assert_eq!(view.error, Some("result exceeds 4 MiB"));
    assert_eq!(view.slots, [(0, usize::MAX), (0, 0)]);
    plan.choose_range(0..=0, Side::Left, false).unwrap();
    let recovered = ResultView::new(&diff, &plan);
    assert!(recovered.error.is_none());
    assert_eq!(recovered.projection.lines, [right]);
}

#[test]
fn right_arrow_aligns_with_right_output_when_both_sources_are_kept() {
    let diff = text_diff::diff("old", "new", text_diff::Options::default()).unwrap();
    let mut plan = Plan::new(&diff);
    plan.choose_range(0..=0, Side::Right, true).unwrap();
    let view = ResultView::new(&diff, &plan);
    let ctx = egui::Context::default();
    let mut selection = LineSelection::default();
    for _ in 0..3 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draw(
                        ui,
                        &diff,
                        3,
                        &view,
                        &mut None,
                        &crate::DARK,
                        (&mut plan, &mut selection, Lang::En, true),
                    );
                });
            },
        );
    }
    let arrow = |side| {
        ctx.data(|data| {
            data.get_temp::<egui::Rect>(egui::Id::new(("external_diff_line", 0usize, side)))
        })
        .unwrap()
    };
    let left = arrow(0usize);
    let right = arrow(1usize);
    assert!(
        right.min.y >= left.max.y,
        "disk arrow must point at second center output line"
    );
    assert!(left.min.x > 200.0 && right.max.x < 900.0);
}
