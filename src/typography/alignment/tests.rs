use super::*;
use egui::{CentralPanel, Context, FullOutput, Pos2, RawInput, Rect, pos2, vec2};

// Use the system fallback on Windows. Elsewhere deliberately shift the CJK
// face so the test catches a missing paint path even with well-matched fonts.
pub(crate) fn context() -> Option<Context> {
    let mut faces = crate::build_font_definitions();
    let cjk = faces.font_data.get_mut("cjk")?;
    if !cfg!(windows) {
        Arc::make_mut(cjk).tweak.y_offset = -2.;
    }
    let ctx = Context::default();
    crate::typography::install_font_rendering(&ctx);
    ctx.set_fonts(faces);
    Some(ctx)
}

fn input(scale: f32) -> RawInput {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1040., 660.))),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    input
}

// Exercise all installed Windows fallback candidates, including machines
// where YaHei normally masks the other faces. No font files are bundled.
#[cfg(windows)]
#[test]
fn windows_system_fallbacks_align_across_dpi() {
    let mut faces = crate::build_font_definitions();
    assert!(
        faces.font_data.contains_key("cjk"),
        "missing Windows CJK fallback"
    );
    let ctx = Context::default();
    crate::typography::install_font_rendering(&ctx);
    for path in crate::fonts::system_paths(crate::fonts::WINDOWS_CJK, &[]) {
        let Some(data) = crate::load_validated_cjk(&path) else {
            continue;
        };
        faces.font_data.insert("cjk".into(), Arc::new(data));
        ctx.set_fonts(faces.clone());
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let label = format!("H0中 {}", path.display());
            let output = ctx.run(input(scale), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.label(
                        egui::RichText::new(format!("正文 {label}")).font(FontId::monospace(14.)),
                    );
                    ui.label(egui::RichText::new(format!("标题 {label}")).size(18.));
                });
            });
            painted(&output, &format!("标题 {label}"));
            painted(&output, &format!("正文 {label}"));
        }
    }
}

pub(crate) fn painted(output: &FullOutput, label: &str) -> Arc<Galley> {
    let galley = output
        .shapes
        .iter()
        .rev()
        .find_map(|s| match &s.shape {
            Shape::Text(t)
                if t.galley.text().contains(label)
                    && t.visual_bounding_rect().intersects(s.clip_rect) =>
            {
                Some(t.galley.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing visible {label:?}"));
    let row = &galley.rows[0];
    let quads = &row.visuals.mesh.vertices[row.visuals.glyph_vertex_range.clone()];
    let glyphs = row.glyphs.iter().filter(|g| !g.uv_rect.is_nothing());
    let chars = glyphs.map(|g| g.chr).collect::<Vec<_>>();
    let at = chars
        .windows(3)
        .position(|run| run == ['H', '0', '中'])
        .unwrap_or_else(|| panic!("missing painted H0中 in {label}"));
    let centers: Vec<_> = quads.as_chunks::<4>().0[at..at + 3]
        .iter()
        .map(|quad| (quad[0].pos.y + quad[2].pos.y) * 0.5 * output.pixels_per_point)
        .collect();
    let drift = centers.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        - centers.iter().copied().fold(f32::INFINITY, f32::min);
    assert!(
        drift <= 1.01,
        "{label} at {}×: {centers:?}",
        output.pixels_per_point
    );
    galley
}

#[test]
fn separate_markdown_cells_use_the_baseline_of_the_actual_line_box() {
    let Some(ctx) = context() else { return };
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        let output = ctx.run(input(scale), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                for size in [14., 15.5, 17., 18.5, 21.] {
                    for step in 0..10 {
                        for (x, label) in [(10., "H0"), (100., "中")] {
                            let mut job = egui::text::LayoutJob::simple_singleline(
                                label.into(),
                                FontId::proportional(size),
                                Color32::WHITE,
                            );
                            job.sections[0].format.line_height =
                                Some(size * 1.35 + step as f32 * 0.1);
                            ui.painter().galley(
                                pos2(x, 30.),
                                ui.painter().layout_job(job),
                                Color32::WHITE,
                            );
                        }
                    }
                }
            });
        });
        let centers: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| {
                let Shape::Text(t) = &s.shape else {
                    return None;
                };
                let v = &t.galley.rows[0].visuals.mesh.vertices;
                Some((v[0].pos.y + v[2].pos.y) * 0.5 * scale)
            })
            .collect();
        assert_eq!(centers.len(), 100);
        for &[latin, han] in centers.as_chunks::<2>().0 {
            assert!((latin - han).abs() <= 1.01, "{scale}×: {latin} vs {han}");
        }
    }
}

