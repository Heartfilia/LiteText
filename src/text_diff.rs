//! Read-only text snapshots, from two tabs or an explicit clipboard comparison.
use crate::{Lang, LiteTextApp, Palette, tool_ui};
use eframe::egui;
use std::borrow::Cow;
use std::collections::HashMap;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINES: usize = 200_000;
// A shared work budget bounds quadratic gaps; exhausted gaps become replacements.
const GAP_WORK: usize = 2_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub ignore_whitespace: bool,
    pub ignore_line_endings: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub open: bool,
    pub(crate) clipboard: bool,
    saved: Option<u64>,
    history: bool,
    pub left: Option<u64>,
    pub right: Option<u64>,
    pub options: Options,
    snapshot: Option<Snapshot>,
    error: Option<String>,
    current: usize,
    scroll_to: Option<usize>,
    pending: Option<std::sync::mpsc::Receiver<Snapshot>>,
}

impl State {
    /// Closing invalidates the receiver: a detached worker can never publish
    /// into this state or a later window session.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.pending = None;
        // A visible comparison is independent of the tabs. Once dismissed,
        // retain only the user's choices, never either side's line buffers.
        self.snapshot = None;
        self.scroll_to = None;
        self.current = 0;
        self.error = None;
        self.saved = None;
        self.clipboard = false;
        self.history = false;
    }

    pub(crate) fn compare_history(
        &mut self,
        ctx: &egui::Context,
        label: &str,
        previous: &str,
        file: &crate::LoadedFile,
    ) -> Result<(), &'static str> {
        let current = file.draft_text.as_deref().ok_or("Missing text")?;
        if self.open {
            return Err("busy");
        }
        self.start(ctx, label, previous, &file.name, current)?;
        self.history = true;
        self.open = true;
        self.snapshot = None;
        self.scroll_to = None;
        Ok(())
    }

    pub(crate) fn begin_clipboard(&mut self) -> bool {
        if self.pending.is_some() || (self.open && !self.clipboard) {
            return false;
        }
        self.open = true;
        self.clipboard = true;
        self.snapshot = None;
        self.error = None;
        self.scroll_to = None;
        true
    }

    pub(crate) fn clipboard_error(&mut self, message: &'static str) {
        self.error = Some(message.to_owned());
    }

    fn start(
        &mut self,
        ctx: &egui::Context,
        left_name: &str,
        left: &str,
        right_name: &str,
        right: &str,
    ) -> Result<(), &'static str> {
        if self.pending.is_some() {
            return Err("busy");
        }
        // Validate BOTH inputs before cloning either bounded text buffer.
        validate(left)?;
        validate(right)?;
        self.start_owned(
            ctx,
            left_name.to_owned(),
            left.to_owned(),
            right_name.to_owned(),
            right.to_owned(),
        )
    }

    // Both sources have already passed validate(). Move clipboard inputs into
    // the same worker without duplicating the platform's paste string.
    pub(crate) fn start_owned(
        &mut self,
        ctx: &egui::Context,
        left_name: String,
        left: String,
        right_name: String,
        right: String,
    ) -> Result<(), &'static str> {
        let options = self.options;
        let ctx = ctx.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("text-diff".to_owned())
            .spawn(move || {
                if let Ok(diff) = diff(&left, &right, options) {
                    let _ = sender.send(Snapshot {
                        left_name,
                        right_name,
                        options,
                        diff,
                    });
                }
                // Wake the UI even on a disconnected receiver or failed result.
                ctx.request_repaint();
            })
            .map_err(|_| "worker unavailable")?;
        self.pending = Some(receiver);
        self.error = None;
        Ok(())
    }

    fn poll(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(receiver) = &self.pending else {
            return;
        };
        match receiver.try_recv() {
            Ok(snapshot) => {
                self.scroll_to = snapshot.diff.changes.first().copied();
                self.current = 0;
                self.snapshot = Some(snapshot);
                self.pending = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.error = Some("Text comparison worker stopped / 文本对比任务已停止".to_owned());
            }
        }
    }
}

struct Snapshot {
    left_name: String,
    right_name: String,
    options: Options,
    diff: Diff,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) left: Option<usize>,
    pub(crate) right: Option<usize>,
    pub(crate) changed: bool,
}

#[derive(Debug)]
pub(crate) struct Diff {
    pub(crate) left: Vec<String>,
    pub(crate) right: Vec<String>,
    pub(crate) rows: Vec<Row>,
    pub(crate) changes: Vec<usize>,
    pub(crate) coarse: bool,
}

