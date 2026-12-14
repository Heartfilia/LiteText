use crate::*;

#[test]
fn persistent_preview_reserves_the_wrap_width() {
    let mut widths = Vec::new();
    for persistent in [false, true] {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp {
            minimap_mode: if persistent {
                minimap::Mode::Persistent
            } else {
                minimap::Mode::Dynamic
            },
            ..Default::default()
        };
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("wrapped text ".repeat(200));
        file.editor_state.tools.wrap = true;
        file.sync_draft();
        let id = file.id;
        for _ in 0..4 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    ctx.data_mut(|d| {
                        d.insert_temp(egui::Id::new("editor_preview_mode"), app.minimap_mode)
                    });
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En);
                    });
                },
            );
        }
        let (_, content) = ctx
            .data(|d| {
                d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new((
                    "editor_content_geometry",
                    id,
                )))
            })
            .unwrap();
        widths.push(content);
    }
    assert!(
        widths[1].y > widths[0].y + 20.0,
        "persistent preview must wrap into more, narrower lines: {widths:?}"
    );
    assert!(
        widths[1].x <= widths[0].x + 0.1,
        "reserving space must not widen the content"
    );
}

#[test]
fn persistent_preview_is_visible_without_pointer_and_setting_is_selectable() {
    let ctx = egui::Context::default();
    setup_fonts(&ctx);
    let mut app = LiteTextApp {
        minimap_mode: minimap::Mode::Persistent,
        ..Default::default()
    };
    app.new_document();
    app.active_mut().unwrap().draft_text = Some("line\n".repeat(200));
    app.active_mut().unwrap().sync_draft();
    let id = app.active_id.unwrap();
    for frame in 0..8 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                time: Some(frame as f64 * 0.05),
                ..Default::default()
            },
            |ctx| {
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("editor_preview_mode"), app.minimap_mode)
                });
                egui::CentralPanel::default().show(ctx, |ui| {
                    draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::ZhCn)
                });
            },
        );
    }
    assert_eq!(
        ctx.data(
            |d| d.get_temp::<f32>(egui::Id::new(("text_minimap", id)).with("minimap_visibility"))
        ),
        Some(1.0)
    );
    app.show_settings = true;
    for _ in 0..3 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            },
            |ctx| app.settings_window(ctx, &DARK),
        );
    }
    assert!(
        ctx.data(|d| d
            .get_temp::<egui::Rect>(egui::Id::new("settings_minimap_mode").with("button_rect")))
            .is_some()
    );
}

#[test]
fn off_preview_disables_hover_and_releases_wrap_space_in_both_editors() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp::default();
        app.new_document();
        let source = "wrapped content repeated across the line ".repeat(8) + "\n";
        let source = source.repeat(if large { 5000 } else { 100 });
        let file = app.active_mut().unwrap();
        file.draft_text = Some(source.clone());
        file.editor_state.tools.wrap = true;
        file.sync_draft();
        let id = file.id;
        let map = egui::Id::new(("text_minimap", id));
        let mut frame = 0;
        let mut draw = |app: &mut LiteTextApp, mode, events| {
            frame += 1;
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("editor_preview_mode"), mode));
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    time: Some(frame as f64 * 0.1),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En);
                    });
                },
            )
        };
        for _ in 0..8 {
            draw(&mut app, minimap::Mode::Persistent, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0)
        );
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(map.with("minimap_rect")))
            .unwrap();
        let mut measure = |app: &mut LiteTextApp, mode, pointer: egui::Event| {
            for _ in 0..8 {
                draw(app, mode, vec![pointer.clone()]);
            }
            // Animation uses simulated time, but large-file wrapping uses real
            // time slices. Don't compare placeholder rows with completed rows.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while app.active().unwrap().editor_state.large.wrapping_pending() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "wrapping did not finish: mode={mode:?}, large={large}"
                );
                draw(app, mode, vec![pointer.clone()]);
            }
            // The progress label is drawn before wrapping, so the viewport only
            // regains its full height on the next frame.
            draw(app, mode, vec![pointer]);
            let key = egui::Id::new(("editor_content_geometry", id));
            ctx.data(|d| d.get_temp::<(egui::Rect, egui::Vec2)>(key))
                .unwrap()
                .1
        };
        let off_size = measure(
            &mut app,
            minimap::Mode::Off,
            egui::Event::PointerMoved(rect.right_center() - egui::vec2(2.0, 0.0)),
        );
        assert!(!app.active().unwrap().editor_state.minimap_enabled);
        assert!(!app.active().unwrap().editor_state.minimap_persistent);
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(0.0)
        );
        assert!(
            ctx.data(|d| d.get_temp::<egui::Rect>(map.with("minimap_rect")))
                .is_none()
        );
        assert!(
            ctx.data(|d| d.get_temp::<std::ops::Range<usize>>(map.with("minimap_sample_range")))
                .is_none()
        );
        let dynamic_size = measure(&mut app, minimap::Mode::Dynamic, egui::Event::PointerGone);
        assert_eq!(
            off_size, dynamic_size,
            "disabled preview must not reserve wrap space, large={large}"
        );
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(0.0)
        );
        for _ in 0..8 {
            draw(&mut app, minimap::Mode::Persistent, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0)
        );
        assert_eq!(app.active().unwrap().editor_state.large.active, large);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(source.as_str())
        );
    }
}

