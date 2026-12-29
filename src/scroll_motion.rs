//! Wheel motion belongs to one document viewport. Let egui handle hit testing
//! and nested scroll areas, but feed it the document delta just once, after
//! its global wheel filter (which also smooths large trackpad movements).
use eframe::egui::{self, Context, Event, Id, MouseWheelUnit, Ui, Vec2};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Feel {
    Classic,
    #[default]
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) feel: Feel,
    pub(crate) speed: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            feel: Feel::Smooth,
            speed: 100,
        }
    }
}

impl Settings {
    pub(crate) fn normalized(mut self) -> Self {
        self.speed = self.speed.clamp(50, 200);
        self
    }
}

#[derive(Clone, Copy)]
struct Region {
    id: Id,
    layer: egui::LayerId,
    bounds: egui::Rect,
}

#[derive(Default, Clone)]
struct Routing {
    pass: u64,
    regions: Vec<Region>,
    owner: Option<Id>,
    motion: Motion,
    delivery: Option<Delivery>,
}

#[derive(Clone, Copy)]
struct Delivery {
    pass: u64,
    raw: Vec2,
    delta: Vec2,
}

fn key() -> Id {
    Id::new("document_wheel_motion")
}

// A time-based decay keeps the same distance and duration on 60/120 Hz
// displays. A small immediate step also handles the first frame after idle.
#[derive(Default, Clone, Copy)]
struct Motion {
    remaining: Vec2,
    last: f64,
    deadline: f64,
}

impl Motion {
    fn step(&mut self, now: f64, steps: Vec2) -> Vec2 {
        let dt = (now - self.last).max(0.0);
        self.last = now;
        let mut delta = Vec2::ZERO;
        for axis in 0..2 {
            let new = steps[axis];
            let pending = &mut self.remaining[axis];
            if new * *pending < 0.0 {
                *pending = 0.0;
            }
            let old = *pending;
            if now >= self.deadline {
                *pending = 0.0;
            } else {
                *pending *= (-dt / 0.038).exp() as f32;
            }
            *pending += new * 0.80;
            if pending.abs() < 0.1 {
                *pending = 0.0;
            }
            delta[axis] = old + new - *pending;
        }
        if steps != Vec2::ZERO {
            self.deadline = now + 0.150;
        }
        delta
    }
}