pub(crate) fn validate(text: &str) -> Result<(), &'static str> {
    if text.len() > MAX_BYTES {
        return Err("8 MiB");
    }
    if text.bytes().filter(|&b| b == b'\n').count() >= MAX_LINES {
        return Err("200,000 lines");
    }
    Ok(())
}

fn key(line: &str, options: Options) -> Cow<'_, str> {
    let (body, cr) = line.strip_suffix('\r').map_or((line, false), |s| (s, true));
    let body = if options.ignore_whitespace {
        body.trim()
    } else {
        body
    };
    if cr && !options.ignore_line_endings {
        Cow::Owned(format!("{body}\r"))
    } else {
        Cow::Borrowed(body)
    }
}

// LCS lengths use two linear rows, never an n*m traceback matrix.
fn lengths(a: &[Cow<'_, str>], b: &[Cow<'_, str>], reverse: bool) -> Vec<usize> {
    let mut row = vec![0; b.len() + 1];
    for i in 0..a.len() {
        let mut diagonal = 0;
        for j in 0..b.len() {
            let old = row[j + 1];
            let (ai, bj) = if reverse {
                (a.len() - 1 - i, b.len() - 1 - j)
            } else {
                (i, j)
            };
            row[j + 1] = if a[ai] == b[bj] {
                diagonal + 1
            } else {
                row[j].max(old)
            };
            diagonal = old;
        }
    }
    row
}

fn gap_matches(
    a: &[Cow<'_, str>],
    b: &[Cow<'_, str>],
    x: usize,
    y: usize,
    budget: &mut usize,
    out: &mut Vec<(usize, usize)>,
    coarse: &mut bool,
) {
    let mut prefix = 0;
    while prefix < a.len().min(b.len()) && a[prefix] == b[prefix] {
        out.push((x + prefix, y + prefix));
        prefix += 1;
    }
    let (a, b, x, y) = (&a[prefix..], &b[prefix..], x + prefix, y + prefix);
    let mut suffix = 0;
    while suffix < a.len().min(b.len()) && a[a.len() - 1 - suffix] == b[b.len() - 1 - suffix] {
        suffix += 1;
    }
    let (aa, bb) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    if !aa.is_empty() && !bb.is_empty() {
        if aa.len() == 1 {
            if let Some(j) = bb.iter().position(|line| *line == aa[0]) {
                out.push((x, y + j));
            }
        } else if bb.len() == 1 {
            if let Some(i) = aa.iter().position(|line| *line == bb[0]) {
                out.push((x + i, y));
            }
        } else {
            let cost = aa.len().saturating_mul(bb.len());
            if cost > *budget {
                *coarse = true;
            } else {
                *budget -= cost;
                let middle = aa.len() / 2;
                let front = lengths(&aa[..middle], bb, false);
                let back = lengths(&aa[middle..], bb, true);
                let split = (0..=bb.len())
                    .max_by_key(|&j| front[j] + back[bb.len() - j])
                    .unwrap();
                // Release both rows before recursion: linear auxiliary memory.
                drop(front);
                drop(back);
                gap_matches(&aa[..middle], &bb[..split], x, y, budget, out, coarse);
                gap_matches(
                    &aa[middle..],
                    &bb[split..],
                    x + middle,
                    y + split,
                    budget,
                    out,
                    coarse,
                );
            }
        }
    }
    for i in (0..suffix).rev() {
        out.push((x + a.len() - 1 - i, y + b.len() - 1 - i));
    }
}

/// Unique common lines, ordered by an O(n log n) longest increasing subsequence.
fn anchors(a: &[Cow<'_, str>], b: &[Cow<'_, str>]) -> Vec<(usize, usize)> {
    fn positions<'a>(lines: &'a [Cow<'_, str>]) -> HashMap<&'a str, (usize, usize)> {
        let mut map = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            let entry = map.entry(line.as_ref()).or_insert((i, 0));
            entry.1 += 1;
        }
        map
    }
    let left = positions(a);
    let right = positions(b);
    let pairs: Vec<_> = a
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let &(_, count) = left.get(line.as_ref())?;
            let &(j, other_count) = right.get(line.as_ref())?;
            (count == 1 && other_count == 1).then_some((i, j))
        })
        .collect();
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![None; pairs.len()];
    for (i, &(_, j)) in pairs.iter().enumerate() {
        let at = tails.partition_point(|&t| pairs[t].1 < j);
        if at > 0 {
            previous[i] = Some(tails[at - 1]);
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut result = Vec::new();
    let mut cursor = tails.last().copied();
    while let Some(i) = cursor {
        result.push(pairs[i]);
        cursor = previous[i];
    }
    result.reverse();
    result
}

pub(crate) fn diff(left: &str, right: &str, options: Options) -> Result<Diff, &'static str> {
    validate(left)?;
    validate(right)?;
    let a: Vec<_> = left.split('\n').map(|s| key(s, options)).collect();
    let b: Vec<_> = right.split('\n').map(|s| key(s, options)).collect();
    let mut matches = Vec::new();
    let mut budget = GAP_WORK;
    let mut coarse = false;
    let (mut x, mut y) = (0, 0);
    for (i, j) in anchors(&a, &b)
        .into_iter()
        .chain(std::iter::once((a.len(), b.len())))
    {
        gap_matches(
            &a[x..i],
            &b[y..j],
            x,
            y,
            &mut budget,
            &mut matches,
            &mut coarse,
        );
        if i < a.len() {
            matches.push((i, j));
        }
        x = i + 1;
        y = j + 1;
    }
    let mut rows = Vec::new();
    let mut changes = Vec::new();
    let (mut x, mut y) = (0, 0);
    for (i, j) in matches
        .into_iter()
        .chain(std::iter::once((a.len(), b.len())))
    {
        if x < i || y < j {
            changes.push(rows.len());
            for k in 0..(i - x).max(j - y) {
                rows.push(Row {
                    left: (x + k < i).then_some(x + k),
                    right: (y + k < j).then_some(y + k),
                    changed: true,
                });
            }
        }
        if i < a.len() {
            rows.push(Row {
                left: Some(i),
                right: Some(j),
                changed: false,
            });
        }
        x = i + 1;
        y = j + 1;
    }
    Ok(Diff {
        left: left.split('\n').map(str::to_owned).collect(),
        right: right.split('\n').map(str::to_owned).collect(),
        rows,
        changes,
        coarse,
    })
}

pub(crate) fn label(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::ZhCn => zh,
        Lang::En => en,
    }
}

