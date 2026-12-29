use super::*;

const FILE_ID: u64 = 719;

fn draw(ctx: &egui::Context, text: &mut String, state: &mut EditorState, split: bool) -> f32 {
    let mut row = 0.0;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    row = crate::typography::Spacing::current(ctx)
                        .metrics(ui, &state.font())
                        .height;
                    if split {
                        show_synced(
                            ui,
                            text,
                            state,
                            FILE_ID,
                            &crate::DARK,
                            false,
                            crate::i18n::tr(crate::i18n::Lang::En),
                            &[],
                            &[],
                            None,
                        );
                    } else {
                        show_impl(
                            ui,
                            text,
                            state,
                            FILE_ID,
                            &crate::DARK,
                            false,
                            crate::i18n::tr(crate::i18n::Lang::En),
                            None,
                            None,
                        );
                    }
                });
        },
    );
    row
}

fn geometry(ctx: &egui::Context) -> (egui::Id, egui::Vec2, egui::Rect, egui::Vec2) {
    let (id, offset, viewport) = ctx
        .data(|d| {
            d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                "editor_scroll_geometry",
                FILE_ID,
            )))
        })
        .unwrap();
    let (_, content) = ctx
        .data(|d| {
            d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new((
                "editor_content_geometry",
                FILE_ID,
            )))
        })
        .unwrap();
    (id, offset, viewport, content)
}

// egui's debug overlay can paint a one-pixel stroke just INSIDE the viewport.
// The scrollbar gap stays clean in that case, even while the line is visible.
#[cfg(debug_assertions)]
#[test]
fn fractional_scroll_does_not_paint_alignment_lines_on_the_viewport_edges() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.0);
        crate::apply_style(&ctx, &crate::DARK);
        ctx.style_mut(|s| s.debug.show_unaligned = true);
        let mut text = format!("{}\n", "abcdef".repeat(32)).repeat(100);
        let mut state = EditorState::default();
        state.large.active = large;
        let mut render = |frame| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(794.5, 522.5),
                    )),
                    time: Some(frame as f64 / 60.0),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            show(
                                ui,
                                &mut text,
                                &mut state,
                                FILE_ID,
                                &crate::DARK,
                                false,
                                crate::tr(crate::Lang::En),
                            );
                        });
                },
            )
        };
        for frame in 0..10 {
            render(frame);
        }
        let (id, _, viewport, content) = geometry(&ctx);
        let limit = content - viewport.size();
        assert!(limit.x > 100.0 && limit.y > 100.0);
        // Reproduce the last fraction of a point before a fast scroll hits
        // the end stop, without depending on the platform's wheel velocity.
        let mut scroll = egui::scroll_area::State::load(&ctx, id).unwrap();
        let target = limit - egui::Vec2::splat(1.0 / 128.0);
        scroll.offset = target;
        scroll.store(&ctx, id);
        let output = render(10);
        assert!((geometry(&ctx).1 - target).length() < 0.001);
        assert!(ctx.style().debug.show_unaligned, "keep other UIs unchanged");
        for shape in output.shapes {
            if let egui::Shape::LineSegment { points, stroke } = shape.shape
                && stroke.color == egui::Color32::ORANGE
            {
                let visible = egui::Rect::from_two_pos(points[0], points[1])
                    .expand(stroke.width / 2.0)
                    .intersect(shape.clip_rect)
                    .intersect(viewport);
                assert!(
                    !visible.is_positive(),
                    "large={large}: visible alignment line {points:?} in {viewport:?}"
                );
            }
        }
    }
}

#[test]
fn fast_scrolling_keeps_ink_out_of_the_scrollbar_gap() {
    for feel in [
        crate::scroll_motion::Feel::Classic,
        crate::scroll_motion::Feel::Smooth,
    ] {
        check_scrollbar_gap(crate::scroll_motion::Settings { feel, speed: 100 });
    }
}

fn check_scrollbar_gap(settings: crate::scroll_motion::Settings) {
    use crate::external_diff::visual_tests::{rasterize, update_textures};

    // Dense rows make even a single clipped row of glyphs easy to see. The
    // strip between the last content pixel and the solid track must stay clear.
    let mut leaks = Vec::new();
    for (large, scale) in [(false, 1.), (true, 1.), (false, 1.25), (true, 2.)] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        crate::apply_style(&ctx, &crate::DARK);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let original = format!("{}\n", "W".repeat(160)).repeat(80);
        let mut text = original.clone();
        let mut state = EditorState::default();
        state.large.active = large;
        let mut textures = Default::default();
        let mut leaked = 0;
        let mut max_offset = egui::Vec2::ZERO;
        for frame in 0..18 {
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(120., 80.))];
            if frame >= 3 {
                let delta = match frame {
                    3..=7 => egui::vec2(0., -157.),
                    8..=12 => egui::vec2(-165., 0.),
                    _ => egui::vec2(130., 143.),
                };
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400., 220.),
                )),
                time: Some(frame as f64 / 60.),
                events,
                ..Default::default()
            };
            settings.input(&ctx, &mut raw);
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        show(
                            ui,
                            &mut text,
                            &mut state,
                            FILE_ID,
                            &crate::DARK,
                            false,
                            crate::tr(crate::Lang::En),
                        );
                    });
            });
            update_textures(&mut textures, &out.textures_delta);
            if frame < 3 {
                continue;
            }
            let (id, offset, viewport, _) = geometry(&ctx);
            max_offset = max_offset.max(offset);
            let track = ctx.read_response(id.with(0_usize)).unwrap().rect;
            assert_eq!(out.pixels_per_point, scale);
            assert!(track.height() > 0. && track.top() > viewport.bottom());
            let gap = scale
                * egui::Rect::from_min_max(
                    egui::pos2(80., viewport.bottom()),
                    egui::pos2(viewport.right() - 8., track.top() - 1.),
                );
            let body = out.shapes.iter().find(|shape| {
                matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text().contains('W'))
            }).expect("visible document text");
            // Both axes should reach the viewport edge without painting into
            // the reserved space on the other side of it.
            assert_eq!(body.clip_rect.max, viewport.max);
            let mut primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
            // Only rasterize the gap, excluding the antialiased track edge.
            for primitive in &mut primitives {
                primitive.clip_rect = (scale * primitive.clip_rect).intersect(gap);
                if primitive.clip_rect.is_positive()
                    && let egui::epaint::Primitive::Mesh(mesh) = &mut primitive.primitive
                {
                    for vertex in &mut mesh.vertices {
                        vertex.pos = vertex.pos * scale;
                    }
                }
            }
            primitives.retain(|p| p.clip_rect.is_positive());
            let image = rasterize(&primitives, &textures);
            let background = image.get_pixel(0, 0);
            if (gap.top().ceil() as u32..gap.bottom() as u32).any(|y| {
                (gap.left() as u32..gap.right() as u32).any(|x| image.get_pixel(x, y) != background)
            }) {
                leaked += 1;
            }
        }
        assert!(max_offset.x > 100. && max_offset.y > 100., "{max_offset:?}");
        assert_eq!(state.large.active, large);
        assert_eq!(text, original);
        if leaked > 0 {
            leaks.push((large, scale, leaked));
        }
    }
    assert!(
        leaks.is_empty(),
        "{settings:?} (large, scale, frames with ink in the gap): {leaks:?}"
    );
}

