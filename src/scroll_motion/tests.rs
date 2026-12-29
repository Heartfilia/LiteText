use super::*;
use crate::{DARK, Lang, LiteTextApp, ViewMode, markdown};
use eframe::App;
use egui::{Modifiers, MouseWheelUnit::*, Pos2, Rect, pos2, vec2};

fn wheel(unit: MouseWheelUnit, x: f32, y: f32) -> Event {
    Event::MouseWheel {
        unit,
        delta: vec2(x, y),
        modifiers: Modifiers::NONE,
    }
}

struct Document {
    ctx: Context,
    app: LiteTextApp,
    hz: f64,
}

impl Document {
    fn new() -> Self {
        let ctx = Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some(format!("{}\n", "abc ".repeat(36)).repeat(90));
        file.sync_draft();
        Self { ctx, app, hz: 60. }
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        let ctx = &self.ctx;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 490.))),
            events,
            time: Some(ctx.input(|i| i.time) + 1. / self.hz),
            ..Default::default()
        };
        self.app.raw_input_hook(ctx, &mut raw);
        ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let file = self.app.active_mut().unwrap();
                if file.view == ViewMode::Hex {
                    crate::hex_view(
                        ui,
                        file,
                        &DARK,
                        &mut None,
                        &mut None,
                        &crate::HexViewOpts {
                            font_size: 14.,
                            upper: true,
                            dim_zero: true,
                            show_ascii: true,
                            show_invisible: false,
                        },
                        Lang::En,
                    );
                } else {
                    crate::draft_editor(ui, file, &DARK, false, Lang::En);
                }
            });
        })
    }

    fn warm(&mut self) {
        self.frame(vec![Event::PointerMoved(pos2(170., 150.))]);
        self.wait(10);
    }

    fn wait(&mut self, frames: i32) {
        for _ in 0..frames {
            self.frame(vec![]);
        }
    }

    fn routing(&self) -> Routing {
        self.ctx.data(|d| d.get_temp(key())).unwrap()
    }

    fn offset(&self, pane: usize) -> Vec2 {
        let id = self.routing().regions[pane].id;
        egui::scroll_area::State::load(&self.ctx, id)
            .unwrap()
            .offset
    }
}

#[test]
fn wheel_distance_is_independent_of_frame_rate_and_reverses_immediately() {
    for hz in [60., 120.] {
        let mut doc = Document::new();
        doc.hz = hz;
        doc.warm();
        doc.frame(vec![wheel(Line, -1., -3.)]);
        let first = doc.offset(0);
        assert!(
            first.x > 0. && first.x < 40. && first.y > 0. && first.y < 120.,
            "{first:?}"
        );
        doc.wait((hz * 0.05) as i32);
        let moving = doc.offset(0);
        assert!((moving.y - 94.25).abs() < 0.5, "{hz}: {moving:?}");
        doc.frame(vec![wheel(Line, 0., 1.)]);
        assert!(doc.offset(0).y < moving.y);
        doc.wait((hz * 0.2) as i32);
        assert!((doc.offset(0) - vec2(40., moving.y - 40.)).length() < 0.01);
        assert_eq!(doc.routing().motion.remaining, Vec2::ZERO);
        let idle = doc.frame(vec![]);
        assert!(
            !idle.viewport_output[&egui::ViewportId::ROOT]
                .repaint_delay
                .is_zero()
        );
    }
}

#[test]
fn precision_gestures_are_direct_even_at_speed_and_do_not_inherit_a_tail() {
    for large in [false, true] {
        let mut doc = Document::new();
        doc.app.active_mut().unwrap().editor_state.large.active = large;
        doc.app.scrolling.speed = 150;
        doc.warm();
        doc.frame(vec![wheel(Line, 0., -3.)]);
        let start = doc.offset(0);
        doc.frame(vec![wheel(Point, -40., -150.), wheel(Point, -0.25, -0.5)]);
        let end = start + vec2(40.25, 150.5) * 1.5;
        assert_eq!(doc.offset(0), end);
        doc.wait(4);
        assert_eq!(doc.offset(0), end);
        doc.frame(vec![Event::MouseWheel {
            unit: Point,
            delta: vec2(-3., -20.),
            modifiers: Modifiers::SHIFT,
        }]);
        assert_eq!(doc.offset(0), end + vec2(34.5, 0.));
        doc.frame(vec![wheel(Page, 0., -100.)]);
        assert!(doc.offset(0).y > 1000.);
        assert_eq!(
            doc.routing().motion.remaining,
            Vec2::ZERO,
            "discard overshoot"
        );
        let bottom = doc.offset(0).y;
        doc.frame(vec![wheel(Point, 0., 5.)]);
        assert_eq!(doc.offset(0).y, bottom - 7.5);
    }
}