#[test]
fn scrolling_a_shared_document_paints_only_nearby_rows_in_each_pane() {
    let Some(ctx) = context() else { return };
    let mut original = None;
    for line in [0, 1_024, 2_032, 0] {
        let output = ctx.run(input(1.5), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let g = original.get_or_insert_with(|| {
                    ui.painter().layout_no_wrap(
                        "记录 H0中\n".repeat(2_048),
                        FontId::monospace(14.),
                        Color32::WHITE,
                    )
                });
                for (x, at) in [(20., line), (400., 600)] {
                    let clip = Rect::from_min_size(pos2(x, 20.), vec2(300., 200.));
                    let pos = clip.min - vec2(0., g.rows[at].rect.top());
                    ui.painter_at(clip).galley(pos, g.clone(), Color32::WHITE);
                }
            });
        });
        let source = original.as_ref().unwrap();
        assert_eq!(source.rows.len(), 2_049);
        let mut visible = output.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) => Some(&t.galley),
            _ => None,
        });
        for at in [line, 600] {
            let g = visible.next().unwrap();
            assert!(g.rows.len() <= 96, "{} rows copied", g.rows.len());
            assert_eq!(g.rect, source.rect);
            let row = g
                .rows
                .iter()
                .find(|r| r.rect == source.rows[at].rect)
                .unwrap();
            let quad = row.visuals.mesh.vertices.as_chunks::<4>().0;
            let y = |i: usize| (quad[i][0].pos.y + quad[i][2].pos.y) * 0.5;
            assert!((y(2) - y(4)).abs() * output.pixels_per_point <= 1.01);
        }
    }
}

#[test]
fn switching_workspace_font_remeasures_all_families() {
    let Some(ctx) = context() else { return };
    let choice = crate::fonts::Choice {
        family: "HarmonyOS Sans".into(),
        path: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/fonts/HarmonyOS_Sans_Regular.ttf"),
        index: 0,
    };
    for selected in [false, true, false] {
        let profile = if selected {
            crate::fonts::Profile::with_prose(choice.clone())
        } else {
            crate::fonts::Profile::default()
        };
        profile.apply(&ctx);
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let output = ctx.run(input(scale), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    for family in ["brand", "bold", "cjktext", "workspace", "reading-prose"] {
                        for size in [10., 13.5, 14., 20., 32.] {
                            let font = if family == "workspace" {
                                FontId::monospace(size)
                            } else {
                                FontId::new(size, egui::FontFamily::Name(family.into()))
                            };
                            ui.label(
                                egui::RichText::new(format!("H0中 {family} {size}pt")).font(font),
                            );
                        }
                    }
                });
            });
            for family in ["brand", "bold", "cjktext", "workspace", "reading-prose"] {
                for size in [10., 13.5, 14., 20., 32.] {
                    painted(&output, &format!("H0中 {family} {size}pt"));
                }
            }
        }
    }
}

#[test]
fn widgets_popups_tab_preview_and_selected_text_follow_dpi() {
    let Some(ctx) = context() else { return };
    let mut field = String::from("输入 H0中 abc_123");
    for scale in [1., 1.25, 1.5, 1.75, 2., 1.] {
        let mut paint = || {
            ctx.run(input(scale), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.label("标签 H0中 2026");
                    let _ = ui.button("按钮 H0中");
                    ui.text_edit_singleline(&mut field);
                    let mut job = egui::text::LayoutJob::default();
                    let mut format =
                        egui::TextFormat::simple(FontId::monospace(14.), Color32::WHITE);
                    job.append("日志 H0", 0., format.clone());
                    format.background = Color32::RED;
                    format.underline = egui::Stroke::new(1.0_f32, Color32::BLUE);
                    job.append("中", 0., format);
                    ui.label(job);
                    let tab = Rect::from_min_size(pos2(30., 200.), vec2(190., 30.));
                    crate::paint_tab_title(
                        &ctx.layer_painter(crate::tab_drag::preview_layer()),
                        tab,
                        tab,
                        "拖动 H0中.txt",
                        Color32::WHITE,
                    );
                });
                egui::Window::new("窗口")
                    .fixed_pos(pos2(450., 80.))
                    .show(ctx, |ui| {
                        ui.label("弹窗 H0中");
                    });
                egui::Area::new(egui::Id::new("test_popup"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos2(450., 280.))
                    .show(ctx, |ui| {
                        ui.set_width(180.);
                        ui.label("菜单 H0中");
                    });
            })
        };
        for _ in 0..3 {
            paint();
        }
        let output = paint();
        for label in [
            "标签 H0中",
            "按钮 H0中",
            "输入 H0中",
            "日志 H0中",
            "拖动 H0中.txt",
            "弹窗 H0中",
            "菜单 H0中",
        ] {
            painted(&output, label);
        }
        let previous = painted(&output, "标签 H0中");
        assert!(Arc::ptr_eq(&previous, &painted(&paint(), "标签 H0中")));
    }
    assert_eq!(field, "输入 H0中 abc_123");
}

