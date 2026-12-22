//! The tab stays registered in its strip. Only its paint moves to the overlay,
//! so the preview cannot steal clicks or get clipped by the scroll area.
use crate::{LiteTextApp, Palette, paint_tab_title, tab_close_button};
use eframe::egui::{self, Context, Id, Pos2, Rect, Vec2, pos2, vec2};

pub(crate) fn preview_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Tooltip, Id::new("dragged_tab"))
}

#[derive(Clone, Copy)]
pub(crate) struct Drag {
    pub(crate) id: u64,
    pub(crate) size: Vec2,
    grab: Vec2,
    desktop: bool,
}

impl Drag {
    pub(crate) fn rect(self, pos: Pos2) -> Rect {
        Rect::from_min_size(pos - self.grab, self.size)
    }
}

// An egui layer cannot draw outside its native surface. Switch as soon as
// any edge crosses the client area, even if the pointer is still inside.
fn desktop_preview(
    ctx: &Context,
    rect: Rect,
    desktop: bool,
) -> Option<(egui::ViewportBuilder, Rect)> {
    // Keep the same native surface during small back-and-forth motions at
    // the border. Return to the in-window layer once the tab is safely inside.
    let inset = if desktop { 12.0 } else { 0.0 };
    if ctx.screen_rect().shrink(inset).contains_rect(rect) || ctx.embed_viewports() {
        return None;
    }
    let origin = ctx.input(|i| i.viewport().inner_rect)?.min;
    // Glow shares the main window's pixel format. Only reserve shadow space
    // where we have requested an alpha surface for that format.
    let pad = if cfg!(target_os = "macos") { 10.0 } else { 0.0 };
    let bounds = rect.expand(pad);
    let builder = egui::ViewportBuilder::default()
        .with_position(origin + bounds.min.to_vec2())
        .with_inner_size(bounds.size())
        .with_decorations(false)
        .with_resizable(false)
        .with_active(false)
        .with_mouse_passthrough(true)
        .with_drag_and_drop(false)
        .with_taskbar(false)
        .with_window_type(egui::X11WindowType::Dnd)
        .with_always_on_top()
        .with_transparent(pad > 0.0);
    Some((builder, rect.translate(-bounds.min.to_vec2())))
}

pub(crate) fn placeholder(ui: &egui::Ui, rect: Rect, pal: &Palette) {
    ui.painter()
        .rect_filled(rect, 6.0, pal.accent.gamma_multiply(0.08));
    ui.painter().rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.4)),
        egui::StrokeKind::Inside,
    );
}

impl LiteTextApp {
    pub(crate) fn tab_widget_id(&self, id: u64) -> Id {
        if self.vertical_tabs {
            Id::new(("vertical_tab", id))
        } else if self.multiline_tabs {
            Id::new(("multiline_tab", id))
        } else {
            Id::new("file_tab").with(id)
        }
    }

