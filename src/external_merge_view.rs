//! Virtualized, aligned three-pane merge presentation. No document mutation.
use super::*;

#[cfg(test)]
#[path = "external_merge_view_tests.rs"]
mod tests;

pub(super) struct ResultView {
    pub projection: crate::external_merge::Projection,
    pub(super) error: Option<&'static str>,
    slots: Vec<(usize, usize)>,
    starts: Vec<usize>,
}

impl ResultView {
    pub fn new(diff: &text_diff::Diff, plan: &Plan) -> Self {
        let (projection, error) = match plan.projection(diff) {
            Ok(projection) => (projection, None),
            Err(error) => (
                crate::external_merge::Projection {
                    lines: Vec::new(),
                    rows: vec![0..0; diff.rows.len()],
                },
                Some(error),
            ),
        };
        let mut slots = Vec::with_capacity(diff.rows.len());
        let mut starts = Vec::with_capacity(diff.rows.len());
        for (row, output) in projection.rows.iter().enumerate() {
            starts.push(slots.len());
            if diff.changes.binary_search(&row).is_ok() {
                slots.push((row, usize::MAX));
            }
            for sub in 0..output.len().max(1) {
                slots.push((row, sub));
            }
        }
        Self {
            projection,
            error,
            slots,
            starts,
        }
    }
}

/// Draw action symbols as vectors: the default font need not contain arrows.
pub(super) fn symbol_button(ui: &mut egui::Ui, caption: &str, selected: bool) -> egui::Response {
    let response = ui.add(
        egui::Button::new("")
            .selected(selected)
            .min_size(egui::vec2(28.0, 20.0)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, caption)
    });
    let color = ui.style().interact(&response).fg_stroke.color;
    let stroke = egui::Stroke::new(1.4_f32, color);
    let center = response.rect.center();
    let painter = ui
        .painter()
        .with_clip_rect(response.rect.intersect(ui.clip_rect()));
    let line = |a: [f32; 2], b: [f32; 2]| {
        painter.line_segment(
            [
                center + egui::vec2(a[0], a[1]),
                center + egui::vec2(b[0], b[1]),
            ],
            stroke,
        );
    };
    match caption {
        "✓" => {
            line([-5.0, 0.0], [-1.0, 4.0]);
            line([-1.0, 4.0], [6.0, -4.0]);
        }
        "×" => {
            line([-4.0, -4.0], [4.0, 4.0]);
            line([-4.0, 4.0], [4.0, -4.0]);
        }
        "↑" | "↓" => {
            let d = if caption == "↑" { -1.0 } else { 1.0 };
            line([0.0, -5.0], [0.0, 5.0]);
            line([0.0, 5.0 * d], [-4.0, d]);
            line([0.0, 5.0 * d], [4.0, d]);
        }
        _ => {
            let d = if matches!(caption, "←" | "⇇" | "▰ ←") {
                -1.0
            } else {
                1.0
            };
            let double = matches!(caption, "⇉" | "⇇");
            let block = matches!(caption, "→ ▰" | "▰ ←");
            line([-6.0 * d, 0.0], [5.0 * d, 0.0]);
            line([d, -4.0], [5.0 * d, 0.0]);
            line([d, 4.0], [5.0 * d, 0.0]);
            if double {
                line([-4.0 * d, -4.0], [0.0, 0.0]);
                line([-4.0 * d, 4.0], [0.0, 0.0]);
            }
            if block {
                line([8.0 * d, -5.0], [8.0 * d, 5.0]);
            }
        }
    }
    response
}

fn icon(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: impl std::hash::Hash,
    caption: &str,
    selected: bool,
    enabled: bool,
    tip: &str,
) -> egui::Response {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child
        .add_enabled_ui(enabled, |ui| symbol_button(ui, caption, selected))
        .inner
        .on_hover_text(tip)
}

