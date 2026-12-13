// Update controls are tested without network requests or installer handoff.
fn panel_app(lang: Lang, state: usize) -> LiteTextApp {
    let mut app = LiteTextApp {
        lang,
        ..Default::default()
    };
    app.updater.status_loaded = true;
    match state {
        1 => {
            let (_tx, rx) = mpsc::channel();
            app.updater.receiver = Some(rx);
            app.updater.message = if lang == Lang::ZhCn {
                "正在下载更新包并校验文件…"
            } else {
                "Downloading and verifying the update…"
            }
            .into();
        }
        2 => {
            app.updater.release = Some(release_for_test("v999.0.0", false));
            app.updater.show_check_result(lang, false);
        }
        3 | 5 => {
            let root = tempfile::tempdir().unwrap();
            let plan = plan_for_test(root.path());
            let lock = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&plan.lock)
                .unwrap();
            app.updater.prepared = Some(Prepared {
                root,
                stage: tempfile::tempdir().unwrap(),
                plan,
                lock,
            });
            app.updater.release = Some(release_for_test("v999.0.0", false));
            app.updater.message = if lang == Lang::ZhCn {
                "更新包已下载并通过校验，重启前会备份工作区。"
            } else {
                "Download verified. Your workspace will be backed up before restart."
            }
            .into();
            if state == 5 {
                app.updater.message_failed = true;
                app.updater.message = "Unable to save preferences; restart cancelled".into();
            }
        }
        4 => {
            app.updater.release = Some(release_for_test("v999.0.0", false));
            app.updater.message_failed = true;
            app.updater.message = if lang == Lang::ZhCn {
                "无法连接 GitHub，请检查网络或代理设置后重试。"
            } else {
                "Unable to connect to GitHub. Check your connection or proxy and try again."
            }
            .into();
        }
        6 => {
            app.updater.checked = Some((Instant::now(), app.updates.clone()));
            app.updater.show_check_result(lang, false);
        }
        _ => {}
    }
    app
}

fn draw_panel(
    ctx: &egui::Context,
    app: &mut LiteTextApp,
    pal: &Palette,
    width: f32,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 1200.0),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                crate::settings_control_style(ui, pal);
                app.update_settings_ui(ui, pal);
            });
        },
    )
}

fn rect(ctx: &egui::Context, key: &str) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(key)))
}

#[test]
fn update_panel_states_fit_and_wrap_in_both_languages_and_themes() {
    for pal in [&crate::DARK, &crate::LIGHT] {
        for lang in [Lang::ZhCn, Lang::En] {
            for width in [280.0, 420.0, 640.0] {
                for state in 0..7 {
                    let ctx = egui::Context::default();
                    crate::setup_fonts(&ctx);
                    crate::apply_style(&ctx, pal);
                    let mut app = panel_app(lang, state);
                    if state == 4 {
                        app.updater.message = format!(
                            "{} {}",
                            app.updater.message,
                            "very-long-download-error-component/".repeat(24)
                        );
                    }
                    for _ in 0..3 {
                        draw_panel(&ctx, &mut app, pal, width, vec![]);
                    }
                    if state == 5 {
                        let output = draw_panel(&ctx, &mut app, pal, width, vec![]);
                        let failed_title = if lang == Lang::ZhCn {
                            "更新未完成"
                        } else {
                            "Update not completed"
                        };
                        let ready_title = if lang == Lang::ZhCn {
                            "已就绪，可以安装"
                        } else {
                            "Ready to install"
                        };
                        assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                            egui::Shape::Text(text) if text.galley.text() == failed_title && text.galley.job.sections.iter().all(|section| section.format.color == pal.danger))));
                        assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                            egui::Shape::Text(text) if text.galley.text() == ready_title)));
                    }
                    let panel = rect(&ctx, "update_panel_rect").unwrap();
                    let actions = rect(&ctx, "update_actions_rect").unwrap();
                    let status = rect(&ctx, "update_status_rect").unwrap();
                    let detail = rect(&ctx, "update_status_detail_rect").unwrap();
                    assert!(
                        panel.left() >= 0.0 && panel.right() <= width,
                        "state={state}, width={width}: {panel:?}"
                    );
                    for child in [actions, status, detail] {
                        assert!(panel.contains_rect(child), "{child:?} outside {panel:?}");
                    }
                    assert!(actions.bottom() < status.top());
                    assert_eq!(rect(&ctx, "update_busy_spinner_rect").is_some(), state == 1);
                    assert_eq!(
                        rect(&ctx, "update_install_button_rect").is_some(),
                        matches!(state, 3 | 5)
                    );
                    assert_eq!(
                        rect(&ctx, "update_check_button_rect").is_some(),
                        !matches!(state, 3 | 5)
                    );
                    if state == 4 {
                        assert!(detail.height() > 40.0, "long error must wrap");
                    }
                }
            }
        }
    }
}

