//! Render a single window at different backing scales without opening native windows.
use super::*;
use crate::external_diff::visual_tests::{rasterize, update_textures};
use egui::{Pos2, ViewportId};
use std::collections::HashMap;

fn screen(scale: f32) -> egui::RawInput {
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(398., 334.))),
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    input
}

#[test]
fn font_uploads_follow_the_display_and_only_touch_new_glyphs() {
    let ctx = egui::Context::default();
    ctx.options_mut(|o| o.preload_font_glyphs = false);
    crate::typography::install_font_rendering(&ctx);
    let draw = |scale, text: &str| {
        let frame = ctx.run(screen(scale), |ctx| {
            ctx.layer_painter(egui::LayerId::background()).text(
                Pos2::ZERO,
                egui::Align2::LEFT_TOP,
                text,
                FontId::monospace(14.),
                Color32::WHITE,
            );
        });
        frame
            .textures_delta
            .set
            .into_iter()
            .find(|(id, _)| *id == egui::TextureId::default())
            .map(|(_, delta)| delta)
    };
    let first = draw(1., "LT-1").unwrap();
    let raw = ctx.fonts(|f| f.image());
    let egui::ImageData::Font(corrected) = &first.image else {
        panic!()
    };
    assert!(raw != *corrected);
    assert_eq!(corrected[(0, 0)], 1.);
    let atlas = ctx.fonts(|f| f.texture_atlas());
    for disc in atlas.lock().prepared_discs() {
        let min = disc.uv.min.to_vec2() * vec2(raw.width() as f32, raw.height() as f32);
        let origin = [min.x.round() as usize, min.y.round() as usize];
        let size = [disc.w as usize; 2];
        assert!(raw.region(origin, size) == corrected.region(origin, size));
    }
    assert!(draw(1., "LT-1").is_none());
    let patch = draw(1., "LT-1024").unwrap();
    let pos = patch.pos.expect("new digits only need a partial upload");
    let size = patch.image.size();
    let raw_patch = ctx.fonts(|f| f.image().region(pos, size));
    assert!(patch.image != egui::ImageData::Font(raw_patch));
    for scale in [1.25, 1.5, 2.] {
        let original = draw(scale, "LT-1024").unwrap();
        assert!(original.image == egui::ImageData::Font(ctx.fonts(|f| f.image())));
    }
    let _ = draw(1., "LT-1");
    let restored = draw(1., "LT-1024").unwrap();
    let egui::ImageData::Font(full) = restored.image else {
        panic!()
    };
    assert!(restored.pos.is_none());
    assert!(egui::ImageData::Font(full.region(pos, size)) == patch.image);
    assert!(draw(1., "LT-1024").is_none());
}

fn sample(ui: &Ui, before: bool) {
    let caption = if before {
        supersampled_caption
    } else {
        caption_galley
    };
    let p = ui.painter();
    for (row, pal) in [&crate::DARK, &crate::LIGHT].into_iter().enumerate() {
        let y = 167. * row as f32;
        let at = |dy| egui::pos2(18., y + dy);
        p.rect_filled(
            Rect::from_min_size(egui::pos2(0., y), vec2(398., 167.)),
            0,
            pal.bg_panel,
        );
        let title = if ui.pixels_per_point() == 2. {
            "2×"
        } else if before {
            "调整前"
        } else {
            "调整后"
        };
        p.text(
            at(13.),
            egui::Align2::LEFT_TOP,
            title,
            FontId::proportional(15.),
            pal.accent,
        );
        for (size, dy, label) in [
            (13., 41., "文件    编辑    视图    内容处理工具    系统设置"),
            (14., 65., "工作区字体    搜索与替换    CSV / TSV"),
        ] {
            let g = caption(ui, label, FontId::proportional(size), pal.text_main, 362.);
            p.galley(at(dy), g, pal.text_main);
        }
        let font = FontId::monospace(14.);
        let metrics = crate::typography::Spacing::Comfortable.metrics(ui, &font);
        let mut job = egui::text::LayoutJob::simple(
            "订单编号 LT-1024  状态：已发货\n[10:24:08] INFO  status=200  128 ms\n字体清晰度测试：黑白灰  AaBb 012345".into(),
            font, pal.text_main, f32::INFINITY,
        );
        metrics.apply(&mut job);
        p.galley(at(93.), p.layout_job(job), pal.text_main);
    }
}

#[test]
#[ignore = "set LT_VIS for an offscreen display-scale comparison"]
fn preview_display_sampling() {
    let dir = std::path::PathBuf::from(std::env::var_os("LT_VIS").unwrap());
    let mut comparison = image::RgbaImage::new(796, 334);
    let mut high_dpi = None;
    for before in [true, false] {
        let ctx = egui::Context::default();
        if before {
            // Compare the sampling paths with identical optical alignment.
            crate::typography::install_alignment(&ctx);
            ctx.set_fonts(crate::build_font_definitions());
        } else {
            crate::setup_fonts(&ctx);
        }
        let mut textures = HashMap::new();
        let mut initial = None;
        for scale in [1., 2., 1.] {
            let mut mesh = Vec::new();
            // Let egui retire the previous display's atlas before capture.
            for _ in 0..2 {
                let output = ctx.run(screen(scale), |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| sample(ui, before));
                });
                assert_eq!(output.pixels_per_point, scale);
                update_textures(&mut textures, &output.textures_delta);
                mesh = ctx.tessellate(output.shapes, scale);
            }
            // The CPU rasterizer expects physical coordinates.
            for clipped in &mut mesh {
                clipped.clip_rect = scale * clipped.clip_rect;
                if let egui::epaint::Primitive::Mesh(mesh) = &mut clipped.primitive {
                    for v in &mut mesh.vertices {
                        v.pos = v.pos * scale;
                    }
                }
            }
            let image = rasterize(&mesh, &textures);
            let image = image::imageops::crop_imm(
                &image,
                0,
                0,
                (398. * scale) as u32,
                (334. * scale) as u32,
            )
            .to_image();
            if scale == 1. {
                if let Some(first) = &initial {
                    assert!(first == &image, "returning from 2× changed the 1× render");
                }
                image::imageops::replace(&mut comparison, &image, if before { 0 } else { 398 }, 0);
                initial = Some(image);
            } else if before {
                high_dpi = Some(image);
            } else {
                assert!(high_dpi.as_ref() == Some(&image), "2× output changed");
            }
        }
    }
    comparison.save(dir.join("typography-1x.png")).unwrap();
}