pub(super) fn draw(
    ui: &mut egui::Ui,
    diff: &text_diff::Diff,
    columns: usize,
    view: &ResultView,
    scroll_to: &mut Option<usize>,
    pal: &Palette,
    resolution: (&mut Plan, &mut LineSelection, Lang, bool),
) -> bool {
    let (plan, selection, lang, enabled) = resolution;
    let mut changed = false;
    let height = ui.text_style_height(&egui::TextStyle::Monospace).max(16.0) + 4.0;
    let width = ui.available_width();
    let pane = (width - 64.0) / 3.0;
    let bounds = [
        (0.0, pane),
        (pane + 32.0, pane * 2.0 + 32.0),
        (pane * 2.0 + 64.0, width),
    ];
    let base = ui.cursor().min.x;
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::hover());
    for (column, title, color) in [
        (0, label(lang, "工作副本", "Working copy"), pal.accent),
        (
            1,
            if plan.unresolved() > 0 {
                label(lang, "结果草稿", "Result draft")
            } else {
                label(lang, "最终结果", "Final result")
            },
            pal.recovery_backed_up,
        ),
        (
            2,
            label(lang, "磁盘版本", "Disk version"),
            pal.recovery_pending,
        ),
    ] {
        let rect = egui::Rect::from_min_max(
            egui::pos2(base + bounds[column].0, header.min.y),
            egui::pos2(base + bounds[column].1, header.max.y),
        );
        ui.painter()
            .rect_filled(rect, 4.0, color.gamma_multiply(0.12));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            title,
            egui::FontId::proportional(14.0),
            color,
        );
        let tip = match column {
            0 => label(
                lang,
                "当前工作副本，包含未保存修改",
                "Current working copy, including unsaved edits",
            ),
            1 => label(
                lang,
                "只读实时结果；待处理块暂用左侧，全部确认后才能应用。空隙仅用于对齐，不是文件中的空行。",
                "Live read-only result. Unresolved blocks temporarily use left; confirm all before applying. Alignment gaps are not file lines.",
            ),
            _ => label(
                lang,
                "磁盘快照，可能来自其他编辑器；刷新会清空选择",
                "Disk snapshot, possibly changed by another editor. Refresh resets choices",
            ),
        };
        ui.interact(
            rect,
            ui.id().with(("pane_header", column)),
            egui::Sense::hover(),
        )
        .on_hover_text(tip);
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new(("external_merge_header", column)), rect)
        });
    }
    let glyph = ui.fonts(|fonts| {
        fonts
            .glyph_width(&egui::FontId::monospace(13.0), '字')
            .max(fonts.glyph_width(&egui::FontId::monospace(13.0), 'W'))
    });
    let mut offsets = [0.0; 3];
    let (bars, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::hover());
    for column in 0..3 {
        let rect = egui::Rect::from_min_max(
            egui::pos2(base + bounds[column].0, bars.min.y),
            egui::pos2(base + bounds[column].1, bars.max.y),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("pane_scroll", column))
                .max_rect(rect),
        );
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        offsets[column] = egui::ScrollArea::horizontal()
            .id_salt(("merge_horizontal", column))
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .max_width(pane)
            .max_height(18.0)
            .show(&mut child, |ui| {
                ui.allocate_exact_size(
                    egui::vec2((columns as f32 * glyph + 62.0).max(pane), 1.0),
                    egui::Sense::hover(),
                );
            })
            .state
            .offset
            .x;
    }
    let mut area = egui::ScrollArea::vertical()
        .id_salt("external_diff_rows")
        .auto_shrink([false, false]);
    if let Some(row) = scroll_to.take() {
        area =
            area.vertical_scroll_offset(view.starts.get(row).copied().unwrap_or(0) as f32 * height);
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    area.show_rows(ui, height, view.slots.len(), |ui, range| {
        for slot in range {
            let (index, sub) = view.slots[slot];
            let row = &diff.rows[index];
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
            if sub == usize::MAX {
                let hunk = diff.changes.binary_search(&index).unwrap();
                for (side, side_choice, x, caption) in [(0usize, Side::Left, bounds[0].1, "⇉"), (1usize, Side::Right, bounds[1].1, "⇇")] {
                    let action = egui::Rect::from_min_size(egui::pos2(rect.min.x + x + 2.0, rect.min.y), egui::vec2(28.0, height));
                    let button = icon(ui, action, ("merge_hunk", hunk, side), caption, plan.choices[hunk] == Some(side_choice), enabled, label(lang, "采用整块", "Use entire block"));
                    #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("external_diff_hunk", hunk, side)), button.rect));
                    if button.clicked() { let _ = plan.choose(hunk, side_choice); selection.anchor = None; changed = true; }
                }
                let middle = egui::Rect::from_min_max(egui::pos2(rect.min.x + bounds[1].0, rect.min.y), egui::pos2(rect.min.x + bounds[1].1, rect.max.y));
                ui.painter().with_clip_rect(middle.intersect(ui.clip_rect())).text(middle.min + egui::vec2(8.0, 2.0), egui::Align2::LEFT_TOP, format!("{} {}", if plan.choices[hunk].is_some() || plan.line_choice(index, Side::Left).or_else(|| plan.line_choice(index, Side::Right)).is_some() { "=" } else { "?" }, hunk + 1), egui::FontId::monospace(11.0), pal.text_faint);
                continue;
            }
            let right_sub = usize::from(view.projection.rows[index].len() == 2);
            let unresolved = row.changed && row.left.map(|_| plan.line_choice(index, Side::Left).is_none()).or_else(|| row.right.map(|_| plan.line_choice(index, Side::Right).is_none())).unwrap_or(false);
            for column in 0..3 {
                let cell = egui::Rect::from_min_max(egui::pos2(rect.min.x + bounds[column].0, rect.min.y), egui::pos2(rect.min.x + bounds[column].1, rect.max.y));
                #[cfg(test)] if slot == 0 { ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("external_diff_cell", column)), cell)); }
                let (number, text, retained, color) = match column {
                    0 => { let number = row.left.filter(|_| sub == 0); (number, number.map(|n| diff.left[n].as_str()), plan.line_choice(index, Side::Left), pal.accent) },
                    2 => { let number = row.right.filter(|_| sub == right_sub); (number, number.map(|n| diff.right[n].as_str()), plan.line_choice(index, Side::Right), pal.recovery_pending) },
                    _ => { let output = &view.projection.rows[index]; let number = (sub < output.len()).then_some(output.start + sub); (number, number.map(|n| view.projection.lines[n].as_str()), Some(true), if unresolved { pal.recovery_pending } else { pal.recovery_backed_up }) },
                };
                let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                painter.rect_filled(cell, 0.0, if row.changed && text.is_some() { color.gamma_multiply(if retained == Some(false) { 0.04 } else { 0.13 }) } else { pal.bg_inset });
                if row.changed { painter.rect_filled(egui::Rect::from_min_size(cell.min, egui::vec2(2.0, height)), 0.0, color.gamma_multiply(if unresolved { 0.5 } else { 0.9 })); }
                if let (Some(number), Some(text)) = (number, text) {
                    painter.text(cell.min + egui::vec2(5.0, 2.0), egui::Align2::LEFT_TOP, format!("{:>5}", number + 1), egui::FontId::monospace(12.0), pal.text_faint);
                    let text_rect = egui::Rect::from_min_max(cell.min + egui::vec2(52.0, 0.0), cell.max);
                    painter.with_clip_rect(text_rect.intersect(ui.clip_rect())).text(cell.min + egui::vec2(54.0 - offsets[column], 2.0), egui::Align2::LEFT_TOP, display_line(text), egui::FontId::monospace(13.0), if retained == Some(false) { pal.text_faint } else { pal.text_main });
                    if retained == Some(false) { painter.line_segment([cell.min + egui::vec2(52.0, height/2.0), egui::pos2(cell.max.x, cell.center().y)], egui::Stroke::new(0.5_f32, pal.text_faint.gamma_multiply(0.45))); }
                } else if column == 1 && sub == 0 {
                    if let Some(error) = view.error {
                        painter.text(cell.min + egui::vec2(6.0, 2.0), egui::Align2::LEFT_TOP, error, egui::FontId::monospace(12.0), pal.danger);
                    } else {
                        painter.text(cell.center(), egui::Align2::CENTER_CENTER, "·", egui::FontId::monospace(12.0), pal.text_faint.gamma_multiply(0.5));
                    }
                }
            }
            for (side, side_choice, number, x, arrow, source_sub) in [
                (0usize, Side::Left, row.left, bounds[0].1, "→", 0),
                (1usize, Side::Right, row.right, bounds[1].1, "←", right_sub),
            ] {
                if !row.changed || sub != source_sub { continue; }
                let action = egui::Rect::from_min_size(egui::pos2(rect.min.x + x + 2.0, rect.min.y), egui::vec2(28.0, height));
                if number.is_some() {
                    let keep = plan.line_choice(index, side_choice);
                    let button = icon(ui, action, ("merge_line", index, side), if keep == Some(true) { "✓" } else { arrow }, keep == Some(true), enabled,
                        label(lang, "保留 / 排除此行 · Shift＋点击选择同侧范围。首次细选以本块左侧为基础；两侧都保留时左行在前。", "Keep / exclude this line · Shift-click a same-side range. First fine edit starts from left; keeping both emits left first."));
                    #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("external_diff_line", index, side)), button.rect));
                    if button.clicked() { changed |= selection.toggle(plan, index, side_choice, ui.input(|input| input.modifiers.shift)); }
                }
            }
        }
    });
    changed
}