impl Settings {
    /// Called before egui's begin_pass. Only intercept wheel events over a
    /// document from the last completed pass. Leave popups, lists, settings,
    /// zoom gestures and auxiliary native viewports with their usual input.
    pub(crate) fn input(self, ctx: &Context, raw: &mut egui::RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        // No filtering or event-list rewrites on ordinary typing/idle frames.
        if !raw
            .events
            .iter()
            .any(|event| matches!(event, Event::MouseWheel { .. }))
            && !ctx.data_mut(|d| {
                let state = d.get_temp_mut_or_default::<Routing>(key());
                state.motion.remaining != Vec2::ZERO
            })
        {
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        let mut state =
            ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Routing>(key())));
        state.delivery = None;
        let mut pointer = ctx.pointer_hover_pos();
        let mut interrupted = !raw.focused || ctx.input(|i| i.pointer.any_down());
        for event in &raw.events {
            match event {
                Event::PointerMoved(pos) => pointer = Some(*pos),
                Event::PointerGone => pointer = None,
                Event::PointerButton { .. }
                | Event::Key { pressed: true, .. }
                | Event::Cut
                | Event::Paste(_)
                | Event::Text(_)
                | Event::Ime(_)
                | Event::Zoom(_)
                | Event::WindowFocused(false) => interrupted = true,
                Event::MouseWheel { modifiers, .. }
                    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd =>
                {
                    interrupted = true
                }
                _ => {}
            }
        }
        let target = pointer
            .filter(|_| state.pass + 1 == pass && !ctx.memory(|m| m.any_popup_open()))
            .and_then(|pos| {
                let layer = ctx.layer_id_at(pos)?;
                state
                    .regions
                    .iter()
                    .find(|r| r.layer == layer && r.bounds.contains(pos))
                    .map(|r| r.id)
            });
        if target != state.owner || interrupted || self.feel == Feel::Classic {
            state.motion = Motion::default();
        }
        state.owner = target;
        if target.is_some() && raw.focused {
            let scale = self.speed as f32 / 100.;
            let line = ctx.options(|o| o.line_scroll_speed);
            let page = raw
                .screen_rect
                .unwrap_or_else(|| ctx.screen_rect())
                .height();
            let mut steps = Vec2::ZERO;
            let mut precise = Vec2::ZERO;
            raw.events.retain_mut(|event| {
                let Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                } = event
                else {
                    return true;
                };
                if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                    return true;
                }
                *delta *= scale;
                if self.feel == Feel::Classic {
                    return true;
                }
                let delta = if modifiers.shift {
                    egui::vec2(delta.x + delta.y, 0.)
                } else {
                    *delta
                };
                match unit {
                    MouseWheelUnit::Point => precise += delta,
                    MouseWheelUnit::Line => steps += delta * line,
                    MouseWheelUnit::Page => steps += delta * page,
                }
                false
            });
            if self.feel == Feel::Smooth {
                let now = raw
                    .time
                    .unwrap_or_else(|| ctx.input(|i| i.time + raw.predicted_dt as f64));
                let delta = if interrupted || precise != Vec2::ZERO {
                    state.motion = Motion::default();
                    precise + steps
                } else {
                    state.motion.step(now, steps)
                };
                state.delivery = Some(Delivery {
                    pass,
                    raw: precise + steps,
                    delta,
                });
            }
        }
        ctx.data_mut(|d| *d.get_temp_mut_or_default::<Routing>(key()) = state);
    }
}

/// Scope the delta to this ScrollArea so a pane change, an extra layout pass
/// or a jump cannot pass the tail of a gesture to a different document.
pub(crate) fn begin(ui: &Ui, salt: impl std::hash::Hash, jump: bool) {
    let ctx = ui.ctx();
    let region = Region {
        id: ui.make_persistent_id(Id::new(salt)),
        bounds: ui.available_rect_before_wrap().intersect(ui.clip_rect()),
        layer: ui.layer_id(),
    };
    let pass = ctx.cumulative_pass_nr();
    let hovered = ui.is_enabled() && ui.rect_contains_pointer(region.bounds);
    let delivery = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Routing>(key());
        if state.pass != pass {
            state.regions.clear();
            state.pass = pass;
        }
        if ui.is_enabled() {
            state.regions.push(region);
        }
        if state.owner != Some(region.id) {
            return None;
        }
        if !hovered || jump {
            state.motion = Motion::default();
            state.delivery = None;
        }
        state.delivery.filter(|delivery| delivery.pass == pass)
    });
    if let Some(Delivery { raw, delta, .. }) = delivery {
        ctx.input_mut(|i| {
            i.raw_scroll_delta = raw;
            i.smooth_scroll_delta = delta;
        });
    }
}

pub(crate) fn finish<R>(ui: &Ui, output: &egui::scroll_area::ScrollAreaOutput<R>) {
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    let delivered = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Routing>(key());
        if state.owner != Some(output.id) {
            return None;
        }
        let delivery = state.delivery.take().filter(|v| v.pass == pass)?;
        let max = output.content_size - output.inner_rect.size();
        for axis in 0..2 {
            let tail = &mut state.motion.remaining[axis];
            let offset = output.state.offset[axis];
            if (*tail > 0. && offset <= 0.) || (*tail < 0. && offset >= max[axis]) {
                *tail = 0.;
            }
        }
        Some(delivery.delta != Vec2::ZERO || state.motion.remaining != Vec2::ZERO)
    });
    if let Some(repaint) = delivered {
        ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        // ScrollArea consumes the delta after laying out its contents. Paint
        // the final position once even when that step exhausts the tail.
        if repaint {
            ctx.request_repaint();
        }
    }
}
