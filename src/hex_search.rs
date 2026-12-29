//! Read-only navigation in the bytes shown by the HEX grid, not in the draft.
use crate::recovery::Encoding;
use crate::shortcuts::{Action, take_binding};
use crate::{Lang, LiteTextApp, LoadedFile, Palette};
use eframe::egui;
use std::ops::Range;
use std::task::Poll;
use std::time::{Duration, Instant};

type Selection = (usize, usize); // inclusive, as in hex_view

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Hex,
    Text,
    Offset,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Error {
    Empty,
    InvalidHex,
    InvalidOffset,
    OutOfRange,
    Unencodable,
    TooLong,
    NotFound,
}

impl Error {
    fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Self::Empty => ("请输入查找内容", "Enter a query"),
            Self::InvalidHex => ("请输入完整的 HEX 字节对", "Use complete hex byte pairs"),
            Self::InvalidOffset => ("请输入十进制或 0x 偏移", "Use decimal or 0x offsets"),
            Self::OutOfRange => ("偏移超出文件范围", "Offset outside file"),
            Self::Unencodable => (
                "文本无法按当前编码表示",
                "Text not representable in this encoding",
            ),
            Self::TooLong => ("输入不能超过 64 KiB", "Input exceeds 64 KiB"),
            Self::NotFound => ("未找到匹配项", "No match"),
        };
        if zh { cn } else { en }
    }
}

fn without_hex_prefix(s: &str) -> Option<&str> {
    s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))
}

fn offset(input: &str, len: usize) -> Result<usize, Error> {
    let s = input.trim();
    let (digits, radix) = without_hex_prefix(s).map_or((s, 10), |hex| (hex, 16));
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(Error::InvalidOffset);
    }
    usize::from_str_radix(digits, radix)
        .ok()
        .filter(|&n| n < len)
        .ok_or(Error::OutOfRange)
}

fn hex_bytes(input: &str) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    for group in input.split_whitespace() {
        let digits = without_hex_prefix(group).unwrap_or(group);
        if digits.is_empty()
            || digits.len() & 1 != 0
            || !digits.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(Error::InvalidHex);
        }
        for i in (0..digits.len()).step_by(2) {
            out.push(u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| Error::InvalidHex)?);
        }
    }
    if out.is_empty() {
        Err(Error::Empty)
    } else {
        Ok(out)
    }
}

fn text_bytes(text: &str, encoding: Encoding) -> Result<Vec<u8>, Error> {
    if text.is_empty() {
        return Err(Error::Empty);
    }
    // Remove only the encoder's file signature, never an explicit U+FEFF in the query.
    let mut bytes = encoding.encode(text).map_err(|_| Error::Unencodable)?;
    let bom = match encoding {
        Encoding::Utf8Bom => 3,
        Encoding::Utf16Le | Encoding::Utf16Be => 2,
        _ => 0,
    };
    bytes.drain(..bom);
    Ok(bytes)
}

/// Streaming KMP in forward or reversed coordinates. Split the *candidate starts*
/// at the cursor, not the bytes: a real match may span that split but never EOF.
struct Scan {
    needle: Vec<u8>,
    prefix: Vec<usize>,
    matched: usize,
    reverse: bool,
    current: Range<usize>,
    wrapped: Range<usize>,
}

