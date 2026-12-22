//! Align the ink in egui text shapes, including widgets with their own layouter.
//! Layout positions, wrapping, cursor maps and selection triangles stay intact.
use eframe::egui::{self, Color32, FontId, Galley, Shape, epaint::text::Glyph, text::Fonts};
use std::ops::Range;
use std::sync::{Arc, Weak};

// A Weak keeps the source address unique even if egui drops the layout on a
// font/DPI/atlas change. FramePublisher evicts unused entries after a pass.
type Aligned = egui::cache::FramePublisher<(usize, Range<usize>), (Weak<Galley>, Arc<Galley>)>;

pub(super) fn paint(ctx: &egui::Context) {
    // Do not re-enter Context while its graphics lock is held.
    let fonts = ctx.fonts(Clone::clone);
    let (mut layers, mut cache) = ctx.memory_mut(|m| {
        (
            m.areas().visible_layer_ids(),
            std::mem::take(m.caches.cache::<Aligned>()),
        )
    });
    // This overlay is painted directly rather than through an egui Area.
    layers.insert(crate::tab_drag::preview_layer());
    let mut probes = Vec::new();
    ctx.graphics_mut(|graphics| {
        for layer in layers {
            let Some(list) = graphics.get_mut(layer) else {
                continue;
            };
            for i in 0..list.next_idx().0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |clipped| {
                    let Shape::Text(text) = &mut clipped.shape else {
                        return;
                    };
                    if text.opacity_factor <= 0.
                        || !clipped.clip_rect.is_positive()
                        || !text.visual_bounding_rect().intersects(clipped.clip_rect)
                    {
                        return;
                    }
                    let galley = &mut text.galley;
                    // Numbers, hex rows, shortcut keys and icons are common
                    // enough that a cache entry costs more than checking them.
                    if galley.text().len() <= 256 && galley.text().is_ascii() {
                        return;
                    }
                    let rows = paint_range(
                        galley,
                        text.angle,
                        clipped.clip_rect.translate(-text.pos.to_vec2()),
                    );
                    let key = (Arc::as_ptr(galley) as usize, rows.clone());
                    if let Some(entry) = cache.get(&key).cloned() {
                        *galley = entry.1.clone();
                        cache.set(key, entry);
                        return;
                    }
                    // Transient copies (selection, supersampling) can be adjusted
                    // in place. Only retain the reusable egui layouts.
                    let source = (Arc::strong_count(galley) > 1).then(|| Arc::downgrade(galley));
                    if galley.text().len() <= 256 || !galley.text().is_ascii() {
                        if rows.len() < galley.rows.len() {
                            *galley = Arc::new(paint_slice(galley, rows));
                        }
                        correct(&fonts, galley, &mut probes);
                    }
                    if let Some(source) = source {
                        cache.set(key, (source, galley.clone()));
                    }
                });
            }
        }
    });
    ctx.memory_mut(|m| *m.caches.cache::<Aligned>() = cache);
}

// A normal TextEdit can submit thousands of lines in a single shape. Only
// copy the rows egui could tessellate, with room for ink overhang and pixel
// snapping. Use blocks so small scrolls reuse the same paint copy. The actual
// editor retains its full Galley for selection, IME and hit testing.
fn paint_range(galley: &Galley, angle: f32, clip: egui::Rect) -> Range<usize> {
    const BLOCK: usize = 32;
    let rows = &galley.rows;
    if rows.len() <= 4 * BLOCK
        || angle != 0.
        || rows.last().unwrap().rect.bottom() != galley.rect.bottom()
    {
        return 0..rows.len();
    }
    let first = rows.partition_point(|r| r.rect.bottom() < clip.top() - 64.);
    let end = rows.partition_point(|r| r.rect.top() <= clip.bottom() + 64.);
    (first / BLOCK * BLOCK)..end.next_multiple_of(BLOCK).min(rows.len())
}

fn paint_slice(source: &Galley, range: Range<usize>) -> Galley {
    // Thousands of folded rows may occupy the same y. They retain their
    // source glyphs for editing but have no mesh to include in a paint copy.
    let rows: Vec<_> = source.rows[range]
        .iter()
        .filter(|r| !r.visuals.mesh.is_empty())
        .cloned()
        .collect();
    Galley {
        job: source.job.clone(),
        rect: source.rect,
        pixels_per_point: source.pixels_per_point,
        elided: true,
        num_vertices: rows.iter().map(|r| r.visuals.mesh.vertices.len()).sum(),
        num_indices: rows.iter().map(|r| r.visuals.mesh.indices.len()).sum(),
        mesh_bounds: rows.iter().fold(egui::Rect::NOTHING, |r, row| {
            r.union(row.visuals.mesh_bounds)
        }),
        rows,
    }
}

fn cjk(c: char) -> bool {
    crate::text_conversion::is_cjk(c)
        || matches!(c, '\u{3001}'..='\u{303f}' | '\u{ff01}'..='\u{ff60}')
}

/// Measure once per face and size, never center individual characters: that
/// would raise lowercase letters, descenders and punctuation independently.
/// Use physical pixels so a half-pixel tie rounds the same on every line
/// even at 125% and 150% scaling.
#[derive(Clone, Copy)]
struct Probe {
    latin: f32,
    han: f32,
    latin_ascent: f32,
}