#[test]
fn line_spacing_preserves_scroll_anchor_and_matches_document_rows() {
    use crate::typography::LineSpacing::*;
    for large in [false, true] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.25);
        let original = "abc\n\n".repeat(90);
        let mut text = original.clone();
        let mut state = EditorState::default();
        state.large.active = large;
        for _ in 0..6 {
            draw(&ctx, &mut text, &mut state, false);
        }
        let base = draw(&ctx, &mut text, &mut state, false);
        let id = geometry(&ctx).0;
        let mut scroll = egui::scroll_area::State::load(&ctx, id).unwrap();
        scroll.offset.y = 12. + 37.25 * base;
        scroll.store(&ctx, id);
        for mode in [Wide, Compact, Comfortable, Normal] {
            mode.publish(&ctx);
            let row = draw(&ctx, &mut text, &mut state, false);
            let (_, offset, viewport, content) = geometry(&ctx);
            assert!(
                (offset.y - 12. - 37.25 * row).abs() < 0.05,
                "{mode:?} {large} {offset:?}"
            );
            let expected = 181. * row + if large { 24. } else { 12. } + viewport.height() * 0.5;
            assert!(
                (content.y - expected).abs() < 1.,
                "{mode:?} {large} {content:?} {expected}"
            );
            assert_eq!(text, original);
        }
    }
}

#[test]
fn scroll_tail_short_empty_and_split_documents_do_not_gain_overflow() {
    for (split, large) in [(false, false), (false, true), (true, false)] {
        for source in [
            String::new(),
            "hello".to_owned(),
            "one\ntwo\nthree".to_owned(),
            std::iter::repeat_n("hello", 12)
                .collect::<Vec<_>>()
                .join("\n"),
        ] {
            let ctx = egui::Context::default();
            let mut text = source.clone();
            let mut state = EditorState::default();
            state.large.active = large;
            for _ in 0..5 {
                draw(&ctx, &mut text, &mut state, split);
            }
            let (_, offset, viewport, content) = geometry(&ctx);
            assert!(
                content.y <= viewport.height() + 0.5,
                "{source:?} split={split} large={large}: {content:?} {viewport:?}"
            );
            assert!(
                (viewport.right() - 800.0).abs() < 0.5,
                "no vertical bar for short content: {viewport:?}"
            );
            assert_eq!(offset.y, 0.0);
            assert_eq!(text, source);
        }
    }
}

#[test]
fn scroll_tail_uses_real_rows_and_reaches_half_viewport_without_editing() {
    for (large, lines) in [(false, 22), (false, 100), (true, 22), (true, 100)] {
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.0);
        let source = std::iter::repeat_n("hello", lines)
            .collect::<Vec<_>>()
            .join("\n");
        let mut text = source.clone();
        let mut state = EditorState::default();
        state.large.active = large;
        let mut row = 0.0;
        for _ in 0..5 {
            row = draw(&ctx, &mut text, &mut state, false);
        }
        let (id, _, viewport, content) = geometry(&ctx);
        let expected =
            lines as f32 * row + if large { 24.0 } else { 12.0 } + viewport.height() * 0.5;
        assert!(
            (content.y - expected).abs() < 1.0,
            "large={large} lines={lines}: {content:?} expected={expected} row={row}"
        );
        assert!(content.y > viewport.height());
        let mut scroll = egui::scroll_area::State::default();
        scroll.offset.y = 1e7;
        scroll.store(&ctx, id);
        for _ in 0..5 {
            draw(&ctx, &mut text, &mut state, false);
        }
        let (_, offset, viewport, content) = geometry(&ctx);
        assert!((offset.y - (content.y - viewport.height())).abs() < 1.0);
        let last_line_bottom = 12.0 + lines as f32 * row - offset.y;
        let expected_bottom = viewport.height() * 0.5 - if large { 12.0 } else { 0.0 };
        assert!((last_line_bottom - expected_bottom).abs() < 1.0);
        assert_eq!(text, source);
        assert_eq!(state.large.active, large);
    }
}
