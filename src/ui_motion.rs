//! Short paint transitions. Input, focus and document state change immediately.
use crate::Palette;
use eframe::egui::{self, Color32, Context, Id, Response, Ui};

pub(crate) fn default_enabled() -> bool {
    true
}

pub(crate) fn publish(ctx: &Context, enabled: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::new("ui_motion"), enabled));
}

pub(crate) fn enabled(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(Id::new("ui_motion")))
        .unwrap_or_else(default_enabled)
}

pub(crate) fn duration(ui: &Ui, seconds: f32) -> f32 {
    if enabled(ui.ctx()) {
        ui.style().animation_time.min(seconds)
    } else {
        0.
    }
}

pub(crate) fn hover(ui: &Ui, response: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(
        response.id.with("ui_hover"),
        response.hovered() || response.has_focus(),
        duration(ui, 0.09),
    )
}

// Keep the title, close button and dirty indicator at their real locations.
// On insert or reflow, ease the background edges inside the new slot. The
// position is relative to the strip; scrolling it never starts an animation.
#[derive(Clone, Copy)]
struct Slot {
    position: i32,
    moved: f64,
    direction: f32,
}

pub(crate) fn tab(
    ui: &Ui,
    response: &Response,
    active: bool,
    pal: &Palette,
    vertical: bool,
    position: f32,
) -> (egui::Rect, Color32) {
    let rect = response.rect;
    let (base, over) = if vertical {
        (pal.bg_panel, pal.bg_elevated)
    } else {
        (pal.bg_elevated, pal.bg_inset)
    };
    if !ui.is_rect_visible(rect) {
        return (rect, if active { pal.bg_window } else { base });
    }
    let duration = duration(ui, 0.12);
    let ctx = ui.ctx();
    let selected = ctx.animate_bool_with_time(response.id.with("selected"), active, duration);
    let fill = base
        .lerp_to_gamma(over, hover(ui, response))
        .lerp_to_gamma(pal.bg_window, selected);
    let now = ui.input(|i| i.time);
    let position = position.round() as i32;
    let slot = ctx.data_mut(|d| {
        let slot = d.get_temp_mut_or(
            response.id.with("slot"),
            Slot {
                position,
                moved: now,
                direction: 0.,
            },
        );
        if slot.position != position {
            slot.direction = (slot.position - position).signum() as f32;
            slot.position = position;
            slot.moved = now;
        }
        if duration <= 0. {
            slot.moved = f64::NEG_INFINITY;
        }
        *slot
    });
    let elapsed = (now - slot.moved) as f32;
    if elapsed >= duration || duration <= 0. {
        return (rect, fill);
    }
    ctx.request_repaint();
    let remaining = (1. - elapsed / duration).clamp(0., 1.).powi(2);
    let mut face = rect;
    let axis = usize::from(vertical);
    let inset = remaining * (rect.size()[axis] * 0.12).min(9.);
    if slot.direction >= 0. {
        face.min[axis] += inset;
    }
    if slot.direction <= 0. {
        face.max[axis] -= inset;
    }
    (face, fill)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Rect, vec2};

    #[test]
    fn tab_transition_keeps_hit_region_settles_and_can_be_disabled() {
        for vertical in [true, false] {
            let ctx = Context::default();
            let rect = Rect::from_min_size(egui::pos2(18., 20.), vec2(160., 30.));
            let frame = |time, active, position| {
                let mut painted = None;
                let output = ctx.run(
                    egui::RawInput {
                        time: Some(time),
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let response = ui.interact(rect, Id::new("tab"), egui::Sense::click());
                            painted =
                                Some(tab(ui, &response, active, &crate::DARK, vertical, position));
                        });
                    },
                );
                assert_eq!(ctx.read_response(Id::new("tab")).unwrap().rect, rect);
                let (face, fill) = painted.unwrap();
                assert!(rect.contains_rect(face));
                (
                    face,
                    fill,
                    output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
                )
            };
            assert_ne!(frame(0., false, 0.).0, rect);
            let (settled, base, _) = frame(0.20, false, 0.);
            assert_eq!(settled, rect);
            let (reflow, color, _) = frame(0.21, true, 1.);
            assert_ne!(reflow, rect);
            assert_ne!(color, base);
            assert_ne!(color, crate::DARK.bg_window);
            for i in 1..=15 {
                frame(0.21 + i as f64 / 60., true, 1.);
            }
            let (final_rect, selected, delay) = frame(0.5, true, 1.);
            assert_eq!(selected, crate::DARK.bg_window);
            assert_eq!(final_rect, rect);
            assert!(!delay.is_zero());
            publish(&ctx, false);
            let (snap, fill, _) = frame(0.51, false, 2.);
            assert_eq!(snap, rect);
            assert_eq!(fill, base);
        }
    }
}