    // Read egui's hit test before laying out any of the tabs. The first drag
    // frame can already be several tabs away from the original press.
    pub(crate) fn update_tab_drag(&mut self, ctx: &Context, pal: &Palette) {
        if self.tab_drag.is_none() {
            let Some(widget) = ctx.drag_started_id() else {
                return;
            };
            let Some(file) = self
                .files
                .iter()
                .find(|f| !f.pinned && self.tab_widget_id(f.id) == widget)
            else {
                return;
            };
            let Some(response) = ctx.read_response(widget) else {
                return;
            };
            let Some(origin) = ctx.input(|i| {
                i.pointer
                    .press_origin()
                    .filter(|_| i.pointer.primary_down())
            }) else {
                return;
            };
            self.tab_drag = Some(Drag {
                id: file.id,
                size: response.rect.size(),
                grab: origin - response.rect.min,
                desktop: false,
            });
        }
        let drag = self.tab_drag.unwrap();
        let widget = self.tab_widget_id(drag.id);
        let (cancel, released, pointer) = ctx.input(|i| {
            (
                !i.focused || i.key_pressed(egui::Key::Escape),
                i.pointer.primary_released(),
                i.events
                    .iter()
                    .find_map(|event| match event {
                        egui::Event::PointerButton {
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            pos,
                            ..
                        } => Some(*pos),
                        _ => None,
                    })
                    .or_else(|| i.pointer.interact_pos()),
            )
        });
        let captured = if released {
            ctx.drag_stopped_id()
        } else {
            ctx.dragged_id()
        };
        if cancel
            || self.shortcuts_blocked()
            || captured != Some(widget)
            || pointer.is_none()
            || !self.files.iter().any(|f| f.id == drag.id && !f.pinned)
        {
            self.tab_drag = None;
            if ctx.dragged_id() == Some(widget) {
                ctx.stop_dragging();
            }
            ctx.request_repaint();
            return;
        }
        let pos = pointer.unwrap();
        if released && !ctx.screen_rect().contains(pos) {
            self.tab_drag = None;
            self.drop_tab_outside(ctx, drag.id, pos);
            ctx.request_repaint();
        } else if !released {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            let rect = drag.rect(pos);
            let preview = desktop_preview(ctx, rect, drag.desktop);
            self.tab_drag = Some(Drag {
                desktop: preview.is_some(),
                ..drag
            });
            if let Some((builder, local)) = preview {
                let _timing = crate::timing::phase(if drag.desktop {
                    "tab.preview_move"
                } else {
                    "tab.preview_open"
                });
                ctx.show_viewport_immediate(
                    egui::ViewportId::from_hash_of("tab_drag_preview"),
                    builder,
                    |ctx, class| {
                        if class == egui::ViewportClass::Embedded {
                            self.paint_dragged_tab(ctx, pal, drag.id, rect);
                        } else {
                            if !cfg!(target_os = "macos") {
                                ctx.layer_painter(egui::LayerId::background()).rect_filled(
                                    ctx.screen_rect(),
                                    0.0,
                                    pal.bg_elevated,
                                );
                            }
                            self.paint_dragged_tab(ctx, pal, drag.id, local);
                        }
                    },
                );
            } else {
                self.paint_dragged_tab(ctx, pal, drag.id, rect);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    pub(crate) fn finish_tab_drag(&mut self, ctx: &Context) {
        if self.tab_drag.is_some() && ctx.input(|i| i.pointer.primary_released()) {
            self.tab_drag = None;
            // Render the final order immediately, without a frame showing only the gap.
            ctx.request_discard("tab drag ended");
            ctx.request_repaint();
        }
    }

    pub(crate) fn paint_dragged_tab(&self, ctx: &Context, pal: &Palette, id: u64, rect: Rect) {
        let Some(file) = self.files.iter().find(|f| f.id == id) else {
            return;
        };
        let painter = ctx.layer_painter(preview_layer());
        let shadow = egui::epaint::Shadow {
            offset: [0, 3],
            blur: 10,
            spread: 0,
            color: egui::Color32::from_black_alpha(if pal.dark { 88 } else { 44 }),
        };
        painter.add(shadow.as_shape(rect, 6.0));
        painter.rect_filled(rect, 6.0, pal.bg_elevated);
        if file.has_unsaved_changes() {
            painter.rect_filled(rect.shrink(1.0), 6.0, pal.accent.gamma_multiply(0.15));
        }
        painter.rect_stroke(
            rect,
            6.0,
            egui::Stroke::new(1.2_f32, pal.accent),
            egui::StrokeKind::Inside,
        );
        let mut title = rect;
        if self.vertical_tabs || self.multiline_tabs {
            title = title.shrink2(vec2(6.0, 0.0));
        }
        if let Some(split) = &file.editor_state.split {
            let hit = Rect::from_center_size(
                pos2(title.left() + 12.0, rect.center().y),
                Vec2::splat(20.0),
            );
            split.paint_icon(&painter, hit, pal);
            title.min.x += 22.0;
        }
        if self.tab_close_mode.allows_button() {
            let hit = Rect::from_center_size(
                pos2(rect.right() - 13.0, rect.center().y),
                Vec2::splat(20.0),
            );
            tab_close_button::paint(&painter, hit, pal, false);
            title.max.x = rect.right()
                - if self.vertical_tabs {
                    26.0
                } else if self.multiline_tabs {
                    24.0
                } else {
                    23.0
                };
        }
        paint_tab_title(&painter, rect, title, &self.tab_title(id), pal.text_main);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DARK;
    use egui::{Event, PointerButton};

    fn draw(ctx: &Context, app: &mut LiteTextApp, events: Vec<Event>) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(940.0, 660.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                app.top_bar(ctx, &DARK);
                app.vertical_tab_panel(ctx, &DARK);
                egui::CentralPanel::default().show(ctx, |_| {});
            },
        )
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn preview_keeps_press_offset_across_editor_and_reorders_only_on_drop() {
        for layout in 0..3 {
            let ctx = Context::default();
            crate::setup_fonts(&ctx);
            let mut app = LiteTextApp {
                vertical_tabs: layout == 1,
                multiline_tabs: layout == 2,
                ..Default::default()
            };
            for _ in 0..if layout == 2 { 12 } else { 4 } {
                app.new_document();
            }
            let mut order: Vec<_> = app.files.iter().map(|f| f.id).collect();
            let active = app.active_id;
            app.toggle_pin(order[0]);
            let id = order[1];
            app.files[1].name = "drag.txt".into();
            app.files[1].set_split(&ctx, Some(crate::split::Direction::Rows));
            for _ in 0..3 {
                draw(&ctx, &mut app, vec![]);
            }
            let rect = |id| ctx.read_response(app.tab_widget_id(id)).unwrap().rect;
            let source = rect(id);
            let last = rect(*order.last().unwrap());
            if layout == 2 {
                assert!(last.top() > source.bottom());
            }
            let grab = vec2(42.0, 9.0);
            let from = source.min + grab;
            let to = last.center() + vec2(9.0, 5.0);
            draw(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(from), button(from, true)],
            );
            for pos in [pos2(460.0, 310.0), pos2(701.0, 425.0), to] {
                let output = draw(&ctx, &mut app, vec![Event::PointerMoved(pos)]);
                let expected = Rect::from_min_size(pos - grab, source.size());
                let mut labels = output.shapes.iter().filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == "drag.txt" => Some(t.pos),
                    _ => None,
                });
                assert!(
                    labels.next().is_some_and(|p| expected.contains(p)),
                    "layout={layout} at {pos:?}"
                );
                assert!(labels.next().is_none(), "duplicated original tab");
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                    egui::Shape::Rect(r) if r.rect == expected && r.fill == DARK.bg_elevated
                        && shape.clip_rect.contains_rect(expected))));
                assert_eq!(
                    output.platform_output.cursor_icon,
                    egui::CursorIcon::Grabbing
                );
                assert!(app.files.iter().map(|f| f.id).eq(order.iter().copied()));
            }
            draw(&ctx, &mut app, vec![button(to, false)]);
            order.remove(1);
            order.push(id);
            assert!(app.files.iter().map(|f| f.id).eq(order), "layout={layout}");
            assert_eq!(app.active_id, active);
            assert!(app.files.last().unwrap().editor_state.split.is_some());
            assert!(app.tab_drag.is_none());
        }
    }

    #[test]
    fn preview_crosses_each_edge_without_clipping_or_losing_the_grab() {
        let ctx = Context::default();
        ctx.set_embed_viewports(false);
        let origin = pos2(-1040.0, 72.0);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(940.0, 660.0));
        // Render the child into a headless surface, checking both its actual
        // shapes and their placement relative to the original window.
        let painted = std::rc::Rc::new(std::cell::Cell::new(None));
        let result = painted.clone();
        Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
            let builder = viewport.builder;
            assert_eq!(builder.active, Some(false));
            assert_eq!(builder.mouse_passthrough, Some(true));
            assert_eq!(builder.decorations, Some(false));
            let bounds = Rect::from_min_size(Pos2::ZERO, builder.inner_size.unwrap());
            let mut input = egui::RawInput {
                viewport_id: viewport.ids.this,
                screen_rect: Some(bounds),
                ..Default::default()
            };
            input.viewports.entry(viewport.ids.this).or_default();
            let output = ctx.run(input, |ctx| (viewport.viewport_ui_cb)(ctx));
            let tab = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Rect(r)
                        if r.fill == DARK.bg_elevated && r.corner_radius.nw > 0 =>
                    {
                        assert!(bounds.contains_rect(r.rect) && s.clip_rect.contains_rect(r.rect));
                        Some(r.rect.translate(builder.position.unwrap().to_vec2()))
                    }
                    _ => None,
                })
                .unwrap();
            result.set(Some(tab));
        });
        let mut app = LiteTextApp {
            vertical_tabs: false,
            multiline_tabs: false,
            ..Default::default()
        };
        app.new_document();
        let widget = app.tab_widget_id(app.active_id.unwrap());
        let mut frame = |events| {
            let mut raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .inner_rect = Some(screen.translate(origin.to_vec2()));
            ctx.run(raw, |ctx| app.top_bar(ctx, &DARK))
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        let source = ctx.read_response(widget).unwrap().rect;
        let grab = vec2(31.0, 9.0);
        let start = source.min + grab;
        frame(vec![Event::PointerMoved(start), button(start, true)]);
        let near = pos2(grab.x + 3.0, 155.0);
        assert_eq!(
            frame(vec![Event::PointerMoved(near)]).viewport_output.len(),
            1
        );
        for p in [
            pos2(2.0, 155.0),
            near, // moving just back inside must not destroy and rebuild the surface
            pos2(2.0, 155.0),
            pos2(500.0, 2.0),
            pos2(940.0, 120.0),
            pos2(530.0, 659.0),
            pos2(-310.0, 170.0),
        ] {
            let output = frame(vec![Event::PointerMoved(p)]);
            assert_eq!(output.viewport_output.len(), 2);
            assert_eq!(
                painted.take(),
                Some(Rect::from_min_size(
                    origin + p.to_vec2() - grab,
                    source.size()
                ))
            );
        }
        let inside = pos2(400.0, 320.0);
        assert_eq!(
            frame(vec![Event::PointerMoved(inside)])
                .viewport_output
                .len(),
            1
        );
        let outside = pos2(980.0, 250.0);
        assert_eq!(
            frame(vec![Event::PointerMoved(outside)])
                .viewport_output
                .len(),
            2
        );
        assert_eq!(frame(vec![button(outside, false)]).viewport_output.len(), 1);
        assert_eq!(
            app.tab_transfer.outside,
            Some((app.active_id.unwrap(), outside))
        );
    }

    #[test]
    fn window_exit_needs_release_and_can_return_or_cancel() {
        for layout in 0..3 {
            for end in ["outside", "return", "escape", "fast"] {
                let ctx = Context::default();
                let mut app = LiteTextApp {
                    vertical_tabs: layout == 1,
                    multiline_tabs: layout == 2,
                    ..Default::default()
                };
                app.new_document();
                let id = app.active_id.unwrap();
                for _ in 0..3 {
                    draw(&ctx, &mut app, vec![]);
                }
                let start = ctx
                    .read_response(app.tab_widget_id(id))
                    .unwrap()
                    .rect
                    .center();
                let outside = pos2(-120.0, 180.0);
                draw(
                    &ctx,
                    &mut app,
                    vec![Event::PointerMoved(start), button(start, true)],
                );
                if end == "fast" {
                    let mut raw = egui::RawInput {
                        events: vec![Event::PointerGone, button(outside, false)],
                        ..Default::default()
                    };
                    let release =
                        crate::tab_transfer::defer_fast_release(&mut raw, ctx.screen_rect())
                            .unwrap();
                    draw(&ctx, &mut app, raw.events);
                    draw(&ctx, &mut app, vec![release, Event::PointerMoved(start)]);
                    assert_eq!(app.tab_transfer.outside, Some((id, outside)));
                    continue;
                }
                draw(&ctx, &mut app, vec![Event::PointerMoved(outside)]);
                assert!(app.tab_drag.is_some());
                assert!(app.tab_transfer.outside.is_none());
                let mut raw = egui::RawInput::default();
                raw.events.push(Event::PointerGone);
                crate::tab_transfer::repair_input(&mut raw, outside, true);
                draw(&ctx, &mut app, raw.events);
                assert!(app.tab_drag.is_some());
                if end == "escape" {
                    draw(
                        &ctx,
                        &mut app,
                        vec![Event::Key {
                            key: egui::Key::Escape,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Default::default(),
                        }],
                    );
                }
                let mut raw = egui::RawInput::default();
                let pos = if end == "return" { start } else { outside };
                crate::tab_transfer::repair_input(&mut raw, pos, false);
                draw(&ctx, &mut app, raw.events);
                assert_eq!(
                    app.tab_transfer.outside,
                    (end == "outside").then_some((id, outside))
                );
                assert!(app.tab_drag.is_none());
                assert_eq!(app.active_id, Some(id));
            }
        }
    }

    #[test]
    fn escape_and_drop_outside_the_strip_restore_original_order() {
        for escape in [false, true] {
            let ctx = Context::default();
            let mut app = LiteTextApp {
                vertical_tabs: false,
                multiline_tabs: false,
                ..Default::default()
            };
            app.new_document();
            app.new_document();
            let first = app.files[0].id;
            for _ in 0..3 {
                draw(&ctx, &mut app, vec![]);
            }
            let from = ctx
                .read_response(app.tab_widget_id(first))
                .unwrap()
                .rect
                .center();
            let to = from + vec2(165.0, if escape { 0.0 } else { 230.0 });
            draw(
                &ctx,
                &mut app,
                vec![Event::PointerMoved(from), button(from, true)],
            );
            draw(&ctx, &mut app, vec![Event::PointerMoved(to)]);
            assert!(app.tab_drag.is_some());
            if escape {
                draw(
                    &ctx,
                    &mut app,
                    vec![Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                );
                assert!(app.tab_drag.is_none());
            }
            draw(&ctx, &mut app, vec![button(to, false)]);
            assert_eq!(app.files[0].id, first);
            assert!(app.tab_drag.is_none());
        }
    }
}
