//! Explicit external snapshots with staged, undoable working-copy resolution.
//! Disk is never written here; applying requires fresh document and disk tokens.
use crate::{
    Lang, LiteTextApp, Palette, external_diff_read,
    external_merge::{Plan, Side},
    linkage, text_diff,
};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

#[derive(Clone, PartialEq, Eq)]
struct Source {
    id: u64,
    path: PathBuf,
    revision: (u64, u64, u64),
    encoding: crate::recovery::Encoding,
    disk_encoding: crate::recovery::Encoding,
}

impl Source {
    fn of(file: &crate::LoadedFile) -> Self {
        Self {
            id: file.id,
            path: file.path.clone(),
            revision: (
                file.content_revision,
                file.editor_state.large.revision,
                file.saved_generation,
            ),
            encoding: file.encoding,
            disk_encoding: file.saved_encoding,
        }
    }
}

enum WorkingCopy {
    Text(String),
    Summary { bytes: usize, reason: &'static str },
}

impl WorkingCopy {
    fn capture(file: &crate::LoadedFile) -> Self {
        let Some(text) = &file.draft_text else {
            return Self::Summary {
                bytes: file.bytes.len(),
                reason: "二进制工作副本 / Binary working copy",
            };
        };
        // Check byte length BEFORE scanning or cloning: enormous buffers never
        // generate enormous copies on the UI thread.
        let reason = if text.len() > external_diff_read::MAX_BYTES {
            Some("工作副本超过 2 MiB / Working copy exceeds 2 MiB")
        } else if text
            .bytes()
            .filter(|&byte| byte == b'\n')
            .take(external_diff_read::MAX_LINES)
            .count()
            >= external_diff_read::MAX_LINES
        {
            Some("工作副本超过 50,000 行 / Working copy exceeds 50,000 lines")
        } else {
            None
        };
        match reason {
            Some(reason) => Self::Summary {
                bytes: text.len(),
                reason,
            },
            None => Self::Text(text.clone()),
        }
    }
}

enum Content {
    Lines(text_diff::Diff),
    Summary(String),
}

struct LineSelection {
    side: Side,
    start: usize,
    end: usize,
    anchor: Option<(usize, Side)>,
    message: Option<&'static str>,
}

impl Default for LineSelection {
    fn default() -> Self {
        Self {
            side: Side::Left,
            start: 1,
            end: 1,
            anchor: None,
            message: None,
        }
    }
}

impl LineSelection {
    fn apply_numbers(&mut self, diff: &text_diff::Diff, plan: &mut Plan, keep: bool) -> bool {
        let lines = match self.side {
            Side::Left => &diff.left,
            Side::Right => &diff.right,
        };
        if self.start == 0 || self.start > self.end || self.end > lines.len() {
            self.message = Some(
                "范围无效，请使用该侧有效行号 / Invalid range; use valid line numbers on that side",
            );
            return false;
        }
        let mut rows = diff.rows.iter().enumerate().filter_map(|(index, row)| {
            let number = match self.side {
                Side::Left => row.left,
                Side::Right => row.right,
            }?;
            (row.changed && (self.start..=self.end).contains(&(number + 1))).then_some(index)
        });
        let Some(first) = rows.next() else {
            self.message =
                Some("范围内没有变动行，未修改选择 / No changed lines in range; choices unchanged");
            return false;
        };
        let last = rows.next_back().unwrap_or(first);
        match plan.choose_range(first..=last, self.side, keep) {
            Ok(()) => {
                self.anchor = Some((last, self.side));
                self.message = None;
                true
            }
            Err(error) => {
                self.message = Some(error);
                false
            }
        }
    }

