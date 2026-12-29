use super::*;
use egui::Shape;

/// Measure the actual paint output separately from the OS insertion point.
pub(crate) fn positions(output: &egui::FullOutput) -> (f32, f32) {
    let rect = output.platform_output.ime.unwrap().cursor_rect;
    let mut lines = output
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::LineSegment { points, .. }
                if points[0].x == points[1].x
                    && (points[0].y - rect.top()).abs() < 0.01
                    && (points[1].y - rect.bottom()).abs() < 0.01 =>
            {
                Some(points[0].x)
            }
            _ => None,
        });
    let x = lines.next().expect("focused editor has a caret");
    assert!(lines.next().is_none(), "one visible caret, no overlay");
    (x, rect.center().x)
}

fn draw(ctx: &Context, text: &mut String, time: f64, events: Vec<Event>) -> egui::FullOutput {
    let output = ctx.run(
        egui::RawInput {
            time: Some(time),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let edit = egui::TextEdit::multiline(&mut *text)
                    .font(egui::FontId::monospace(18.0))
                    .desired_width(600.)
                    .id(Id::new("caret_test"))
                    .frame(false);
                let edit = paint_edit(ui, edit);
                follow(ui, &edit);
            });
        },
    );
    let ime = output.platform_output.ime.unwrap();
    assert_eq!(ime.rect, ime.cursor_rect);
    output
}

fn frame(ctx: &Context, text: &mut String, time: f64, events: Vec<Event>) -> (f32, f32) {
    positions(&draw(ctx, text, time, events))
}

fn editor(text: &mut String, feel: Feel) -> Context {
    let ctx = Context::default();
    crate::ime::install(&ctx);
    feel.publish(&ctx);
    ctx.memory_mut(|m| m.request_focus(Id::new("caret_test")));
    frame(&ctx, text, 0.0, vec![]);
    frame(&ctx, text, 0.01, vec![]);
    ctx
}

#[test]
fn smooth_tracks_the_real_caret_for_80ms_and_retargets_mid_flight() {
    let mut text = String::new();
    let ctx = editor(&mut text, Feel::Smooth);
    let (start, end) = frame(&ctx, &mut text, 0.02, vec![Event::Text("A".into())]);
    assert_eq!(text, "A");
    assert!(start < end);
    let (mid, logical) = frame(&ctx, &mut text, 0.06, vec![]);
    assert_eq!(logical, end);
    assert!(((mid - start) / (end - start) - 0.8024).abs() < 0.001);
    let (next, target) = frame(&ctx, &mut text, 0.06, vec![Event::Text("B".into())]);
    assert_eq!(text, "AB");
    assert!((next - mid).abs() < 0.01 && target > end);
    assert_eq!(frame(&ctx, &mut text, 0.141, vec![]), (target, target));
}

#[test]
fn idle_caret_schedules_one_frame_per_blink_and_restores_frame_timing() {
    for feel in [Feel::Classic, Feel::Smooth] {
        let mut text = String::new();
        let ctx = editor(&mut text, feel);
        for time in [0.25, 0.75, 1.25] {
            let out = draw(&ctx, &mut text, time, vec![]);
            let delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            assert!((delay.as_secs_f64() - 0.25).abs() < 0.001, "{delay:?}");
            assert_eq!(ctx.input(|i| i.predicted_dt), 1. / 60.);
        }
        frame(&ctx, &mut text, 1.27, vec![Event::Text("a".into())]);
        assert_eq!(text, "a");
    }
}

#[test]
fn native_blink_resumes_after_a_glide_and_typing_lights_the_caret() {
    let mut text = String::new();
    let ctx = editor(&mut text, Feel::Smooth);
    let (_, end) = frame(&ctx, &mut text, 0.02, vec![Event::Text("A".into())]);
    assert_eq!(frame(&ctx, &mut text, 0.20, vec![]), (end, end));
    let dark = draw(&ctx, &mut text, 0.65, vec![]);
    assert!(
        dark.shapes
            .iter()
            .all(|s| !matches!(s.shape, Shape::LineSegment { .. }))
    );
    let (start, next) = frame(&ctx, &mut text, 0.70, vec![Event::Text("B".into())]);
    assert_eq!(start, end);
    assert!(next > end);
    assert_eq!(frame(&ctx, &mut text, 0.80, vec![]), (next, next));
}

