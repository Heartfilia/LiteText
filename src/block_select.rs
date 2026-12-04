//! Rectangular (block) selection driven by the middle mouse button.
//! Only source editors that do not soft-wrap take part; rendered Markdown,
//! split view and HEX stay with their normal selection models.
use eframe::egui;

/// Pointer jitter below this horizontal span is still treated as a caret
/// column. Both painting and editing must use the same test.
const CARET_WIDTH: f32 = 5.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Block {
    /// Anchor and current point in galley coordinates (not screen space).
    pub anchor: egui::Pos2,
    pub current: egui::Pos2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Copy,
    Cut,
    Delete,
    Backspace,
    Insert,
    Unindent,
}

pub(crate) fn is_caret(block: Block) -> bool {
    block.bounds().1 - block.bounds().0 < CARET_WIDTH
}

impl Block {
    pub(crate) fn bounds(self) -> (f32, f32, f32, f32) {
        (
            self.anchor.x.min(self.current.x),
            self.anchor.x.max(self.current.x),
            self.anchor.y.min(self.current.y),
            self.anchor.y.max(self.current.y),
        )
    }
}

/// Consume the clipboard/edit events that apply to a block selection so the
/// underlying TextEdit never sees them. Returns the requested command.
pub(crate) fn take_command(ui: &egui::Ui) -> Option<Command> {
    let mut command = None;
    ui.input_mut(|input| {
        if input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Copy))
        {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Copy));
            command = Some(Command::Copy);
        } else if input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Cut))
        {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Cut));
            command = Some(Command::Cut);
        }
    });
    if command.is_none() && ui.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
        command = Some(Command::Unindent);
    }
    if command.is_none()
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
    {
        command = Some(Command::Delete);
    }
    if command.is_none()
        && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
    {
        command = Some(Command::Backspace);
    }
    command
}

/// Remove and concatenate any text typed into the window this frame.
pub(crate) fn take_text(ui: &egui::Ui) -> Option<String> {
    let mut typed = String::new();
    ui.input_mut(|input| {
        input.events.retain(|event| match event {
            egui::Event::Text(text) | egui::Event::Paste(text) => {
                typed.push_str(text);
                false
            }
            _ => true,
        });
    });
    (!typed.is_empty()).then_some(typed)
}

pub(crate) fn cancelled(ui: &egui::Ui) -> bool {
    ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

/// Character offset of the first glyph of every row. Newline glyphs are not
/// stored in `Row::glyphs`, so each paragraph adds one implicit offset.
pub(crate) fn row_starts(galley: &egui::Galley) -> Vec<usize> {
    let mut starts = Vec::with_capacity(galley.rows.len());
    let mut at = 0;
    for row in &galley.rows {
        starts.push(at);
        at += row.glyphs.len() + usize::from(row.ends_with_newline);
    }
    starts
}

fn row_at(galley: &egui::Galley, y: f32) -> usize {
    galley
        .rows
        .partition_point(|row| row.rect.bottom() <= y)
        .min(galley.rows.len().saturating_sub(1))
}

/// First and last glyph touched by the horizontal band. Cell edges come from
/// the next glyph so wide advances cannot make neighbours count as inside.
/// Character boundary nearest to `x`. Picking the nearest edge makes "just
/// before a word" put the caret before that word even when the pointer lands
/// in the preceding space.
fn nearest_boundary(row: &egui::epaint::text::Row, x: f32) -> usize {
    let mut best = 0;
    let mut best_distance = f32::INFINITY;
    for position in 0..=row.glyphs.len() {
        let boundary = row.glyphs.get(position).map_or_else(
            || {
                row.glyphs
                    .last()
                    .map_or(0.0, |glyph| glyph.pos.x + glyph.advance_width)
            },
            |glyph| glyph.pos.x,
        );
        let distance = (x - boundary).abs();
        if distance < best_distance {
            best_distance = distance;
            best = position;
        }
    }
    best
}

pub(crate) fn char_ranges(galley: &egui::Galley, block: Block, base: usize) -> Vec<(usize, usize)> {
    let (_, _, top, bottom) = block.bounds();
    if galley.rows.is_empty() {
        return Vec::new();
    }
    let starts = row_starts(galley);
    let first = row_at(galley, top);
    let last = row_at(galley, bottom).min(galley.rows.len() - 1);
    let mut ranges = Vec::new();
    for (index, row) in galley.rows.iter().enumerate().take(last + 1).skip(first) {
        let anchor = nearest_boundary(row, block.anchor.x);
        let current = nearest_boundary(row, block.current.x);
        let (start, end) = (anchor.min(current), anchor.max(current));
        if end > start {
            ranges.push((base + starts[index] + start, base + starts[index] + end));
        }
    }
    ranges
}

/// Caret position per row at the active edge of the block.
pub(crate) fn caret_positions_for(galley: &egui::Galley, block: Block, base: usize) -> Vec<usize> {
    let (_, _, top, bottom) = block.bounds();
    if galley.rows.is_empty() {
        return Vec::new();
    }
    let starts = row_starts(galley);
    let first = row_at(galley, top);
    let last = row_at(galley, bottom).min(galley.rows.len() - 1);
    let mut carets = Vec::new();
    for (index, row) in galley.rows.iter().enumerate().take(last + 1).skip(first) {
        carets.push(base + starts[index] + nearest_boundary(row, block.current.x));
    }
    carets
}

/// Character edits for independent Alt-clicked carets.
pub(crate) fn edits_for_carets(
    text: &str,
    carets: &[usize],
    command: Command,
) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    carets
        .iter()
        .filter_map(|&caret| match command {
            Command::Insert | Command::Unindent => Some((caret, caret)),
            Command::Copy | Command::Cut => None,
            Command::Delete => {
                (chars.get(caret).is_some_and(|ch| *ch != '\n')).then_some((caret, caret + 1))
            }
            Command::Backspace => (caret > 0 && chars.get(caret - 1).is_some_and(|ch| *ch != '\n'))
                .then_some((caret - 1, caret)),
        })
        .collect()
}