    fn toggle(&mut self, plan: &mut Plan, row: usize, side: Side, shift: bool) -> bool {
        let keep = plan.line_choice(row, side) != Some(true);
        let anchor = self
            .anchor
            .filter(|(_, anchor_side)| *anchor_side == side && shift)
            .map(|(row, _)| row)
            .unwrap_or(row);
        if let Err(error) = plan.choose_range(anchor.min(row)..=anchor.max(row), side, keep) {
            self.message = Some(error);
            return false;
        }
        if !shift
            || self
                .anchor
                .is_none_or(|(_, anchor_side)| anchor_side != side)
        {
            self.anchor = Some((row, side));
        }
        self.message = None;
        true
    }
}

struct Snapshot {
    source: Source,
    content: Content,
    removed: usize,
    added: usize,
    columns: usize,
    stamp: linkage::ReadStamp,
    plan: Option<Plan>,
    result_view: Option<merge_view::ResultView>,
    selection: LineSelection,
}

struct Applying {
    source: Source,
    stamp: linkage::ReadStamp,
    result: String,
    receiver: mpsc::Receiver<Result<(), String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Applying {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Pending {
    source: Source,
    receiver: mpsc::Receiver<Result<Snapshot, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) open: bool,
    target: Option<u64>,
    path: PathBuf,
    pending: Option<Pending>,
    snapshot: Option<Snapshot>,
    error: Option<String>,
    current: usize,
    scroll_to: Option<usize>,
    applying: Option<Applying>,
}

impl State {
    fn close(&mut self) {
        self.open = false;
        self.pending = None;
        self.snapshot = None;
        self.applying = None;
    }

