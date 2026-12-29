use super::*;
use egui::{CentralPanel, Pos2, Rect, vec2};

#[test]
fn line_spacing_respects_native_height_and_keeps_wrapping_and_cursor_columns() {
    use LineSpacing::*;
    for scale in [1., 1.25, 2.] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        crate::setup_fonts(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let font = FontId::monospace(14.);
                let native = ui.fonts(|f| f.row_height(&font));
                for tracking in Spacing::ALL {
                    let mut before = None;
                    for (mode, ratio) in [
                        (Normal, 1.4),
                        (Compact, 1.2),
                        (Comfortable, 1.6),
                        (Wide, 1.8),
                    ] {
                        mode.publish(ctx);
                        let metrics = tracking.metrics(ui, &font);
                        let ppp = ui.pixels_per_point();
                        assert_eq!(
                            metrics.height,
                            (native.max(14. * ratio) * ppp).round() / ppp
                        );
                        let text = "A12 订单状态：已发货\n\n  abc 123\n";
                        let mut job =
                            LayoutJob::simple(text.into(), font.clone(), Color32::WHITE, 67.);
                        metrics.apply(&mut job);
                        let galley = ui.painter().layout_job(job);
                        let columns: Vec<_> = (0..=text.chars().count())
                            .map(|index| {
                                let rect = galley.pos_from_ccursor(egui::text::CCursor::new(index));
                                assert!((rect.height() - metrics.height).abs() < 0.1);
                                (rect.left(), (rect.top() / metrics.height).round())
                            })
                            .collect();
                        if let Some(reference) = &before {
                            assert_eq!(reference, &columns);
                        }
                        before = Some(columns);
                    }
                }
            });
        });
    }
}

#[test]
fn mixed_text_keeps_positions_across_highlight_boundaries() {
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    for scale in [1., 1.25, 1.5, 2.] {
        ctx.set_pixels_per_point(scale);
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let font = FontId::monospace(14.);
                let mut previous = None;
                for spacing in Spacing::ALL {
                    let metrics = spacing.metrics(ui, &font);
                    let text = "2026-12-18 订单更新\n\n状态：已发货\n";
                    let mut plain =
                        LayoutJob::simple(text.into(), font.clone(), Color32::WHITE, 117.);
                    let mut marked = LayoutJob {
                        wrap: plain.wrap.clone(),
                        ..Default::default()
                    };
                    for chunk in [
                        "2026-",
                        "12",
                        "-18 ",
                        "订单",
                        "更新\n",
                        "\n",
                        "状态：",
                        "已发货\n",
                    ] {
                        marked.append(
                            chunk,
                            0.,
                            egui::TextFormat::simple(font.clone(), Color32::GRAY),
                        );
                    }
                    metrics.apply(&mut plain);
                    metrics.apply(&mut marked);
                    let a = ui.painter().layout_job(plain);
                    let b = ui.painter().layout_job(marked);
                    // Wrapping can change the row count, but the same first two
                    // digits should only move apart, with identical glyphs and baselines.
                    let row = &a.rows[0];
                    let digit = &row.glyphs[1];
                    let geometry = (row.rect.height(), digit.pos.y, digit.uv_rect);
                    if let Some((prev_x, prev_geometry)) = previous {
                        assert_eq!(geometry, prev_geometry, "{scale}× {spacing:?}");
                        assert!(digit.pos.x > prev_x, "{scale}× {spacing:?}");
                    }
                    previous = Some((digit.pos.x, geometry));
                    assert_eq!(a.text(), text);
                    assert_eq!(b.text(), text);
                    assert_eq!(a.rows.len(), b.rows.len());
                    for (left, right) in a.rows.iter().zip(&b.rows) {
                        assert_eq!(left.glyphs.len(), right.glyphs.len());
                        assert!((left.rect.height() - metrics.height).abs() < 0.1);
                        for (x, y) in left.glyphs.iter().zip(&right.glyphs) {
                            assert!(
                                x.pos.distance(y.pos) < 0.1,
                                "{scale}x {spacing:?}: {:?} != {:?}",
                                x.pos,
                                y.pos
                            );
                        }
                    }
                }
            });
        });
    }
}