/// Character edits for one command. Zero-width blocks act on carets: typing
/// inserts at every caret, Backspace/Delete remove one character per line.
pub(crate) fn edits_for(
    text: &str,
    galley: &egui::Galley,
    block: Block,
    carets: &[usize],
    base: usize,
    command: Command,
) -> Vec<(usize, usize)> {
    if !is_caret(block) {
        return char_ranges(galley, block, base);
    }
    let chars: Vec<char> = text.chars().collect();
    carets
        .iter()
        .filter_map(|&caret| match command {
            Command::Insert | Command::Unindent => Some((caret, caret)),
            Command::Copy | Command::Cut => None,
            Command::Delete => {
                (chars.get(caret).is_some_and(|ch| *ch != '\n')).then_some((caret, caret + 1))
            }
            Command::Backspace => (caret > 0 && chars.get(caret - 1).is_some_and(|ch| *ch != '\n'))
                .then_some((caret - 1, caret)),
        })
        .collect()
}

/// Text covered by character edits, joined by newlines (block copy).
pub(crate) fn copy_edits(text: &str, edits: &[(usize, usize)]) -> String {
    edits
        .iter()
        .filter_map(|&(start, end)| {
            text.get(crate::text_tools::byte_at(text, start)..crate::text_tools::byte_at(text, end))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrow {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// Consume one arrow key so the single TextEdit cursor never moves instead.
pub(crate) fn take_arrow(ui: &egui::Ui) -> Option<Arrow> {
    // TextEdit may already have focused the key event on macOS; consume the
    // raw event too, otherwise the native editor handles it and multi-caret
    // movement appears dead. Modifiers are deliberately ignored here because
    // this mode owns plain cursor movement only.
    let raw = ui.input_mut(|input| {
        let mut found = None;
        input.events.retain(|event| {
            let hit = match event {
                egui::Event::Key { key, pressed: true, .. } => match key {
                    egui::Key::ArrowLeft => Some(Arrow::Left),
                    egui::Key::ArrowRight => Some(Arrow::Right),
                    egui::Key::ArrowUp => Some(Arrow::Up),
                    egui::Key::ArrowDown => Some(Arrow::Down),
                    egui::Key::Home => Some(Arrow::Home),
                    egui::Key::End => Some(Arrow::End),
                    _ => None,
                },
                _ => None,
            };
            if let Some(hit) = hit
                && found.is_none()
            {
                found = Some(hit);
                return false;
            }
            true
        });
        found
    });
    if raw.is_some() { return raw; }
    ui.input_mut(|input| {
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
            return Some(Arrow::Left);
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
            return Some(Arrow::Right);
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
            return Some(Arrow::Up);
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
            return Some(Arrow::Down);
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
            return Some(Arrow::Home);
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
            return Some(Arrow::End);
        }
        None
    })
}

fn line_starts(chars: &[char]) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, ch) in chars.iter().enumerate() {
        if *ch == '\n' {
            starts.push(index + 1);
        }
    }
    starts
}

/// Move every caret for one arrow press. Left/Right step within the current
/// line and cross line boundaries; Up/Down keep the column, clamped to the
/// target line length. Duplicates collapse so two lines cannot share a caret.
pub(crate) fn move_carets(text: &str, carets: &mut Vec<usize>, arrow: Arrow) {
    let chars: Vec<char> = text.chars().collect();
    let starts = line_starts(&chars);
    for caret in carets.iter_mut() {
        let mut index = *caret;
        match arrow {
            Arrow::Left => index = index.saturating_sub(1),
            Arrow::Right => index = (index + 1).min(chars.len()),
            Arrow::Home => {
                let line = starts.partition_point(|start| *start <= index).saturating_sub(1);
                let start = starts[line];
                let end = starts.get(line + 1).map_or(chars.len(), |next| next - 1);
                let first_text = (start..end)
                    .find(|at| !matches!(chars[*at], ' ' | '\t'))
                    .unwrap_or(end);
                index = if index > first_text { first_text } else { start };
            }
            Arrow::End => {
                let line = starts.partition_point(|start| *start <= index).saturating_sub(1);
                index = starts.get(line + 1).map_or(chars.len(), |next| next - 1);
            }
            Arrow::Up | Arrow::Down => {
                let line = starts
                    .partition_point(|start| *start <= index)
                    .saturating_sub(1);
                let column = index - starts[line];
                let target = match arrow {
                    Arrow::Up if line > 0 => line - 1,
                    Arrow::Down if line + 1 < starts.len() => line + 1,
                    _ => line,
                };
                let target_start = starts[target];
                let target_end = starts.get(target + 1).map_or(chars.len(), |next| next - 1);
                index = target_start + column.min(target_end.saturating_sub(target_start));
            }
        }
        *caret = index;
    }
    carets.sort_unstable();
    carets.dedup();
}

/// Special input produces per-caret replacements and remaps all caret offsets.
/// Returns None for ordinary text so paste and typing retain their exact bytes.
pub(crate) fn indent_input(text:&str,carets:&[usize],ranges:&[(usize,usize)],input:&str,unindent:bool,mode:crate::whitespace::TabMode,newline:&str)->Option<(String,Vec<usize>)> {
    if !unindent && input!="\t" && input!="\n" {return None;}
    let chars:Vec<_>=text.chars().collect();
    let mut edits:Vec<(usize,usize,String)>=Vec::new();
    let targets:Vec<_>=if ranges.is_empty(){carets.iter().map(|&p|(p,p)).collect()}else{ranges.to_vec()};
    for (a,b) in targets {
        let start=a.min(chars.len());let end=b.min(chars.len()).max(start);
        let line=chars[..start].iter().rposition(|&c|c=='\n').map_or(0,|i|i+1);
        let leading=chars[line..].iter().take_while(|&&c|c==' '||c=='\t').count();
        if unindent {
            let count=if chars.get(line)==Some(&'\t'){1}else{chars[line..].iter().take_while(|&&c|c==' ').count().min(mode.width())};
            if count>0 {edits.push((line,line+count,String::new()));}
        }else{
            let replacement=if input=="\t" {
                if mode==crate::whitespace::TabMode::Default {"\t".into()}else{" ".repeat(mode.width())}
            }else{format!("{}{}",newline,chars[line..(line+leading).min(start)].iter().collect::<String>())};
            edits.push((start,end,replacement));
        }
    }
    edits.sort_by_key(|e|e.0);edits.dedup_by(|a,b|a.0==b.0 && a.1==b.1);
    let positions:Vec<_>=if unindent {if carets.is_empty(){ranges.iter().map(|r|r.0).collect()}else{carets.to_vec()}}else{edits.iter().map(|e|e.0).collect()};
    let mut result=text.to_owned();
    for (a,b,value) in edits.iter().rev(){result.replace_range(crate::text_tools::byte_at(text,*a)..crate::text_tools::byte_at(text,*b),value);}
    let mut mapped:Vec<_>=positions.into_iter().map(|position|{
        let mut shift=0isize;
        for(a,b,value)in &edits{
            if position<*a {break;}
            let added=value.chars().count();
            if position<=*b {return (*a as isize+shift+added as isize).max(0)as usize;}
            shift+=added as isize-(*b-*a)as isize;
        }
        (position as isize+shift).max(0)as usize
    }).collect();mapped.sort_unstable();mapped.dedup();
    Some((result,mapped))
}

/// Apply replacements defined by absolute character ranges. Empty ranges are
/// insertions; a non-empty range is replaced by `replacement` on every line.
pub(crate) fn apply_edits(text: &str, edits: &[(usize, usize)], replacement: &str) -> String {
    let mut ranges: Vec<(usize, usize)> = edits
        .iter()
        .map(|&(start, end)| {
            (
                crate::text_tools::byte_at(text, start),
                crate::text_tools::byte_at(text, end),
            )
        })
        .collect();
    ranges.sort_by_key(|range| range.0);
    let mut out = String::with_capacity(text.len() + replacement.len() * ranges.len());
    let mut at = 0;
    for (start, end) in ranges {
        if start < at {
            continue;
        }
        if let Some(part) = text.get(at..start) {
            out.push_str(part);
        }
        out.push_str(replacement);
        at = end.min(text.len());
    }
    if let Some(part) = text.get(at..) {
        out.push_str(part);
    }
    out
}

pub(crate) fn paint_carets(
    ui: &egui::Ui,
    origin: egui::Pos2,
    galley: &egui::Galley,
    carets: &[usize],
    base: usize,
    color: egui::Color32,
) {
    // Blink like a native text caret instead of a static rule.
    let phase = ui.input(|input| input.time) % 1.06;
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(50));
    if phase >= 0.53 {
        return;
    }
    let painter = ui.painter_at(ui.clip_rect());
    for &caret in carets {
        let rect = galley.pos_from_ccursor(egui::text::CCursor::new(caret.saturating_sub(base)));
        painter.line_segment(
            [
                origin + rect.left_top().to_vec2(),
                origin + rect.left_bottom().to_vec2(),
            ],
            egui::Stroke::new(2.0_f32, color),
        );
    }
}