#[test]
fn dragging_the_scrollbar_or_minimap_takes_over_during_motion() {
    for preview in [false, true] {
        let mut doc = Document::new();
        if preview {
            doc.ctx.data_mut(|d| {
                d.insert_temp(
                    Id::new("editor_preview_mode"),
                    crate::minimap::Mode::Persistent,
                )
            });
        }
        doc.warm();
        let original = doc.app.active().unwrap().draft_text.clone();
        let key = Id::new(("text_minimap", doc.app.active_id.unwrap())).with(if preview {
            "minimap_rect"
        } else {
            "minimap_scrollbar"
        });
        let track = doc.ctx.data(|d| d.get_temp::<Rect>(key)).unwrap();
        doc.frame(vec![wheel(Line, 0., -3.)]);
        let press = track.center();
        let button = |pos, pressed| Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        doc.frame(vec![Event::PointerMoved(press), button(press, true)]);
        let middle = doc.offset(0).y;
        assert!(middle > 350., "{preview}: {middle}");
        assert_eq!(doc.routing().motion.remaining, Vec2::ZERO);
        let drag = press + vec2(0., 90.);
        doc.frame(vec![Event::PointerMoved(drag)]);
        let after = doc.offset(0);
        assert!(after.y > middle + 150., "{preview}: {middle} {after:?}");
        doc.frame(vec![button(drag, false)]);
        doc.wait(10);
        // The bar maps its handle back to the offset once more on release.
        assert!((doc.offset(0) - after).length() < 0.01);
        assert_eq!(doc.app.active().unwrap().draft_text, original);
    }
}

#[test]
fn pointer_leaving_a_pane_does_not_transfer_motion_to_its_peer() {
    let mut doc = Document::new();
    doc.app
        .active_mut()
        .unwrap()
        .set_split(&doc.ctx, Some(crate::split::Direction::Columns));
    doc.warm();
    doc.frame(vec![wheel(Line, 0., -4.)]);
    let left = doc.offset(0);
    assert!(left.y > 0.);
    doc.frame(vec![Event::PointerMoved(pos2(610., 150.))]);
    doc.wait(2);
    assert_eq!(doc.offset(0), left);
    assert_eq!(doc.offset(1), Vec2::ZERO);
    doc.frame(vec![wheel(Point, 0., -98.)]);
    assert_eq!(doc.offset(1).y, 98.);
    assert_eq!(doc.offset(0), left);
}

#[test]
fn line_selection_and_copy_leave_both_split_views_in_place() {
    for feel in [Feel::Classic, Feel::Smooth] {
        for large in [false, true] {
            let mut doc = Document::new();
            doc.app.scrolling.feel = feel;
            let file = doc.app.active_mut().unwrap();
            file.editor_state.large.active = large;
            file.set_split(&doc.ctx, Some(crate::split::Direction::Columns));
            doc.warm();
            doc.frame(vec![wheel(Point, -110., -240.)]);
            doc.wait(30);
            let before = [doc.offset(0), doc.offset(1)];
            assert!(before[0].x > 100. && before[0].y > 200.);
            for _ in 0..3 {
                for pressed in [true, false] {
                    doc.frame(vec![Event::PointerButton {
                        pos: pos2(170., 150.),
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    }]);
                }
            }
            let output = doc.frame(vec![Event::Copy]);
            let line = format!("{}\n", "abc ".repeat(36));
            assert!(
                output
                    .platform_output
                    .commands
                    .iter()
                    .any(|cmd| matches!(cmd, egui::OutputCommand::CopyText(text) if *text == line))
            );
            doc.frame(vec![Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }]);
            doc.wait(10);
            assert_eq!([doc.offset(0), doc.offset(1)], before);
            let state = &doc.app.active().unwrap().editor_state;
            assert_eq!(state.selected_characters, line.len() * 90);
        }
    }
}

