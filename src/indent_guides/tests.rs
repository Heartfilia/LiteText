use super::*;
use egui::{Color32, FontId, Pos2, vec2};

fn layout(text: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let ctx = egui::Context::default();
    let mut result = None;
    let _ = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let font = FontId::monospace(14.);
            let mut job =
                egui::text::LayoutJob::simple(text.into(), font.clone(), Color32::WHITE, width);
            job.wrap.break_anywhere = true;
            crate::typography::Spacing::Comfortable
                .metrics(ui, &font)
                .apply(&mut job);
            result = Some(ui.painter().layout_job(job));
        });
    });
    result.unwrap()
}

fn lines(g: &egui::Galley, view: Rect) -> Vec<(f32, f32, f32)> {
    let mut result = Vec::new();
    spans(&g.rows, view, g.text(), false, |x, top, bottom| {
        result.push((x, top, bottom))
    });
    result.sort_by(|a, b| a.0.total_cmp(&b.0));
    result
}

#[test]
fn guides_follow_parent_glyphs_across_blanks_tabs_and_dedents() {
    let g = layout(
        "root\r\n  first\r\n\r\n    child\r\n    sibling\r\n  next\r\nend\r\n\titem\r\n\t\tvalue\r\ndone",
        f32::INFINITY,
    );
    let row = &g.rows;
    let y = |i: usize| row[i].rect.top();
    let x = row[1].glyphs[2].pos.x;
    let tab = row[7].glyphs[1].pos.x;
    assert_eq!(
        lines(&g, g.rect),
        vec![
            (0., y(1), y(6)),
            (0., y(7), y(9)),
            (x, y(2), y(5)),
            (tab, y(8), y(9)),
        ]
    );
    let view = Rect::from_min_max(pos2(1., y(3) + 3.), pos2(x + 2., y(4) + 5.));
    assert_eq!(lines(&g, view), vec![(x, view.top(), view.bottom())]);
}

#[test]
fn soft_wraps_and_partial_long_lines_never_get_guides_through_text() {
    let g = layout("root\n  abcdefghijklmnopqrstuvwxyz\n  more\nend", 90.);
    let row = &g.rows;
    let next = row.len() - 2;
    assert!(next > 2);
    assert_eq!(
        lines(&g, g.rect),
        vec![
            (0., row[1].rect.top(), row[1].rect.bottom()),
            (0., row[next].rect.top(), row[next].rect.bottom()),
        ]
    );
    let fragment = layout("    spaces in the middle\nend", f32::INFINITY);
    spans(
        &fragment.rows,
        fragment.rect,
        fragment.text(),
        true,
        |_, _, _| panic!("partial row is not an indent"),
    );
}

#[test]
#[ignore = "set LT_VIS to capture the text toolbar and guides offscreen"]
fn preview_indent_guides() {
    use crate::external_diff::visual_tests::{rasterize, update_textures};
    let dir = std::path::PathBuf::from(std::env::var_os("LT_VIS").unwrap());
    let sample = r#"{
  "订单编号": "LT-1024",
  "收件地址": {
    "城市": "上海",
    "配送方式": "次日达"
  },
  "商品明细": [
    {
      "名称": "A5 笔记本",
      "数量": 3,
      "单价": 12.50
    },
    {
      "名称": "钢笔",
      "数量": 1
    }
  ],
  "状态": "已发货"
}"#;
    for (name, dark) in [("dark", true), ("light", false)] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = crate::LiteTextApp {
            vertical_tabs: false,
            multiline_tabs: false,
            lang: crate::Lang::ZhCn,
            ..Default::default()
        };
        app.new_document();
        let theme = app.workspace_theme.clone();
        let pal = theme.palette(Some(if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        }));
        crate::apply_style(&ctx, &pal);
        let file = app.active_mut().unwrap();
        file.name = "订单明细.json".into();
        file.language_override = Some("JSON".into());
        file.draft_text = Some(sample.into());
        file.sync_draft();
        file.editor_state.tools.indent_guides = true;
        crate::workspace_theme::configure(file, &theme, dark);
        let mut textures = Default::default();
        for n in 0..5 {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 480.))),
                    time: Some(0.1 * n as f64),
                    ..Default::default()
                },
                |ctx| {
                    app.top_bar(ctx, &pal);
                    app.status_bar(ctx, &pal);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(pal.bg_window))
                        .show(ctx, |ui| {
                            crate::draft_editor(
                                ui,
                                app.active_mut().unwrap(),
                                &pal,
                                false,
                                crate::Lang::ZhCn,
                            );
                        });
                },
            );
            update_textures(&mut textures, &out.textures_delta);
            if n == 4 {
                let image = rasterize(&ctx.tessellate(out.shapes, 1.), &textures);
                image::imageops::crop_imm(&image, 0, 0, 760, 480)
                    .to_image()
                    .save(dir.join(format!("indent-guides-{name}.png")))
                    .unwrap();
            }
        }
    }
}
