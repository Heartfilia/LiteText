//! Optional right-to-left deletion wipe. Logical editing, undo and IME stay immediate.
use eframe::egui;
use std::{ops::Range, sync::Arc};

const DURATION: f64 = 0.15;
const REPEAT_DURATION: f64 = 0.09;
const MAX_EDIT_CHARS: usize = 64;
const MAX_LAYOUT_BYTES: usize = 64 * 1024;
const MAX_LAYOUT_GLYPHS: usize = 16 * 1024;

#[derive(Default)]
pub(crate) struct Input {
    delete: bool,
    repeat: bool,
    reset: bool,
}

fn enabled(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::new("typing_effects_enabled")))
        .unwrap_or(false)
}

/// Observe before newline/global-selection handlers consume events. Input and
/// IME never animate; they also remove any remnant of a preceding deletion.
pub(crate) fn input(ctx: &egui::Context, id: egui::Id, composing: bool) -> Input {
    if !enabled(ctx) || !ctx.memory(|memory| memory.has_focus(id)) {
        return Input::default();
    }
    ctx.input(|input| {
        let mut frame = Input {
            reset: composing,
            ..Default::default()
        };
        for event in &input.events {
            match event {
                egui::Event::Key {
                    key: egui::Key::Backspace | egui::Key::Delete,
                    pressed: true,
                    repeat,
                    ..
                } => {
                    frame.delete = true;
                    frame.repeat |= *repeat;
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    frame.reset |= modifiers.command
                        || matches!(
                            key,
                            egui::Key::ArrowLeft
                                | egui::Key::ArrowRight
                                | egui::Key::ArrowUp
                                | egui::Key::ArrowDown
                                | egui::Key::Home
                                | egui::Key::End
                                | egui::Key::PageUp
                                | egui::Key::PageDown
                                | egui::Key::Escape
                                | egui::Key::Enter
                                | egui::Key::Tab
                        );
                }
                egui::Event::Text(_)
                | egui::Event::Ime(_)
                | egui::Event::Paste(_)
                | egui::Event::Cut
                | egui::Event::PointerButton { pressed: true, .. }
                | egui::Event::MouseWheel { .. } => frame.reset = true,
                _ => {}
            }
        }
        frame
    })
}

#[derive(Clone)]
struct Snapshot {
    galley: Arc<egui::Galley>,
    origin: egui::Pos2,
    clip: egui::Rect,
    pixels_per_point: f32,
    cursor: Option<egui::text::CCursorRange>,
    fallback: egui::Color32,
}

#[derive(Clone)]
struct Erase {
    // Contains ONLY deleted glyph quads, no selection/background/other text.
    ghost: Arc<egui::Galley>,
    row: usize,
    column: usize,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    started: f64,
    duration: f64,
    source: Snapshot,
    range: Range<usize>,
    // Only visible, non-whitespace glyphs move. Tab alignment may give each
    // suffix segment a different old-to-new offset.
    shifts: Vec<(Range<usize>, f32)>,
}

impl Erase {
    fn frontier(&self, now: f64) -> f32 {
        let progress = ((now - self.started) / self.duration).clamp(0.0, 1.0) as f32;
        // A spatial wipe, not opacity fading. Constant speed makes its direction
        // visible throughout the animation (including a single CJK character).
        egui::lerp(self.right..=self.left, progress)
    }
}

#[derive(Clone, Default)]
pub(crate) struct State {
    previous: Option<Snapshot>,
    active: Option<Erase>,
}

/// Prefer the caret/selection over a common-prefix diff: deleting one of several
/// identical characters must animate the character actually under the caret.
fn deleted_range(
    before: &str,
    after: &str,
    old_cursor: Option<egui::text::CCursorRange>,
    cursor: egui::text::CCursorRange,
) -> Option<Range<usize>> {
    let count = before.chars().count().checked_sub(after.chars().count())?;
    if !(1..=MAX_EDIT_CHARS).contains(&count) {
        return None;
    }
    let start = cursor.primary.index;
    let range = start..start.checked_add(count)?;
    if let Some(old) = old_cursor {
        let a = old.primary.index.min(old.secondary.index);
        let b = old.primary.index.max(old.secondary.index);
        if (a != b && (a != range.start || b != range.end))
            || (a == b && a != range.start && a != range.end)
        {
            return None;
        }
    }
    let mut remaining = before
        .chars()
        .enumerate()
        .filter_map(|(index, ch)| (!range.contains(&index)).then_some(ch));
    remaining.by_ref().eq(after.chars()).then_some(range)
}

