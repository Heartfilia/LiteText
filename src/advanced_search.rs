//! Advanced search works against revision-checked snapshots of open text tabs.
//! The worker can never publish a change, even if canceled during a regex call.
use crate::{LiteTextApp, LoadedFile, Palette, ViewMode, egui, markdown};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

pub(crate) mod folder;
use crate::tool_ui::{self, Icon, Panel};
mod scan;
#[cfg(test)]
mod tests;

const STALE: &str = "文档已变更，请重新查找 / Documents changed; run Find all again";
const MULTI: &str = "请先退出列选或多选区 / Exit column or multi-selection first";
const SOURCE: &str = "请切换到文本或 Markdown 源码视图 / Switch to text or Markdown source view";

#[derive(Clone, Copy, Default, PartialEq)]
enum Scope {
    #[default]
    Current,
    Selection,
    All,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Extract {
    #[default]
    Matching,
    Other,
    Capture,
}

#[derive(Clone, Copy, PartialEq)]
enum Destination {
    Copy,
    Export,
    Tab,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Find,
    Replace,
    Extract(Destination),
}

#[derive(Clone, Default)]
struct Options {
    scope: Scope,
    query: String,
    word: bool,
    ignore_case: bool,
    regex: bool,
    replacement: String,
    extract: Extract,
    group: String,
}

#[derive(Default)]
struct Target {
    id: u64,
    revision: (u64, u64),
    range: Range<usize>,
    title: String,
    encoding: crate::recovery::Encoding,
    large: bool,
    marked: bool,
}

impl Target {
    fn valid(&self, file: &LoadedFile) -> bool {
        self.id == file.id
            && self.revision == (file.content_revision, file.editor_state.large.revision)
            && self.encoding == file.encoding
            && !file.is_binary
            && file.draft_text.is_some()
    }
}

fn selectable(file: &LoadedFile) -> bool {
    file.view == ViewMode::Text
        && !file.in_table()
        && !(markdown::is_markdown(file) && file.markdown_mode == markdown::Mode::Live)
}

fn check_editable(file: &LoadedFile) -> Result<(), String> {
    if !selectable(file) {
        return Err(SOURCE.into());
    }
    if crate::multi_edit::active(file) {
        return Err(MULTI.into());
    }
    Ok(())
}

fn targets(app: &LiteTextApp, scope: Scope) -> Result<Vec<Target>, String> {
    let mut docs = Vec::new();
    for file in &app.files {
        if (scope != Scope::All && app.active_id != Some(file.id)) || file.is_binary {
            continue;
        }
        let Some(text) = file.draft_text.as_deref() else {
            continue;
        };
        let range = if scope == Scope::Selection {
            check_editable(file)?;
            let range = crate::line_commands::selected_bytes(file, text);
            if range.is_empty() {
                return Err("请先选择文本 / Select text first".into());
            }
            range
        } else {
            0..text.len()
        };
        docs.push(Target {
            id: file.id,
            revision: (file.content_revision, file.editor_state.large.revision),
            range,
            title: app.tab_title(file.id),
            encoding: file.encoding,
            large: file.editor_state.large.active,
            marked: !file.editor_state.tools.marks.is_empty()
                || !file.editor_state.tools.bookmarks.is_empty(),
        });
    }
    if docs.is_empty() {
        return Err("没有可查找的文本标签 / No text tabs to search".into());
    }
    Ok(docs)
}

fn valid(app: &LiteTextApp, docs: &[Target], scope: Scope) -> bool {
    if scope == Scope::All {
        let mut files = app
            .files
            .iter()
            .filter(|f| !f.is_binary && f.draft_text.is_some());
        docs.iter()
            .all(|doc| files.next().is_some_and(|file| doc.valid(file)))
            && files.next().is_none()
    } else {
        docs.len() == 1 && app.active().is_some_and(|file| docs[0].valid(file))
    }
}

struct Job {
    action: Action,
    canceled: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
    sender: mpsc::SyncSender<String>,
    receiver: mpsc::Receiver<Result<scan::Output, String>>,
    sent: usize,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Relaxed);
    }
}