#[test]
fn classic_paste_disable_and_focus_changes_land_immediately() {
    let mut text = String::from("ab");
    let ctx = editor(&mut text, Feel::Classic);
    let direct = |(x, target): (f32, f32)| assert_eq!(x, target);
    direct(frame(&ctx, &mut text, 0.02, vec![Event::Text("c".into())]));
    Feel::Smooth.publish(&ctx);
    direct(frame(&ctx, &mut text, 0.04, vec![Event::Text("d".into())]));
    direct(frame(&ctx, &mut text, 0.05, vec![Event::Paste("e".into())]));
    let (x, target) = frame(&ctx, &mut text, 0.06, vec![Event::Text("f".into())]);
    assert!(x < target);
    Feel::Classic.publish(&ctx);
    direct(frame(&ctx, &mut text, 0.07, vec![]));
    Feel::Smooth.publish(&ctx);
    let _ = ctx.run(Default::default(), |_| {});
    ctx.memory_mut(|m| m.request_focus(Id::new("caret_test")));
    direct(frame(&ctx, &mut text, 0.11, vec![Event::Text("g".into())]));
    assert_eq!(text, "abcdefg");
}

fn mark(text: &str) -> Event {
    Event::Ime(ImeEvent::Preedit(text.into()))
}

#[test]
fn pinyin_steps_backspace_and_conversion_keep_classic_candidate_anchors() {
    let mut text = String::from("ab");
    let mut control = text.clone();
    let ctx = editor(&mut text, Feel::Smooth);
    let classic = editor(&mut control, Feel::Classic);
    let mut step = |time, events: Vec<Event>| {
        let direct = draw(&classic, &mut control, time, events.clone());
        let smooth = draw(&ctx, &mut text, time, events);
        assert_eq!(control, text);
        assert_eq!(
            direct.platform_output.ime.unwrap().rect,
            smooth.platform_output.ime.unwrap().rect
        );
        let (x, anchor) = positions(&direct);
        assert_eq!(x, anchor);
        positions(&smooth)
    };
    let (initial, _) = step(0.02, vec![Event::Ime(ImeEvent::Enabled)]);
    let (start, z) = step(0.03, vec![mark("z")]);
    assert_eq!(start, initial);
    let (mid, _) = step(0.06, vec![]);
    assert!(initial < mid && mid < z);
    let (next, zh) = step(0.06, vec![mark("zh")]);
    assert_eq!(next, mid);
    assert!(zh > z);
    assert_eq!(step(0.15, vec![mark("z")]), (zh, z));
    let (back, _) = step(0.18, vec![]);
    assert!(z < back && back < zh);
    let (again, pinyin) = step(0.18, vec![mark("zhong")]);
    assert_eq!(again, back);
    let (before, han) = step(0.27, vec![mark("中")]);
    assert_eq!(before, pinyin);
    assert!(han < pinyin);
    let (converting, _) = step(0.30, vec![]);
    assert!(han < converting && converting < pinyin);
    let commit = Event::Ime(ImeEvent::Commit("中".into()));
    assert_eq!(
        step(0.30, vec![commit, Event::Ime(ImeEvent::Disabled)]),
        (converting, han)
    );
    assert_eq!(step(0.351, vec![]), (han, han));
    assert_eq!(text, "ab中");
}

#[test]
fn ime_clear_or_disable_before_commit_never_bounces_to_the_start() {
    // egui-winit maps winit's Preedit("", None) to Disabled on macOS and Windows.
    for clear in [mark(""), Event::Ime(ImeEvent::Disabled)] {
        for separate in [false, true] {
            let mut text = String::new();
            let ctx = editor(&mut text, Feel::Smooth);
            let (base, start) = frame(
                &ctx,
                &mut text,
                0.02,
                vec![Event::Ime(ImeEvent::Enabled), mark("zhong")],
            );
            assert!(start > base);
            let mut events = vec![clear.clone()];
            if separate {
                let (x, _) = frame(&ctx, &mut text, 0.12, std::mem::take(&mut events));
                assert_eq!(x, start);
            }
            events.push(Event::Ime(ImeEvent::Commit("中".into())));
            events.push(Event::Ime(ImeEvent::Disabled));
            let (paint, end) = frame(&ctx, &mut text, 0.137, events);
            assert_eq!(text, "中");
            assert!(base < end && end < start);
            assert_eq!(paint, start);
            let (mid, _) = frame(&ctx, &mut text, 0.177, vec![]);
            assert!(end < mid && mid < start);
            assert_eq!(frame(&ctx, &mut text, 0.22, vec![]), (end, end));
        }
    }
}

#[test]
fn a_repaint_between_clear_and_commit_does_not_pull_the_caret_backwards() {
    let mut text = String::new();
    let ctx = editor(&mut text, Feel::Smooth);
    let (base, far) = frame(
        &ctx,
        &mut text,
        0.02,
        vec![Event::Ime(ImeEvent::Enabled), mark("ni hao")],
    );
    let (paint, anchor) = frame(&ctx, &mut text, 0.12, vec![mark("")]);
    assert_eq!((paint, anchor), (far, base));
    assert!(text.is_empty());
    assert_eq!(frame(&ctx, &mut text, 0.136, vec![]), (far, base));
    let (paint, end) = frame(
        &ctx,
        &mut text,
        0.15,
        vec![Event::Ime(ImeEvent::Commit("你好".into()))],
    );
    assert_eq!(text, "你好");
    assert_eq!(paint, far);
    assert!(base < end && end < far);
    assert_eq!(frame(&ctx, &mut text, 0.231, vec![]), (end, end));
}