/// Return a visual row/column, preferring the next row at soft-wrap boundaries.
fn row_at(galley: &egui::Galley, index: usize) -> Option<(usize, usize)> {
    let mut base = 0;
    for (row_index, row) in galley.rows.iter().enumerate() {
        let end = base + row.glyphs.len();
        if index < end
            || (index == end && (row.ends_with_newline || row_index + 1 == galley.rows.len()))
        {
            return Some((row_index, index - base));
        }
        base = end + usize::from(row.ends_with_newline);
    }
    None
}

/// Slice only glyph quads. Folded rows can retain glyphs without any mesh.
fn deleted_galley(
    galley: &egui::Galley,
    row_index: usize,
    columns: Range<usize>,
) -> Option<Arc<egui::Galley>> {
    let row = &galley.rows[row_index];
    let mut vertex = row.visuals.glyph_vertex_range.start;
    let mut quads = Vec::new();
    for (index, glyph) in row.glyphs.iter().enumerate().take(columns.end) {
        if glyph.uv_rect.is_nothing() {
            continue;
        }
        if vertex + 4 > row.visuals.glyph_vertex_range.end
            || vertex + 4 > row.visuals.mesh.vertices.len()
        {
            return None;
        }
        if columns.contains(&index) && !glyph.chr.is_whitespace() {
            quads.push(vertex..vertex + 4);
        }
        vertex += 4;
    }
    if quads.is_empty() {
        return None;
    }
    let mut ghost = galley.clone();
    for (index, row) in ghost.rows.iter_mut().enumerate() {
        if index != row_index {
            row.visuals = Default::default();
            continue;
        }
        // This paint-only copy has quads for deleted glyphs only. Keep their
        // mapping exact for the shared text pass even after an ASCII prefix.
        for (index, glyph) in row.glyphs.iter_mut().enumerate() {
            if !columns.contains(&index) || glyph.chr.is_whitespace() {
                glyph.uv_rect = Default::default();
            }
        }
        let source = &row.visuals.mesh;
        let mut mesh = egui::Mesh::with_texture(source.texture_id);
        let mut indices = vec![None; source.vertices.len()];
        for quad in &quads {
            let base = mesh.vertices.len() as u32;
            mesh.vertices
                .extend_from_slice(&source.vertices[quad.clone()]);
            for (offset, index) in quad.clone().enumerate() {
                indices[index] = Some(base + offset as u32);
            }
        }
        // TextEdit can insert selection triangles before the glyph indices;
        // filter actual triangles instead of assuming a fixed index offset.
        for [a, b, c] in source.indices.as_chunks::<3>().0 {
            if let (Some(a), Some(b), Some(c)) = (
                indices[*a as usize],
                indices[*b as usize],
                indices[*c as usize],
            ) {
                mesh.indices.extend([a, b, c]);
            }
        }
        let bounds = mesh.vertices.iter().fold(egui::Rect::NOTHING, |rect, v| {
            rect.union(egui::Rect::from_min_max(v.pos, v.pos))
        });
        row.visuals = egui::epaint::text::RowVisuals {
            glyph_vertex_range: 0..mesh.vertices.len(),
            mesh_bounds: bounds,
            mesh,
            glyph_index_start: 0,
        };
    }
    ghost.num_vertices = ghost
        .rows
        .iter()
        .map(|r| r.visuals.mesh.vertices.len())
        .sum();
    ghost.num_indices = ghost
        .rows
        .iter()
        .map(|r| r.visuals.mesh.indices.len())
        .sum();
    ghost.mesh_bounds = ghost.rows[row_index].visuals.mesh_bounds;
    Some(Arc::new(ghost))
}