#[test]
#[ignore = "manual spacing comparison; set LT_VIS to a temporary output directory"]
fn preview_typography() {
    use crate::external_diff::visual_tests::{rasterize, update_textures};
    let root = std::path::PathBuf::from(std::env::var_os("LT_VIS").unwrap());
    let sample = concat!(
        "订单明细    Order #LT-1024\n",
        "今天有 128 笔订单完成发货，预计明天下午送达。\n",
        "[10:24:08] INFO  request_id=5178  status=200\n",
        "[10:24:09] WARN  库存不足，正在重新检查库存。\n",
        "{\"product\": \"A5 笔记本\", \"price\": 12.50, \"qty\": 3}\n",
        "小计 37.50 元 · 支付成功 · 上海市浦东新区\n",
        "ABC abc 0123456789 / CSV · TSV · JSON"
    );
    for (name, pal) in [("dark", &crate::DARK), ("light", &crate::LIGHT)] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        crate::apply_style(&ctx, pal);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .frame(egui::Frame::new().fill(pal.bg_window).inner_margin(24))
                    .show(ctx, |ui| {
                        for mode in Spacing::ALL {
                            mode.publish(ctx);
                            let font = FontId::monospace(14.);
                            let metrics = mode.metrics(ui, &font);
                            let mut job = LayoutJob::simple(
                                sample.into(),
                                font,
                                pal.text_main,
                                f32::INFINITY,
                            );
                            metrics.apply(&mut job);
                            let galley = ui.painter().layout_job(job);
                            eprintln!(
                                "{mode:?} @ {}×: line {:.1}, tracking {:.2}, first row {:.1}",
                                ui.pixels_per_point(),
                                metrics.height,
                                metrics.gap,
                                galley.rows[0].rect.width()
                            );
                            egui::Frame::new()
                                .fill(pal.bg_panel)
                                .corner_radius(10)
                                .inner_margin(18)
                                .show(ui, |ui| {
                                    ui.set_width(1116.);
                                    ui.horizontal(|ui| {
                                        ui.colored_label(pal.accent, mode.label(true));
                                        ui.label(format!(
                                            "14 pt    ·    行高 {:.1} pt    ·    额外字距 {:.1} pt",
                                            metrics.height, metrics.gap
                                        ));
                                    });
                                    ui.add_space(6.);
                                    ui.horizontal_top(|ui| {
                                        ui.allocate_ui(vec2(610., 160.), |ui| {
                                            ui.set_min_size(vec2(610., 160.));
                                            ui.add(egui::Label::new(galley).selectable(false));
                                        });
                                        ui.vertical(|ui| {
                                            crate::tool_ui::style(ui, pal);
                                            for label in [
                                                "内容处理工具",
                                                "日志与表格    CSV / TSV",
                                                "选择一列或多列，复制筛选后的结果。",
                                                "文件夹搜索    Cmd + Shift + F",
                                            ] {
                                                let caption = crate::tool_ui::caption_galley(
                                                    ui,
                                                    label,
                                                    FontId::proportional(14.),
                                                    pal.text_main,
                                                    460.,
                                                );
                                                ui.add(egui::Label::new(caption).selectable(false));
                                                ui.add_space(4.);
                                            }
                                        });
                                    });
                                });
                            ui.add_space(8.);
                        }
                    });
            },
        );
        let mut textures = Default::default();
        update_textures(&mut textures, &output.textures_delta);
        let image = rasterize(&ctx.tessellate(output.shapes, 1.), &textures);
        image::imageops::crop_imm(&image, 0, 0, 1200, 514)
            .to_image()
            .save(root.join(format!("typography-{name}.png")))
            .unwrap();
    }
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    let mut app = crate::LiteTextApp {
        lang: crate::Lang::ZhCn,
        show_settings: true,
        font_page: true,
        ..Default::default()
    };
    app.font_scan.seed(vec![]);
    app.apply_font_choice(&ctx);
    let pal = app.workspace_theme.palette(Some(egui::Theme::Dark));
    crate::apply_style(&ctx, &pal);
    let mut textures = Default::default();
    for n in 0..8 {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                time: Some(0.1 * n as f64),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .frame(egui::Frame::new().fill(pal.bg_window))
                    .show(ctx, |_| {});
                app.settings_window(ctx, &pal);
            },
        );
        update_textures(&mut textures, &output.textures_delta);
        if n == 7 {
            rasterize(&ctx.tessellate(output.shapes, 1.), &textures)
                .save(root.join("typography-settings.png"))
                .unwrap();
        }
    }

    for (name, lang, pal, size) in [
        ("zh", crate::Lang::ZhCn, &crate::DARK, vec2(1200., 800.)),
        ("en", crate::Lang::En, &crate::LIGHT, vec2(1200., 800.)),
        ("compact", crate::Lang::ZhCn, &crate::DARK, vec2(640., 420.)),
    ] {
        let ctx = egui::Context::default();
        crate::typography::install_font_rendering(&ctx);
        app.lang = lang;
        app.font_previews.clear(); // texture handles belong to the previous context
        app.typing_feel = crate::caret_motion::Feel::Smooth;
        app.apply_font_choice(&ctx);
        crate::apply_style(&ctx, pal);
        app.font_scan
            .seed(crate::fonts::scan(&[std::path::PathBuf::from(
                "assets/fonts",
            )]));
        let mut textures = Default::default();
        for n in 0..8 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(0.1 * n as f64),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default()
                        .frame(egui::Frame::new().fill(pal.bg_window))
                        .show(ctx, |_| {});
                    app.settings_window(ctx, pal);
                },
            );
            update_textures(&mut textures, &out.textures_delta);
            if n == 7 {
                let image = rasterize(&ctx.tessellate(out.shapes, 1.), &textures);
                image::imageops::crop_imm(&image, 0, 0, size.x as u32, size.y as u32)
                    .to_image()
                    .save(root.join(format!("reading-{name}.png")))
                    .unwrap();
            }
        }
    }
}
