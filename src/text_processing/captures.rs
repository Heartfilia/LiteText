use super::*;
use crate::{
    data_tools::Tool,
    external_diff::visual_tests::{rasterize, update_textures},
};

#[test]
#[ignore = "manual review: set LT_VIS to an output directory"]
fn preview_tool_windows() {
    let dir = std::env::var_os("LT_VIS").expect("set LT_VIS to a screenshot directory");
    let dir = std::path::PathBuf::from(dir);
    for (index, name) in [
        "lines",
        "search",
        "json",
        "data",
        "selection",
        "advanced",
        "folder",
        "logs",
        "csv",
        "time",
        "path",
        "tree",
        "compare",
        "diff",
        "narrow",
        "english",
        "custom",
        "nord",
        "narrow-en",
        "path-narrow",
        "folder-narrow",
        "compare-narrow",
        "hover",
        "floating-light",
        "floating-dark",
    ]
    .into_iter()
    .enumerate()
    {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        ctx.set_pixels_per_point(1.);
        let mut textures = std::collections::HashMap::new();
        let mut time = 1.;
        let mut theme = crate::workspace_theme::WorkspaceTheme::default();
        if name == "nord" {
            theme.preset = crate::workspace_theme::Preset::Nord;
        }
        if name == "custom" {
            let mut c = theme.colors(true);
            c.background = egui::Color32::from_rgb(30, 18, 41);
            c.keyword = egui::Color32::from_rgb(205, 150, 254);
            theme.custom = Some(c);
        }
        let pal = theme.palette(Some(if index % 2 == 0 {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        }));
        let wide = if name.contains("narrow") { 450. } else { 1200. };
        crate::apply_style(&ctx, &pal);
        let mut app = LiteTextApp {
            lang: if matches!(name, "english" | "narrow-en" | "folder-narrow") {
                Lang::En
            } else {
                Lang::ZhCn
            },
            ..Default::default()
        };
        app.new_document();
        let text = match name {
            "csv" => "名称,价格,数量,分类\n墨水,12,7,文具\n笔记本,32,15,文具\n".to_owned(),
            "logs" | "nord" => concat!(
                "2026-12-16 10:56:20 INFO  Opened file\n",
                "2026-12-16 10:56:22 ERROR Connection lost\n",
                "2026-12-16 10:56:24 WARN  Reconnecting…\n"
            )
            .repeat(5),
            _ => r#"{"items":[1,2,3],"number":22,"price":55,"city":"上海","label":"工具"}"#
                .to_owned(),
        };
        let f = app.active_mut().unwrap();
        f.name = match name {
            "csv" => "商品.csv",
            "logs" | "nord" => "server.log",
            "compare-narrow" => "一份很长的文件名用于检查窄窗口下的标签选择器.json",
            _ => "示例数据.json",
        }
        .into();
        f.draft_text = Some(text);
        f.sync_draft();
        match name {
            "advanced" => app.open_advanced_search(),
            "folder" | "folder-narrow" => app.open_folder_search(),
            "logs" | "nord" => app.open_data(&ctx, Tool::Logs),
            "csv" => app.open_data(&ctx, Tool::Csv),
            "time" => app.open_data(&ctx, Tool::Time),
            "path" | "path-narrow" => app.open_data(&ctx, Tool::Json),
            "tree" | "compare" | "compare-narrow" => app.open_json_view(&ctx, name != "tree"),
            "diff" => app.text_diff.open = true,
            "floating-light" | "floating-dark" => app.text_processing.view = View::Floating,
            _ => {
                app.text_processing.open();
                app.text_processing.page = match name {
                    "search" => Page::Search,
                    "json" | "custom" | "hover" => Page::Json,
                    "data" => Page::Data,
                    "selection" => Page::Selection,
                    _ => Page::Text,
                };
            }
        }
        let mut events = vec![];
        for n in 0..8 {
            time += 0.10;
            let output = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    events: std::mem::take(&mut events),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(wide, 800.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(pal.bg_window))
                        .show(ctx, |ui| {
                            app.show_table_workspace(ui, &pal);
                        });
                    app.text_processing_window(ctx, &pal);
                    app.advanced_search_window(ctx, &pal);
                    app.folder_search_window(ctx, &pal);
                    app.data_window(ctx, &pal);
                    app.json_view_window(ctx, &pal);
                    app.text_diff_window(ctx, &pal);
                },
            );
            update_textures(&mut textures, &output.textures_delta);
            if name == "hover" && n == 4 {
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == "JSON 树形视图" => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap();
                events.push(egui::Event::PointerMoved(pos));
            }
            if n == 7 {
                let p = ctx.tessellate(output.shapes, 1.);
                rasterize(&p, &textures)
                    .save(dir.join(format!("{name}.png")))
                    .unwrap();
            }
            for id in &output.textures_delta.free {
                textures.remove(id);
            }
        }
    }
}
