//! Opt-in, headless captures of the real merge and conflict UIs (not hand-drawn mock-ups).
use super::*;
use std::collections::HashMap;

pub(crate) struct CpuTexture {
    size: [usize; 2],
    pixels: Vec<egui::Color32>,
}

pub(crate) fn update_textures(
    textures: &mut HashMap<egui::TextureId, CpuTexture>,
    delta: &egui::TexturesDelta,
) {
    for (id, update) in &delta.set {
        let size = update.image.size();
        let pixels = match &update.image {
            egui::ImageData::Color(image) => image.pixels.clone(),
            egui::ImageData::Font(image) => image.srgba_pixels(None).collect(),
        };
        if let Some([x, y]) = update.pos {
            let atlas = textures.get_mut(id).expect("partial update needs an atlas");
            assert!(x + size[0] <= atlas.size[0] && y + size[1] <= atlas.size[1]);
            for row in 0..size[1] {
                let dest = (y + row) * atlas.size[0] + x;
                atlas.pixels[dest..dest + size[0]]
                    .copy_from_slice(&pixels[row * size[0]..(row + 1) * size[0]]);
            }
        } else {
            textures.insert(*id, CpuTexture { size, pixels });
        }
    }
}

fn sample(texture: &CpuTexture, uv: egui::Pos2) -> [f32; 4] {
    // egui's font atlas uses linear filtering and clamp-to-edge addressing.
    let x = (uv.x * texture.size[0] as f32 - 0.5).clamp(0.0, (texture.size[0] - 1) as f32);
    let y = (uv.y * texture.size[1] as f32 - 0.5).clamp(0.0, (texture.size[1] - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = (
        (x0 + 1).min(texture.size[0] - 1),
        (y0 + 1).min(texture.size[1] - 1),
    );
    let (tx, ty) = (x.fract(), y.fract());
    let mut result = [0.0; 4];
    for (px, py, weight) in [
        (x0, y0, (1.0 - tx) * (1.0 - ty)),
        (x1, y0, tx * (1.0 - ty)),
        (x0, y1, (1.0 - tx) * ty),
        (x1, y1, tx * ty),
    ] {
        let color = texture.pixels[py * texture.size[0] + px].to_array();
        for (channel, value) in result.iter_mut().enumerate() {
            *value += f32::from(color[channel]) / 255.0 * weight;
        }
    }
    result
}

fn edge(a: egui::Pos2, b: egui::Pos2, p: egui::Pos2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

fn inside(value: f32, a: egui::Pos2, b: egui::Pos2) -> bool {
    // Top-left coverage makes adjacent triangles share an edge exactly once.
    value > 0.0 || (value == 0.0 && (b.y < a.y || (b.y == a.y && b.x > a.x)))
}

pub(crate) fn rasterize(
    primitives: &[egui::ClippedPrimitive],
    textures: &HashMap<egui::TextureId, CpuTexture>,
) -> image::RgbaImage {
    let mut image = image::RgbaImage::from_pixel(1200, 800, image::Rgba([24, 26, 31, 255]));
    for primitive in primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive else {
            panic!("unexpected GPU callback in the merge UI");
        };
        let texture = textures
            .get(&mesh.texture_id)
            .expect("mesh texture uploaded");
        let clip = primitive.clip_rect.intersect(egui::Rect::from_min_max(
            egui::Pos2::ZERO,
            egui::pos2(1200.0, 800.0),
        ));
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let mut vertices = [
                mesh.vertices[triangle[0] as usize],
                mesh.vertices[triangle[1] as usize],
                mesh.vertices[triangle[2] as usize],
            ];
            let mut area = edge(vertices[0].pos, vertices[1].pos, vertices[2].pos);
            if area == 0.0 {
                continue;
            }
            if area < 0.0 {
                vertices.swap(1, 2);
                area = -area;
            }
            let [a, b, c] = vertices;
            let bounds =
                egui::Rect::from_min_max(a.pos.min(b.pos).min(c.pos), a.pos.max(b.pos).max(c.pos))
                    .intersect(clip);
            if !bounds.is_positive() {
                continue;
            }
            let colors = [a.color.to_array(), b.color.to_array(), c.color.to_array()];
            for y in bounds.min.y.floor().max(0.0) as u32..bounds.max.y.ceil().min(800.0) as u32 {
                for x in
                    bounds.min.x.floor().max(0.0) as u32..bounds.max.x.ceil().min(1200.0) as u32
                {
                    let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                    if !clip.contains(p) {
                        continue;
                    }
                    let values = [
                        edge(b.pos, c.pos, p),
                        edge(c.pos, a.pos, p),
                        edge(a.pos, b.pos, p),
                    ];
                    if !inside(values[0], b.pos, c.pos)
                        || !inside(values[1], c.pos, a.pos)
                        || !inside(values[2], a.pos, b.pos)
                    {
                        continue;
                    }
                    let weights = values.map(|value| value / area);
                    let uv = egui::pos2(
                        a.uv.x * weights[0] + b.uv.x * weights[1] + c.uv.x * weights[2],
                        a.uv.y * weights[0] + b.uv.y * weights[1] + c.uv.y * weights[2],
                    );
                    let texel = sample(texture, uv);
                    let mut source = [0.0; 4];
                    for (channel, value) in source.iter_mut().enumerate() {
                        *value = texel[channel]
                            * (0..3)
                                .map(|i| f32::from(colors[i][channel]) / 255.0 * weights[i])
                                .sum::<f32>();
                    }
                    // Both egui vertex colors and atlas texels are premultiplied.
                    let dest = image.get_pixel_mut(x, y);
                    for (channel, value) in dest.0[..3].iter_mut().enumerate() {
                        *value = ((source[channel] + f32::from(*value) / 255.0 * (1.0 - source[3]))
                            .clamp(0.0, 1.0)
                            * 255.0)
                            .round() as u8;
                    }
                }
            }
        }
    }
    image
}

#[test]
#[ignore = "explicit visual capture; writes /tmp/litetext-three-pane.png"]
fn capture_three_pane_merge() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("merge-demo.rs");
    let current = "// Pricing service - current working copy\n\nfn total_price(quantity: u32) -> u32 {\n    let unit_price = 120;\n    let discount = 10;\n    quantity * unit_price - discount\n}\n\nfn main() {\n    let quantity = 3;\n    println!(\"Total: {}\", total_price(quantity));\n}\n\n// Local note: preserve the existing API.\n";
    let disk = "// Pricing service - updated on disk\n\nfn total_price(quantity: u32) -> u32 {\n    let unit_price = 135;\n    let discount = 15;\n    quantity * unit_price - discount\n}\n\nfn main() {\n    let quantity = 5;\n    println!(\"Total: {}\", total_price(quantity));\n}\n\n// Disk note: reviewed the new pricing.\n";
    std::fs::write(&path, current).unwrap();
    let mut app = super::tests::app(directory.path());
    app.lang = Lang::En;
    app.open_paths(vec![path.clone()]);
    std::fs::write(&path, disk).unwrap();
    linkage::check(app.active_mut().unwrap(), true);
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(1.0);
    ctx.set_visuals(egui::Visuals::dark());
    app.open_external_diff(&ctx, app.active_id.unwrap());
    super::tests::poll(&mut app);
    let snapshot = app.external_diff.snapshot.as_mut().unwrap();
    let Content::Lines(diff) = &snapshot.content else {
        panic!("expected demo diff")
    };
    let plan = snapshot.plan.as_mut().unwrap();
    plan.choose_all(Side::Left);
    // Adopt the disk heading and price, but retain local discount/API notes.
    for source_line in [0usize, 3] {
        let row = diff
            .rows
            .iter()
            .position(|row| row.changed && row.right == Some(source_line))
            .unwrap();
        plan.choose_range(row..=row, Side::Right, true).unwrap();
        plan.choose_range(row..=row, Side::Left, false).unwrap();
    }
    assert_eq!(plan.unresolved(), 0);
    let mut textures = HashMap::new();
    for frame in 0..4 {
        let output = super::tests::draw(&mut app, &ctx, &crate::DARK);
        assert_eq!(ctx.pixels_per_point(), 1.0);
        update_textures(&mut textures, &output.textures_delta);
        let primitives = ctx.tessellate(output.shapes, 1.0);
        if frame == 3 {
            assert!(!primitives.is_empty());
            let image = rasterize(&primitives, &textures);
            image.save("/tmp/litetext-three-pane.png").unwrap();
            eprintln!("Captured real egui merge meshes: /tmp/litetext-three-pane.png (1200 x 800)");
        }
        for id in output.textures_delta.free {
            textures.remove(&id);
        }
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), disk);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(current));
}

