//! Integration tests for the HEX overview rather than the shared geometry alone.
use super::*;

fn opts() -> HexViewOpts {
    HexViewOpts {
        font_size: 14.0,
        upper: true,
        dim_zero: true,
        show_ascii: true,
        show_invisible: false,
    }
}

fn frame(
    ctx: &egui::Context,
    file: &LoadedFile,
    selection: &mut Option<(usize, usize)>,
    anchor: &mut Option<usize>,
    events: Vec<egui::Event>,
) -> (egui::FullOutput, egui::Id) {
    let mut id = egui::Id::NULL;
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 500.0),
            )),
            time: Some(ctx.input(|input| input.time) + 0.05),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                id = ui.make_persistent_id(("hex_minimap", file.id));
                hex_view(ui, file, &DARK, selection, anchor, &opts(), Lang::En);
            });
        },
    );
    (output, id)
}

fn thumb(output: &egui::FullOutput) -> egui::Rect {
    output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            // Area fade-in scales opacity during warm-up frames; geometry is stable.
            egui::Shape::Rect(rect)
                if (rect.rect.width() - minimap::WIDTH).abs() < 0.01
                    && rect.stroke.width == 1.0
                    && rect.rect.height() <= 80.0
                    && rect.rect.height() >= 20.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("HEX minimap viewport thumb")
}

