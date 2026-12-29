//! Optional paint-only motion for document carets. Keep TextEdit's selection,
//! blink clock, clipping, scroll targets and native IME geometry intact.
use crate::Palette;
use eframe::egui::{self, Context, Event, Id, ImeEvent, Key, Pos2, Ui, text_edit::TextEditOutput};
use std::sync::Arc;

#[cfg(test)]
pub(crate) mod tests;

const GLIDE: f64 = 0.080;
// An empty preedit can precede the actual commit by a repaint. Give it
// two 60 Hz frames before animating a cancellation. Only the
// painted line waits; egui has already applied the edit and IME anchor.
const CLEAR_GRACE: f64 = 2.0 / 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Feel {
    // Keep the original on-disk name readable by earlier builds.
    #[serde(rename = "Default", alias = "Classic")]
    Classic,
    #[default]
    Smooth,
}

// CSS `ease`: find the parameter for the elapsed x coordinate of
// cubic-bezier(.25, .1, .25, 1), then evaluate its y coordinate.
fn ease(progress: f32) -> f32 {
    if progress <= 0.0 || progress >= 1.0 {
        return progress.clamp(0.0, 1.0);
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let t = (low + high) * 0.5;
        if t * (0.75 + t * (t - 0.75)) < progress {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) * 0.5;
    t * (0.3 + t * (2.4 - 1.7 * t))
}

#[derive(Clone, Copy)]
struct Caret {
    owner: Id,
    pass: u64,
    origin: Pos2,
    scale: f32,
    height: f32,
    font: u64,
    // egui uses a forward selection for marked text. Only carry this exact
    // range across repaints; mouse and keyboard selections never glide.
    preedit: Option<egui::text::CCursorRange>,
    from: Pos2,
    target: Pos2,
    started: f64,
}

impl Caret {
    fn position(self, now: f64) -> Pos2 {
        self.from
            .lerp(self.target, ease(((now - self.started) / GLIDE) as f32))
    }

    fn follows(self, previous: Self) -> bool {
        // A phrase can shrink by much more than six line heights on conversion.
        let same_line_ime = self.target.y == previous.target.y
            && (previous.preedit.is_some() || self.preedit.is_some());
        self.owner == previous.owner
            && self.pass == previous.pass + 1
            && self.scale == previous.scale
            && self.font == previous.font
            && self.height == previous.height
            && self.origin == previous.origin
            && (self.target.y - previous.target.y).abs() <= self.height
            && (same_line_ime || (self.target.x - previous.target.x).abs() <= self.height * 6.0)
    }

    fn retarget(&mut self, previous: Self, input: &Input, changed: bool) {
        if previous.preedit.is_some() && self.preedit.is_none() && input.ime.is_none() {
            return; // A selection collapsed outside the IME.
        }
        if self.target == previous.target {
            // A commit can confirm a candidate already shown in preedit.
            // Keep its in-flight glide, including the original end time.
            self.from = previous.from;
            self.started = previous.started;
        } else if input.step || changed || input.ime == Some(ImeChange::Clear) {
            self.from = previous.position(self.started);
            if previous.preedit.is_some() && input.ime == Some(ImeChange::Clear) {
                self.started += CLEAR_GRACE;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImeChange {
    Mark,
    Clear,
    Commit,
}

// Read the original events: the editor turns Enter into an indented paste
// and consumes delimiters when it inserts the matching bracket itself.
#[derive(Default)]
struct Input {
    snap: bool,
    step: bool,
    ime: Option<ImeChange>,
}

impl Input {
    fn read(input: &egui::InputState) -> Self {
        let mut intent = Self::default();
        for event in &input.raw.events {
            match event {
                Event::Text(_) => intent.step = true,
                Event::Key {
                    modifiers,
                    pressed: true,
                    ..
                } if modifiers.command => intent.snap = true,
                Event::Key {
                    key:
                        Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::Backspace,
                    pressed: true,
                    ..
                } => intent.step = true,
                Event::Paste(_)
                | Event::Cut
                | Event::PointerButton { .. }
                | Event::MouseWheel { .. }
                | Event::Zoom(_) => intent.snap = true,
                // Only the final update is visible. egui-winit may send
                // Disabled both before and after Commit; neither moves text.
                Event::Ime(ImeEvent::Preedit(value)) => {
                    intent.ime = Some(if value.is_empty() {
                        ImeChange::Clear
                    } else {
                        ImeChange::Mark
                    });
                }
                Event::Ime(ImeEvent::Commit(_)) => intent.ime = Some(ImeChange::Commit),
                Event::Ime(ImeEvent::Disabled) if intent.ime.is_none() => {
                    intent.ime = Some(ImeChange::Clear)
                }
                _ => {}
            }
        }
        intent.snap |= input.pointer.any_down();
        intent
    }
}

/// egui 0.31 subtracts one predicted frame from every delayed repaint. With
/// an idle caret that wakes the editor just before each blink, followed by a
/// second immediate redraw. Use the actual deadline only during idle TextEdit
/// painting. Keep the original clock, intervals and all interactive timing.
pub(crate) fn paint_edit(ui: &mut Ui, edit: egui::TextEdit<'_>) -> TextEditOutput {
    let idle = ui.input(|i| {
        i.focused
            && i.events.is_empty()
            && !i.pointer.any_down()
            && i.smooth_scroll_delta == egui::Vec2::ZERO
    });
    if !idle {
        return edit.show(ui);
    }
    let dt = ui.input_mut(|i| std::mem::take(&mut i.predicted_dt));
    let output = edit.show(ui);
    ui.input_mut(|i| i.predicted_dt = dt);
    output
}

/// Inline editors may be inside a frame or a scroll area. Finish the caret
/// before the enclosing widget has a chance to paint anything else.
pub(crate) fn show(ui: &mut Ui, edit: egui::TextEdit<'_>) -> TextEditOutput {
    let output = paint_edit(ui, edit);
    follow(ui, &output);
    output
}

/// Call immediately after TextEdit paints. Only one editor can have focus,
/// so one small transient state per context suffices, even for split panes.
pub(crate) fn follow(ui: &Ui, output: &TextEditOutput) {
    let ctx = ui.ctx();
    if !ui.is_enabled()
        || !output.response.has_focus()
        || ctx
            .data(|d| d.get_temp::<Feel>(Id::new("typing_feel")))
            .unwrap_or_default()
            == Feel::Classic
    {
        return;
    }
    let Some(range) = output.cursor_range else {
        return;
    };
    // TextEdit already measured the true insertion point, including wrapped
    // line affinity and single-line scrolling. Reuse it without scanning text.
    let Some(anchor) = ui.output(|o| o.ime.map(|ime| ime.cursor_rect)) else {
        return;
    };
    let layer = output.response.layer_id;
    let rect = ctx.layer_transform_from_global(layer).unwrap_or_default() * anchor;
    let target = rect.center_top();
    let clip = ui.clip_rect().intersect(output.text_clip_rect.expand(1.0));
    if !rect.is_finite() || !rect.is_positive() || !clip.intersects(rect) {
        return;
    }
    let (now, input) = ui.input(|i| (i.time, Input::read(i)));
    let mut caret = Caret {
        owner: output.response.id,
        pass: ctx.cumulative_pass_nr(),
        origin: output.galley_pos,
        scale: ctx.pixels_per_point(),
        height: rect.height(),
        font: crate::fonts::workspace_revision(ctx),
        preedit: (!range.is_empty()).then(|| range.as_ccursor_range()),
        from: target,
        target,
        started: now,
    };
    let snap = input.snap || output.response.gained_focus();
    ctx.data_mut(|data| {
        let key = Id::new("workspace_caret_motion");
        let previous = data
            .get_temp::<Caret>(key)
            .filter(|&p| !snap && caret.follows(p));
        if let Some(selection) = caret.preedit {
            let marked = match input.ime {
                Some(ImeChange::Mark) => output.response.changed() && !snap,
                None | Some(ImeChange::Clear) => {
                    previous.and_then(|p| p.preedit) == Some(selection)
                }
                _ => false,
            };
            if !marked {
                data.remove::<Caret>(key);
                return;
            }
        }
        if let Some(previous) = previous {
            caret.retarget(previous, &input, output.response.changed());
        }
        data.insert_temp(key, caret);
    });
    if input.ime == Some(ImeChange::Commit) {
        // Recheck the final layout even when confirmation didn't move the caret.
        ctx.request_repaint();
    }
    if caret.from == target || now - caret.started >= GLIDE {
        return;
    }
    let shift = caret.position(now) - target;
    // In egui 0.31 the last shape of a focused editable TextEdit is its
    // vertical caret when lit. Leave the original untouched on a mismatch.
    let moved = ctx.graphics_mut(|graphics| {
        let Some(list) = graphics.get_mut(layer) else {
            return false;
        };
        let Some(last) = list.next_idx().0.checked_sub(1) else {
            return false;
        };
        let mut moved = false;
        list.mutate_shape(egui::layers::ShapeIdx(last), |shape| {
            if let egui::Shape::LineSegment { points, .. } = &mut shape.shape
                && points[0].distance(target) < 0.01
                && points[1].distance(rect.center_bottom()) < 0.01
                && shape.clip_rect.intersects(rect.translate(shift))
            {
                points[0] += shift;
                points[1] += shift;
                moved = true;
            }
        });
        moved
    });
    if moved {
        ctx.request_repaint();
    }
}

pub(crate) fn start_preview(ctx: &Context) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(Id::new("typing_preview_start"), now));
    ctx.request_repaint();
}

impl Feel {
    pub(crate) fn publish(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(Id::new("typing_feel"), self));
    }

    pub(crate) fn picker(&mut self, ui: &mut Ui, zh: bool, pal: &Palette) {
        crate::settings_row(ui, |ui| {
            ui.label(
                egui::RichText::new(if zh {
                    "文字输入手感"
                } else {
                    "Typing feel"
                })
                .size(13.0),
            )
            .on_hover_text(if zh {
                "丝滑：文字立即上屏，光标平滑跟随。"
            } else {
                "Smooth: text appears immediately and the caret glides into place."
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let options = vec![
                    (
                        if zh { "经典" } else { "Classic" }.to_owned(),
                        Self::Classic,
                    ),
                    (if zh { "丝滑" } else { "Smooth" }.to_owned(), Self::Smooth),
                ];
                let selected = options[usize::from(*self == Self::Smooth)].0.clone();
                if let Some(value) = crate::dropdown(
                    ui,
                    pal,
                    Id::new("settings_typing_feel"),
                    selected,
                    options,
                    crate::SETTINGS_SELECT_WIDTH,
                ) {
                    *self = value;
                    self.publish(ui.ctx());
                    start_preview(ui.ctx());
                }
            });
        });
    }

    /// Play the first sample line once. Its full layout and the second line
    /// stay fixed so neither the font list nor the settings controls move.
    pub(crate) fn preview(
        self,
        painter: &egui::Painter,
        origin: Pos2,
        galley: Arc<egui::Galley>,
        pal: &Palette,
    ) {
        let ctx = painter.ctx();
        let elapsed = ctx
            .data(|d| d.get_temp::<f64>(Id::new("typing_preview_start")))
            .map(|start| ctx.input(|i| i.time) - start);
        let Some(time) = elapsed.filter(|t| (0.0..3.0).contains(t)) else {
            painter.galley(origin, galley, pal.text_main);
            return;
        };
        let row = &galley.rows[0];
        let count = row.glyphs.len();
        let step = 2.0 / count.max(1) as f64;
        let shown = ((time / step) as usize + 1).min(count);
        let at = row.x_offset(shown);
        let before = row.x_offset(shown.saturating_sub(1));
        let phase = (time - step * shown.saturating_sub(1) as f64) / GLIDE;
        let x = match self {
            Self::Classic => at,
            Self::Smooth => egui::lerp(before..=at, ease(phase as f32)),
        };
        let mut first = painter.clip_rect();
        first.max.y = origin.y + row.rect.bottom();
        first.max.x = origin.x + at;
        let mut rest = painter.clip_rect();
        rest.min.y = first.bottom();
        painter
            .with_clip_rect(first)
            .galley(origin, galley.clone(), pal.text_main);
        painter
            .with_clip_rect(rest)
            .galley(origin, galley.clone(), pal.text_main);
        if time < 2.5 {
            painter.vline(
                origin.x + x,
                origin.y + row.rect.top()..=origin.y + row.rect.bottom(),
                egui::Stroke::new(2.0_f32, pal.accent),
            );
        }
        if self == Self::Smooth && phase < 1.0 {
            ctx.request_repaint();
        } else {
            let next = if shown < count {
                step * shown as f64
            } else if time < 2.5 {
                2.5
            } else {
                3.0
            };
            ctx.request_repaint_after_secs((next - time).max(0.0) as f32);
        }
    }
}