/// Only the editor backdrop is illustrative; notices and dialogs below are
/// painted by the app's actual production methods.
fn conflict_capture_background(ctx: &egui::Context, app: &LiteTextApp) {
    let pal = &crate::LIGHT;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(pal.bg_panel).inner_margin(28.0))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("LiteText").size(20.0).strong());
                ui.add_space(28.0);
                ui.label(egui::RichText::new("document.txt  ·  未保存").color(pal.accent));
            });
            ui.add_space(20.0);
            ui.separator();
            ui.add_space(24.0);
            ui.label(
                egui::RichText::new("当前工作区")
                    .size(12.0)
                    .color(pal.text_faint),
            );
            ui.add_space(18.0);
            if let Some(file) = app.active() {
                for (number, line) in file
                    .draft_text
                    .as_deref()
                    .unwrap_or_default()
                    .lines()
                    .enumerate()
                {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [32.0, 27.0],
                            egui::Label::new(
                                egui::RichText::new(format!("{:>2}", number + 1))
                                    .monospace()
                                    .color(pal.text_faint),
                            ),
                        );
                        ui.label(egui::RichText::new(line).size(16.0).color(pal.text_main));
                    });
                }
            }
        });
}

fn capture_conflict_ui(app: &mut LiteTextApp, overwrite: bool, output_path: &str) {
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(1.0);
    ctx.set_fonts(crate::build_font_definitions());
    crate::apply_style(&ctx, &crate::LIGHT);
    let mut textures = HashMap::new();
    const FRAMES: usize = 10;
    for frame in 0..FRAMES {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                time: Some(frame as f64 / 10.0),
                ..Default::default()
            },
            |ctx| {
                conflict_capture_background(ctx, app);
                if overwrite {
                    app.file_dialogs(ctx);
                } else {
                    app.external_file_notifications(ctx);
                }
            },
        );
        assert_eq!(ctx.pixels_per_point(), 1.0);
        update_textures(&mut textures, &output.textures_delta);
        let primitives = ctx.tessellate(output.shapes, 1.0);
        if frame + 1 == FRAMES {
            assert!(!primitives.is_empty());
            let image = rasterize(&primitives, &textures);
            assert_eq!(image.dimensions(), (1200, 800));
            image.save(output_path).unwrap();
            eprintln!("已绘制真实 egui 冲突界面：{output_path}（1200 × 800）");
        }
        for id in output.textures_delta.free {
            textures.remove(&id);
        }
    }
}