impl Job {
    fn run(options: Options, docs: Arc<Vec<Target>>, action: Action, ctx: egui::Context) -> Self {
        let canceled = Arc::new(AtomicBool::new(false));
        let stop = canceled.clone();
        let requested = Arc::new(AtomicBool::new(false));
        let request = requested.clone();
        // At most one queued snapshot. A canceled or stale job drops both
        // channels, releasing any worker waiting for another document.
        let (sender, input) = mpsc::sync_channel::<String>(1);
        let (output, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let run = || {
                let mut scan = scan::Scan::new(options, action, stop)?;
                for (i, doc) in docs.iter().enumerate() {
                    request.store(true, Ordering::Release);
                    ctx.request_repaint();
                    let source = input.recv().map_err(|e| e.to_string())?;
                    scan.document(i, doc, &source, action)?;
                }
                Ok(scan.output)
            };
            let _ = output.send(run());
            ctx.request_repaint();
        });
        Self {
            action,
            canceled,
            requested,
            sender,
            receiver,
            sent: 0,
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    focus: bool,
    options: Options,
    docs: Arc<Vec<Target>>,
    job: Option<Job>,
    results: Option<scan::Results>,
    previewing: bool,
    preview: Option<scan::Change>,
    status: String,
    error: bool,
}

impl State {
    pub(crate) fn release_source(&mut self, id: u64) {
        if self.docs.iter().any(|target| target.id == id) {
            self.reset();
            self.error = true;
            self.status = STALE.into();
        }
    }

    fn reset(&mut self) {
        self.job = None;
        self.docs = Default::default();
        self.results = None;
        self.preview = None;
        self.previewing = false;
        self.status.clear();
        self.error = false;
    }

    fn start(
        &mut self,
        app: &LiteTextApp,
        ctx: &egui::Context,
        action: Action,
    ) -> Result<(), String> {
        let scope = self.options.scope;
        self.preview = None;
        self.previewing = false;
        if action == Action::Replace && app.active().is_some_and(|f| f.editor_state.read_only) {
            return Err("只读模式 / Read-only mode".into());
        }
        if action == Action::Replace && scope == Scope::All {
            return Err("不支持跨标签替换 / Cross-tab replacement is disabled".into());
        }
        if scope == Scope::Selection || action == Action::Replace {
            check_editable(app.active().ok_or(STALE)?)?;
        }
        if action == Action::Find || self.docs.is_empty() {
            self.reset();
            self.docs = Arc::new(targets(app, scope)?);
        }
        // Double-clicking a result changes the editor selection. Keep using
        // the original selection until an explicit new Find all.
        if !valid(app, &self.docs, scope) {
            return Err(STALE.into());
        }
        self.error = false;
        self.status.clear();
        crate::search_history::remember(
            ctx,
            &self.options.query,
            (action == Action::Replace).then_some(self.options.replacement.as_str()),
            self.options.regex,
            self.options.ignore_case,
            self.options.word,
        );
        self.job = Some(Job::run(
            self.options.clone(),
            self.docs.clone(),
            action,
            ctx.clone(),
        ));
        ctx.request_repaint();
        Ok(())
    }

    fn start_preview(&mut self, app: &LiteTextApp, ctx: &egui::Context) -> Result<(), String> {
        self.start(app, ctx, Action::Replace)?;
        self.previewing = true;
        Ok(())
    }

