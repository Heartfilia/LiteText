//! Per-document newline detection, explicit undoable conversion and Enter input.
use crate::{Lang, LoadedFile, Palette};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Only a single-character delete at a collapsed caret joins lines. Explicit
/// selections, paste and undo always address their exact source range.
pub(crate) fn join_range(text: &str, mut bytes: Range<usize>) -> Range<usize> {
    if bytes.len() == 1 {
        if text[bytes.start..].starts_with("\r\n") {
            bytes.end += 1;
        } else if text[..bytes.end].ends_with("\r\n") {
            bytes.start -= 1;
        }
    }
    bytes
}

/// Let TextEdit resolve clicks, movement and event order before deciding
/// whether the next single-character deletion touches a CRLF pair.
pub(crate) struct Buffer<'a>(pub &'a mut String);

impl Buffer<'_> {
    fn delete_one(&mut self, index: usize) -> egui::text::CCursor {
        let start = crate::text_tools::byte_at(self.0, index);
        let mut cursor = egui::text::CCursor::new(index);
        cursor.prefer_next_row = true;
        if let Some(ch) = self.0[start..].chars().next() {
            let range = join_range(self.0, start..start + ch.len_utf8());
            cursor.index -= start - range.start;
            self.0.replace_range(range, "");
        }
        cursor
    }
}

impl egui::TextBuffer for Buffer<'_> {
    fn is_mutable(&self) -> bool {
        true
    }
    fn as_str(&self) -> &str {
        self.0
    }
    fn insert_text(&mut self, text: &str, index: usize) -> usize {
        self.0.insert_text(text, index)
    }
    fn delete_char_range(&mut self, range: Range<usize>) {
        self.0.delete_char_range(range);
    }
    fn delete_previous_char(&mut self, cursor: egui::text::CCursor) -> egui::text::CCursor {
        if cursor.index == 0 {
            cursor
        } else {
            self.delete_one(cursor.index - 1)
        }
    }
    fn delete_next_char(&mut self, cursor: egui::text::CCursor) -> egui::text::CCursor {
        self.delete_one(cursor.index)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LineEnding {
    #[default]
    Lf,
    Crlf,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub lf: usize,
    pub crlf: usize,
}

impl Counts {
    pub(crate) fn of(text: &str) -> Self {
        Self::from_bytes(text.bytes(), None)
    }

    pub(crate) fn from_bytes(
        bytes: impl IntoIterator<Item = u8>,
        mut previous: Option<u8>,
    ) -> Self {
        let mut counts = Self::default();
        for byte in bytes {
            if byte == b'\n' {
                if previous == Some(b'\r') {
                    counts.crlf += 1;
                } else {
                    counts.lf += 1;
                }
            }
            previous = Some(byte);
        }
        counts
    }

    pub(crate) fn preferred(self, fallback: LineEnding) -> LineEnding {
        if self.lf == 0 && self.crlf == 0 {
            fallback
        } else if self.crlf > self.lf {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        }
    }

    pub(crate) fn label(self, fallback: LineEnding, zh: bool) -> &'static str {
        if self.lf > 0 && self.crlf > 0 {
            if zh { "混合" } else { "Mixed" }
        } else {
            self.preferred(fallback).label()
        }
    }
}

impl LineEnding {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
        }
    }

    pub(crate) fn remap_enter<'a>(
        self,
        ctx: &egui::Context,
        id: egui::Id,
        composing: &mut bool,
        cursor: Option<egui::text::CCursorRange>,
        indentation: impl Fn(usize) -> &'a str,
    ) {
        if !ctx.memory(|m| m.has_focus(id)) {
            *composing = false;
            return;
        }
        ctx.input_mut(|i| {
            protect_composition(&mut i.events, composing);
            for event in &mut i.events {
                if let egui::Event::Key {
                    key: egui::Key::Enter,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                    && modifiers.is_none()
                {
                    let cursor = cursor.unwrap_or_default();
                    let indent = indentation(cursor.primary.index.min(cursor.secondary.index));
                    *event = egui::Event::Paste(self.newline(indent));
                }
            }
        });
    }

    pub(crate) fn newline(self, indent: &str) -> String {
        format!("{}{indent}", if self == Self::Crlf { "\r\n" } else { "\n" })
    }
}

/// The IME can send Disabled before the physical confirmation key. Keep
/// editing keys protected for the rest of that frame, including focus clicks.
pub(crate) fn protect_composition(events: &mut Vec<egui::Event>, composing: &mut bool) {
    use egui::{Event, ImeEvent, Key};
    if !*composing && !events.iter().any(|e| matches!(e, Event::Ime(_))) {
        return;
    }
    let mut marked = *composing;
    events.retain(|event| {
        match event {
            Event::Ime(ImeEvent::Enabled | ImeEvent::Preedit(_)) => {
                marked = true;
                *composing = true;
            }
            Event::Ime(ImeEvent::Disabled | ImeEvent::Commit(_)) => *composing = false,
            Event::Key {
                key: Key::Enter,
                pressed: true,
                ..
            } => return false,
            Event::Key {
                key:
                    Key::Backspace
                    | Key::Delete
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::ArrowLeft
                    | Key::ArrowRight,
                pressed: true,
                ..
            } if marked => return false,
            _ => {}
        }
        true
    });
}