#[test]
#[ignore = "手动界面捕获；输出 /tmp/litetext-conflict-notice.png 与 /tmp/litetext-overwrite-dialog.png"]
fn capture_conflict_dialogs() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("document.txt");
    let original = "项目记录\n原始磁盘内容\n";
    let local = "项目记录\n这是本地工作草稿，保留了我刚刚完成的修改。\n确认后，将当前工作区内容保存到原文件。\n";
    let external = "项目记录\n其他编辑器已更新磁盘上的内容。\n";
    std::fs::write(&path, original).unwrap();
    let mut app = super::tests::app(directory.path());
    app.lang = Lang::ZhCn;
    app.workspace_theme.preset = crate::workspace_theme::Preset::LightPlus;
    app.open_paths(vec![path.clone()]);
    let id = app.active_id.unwrap();
    let file = app.active_mut().unwrap();
    file.draft_text = Some(local.into());
    file.sync_draft();
    std::fs::write(&path, external).unwrap();
    linkage::check(file, true);
    linkage::retain(file);
    file.disk.notice_dismissed = false;
    assert_eq!(file.disk.pending, Some(linkage::External::Changed));
    assert!(file.disk.retained);

    capture_conflict_ui(&mut app, false, "/tmp/litetext-conflict-notice.png");
    assert!(app.pending_save.is_none());
    assert!(!app.save_file(id));
    assert_eq!(
        app.pending_save.as_ref().unwrap().expected,
        external.as_bytes()
    );
    capture_conflict_ui(&mut app, true, "/tmp/litetext-overwrite-dialog.png");

    // Capturing must neither confirm an overwrite nor mutate either version.
    assert!(app.pending_save.is_some());
    assert_eq!(std::fs::read_to_string(path).unwrap(), external);
    assert_eq!(app.active().unwrap().draft_text.as_deref(), Some(local));
    assert_eq!(app.active().unwrap().saved_bytes, original.as_bytes());
}