    fn poll(&mut self, app: &mut LiteTextApp, ctx: &egui::Context) -> Result<(), String> {
        if !self.docs.is_empty() && !valid(app, &self.docs, self.options.scope) {
            self.reset();
            return Err(STALE.into());
        }
        let Some(job) = self.job.as_mut() else {
            return Ok(());
        };
        let action = job.action;
        match job.receiver.try_recv() {
            Ok(output) => {
                self.job = None;
                self.publish(app, ctx, action, output?)?;
            }
            Err(mpsc::TryRecvError::Empty) => {
                if job.requested.swap(false, Ordering::Acquire)
                    && let Some(next) = self.docs.get(job.sent)
                {
                    let file = app.files.iter().find(|f| f.id == next.id).ok_or(STALE)?;
                    let source = file.draft_text.as_ref().ok_or(STALE)?;
                    if job.sender.try_send(source.clone()).is_ok() {
                        job.sent += 1;
                    }
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                return Err("搜索线程已停止 / Search worker stopped".into());
            }
        }
        Ok(())
    }

    fn publish(
        &mut self,
        app: &mut LiteTextApp,
        ctx: &egui::Context,
        action: Action,
        output: scan::Output,
    ) -> Result<(), String> {
        if !valid(app, &self.docs, self.options.scope) {
            return Err(STALE.into());
        }
        let zh = app.lang == crate::Lang::ZhCn;
        match action {
            Action::Find => self.results = Some(output.results),
            Action::Replace => {
                if self.options.scope == Scope::All {
                    return Err(STALE.into());
                }
                let file = app.active_mut().ok_or(STALE)?;
                check_editable(file)?;
                if file.editor_state.read_only {
                    return Err("只读模式 / Read-only mode".into());
                }
                let previewing = std::mem::take(&mut self.previewing);
                let Some(change) = output.change else {
                    self.status = if zh { "文本无变化" } else { "No change" }.into();
                    return Ok(());
                };
                let count = change.count;
                if !self.docs[0].marked
                    && (!file.editor_state.tools.marks.is_empty()
                        || !file.editor_state.tools.bookmarks.is_empty())
                {
                    return Err(STALE.into());
                }
                if previewing {
                    self.preview = Some(change);
                    ctx.request_repaint();
                    return Ok(());
                }
                apply(file, ctx, change, self.options.scope);
                file.editor_state.focus_requested = true;
                let editor = if file.editor_state.large.active {
                    "large_editor"
                } else {
                    "draft_editor"
                };
                ctx.memory_mut(|m| m.request_focus(egui::Id::new(editor).with(file.editor_key())));
                app.focus_editor = Some(file.id);
                self.reset();
                self.status = if zh {
                    format!("已替换 {count} 处")
                } else {
                    format!("Replaced {count} matches")
                };
            }
            Action::Extract(dest) => {
                let count = output.records;
                if count == 0 {
                    self.status = if zh {
                        "没有可提取的内容"
                    } else {
                        "No records to extract"
                    }
                    .into();
                    return Ok(());
                }
                match dest {
                    Destination::Copy => ctx.copy_text(output.extracted),
                    Destination::Tab => {
                        app.new_document();
                        let file = app.active_mut().unwrap();
                        file.draft_text = Some(output.extracted);
                        file.sync_draft();
                        file.line_ending = file.newline_counts().preferred(file.line_ending);
                        self.reset();
                    }
                    Destination::Export => {
                        let Some(path) = rfd::FileDialog::new()
                            .set_file_name("results.txt")
                            .save_file()
                        else {
                            return Ok(());
                        };
                        export(app, &path, &output.extracted)?;
                    }
                }
                self.status = if zh {
                    format!("已提取 {count} 条")
                } else {
                    format!("Extracted {count} records")
                };
            }
        }
        ctx.request_repaint();
        Ok(())
    }
}

pub(crate) fn export(
    app: &LiteTextApp,
    path: &std::path::Path,
    output: &str,
) -> Result<(), String> {
    let fresh = matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    if app.output_in_use(path, None) {
        return Err("不能覆盖打开的文档 / Cannot overwrite an open document".into());
    }
    let target = crate::linkage::resolved(path);
    if fresh {
        crate::config::publish(&target, output.as_bytes())
    } else {
        crate::recovery::atomic_write(&target, output.as_bytes())
    }
    .map_err(|e| e.to_string())
}

fn apply(file: &mut LoadedFile, ctx: &egui::Context, change: scan::Change, scope: Scope) {
    for (range, len) in change.marks.into_iter().rev() {
        file.editor_state.tools.apply_edit(range, len);
    }
    let marks = std::mem::take(&mut file.editor_state.tools.marks);
    let bookmarks = std::mem::take(&mut file.editor_state.tools.bookmarks);
    if let Some(prepared) = change.prepared {
        if !file.editor_state.large.active {
            file.activate_large(ctx);
        }
        file.editor_state.tools.apply_edit(change.range, 0);
        file.editor_state
            .large
            .commit_prepared(file.draft_text.as_mut().unwrap(), *prepared);
        file.character_count = file.editor_state.large.characters;
        file.bytes = Default::default();
        file.bytes_dirty = true;
        file.editor_state.selection = None;
        file.editor_state.cursor = file.editor_state.large.tool_cursor();
    } else {
        let pos = file
            .editor_state
            .large
            .char_for_byte(file.draft_text.as_deref().unwrap(), change.range.start);
        let cursor = egui::text::CCursorRange::one(egui::text::CCursor::new(pos));
        crate::text_tools::replace_range_with_cursor(
            file,
            ctx,
            change.range,
            change.inserted,
            Some(cursor),
        );
        file.editor_state.cursor = Some(cursor);
    }
    file.editor_state.tools.marks = marks;
    file.editor_state.tools.bookmarks = bookmarks;
    file.editor_state.pending_selection = if scope == Scope::Selection {
        None
    } else {
        file.editor_state
            .cursor
            .map(|c| c.secondary.index..c.primary.index)
    };
}

fn reveal(app: &mut LiteTextApp, doc: &Target, row: &scan::Row) -> Result<(), String> {
    let index = app.files.iter().position(|f| doc.valid(f)).ok_or(STALE)?;
    select_match(app, index, row.characters.clone())
}

pub(crate) fn select_match(
    app: &mut LiteTextApp,
    index: usize,
    characters: Range<usize>,
) -> Result<(), String> {
    let file = &mut app.files[index];
    if crate::multi_edit::active(file) {
        return Err(MULTI.into());
    }
    file.view = ViewMode::Text;
    file.leave_table();
    if !selectable(file) {
        file.markdown_mode = markdown::Mode::Source;
    }
    file.editor_state.folds.expand_all();
    file.editor_state.selection = None;
    file.editor_state.anchor = None;
    file.editor_state.tools.current = None;
    file.editor_state.pending_selection = Some(characters);
    file.editor_state.focus_requested = true;
    app.active_id = Some(file.id);
    app.focus_editor = Some(file.id);
    app.reveal_tab = Some(file.id);
    app.selection = None;
    app.drag_anchor = None;
    app.inspector_popup = None;
    Ok(())
}

impl LiteTextApp {
    pub(crate) fn open_advanced_search(&mut self) {
        let selection = self.active().is_some_and(|file| {
            selectable(file)
                && !crate::multi_edit::active(file)
                && (file.editor_state.selection.is_some()
                    || file
                        .editor_state
                        .cursor
                        .is_some_and(|c| c.primary.index != c.secondary.index))
        });
        if !self.advanced_search.open {
            self.advanced_search.options.scope = if selection {
                Scope::Selection
            } else {
                Scope::Current
            };
            if self.advanced_search.options.group.is_empty() {
                self.advanced_search.options.group = "1".into();
            }
        }
        self.advanced_search.open = true;
        self.advanced_search.focus = true;
    }

