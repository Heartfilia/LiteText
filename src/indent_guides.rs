//! Indentation is a property of the displayed source, not a document index.
//! Share the editor's layout and draw behind text, selections and the caret.
use super::Tools;
use eframe::egui::{self, Painter, Rect, Shape, Stroke, epaint::text::Row, pos2};

pub(crate) struct Guides<'a> {
    painter: &'a Painter,
    slot: egui::layers::ShapeIdx,
    stroke: Stroke,
}

pub(crate) fn reserve<'a>(
    painter: &'a Painter,
    tools: &Tools,
    pal: &crate::Palette,
) -> Option<Guides<'a>> {
    tools.indent_guides.then(|| {
        let ink = tools
            .workspace
            .as_ref()
            .map_or(pal.text_main, |r| r.colors.text);
        Guides {
            painter,
            slot: painter.add(Shape::Noop),
            stroke: Stroke::new(1. / painter.pixels_per_point(), ink.gamma_multiply(0.24)),
        }
    })
}

impl Guides<'_> {
    pub(crate) fn paint(
        self,
        output: &egui::text_edit::TextEditOutput,
        source: &str,
        partial_first: bool,
    ) {
        let origin = output.galley_pos;
        let clip = self.painter.clip_rect().intersect(output.text_clip_rect);
        if !clip.is_positive() {
            return;
        }
        let view = clip.translate(-origin.to_vec2());
        let mut shapes = Vec::new();
        spans(
            &output.galley.rows,
            view,
            source,
            partial_first,
            |x, top, bottom| {
                let x = self.painter.round_to_pixel_center(origin.x + x);
                if clip.x_range().contains(x) {
                    shapes.push(Shape::line_segment(
                        [pos2(x, origin.y + top), pos2(x, origin.y + bottom)],
                        self.stroke,
                    ));
                }
            },
        );
        if !shapes.is_empty() {
            self.painter
                .with_clip_rect(clip)
                .set(self.slot, Shape::Vec(shapes));
        }
    }
}

// Read only a bounded leading prefix, even on a megabyte of spaces. Once a
// column is past the right edge, only its visible ancestors are relevant.
const MAX_PREFIX: usize = 256;
const CONTEXT_ROWS: usize = 8;

fn indent(row: &Row, right: f32) -> Option<(usize, f32)> {
    for (i, glyph) in row.glyphs.iter().enumerate() {
        if i == MAX_PREFIX || glyph.pos.x >= right {
            return Some((i, glyph.pos.x));
        }
        match glyph.chr {
            ' ' | '\t' | '\u{3000}' => continue,
            '\r' if i + 1 == row.glyphs.len() => return None,
            _ => return Some((i, glyph.pos.x)),
        }
    }
    None
}

/// A viewport full of four-space siblings could be one level or two.
/// For this ambiguous case take a fixed, tiny hint from the file header,
/// never a backwards scan to the start of a potentially huge block.
fn space_step(source: &str, rows: &[Row]) -> usize {
    let two_space_level = |n| n % 4 == 2;
    let head = &source.as_bytes()[..source.len().min(1024)];
    for line in head.split(|&b| b == b'\n').take(32) {
        let n = line.iter().take_while(|&&b| b == b' ').count();
        if two_space_level(n) && line.get(n).is_some_and(|b| !b.is_ascii_whitespace()) {
            return 2;
        }
    }
    for (i, row) in rows.iter().take(CONTEXT_ROWS + 1).enumerate() {
        if row.rect.height() > 0.
            && (i == 0 || rows[i - 1].ends_with_newline)
            && let Some((n, _)) = indent(row, f32::INFINITY)
            && two_space_level(n)
            && row.glyphs[..n].iter().all(|g| g.chr == ' ')
        {
            return 2;
        }
    }
    4
}

/// Only seed the first block in the window. Subsequent spans start at the
/// actual parent glyphs, independent of the size of the indentation step.
fn inherited(row: &Row, count: usize, step: usize) -> impl Iterator<Item = f32> + '_ {
    let mut spaces = 0;
    row.glyphs[..count].iter().filter_map(move |g| {
        let start = spaces == 0 || g.chr != ' ';
        spaces = if g.chr == ' ' { (spaces + 1) % step } else { 0 };
        start.then_some(g.pos.x)
    })
}

fn spans(
    rows: &[Row],
    view: Rect,
    source: &str,
    partial_first: bool,
    mut emit: impl FnMut(f32, f32, f32),
) {
    let first = rows.partition_point(|r| r.rect.bottom() <= view.top());
    let end = rows.partition_point(|r| r.rect.top() < view.bottom());
    if first >= end {
        return;
    }

    let mut line = |x: f32, from: f32, to: f32| {
        let top = from.max(view.top());
        let bottom = to.min(view.bottom());
        if top < bottom && x >= view.left() && x < view.right() {
            emit(x, top, bottom);
        }
    };
    // Open spans are ordered by their x position. A whole run at the same
    // indentation costs one stroke, regardless of how many rows it covers.
    let mut open: Vec<(f32, f32)> = Vec::new();
    let mut previous = None;
    let mut start = view.top();
    let mut i = first.saturating_sub(CONTEXT_ROWS);
    while i < end {
        let row = &rows[i];
        if row.rect.height() <= 0. {
            // Folded JSON may contain thousands of consecutive hidden rows.
            i += rows[i..end].partition_point(|r| r.rect.bottom() <= row.rect.top());
            continue;
        }
        let continuation = if i == 0 {
            partial_first
        } else {
            !rows[i - 1].ends_with_newline
        };
        if continuation {
            // Soft wraps start at column zero. Resume the same logical
            // indentation below them without drawing over their glyphs.
            for (x, from) in &mut open {
                line(*x, *from, row.rect.top());
                *from = row.rect.bottom();
            }
            start = row.rect.bottom();
            if let Some((_, bottom)) = &mut previous {
                *bottom = start;
            }
        } else if let Some((count, x)) = indent(row, view.right()) {
            while open.last().is_some_and(|&(column, _)| column >= x) {
                let (column, from) = open.pop().unwrap();
                line(column, from, row.rect.top());
            }
            if let Some((parent, bottom)) = previous {
                if x > parent && parent < view.right() {
                    open.push((parent, bottom));
                }
            } else if count > 0 {
                let step = if count > 2 {
                    space_step(source, &rows[i..end])
                } else {
                    4
                };
                open.extend(inherited(row, count, step).map(|column| (column, start)));
            }
            previous = Some((x, row.rect.bottom()));
        }
        i += 1;
    }
    for (column, from) in open {
        line(column, from, rows[end - 1].rect.bottom());
    }
}

#[cfg(test)]
#[path = "indent_guides/tests.rs"]
mod tests;