impl Scan {
    fn new(
        bytes: &[u8],
        mut needle: Vec<u8>,
        selection: Option<Selection>,
        reverse: bool,
    ) -> Result<Self, Error> {
        let m = needle.len();
        if m == 0 {
            return Err(Error::Empty);
        }
        if m > bytes.len() {
            return Err(Error::NotFound);
        }
        let count = bytes.len() - m + 1;
        let pivot = selection.map_or(0, |(start, end)| {
            let same = bytes.get(start..=end) == Some(needle.as_slice());
            if reverse {
                count.saturating_sub(start.saturating_add(usize::from(!same)))
            } else {
                start.saturating_add(usize::from(same)).min(count)
            }
        });
        if reverse {
            needle.reverse();
        }
        let mut prefix = vec![0; m];
        for i in 1..m {
            let mut n = prefix[i - 1];
            while n > 0 && needle[n] != needle[i] {
                n = prefix[n - 1];
            }
            prefix[i] = n + usize::from(needle[n] == needle[i]);
        }
        let (current, wrapped) = if pivot == 0 || pivot == count {
            (0..bytes.len(), 0..0)
        } else {
            (pivot..bytes.len(), 0..pivot + m - 1)
        };
        Ok(Self {
            needle,
            prefix,
            matched: 0,
            reverse,
            current,
            wrapped,
        })
    }

    fn step(&mut self, bytes: &[u8], budget: usize) -> Poll<Result<Selection, Error>> {
        for _ in 0..budget {
            if self.current.is_empty() {
                self.current = std::mem::take(&mut self.wrapped);
                self.matched = 0;
            }
            let Some(i) = self.current.next() else {
                return Poll::Ready(Err(Error::NotFound));
            };
            let index = if self.reverse { bytes.len() - 1 - i } else { i };
            let byte = bytes[index];
            while self.matched > 0 && self.needle[self.matched] != byte {
                self.matched = self.prefix[self.matched - 1];
            }
            self.matched += usize::from(self.needle[self.matched] == byte);
            if self.matched == self.needle.len() {
                let start = if self.reverse {
                    index
                } else {
                    index + 1 - self.matched
                };
                return Poll::Ready(Ok((start, start + self.matched - 1)));
            }
        }
        Poll::Pending
    }
}

#[derive(Default)]
pub(crate) struct State {
    document: Option<(u64, u64, u64, usize, Encoding)>,
    mode: Mode,
    query: String,
    address: String,
    scan: Option<Scan>,
    selection: Option<Selection>,
    error: Option<Error>,
}

impl State {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    fn cancel(&mut self) {
        self.scan = None;
        self.error = None;
    }

    fn bind(&mut self, file: &LoadedFile, selection: Option<Selection>) {
        let document = (
            file.id,
            file.content_revision,
            file.editor_state.large.revision,
            file.bytes.len(),
            file.encoding,
        );
        if self.document != Some(document) {
            self.reset();
            self.document = Some(document);
        }
        if self.selection != selection {
            self.cancel();
            self.selection = selection;
        }
    }

    fn start(
        &mut self,
        bytes: &[u8],
        encoding: Encoding,
        reverse: bool,
    ) -> Result<Option<Selection>, Error> {
        self.cancel();
        let input = if self.mode == Mode::Offset {
            &self.address
        } else {
            &self.query
        };
        if input.len() > 64 * 1024 {
            return Err(Error::TooLong);
        }
        let needle = match self.mode {
            Mode::Offset => {
                let pos = offset(input, bytes.len())?;
                return Ok(Some((pos, pos)));
            }
            Mode::Hex => hex_bytes(input)?,
            Mode::Text => text_bytes(input, encoding)?,
        };
        self.scan = Some(Scan::new(bytes, needle, self.selection, reverse)?);
        Ok(None)
    }

    fn advance(&mut self, ui: &egui::Ui, bytes: &[u8]) -> Option<Selection> {
        let scan = self.scan.as_mut()?;
        let start = Instant::now();
        loop {
            match scan.step(bytes, 64 * 1024) {
                Poll::Pending if start.elapsed() < Duration::from_millis(3) => continue,
                Poll::Pending => ui.ctx().request_repaint(),
                Poll::Ready(result) => {
                    self.scan = None;
                    match result {
                        Ok(selection) => return Some(selection),
                        Err(err) => self.error = Some(err),
                    }
                }
            }
            return None;
        }
    }
}

pub(crate) fn reveal_id(id: u64) -> egui::Id {
    egui::Id::new(("hex_reveal", id))
}