#[test]
fn partial_commit_and_new_preedit_in_one_frame_continue_the_same_glide() {
    let mut text = String::new();
    let ctx = editor(&mut text, Feel::Smooth);
    let (base, pinyin) = frame(
        &ctx,
        &mut text,
        0.02,
        vec![Event::Ime(ImeEvent::Enabled), mark("ni hao")],
    );
    let (before, _) = frame(&ctx, &mut text, 0.06, vec![]);
    assert!(base < before && before < pinyin);
    let (start, partial) = frame(
        &ctx,
        &mut text,
        0.06,
        vec![
            Event::Ime(ImeEvent::Disabled),
            Event::Ime(ImeEvent::Commit("你".into())),
            Event::Ime(ImeEvent::Disabled),
            Event::Ime(ImeEvent::Enabled),
            mark("hao"),
        ],
    );
    assert_eq!(text, "你hao");
    assert_eq!(start, before);
    assert!(partial < pinyin);
    let (x, end) = frame(
        &ctx,
        &mut text,
        0.15,
        vec![Event::Ime(ImeEvent::Commit("好".into()))],
    );
    assert_eq!(text, "你好");
    assert_eq!(x, partial);
    assert!(end < partial);
    assert_eq!(frame(&ctx, &mut text, 0.24, vec![]), (end, end));
}

#[test]
fn a_long_pinyin_phrase_glides_back_to_the_shorter_commit_on_one_line() {
    let mut text = String::new();
    let ctx = editor(&mut text, Feel::Smooth);
    frame(
        &ctx,
        &mut text,
        0.02,
        vec![Event::Ime(ImeEvent::Enabled), mark("zhong guo")],
    );
    frame(&ctx, &mut text, 0.12, vec![mark("zhong guo ren min")]);
    let (_, far) = frame(
        &ctx,
        &mut text,
        0.22,
        vec![mark("zhong guo ren min gong he guo")],
    );
    let (paint, end) = frame(
        &ctx,
        &mut text,
        0.32,
        vec![Event::Ime(ImeEvent::Commit("中华人民共和国".into()))],
    );
    assert_eq!(text, "中华人民共和国");
    assert!(far - end > 150.);
    assert_eq!(paint, far);
    let (mid, _) = frame(&ctx, &mut text, 0.36, vec![]);
    assert!(end < mid && mid < far);
    assert_eq!(frame(&ctx, &mut text, 0.401, vec![]), (end, end));
}

#[test]
fn clearing_without_commit_settles_and_user_selections_still_snap() {
    let mut text = String::from("abc");
    let ctx = editor(&mut text, Feel::Smooth);
    let (base, _) = frame(&ctx, &mut text, 0.02, vec![Event::Ime(ImeEvent::Enabled)]);
    let (_, end) = frame(&ctx, &mut text, 0.03, vec![mark("ni")]);
    assert_eq!(frame(&ctx, &mut text, 0.12, vec![mark("")]), (end, base));
    frame(&ctx, &mut text, 0.14, vec![Event::Ime(ImeEvent::Disabled)]);
    let (mid, _) = frame(&ctx, &mut text, 0.18, vec![]);
    assert!(base < mid && mid < end);
    assert_eq!(frame(&ctx, &mut text, 0.235, vec![]), (base, base));
    assert_eq!(text, "abc");
    let mut state = egui::TextEdit::load_state(&ctx, Id::new("caret_test")).unwrap();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(3),
            egui::text::CCursor::new(1),
        )));
    state.store(&ctx, Id::new("caret_test"));
    let (selected, anchor) = frame(&ctx, &mut text, 0.24, vec![]);
    assert_eq!(selected, anchor);
    let (replace, anchor) = frame(
        &ctx,
        &mut text,
        0.25,
        vec![Event::Ime(ImeEvent::Enabled), mark("ni")],
    );
    assert_eq!(replace, anchor);
    assert_eq!(text, "ani");
}

#[test]
fn scrolling_or_changing_fonts_ends_an_active_glide() {
    let mut text = String::new();
    let ctx = editor(&mut text, Feel::Smooth);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -15.0),
        modifiers: Default::default(),
    };
    let (paint, end) = frame(&ctx, &mut text, 0.03, vec![Event::Text("中🙂".into())]);
    assert!(paint < end);
    assert_eq!(frame(&ctx, &mut text, 0.04, vec![wheel]), (end, end));
    let (paint, end) = frame(&ctx, &mut text, 0.05, vec![Event::Text("B".into())]);
    assert!(paint < end);
    ctx.data_mut(|d| d.insert_temp(Id::new("workspace_font_revision"), 1_u64));
    assert_eq!(frame(&ctx, &mut text, 0.06, vec![]), (end, end));
}
