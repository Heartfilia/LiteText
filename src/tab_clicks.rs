//! Pair clicks only in tab-creation whitespace. Do not change egui's global
//! double/triple-click handling (text selection and tab close depend on it).
use eframe::egui;

#[derive(Clone, Copy)]
struct Pending {
    target: egui::Id,
    time: f64,
    pos: egui::Pos2,
}

#[derive(Clone, Default)]
struct Pairs {
    pending: Option<Pending>,
    handled_time: Option<f64>,
}

impl Pairs {
    fn click(&mut self, next: Pending, delay: f64, distance: f32) -> bool {
        // A discarded layout pass must not count the same input twice.
        if self.handled_time == Some(next.time) { return false; }
        self.handled_time = Some(next.time);
        let previous = self.pending.take();
        if previous.is_some_and(|previous| {
            previous.target == next.target
                && next.time >= previous.time
                && next.time - previous.time < delay
                && previous.pos.distance(next.pos) <= distance
        }) {
            true
        } else {
            self.pending = Some(next);
            false
        }
    }
}

pub(crate) fn new_tab_double_click(response: &egui::Response, enabled: bool) -> bool {
    let ctx = &response.ctx;
    let key = egui::Id::new("tab_creation_click_pairs");
    if !enabled {
        ctx.data_mut(|data| data.remove::<Pairs>(key));
        return false;
    }
    let (time, released, pos) = ctx.input(|input| (
        input.time, input.pointer.any_released(), input.pointer.interact_pos(),
    ));
    let clicked = response.clicked_by(egui::PointerButton::Primary);
    let (delay, distance) = ctx.options(|options| (
        options.input_options.max_double_click_delay,
        options.input_options.max_click_dist,
    ));
    ctx.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<Pairs>(key);
        if clicked && let Some(pos) = pos {
            state.click(Pending { target: response.id, time, pos }, delay, distance)
        } else {
            // Clicking elsewhere, right-clicking, or ending a drag cancels an
            // unfinished pair belonging to this region.
            if released && state.pending.is_some_and(|pending| pending.target == response.id) {
                state.pending = None;
            }
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn click(state: &mut Pairs, time: f64, target: &str, x: f32) -> bool {
        state.click(Pending { target: egui::Id::new(target), time, pos: egui::pos2(x, 0.0) }, 0.3, 6.0)
    }
    #[test]
    fn rapid_double_clicks_create_one_tab_per_pair_in_every_layout() {
        for layout in 0..4 {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = crate::LiteTextApp {
                vertical_tabs: layout == 2 || layout == 3,
                multiline_tabs: layout == 1,
                ..Default::default()
            };
            app.new_document();
            let mut time = 0.0;
            let mut draw = |app: &mut crate::LiteTextApp, events| {
                time += 0.025;
                let _ = ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080.0, 720.0))),
                    time: Some(time), events, ..Default::default()
                }, |ctx| {
                    app.top_bar(ctx, &crate::DARK);
                    app.vertical_tab_panel(ctx, &crate::DARK);
                    egui::CentralPanel::default().show(ctx, |_| {});
                });
            };
            for _ in 0..3 { draw(&mut app, vec![]); }
            let key = match layout {
                1 => egui::Id::new(("multiline_blank", 0usize)),
                3 => egui::Id::new("vertical_tabs_blank_new_rect"),
                _ => egui::Id::new("tab_blank_new_rect"),
            };
            let blank = ctx.data(|data| data.get_temp::<egui::Rect>(key)).unwrap();
            // Stay in the reserved edge as new tabs consume trailing space.
            let pos = egui::pos2(blank.right() - 5.0, blank.center().y);
            let initial = app.files.len();
            for click in 0_usize..8 {
                for pressed in [true, false] {
                    draw(&mut app, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                        pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
                    }]);
                }
                assert_eq!(app.files.len(), initial + click.div_ceil(2), "layout={layout}, click={click}");
            }
        }
    }

    #[test]
    fn rapid_clicks_are_nonoverlapping_pairs_without_cooldown() {
        let mut state = Pairs::default();
        for index in 0..10 {
            assert_eq!(click(&mut state, index as f64 * 0.05, "blank", 0.0), index % 2 == 1);
        }
    }
    #[test]
    fn stale_distant_or_different_region_clicks_do_not_pair() {
        let mut state = Pairs::default();
        assert!(!click(&mut state, 0.0, "blank", 0.0));
        assert!(!click(&mut state, 0.31, "blank", 0.0));
        assert!(!click(&mut state, 0.4, "other", 0.0));
        assert!(!click(&mut state, 0.5, "other", 20.0));
        assert!(click(&mut state, 0.6, "other", 20.0));
        assert!(!click(&mut state, 0.6, "other", 20.0));
        assert!(!click(&mut state, 0.7, "other", 20.0));
    }
}