impl LiteTextApp {
    pub(crate) fn hex_navigation(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        if self.shortcuts_blocked() {
            ui.disable();
        }
        let Some(file) = self
            .files
            .iter()
            .find(|file| Some(file.id) == self.active_id)
        else {
            return;
        };
        let state = &mut self.hex_search;
        state.bind(file, self.selection);
        let zh = self.lang == Lang::ZhCn;
        let encoding = if file.is_binary || file.encoding == Encoding::Lossy {
            Encoding::Utf8
        } else {
            file.encoding
        };
        let ctx = ui.ctx().clone();
        let keyboard = ui.is_enabled()
            && !ctx.memory(|m| m.any_popup_open())
            && !ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))))
            && ctx
                .data(|d| d.get_temp::<egui::Id>(egui::Id::new("shortcut_ime_owner")))
                .is_none();
        let take = |action| keyboard && take_binding(&ctx, self.shortcut_keys.binding(action));
        let mut focus = false;
        let before = state.mode;
        if take(Action::GoToLine) {
            state.mode = Mode::Offset;
            focus = true;
        } else if take(Action::Find) {
            if state.mode == Mode::Offset {
                state.mode = Mode::Hex;
            }
            focus = true;
        }

        ui.separator();
        for (mode, label) in [
            (Mode::Hex, "HEX"),
            (Mode::Text, if zh { "文本" } else { "Text" }),
            (Mode::Offset, if zh { "偏移" } else { "Offset" }),
        ] {
            focus |= ui.selectable_value(&mut state.mode, mode, label).clicked();
        }
        if state.mode != before {
            state.cancel();
        }
        let jump = state.mode == Mode::Offset;
        let hint = match state.mode {
            Mode::Hex => (if zh {
                "查找 FF 00 AB"
            } else {
                "Find FF 00 AB"
            })
            .to_owned(),
            Mode::Text => format!(
                "{} ({})",
                if zh { "查找" } else { "Find" },
                encoding.name().trim_end_matches(" BOM")
            ),
            Mode::Offset => (if zh {
                "十进制或 0x…"
            } else {
                "Decimal or 0x…"
            })
            .to_owned(),
        };
        let edit_id = egui::Id::new(("hex_query", file.id, jump));
        let input = if jump {
            &mut state.address
        } else {
            &mut state.query
        };
        let edit = ui
            .add(
                egui::TextEdit::singleline(input)
                    .id(edit_id)
                    // Keep one extra character so an oversize paste fails validation
                    // rather than silently submitting a truncated query.
                    .char_limit(64 * 1024 + 1)
                    .hint_text(&hint)
                    .desired_width((ui.available_width() - 165.0).clamp(115.0, 250.0)),
            )
            .on_hover_text(hint);
        if edit.changed() {
            state.cancel();
        }
        if focus {
            edit.request_focus();
        }
        let enter = keyboard && edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter {
            edit.request_focus();
        }
        let submit = if jump {
            (ui.button(if zh { "跳转" } else { "Go" }).clicked() || enter).then_some(false)
        } else {
            let prev = ui.button(if zh { "上一个" } else { "Prev" }).clicked()
                || take(Action::PreviousMatch);
            let next =
                ui.button(if zh { "下一个" } else { "Next" }).clicked() || take(Action::NextMatch);
            (prev || next || enter).then(|| prev || enter && ui.input(|i| i.modifiers.shift))
        };
        let mut target = None;
        if let Some(reverse) = submit {
            match state.start(&file.bytes, encoding, reverse) {
                Ok(pos) => target = pos,
                Err(err) => state.error = Some(err),
            }
        }
        if state.scan.is_some() && keyboard && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            state.cancel();
        }
        if state.scan.is_some() && ui.is_enabled() {
            target = state.advance(ui, &file.bytes);
        }
        if let Some(range) = target {
            self.selection = Some(range);
            state.selection = self.selection;
            self.drag_anchor = None;
            ctx.data_mut(|d| d.insert_temp(reveal_id(file.id), range.0));
            ctx.request_repaint();
        }
        if state.scan.is_some() {
            ui.spinner();
            if ui.button(if zh { "取消" } else { "Cancel" }).clicked() {
                state.cancel();
            }
        } else if let Some(error) = state.error {
            ui.colored_label(pal.danger, error.label(zh));
        } else if let Some((start, _)) = self.selection {
            ui.monospace(format!("0x{start:X} ({start})"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DARK, HexViewOpts, ViewMode, hex_view};

    #[test]
    fn hex_query_accepts_pairs_but_never_pads_or_ignores_invalid_input() {
        assert_eq!(
            hex_bytes("0x00 fF\n01Ab 0XCD"),
            Ok(vec![0, 255, 1, 171, 205])
        );
        assert_eq!(hex_bytes(" \n"), Err(Error::Empty));
        for invalid in ["0", "a b", "0x", "ff0", "0xGG", "中文", "00-01"] {
            assert_eq!(hex_bytes(invalid), Err(Error::InvalidHex));
        }
    }

    #[test]
    fn text_search_excludes_file_bom_preserves_spaces_and_never_replaces_characters() {
        assert_eq!(
            text_bytes("中", Encoding::Utf8Bom).unwrap(),
            "中".as_bytes()
        );
        assert_eq!(
            text_bytes("\u{FEFF}", Encoding::Utf8Bom).unwrap(),
            [239, 187, 191]
        );
        assert_eq!(text_bytes(" A", Encoding::Utf16Le).unwrap(), [32, 0, 65, 0]);
        assert_eq!(text_bytes("A ", Encoding::Utf16Be).unwrap(), [0, 65, 0, 32]);
        assert_eq!(text_bytes("中", Encoding::Gbk).unwrap(), [0xd6, 0xd0]);
        assert_eq!(
            text_bytes("中", Encoding::Windows1252),
            Err(Error::Unencodable)
        );
        assert_eq!(text_bytes("", Encoding::Utf8Bom), Err(Error::Empty));
    }

    #[test]
    fn offsets_are_zero_based_checked_decimal_or_prefixed_hex() {
        assert_eq!(offset(" 0 ", 1), Ok(0));
        assert_eq!(offset("010", 11), Ok(10));
        assert_eq!(offset("0XfF", 256), Ok(255));
        for invalid in ["-1", "+2", "ff", "0x", "0x ff", ""] {
            assert_eq!(offset(invalid, 1000), Err(Error::InvalidOffset));
        }
        assert_eq!(offset("0x10", 16), Err(Error::OutOfRange));
        assert_eq!(offset("0", 0), Err(Error::OutOfRange));
        assert_eq!(offset("0x10000000000000000", 32), Err(Error::OutOfRange));
    }

    fn find(
        bytes: &[u8],
        needle: &[u8],
        selection: Option<Selection>,
        reverse: bool,
    ) -> Result<Selection, Error> {
        let mut scan = Scan::new(bytes, needle.to_vec(), selection, reverse)?;
        loop {
            if let Poll::Ready(result) = scan.step(bytes, 1) {
                return result;
            }
        }
    }

    #[test]
    fn forward_and_backward_scans_preserve_overlaps_and_never_join_eof_to_start() {
        let bytes = b"abababa";
        assert_eq!(find(bytes, b"aba", None, true), Ok((4, 6)));
        assert_eq!(find(bytes, b"aba", Some((4, 6)), true), Ok((2, 4)));
        assert_eq!(find(bytes, b"aba", Some((0, 2)), true), Ok((4, 6)));
        assert_eq!(find(bytes, b"aba", Some((0, 2)), false), Ok((2, 4)));
        assert_eq!(find(bytes, b"aba", Some((4, 6)), false), Ok((0, 2)));
        assert_eq!(find(bytes, b"aba", Some((2, 2)), false), Ok((2, 4)));
        for reverse in [false, true] {
            assert_eq!(
                find(bytes, b"aa", Some((3, 3)), reverse),
                Err(Error::NotFound)
            );
            assert_eq!(find(bytes, bytes, Some((0, 6)), reverse), Ok((0, 6)));
            assert_eq!(find(b"", b"1", None, reverse), Err(Error::NotFound));
            assert_eq!(find(bytes, b"", None, reverse), Err(Error::Empty));
            assert_eq!(find(b"aaab", b"aab", None, reverse), Ok((1, 3)));
        }
    }

    #[test]
    fn scan_across_chunks_preserves_partial_match_and_cancels_on_source_or_selection_change() {
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        let mut bytes = vec![0; 131_072];
        bytes[65535..65538].copy_from_slice(b"abc");
        file.bytes = bytes.into();
        for reverse in [false, true] {
            let mut scan = Scan::new(&file.bytes, b"abc".to_vec(), None, reverse).unwrap();
            assert_eq!(scan.step(&file.bytes, 65536), Poll::Pending);
            assert_eq!(
                scan.step(&file.bytes, 65536),
                Poll::Ready(Ok((65535, 65537)))
            );
        }
        let mut state = State::default();
        for change in 0..4 {
            state.bind(file, None);
            state.query = "12 34".into();
            assert_eq!(state.start(&file.bytes, file.encoding, false), Ok(None));
            assert!(state.scan.is_some());
            match change {
                0 => file.content_revision += 1,
                1 => file.editor_state.large.revision += 1,
                2 => file.id += 1,
                _ => (),
            }
            state.bind(file, (change == 3).then_some((0, 0)));
            assert!(state.scan.is_none());
        }
    }

    #[test]
    fn toolbar_shortcuts_select_reveal_and_never_modify_file() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.view = ViewMode::Hex;
        let mut bytes = vec![0; 80_000];
        bytes[4095..4098].copy_from_slice(b"abc");
        file.bytes = bytes.into();
        let old = file.clone();
        let frame = |app: &mut LiteTextApp, key: egui::KeyboardShortcut, text: &str| {
            let mut events = vec![];
            if !text.is_empty() {
                events.push(egui::Event::Text(text.into()));
            }
            for pressed in [true, false] {
                events.push(egui::Event::Key {
                    key: key.logical_key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: key.modifiers,
                });
            }
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 500.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _ = app.handle_shortcuts(ctx);
                    app.hex_toolbar(ctx, &DARK);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        hex_view(
                            ui,
                            &app.files[0],
                            &DARK,
                            &mut app.selection,
                            &mut app.drag_anchor,
                            &HexViewOpts {
                                font_size: 14.0,
                                upper: true,
                                dim_zero: false,
                                show_ascii: true,
                                show_invisible: false,
                            },
                            app.lang,
                        );
                    });
                },
            )
        };
        let enter = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Enter);
        let _ = frame(&mut app, Action::Find.binding(), "");
        let output = frame(&mut app, enter, "616263");
        assert_eq!(app.selection, Some((4095, 4097)));
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text().starts_with("00000FF0  "))));
        let _ = frame(&mut app, Action::GoToLine.binding(), "");
        let _ = frame(&mut app, enter, "0xF");
        assert_eq!(app.selection, Some((15, 15)));
        let _ = frame(&mut app, enter, "FFFFFF");
        assert_eq!(app.hex_search.error, Some(Error::OutOfRange));
        assert_eq!(app.selection, Some((15, 15)));
        let file = app.active().unwrap();
        assert_eq!(file.bytes, old.bytes);
        assert_eq!(file.draft_text, old.draft_text);
        assert_eq!(file.saved_bytes, old.saved_bytes);
        assert_eq!(file.content_revision, old.content_revision);
        assert!(app.drag_anchor.is_none());
    }
}