#[test]
fn jump_and_pointer_press_cancel_pending_wheel_motion() {
    for large in [false, true] {
        let mut doc = Document::new();
        doc.app.active_mut().unwrap().editor_state.large.active = large;
        doc.warm();
        doc.frame(vec![wheel(Line, 0., -5.)]);
        let start = doc.offset(0);
        doc.frame(vec![Event::PointerButton {
            pos: pos2(170., 150.),
            pressed: true,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        }]);
        assert_eq!(doc.offset(0), start);
        assert_eq!(doc.routing().motion.remaining, Vec2::ZERO);
        doc.frame(vec![Event::PointerButton {
            pos: pos2(170., 150.),
            pressed: false,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        }]);
        doc.frame(vec![wheel(Line, 0., -7.)]);
        doc.app.active_mut().unwrap().editor_state.pending_selection = Some(8600..8610);
        doc.frame(vec![]);
        assert_eq!(doc.routing().motion.remaining, Vec2::ZERO);
        doc.wait(2);
        let target = doc.offset(0);
        assert!(target.y > 500., "{target:?}");
        doc.wait(8);
        assert_eq!(doc.offset(0), target);
    }
}

#[test]
fn hex_navigation_wins_over_the_wheel_tail() {
    let mut doc = Document::new();
    let file = doc.app.active_mut().unwrap();
    file.view = ViewMode::Hex;
    file.bytes = vec![42; 16000].into();
    let id = file.id;
    doc.warm();
    doc.frame(vec![wheel(Point, 0., -106.)]);
    assert_eq!(doc.offset(0).y, 106.);
    doc.frame(vec![wheel(Line, 0., -7.)]);
    doc.ctx
        .data_mut(|d| d.insert_temp(crate::hex_search::reveal_id(id), 10000usize));
    doc.frame(vec![]);
    let target = doc.offset(0);
    assert!(target.y > 8000.);
    doc.wait(5);
    assert_eq!(doc.offset(0), target);
}

#[test]
fn markdown_live_and_both_sides_of_split_receive_their_own_input() {
    for mode in [markdown::Mode::Live, markdown::Mode::Split] {
        let mut doc = Document::new();
        crate::setup_fonts(&doc.ctx);
        let file = doc.app.active_mut().unwrap();
        file.name = "scroll.md".into();
        file.path = "scroll.md".into();
        file.draft_text = Some("one paragraph\n\n".repeat(60));
        file.markdown_mode = mode;
        file.sync_draft();
        doc.warm();
        assert_eq!(
            doc.routing().regions.len(),
            if mode == markdown::Mode::Live { 1 } else { 2 }
        );
        for index in 0..doc.routing().regions.len() {
            let center = doc.routing().regions[index].bounds.center();
            doc.frame(vec![Event::PointerMoved(center)]);
            let before = doc.offset(index);
            doc.frame(vec![wheel(Point, 0., -79.)]);
            doc.wait(2);
            assert_eq!(doc.offset(index).y, before.y + 79., "{mode:?} pane {index}");
            if mode == markdown::Mode::Split {
                assert_eq!(doc.offset(0).y, doc.offset(1).y);
            }
        }
    }
}

#[test]
fn classic_keeps_egui_smoothing_and_zoom_and_non_document_input_are_untouched() {
    let mut doc = Document::new();
    doc.warm();
    doc.app.scrolling.speed = 200;
    for event in [
        Event::MouseWheel {
            unit: Line,
            delta: vec2(0., 1.),
            modifiers: Modifiers::CTRL,
        },
        Event::MouseWheel {
            unit: Point,
            delta: vec2(0., -72.),
            modifiers: Modifiers::COMMAND,
        },
    ] {
        let mut input = egui::RawInput {
            events: vec![event.clone()],
            ..Default::default()
        };
        doc.app.raw_input_hook(&doc.ctx, &mut input);
        assert_eq!(input.events, vec![event]);
    }
    let mut outside = egui::RawInput {
        events: vec![Event::PointerMoved(pos2(2., 2.)), wheel(Line, 0., -2.)],
        ..Default::default()
    };
    let original = outside.events.clone();
    doc.app.raw_input_hook(&doc.ctx, &mut outside);
    assert_eq!(outside.events, original);
    doc.app.scrolling.feel = Feel::Classic;
    doc.frame(vec![wheel(Point, 0., -45.)]);
    assert!(doc.offset(0).y > 0. && doc.offset(0).y < 90.);
    doc.wait(18);
    assert!((doc.offset(0).y - 90.).abs() < 0.01);
}
