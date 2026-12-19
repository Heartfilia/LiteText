//! At 1× a thin stroke can consist almost entirely of antialiased edge
//! pixels. Increase their contrast slightly, without moving glyphs or
//! changing the cached outlines, metrics or document layout.
use eframe::egui::{self, Context, TextureId, epaint::ImageDelta};

pub(crate) fn install_font_rendering(ctx: &Context) {
    ctx.on_end_pass("litetext_font_contrast", std::sync::Arc::new(upload));
}

#[derive(Clone, Copy, Default)]
enum Atlas {
    #[default]
    Ready,
    SharedOrHighDpi,
    Restore,
}

fn upload(ctx: &Context) {
    // egui 0.31 replaces the pending upload with its own full image while
    // multiple scales coexist (including the pass that switches screens).
    // Leave shared views to egui and restore once on the next stable pass.
    let native = ctx.input(|i| {
        i.pixels_per_point() == 1.
            && i.raw
                .viewports
                .values()
                .all(|v| v.native_pixels_per_point == i.viewport().native_pixels_per_point)
    });
    let previous = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Atlas>(egui::Id::new("font_contrast_atlas"));
        let previous = *state;
        *state = if !native {
            Atlas::SharedOrHighDpi
        } else if matches!(previous, Atlas::SharedOrHighDpi) {
            Atlas::Restore
        } else {
            Atlas::Ready
        };
        previous
    });
    if !native {
        return;
    }
    if matches!(previous, Atlas::SharedOrHighDpi) {
        ctx.request_repaint();
        return;
    }

    // Consume the same dirty rectangle egui would upload at end_pass. On
    // cached frames this is None; the source atlas always stays unmodified.
    let atlas = ctx.fonts(|f| f.texture_atlas());
    let mut atlas = atlas.lock();
    let mut delta = match (previous, atlas.take_delta()) {
        (Atlas::Restore, None | Some(ImageDelta { pos: Some(_), .. })) => ImageDelta::full(
            atlas.image().clone(),
            egui::epaint::TextureAtlas::texture_options(),
        ),
        (_, Some(delta)) => delta,
        (_, None) => return,
    };
    let reserved = reserved_area(&atlas);
    drop(atlas);
    if let egui::ImageData::Font(image) = &mut delta.image {
        let [x, y] = delta.pos.unwrap_or_default();
        for (index, row) in image.pixels.chunks_exact_mut(image.size[0]).enumerate() {
            let skip = if y + index < reserved[1] {
                reserved[0].saturating_sub(x)
            } else {
                0
            };
            for value in row.iter_mut().skip(skip) {
                let c = value.clamp(0., 1.);
                // Smooth, monotone curve around ~60% opacity after epaint's
                // 0.55 gamma. Preserve both transparent and solid pixels.
                *value = c + 1.4 * c * (1. - c) * (c - 0.4);
            }
        }
    }
    ctx.tex_manager().write().set(TextureId::default(), delta);
}

fn reserved_area(atlas: &egui::epaint::TextureAtlas) -> [usize; 2] {
    // The font texture also contains WHITE_UV and the small antialiased
    // discs used for vector drawing. Exclude that rectangle from the curve.
    let [w, h] = atlas.size();
    let mut reserved = [1, 1];
    for disc in atlas.prepared_discs() {
        reserved[0] = reserved[0].max((disc.uv.max.x * w as f32).round() as usize);
        reserved[1] = reserved[1].max((disc.uv.max.y * h as f32).round() as usize);
    }
    reserved
}