    pub(crate) fn advanced_search_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if let Some(id) = ctx.data_mut(|d| d.remove_temp::<u64>(egui::Id::new("preview_search")))
            && let Some(file) = self.active().filter(|f| f.id == id)
        {
            let tools = &file.editor_state.tools;
            let mut state = State {
                open: true,
                options: Options {
                    query: tools.query.clone(),
                    replacement: tools.replacement.clone(),
                    regex: tools.regex,
                    ignore_case: tools.ignore_case,
                    group: "1".into(),
                    ..Default::default()
                },
                ..Default::default()
            };
            if let Err(e) = state.start_preview(self, ctx) {
                state.error = true;
                state.status = e;
            }
            self.advanced_search = state;
        }
        if !self.advanced_search.open || self.shortcuts_blocked() {
            return;
        }
        let mut state = std::mem::take(&mut self.advanced_search);
        let zh = self.lang == crate::Lang::ZhCn;
        let exit = Panel::new(
            egui::Id::new("advanced_search"),
            if zh {
                "高级查找"
            } else {
                "Advanced search"
            },
            Icon::Search,
            [704., 510.],
        )
        .subtitle(if zh {
            "查找与提取  ·  包含未保存的内容"
        } else {
            "Find and extract  ·  Includes unsaved edits"
        })
        .show(ctx, pal, zh, |ui| {
            if let Err(error) = state.ui(self, ui, pal) {
                state.error = true;
                state.status = error;
                ctx.request_repaint();
            }
        });
        if exit.closed {
            if exit.back {
                self.text_processing
                    .return_to(crate::text_processing::Page::Search);
            }
            state.open = false;
            state.reset();
        } else if let Err(error) = state.poll(self, ctx) {
            state.error = true;
            state.status = error;
            ctx.request_repaint();
        }
        self.advanced_search = state;
    }
}

impl State {
    fn ui(
        &mut self,
        app: &mut LiteTextApp,
        ui: &mut egui::Ui,
        pal: &Palette,
    ) -> Result<(), String> {
        let zh = app.lang == crate::Lang::ZhCn;
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let busy = self.job.is_some();
        let mut action = None;
        let mut preview = false;
        let mut changed = false;
        if let Some(change) = &self.preview {
            let count = change.count;
            let shown = change.preview.len();
            tool_ui::emphasis(
                ui,
                if zh {
                    format!("替换预览 · 共 {count} 处，显示前 {shown} 处")
                } else {
                    format!("Preview · showing {shown} of {count} matches")
                },
            );
            let scope = if self.options.scope == Scope::Selection {
                t("选区", "Selection")
            } else {
                t("全文", "Whole document")
            };
            ui.label(format!("{} · {scope}", self.docs[0].title));
            let mut confirm = false;
            let mut cancel = false;
            ui.horizontal(|ui| {
                let ready = app.active().is_some_and(|file| {
                    !file.editor_state.read_only && check_editable(file).is_ok()
                });
                confirm =
                    tool_ui::primary(ui, pal, ready, t("确认全部替换", "Apply all")).clicked();
                cancel = ui.button(t("取消", "Cancel")).clicked();
            });
            egui::ScrollArea::vertical()
                .id_salt("replace_preview")
                .show(ui, |ui| {
                    for (line, from, to) in &change.preview {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(format!("{line}:"));
                            ui.colored_label(pal.danger, format!("「{from}」"));
                            ui.label("→");
                            ui.colored_label(pal.accent, format!("「{to}」"));
                        });
                    }
                });
            if confirm {
                let output = scan::Output {
                    change: self.preview.take(),
                    ..Default::default()
                };
                self.publish(app, ui.ctx(), Action::Replace, output)?;
            } else if cancel {
                self.preview = None;
            }
            return Ok(());
        }
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(item) = crate::search_history::menu(ui, zh, true) {
                    self.options.query = item.query;
                    self.options.regex = item.regex;
                    self.options.ignore_case = item.ignore_case;
                    self.options.word = item.word;
                    if let Some(value) = item.replacement {
                        self.options.replacement = value;
                    }
                    changed = true;
                }
                for (scope, label) in [
                    (Scope::Current, t("当前文档", "Current tab")),
                    (Scope::Selection, t("选区", "Selection")),
                    (Scope::All, t("所有文本标签", "All text tabs")),
                ] {
                    changed |= ui
                        .selectable_value(&mut self.options.scope, scope, label)
                        .changed();
                }
            });
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 126.).max(62.);
                let input = ui.add(
                    tool_ui::field(&mut self.options.query)
                        .hint_text(t("查找内容", "Find text"))
                        .desired_width(width),
                );
                if std::mem::take(&mut self.focus) {
                    input.request_focus();
                }
                changed |= input.changed();
                if tool_ui::primary(ui, pal, true, t("查找全部", "Find all")).clicked()
                    || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    action = Some(Action::Find);
                }
            });
            ui.horizontal_wrapped(|ui| {
                changed |= tool_ui::check(ui, pal, &mut self.options.word, t("全词", "Whole word"))
                    .changed();
                changed |= tool_ui::check(
                    ui,
                    pal,
                    &mut self.options.ignore_case,
                    t("忽略大小写", "Ignore case"),
                )
                .changed();
                changed |=
                    tool_ui::check(ui, pal, &mut self.options.regex, t("正则表达式", "Regex"))
                        .changed();
                if !self.options.regex && self.options.extract == Extract::Capture {
                    self.options.extract = Extract::Matching;
                }
            });
            if changed {
                self.reset();
            }
            let ready = self.results.as_ref().is_some_and(|r| r.count > 0)
                && app.active().is_some_and(|file| {
                    !file.editor_state.read_only && check_editable(file).is_ok()
                });
            if self.options.scope != Scope::All {
                ui.horizontal(|ui| {
                    let hint = if self.options.regex {
                        t(
                            "替换为  ·  $1, ${name}, $$",
                            "Replace with  ·  $1, ${name}, $$",
                        )
                    } else {
                        t("替换为", "Replace with")
                    };
                    ui.add(
                        tool_ui::field(&mut self.options.replacement)
                            .desired_width((ui.available_width() - 126.).max(62.))
                            .hint_text(hint),
                    );
                    if ui
                        .add_enabled(ready, egui::Button::new(t("预览替换…", "Preview…")))
                        .clicked()
                    {
                        preview = true;
                    }
                });
            }
            if self.options.scope == Scope::Selection {
                ui.weak(t(
                    "按「查找全部」时的选区处理；更换选区后请重新查找。",
                    "Uses the selection at Find all. Search again after reselecting.",
                ));
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                tool_ui::emphasis(ui, t("提取", "Extract"));
                ui.selectable_value(
                    &mut self.options.extract,
                    Extract::Matching,
                    t("命中行", "Matching lines"),
                );
                ui.selectable_value(
                    &mut self.options.extract,
                    Extract::Other,
                    t("未命中行", "Non-matching lines"),
                );
                if self.options.regex {
                    ui.selectable_value(
                        &mut self.options.extract,
                        Extract::Capture,
                        t("捕获组", "Capture group"),
                    );
                    if self.options.extract == Extract::Capture {
                        ui.add(tool_ui::field(&mut self.options.group).desired_width(55.));
                        ui.weak(t(
                            "组号或名称，0 为完整匹配",
                            "Number or name; 0 = full match",
                        ));
                    }
                }
            });
            ui.add_enabled_ui(self.results.is_some(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (dest, label) in [
                        (Destination::Copy, t("复制", "Copy")),
                        (Destination::Export, t("导出…", "Export…")),
                        (Destination::Tab, t("提取到新标签", "Extract to new tab")),
                    ] {
                        if ui.button(label).clicked() {
                            action = Some(Action::Extract(dest));
                        }
                    }
                });
            });
        });
        if preview {
            self.start_preview(app, ui.ctx())?;
        } else if let Some(action) = action {
            self.start(app, ui.ctx(), action)?;
        }
        if let Some(job) = &self.job {
            let sent = job.sent;
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!(
                    "{}  {sent} / {}",
                    t("正在处理", "Processing"),
                    self.docs.len()
                ));
                if ui.button(t("取消", "Cancel")).clicked() {
                    self.job = None;
                    self.status = t("已取消", "Canceled").into();
                }
            });
        }
        if !self.status.is_empty() {
            ui.colored_label(
                tool_ui::ink(
                    pal.bg_panel,
                    if self.error { pal.danger } else { pal.accent },
                ),
                &self.status,
            );
        }
        let Some(results) = &self.results else {
            if self.job.is_none() && self.status.is_empty() {
                tool_ui::empty(
                    ui,
                    pal,
                    Icon::Search,
                    t("输入关键词，按回车查找", "Enter a query and press Return"),
                );
            }
            return Ok(());
        };
        ui.separator();
        let (n, tabs) = (results.count, results.tabs);
        ui.label(if zh {
            format!("{tabs} 个标签中共 {n} 处匹配 · 双击定位")
        } else {
            format!("{n} matches in {tabs} tabs · Double-click to jump")
        });
        if n > results.rows.len() {
            ui.weak(t(
                "仅预览前 20,000 处；提取和替换处理全部匹配。",
                "First 20,000 shown; extraction and replacement use all matches.",
            ));
        }
        let mut jump = None;
        let height = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&egui::TextStyle::Body));
        ui.spacing_mut().item_spacing.y = 1.;
        egui::ScrollArea::vertical()
            .id_salt("matches")
            .auto_shrink([false, false])
            .show_rows(ui, height, results.rows.len(), |ui, rows| {
                for i in rows {
                    let row = &results.rows[i];
                    let title = &self.docs[row.tab].title;
                    let response = search_row(ui, pal, height, title, row).on_hover_text(format!(
                        "{title}   {}:{}    {}",
                        row.line, row.column, row.preview
                    ));
                    if response.double_clicked() && self.job.is_none() {
                        jump = Some(row);
                    }
                }
            });
        if let Some(row) = jump {
            reveal(app, &self.docs[row.tab], row)?;
            ui.ctx().request_repaint();
        }
        Ok(())
    }
}