    fn poll(&mut self) {
        let Some(task) = &self.pending else {
            return;
        };
        match task.receiver.try_recv() {
            Ok(result) => {
                self.pending = None;
                match result {
                    Ok(snapshot) => {
                        self.scroll_to = match &snapshot.content {
                            Content::Lines(diff) => diff.changes.first().copied(),
                            Content::Summary(_) => None,
                        };
                        self.current = 0;
                        self.snapshot = Some(snapshot);
                        self.error = None;
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                self.error = Some(
                    "对比任务已停止，请刷新 / Comparison worker stopped; refresh to retry".into(),
                );
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}

fn compare(source: Source, working: WorkingCopy, cancel: &AtomicBool) -> Result<Snapshot, String> {
    let disk = external_diff_read::read(&source.path, source.disk_encoding, cancel)
        .map_err(|error| format!("无法读取稳定的磁盘快照，工作副本未改变 / Cannot read a stable disk snapshot; working copy unchanged: {error}"))?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let content = match (working, disk.content) {
        (WorkingCopy::Text(left), external_diff_read::DiskContent::Text(right)) => Content::Lines(
            text_diff::diff(&left, &right, text_diff::Options::default()).map_err(str::to_owned)?,
        ),
        (left, right) => {
            let left = match left {
                WorkingCopy::Text(text) => {
                    format!("工作副本 / Working copy: {} UTF-8 bytes", text.len())
                }
                WorkingCopy::Summary { bytes, reason } => {
                    format!("工作副本 / Working copy: {bytes} bytes — {reason}")
                }
            };
            let right = match right {
                external_diff_read::DiskContent::Text(text) => {
                    format!("磁盘文本 / Disk text: {} UTF-8 bytes", text.len())
                }
                external_diff_read::DiskContent::Summary { bytes, reason } => {
                    format!("磁盘文件 / Disk file: {bytes} bytes — {reason}")
                }
            };
            Content::Summary(format!("{left}\n{right}"))
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    // Revalidate after comparison too: a changing source is never labelled as
    // the stable disk snapshot that the user is about to inspect.
    if linkage::ReadStamp::path(&source.path).as_ref().ok() != Some(&disk.stamp) {
        return Err("比较期间磁盘文件发生变化，请刷新；工作副本未改变 / Disk file changed during comparison; refresh. Working copy unchanged.".into());
    }
    // Compute presentation metrics once on the worker, never scan all rows on
    // every UI frame. Width includes visible escapes and the line gutter.
    let (removed, added, columns) = match &content {
        Content::Lines(diff) => (
            diff.rows
                .iter()
                .filter(|row| row.changed && row.left.is_some())
                .count(),
            diff.rows
                .iter()
                .filter(|row| row.changed && row.right.is_some())
                .count(),
            diff.left
                .iter()
                .chain(&diff.right)
                .map(|line| display_line(line).chars().count())
                .max()
                .unwrap_or(0),
        ),
        Content::Summary(_) => (0, 0, 0),
    };
    let plan = match &content {
        Content::Lines(diff) => Some(Plan::new(diff)),
        _ => None,
    };
    Ok(Snapshot {
        source,
        content,
        removed,
        added,
        columns,
        stamp: disk.stamp,
        plan,
        result_view: None,
        selection: LineSelection::default(),
    })
}

fn label(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    if lang == Lang::ZhCn { zh } else { en }
}

impl LiteTextApp {
    pub(crate) fn open_external_diff(&mut self, ctx: &egui::Context, id: u64) {
        self.external_diff = State {
            open: true,
            target: Some(id),
            ..Default::default()
        };
        self.refresh_external_diff(ctx);
    }

    fn refresh_external_diff(&mut self, ctx: &egui::Context) {
        let state = &mut self.external_diff;
        if state.pending.is_some() || state.applying.is_some() {
            return;
        }
        let Some(file) = self
            .files
            .iter()
            .find(|file| Some(file.id) == state.target && !file.path.as_os_str().is_empty())
        else {
            state.error = Some(
                "原标签已关闭或文件关联已改变 / Original tab closed or association changed".into(),
            );
            return;
        };
        if !state.path.as_os_str().is_empty() && state.path != file.path {
            state.error = Some("文件关联已改变，请关闭后重新查看差异 / File association changed; close and reopen comparison".into());
            return;
        }
        let source = Source::of(file);
        state.path = source.path.clone();
        let working = WorkingCopy::capture(file);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let worker_source = source.clone();
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("external-diff".into())
            .spawn(move || {
                let result = compare(worker_source, working, &worker_cancel);
                if !worker_cancel.load(Ordering::Relaxed) {
                    let _ = sender.send(result);
                }
                ctx.request_repaint();
            }) {
            Ok(_) => {
                state.pending = Some(Pending {
                    source,
                    receiver,
                    cancel,
                });
                state.error = None;
            }
            Err(error) => {
                state.error = Some(format!("无法启动对比 / Cannot start comparison: {error}"))
            }
        }
    }

    fn start_external_apply(&mut self, ctx: &egui::Context) {
        let state = &mut self.external_diff;
        if state.pending.is_some() || state.applying.is_some() {
            return;
        }
        let Some(snapshot) = &state.snapshot else {
            return;
        };
        let Some(file) = self.files.iter().find(|file| file.id == snapshot.source.id) else {
            return;
        };
        if file.editor_state.read_only {
            state.error = Some("只读模式 / Read-only mode".into());
            return;
        }
        if Source::of(file) != snapshot.source {
            state.error = Some(
                "工作副本已变化，请刷新后重新选择 / Working copy changed; refresh and choose again"
                    .into(),
            );
            return;
        }
        let Content::Lines(diff) = &snapshot.content else {
            return;
        };
        let result = match snapshot.plan.as_ref().unwrap().result(diff) {
            Ok(result) => result,
            Err(error) => {
                state.error = Some(error.into());
                return;
            }
        };
        let source = snapshot.source.clone();
        let worker_source = source.clone();
        let stamp = snapshot.stamp.clone();
        let expected_stamp = stamp.clone();
        let expected_text = diff.right.join("\n");
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("external-merge-validate".into())
            .spawn(move || {
                let result = external_diff_read::read(
                    &worker_source.path,
                    worker_source.disk_encoding,
                    &worker_cancel,
                )
                .map_err(|error| {
                    format!(
                        "无法验证磁盘快照，请刷新 / Cannot validate disk snapshot; refresh: {error}"
                    )
                })
                .and_then(|disk| match disk.content {
                    external_diff_read::DiskContent::Text(text)
                        if disk.stamp == expected_stamp && text == expected_text =>
                    {
                        Ok(())
                    }
                    _ => Err(
                        "磁盘内容已变化，请刷新后重新选择 / Disk changed; refresh and choose again"
                            .into(),
                    ),
                });
                if !worker_cancel.load(Ordering::Relaxed) {
                    let _ = sender.send(result);
                }
                ctx.request_repaint();
            }) {
            Ok(_) => {
                state.applying = Some(Applying {
                    source,
                    stamp,
                    result,
                    receiver,
                    cancel,
                });
                state.error = None;
            }
            Err(error) => {
                state.error = Some(format!("无法启动验证 / Cannot start validation: {error}"))
            }
        }
    }

    fn poll_external_apply(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.external_diff.applying else {
            return;
        };
        let result = match task.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("验证任务停止，请重试 / Validation stopped; retry".into()),
        };
        let mut task = self.external_diff.applying.take().unwrap();
        if let Err(error) = result {
            self.external_diff.error = Some(error);
            return;
        }
        let Some(file) = self.files.iter_mut().find(|file| file.id == task.source.id) else {
            self.external_diff.error = Some("原标签已关闭 / Original tab closed".into());
            return;
        };
        if file.editor_state.read_only {
            self.external_diff.error = Some("只读模式 / Read-only mode".into());
            return;
        }
        if Source::of(file) != task.source
            || linkage::ReadStamp::path(&task.source.path).as_ref().ok() != Some(&task.stamp)
        {
            self.external_diff.error = Some("工作副本或磁盘已变化，请刷新后重新选择 / Working copy or disk changed; refresh and choose again".into());
            return;
        }
        let Some(text) = &file.draft_text else {
            return;
        };
        if text != &task.result {
            let len = text.len();
            crate::text_tools::replace_range(file, ctx, 0..len, std::mem::take(&mut task.result));
            let split_offset = file.markdown.split_offset;
            file.markdown = Default::default();
            file.markdown.split_offset = split_offset;
            file.editor_state.pending_selection = None;
            file.editor_state.tools.pending_action = None;
        }
        // Keep the original saved baseline and pending conflict. Saving remains
        // an explicit action with the normal external-overwrite confirmation.
        linkage::retain(file);
        self.external_diff.close();
    }

    pub(crate) fn external_diff_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.external_diff.open {
            self.external_diff.close();
            return;
        }
        self.poll_external_apply(ctx);
        if !self.external_diff.open {
            return;
        }
        self.external_diff.poll();
        let state = &mut self.external_diff;
        let captured = state
            .pending
            .as_ref()
            .map(|task| &task.source)
            .or_else(|| state.snapshot.as_ref().map(|snapshot| &snapshot.source));
        let stale = captured.is_some_and(|source| {
            self.files
                .iter()
                .find(|file| file.id == source.id)
                .is_none_or(|file| Source::of(file) != *source)
        });
        let locked = captured.is_some_and(|source| self.files.iter().any(|f| f.id == source.id && f.editor_state.read_only));
        let lang = self.lang;
        let mut open = true;
        let mut refresh = false;
        let mut close = false;
        let mut apply = false;
        let busy = state.pending.is_some() || state.applying.is_some();
        egui::Window::new(label(lang, "解决外部文件差异", "Resolve external file differences"))
            .id(egui::Id::new("external_diff_window"))
            .open(&mut open)
            .default_size(egui::vec2(1140.0, 680.0))
            .min_width(760.0)
            .show(ctx, |ui| {
                ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
                ui.horizontal(|ui| {
                    ui.strong(state.path.file_name().unwrap_or_default().to_string_lossy()).on_hover_text(state.path.to_string_lossy());
                    refresh = ui.add_enabled(!busy, egui::Button::new("↻")).on_hover_text(label(lang, "刷新快照（清空选择）", "Refresh snapshot (reset choices)")).clicked();
                    close = ui.button("×").on_hover_text(label(lang, "关闭", "Close")).clicked();
                    if busy { ui.spinner(); }
                    ui.label("i").on_hover_text(label(lang,
                        "选择仅暂存；应用可撤销且不会写盘。Shift＋点击同侧箭头选择范围。长行截断显示，\\r / \\t 表示不可见字符。",
                        "Choices are staged; applying is undoable and never writes disk. Shift-click arrows for a same-side range. Long lines are clipped; \\r / \\t reveal invisible characters."));
                });
                if stale {
                    ui.colored_label(pal.recovery_pending, label(lang, "工作副本或文件关联已改变，下方是旧快照。", "Working copy or association changed; the snapshot below is older."));
                }
                if let Some(error) = &state.error {
                    ui.colored_label(pal.danger, error);
                    if state.snapshot.is_some() {
                        ui.small(label(lang, "下方仍显示上一次成功的快照，并非最新磁盘内容。", "The previous successful snapshot remains below; it is not the latest disk content."));
                    }
                }
                let Some(snapshot) = &mut state.snapshot else { return; };
                ui.separator();
                match &snapshot.content {
                    Content::Summary(summary) => {
                        ui.colored_label(pal.recovery_pending, label(lang,
                            "仅摘要：未计算逐行差异，不能据此认定内容相同。大文件、二进制或不支持的编码不会强制展开。",
                            "Summary only: no line diff was computed; this does not mean the contents are equal. Large, binary or unsupported text is not expanded."));
                        ui.label(summary);
                    }
                    Content::Lines(diff) => {
                        let count = diff.changes.len();
                        let plan = snapshot.plan.as_mut().unwrap();
                        let mut changed = false;
                        ui.horizontal_wrapped(|ui| {
                            let previous = ui.add_enabled_ui(count > 0, |ui| merge_view::symbol_button(ui, "↑", false)).inner.on_hover_text(label(lang, "上一处", "Previous change"));
                            #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("external_diff_previous"), previous.rect));
                            if previous.clicked() { state.current = (state.current + count - 1) % count; state.scroll_to = Some(diff.changes[state.current]); }
                            let next = ui.add_enabled_ui(count > 0, |ui| merge_view::symbol_button(ui, "↓", false)).inner.on_hover_text(label(lang, "下一处", "Next change"));
                            #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("external_diff_next"), next.rect));
                            if next.clicked() { state.current = (state.current + 1) % count; state.scroll_to = Some(diff.changes[state.current]); }
                            ui.label(if count == 0 { label(lang, "无差异", "No changes").into() } else { format!("{} / {count}", state.current + 1) });
                            ui.colored_label(pal.danger, format!("−{}", snapshot.removed));
                            ui.colored_label(pal.recovery_backed_up, format!("+{}", snapshot.added));
                            ui.separator();
                            ui.add_enabled_ui(!busy && !stale, |ui| {
                                for (side, caption) in [(Side::Left, "⇉"), (Side::Right, "⇇")] {
                                    let button = merge_view::symbol_button(ui, caption, false).on_hover_text(label(lang, if side == Side::Left { "全部保留工作副本" } else { "全部采用磁盘版本" }, if side == Side::Left { "Use all working changes" } else { "Use all disk changes" }));
                                    #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new(("external_diff_all", side == Side::Right)), button.rect));
                                    if button.clicked() { plan.choose_all(side); snapshot.selection.anchor = None; changed = true; }
                                }
                                if count > 0 {
                                    ui.separator();
                                    for (side, caption) in [(Side::Left, "→ ▰"), (Side::Right, "▰ ←")] {
                                        let button = merge_view::symbol_button(ui, caption, plan.choices[state.current] == Some(side)).on_hover_text(label(lang, "采用当前块", "Use current block"));
                                        #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new(("external_diff_choose", side == Side::Right)), button.rect));
                                        if button.clicked() { let _ = plan.choose(state.current, side); snapshot.selection.anchor = None; changed = true; }
                                    }
                                }
                            });
                            ui.separator();
                            let unresolved = plan.unresolved();
                            ui.colored_label(if unresolved > 0 { pal.recovery_pending } else { pal.recovery_backed_up }, if unresolved > 0 { format!("{} {unresolved}", label(lang, "待确认", "Pending")) } else { label(lang, "已确认", "Confirmed").into() })
                                .on_hover_text(label(lang, "待确认块在中间暂用工作副本；逐块确认或使用全部选择", "Pending blocks temporarily show the working copy in the center. Confirm blocks or choose all."));
                            if changed || snapshot.result_view.is_none() { snapshot.result_view = Some(merge_view::ResultView::new(diff, plan)); changed = false; }
                            let ready = count > 0 && unresolved == 0 && !locked && !busy && !stale && snapshot.result_view.as_ref().is_some_and(|view| view.error.is_none());
                            let button = ui.add_enabled(ready, egui::Button::new(label(lang, "应用结果", "Apply result"))).on_hover_text(label(lang, "替换工作副本，可撤销；不写入磁盘", "Replace working copy, undoable; never writes disk"));
                            #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("external_diff_apply"), button.rect));
                            apply = button.clicked();
                        });
                        let range_header = egui::CollapsingHeader::new(label(lang, "行号范围", "Line range")).id_salt("merge_range").show(ui, |ui| {
                            ui.add_enabled_ui(!busy && !stale, |ui| {
                                let selection = &mut snapshot.selection;
                                ui.horizontal_wrapped(|ui| {
                                    ui.selectable_value(&mut selection.side, Side::Left, label(lang, "工作副本", "Working copy"));
                                    ui.selectable_value(&mut selection.side, Side::Right, label(lang, "磁盘版本", "Disk version"));
                                    ui.add(egui::DragValue::new(&mut selection.start).range(1..=50_000).speed(1));
                                    ui.label("–");
                                    ui.add(egui::DragValue::new(&mut selection.end).range(1..=50_000).speed(1));
                                    for (keep, caption) in [(true, "✓"), (false, "×")] {
                                        let button = merge_view::symbol_button(ui, caption, false).on_hover_text(if keep { label(lang, "保留范围", "Keep range") } else { label(lang, "排除范围", "Exclude range") });
                                        #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new(("external_diff_range", keep)), button.rect));
                                        if button.clicked() { changed |= selection.apply_numbers(diff, plan, keep); }
                                    }
                                });
                                if let Some(message) = selection.message { ui.colored_label(pal.recovery_pending, message); }
                            });
                        });
                        #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("external_merge_range_header"), range_header.header_response.rect));
                        #[cfg(not(test))] let _ = range_header;
                        if diff.coarse { ui.colored_label(pal.recovery_pending, label(lang, "复杂区段按整体替换展示", "Complex gaps shown as whole replacements")); }
                        if changed || snapshot.result_view.is_none() { snapshot.result_view = Some(merge_view::ResultView::new(diff, plan)); }
                        if merge_view::draw(ui, diff, snapshot.columns, snapshot.result_view.as_ref().unwrap(), &mut state.scroll_to, pal, (plan, &mut snapshot.selection, lang, !busy && !stale)) {
                            snapshot.result_view = Some(merge_view::ResultView::new(diff, plan));
                            ctx.request_repaint();
                        }

                    }
                }
            });
        if !open || close {
            self.external_diff.close();
        } else if refresh {
            self.refresh_external_diff(ctx);
        } else if apply {
            self.start_external_apply(ctx);
        }
    }
}

/// Reveal invisible distinctions instead of painting a CRLF-only change as
/// two identical lines; clipping is explicit and Unicode-boundary safe.
fn display_line(line: &str) -> String {
    let mut chars = line.chars();
    let mut text = String::new();
    for ch in chars.by_ref().take(2048) {
        match ch {
            '\\' => text.push_str("\\\\"),
            '\r' => text.push_str("\\r"),
            '\t' => text.push_str("\\t"),
            ch if ch.is_control() => text.extend(ch.escape_unicode()),
            ch => text.push(ch),
        }
    }
    if chars.next().is_some() {
        text.push('…');
    }
    text
}

#[cfg(test)]
#[path = "external_diff_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "external_merge_apply_tests.rs"]
mod merge_tests;

#[cfg(test)]
#[path = "external_line_choice_tests.rs"]
mod line_tests;

#[path = "external_merge_view.rs"]
mod merge_view;

#[cfg(test)]
#[path = "external_merge_visual_tests.rs"]
pub(crate) mod visual_tests;