impl Probe {
    fn measure(fonts: &Fonts, font: &FontId) -> Option<Self> {
        // Replacement boxes are not useful alignment references.
        if !fonts.has_glyphs(font, "H0中") {
            return None;
        }
        let sample = fonts.layout_no_wrap("H0中".into(), font.clone(), Color32::PLACEHOLDER);
        let glyphs = &sample.rows[0].glyphs;
        if glyphs.iter().any(|g| g.uv_rect.is_nothing()) {
            return None;
        }
        let ppp = sample.pixels_per_point;
        let center =
            |g: &Glyph| (g.uv_rect.offset.y * ppp).round() + 0.5 * (g.uv_rect.size.y * ppp).round();
        Some(Self {
            latin: (center(&glyphs[0]) + center(&glyphs[1])) * 0.5,
            han: center(&glyphs[2]),
            latin_ascent: glyphs[0].font_impl_ascent
                + 0.5 * (glyphs[0].font_height - glyphs[0].font_impl_height),
        })
    }
}

fn correct(fonts: &Fonts, galley: &mut Arc<Galley>, probes: &mut Vec<(FontId, Option<Probe>)>) {
    let ppp = galley.pixels_per_point;
    let job = galley.job.clone();
    let format = |g: &Glyph| &job.sections[g.section_index as usize].format;
    let mut probe = |g: &Glyph| {
        let id = &format(g).font_id;
        if let Some((_, value)) = probes.iter().find(|(font, _)| font == id) {
            return *value;
        }
        let value = Probe::measure(fonts, id);
        probes.push((id.clone(), value));
        value
    };
    let mut changed = false;
    let mut shifts = Vec::new();
    for i in 0..galley.rows.len() {
        let row = &galley.rows[i];
        if row.visuals.glyph_vertex_range.is_empty() {
            continue;
        }
        let mut anchor: Option<&Glyph> = None;
        let mut has_han = false;
        for g in &row.glyphs {
            if g.uv_rect.is_nothing() || format(g).color == Color32::TRANSPARENT {
                continue;
            }
            if cjk(g.chr) {
                has_han = true;
            } else if !g.chr.is_ascii_alphanumeric() {
                continue;
            }
            // Use the main text rather than a smaller inline code run.
            if anchor.is_none_or(|a| format(g).font_id.size > format(a).font_id.size) {
                anchor = Some(g);
            }
        }
        // Also align Chinese-only cells with numeric cells on the same table
        // row, and keep the same offset as a paragraph wraps or is edited.
        let Some(anchor) = anchor.filter(|_| has_han) else {
            continue;
        };
        let Some(reference) = probe(anchor) else {
            continue;
        };
        // Reproduce epaint's Latin baseline in THIS row. A natural-height
        // probe and a Markdown cell round their leading differently. Adding
        // the probe's rounded baseline delta can put a Han-only cell a whole
        // pixel away from the adjacent number, especially at fractional DPI.
        let baseline = if cjk(anchor.chr) {
            let height = (row.rect.height() * ppp).round() / ppp;
            let leading = format(anchor).valign.to_factor() * (height - anchor.line_height);
            (row.rect.top() * ppp).round() + ((reference.latin_ascent + leading) * ppp).round()
        } else {
            (anchor.pos.y * ppp).round()
        };
        let target = baseline + reference.latin;
        // In epaint each nonempty glyph owns one quad. Decorations, selection
        // and cursor geometry are separate; leave their logical boxes intact.
        let glyphs = row
            .glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.uv_rect.is_nothing());
        let quads = &row.visuals.mesh.vertices[row.visuals.glyph_vertex_range.clone()];
        for ((index, g), (quad_index, quad)) in
            glyphs.zip(quads.as_chunks::<4>().0.iter().enumerate())
        {
            let fmt = format(g);
            let is_cjk = cjk(g.chr);
            if fmt.color == Color32::TRANSPARENT || !(g.chr.is_ascii_graphic() || is_cjk) {
                continue;
            }
            let sample = if fmt.font_id == format(anchor).font_id {
                reference
            } else if let Some(value) = probe(g) {
                value
            } else {
                continue;
            };
            let center = (g.pos.y * ppp).round() + if is_cjk { sample.han } else { sample.latin };
            let limit = fmt.font_id.size * ppp * 0.25;
            // Round ties consistently across runs on opposite sides of the
            // target (regular, bold and inline code may share one row).
            let dy = ((target - center).clamp(-limit, limit) + 0.5).floor() / ppp;
            if dy != 0. {
                // Shape::scale changes mesh vertices but not the glyph metrics.
                let scale = (quad[2].pos.y - quad[0].pos.y) / g.uv_rect.size.y;
                let vertex = row.visuals.glyph_vertex_range.start + 4 * quad_index;
                shifts.push((index, vertex, dy, scale));
            }
        }
        if shifts.is_empty() {
            continue;
        }
        changed = true;
        let dest = &mut Arc::make_mut(galley).rows[i];
        for (index, vertex, dy, scale) in shifts.drain(..) {
            dest.glyphs[index].uv_rect.offset.y += dy;
            for v in &mut dest.visuals.mesh.vertices[vertex..vertex + 4] {
                v.pos.y += dy * scale;
            }
        }
        dest.visuals.mesh_bounds = dest.visuals.mesh.calc_bounds();
    }
    if changed {
        let result = Arc::make_mut(galley);
        result.mesh_bounds = result.rows.iter().fold(egui::Rect::NOTHING, |r, row| {
            r.union(row.visuals.mesh_bounds)
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