fn make_erase(old: &Snapshot, current: &Snapshot, range: Range<usize>, now: f64) -> Option<Erase> {
    if old.galley.rows.len() != current.galley.rows.len() {
        return None;
    }
    if range.len() > MAX_EDIT_CHARS {
        return None;
    }
    let (row_index, column) = row_at(&old.galley, range.start)?;
    let row = &old.galley.rows[row_index];
    let end_column = column + range.len();
    // Newlines, reflow and hidden folds remain instantaneous. Whitespace-only
    // deletions do not create an animation or request extra frames.
    if end_column > row.glyphs.len()
        || row.rect.height() <= 0.0
        || row.glyphs[column..end_column]
            .iter()
            .all(|g| g.chr.is_whitespace())
    {
        return None;
    }
    let (new_row_index, new_column) = row_at(&current.galley, range.start)?;
    let new_row = &current.galley.rows[new_row_index];
    if new_row_index != row_index
        || new_column != column
        || new_row.rect.top() != row.rect.top()
        || new_row.rect.height() != row.rect.height()
        || new_row.glyphs.len() + range.len() != row.glyphs.len()
    {
        return None;
    }
    let left = new_row.x_offset(column);
    let right = row.x_offset(end_column);
    if (left - row.x_offset(column)).abs() > 0.5 || right <= left {
        return None;
    }
    // Require identical unaffected rows and matching suffix glyphs. Per-glyph
    // offsets allow tab stops without animating whitespace or changing layout.
    for (index, (before, after)) in old.galley.rows.iter().zip(&current.galley.rows).enumerate() {
        if index != row_index && (before.text() != after.text() || before.rect != after.rect) {
            return None;
        }
    }
    let mut shifts = Vec::new();
    let mut vertex = new_row.visuals.glyph_vertex_range.start;
    for (index, glyph) in new_row.glyphs.iter().enumerate() {
        let previous = &row.glyphs[if index < column {
            index
        } else {
            index + range.len()
        }];
        let offset = previous.pos.x - glyph.pos.x;
        if glyph.chr != previous.chr
            || glyph.uv_rect != previous.uv_rect
            || (index < column && offset.abs() > 0.5)
            || glyph.pos.y != previous.pos.y
            || (glyph.chr != '\t' && glyph.advance_width != previous.advance_width)
        {
            return None;
        }
        if !glyph.uv_rect.is_nothing() {
            if index >= column && !glyph.chr.is_whitespace() {
                shifts.push((vertex..vertex + 4, offset));
            }
            vertex += 4;
        }
    }
    // Backgrounds/underlines need their own clipped geometry; stay instantaneous
    // rather than tearing them apart at the suffix boundary.
    if new_row.visuals.glyph_vertex_range != (0..new_row.visuals.mesh.vertices.len())
        || row.glyphs.iter().any(|g| {
            old.galley.job.sections[g.section_index as usize]
                .format
                .italics
        })
    {
        return None;
    }
    let ghost = deleted_galley(&old.galley, row_index, column..end_column)?;
    let bounds = ghost.mesh_bounds;
    Some(Erase {
        ghost,
        row: row_index,
        column,
        left,
        right,
        top: bounds.top().min(row.rect.top()),
        bottom: bounds.bottom().max(row.rect.bottom()),
        started: now,
        duration: DURATION,
        source: old.clone(),
        range,
        shifts,
    })
}

/// Shift only the surviving suffix in the paint copy, letting it close the
/// visual gap at the same speed as the wipe. Layout/caret/hit-testing stay final.
fn shift_suffix(galley: &mut egui::Galley, erase: &Erase, offset: f32) {
    let Some(row) = galley.rows.get_mut(erase.row) else {
        return;
    };
    if erase.column > row.glyphs.len() {
        return;
    }
    let remaining = (offset / (erase.right - erase.left)).clamp(0.0, 1.0);
    let mut expansion = 0.0_f32;
    for (range, shift) in &erase.shifts {
        let dx = shift * remaining;
        expansion = expansion.max(dx.abs());
        if let Some(vertices) = row.visuals.mesh.vertices.get_mut(range.clone()) {
            for vertex in vertices {
                vertex.pos.x += dx;
            }
        }
    }
    row.visuals.mesh_bounds = row.visuals.mesh_bounds.expand(expansion);
    galley.mesh_bounds = galley.mesh_bounds.expand(expansion);
}

