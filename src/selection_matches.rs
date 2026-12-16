//! Transient outlines over the existing layout. Never run the document search or
//! change TextEdit's formatting, selection, or undo history.
use eframe::egui;

/// Read a selection directly from its row cursors, even when scrolled offscreen.
/// In particular, don't convert character offsets by scanning from byte zero.
fn selected_chars(galley: &egui::Galley, cursor: &egui::text::CursorRange) -> Vec<char> {
    let [start, end] = cursor.sorted_cursors();
    let (start, end) = (start.rcursor, end.rcursor);
    let mut chars = Vec::with_capacity(cursor.as_sorted_char_range().len());
    let rows = &galley.rows[start.row..=end.row];
    for (index, row) in rows.iter().enumerate() {
        let last = index + 1 == rows.len();
        let left = if index == 0 { start.column } else { 0 };
        let right = if last { end.column } else { row.glyphs.len() };
        // egui permits a preferred column past EOL during vertical navigation.
        let n = row.glyphs.len();
        chars.extend(row.glyphs[left.min(n)..right.min(n)].iter().map(|g| g.chr));
        if !last && row.ends_with_newline {
            chars.push('\n');
        }
    }
    chars
}

// KMP keeps repeated prefixes linear even on long, repetitive source lines.
fn advance(needle: &[char], prefix: &[usize], mut matched: usize, ch: char) -> usize {
    while matched > 0 && ch != needle[matched] {
        matched = prefix[matched - 1];
    }
    matched + usize::from(ch == needle[matched])
}

/// Work back from the last glyph to split wrapped and multi-line outlines.
fn outline(
    painter: &egui::Painter,
    output: &egui::text_edit::TextEditOutput,
    stroke: egui::Stroke,
    row_index: usize,
    mut end: usize,
    mut remaining: usize,
) {
    for row in output.galley.rows[..=row_index].iter().rev() {
        end = end.min(row.char_count_including_newline());
        let start = end.saturating_sub(remaining);
        let mut rect = row.rect;
        rect.min.x = row.x_offset(start);
        rect.max.x = row.x_offset(end);
        if end > row.glyphs.len() {
            rect.max.x += 4.0; // give an actual newline a small visible cell
        }
        let rect = rect.translate(output.galley_pos.to_vec2());
        if rect.is_positive() && painter.clip_rect().intersects(rect) {
            painter.rect_stroke(rect, 2.0, stroke, egui::StrokeKind::Inside);
        }
        if remaining <= end {
            break;
        }
        remaining -= end;
        end = usize::MAX;
    }
}

/// A windowed editor may have clamped both local cursors to the same edge.
/// Resolve its actual selection only after checking that it can fit onscreen.
pub(crate) fn paint(
    painter: &egui::Painter,
    output: &egui::text_edit::TextEditOutput,
    color: egui::Color32,
    window: Option<(&crate::large_editor::State, &str)>,
    folded_after: &[usize],
) {
    let local = output.cursor_range.as_ref();
    let selection = match window {
        Some((state, _)) => state.tool_cursor(),
        None => output.state.cursor.char_range(),
    };
    let Some(selection) = selection else { return };
    let [a, b] = selection.sorted();
    let len = b.index - a.index;
    if len == 0 {
        return;
    }

    let pos = output.galley_pos.to_vec2();
    let clip = painter.clip_rect().intersect(output.text_clip_rect);
    let view = clip.translate(-pos);
    let rows = &output.galley.rows;
    let first = rows.partition_point(|row| row.rect.bottom() <= view.top());
    let last = rows.partition_point(|row| row.rect.top() < view.bottom());
    if !clip.is_positive() || first >= last {
        return;
    }

    // Jump past zero-height runs (folded JSON) without visiting their glyphs.
    let mut visible = Vec::new();
    let mut capacity = 0;
    let mut i = first;
    while i < last {
        let row = &rows[i];
        if row.rect.height() <= 0.0 {
            i += rows[i..last].partition_point(|r| r.rect.bottom() <= row.rect.top());
            continue;
        }
        capacity += row.char_count_including_newline();
        visible.push(i);
        i += 1;
    }
    if len > capacity {
        return;
    }

    let needle = if let Some(cursor) = local.filter(|c| c.as_sorted_char_range().len() == len) {
        selected_chars(&output.galley, cursor)
    } else if let Some((state, text)) = window {
        text[state.byte_for_char(text, a.index)..]
            .chars()
            .take(len)
            .collect()
    } else {
        return;
    };
    if needle.len() != len {
        return;
    }

    let mut prefix = vec![0; len];
    for i in 1..len {
        prefix[i] = advance(&needle, &prefix, prefix[i - 1], needle[i]);
    }

    let original = local.map(|c| {
        let [a, b] = c.sorted_cursors();
        (a.rcursor.row, a.rcursor.column)..(b.rcursor.row, b.rcursor.column)
    });
    let painter = painter.with_clip_rect(clip);
    let stroke = egui::Stroke::new(1.0_f32, color);
    let mut matched = 0;
    let mut continuation = None;
    for i in visible {
        let row = &rows[i];
        // Include only enough extra columns to catch a match cut by a side edge.
        let left = row
            .glyphs
            .partition_point(|g| g.max_x() <= view.left())
            .saturating_sub(len - 1);
        let right = (row.glyphs.partition_point(|g| g.pos.x < view.right()) + len - 1)
            .min(row.glyphs.len());
        if left != 0 || continuation != Some(i) {
            matched = 0;
        }
        continuation =
            (right == row.glyphs.len() && folded_after.binary_search(&i).is_err()).then_some(i + 1);
        let newline = right == row.glyphs.len() && row.ends_with_newline;
        for col in left..right + usize::from(newline) {
            let glyph = row.glyphs.get(col);
            if original
                .as_ref()
                .is_some_and(|range| range.contains(&(i, col)))
                || glyph
                    .and_then(|g| output.galley.job.sections.get(g.section_index as usize))
                    .is_some_and(|s| s.format.color == egui::Color32::TRANSPARENT)
            {
                matched = 0;
                continue;
            }
            let ch = glyph.map_or('\n', |g| g.chr);
            matched = advance(&needle, &prefix, matched, ch);
            if matched == len {
                outline(&painter, output, stroke, i, col + 1, len);
                matched = prefix[len - 1];
            }
        }
    }
}