pub(crate) fn convert(file: &mut LoadedFile, ctx: &egui::Context, ending: LineEnding) {
    if file.editor_state.read_only || file.is_binary || file.view != crate::ViewMode::Text {
        return;
    }
    let Some(text) = file.draft_text.as_deref() else {
        return;
    };
    let selected = crate::line_commands::selected_bytes(file, text);
    let edits = text
        .bytes()
        .enumerate()
        .filter_map(|(at, byte)| {
            if byte != b'\n' {
                return None;
            }
            let crlf = at > 0 && text.as_bytes()[at - 1] == b'\r';
            match (ending, crlf) {
                (LineEnding::Lf, true) => Some((at - 1..at, String::new())),
                (LineEnding::Crlf, false) => Some((at..at, "\r".to_owned())),
                _ => None,
            }
        })
        .collect();
    crate::line_commands::commit_edits(file, ctx, edits, Some(selected));
    type Handoff = std::sync::Arc<std::sync::Mutex<Option<crate::line_commands::PendingBatch>>>;
    let pending = ctx.data(|data| data.get_temp::<Handoff>(egui::Id::new("prepared_line_batch")));
    if let Some(pending) = pending {
        if let Some(job) = pending.lock().unwrap().as_mut() {
            job.line_ending = Some(ending);
        }
    } else {
        file.line_ending = ending;
        file.content_revision += 1; // Also persist the preference of an empty document.
    }
    ctx.request_repaint();
}

pub(crate) fn picker(
    ui: &mut egui::Ui,
    file: &LoadedFile,
    lang: Lang,
    pal: &Palette,
    enabled: bool,
) -> Option<LineEnding> {
    if file.is_binary || file.view != crate::ViewMode::Text {
        return None;
    }
    let zh = lang == Lang::ZhCn;
    let counts = file.newline_counts();
    let current = counts.preferred(file.line_ending);
    let id = egui::Id::new("status_line_ending");
    let text = format!("{}  ▴", counts.label(file.line_ending, zh));
    let galley =
        ui.painter()
            .layout_no_wrap(text, egui::FontId::proportional(12.0), pal.text_faint);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(galley.size().x + 8.0, 14.0),
        egui::Sense::hover(),
    );
    // Extend the clickable area to the full bar height; the painted 14 px text
    // strip alone leaves dead space above and below. Outside-click checks use
    // the same rect so a padded click does not open and instantly close it.
    let hit = rect.expand2(egui::vec2(3.0, 5.0)).intersect(ui.clip_rect());
    let response = ui
        .interact(hit, id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            enabled,
            if zh { "换行格式" } else { "Line endings" },
        )
    });
    let response = response.on_hover_text(if zh {
        format!("LF: {}，CRLF: {}。回车使用 {}；选择格式将转换全文，可撤销，遵循自动保存设置。", counts.lf, counts.crlf, current.label())
    } else {
        format!("LF: {}, CRLF: {}. Enter uses {}. Conversion is undoable and follows your auto-save setting.", counts.lf, counts.crlf, current.label())
    });
    let open = enabled && ui.memory(|m| m.is_popup_open(id));
    if (response.hovered() || open) && enabled {
        ui.painter()
            .rect_filled(rect.expand2(egui::vec2(2.0, 3.0)), 4.0, pal.bg_elevated);
    }
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, pal.text_faint);
    ui.ctx().data_mut(|d| d.insert_temp(id.with("rect"), rect));
    if !enabled && ui.memory(|m| m.is_popup_open(id)) {
        ui.memory_mut(|m| m.close_popup());
    }
    if enabled && response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let mut picked = None;
    if enabled && ui.memory(|m| m.is_popup_open(id)) {
        let popup = egui::Area::new(id.with("popup"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(rect.left_top() - egui::vec2(0.0, 8.0))
            // Opaque from the first visible frame; a fading menu overlaps the text behind it.
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(pal.bg_panel)
                    .show(ui, |ui| {
                        for choice in [LineEnding::Lf, LineEnding::Crlf] {
                            let row = ui.add_sized(
                                [64.0, 26.0],
                                egui::Button::new(choice.label()).selected(
                                    current == choice && !(counts.lf > 0 && counts.crlf > 0),
                                ),
                            );
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(id.with(choice.label()), row.rect));
                            if row.clicked() {
                                picked = Some(choice);
                            }
                        }
                    });
            });
        if picked.is_some()
            || ui.input(|i| {
                i.key_pressed(egui::Key::Escape)
                    || i.pointer.any_click()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|p| !hit.contains(p) && !popup.response.rect.contains(p))
            })
        {
            ui.memory_mut(|m| m.close_popup());
        }
    }
    picked
}