impl State {
    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn paint(
        &mut self,
        ui: &egui::Ui,
        output: &egui::text_edit::TextEditOutput,
        input: &Input,
        single_caret: bool,
        clip: egui::Rect,
    ) {
        if !enabled(ui.ctx())
            || !ui.is_enabled()
            || !output.response.has_focus()
            || !single_caret
            || !ui.input(|input| input.focused)
            || output.galley.job.text.len() > MAX_LAYOUT_BYTES
            || output
                .galley
                .rows
                .iter()
                .map(|r| r.glyphs.len())
                .sum::<usize>()
                > MAX_LAYOUT_GLYPHS
        {
            *self = Self::default();
            return;
        }
        let fallback = ui
            .ctx()
            .graphics(|graphics| {
                graphics.get(ui.layer_id()).and_then(|list| {
                    list.all_entries().find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if Arc::ptr_eq(&text.galley, &output.galley) => {
                            Some(text.fallback_color)
                        }
                        _ => None,
                    })
                })
            })
            .unwrap_or(ui.visuals().text_color());
        let current = Snapshot {
            galley: output.galley.clone(),
            origin: output.galley_pos,
            clip,
            pixels_per_point: ui.ctx().pixels_per_point(),
            cursor: output.state.cursor.char_range(),
            fallback,
        };
        let now = ui.input(|input| input.time);
        let Some(old) = self.previous.replace(current.clone()) else {
            return;
        };
        if input.reset
            || old.origin != current.origin
            || old.clip != current.clip
            || old.pixels_per_point != current.pixels_per_point
            || !current
                .cursor
                .is_some_and(|c| c.primary.index == c.secondary.index)
        {
            self.active = None;
            return;
        }
        if old.galley.job.text != current.galley.job.text {
            self.active = if input.delete {
                deleted_range(
                    &old.galley.job.text,
                    &current.galley.job.text,
                    old.cursor,
                    current.cursor.unwrap(),
                )
                .and_then(|range| {
                    let fresh = make_erase(&old, &current, range.clone(), now)?;
                    // Repeated Backspace extends a single bounded wipe rather
                    // than dropping the still-visible previous character.
                    if let Some(previous) = &self.active
                        && range.end == previous.range.start
                        && previous.frontier(now) > previous.left
                        && let Some(mut merged) = make_erase(
                            &previous.source,
                            &current,
                            range.start..previous.range.end,
                            now,
                        )
                    {
                        // Each suffix segment may cross a different tab stop.
                        // Start from its ACTUAL preceding painted position,
                        // not the original source position or a global ratio.
                        let old_row = &old.galley.rows[previous.row];
                        let remaining = ((previous.frontier(now) - previous.left)
                            / (previous.right - previous.left))
                            .clamp(0.0, 1.0);
                        let removed_vertices = old_row.glyphs
                            [fresh.column..fresh.column + range.len()]
                            .iter()
                            .filter(|g| !g.uv_rect.is_nothing())
                            .count()
                            * 4;
                        let mut old_shifts = previous.shifts.iter().peekable();
                        for ((range, dx), (_, merged_dx)) in
                            fresh.shifts.iter().zip(&mut merged.shifts)
                        {
                            let old_vertex = range.start + removed_vertices;
                            while old_shifts.peek().is_some_and(|(r, _)| r.start < old_vertex) {
                                old_shifts.next();
                            }
                            let old_dx = old_shifts
                                .peek()
                                .filter(|(r, _)| r.start == old_vertex)
                                .map_or(0.0, |(_, dx)| dx * remaining);
                            *merged_dx = dx + old_dx;
                        }
                        merged.right = previous.frontier(now);
                        return Some(merged);
                    }
                    Some(fresh)
                })
                .map(|mut erase| {
                    erase.duration = if input.repeat {
                        REPEAT_DURATION
                    } else {
                        DURATION
                    };
                    erase
                })
            } else {
                None
            };
        } else if self.active.is_some()
            && (old.cursor != current.cursor
                || old.fallback != current.fallback
                || old.galley.job != current.galley.job
                || old.galley.rows != current.galley.rows)
        {
            // Font/zoom/style/layout changes invalidate cached glyph geometry.
            self.active = None;
        }
        let Some(erase) = &self.active else {
            return;
        };
        let frontier = erase.frontier(now);
        if frontier <= erase.left {
            self.active = None;
            return;
        }
        let ghost_clip = egui::Rect::from_min_max(
            current.origin + egui::vec2(erase.left - 1.0, erase.top),
            current.origin + egui::vec2(frontier, erase.bottom),
        )
        .intersect(clip);
        if !ghost_clip.is_positive() {
            self.active = None;
            return;
        }
        // Draw the old glyphs at full opacity, clipped by a moving right edge.
        ui.painter().with_clip_rect(ghost_clip).galley(
            current.origin,
            erase.ghost.clone(),
            erase.source.fallback,
        );
        ui.ctx().graphics_mut(|graphics| {
            let list = graphics.entry(ui.layer_id());
            let indices: Vec<_> = list
                .all_entries()
                .enumerate()
                .filter_map(|(i, shape)| match &shape.shape {
                    egui::Shape::Text(text) if Arc::ptr_eq(&text.galley, &current.galley) => {
                        Some(i)
                    }
                    _ => None,
                })
                .collect();
            for index in indices {
                list.mutate_shape(egui::layers::ShapeIdx(index), |shape| {
                    if let egui::Shape::Text(text) = &mut shape.shape {
                        let mut galley = (*current.galley).clone();
                        shift_suffix(&mut galley, erase, frontier - erase.left);
                        text.galley = Arc::new(galley);
                    }
                });
            }
        });
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        state: &mut State,
        text: &mut String,
        time: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                time: Some(time),
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let id = egui::Id::new("erase_test");
                    let input = input(ctx, id, false);
                    let font = ctx
                        .data(|d| d.get_temp::<egui::FontId>(egui::Id::new("erase_test_font")))
                        .unwrap_or(egui::FontId::monospace(18.0));
                    let output = egui::TextEdit::multiline(&mut *text)
                        .id(id)
                        .font(font)
                        .show(ui);
                    state.paint(ui, &output, &input, true, ui.clip_rect());
                });
            },
        )
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn harness(text: &mut String, start: usize, end: usize) -> (egui::Context, State) {
        let ctx = egui::Context::default();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("typing_effects_enabled"), true));
        ctx.memory_mut(|m| m.request_focus(egui::Id::new("erase_test")));
        let mut state = State::default();
        frame(&ctx, &mut state, text, 0.0, vec![]);
        let mut edit = egui::TextEdit::load_state(&ctx, egui::Id::new("erase_test")).unwrap();
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(start),
                egui::text::CCursor::new(end),
            )));
        edit.store(&ctx, egui::Id::new("erase_test"));
        frame(&ctx, &mut state, text, 0.01, vec![]);
        (ctx, state)
    }

    #[test]
    fn mixed_script_ink_stays_aligned_in_deletion_after_ascii_prefix() {
        use crate::typography::ink_tests::{context, painted};
        let Some(ctx) = context() else { return };
        let mut text = String::from("abcH0中xyz");
        let mut state = State::default();
        let id = egui::Id::new("erase_test");
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("typing_effects_enabled"), true));
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&ctx, &mut state, &mut text, 0., vec![]);
        let mut edit = egui::TextEdit::load_state(&ctx, id).unwrap();
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(3),
                egui::text::CCursor::new(6),
            )));
        edit.store(&ctx, id);
        let original = frame(&ctx, &mut state, &mut text, 0.01, vec![]);
        let deleted = frame(
            &ctx,
            &mut state,
            &mut text,
            0.02,
            vec![key(egui::Key::Backspace)],
        );
        assert_eq!(text, "abcxyz");
        let before = painted(&original, "abcH0中xyz");
        let ghost = painted(&deleted, "abcH0中xyz");
        let row = &before.rows[0].visuals;
        let quads = &row.mesh.vertices[row.glyph_vertex_range.clone()];
        assert_eq!(ghost.rows[0].visuals.mesh.vertices, quads[12..24]);
    }

    #[test]
    fn deletion_wipes_right_to_left_at_full_opacity_and_expires() {
        for (source, start, end) in [("abc中", 4, 4), ("ab中文cd", 2, 4), ("🙂中文", 3, 3)] {
            let mut text = source.to_owned();
            let (ctx, mut state) = harness(&mut text, start, end);
            let first = frame(
                &ctx,
                &mut state,
                &mut text,
                0.02,
                vec![key(egui::Key::Backspace)],
            );
            assert!(state.is_active(), "{source}");
            let erase = state.active.as_ref().unwrap().clone();
            let origin = state.previous.as_ref().unwrap().origin;
            let ghost = first
                .shapes
                .iter()
                .find(|shape| {
                    matches!(&shape.shape,
                egui::Shape::Text(t) if Arc::ptr_eq(&t.galley, &erase.ghost))
                })
                .unwrap();
            assert!((ghost.clip_rect.right() - origin.x - erase.right).abs() < 0.1);
            assert!(matches!(&ghost.shape, egui::Shape::Text(t) if t.opacity_factor == 1.0));
            let middle = frame(&ctx, &mut state, &mut text, 0.02 + DURATION / 2.0, vec![]);
            let clipped = middle
                .shapes
                .iter()
                .find(|shape| {
                    matches!(&shape.shape,
                egui::Shape::Text(t) if Arc::ptr_eq(&t.galley, &erase.ghost))
                })
                .unwrap();
            assert!(clipped.clip_rect.right() < ghost.clip_rect.right());
            assert!(
                (clipped.clip_rect.right() - origin.x - (erase.left + erase.right) / 2.0).abs()
                    < 0.1
            );
            let final_text = text.clone();
            frame(&ctx, &mut state, &mut text, 0.3, vec![]);
            assert!(!state.is_active());
            assert_eq!(text, final_text, "animation must not mutate the text");
        }
    }

    #[test]
    fn middle_delete_moves_only_suffix_paint_not_cached_layout_or_caret() {
        let mut text = "abcdef".to_owned();
        let (ctx, mut state) = harness(&mut text, 2, 2);
        let output = frame(
            &ctx,
            &mut state,
            &mut text,
            0.02,
            vec![key(egui::Key::Delete)],
        );
        assert_eq!(text, "abdef");
        let erase = state.active.as_ref().unwrap();
        let cached = &state.previous.as_ref().unwrap().galley;
        let painted = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.job.text == text => Some(&t.galley),
                _ => None,
            })
            .unwrap();
        assert!(!Arc::ptr_eq(cached, painted));
        assert_eq!(cached.rows[0].glyphs, painted.rows[0].glyphs);
        assert_eq!(cached.job, painted.job);
        let before = &cached.rows[0].visuals.mesh.vertices;
        let after = &painted.rows[0].visuals.mesh.vertices;
        for (index, (a, b)) in before.iter().zip(after).enumerate() {
            let offset = if index < 8 {
                0.0
            } else {
                erase.right - erase.left
            };
            assert!((b.pos.x - a.pos.x - offset).abs() < 0.1);
            assert_eq!(a.pos.y, b.pos.y);
            assert_eq!(a.uv, b.uv);
            assert_eq!(a.color, b.color);
        }
        assert_eq!(
            state
                .previous
                .as_ref()
                .unwrap()
                .cursor
                .unwrap()
                .primary
                .index,
            2
        );
    }

    #[test]
    fn repeated_characters_animate_at_actual_caret_and_continuous_delete_is_bounded() {
        let mut text = "aaaaaa".to_owned();
        let (ctx, mut state) = harness(&mut text, 3, 3);
        for (time, column) in [(0.02, 2), (0.04, 1), (0.06, 0)] {
            let old_frontier = state.active.as_ref().map(|e| e.frontier(time));
            let output = frame(
                &ctx,
                &mut state,
                &mut text,
                time,
                vec![key(egui::Key::Backspace)],
            );
            let erase = state.active.as_ref().expect("each repeat gets a wipe");
            assert_eq!(erase.column, column);
            assert_eq!(
                erase.ghost.num_vertices,
                (3 - column) * 4,
                "adjacent repeats share one bounded wipe"
            );
            if let Some(frontier) = old_frontier {
                assert!(
                    (erase.right - frontier).abs() < 0.01,
                    "do not resurrect erased pixels"
                );
                let cached = &state.previous.as_ref().unwrap().galley;
                let painted = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.job.text == text => Some(&t.galley),
                        _ => None,
                    })
                    .unwrap();
                let vertex = column * 4;
                let dx = painted.rows[0].visuals.mesh.vertices[vertex].pos.x
                    - cached.rows[0].visuals.mesh.vertices[vertex].pos.x;
                assert!(
                    (dx + erase.left - frontier).abs() < 0.01,
                    "suffix must join old wipe frontier"
                );
            }
        }
        let mut text = "a".repeat(70);
        let (ctx, mut state) = harness(&mut text, 70, 70);
        for index in 0..70 {
            frame(
                &ctx,
                &mut state,
                &mut text,
                0.02 + f64::from(index) * 0.001,
                vec![key(egui::Key::Backspace)],
            );
            if let Some(erase) = &state.active {
                assert!(erase.range.len() <= MAX_EDIT_CHARS);
            }
        }
        assert!(text.is_empty());
    }

    #[test]
    fn insertion_and_ime_have_no_effect_and_cancel_deleted_remnants() {
        let mut text = "ab".to_owned();
        let (ctx, mut state) = harness(&mut text, 2, 2);
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.02,
            vec![egui::Event::Text("中".into())],
        );
        assert!(!state.is_active());
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.03,
            vec![key(egui::Key::Backspace)],
        );
        assert!(state.is_active());
        for (time, event) in [
            (0.04, egui::ImeEvent::Enabled),
            (0.05, egui::ImeEvent::Preedit("zhong".into())),
            (0.06, egui::ImeEvent::Commit("中".into())),
            (0.07, egui::ImeEvent::Disabled),
        ] {
            frame(
                &ctx,
                &mut state,
                &mut text,
                time,
                vec![egui::Event::Ime(event)],
            );
            assert!(!state.is_active());
        }
    }

    #[test]
    fn scrolling_disable_focus_and_font_changes_clear_ghosts() {
        for mode in 0..4 {
            let mut text = "abcd".to_owned();
            let (ctx, mut state) = harness(&mut text, 4, 4);
            frame(
                &ctx,
                &mut state,
                &mut text,
                0.02,
                vec![key(egui::Key::Backspace)],
            );
            assert!(state.is_active());
            let events = match mode {
                0 => vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -10.0),
                    modifiers: Default::default(),
                }],
                1 => {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("typing_effects_enabled"), false));
                    vec![]
                }
                2 => {
                    ctx.memory_mut(|m| m.surrender_focus(egui::Id::new("erase_test")));
                    vec![]
                }
                _ => {
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new("erase_test_font"),
                            egui::FontId::proportional(24.0),
                        )
                    });
                    vec![]
                }
            };
            frame(&ctx, &mut state, &mut text, 0.03, events);
            assert!(!state.is_active(), "mode {mode}");
        }
    }

    #[test]
    fn held_delete_uses_90ms_and_release_restores_150ms() {
        let mut text = "abcdef".to_owned();
        let (ctx, mut state) = harness(&mut text, 6, 6);
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.02,
            vec![key(egui::Key::Backspace)],
        );
        assert_eq!(state.active.as_ref().unwrap().duration, DURATION);
        // Native repeat begins after the OS delay, even when the first wipe
        // has already finished; do not infer repetition from active animation.
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.4,
            vec![key(egui::Key::Backspace)],
        );
        assert_eq!(state.active.as_ref().unwrap().duration, REPEAT_DURATION);
        frame(&ctx, &mut state, &mut text, 0.489, vec![]);
        assert!(state.is_active());
        frame(&ctx, &mut state, &mut text, 0.491, vec![]);
        assert!(!state.is_active());
        let mut release = key(egui::Key::Backspace);
        if let egui::Event::Key { pressed, .. } = &mut release {
            *pressed = false;
        }
        frame(&ctx, &mut state, &mut text, 0.5, vec![release]);
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.51,
            vec![key(egui::Key::Backspace)],
        );
        assert_eq!(state.active.as_ref().unwrap().duration, DURATION);
        frame(&ctx, &mut state, &mut text, 0.659, vec![]);
        assert!(state.is_active());
        frame(&ctx, &mut state, &mut text, 0.661, vec![]);
        assert!(!state.is_active());
    }

    #[test]
    fn tab_suffix_positions_stay_continuous_during_held_backspace() {
        let mut text = "abcde\tX".to_owned();
        let (ctx, mut state) = harness(&mut text, 5, 5);
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.02,
            vec![key(egui::Key::Backspace)],
        );
        assert!(state.is_active());
        for time in [0.04, 0.06, 0.08] {
            let previous = state.active.as_ref().unwrap();
            let remaining =
                (previous.frontier(time) - previous.left) / (previous.right - previous.left);
            let old = &state.previous.as_ref().unwrap().galley;
            let (quad, dx) = previous.shifts.last().unwrap();
            let x = old.rows[0].visuals.mesh.vertices[quad.start].pos.x + dx * remaining;
            let painted = frame(
                &ctx,
                &mut state,
                &mut text,
                time,
                vec![key(egui::Key::Backspace)],
            );
            let erase = state.active.as_ref().unwrap();
            assert_eq!(erase.duration, REPEAT_DURATION);
            let new = &state.previous.as_ref().unwrap().galley;
            let quad = &erase.shifts.last().unwrap().0;
            let painted_x = painted
                .shapes
                .iter()
                .find_map(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape
                        && text.galley.job.text == new.job.text
                    {
                        Some(text.galley.rows[0].visuals.mesh.vertices[quad.start].pos.x)
                    } else {
                        None
                    }
                })
                .unwrap();
            assert!(
                (painted_x - x).abs() <= 1.0 / ctx.pixels_per_point(),
                "painted tab suffix must not jump"
            );
        }
    }

    #[test]
    fn mixed_selection_ghost_contains_text_only_not_whitespace() {
        let mut text = "a b\tc".to_owned();
        let (ctx, mut state) = harness(&mut text, 0, 5);
        frame(
            &ctx,
            &mut state,
            &mut text,
            0.02,
            vec![key(egui::Key::Backspace)],
        );
        let erase = state.active.as_ref().unwrap();
        assert_eq!(
            erase.ghost.num_vertices, 12,
            "only the three letter quads are animated"
        );
        assert!(text.is_empty());
    }

    #[test]
    fn newline_whitespace_large_deletion_and_folded_mesh_skip_safely() {
        for (source, start, end) in [
            ("abc\ndef", 4, 4),
            ("ab\tcd", 3, 3),
            ("ab cd", 3, 3),
            (&*"a".repeat(100), 0, 100),
        ] {
            let mut text = source.to_owned();
            let (ctx, mut state) = harness(&mut text, start, end);
            frame(
                &ctx,
                &mut state,
                &mut text,
                0.02,
                vec![key(egui::Key::Backspace)],
            );
            assert!(!state.is_active());
        }
        let mut text = "abc".to_owned();
        let (_ctx, mut state) = harness(&mut text, 3, 3);
        let galley = Arc::make_mut(&mut state.previous.as_mut().unwrap().galley);
        galley.rows[0].visuals = Default::default();
        assert!(deleted_galley(galley, 0, 1..3).is_none());
    }
}