/// Translucent selection fill. Painting happens after the TextEdit has drawn
/// its glyphs, so an opaque fill would hide the very text being selected.
pub(crate) fn selection_fill(ui: &egui::Ui) -> egui::Color32 {
    let color = ui.visuals().selection.bg_fill;
    egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90)
}

pub(crate) fn paint(
    ui: &egui::Ui,
    origin: egui::Pos2,
    galley: &egui::Galley,
    block: Block,
    color: egui::Color32,
) {
    let (_, _, top, bottom) = block.bounds();
    let painter = ui.painter_at(ui.clip_rect());
    for row in &galley.rows {
        // Compare in galley space; only the final rect switches to screen space.
        let row_top = row.rect.top();
        let row_bottom = row.rect.bottom();
        if row_bottom < top || row_top > bottom {
            continue;
        }
        let anchor = nearest_boundary(row, block.anchor.x);
        let current = nearest_boundary(row, block.current.x);
        let (start, end) = (anchor.min(current), anchor.max(current));
        if end <= start {
            continue;
        }
        let x0 = origin.x + row.glyphs.get(start).map_or(0.0, |glyph| glyph.pos.x);
        let x1 = origin.x
            + row.glyphs.get(end).map_or_else(
                || {
                    row.glyphs
                        .last()
                        .map_or(x0, |glyph| glyph.pos.x + glyph.advance_width)
                },
                |glyph| glyph.pos.x,
            );
        if x1 > x0 {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(x0, origin.y + row_top),
                    egui::pos2(x1, origin.y + row_bottom),
                ),
                0.0,
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn galley(ui: &egui::Ui, text: &str) -> std::sync::Arc<egui::Galley> {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::monospace(14.0),
                color: egui::Color32::WHITE,
                ..Default::default()
            },
        );
        ui.fonts(|fonts| fonts.layout_job(job))
    }

    fn with_galley<T>(text: &str, run: impl FnOnce(&egui::Galley, egui::Pos2) -> T) -> T {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut run = Some(run);
        let mut result = None;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let galley = galley(ui, text);
                let run = run.take().expect("run once");
                result = Some(run(&galley, ui.min_rect().min));
            });
        });
        result.unwrap()
    }

    #[test]
    fn ranges_follow_a_vertical_band_across_lines() {
        let text = "abcdef\nabcdef\nabcdef";
        with_galley(text, |galley, origin| {
            let row = &galley.rows[0];
            let left = row.glyphs[2].pos.x + 0.1;
            let right = row.glyphs[4].pos.x - 0.1;
            let block = Block {
                anchor: egui::pos2(left, row.rect.top() + 1.0),
                current: egui::pos2(right, galley.rows[2].rect.bottom() - 1.0),
            };
            let ranges = char_ranges(galley, block, 0);
            assert_eq!(ranges, vec![(2, 4), (9, 11), (16, 18)]);
            let edits: Vec<(usize, usize)> = ranges.clone();
            assert_eq!(copy_edits(text, &edits), "cd\ncd\ncd");
            assert_eq!(apply_edits(text, &edits, ""), "abef\nabef\nabef");
            let _ = origin;
        });
    }

    #[test]
    fn reverse_and_empty_blocks_are_safe() {
        let text = "one\ntwo\nthree";
        with_galley(text, |galley, _| {
            let top = galley.rows[0].rect.top() + 1.0;
            let bottom = galley.rows[2].rect.bottom() - 1.0;
            let first_char_end = galley.rows[0].glyphs[1].pos.x - 0.1;
            let forward = char_ranges(
                galley,
                Block {
                    anchor: egui::pos2(0.0, top),
                    current: egui::pos2(first_char_end, bottom),
                },
                0,
            );
            let backward = char_ranges(
                galley,
                Block {
                    anchor: egui::pos2(first_char_end, bottom),
                    current: egui::pos2(0.0, top),
                },
                0,
            );
            assert_eq!(forward, backward);
            assert_eq!(forward, vec![(0, 1), (4, 5), (8, 9)]);
            let empty = char_ranges(
                galley,
                Block {
                    anchor: egui::pos2(500.0, top),
                    current: egui::pos2(500.0, bottom),
                },
                0,
            );
            assert!(empty.is_empty());
        });
    }

    #[test]
    fn middle_drag_selects_a_column_and_copy_then_delete_use_it() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("abcdef\nabcdef\nabcdef".into());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        let mut frame = 0;
        let mut draw = |app: &mut crate::LiteTextApp, events: Vec<egui::Event>| {
            frame += 1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    time: Some(frame as f64 * 0.05),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            crate::Lang::En,
                        );
                    });
                },
            )
        };
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let (origin, rows) = ctx
            .data(|d| {
                d.get_temp::<(egui::Pos2, Vec<(f32, Vec<f32>)>)>(egui::Id::new((
                    "block_geometry",
                    id,
                )))
            })
            .unwrap();
        let x = origin.x + rows[0].1[2] + 0.5;
        let y0 = origin.y + rows[0].0 + 2.0;
        let y2 = origin.y + rows[2].0 + 2.0;
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(x, y0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw(&mut app, vec![egui::Event::PointerMoved(egui::pos2(x, y2))]);
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x, y2),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert!(
            app.active().unwrap().editor_state.block.is_some(),
            "middle drag keeps a block selection"
        );

        let copy = draw(&mut app, vec![egui::Event::Copy]);
        let text = copy
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
        assert_eq!(text.as_deref(), Some(""), "carets alone select no text");

        draw(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("abdef\nabdef\nabdef")
        );
        assert!(
            app.active().unwrap().editor_state.block.is_some(),
            "carets stay for repeated multi-line deletion"
        );
    }

    fn three_line_app(ctx: &egui::Context) -> (crate::LiteTextApp, u64) {
        crate::setup_fonts(ctx);
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("abcdef\nabcdef\nabcdef".into());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        (app, id)
    }

    fn draw_editor(
        ctx: &egui::Context,
        app: &mut crate::LiteTextApp,
        frame: &mut i32,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        *frame += 1;
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                time: Some(*frame as f64 * 0.05),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        app.active_mut().unwrap(),
                        &crate::DARK,
                        false,
                        crate::Lang::En,
                    );
                });
            },
        )
    }

    fn block_geometry(ctx: &egui::Context, id: u64) -> (egui::Pos2, Vec<(f32, Vec<f32>)>) {
        ctx.data(|d| {
            d.get_temp::<(egui::Pos2, Vec<(f32, Vec<f32>)>)>(egui::Id::new(("block_geometry", id)))
        })
        .unwrap()
    }

    #[test]
    fn clicking_elsewhere_leaves_column_mode_and_moves_the_caret() {
        let ctx = egui::Context::default();
        let (mut app, id) = three_line_app(&ctx);
        let mut frame = 0;
        for _ in 0..3 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let (origin, rows) = block_geometry(&ctx, id);
        let x = origin.x + rows[0].1[2] + 0.5;
        let y0 = origin.y + rows[0].0 + 2.0;
        let y2 = origin.y + rows[2].0 + 2.0;
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(x, y0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerMoved(egui::pos2(x, y2))],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x, y2),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.active().unwrap().editor_state.block.is_some());
        let click = egui::pos2(origin.x + rows[0].1[1] + 0.5, y0);
        for pressed in [true, false] {
            draw_editor(
                &ctx,
                &mut app,
                &mut frame,
                vec![
                    egui::Event::PointerMoved(click),
                    egui::Event::PointerButton {
                        pos: click,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        draw_editor(&ctx, &mut app, &mut frame, vec![]);
        assert!(
            app.active().unwrap().editor_state.block.is_none(),
            "a normal click exits column mode"
        );
        let editor_id = egui::Id::new("draft_editor").with(id);
        let cursor = egui::TextEdit::load_state(&ctx, editor_id)
            .and_then(|state| state.cursor.char_range())
            .unwrap();
        assert_eq!(cursor.primary.index, 1, "the caret follows the click");
    }

    #[test]
    fn painted_rows_match_the_caret_rows() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut tops: Vec<f32> = Vec::new();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let text = (0..10).map(|i| format!("line{i}\n")).collect::<String>();
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    &text,
                    0.0,
                    egui::TextFormat {
                        font_id: egui::FontId::monospace(14.0),
                        color: egui::Color32::WHITE,
                        ..Default::default()
                    },
                );
                let galley = ui.fonts(|fonts| fonts.layout_job(job));
                let origin = egui::pos2(20.0, 60.0);
                tops = galley
                    .rows
                    .iter()
                    .map(|row| origin.y + row.rect.top())
                    .collect();
                let block = Block {
                    anchor: egui::pos2(
                        galley.rows[1].glyphs[2].pos.x,
                        galley.rows[1].rect.top() + 1.0,
                    ),
                    current: egui::pos2(
                        galley.rows[8].glyphs[4].pos.x,
                        galley.rows[8].rect.bottom() - 1.0,
                    ),
                };
                paint(ui, origin, &galley, block, egui::Color32::RED);
            });
        });
        let rows: Vec<f32> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == egui::Color32::RED => Some(rect.rect.top()),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 8, "rows 1..=8 must be filled");
        assert!(
            (rows[0] - tops[1]).abs() < 0.1,
            "first filled row is the anchor row"
        );
        assert!(
            (rows[7] - tops[8]).abs() < 0.1,
            "last filled row is the pointer row"
        );
    }

    #[test]
    fn selection_fill_keeps_the_text_readable() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let fill = selection_fill(ui);
                assert!(
                    fill.a() < 200,
                    "selection must not cover the glyphs: {fill:?}"
                );
            });
        });
    }

    #[test]
    fn arrows_move_every_caret_and_keep_the_column() {
        let text = "abcdef\nabc\nabcdef";
        let mut carets = vec![1, 8, 15];
        move_carets(text, &mut carets, Arrow::Right);
        assert_eq!(carets, vec![2, 9, 16]);
        move_carets(text, &mut carets, Arrow::Left);
        assert_eq!(carets, vec![1, 8, 15]);
        move_carets(text, &mut carets, Arrow::Down);
        assert_eq!(carets, vec![8, 12, 15]);
        move_carets(text, &mut carets, Arrow::Up);
        // The short middle line clamps the long caret to its end.
        assert_eq!(carets, vec![1, 8, 10]);
    }

    #[test]
    fn arrows_cross_line_boundaries_and_never_escape_the_buffer() {
        let text = "ab\ncd";
        let mut carets = vec![0, 2];
        move_carets(text, &mut carets, Arrow::Left);
        assert_eq!(carets, vec![0, 1]);
        let mut carets = vec![5];
        move_carets(text, &mut carets, Arrow::Right);
        assert_eq!(carets, vec![5], "right at the end stays put");
        let mut carets = vec![0];
        move_carets(text, &mut carets, Arrow::Up);
        assert_eq!(carets, vec![0], "up on the first line stays put");
        let mut carets = vec![2];
        move_carets(text, &mut carets, Arrow::Down);
        assert_eq!(
            carets,
            vec![5],
            "down from a line end reaches the next line"
        );
    }

    #[test]
    fn tab_enter_and_unindent_respect_each_line_and_settings(){
        use crate::whitespace::TabMode;
        let (text,carets)=indent_input("a\nb",&[1,3],&[(1,1),(3,3)],"\t",false,TabMode::Spaces2,"\n").unwrap();
        assert_eq!(text,"a  \nb  ");assert_eq!(carets,vec![3,7]);
        let (text,carets)=indent_input("  aa\n\tbb",&[4,8],&[(4,4),(8,8)],"\n",false,TabMode::Default,"\r\n").unwrap();
        assert_eq!(text,"  aa\r\n  \n\tbb\r\n\t");assert_eq!(carets,vec![8,15]);
        let (text,carets)=indent_input("    abc",&[5,7],&[(5,5),(7,7)],"",true,TabMode::Spaces2,"\n").unwrap();
        assert_eq!(text,"  abc");assert_eq!(carets,vec![3,5]);
        let (text,_)=indent_input("abc",&[1],&[(1,1)],"",true,TabMode::Spaces4,"\n").unwrap();assert_eq!(text,"abc");
        assert!(indent_input("x",&[1],&[],"pasted\ntext",false,TabMode::Spaces4,"\n").is_none());
    }

    #[test]
    fn home_and_end_move_every_caret_to_its_own_line_boundary() {
        let text = "  ab\n\tcd\nef";
        let mut carets = vec![4, 8];
        move_carets(text, &mut carets, Arrow::Home);
        assert_eq!(carets, vec![2, 6], "Home first reaches the first character");
        move_carets(text, &mut carets, Arrow::Home);
        assert_eq!(carets, vec![0, 5], "a second Home reaches the line start");
        move_carets(text, &mut carets, Arrow::End);
        assert_eq!(carets, vec![4, 8], "End stops before the newline");
        let mut carets = vec![3, 7];
        move_carets(text, &mut carets, Arrow::Home);
        assert_eq!(carets, vec![2, 6], "each line moves independently");
    }

    #[test]
    fn middle_drag_never_pans_the_workspace() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        let body = (0..400)
            .map(|i| format!("line {i} content\n"))
            .collect::<String>();
        app.active_mut().unwrap().draft_text = Some(body);
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        let mut frame = 0;
        for _ in 0..4 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let scroll = |ctx: &egui::Context| {
            ctx.data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id,
                )))
            })
            .unwrap()
            .1
            .y
        };
        let before = scroll(&ctx);
        let (origin, rows) = block_geometry(&ctx, id);
        let x = origin.x + rows[0].1[1] + 0.5;
        let start = egui::pos2(x, origin.y + rows[0].0 + 2.0);
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        for step in 1..=6 {
            let y = start.y + step as f32 * 30.0;
            draw_editor(
                &ctx,
                &mut app,
                &mut frame,
                vec![egui::Event::PointerMoved(egui::pos2(x, y))],
            );
        }
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x, start.y + 180.0),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert_eq!(scroll(&ctx), before, "middle drag must not pan the text");
        assert!(
            app.active().unwrap().editor_state.block.is_some()
                || app.active().unwrap().editor_state.block_carets.is_empty()
        );
    }

    #[test]
    fn alt_click_adds_independent_carets_and_escape_exits() {
        let ctx = egui::Context::default();
        let (mut app, id) = three_line_app(&ctx);
        let mut frame = 0;
        for _ in 0..3 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let (origin, rows) = block_geometry(&ctx, id);
        let alt = egui::Modifiers {
            alt: true,
            ..Default::default()
        };
        for target in [(0usize, 1usize), (2, 3)] {
            let pos = origin + egui::vec2(rows[target.0].1[target.1] + 0.5, rows[target.0].0 + 2.0);
            for pressed in [true, false] {
                draw_editor(
                    &ctx,
                    &mut app,
                    &mut frame,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: alt,
                        },
                    ],
                );
            }
        }
        assert!(app.active().unwrap().editor_state.caret_active);
        assert_eq!(app.active().unwrap().editor_state.block_carets.len(), 2);
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::Text("Q".into())],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("aQbcdef\nabcdef\nabcQdef")
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                app.handle_shortcuts(ctx);
            },
        );
        assert!(
            !app.active().unwrap().editor_state.caret_active,
            "Esc restores one cursor"
        );
        assert!(app.active().unwrap().editor_state.block_carets.is_empty());
    }

    #[test]
    fn enter_and_tab_insert_at_every_caret() {
        let ctx = egui::Context::default();
        let (mut app, id) = three_line_app(&ctx);
        let mut frame = 0;
        for _ in 0..3 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let (origin, rows) = block_geometry(&ctx, id);
        let x = origin.x + rows[0].1[1] + 0.5;
        let y0 = origin.y + rows[0].0 + 2.0;
        let y2 = origin.y + rows[2].0 + 2.0;
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(x, y0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerMoved(egui::pos2(x, y2))],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x, y2),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("a\nbcdef\na\nbcdef\na\nbcdef")
        );

        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let text = app.active().unwrap().draft_text.clone().unwrap();
        assert_eq!(
            text.matches('\t').count(),
            3,
            "Tab inserts at every caret: {text:?}"
        );
    }

    #[test]
    fn dragging_past_the_bottom_edge_auto_scrolls() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        let body = (0..400)
            .map(|i| format!("line {i} content\n"))
            .collect::<String>();
        app.active_mut().unwrap().draft_text = Some(body);
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        let mut frame = 0;
        for _ in 0..4 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let scroll = |ctx: &egui::Context| {
            ctx.data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id,
                )))
            })
            .unwrap()
        };
        let (_, offset, viewport) = scroll(&ctx);
        let (origin, rows) = block_geometry(&ctx, id);
        let x = origin.x + rows[0].1[1] + 0.5;
        let start = egui::pos2(x, origin.y + rows[0].0 + 2.0);
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        let edge = egui::pos2(x, viewport.bottom() - 2.0);
        for _ in 0..10 {
            draw_editor(
                &ctx,
                &mut app,
                &mut frame,
                vec![egui::Event::PointerMoved(edge)],
            );
        }
        let (_, after, _) = scroll(&ctx);
        assert!(
            after.y > offset.y + 20.0,
            "drag at the bottom edge must scroll: {offset:?} -> {after:?}"
        );
        assert!(
            app.active().unwrap().editor_state.block.is_some(),
            "selection keeps extending"
        );
    }

    #[test]
    fn escape_leaves_the_caret_column() {
        let ctx = egui::Context::default();
        let (mut app, id) = three_line_app(&ctx);
        let mut frame = 0;
        for _ in 0..3 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let (origin, rows) = block_geometry(&ctx, id);
        let x = origin.x + rows[0].1[1] + 0.5;
        let y0 = origin.y + rows[0].0 + 2.0;
        let y2 = origin.y + rows[2].0 + 2.0;
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(x, y0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerMoved(egui::pos2(x, y2))],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x, y2),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.active().unwrap().editor_state.block.is_some());
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                app.handle_shortcuts(ctx);
            },
        );
        assert!(
            app.active().unwrap().editor_state.block.is_none(),
            "Esc exits multi-caret"
        );
    }

    #[test]
    fn small_horizontal_jitter_still_produces_carets_not_a_block() {
        let ctx = egui::Context::default();
        let (mut app, id) = three_line_app(&ctx);
        let mut frame = 0;
        for _ in 0..3 {
            draw_editor(&ctx, &mut app, &mut frame, vec![]);
        }
        let (origin, rows) = block_geometry(&ctx, id);
        let x = origin.x + rows[0].1[1] + 0.5;
        let y0 = origin.y + rows[0].0 + 2.0;
        let y2 = origin.y + rows[2].0 + 2.0;
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(x, y0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerMoved(egui::pos2(x + 3.0, y2))],
        );
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x + 3.0, y2),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        for ch in ["Z", "Y", "X"] {
            draw_editor(
                &ctx,
                &mut app,
                &mut frame,
                vec![egui::Event::Text(ch.to_owned())],
            );
        }
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("aZYXbcdef\naZYXbcdef\naZYXbcdef")
        );
        assert!(
            app.active().unwrap().editor_state.block.is_some(),
            "typing keeps the caret column active"
        );
    }

    #[test]
    fn column_carets_insert_typed_text_on_every_line() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let source = [
            "    ax = df.plot(",
            "        kind='line',",
            "        title='count',",
            "        ylabel='count',",
            "        xlabel='date',",
            "        grid=True,",
            "        marker='o',",
            "        linestyle='-',",
            "        color='blue',",
            "        figsize=(10, 5)",
            "    )",
        ]
        .join("\n");
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some(source.clone());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        let mut frame = 0;
        let mut draw = |app: &mut crate::LiteTextApp, events: Vec<egui::Event>| {
            frame += 1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 700.0),
                    )),
                    time: Some(frame as f64 * 0.05),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            crate::Lang::En,
                        );
                    });
                },
            )
        };
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let (origin, rows) = ctx
            .data(|d| {
                d.get_temp::<(egui::Pos2, Vec<(f32, Vec<f32>)>)>(egui::Id::new((
                    "block_geometry",
                    id,
                )))
            })
            .unwrap();
        // Two points left of the `k` still snap to the boundary before it.
        let start = origin + egui::vec2(rows[1].1[8] - 2.0, rows[1].0 + 2.0);
        let end = origin + egui::vec2(rows[9].1[8] - 2.0, rows[9].0 + 2.0);
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw(&mut app, vec![egui::Event::PointerMoved(end)]);
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        for ch in ["x", "y", "z"] {
            draw(&mut app, vec![egui::Event::Text(ch.to_owned())]);
        }
        let updated = app.active().unwrap().draft_text.clone().unwrap();
        let lines: Vec<&str> = updated.split('\n').collect();
        assert_eq!(lines[0], "    ax = df.plot(");
        for line in &lines[1..=9] {
            assert!(
                line.starts_with("        xyz"),
                "line must be prefixed: {line:?}"
            );
        }
        assert_eq!(
            lines[1], "        xyzkind='line',",
            "a caret just left of the word must not leave a gap"
        );
        assert_eq!(lines[10], "    )");
        assert!(
            app.active().unwrap().editor_state.block.is_some(),
            "carets remain active after typing"
        );

        draw(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let after = app.active().unwrap().draft_text.clone().unwrap();
        for line in after.split('\n').skip(1).take(9) {
            assert!(
                line.starts_with("        xy") && !line.starts_with("        xyz"),
                "one Backspace removes one character per line: {line:?}"
            );
        }
    }

    #[test]
    fn diagonal_block_copies_only_the_column_band() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("abcdefgh\nabcdefgh\nabcdefgh".into());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        let mut frame = 0;
        let mut draw = |app: &mut crate::LiteTextApp, events: Vec<egui::Event>| {
            frame += 1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    time: Some(frame as f64 * 0.05),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            crate::Lang::En,
                        );
                    });
                },
            )
        };
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let (origin, rows) = ctx
            .data(|d| {
                d.get_temp::<(egui::Pos2, Vec<(f32, Vec<f32>)>)>(egui::Id::new((
                    "block_geometry",
                    id,
                )))
            })
            .unwrap();
        let start = origin + egui::vec2(rows[0].1[2] + 0.5, rows[0].0 + 2.0);
        let end = origin + egui::vec2(rows[2].1[5] - 0.1, rows[2].0 + 2.0);
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw(&mut app, vec![egui::Event::PointerMoved(end)]);
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        let editor_id = egui::Id::new("draft_editor").with(id);
        let cursor = egui::TextEdit::load_state(&ctx, editor_id)
            .and_then(|state| state.cursor.char_range())
            .expect("editor keeps a cursor");
        assert_eq!(
            cursor.primary.index, cursor.secondary.index,
            "middle drag must not create a linear TextEdit selection"
        );
        let copy = draw(&mut app, vec![egui::Event::Copy]);
        let copied = copy
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
        assert_eq!(copied.as_deref(), Some("cde\ncde\ncde"));
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::Text("Z".into())],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("abZfgh\nabZfgh\nabZfgh"),
            "typing replaces every row segment"
        );
        assert!(app.active().unwrap().editor_state.caret_active);
        assert!(app.active().unwrap().editor_state.block.is_none());
        draw_editor(
            &ctx,
            &mut app,
            &mut frame,
            vec![egui::Event::Text("Y".into())],
        );
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("abZYfgh\nabZYfgh\nabZYfgh"),
            "input continues after a block edit"
        );
    }

    #[test]
    fn windowed_large_file_supports_the_same_block_selection() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        let body = (0..2000)
            .map(|i| format!("abcdef{i}\n"))
            .collect::<String>();
        app.active_mut().unwrap().draft_text = Some(body.clone());
        app.active_mut().unwrap().sync_draft();
        let id = app.active_id.unwrap();
        app.active_mut().unwrap().activate_large(&ctx);
        assert!(app.active().unwrap().editor_state.large.active);
        let mut frame = 0;
        let mut draw = |app: &mut crate::LiteTextApp, events: Vec<egui::Event>| {
            frame += 1;
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    time: Some(frame as f64 * 0.05),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::draft_editor(
                            ui,
                            app.active_mut().unwrap(),
                            &crate::DARK,
                            false,
                            crate::Lang::En,
                        );
                    });
                },
            )
        };
        for _ in 0..3 {
            draw(&mut app, vec![]);
        }
        let (origin, rows) = ctx
            .data(|d| {
                d.get_temp::<(egui::Pos2, Vec<(f32, Vec<f32>)>)>(egui::Id::new((
                    "block_geometry",
                    id,
                )))
            })
            .unwrap();
        let x = origin.x + rows[0].1[2] + 0.5;
        let y0 = origin.y + rows[0].0 + 2.0;
        let y2 = origin.y + rows[2].0 + 2.0;
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(egui::pos2(x, y0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(x, y0),
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        draw(&mut app, vec![egui::Event::PointerMoved(egui::pos2(x, y2))]);
        draw(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(x, y2),
                button: egui::PointerButton::Middle,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        let copy = draw(&mut app, vec![egui::Event::Copy]);
        let copied = copy
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
        assert_eq!(copied.as_deref(), Some(""), "carets alone select no text");
        draw(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let updated = app.active().unwrap().draft_text.clone().unwrap();
        assert!(
            updated.starts_with("abdef0\nabdef1\nabdef2\n"),
            "{:?}",
            &updated[..40]
        );
    }

    #[test]
    fn large_file_base_offset_is_applied() {
        with_galley("abcd\nefgh", |galley, _| {
            let first_char_end = galley.rows[0].glyphs[1].pos.x - 0.1;
            let block = Block {
                anchor: egui::pos2(0.0, galley.rows[0].rect.top() + 1.0),
                current: egui::pos2(first_char_end, galley.rows[1].rect.bottom() - 1.0),
            };
            assert_eq!(
                char_ranges(galley, block, 100),
                vec![(100, 101), (105, 106)]
            );
        });
    }
}