fn pointer(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

#[test]
fn hex_preview_off_prevents_hover_and_can_be_reenabled() {
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.bytes = vec![0x42; 16_000].into();
    let original = file.bytes.clone();
    let ctx = egui::Context::default();
    let key = egui::Id::new("editor_preview_mode");
    let mut selection = Some((17, 23));
    let mut anchor = None;
    ctx.data_mut(|d| d.insert_temp(key, minimap::Mode::Persistent));
    let (_, id) = frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    for _ in 0..12 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    assert_eq!(
        ctx.data(|d| d.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(1.0)
    );
    let rect = ctx
        .data(|d| d.get_temp::<egui::Rect>(id.with("minimap_rect")))
        .unwrap();
    ctx.data_mut(|d| d.insert_temp(key, minimap::Mode::Off));
    for _ in 0..16 {
        frame(
            &ctx,
            file,
            &mut selection,
            &mut anchor,
            vec![egui::Event::PointerMoved(rect.center())],
        );
    }
    assert_eq!(
        ctx.data(|d| d.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(0.0)
    );
    assert!(
        ctx.data(|d| d.get_temp::<egui::Rect>(id.with("minimap_rect")))
            .is_none()
    );
    assert!(
        ctx.data(|d| d.get_temp::<std::ops::Range<usize>>(id.with("minimap_sample_range")))
            .is_none()
    );
    ctx.data_mut(|d| d.insert_temp(key, minimap::Mode::Persistent));
    for _ in 0..12 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    assert_eq!(
        ctx.data(|d| d.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(1.0)
    );
    assert_eq!(selection, Some((17, 23)));
    assert!(anchor.is_none());
    assert_eq!(file.bytes, original);
}

#[test]
fn dynamic_hex_minimap_does_not_reveal_without_a_vertical_scrollbar() {
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.bytes = vec![0x42; 32].into();
    let original = file.bytes.clone();
    let ctx = egui::Context::default();
    let mut selection = Some((1, 3));
    let mut anchor = None;
    for _ in 0..12 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    let (_, id) = frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    let rect = ctx
        .data(|data| data.get_temp::<egui::Rect>(id.with("minimap_rect")))
        .unwrap();
    assert!(
        ctx.data(|data| data.get_temp::<egui::Rect>(id.with("minimap_scrollbar")))
            .is_none()
    );
    for pos in [
        rect.center(),
        rect.right_center(),
        egui::pos2(990.0, rect.center().y),
    ] {
        for _ in 0..20 {
            frame(
                &ctx,
                file,
                &mut selection,
                &mut anchor,
                vec![egui::Event::PointerMoved(pos)],
            );
        }
        assert_eq!(
            ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
            Some(0.0),
            "no vertical scrollbar means no reveal at {pos:?}"
        );
        assert!(
            ctx.data(|data| data.get_temp::<egui::Rect>(id.with("minimap_scrollbar")))
                .is_none()
        );
    }
    assert_eq!(selection, Some((1, 3)));
    assert_eq!(anchor, None);
    assert_eq!(file.bytes, original);
}

#[test]
fn hex_minimap_excludes_header_and_scrollbar_and_navigates_without_editing() {
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.bytes = vec![0x42; 160_000].into();
    let original = file.bytes.clone();
    let ctx = egui::Context::default();
    let mut selection = Some((17, 23));
    let mut anchor = None;
    for _ in 0..12 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    let (idle, id) = frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    assert_eq!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(0.0)
    );
    assert!(!idle.shapes.iter().any(|shape| matches!(shape.shape, egui::Shape::LineSegment { stroke, .. } if stroke.color.a() == 24)));
    let rect = ctx
        .data(|data| data.get_temp::<egui::Rect>(id.with("minimap_rect")))
        .unwrap();
    let scrollbar = ctx
        .data(|data| data.get_temp::<egui::Rect>(id.with("minimap_scrollbar")))
        .expect("overflowing HEX data has an actual vertical scrollbar");
    for pos in [rect.center(), rect.right_center() - egui::vec2(2.0, 0.0)] {
        assert!(!scrollbar.contains(pos));
        for _ in 0..16 {
            frame(
                &ctx,
                file,
                &mut selection,
                &mut anchor,
                vec![egui::Event::PointerMoved(pos)],
            );
        }
        assert_eq!(
            ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
            Some(0.0),
            "the old minimap hover region must not reveal HEX preview at {pos:?}"
        );
    }
    for _ in 0..5 {
        frame(
            &ctx,
            file,
            &mut selection,
            &mut anchor,
            vec![egui::Event::PointerMoved(scrollbar.center())],
        );
    }
    assert_eq!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(0.0),
        "scrollbar hover must dwell before revealing"
    );
    for _ in 0..12 {
        frame(
            &ctx,
            file,
            &mut selection,
            &mut anchor,
            vec![egui::Event::PointerMoved(scrollbar.center())],
        );
    }
    assert_eq!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(1.0)
    );
    for _ in 0..16 {
        frame(
            &ctx,
            file,
            &mut selection,
            &mut anchor,
            vec![egui::Event::PointerMoved(rect.center())],
        );
    }
    assert_eq!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(1.0),
        "an open minimap stays visible when entering it from the scrollbar"
    );
    let (output, _) = frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    assert_eq!(
        ctx.data(|data| data.get_temp::<egui::Rect>(id.with("minimap_rect"))),
        Some(rect)
    );
    let initial = thumb(&output);
    assert_eq!(initial.width(), minimap::WIDTH);
    assert!(
        initial.top() > 25.0,
        "frozen Address header is outside minimap"
    );
    assert!(
        initial.right() < 980.0,
        "right margin and scrollbar remain exposed"
    );
    let target = egui::pos2(initial.center().x, 400.0);
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        pointer(target, true),
    );
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        pointer(target, false),
    );
    let (output, _) = frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    let moved = thumb(&output);
    assert!(
        moved.top() > initial.top() + 100.0,
        "stored scroll state moves HEX viewport"
    );
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        pointer(moved.center(), true),
    );
    let dragged_to = egui::pos2(moved.center().x, 100.0);
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        vec![egui::Event::PointerMoved(dragged_to)],
    );
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        pointer(dragged_to, false),
    );
    let (output, _) = frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    assert!(
        thumb(&output).top() < moved.top() - 100.0,
        "dragging thumb navigates upward"
    );
    assert_eq!(
        selection,
        Some((17, 23)),
        "overlay must not select underlying bytes"
    );
    assert_eq!(anchor, None);
    assert_eq!(file.bytes, original);
    // A held minimap drag must survive both prolonged navigation and leaving
    // the track. Its release, not its departure, starts the close grace period.
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        pointer(thumb(&output).center(), true),
    );
    let outside = egui::pos2(rect.left() - 25.0, rect.top() - 20.0);
    for pos in [rect.center(), outside] {
        for _ in 0..24 {
            frame(
                &ctx,
                file,
                &mut selection,
                &mut anchor,
                vec![egui::Event::PointerMoved(pos)],
            );
            assert_eq!(
                ctx.data(|d| d.get_temp::<f32>(id.with("minimap_visibility"))),
                Some(1.0),
                "HEX held minimap drag must not expire"
            );
        }
    }
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        pointer(outside, false),
    );
    for _ in 0..8 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    assert_eq!(
        ctx.data(|d| d.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(1.0)
    );
    let (output, _) = frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        vec![egui::Event::PointerMoved(rect.center())],
    );
    let before_leave = thumb(&output);
    frame(
        &ctx,
        file,
        &mut selection,
        &mut anchor,
        vec![egui::Event::PointerGone],
    );
    for _ in 0..8 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    assert_eq!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(1.0),
        "leaving both regions keeps the minimap open for the first 0.4s"
    );
    // Both regions must cancel a pending close, not merely delay a stale timer.
    for pos in [scrollbar.center(), rect.center()] {
        frame(
            &ctx,
            file,
            &mut selection,
            &mut anchor,
            vec![egui::Event::PointerMoved(pos)],
        );
        for _ in 0..12 {
            frame(&ctx, file, &mut selection, &mut anchor, vec![]);
        }
        assert_eq!(
            ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
            Some(1.0),
            "re-entering {pos:?} cancels the pending close"
        );
        frame(
            &ctx,
            file,
            &mut selection,
            &mut anchor,
            vec![egui::Event::PointerGone],
        );
        for _ in 0..8 {
            frame(&ctx, file, &mut selection, &mut anchor, vec![]);
        }
        assert_eq!(
            ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
            Some(1.0)
        );
    }
    for _ in 0..4 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    assert!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility")))
            .unwrap()
            < 1.0,
        "closing must have started by 0.6s outside both regions"
    );
    for _ in 0..8 {
        frame(&ctx, file, &mut selection, &mut anchor, vec![]);
    }
    assert_eq!(
        ctx.data(|data| data.get_temp::<f32>(id.with("minimap_visibility"))),
        Some(0.0),
        "minimap closes after 0.5s outside both regions plus its fade"
    );
    let after_leave = ctx
        .data(|data| data.get_temp::<egui::Rect>(id.with("minimap_thumb")))
        .unwrap();
    assert!((after_leave.top() - before_leave.top()).abs() < 0.1);
    assert_eq!(selection, Some((17, 23)));
    assert_eq!(anchor, None);
    assert_eq!(file.bytes, original);
}

#[test]
fn hex_minimap_is_not_created_for_markdown_live_or_split() {
    let mut app = LiteTextApp::default();
    app.new_document();
    let file = app.active_mut().unwrap();
    file.path = PathBuf::from("notes.md");
    file.bytes = vec![b'x'; 16_000].into();
    assert!(markdown::is_markdown(file));
    for mode in [
        markdown::Mode::Live,
        markdown::Mode::Split,
        markdown::Mode::Source,
    ] {
        file.markdown_mode = mode;
        let ctx = egui::Context::default();
        let (_, id) = frame(&ctx, file, &mut None, &mut None, vec![]);
        assert_eq!(
            ctx.data(|data| data
                .get_temp::<minimap::Preview>(id.with("cache"))
                .is_some()),
            mode == markdown::Mode::Source
        );
    }
}