/// Keep file names and coordinates aligned, even for long paths and Unicode.
fn search_row(
    ui: &mut egui::Ui,
    pal: &Palette,
    height: f32,
    title: &str,
    row: &scan::Row,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    if r.hovered() || r.has_focus() {
        ui.painter()
            .rect_filled(rect, 6, crate::opaque_tint(pal.bg_panel, pal.accent, 0.1));
    }
    let file_width = (rect.width() * 0.3).min(240.);
    let coords = format!("{}:{}", row.line, row.column);
    let coord_width = (coords.len() as f32 * 7.5 + 14.)
        .max(58.)
        .min(rect.width() * 0.3);
    for (offset, width, text, ink, font) in [
        (
            0.,
            file_width,
            title,
            tool_ui::muted(pal),
            egui::TextStyle::Small.resolve(ui.style()),
        ),
        (
            file_width,
            coord_width,
            coords.as_str(),
            tool_ui::ink(pal.bg_panel, pal.accent),
            egui::FontId::monospace(13.),
        ),
        (
            file_width + coord_width,
            rect.width() - file_width - coord_width,
            row.preview.as_str(),
            tool_ui::ink(pal.bg_panel, pal.text_main),
            egui::FontId::monospace(13.),
        ),
    ] {
        let cell =
            egui::Rect::from_min_size(rect.min + egui::vec2(offset, 0.), egui::vec2(width, height));
        ui.painter_at(cell.shrink2(egui::vec2(4., 0.))).text(
            cell.left_center() + egui::vec2(5., 0.),
            egui::Align2::LEFT_CENTER,
            text,
            font,
            ink,
        );
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