fn click_panel(ctx: &egui::Context, app: &mut LiteTextApp, key: &str) {
    let pos = rect(ctx, key).unwrap().center();
    for pressed in [true, false] {
        draw_panel(
            ctx,
            app,
            &crate::DARK,
            420.0,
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
}

#[test]
fn panel_actions_keep_cached_check_and_prepared_install_cancel_behavior() {
    for lang in [Lang::ZhCn, Lang::En] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = panel_app(lang, 6);
        for _ in 0..3 {
            draw_panel(&ctx, &mut app, &crate::DARK, 420.0, vec![]);
        }
        click_panel(&ctx, &mut app, "update_check_button_rect");
        assert!(
            app.updater.receiver.is_none(),
            "cached check must not start a worker"
        );
        assert!(app.updater.message.contains(if lang == Lang::ZhCn {
            "刚刚检查"
        } else {
            "Checked recently"
        }));
        app = panel_app(lang, 3);
        for _ in 0..3 {
            draw_panel(&ctx, &mut app, &crate::DARK, 420.0, vec![]);
        }
        assert!(rect(&ctx, "update_download_button_rect").is_none());
        click_panel(&ctx, &mut app, "update_install_button_rect");
        assert!(
            app.updater.restart,
            "install action remains enabled while prepared"
        );
        app.updater.restart = false;
        click_panel(&ctx, &mut app, "update_cancel_button_rect");
        draw_panel(&ctx, &mut app, &crate::DARK, 420.0, vec![]);
        assert!(app.updater.prepared.is_none());
        assert!(app.updater.release.is_some());
        assert!(!app.updater.message_failed);
        assert!(rect(&ctx, "update_install_hint_rect").is_none());
        assert!(rect(&ctx, "update_install_button_rect").is_none());
        assert!(rect(&ctx, "update_check_button_rect").is_some());
    }
}

#[test]
#[ignore = "explicit real-egui visual capture to /tmp/litetext-update-panel-{dark,light}.png"]
fn capture_update_panel_states() {
    use crate::external_diff::visual_tests::{rasterize, update_textures};
    for pal in [&crate::DARK, &crate::LIGHT] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        crate::apply_style(&ctx, pal);
        ctx.set_pixels_per_point(1.0);
        let mut apps: Vec<_> = [0, 1, 3, 4]
            .into_iter()
            .map(|state| panel_app(Lang::ZhCn, state))
            .collect();
        let mut textures = std::collections::HashMap::new();
        for frame in 0..4 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 800.0),
                    )),
                    time: Some(1.0 + f64::from(frame) * 0.05),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(pal.bg_window))
                        .show(ctx, |ui| {
                            for (state, app) in apps.iter_mut().enumerate() {
                                let bounds = egui::Rect::from_min_size(
                                    egui::pos2(
                                        24.0 + (state % 2) as f32 * 588.0,
                                        44.0 + (state / 2) as f32 * 356.0,
                                    ),
                                    egui::vec2(552.0, 326.0),
                                );
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(bounds).id_salt(state),
                                    |ui| {
                                        crate::settings_control_style(ui, pal);
                                        crate::settings_card(ui, pal, |ui| {
                                            crate::section_header(ui, pal, "应用更新");
                                            app.update_settings_ui(ui, pal);
                                        });
                                    },
                                );
                            }
                        });
                },
            );
            update_textures(&mut textures, &output.textures_delta);
            if frame == 3 {
                let primitives = ctx.tessellate(output.shapes, 1.0);
                rasterize(&primitives, &textures)
                    .save(format!(
                        "/tmp/litetext-update-panel-{}.png",
                        if pal.dark { "dark" } else { "light" }
                    ))
                    .unwrap();
            }
            for id in output.textures_delta.free {
                textures.remove(&id);
            }
        }
    }
}