#[test]
#[ignore = "手动设置材质捕获；输出 /tmp/litetext-settings-{light,dark,theme,narrow}.png"]
fn capture_settings_material() {
    for (preset, lang, theme_page, size, output_path) in [
        (
            crate::workspace_theme::Preset::LightPlus,
            Lang::ZhCn,
            false,
            [1200, 800],
            "/tmp/litetext-settings-font.png",
        ),
        (
            crate::workspace_theme::Preset::DarkPlus,
            Lang::En,
            false,
            [760, 800],
            "/tmp/litetext-settings-font-fallback.png",
        ),
        (
            crate::workspace_theme::Preset::DarkPlus,
            Lang::ZhCn,
            true,
            [1200, 800],
            "/tmp/litetext-settings-theme-dark.png",
        ),
        (
            crate::workspace_theme::Preset::LightPlus,
            Lang::En,
            true,
            [420, 760],
            "/tmp/litetext-settings-theme-narrow.png",
        ),
        (
            crate::workspace_theme::Preset::LightPlus,
            Lang::ZhCn,
            false,
            [1200, 800],
            "/tmp/litetext-settings-light.png",
        ),
        (
            crate::workspace_theme::Preset::DarkPlus,
            Lang::ZhCn,
            false,
            [1200, 800],
            "/tmp/litetext-settings-dark.png",
        ),
        (
            crate::workspace_theme::Preset::LightPlus,
            Lang::ZhCn,
            true,
            [1200, 800],
            "/tmp/litetext-settings-theme.png",
        ),
        (
            crate::workspace_theme::Preset::LightPlus,
            Lang::En,
            false,
            [420, 760],
            "/tmp/litetext-settings-narrow.png",
        ),
    ] {
        // No file is opened, preferences are never saved, and terminal discovery
        // is already satisfied. The only writes are the requested PNG captures.
        let mut app = LiteTextApp {
            lang,
            show_settings: true,
            workspace_theme_page: theme_page,
            terminal_installed: Some(vec![]),
            ..Default::default()
        };
        app.workspace_theme.preset = preset;
        let pal = app.workspace_theme.palette(None);
        app.applied = Some(pal);
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.0);
        ctx.set_fonts(crate::build_font_definitions());
        crate::apply_style(&ctx, &pal);
        if output_path.contains("settings-font") {
            app.font_page = true;
            app.font_scan.seed(vec![]);
            if output_path.contains("fallback") {
                app.workspace_font = Some(crate::fonts::Choice {
                    family: "Unavailable font".into(),
                    path: std::env::temp_dir().join("litetext-preview-font-does-not-exist.ttf"),
                    index: 0,
                });
            }
            crate::fonts::apply(&ctx, app.workspace_font.as_ref());
        }
        let mut textures = HashMap::new();
        const FRAMES: usize = 10;
        for frame in 0..FRAMES {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    time: Some(frame as f64 / 10.0),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(pal.bg_window).inner_margin(28.0))
                        .show(ctx, |ui| {
                            ui.label(
                                egui::RichText::new("LiteText")
                                    .size(20.0)
                                    .strong()
                                    .color(pal.text_main),
                            );
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new(if lang == Lang::ZhCn {
                                    "工作区设置"
                                } else {
                                    "Workspace settings"
                                })
                                .size(13.0)
                                .color(pal.text_faint),
                            );
                        });
                    // Render the production settings home or theme subpage;
                    // no mock controls or hand-painted dialog material.
                    app.settings_window(ctx, &pal);
                },
            );
            assert_eq!(ctx.pixels_per_point(), 1.0);
            assert!(app.show_settings);
            assert_eq!(app.workspace_theme_page, theme_page);
            update_textures(&mut textures, &output.textures_delta);
            let primitives = ctx.tessellate(output.shapes, 1.0);
            if frame + 1 == FRAMES {
                assert!(!primitives.is_empty());
                let rendered = rasterize(&primitives, &textures);
                // The shared renderer has a 1200 × 800 canvas. Narrow captures
                // use the real smaller viewport above and crop unused canvas,
                // never rescale the controls or simulate responsive layout.
                let image = image::imageops::crop_imm(&rendered, 0, 0, size[0], size[1]).to_image();
                assert_eq!(image.dimensions(), (size[0], size[1]));
                image.save(output_path).unwrap();
                eprintln!(
                    "已绘制真实 egui 设置界面：{output_path}（{} × {}）",
                    size[0], size[1]
                );
            }
            for id in output.textures_delta.free {
                textures.remove(&id);
            }
        }
        assert!(app.files.is_empty());
        assert!(app.io_error.is_none());
        assert!(app.terminal_installed.as_ref().unwrap().is_empty());
    }
}