impl LiteTextApp {
    pub(crate) fn compare_saved(&mut self, ctx: &egui::Context, id: u64) {
        let Some(file) = self
            .files
            .iter()
            .find(|f| f.id == id && !f.path.as_os_str().is_empty())
        else {
            return;
        };
        let Some(current) = file.draft_text.as_deref() else {
            return;
        };
        let state = &mut self.text_diff;
        if state.pending.is_some() || state.clipboard {
            return;
        }
        state.open = true;
        state.saved = Some(id);
        state.snapshot = None;
        state.scroll_to = None;
        let limit = label(
            self.lang,
            "对比限制：单侧最多 8 MiB、200,000 行",
            "Comparison limit: 8 MiB and 200,000 lines per side",
        );
        if validate(current).is_err() || file.saved_bytes.len() > MAX_BYTES * 2 {
            state.error = Some(limit.into());
            return;
        }
        // The path can have changed since the last save; never reread it here.
        let Some(saved) = file.saved_encoding.decode_as(&file.saved_bytes) else {
            state.error = Some(
                label(
                    self.lang,
                    "无法解码上次保存的内容",
                    "Cannot decode saved version",
                )
                .into(),
            );
            return;
        };
        if validate(&saved).is_err() {
            state.error = Some(limit.into());
            return;
        }
        let left = format!(
            "{} · {}",
            file.name,
            label(self.lang, "上次保存", "Last saved")
        );
        let right = format!(
            "{} · {}",
            file.name,
            label(self.lang, "当前版本", "Current")
        );
        if let Err(error) = state.start_owned(ctx, left, saved, right, current.to_owned()) {
            state.error = Some(error.into());
        }
    }