#[test]
fn dynamic_text_minimap_does_not_reveal_without_a_vertical_scrollbar() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp::default();
        app.new_document();
        // A horizontal scrollbar alone is not a dynamic-reveal trigger.
        let original = "wide content ".repeat(150);
        let file = app.active_mut().unwrap();
        file.draft_text = Some(original.clone());
        file.sync_draft();
        if large {
            file.activate_large(&ctx);
        }
        let map = egui::Id::new(("text_minimap", file.id));
        let mut frame = 0;
        let mut draw = |app: &mut LiteTextApp, events| {
            frame += 1;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    time: Some(frame as f64 * 0.05),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En);
                    });
                },
            );
        };
        for _ in 0..12 {
            draw(&mut app, vec![]);
        }
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(map.with("minimap_rect")))
            .unwrap();
        assert!(
            ctx.data(|d| d.get_temp::<egui::Rect>(map.with("minimap_scrollbar")))
                .is_none()
        );
        for pos in [
            rect.center(),
            rect.right_center(),
            egui::pos2(790.0, rect.center().y),
        ] {
            for _ in 0..20 {
                draw(&mut app, vec![egui::Event::PointerMoved(pos)]);
            }
            assert_eq!(
                ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
                Some(0.0),
                "no vertical scrollbar means no reveal at {pos:?}, large={large}"
            );
            assert!(
                ctx.data(|d| d.get_temp::<egui::Rect>(map.with("minimap_scrollbar")))
                    .is_none()
            );
        }
        assert_eq!(app.active().unwrap().editor_state.large.active, large);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
    }
}