#[test]
fn status_path_and_font_settings_use_the_same_alignment() {
    let Some(ctx) = context() else { return };
    let mut app = crate::LiteTextApp {
        lang: crate::Lang::ZhCn,
        show_settings: true,
        font_page: true,
        font_roles: crate::fonts::Profile::with_prose(crate::fonts::Choice {
            family: "示例 H0中".into(),
            path: "test.ttf".into(),
            index: 0,
        }),
        ..Default::default()
    };
    app.font_scan.seed(vec![]);
    app.new_document();
    app.active_mut().unwrap().path = if cfg!(windows) {
        r"C:\路径 H0中.txt"
    } else {
        "/路径 H0中.txt"
    }
    .into();
    let mut draw = || {
        ctx.run(input(1.25), |ctx| {
            app.status_bar(ctx, &crate::DARK);
            app.settings_window(ctx, &crate::DARK);
        })
    };
    for _ in 0..3 {
        draw();
    }
    let out = draw();
    painted(&out, "路径 H0中.txt");
    painted(&out, "示例 H0中");
}

#[test]
fn plain_and_windowed_editors_keep_cursor_and_highlight_geometry() {
    let Some(ctx) = context() else { return };
    for large in [false, true] {
        let mut app = crate::LiteTextApp {
            vertical_tabs: false,
            ..Default::default()
        };
        app.new_document();
        let file = app.active_mut().unwrap();
        let source = "记录 H0中 版本 v2.0\n".repeat(if large { 20_000 } else { 6 });
        file.name = "文件 H0中.txt".into();
        file.draft_text = Some(source.clone());
        file.sync_draft();
        file.editor_state.pending_selection = Some(3..6);
        file.editor_state.font_size = 14.;
        let mut raw = None;
        let mut draw = || {
            ctx.run(input(1.25), |ctx| {
                app.top_bar(ctx, &crate::DARK);
                app.status_bar(ctx, &crate::DARK);
                CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        app.active_mut().unwrap(),
                        &crate::DARK,
                        true,
                        crate::Lang::ZhCn,
                    );
                    let layer = ui.layer_id();
                    raw = ctx.graphics(|graphics| {
                        graphics
                            .get(layer)?
                            .all_entries()
                            .find_map(|s| match &s.shape {
                                Shape::Text(t) if t.galley.text().starts_with("记录 H0中") => {
                                    Some(t.galley.clone())
                                }
                                _ => None,
                            })
                    });
                });
            })
        };
        for _ in 0..3 {
            draw();
        }
        let out = draw();
        painted(&out, "文件 H0中.txt");
        let actual = painted(&out, "记录 H0中");
        let raw = raw.unwrap();
        assert_eq!(actual.rect, raw.rect);
        assert_eq!(actual.rows.len(), raw.rows.len());
        let (a, b) = (&actual.rows[0], &raw.rows[0]);
        assert_eq!(a.rect, b.rect);
        for (left, right) in a.glyphs.iter().zip(&b.glyphs) {
            assert_eq!(left.pos, right.pos);
            assert_eq!(left.advance_width, right.advance_width);
        }
        let glyphs = a.visuals.glyph_vertex_range.clone();
        for (i, (left, right)) in a
            .visuals
            .mesh
            .vertices
            .iter()
            .zip(&b.visuals.mesh.vertices)
            .enumerate()
        {
            assert_eq!(left.pos.x, right.pos.x);
            if !glyphs.contains(&i) {
                assert_eq!(left, right);
            }
        }
        let file = app.active().unwrap();
        assert_eq!(file.draft_text.as_deref(), Some(source.as_str()));
        assert_eq!(file.editor_state.large.active, large);
        assert_eq!(file.editor_state.selected_characters, 3);
        if large {
            assert!(file.editor_state.large.laid_out_bytes < 4096);
        }
    }
}