    pub fn text_diff_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.text_diff.open {
            self.text_diff.close();
            return;
        }
        let lang = self.lang;
        let mut refresh_clipboard = false;
        let mut refresh_saved = None;
        let reading = self.clipboard_diff.waiting();
        let mut state = std::mem::take(&mut self.text_diff);
        state.poll();
        let heading = if state.clipboard {
            label(lang, "与剪贴板对比", "Compare with clipboard")
        } else {
            label(lang, "文本对比", "Text comparison")
        };
        let panel = tool_ui::Panel::new(
            egui::Id::new("text_diff_window"),
            heading,
            tool_ui::Icon::Compare,
            [970., 620.],
        )
        .subtitle(label(
            lang,
            "只读快照  ·  每侧最多 8 MiB / 200,000 行",
            "Read-only snapshots  ·  8 MiB / 200,000 lines per side",
        ));
        let panel = if state.history || state.saved.is_some() {
            panel.standalone()
        } else {
            panel
        };
        let exit = panel.show(ctx, pal, lang == Lang::ZhCn, |ui| {
                ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
                if state.history {
                    ui.label(label(lang, "左侧为历史快照，右侧为当前工作副本。更改选项后请返回历史列表重新比较。", "Left: history snapshot. Right: working copy. Compare again from Local history after changing options."));
                } else if let Some(id) = state.saved {
                    ui.label(label(lang,"左侧为上次打开或保存时的内容，右侧为当前全文。不会重新读取磁盘。","Left: last opened or saved text. Right: current document. Disk is not reread."));
                    if tool_ui::primary(ui,pal,state.pending.is_none(),label(lang,"刷新对比","Refresh comparison")).clicked() {refresh_saved = Some(id);}
                } else if state.clipboard {
                    ui.label(label(lang, "左侧为当前选区（没有选区时为整篇文档），右侧为剪贴板文本。只读快照，不会粘贴或修改文档。", "Left: selection or entire document. Right: clipboard text. Read-only snapshots; nothing is pasted into the document."));
                    tool_ui::hint(ui,pal,label(lang, "系统粘贴接口可能将剪贴板的 CRLF 转为 LF。", "The paste interface may convert clipboard CRLF to LF."));
                    ui.horizontal_wrapped(|ui| {
                        refresh_clipboard = tool_ui::primary(ui,pal,!reading && state.pending.is_none(),label(lang, "重新读取并比较", "Read again and compare")).clicked();
                        if reading {
                            ui.spinner();
                            ui.label(label(lang, "正在读取剪贴板…", "Reading clipboard…"));
                        }
                    });
                } else {
                    ui.label(label(lang, "点击比较时捕获当前文本（含未保存更改），之后编辑或关闭标签不会改变快照。不会修改原文件。", "Compare captures current text, including unsaved edits. Editing or closing tabs does not change the snapshot. Source files are never modified."));
                    ui.horizontal_wrapped(|ui| {
                        for (selected, title) in [(&mut state.left, label(lang, "左侧", "Left")), (&mut state.right, label(lang, "右侧", "Right"))] {
                            tool_ui::source_picker(ui,self,title,selected,|f|f.draft_text.is_some());
                        }
                        if tool_ui::primary(ui,pal,state.pending.is_none(),label(lang, "比较 / 刷新快照", "Compare / refresh snapshot")).clicked() {
                            let left = self.files.iter().find(|f| Some(f.id) == state.left && f.draft_text.is_some());
                            let right = self.files.iter().find(|f| Some(f.id) == state.right && f.draft_text.is_some());
                            match (left, right) {
                                (Some(left), Some(right)) => {
                                    if let Err(limit) = state.start(ctx, &left.name, left.draft_text.as_deref().unwrap(), &right.name, right.draft_text.as_deref().unwrap()) {
                                        state.error = Some(format!("{} {limit}", label(lang, "无法开始比较（单侧限制 / 任务状态）：", "Cannot compare (per-side limit / worker state):")));
                                    }
                                },
                                _ => state.error = Some(label(lang, "请选择两个仍然打开的文本标签。", "Select two currently open text tabs.").to_owned()),
                            }
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    tool_ui::check(ui,pal,&mut state.options.ignore_whitespace, label(lang, "忽略行首尾空白", "Ignore leading/trailing whitespace"));
                    tool_ui::check(ui,pal,&mut state.options.ignore_line_endings, label(lang, "忽略 CRLF / LF 差异", "Ignore CRLF / LF differences"));
                });
                if state.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(label(lang, "后台比较中；关闭窗口将丢弃本次结果。", "Comparing in background; closing discards this result."));
                    });
                }
                if let Some(error) = &state.error { ui.colored_label(ui.visuals().error_fg_color, error); }
                let Some(snapshot) = &state.snapshot else {
                    if state.error.is_none() && state.pending.is_none() && !state.clipboard && !state.history && state.saved.is_none() {
                        tool_ui::empty(ui,pal,tool_ui::Icon::Compare,label(lang,"选择左右两个文本标签，点击「比较 / 刷新快照」", "Choose two text tabs and select Compare / refresh snapshot"));
                    }
                    return;
                };
                if snapshot.options != state.options {
                    ui.colored_label(tool_ui::ink(pal.bg_panel,pal.recovery_pending), label(lang, "选项已改变，请重新比较。下方仍是旧快照。", "Options changed; compare again. The previous snapshot is still shown."));
                }
                ui.separator();
                let count = snapshot.diff.changes.len();
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(count > 0, egui::Button::new(label(lang, "上一处差异", "Previous change"))).clicked() {
                        state.current = (state.current + count - 1) % count;
                        state.scroll_to = Some(snapshot.diff.changes[state.current]);
                    }
                    if ui.add_enabled(count > 0, egui::Button::new(label(lang, "下一处差异", "Next change"))).clicked() {
                        state.current = (state.current + 1) % count;
                        state.scroll_to = Some(snapshot.diff.changes[state.current]);
                    }
                    ui.label(if count == 0 { label(lang, "文本相同", "Texts are equal").to_owned() } else { format!("{} / {}", state.current + 1, count) });
                });
                if snapshot.diff.coarse {
                    ui.colored_label(tool_ui::ink(pal.bg_panel,pal.recovery_pending), label(lang, "复杂差异已达到计算预算：部分区段按整体替换显示（并非最小差分）。", "Diff budget reached: some gaps are shown as whole replacements, not a minimal diff."));
                }
                tool_ui::hint(ui,pal,label(lang, "左侧删除，右侧新增。高亮包含 CRLF/LF 差异。长行最多预览 2,048 个字符。", "Left: removed. Right: added. Highlights include CRLF/LF changes. Preview: up to 2,048 characters per line."));
                snapshot.rows(ui,pal,state.scroll_to.take());
            });
        self.text_diff = state;
        if exit.closed {
            self.text_diff.close();
            if exit.back {
                self.text_processing
                    .return_to(crate::text_processing::Page::Search);
            }
        } else if let Some(id) = refresh_saved {
            self.compare_saved(ctx, id);
        } else if refresh_clipboard {
            self.compare_clipboard(ctx);
        }
    }
}