#[test]
fn text_minimap_navigates_both_editors_without_touching_content_and_skips_markdown_views() {
    for large in [false, true] {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let original = format!(
            "{}\n{}",
            "wide content ".repeat(150),
            (0..if large { 50_000 } else { 400 })
                .map(|i| format!("  line {i} content\n"))
                .collect::<String>()
        );
        let mut app = LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some(original.clone());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        let map = egui::Id::new(("text_minimap", id));
        let mut frame = 0;
        let mut draw = |app: &mut LiteTextApp, events| {
            frame += 1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    time: Some(frame as f64 * 0.05),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En);
                    });
                },
            )
        };
        for _ in 0..4 {
            draw(&mut app, vec![]);
        }
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(map.with("minimap_rect")))
            .unwrap();
        assert!(rect.width() <= crate::minimap::WIDTH + 1.0);
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(0.0)
        );
        let scroll_geometry = ctx
            .data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id,
                )))
            })
            .unwrap();
        let content_geometry = ctx
            .data(|d| {
                d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new((
                    "editor_content_geometry",
                    id,
                )))
            })
            .unwrap();
        assert!(
            content_geometry.1.x > scroll_geometry.2.width(),
            "exercise a real horizontal scroll range, large={large}"
        );
        let scrollbar = ctx
            .data(|d| d.get_temp::<egui::Rect>(map.with("minimap_scrollbar")))
            .expect("overflowing text has an actual vertical scrollbar");
        for pos in [rect.center(), rect.right_center() - egui::vec2(2.0, 0.0)] {
            assert!(!scrollbar.contains(pos));
            for _ in 0..16 {
                draw(&mut app, vec![egui::Event::PointerMoved(pos)]);
            }
            assert_eq!(
                ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
                Some(0.0),
                "the old minimap hover region must not reveal the preview at {pos:?}, large={large}"
            );
        }
        for _ in 0..5 {
            draw(
                &mut app,
                vec![egui::Event::PointerMoved(scrollbar.center())],
            );
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(0.0),
            "scrollbar hover must dwell before revealing, large={large}"
        );
        for _ in 0..12 {
            draw(
                &mut app,
                vec![egui::Event::PointerMoved(scrollbar.center())],
            );
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0)
        );
        for _ in 0..16 {
            draw(&mut app, vec![egui::Event::PointerMoved(rect.center())]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0),
            "an open minimap stays visible after leaving the scrollbar for its interior, large={large}"
        );
        assert_eq!(
            ctx.data(|d| d.get_temp::<egui::Rect>(map.with("minimap_rect"))),
            Some(rect)
        );
        assert_eq!(
            ctx.data(
                |d| d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id
                )))
            )
            .unwrap(),
            scroll_geometry
        );
        assert_eq!(
            ctx.data(|d| d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new((
                "editor_content_geometry",
                id
            ))))
            .unwrap(),
            content_geometry,
            "gutter/content dimensions (and horizontal scroll range) must not change on hover, large={large}"
        );
        let initial_range = ctx
            .data(|d| d.get_temp::<std::ops::Range<usize>>(map.with("minimap_sample_range")))
            .unwrap();
        let initial_thumb = ctx
            .data(|d| d.get_temp::<egui::Rect>(map.with("minimap_thumb")))
            .unwrap();
        assert!(initial_thumb.height() >= rect.height() / 10.0 - 0.1);
        if large {
            assert!(
                initial_range.len() < 1000,
                "local range, not all 50k rows: {initial_range:?}"
            );
        }
        let pos = egui::pos2(rect.center().x, rect.bottom() - 10.0);
        for pressed in [true, false] {
            draw(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let (_, offset, viewport) = ctx
            .data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id,
                )))
            })
            .unwrap();
        assert!(offset.y > 1000.0, "large={large}: {offset:?}");
        let range = ctx
            .data(|d| d.get_temp::<std::ops::Range<usize>>(map.with("minimap_sample_range")))
            .unwrap();
        assert!(
            range.start > initial_range.start,
            "preview window must move with document: {initial_range:?} -> {range:?}"
        );
        assert!(range.len() <= initial_range.len() + 2);
        let thumb = ctx
            .data(|d| d.get_temp::<egui::Rect>(map.with("minimap_thumb")))
            .unwrap();
        assert!((thumb.height() - initial_thumb.height()).abs() < 0.1);
        assert!(rect.bottom() <= viewport.bottom() + 0.1);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some(original.as_str())
        );
        // Keep the primary button held much longer than the close delay,
        // including outside the preview. Navigation must retain its capture.
        let press = thumb.center();
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(press),
                egui::Event::PointerButton {
                    pos: press,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        for pos in [
            rect.center(),
            egui::pos2(rect.left() - 30.0, rect.top() - 20.0),
        ] {
            for _ in 0..24 {
                draw(&mut app, vec![egui::Event::PointerMoved(pos)]);
                assert_eq!(
                    ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
                    Some(1.0),
                    "held minimap drag must not expire, large={large}"
                );
            }
        }
        let release = egui::pos2(rect.left() - 30.0, rect.top() - 20.0);
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: release,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        for _ in 0..8 {
            draw(&mut app, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0),
            "close delay starts at release, not when drag leaves the preview"
        );
        draw(&mut app, vec![egui::Event::PointerMoved(rect.center())]);
        let before_leave_scroll = ctx
            .data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id,
                )))
            })
            .unwrap();
        draw(&mut app, vec![egui::Event::PointerGone]);
        for _ in 0..8 {
            draw(&mut app, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0),
            "leaving both regions must keep the minimap open for the first 0.4s, large={large}"
        );
        // Re-entry near the deadline cancels closing, including the old deadline.
        draw(
            &mut app,
            vec![egui::Event::PointerMoved(scrollbar.center())],
        );
        for _ in 0..12 {
            draw(&mut app, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0),
            "returning to the scrollbar cancels pending close, large={large}"
        );
        draw(&mut app, vec![egui::Event::PointerGone]);
        for _ in 0..8 {
            draw(&mut app, vec![]);
        }
        draw(&mut app, vec![egui::Event::PointerMoved(rect.center())]);
        for _ in 0..12 {
            draw(&mut app, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0),
            "returning to the open minimap also cancels pending close, large={large}"
        );
        draw(&mut app, vec![egui::Event::PointerGone]);
        for _ in 0..8 {
            draw(&mut app, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(1.0)
        );
        for _ in 0..4 {
            draw(&mut app, vec![]);
        }
        assert!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility")))
                .unwrap()
                < 1.0,
            "closing must have started by 0.6s outside both regions, large={large}"
        );
        for _ in 0..8 {
            draw(&mut app, vec![]);
        }
        assert_eq!(
            ctx.data(|d| d.get_temp::<f32>(map.with("minimap_visibility"))),
            Some(0.0),
            "minimap closes after 0.5s outside both regions plus its fade, large={large}"
        );
        assert_eq!(
            ctx.data(
                |d| d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id
                )))
            )
            .unwrap(),
            before_leave_scroll
        );
        assert_eq!(
            ctx.data(|d| d.get_temp::<(egui::Rect, egui::Vec2)>(egui::Id::new((
                "editor_content_geometry",
                id
            ))))
            .unwrap(),
            content_geometry
        );
    }
    for mode in [markdown::Mode::Live, markdown::Mode::Split] {
        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("# Header\n\nbody".into());
        file.language_override = Some("Markdown".into());
        file.markdown_mode = mode;
        file.sync_draft();
        let id = file.id;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 700.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    draft_editor(ui, app.active_mut().unwrap(), &DARK, false, Lang::En)
                });
            },
        );
        assert!(
            ctx.data(|d| d
                .get_temp::<egui::Rect>(egui::Id::new(("text_minimap", id)).with("minimap_rect")))
                .is_none()
        );
    }
}