impl Snapshot {
    fn rows(&self, ui: &mut egui::Ui, pal: &Palette, scroll_to: Option<usize>) {
        use egui::{Align2, FontId, Rect, ScrollArea, Sense, vec2};
        let height = ui.text_style_height(&egui::TextStyle::Monospace).max(16.) + 9.;
        let width = ui.available_width().max(560.);
        // Scroll labels and both sides together, but keep the labels fixed
        // vertically. The row pitch must also match change navigation offsets.
        ui.spacing_mut().item_spacing.y = 0.;
        ScrollArea::horizontal()
            .id_salt("diff_columns")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(width);
                let (header, _) = ui.allocate_exact_size(vec2(width, 30.), Sense::hover());
                let cell = |rect: Rect, side: usize| {
                    Rect::from_min_size(
                        rect.min + vec2(side as f32 * width * 0.5, 0.),
                        vec2(width * 0.5 - 2., rect.height()),
                    )
                };
                for (side, name) in [&self.left_name, &self.right_name].into_iter().enumerate() {
                    let rect = cell(header, side);
                    let bg = crate::opaque_tint(pal.bg_panel, pal.text_main, 0.07);
                    ui.painter().rect_filled(rect, 5, bg);
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let title = crate::elide_tab_title(name, rect.width() - 20., |s| {
                        ui.painter()
                            .layout_no_wrap(s.into(), font.clone(), pal.text_main)
                            .size()
                            .x
                    });
                    ui.painter_at(rect).text(
                        rect.left_center() + vec2(10., 0.),
                        Align2::LEFT_CENTER,
                        &title,
                        font,
                        tool_ui::ink(bg, pal.text_main),
                    );
                    if &title != name {
                        ui.interact(rect, ui.id().with(("source_name", side)), Sense::hover())
                            .on_hover_text(name);
                    }
                }
                let mut area = ScrollArea::vertical()
                    .id_salt("text_diff_rows")
                    .auto_shrink([false, false]);
                if let Some(row) = scroll_to {
                    area = area.vertical_scroll_offset(row as f32 * height);
                }
                area.show_rows(ui, height, self.diff.rows.len(), |ui, range| {
                    for index in range {
                        let row = &self.diff.rows[index];
                        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                        for (side, number, lines, color) in [
                            (0, row.left, &self.diff.left, pal.danger),
                            (1, row.right, &self.diff.right, pal.recovery_backed_up),
                        ] {
                            let rect = cell(rect, side);
                            let painter = ui.painter_at(rect);
                            let bg = if row.changed && number.is_some() {
                                crate::opaque_tint(pal.bg_panel, color, 0.17)
                            } else {
                                pal.bg_inset
                            };
                            painter.rect_filled(rect, 0., bg);
                            if let Some(n) = number {
                                painter.text(
                                    rect.left_center() + vec2(4., 0.),
                                    Align2::LEFT_CENTER,
                                    format!("{:>6}", n + 1),
                                    FontId::monospace(12.),
                                    tool_ui::ink(
                                        bg,
                                        if row.changed { color } else { pal.text_faint },
                                    ),
                                );
                                let text: String =
                                    lines[n].trim_end_matches('\r').chars().take(2048).collect();
                                painter.text(
                                    rect.left_center() + vec2(60., 0.),
                                    Align2::LEFT_CENTER,
                                    text,
                                    FontId::monospace(13.),
                                    tool_ui::ink(bg, pal.text_main),
                                );
                            }
                        }
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn compare(a: &str, b: &str) -> Diff {
        diff(a, b, Options::default()).unwrap()
    }
    fn check_coverage(d: &Diff) {
        assert_eq!(
            d.rows.iter().filter_map(|r| r.left).collect::<Vec<_>>(),
            (0..d.left.len()).collect::<Vec<_>>()
        );
        assert_eq!(
            d.rows.iter().filter_map(|r| r.right).collect::<Vec<_>>(),
            (0..d.right.len()).collect::<Vec<_>>()
        );
        for row in &d.rows {
            if !row.changed {
                assert_eq!(d.left[row.left.unwrap()], d.right[row.right.unwrap()]);
            }
        }
    }
    #[test]
    fn equal_and_empty() {
        for text in ["", "a", "a\nb\n", "\n\n"] {
            let d = compare(text, text);
            assert!(d.changes.is_empty());
            check_coverage(&d);
        }
    }
    #[test]
    fn insert_delete_replace() {
        for (a, b) in [
            ("a\nc", "a\nb\nc"),
            ("a\nb\nc", "a\nc"),
            ("a\nb\nc", "a\nx\nc"),
            ("a", "a\n"),
            ("", "text"),
        ] {
            let d = compare(a, b);
            assert_eq!(d.changes.len(), 1);
            check_coverage(&d);
        }
        let d = compare("a\nb\nc", "a\nx\nc");
        assert_eq!(
            d.rows[1],
            Row {
                left: Some(1),
                right: Some(1),
                changed: true
            }
        );
    }
    #[test]
    fn unicode_and_crlf() {
        let d = compare("你好\n🦀\n終", "你好\n🌏\n終");
        check_coverage(&d);
        assert_eq!(d.changes, vec![1]);
        assert_eq!(compare("a\r\nb\r\n", "a\nb\n").changes.len(), 1);
        assert!(
            diff(
                "a\r\nb\r\n",
                "a\nb\n",
                Options {
                    ignore_line_endings: true,
                    ..Options::default()
                }
            )
            .unwrap()
            .changes
            .is_empty()
        );
        assert!(!compare("a\r", "a").changes.is_empty());
    }
    #[test]
    fn whitespace_options_do_not_change_input() {
        let a = "  α\t\n\t\nfoo bar";
        let b = "α\n\nfoo bar";
        assert!(!compare(a, b).changes.is_empty());
        let d = diff(
            a,
            b,
            Options {
                ignore_whitespace: true,
                ..Options::default()
            },
        )
        .unwrap();
        assert!(d.changes.is_empty());
        assert_eq!(d.left[0], "  α\t");
        assert!(
            !diff(
                "foo bar",
                "foobar",
                Options {
                    ignore_whitespace: true,
                    ..Options::default()
                }
            )
            .unwrap()
            .changes
            .is_empty()
        );
    }
    #[test]
    fn large_boundaries_and_budget() {
        assert!(validate(&"x".repeat(MAX_BYTES)).is_ok());
        assert!(validate(&"x".repeat(MAX_BYTES + 1)).is_err());
        let lines = "\n".repeat(MAX_LINES - 1);
        let d = compare(&lines, &lines);
        assert_eq!(d.rows.len(), MAX_LINES);
        assert!(d.changes.is_empty());
        assert!(diff(&(lines + "\n"), "", Options::default()).is_err());
        let a = "a\nb\n".repeat(10_000);
        let b = "c\nd\n".repeat(10_000);
        let d = compare(&a, &b);
        assert!(d.coarse);
        check_coverage(&d);
    }
    #[test]
    fn mixed_script_ink_in_both_diff_columns() {
        use crate::typography::ink_tests::{context, painted};
        let Some(ctx) = context() else { return };
        ctx.set_pixels_per_point(1.25);
        let snapshot = Snapshot {
            left_name: "旧 H0中.txt".into(),
            right_name: "新 H0中.txt".into(),
            options: Options::default(),
            diff: compare("原文 H0中", "修改 H0中"),
        };
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| snapshot.rows(ui, &crate::DARK, None));
        });
        for label in ["旧 H0中.txt", "新 H0中.txt", "原文 H0中", "修改 H0中"] {
            painted(&output, label);
        }
    }

    #[test]
    fn window_renders_snapshots_in_both_languages_without_touching_documents() {
        for lang in [Lang::ZhCn, Lang::En] {
            let mut app = LiteTextApp {
                lang,
                ..Default::default()
            };
            app.new_document();
            let original = app.files[0].draft_text.clone();
            let revision = app.files[0].content_revision;
            app.text_diff.open = true;
            app.text_diff.snapshot = Some(Snapshot {
                left_name: "left".to_owned(),
                right_name: "right".to_owned(),
                options: Options::default(),
                diff: compare("one\nold\nlast", "one\nnew\nlast"),
            });
            app.text_diff.scroll_to = Some(1);
            let ctx = egui::Context::default();
            for pal in [&crate::DARK, &crate::LIGHT] {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 800.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.text_diff_window(ctx, pal),
                );
                assert!(!output.shapes.is_empty());
                assert_eq!(app.files[0].draft_text, original);
                assert_eq!(app.files[0].content_revision, revision);
                assert_eq!(app.text_diff.snapshot.as_ref().unwrap().diff.left[1], "old");
            }
            app.close_tab(app.active_id.unwrap());
            assert!(app.text_diff.snapshot.is_some());
            app.text_diff.close();
            assert!(app.text_diff.snapshot.is_none());
        }
    }
    #[test]
    fn saved_comparison_uses_the_utf16_baseline_not_a_modified_disk_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("saved.txt");
        let bytes = crate::recovery::Encoding::Utf16Le.encode("旧\r\n").unwrap();
        std::fs::write(&path, bytes).unwrap();
        let mut app = LiteTextApp::default();
        let ctx = egui::Context::default();
        app.open_paths(vec![path.clone()]);
        crate::text_tools::replace_range(app.active_mut().unwrap(), &ctx, 0..3, "新".into());
        std::fs::write(&path, "external").unwrap();
        app.compare_saved(&ctx, app.active_id.unwrap());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.text_diff.pending.is_some() {
            app.text_diff.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let diff = &app.text_diff.snapshot.as_ref().unwrap().diff;
        assert_eq!(diff.left[0], "旧\r");
        assert_eq!(diff.right[0], "新\r");
        app.text_diff.close();
        assert!(app.text_diff.snapshot.is_none());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "external");
    }

    #[test]
    fn clipboard_diff_consumes_one_paste_and_compares_captured_selection_in_worker() {
        use egui::text::{CCursor, CCursorRange};
        let ctx = egui::Context::default();
        let mut app = LiteTextApp {
            lang: Lang::En,
            ..Default::default()
        };
        app.new_document();
        let file = app.active_mut().unwrap();
        file.draft_text = Some("A中🙂\r\nB".to_owned());
        let revision = file.content_revision;
        file.editor_state.cursor = Some(CCursorRange::two(CCursor::new(5), CCursor::new(1)));
        app.text_diff.options.ignore_line_endings = true;
        app.compare_clipboard(&ctx);
        assert!(app.clipboard_diff.waiting() && app.text_diff.open);
        app.active_mut().unwrap().editor_state.cursor = None;
        app.compare_clipboard(&ctx); // Repeated click can't change the source.
        app.poll_clipboard_diff(&ctx);
        ctx.input_mut(|i| {
            i.events.push(egui::Event::Paste("中🙂\n".into()));
            i.events.push(egui::Event::Paste("other".into()));
        });
        app.poll_clipboard_diff(&ctx);
        assert!(!app.clipboard_diff.waiting());
        assert!(ctx.input(|i| matches!(&i.events[..], [egui::Event::Paste(s)] if s == "other")));
        let snapshot = app
            .text_diff
            .pending
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(snapshot.diff.left, ["中🙂\r", ""]);
        assert_eq!(snapshot.diff.right, ["中🙂", ""]);
        assert!(snapshot.diff.changes.is_empty());
        assert_eq!(snapshot.right_name, "Clipboard");
        assert!(snapshot.left_name.ends_with(" (selection)"));
        assert_eq!(app.active().unwrap().content_revision, revision);
        assert_eq!(
            app.active().unwrap().draft_text.as_deref(),
            Some("A中🙂\r\nB")
        );
        app.text_diff.snapshot = Some(snapshot);
        app.text_diff.close();
        assert!(!app.text_diff.clipboard && app.text_diff.snapshot.is_none());
    }

    #[test]
    fn clipboard_diff_handles_timeout_cancel_switch_and_oversize_without_editing() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        app.new_document();
        app.compare_clipboard(&ctx);
        ctx.input_mut(|i| i.time += 3.0);
        app.poll_clipboard_diff(&ctx);
        assert!(!app.clipboard_diff.waiting() && app.text_diff.error.is_some());
        app.text_diff.close();
        ctx.input_mut(|i| i.events.push(egui::Event::Paste("normal".into())));
        app.poll_clipboard_diff(&ctx);
        assert_eq!(ctx.input(|i| i.events.len()), 1);
        ctx.input_mut(|i| i.events.clear());

        app.compare_clipboard(&ctx);
        app.text_diff.close();
        ctx.input_mut(|i| i.events.push(egui::Event::Paste("cancelled".into())));
        app.poll_clipboard_diff(&ctx);
        assert!(ctx.input(|i| i.events.is_empty()));
        assert!(!app.text_diff.open && app.text_diff.pending.is_none());

        app.compare_clipboard(&ctx);
        app.new_document();
        ctx.input_mut(|i| i.events.push(egui::Event::Paste("wrong tab".into())));
        app.poll_clipboard_diff(&ctx);
        assert!(ctx.input(|i| i.events.is_empty()));
        assert!(app.text_diff.error.is_some() && app.text_diff.pending.is_none());

        app.compare_clipboard(&ctx);
        ctx.input_mut(|i| i.events.push(egui::Event::Paste("\n".repeat(MAX_LINES))));
        app.poll_clipboard_diff(&ctx);
        assert!(app.text_diff.error.is_some() && app.text_diff.pending.is_none());
        app.active_mut().unwrap().draft_text = Some("x".repeat(MAX_BYTES + 1));
        app.compare_clipboard(&ctx);
        assert!(app.text_diff.error.is_some() && !app.clipboard_diff.waiting());
    }

    #[test]
    fn async_worker_captures_inputs_options_and_refuses_duplicate_refresh() {
        let ctx = egui::Context::default();
        let mut state = State {
            open: true,
            ..Default::default()
        };
        state
            .start(&ctx, "left", "a\nold", "right", "a\nnew")
            .unwrap();
        assert!(state.pending.is_some());
        assert_eq!(state.start(&ctx, "other", "", "other", ""), Err("busy"));
        state.options.ignore_whitespace = true;
        // Block only the test, never the rendering thread. The real worker must
        // deliver its immutable captured options and original input text.
        let snapshot = state
            .pending
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(snapshot.left_name, "left");
        assert_eq!(snapshot.right_name, "right");
        assert!(!snapshot.options.ignore_whitespace);
        assert_eq!(snapshot.diff.left[1], "old");
        assert_eq!(snapshot.diff.right[1], "new");
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(snapshot)
            .unwrap_or_else(|_| panic!("receiver disconnected"));
        state.pending = Some(rx);
        state.poll();
        assert!(state.pending.is_none());
        assert_eq!(state.snapshot.as_ref().unwrap().diff.changes, vec![1]);
        assert_eq!(state.scroll_to, Some(1));
    }

    #[test]
    fn close_invalidates_old_session_and_limits_fail_before_starting_worker() {
        let ctx = egui::Context::default();
        let mut state = State {
            open: true,
            ..Default::default()
        };
        assert_eq!(
            state.start(&ctx, "left", "ok", "right", &"x".repeat(MAX_BYTES + 1)),
            Err("8 MiB")
        );
        assert!(state.pending.is_none());
        let (old_sender, old_receiver) = std::sync::mpsc::channel();
        state.pending = Some(old_receiver);
        state.close();
        assert!(!state.open);
        assert!(state.pending.is_none());
        state.open = true;
        state
            .start(&ctx, "new-left", "new", "new-right", "new")
            .unwrap();
        // An older session cannot replace a later session's snapshot.
        assert!(
            old_sender
                .send(Snapshot {
                    left_name: "stale".to_owned(),
                    right_name: "stale".to_owned(),
                    options: Options::default(),
                    diff: compare("stale", "stale"),
                })
                .is_err()
        );
        let snapshot = state
            .pending
            .take()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(snapshot.left_name, "new-left");
        assert_eq!(snapshot.diff.left, vec!["new"]);
        // External callers may set open=false; the window entry cancels too.
        let mut app = LiteTextApp::default();
        let (_sender, receiver) = std::sync::mpsc::channel();
        app.text_diff.pending = Some(receiver);
        app.text_diff_window(&ctx, &crate::DARK);
        assert!(app.text_diff.pending.is_none());
    }

    #[test]
    fn repeated_gaps_and_reordered_anchors_preserve_all_lines() {
        for a in ["a\nb\na\nc", "x\nx\nx", "c\nb\na", "a\n\n\nb"] {
            for b in ["b\na\nb\nc", "x\nx", "a\nb\nc", "a\n\nb"] {
                check_coverage(&compare(a, b));
            }
        }
    }
}
