//! Snapshot analysis, CSV/TSV workspace editing and independent disk tailing.
use crate::{Lang, LiteTextApp, LoadedFile, Palette, egui, recovery::Encoding};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
mod cells;
mod columns;
mod highlights;
mod scan;
mod tail;
#[cfg(test)]
mod tests;
mod timestamp;
mod view;
mod workspace;
pub(crate) use workspace::TableView;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    #[default]
    Logs,
    Tail,
    Json,
    JsonLines,
    Csv,
    Bookmarks,
    Time,
}
use Tool::*;
pub(crate) const TOOLS: [Tool; 7] = [Logs, Tail, Json, JsonLines, Csv, Bookmarks, Time];

impl Tool {
    pub(crate) fn icon(self) -> crate::tool_ui::Icon {
        use crate::tool_ui::Icon;
        match self {
            Logs => Icon::Log,
            Tail => Icon::Pulse,
            Json | JsonLines => Icon::Json,
            Csv => Icon::Table,
            Bookmarks => Icon::Bookmark,
            Time => Icon::Time,
        }
    }

    pub fn label(self, zh: bool) -> &'static str {
        let (cn, en) = match self {
            Logs => ("日志筛选", "Filter logs"),
            Tail => ("实时追踪日志", "Follow log file"),
            Json => ("JSONPath 查询", "JSONPath query"),
            JsonLines => ("JSONL 逐行提取", "JSONL extraction"),
            Csv => ("CSV / TSV 表格", "CSV / TSV table"),
            Bookmarks => ("书签列表", "Bookmark list"),
            Time => ("时间戳转换", "Convert timestamp"),
        };
        if zh { cn } else { en }
    }
    pub fn available(self, file: Option<&LoadedFile>) -> bool {
        self == Time
            || file.is_some_and(|f| {
                !f.is_binary
                    && f.view == crate::ViewMode::Text
                    && f.draft_text.is_some()
                    && match self {
                        Tail => {
                            !f.path.as_os_str().is_empty()
                                && matches!(f.saved_encoding, Encoding::Utf8 | Encoding::Utf8Bom)
                        }
                        Bookmarks => crate::multi_edit::available(f),
                        _ => true,
                    }
            })
    }
}

#[derive(Clone, PartialEq)]
struct Options {
    tool: Tool,
    include: String,
    exclude: String,
    ignore_case: bool,
    regex: bool,
    levels: [bool; 5],
    paths: String,
    array_rows: bool,
    delimiter: Option<u8>,
    header: bool,
    column: Option<usize>,
    filters: std::collections::BTreeMap<usize, String>,
    sort: Option<(usize, bool)>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            tool: Logs,
            include: String::new(),
            exclude: String::new(),
            ignore_case: true,
            regex: false,
            levels: [true; 5],
            paths: "$".into(),
            array_rows: false,
            delimiter: None,
            header: true,
            column: None,
            filters: Default::default(),
            sort: None,
        }
    }
}

enum Message {
    Done(scan::Table),
    Append(tail::Delta),
    Retry(String),
    Failed(String),
}
struct Job {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Message>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

enum Input {
    Text(String),
    File(PathBuf),
}
impl Job {
    fn start(
        ctx: egui::Context,
        input: Input,
        opt: Options,
        bookmarks: BTreeSet<usize>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel(2);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        std::thread::Builder::new()
            .name("data-reader".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let send = |msg| {
                    if cancel.load(Ordering::Acquire) || tx.send(msg).is_err() {
                        return false;
                    }
                    ctx.request_repaint();
                    true
                };
                match input {
                    Input::Text(text) => {
                        send(match scan::scan(&text, &opt, &bookmarks, &cancel) {
                            Ok(t) => Message::Done(t),
                            Err(e) => Message::Failed(e),
                        });
                    }
                    Input::File(path) => {
                        let filter = match scan::Filter::new(&opt) {
                            Ok(f) => f,
                            Err(e) => {
                                send(Message::Failed(e));
                                return;
                            }
                        };
                        let mut reader = tail::Tail::default();
                        let mut retry = false;
                        while !cancel.load(Ordering::Acquire) {
                            match reader.read(&path, &filter) {
                                Ok(Some(delta)) => {
                                    let more = delta.more;
                                    if !send(Message::Append(delta)) {
                                        break;
                                    }
                                    retry = false;
                                    if more {
                                        continue;
                                    }
                                }
                                Ok(None) => {
                                    if retry {
                                        send(Message::Retry(String::new()));
                                        retry = false;
                                    }
                                }
                                Err(e) => {
                                    if !retry && !send(Message::Retry(e.to_string())) {
                                        break;
                                    }
                                    retry = true;
                                }
                            }
                            std::thread::sleep(Duration::from_millis(400));
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { stop, rx })
    }
}

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    opt: Options,
    applied: Option<Options>,
    source: u64,
    revision: (u64, u64),
    path: PathBuf,
    bookmarks: BTreeSet<usize>,
    job: Option<Job>,
    table: scan::Table,
    live: tail::Live,
    follow: bool,
    error: String,
    selected: Option<usize>,
    selected_cell: usize,
    grid_ui: cells::Grid,
    columns: columns::Columns,
    column: Option<usize>,
    time: timestamp::State,
    scroll: Option<f32>,
    errors_only: bool,
    highlights: highlights::Highlights,
    export_status: String,
    #[cfg(test)]
    export_target: Option<PathBuf>,
}

enum Output {
    Tab(String),
    Export,
}

impl State {
    fn extract_results(&self) -> Result<String, String> {
        if self.columns.selected.is_empty() {
            self.table.extract(self.column)
        } else {
            self.table
                .extract_columns(&self.columns.selected.iter().copied().collect::<Vec<_>>())
        }
    }

    fn export_results(&mut self, app: &LiteTextApp) -> Result<Option<PathBuf>, String> {
        #[cfg(not(test))]
        let target = rfd::FileDialog::new()
            .set_file_name(if self.table.headers.is_empty() {
                "results.txt"
            } else {
                "results.tsv"
            })
            .save_file();
        #[cfg(test)]
        let target = self.export_target.take();
        let Some(path) = target else { return Ok(None) };
        let text = self.extract_results()?;
        crate::advanced_search::export(app, &path, &text)?;
        Ok(Some(path))
    }

    pub(crate) fn following(&self, id: u64) -> bool {
        self.open && self.source == id && self.opt.tool == Tail && self.job.is_some()
    }
    fn valid(&self, file: &LoadedFile) -> bool {
        self.source == file.id
            && self.opt.tool.available(Some(file))
            && if self.opt.tool == Tail {
                file.path == self.path
            } else {
                self.revision == (file.content_revision, file.editor_state.large.revision)
                    && (self.opt.tool != Bookmarks
                        || self.bookmarks == file.editor_state.tools.bookmarks)
            }
    }
    fn start(&mut self, file: &LoadedFile, ctx: &egui::Context) {
        if !self.valid(file)
            || self.applied.as_ref().is_some_and(|old| {
                old.delimiter != self.opt.delimiter || old.header != self.opt.header
            })
        {
            self.columns = Default::default();
        }
        self.job = None;
        self.error.clear();
        self.export_status.clear();
        self.table = Default::default();
        self.live = Default::default();
        self.follow = true;
        self.selected = None;
        self.grid_ui = Default::default();
        self.scroll = Some(0.0);
        self.errors_only = false;
        self.source = file.id;
        self.revision = (file.content_revision, file.editor_state.large.revision);
        self.path = file.path.clone();
        self.applied = Some(self.opt.clone());
        if self.opt.tool == Bookmarks {
            self.bookmarks = file.editor_state.tools.bookmarks.clone();
        }
        let input = if self.opt.tool == Tail {
            Input::File(self.path.clone())
        } else {
            let Some(text) = &file.draft_text else { return };
            if text.len() > scan::LIMIT {
                self.error = "分析上限 64 MiB / Analysis limit: 64 MiB".into();
                return;
            }
            Input::Text(text.clone())
        };
        match Job::start(ctx.clone(), input, self.opt.clone(), self.bookmarks.clone()) {
            Ok(job) => self.job = Some(job),
            Err(e) => self.error = e,
        }
        ctx.request_repaint();
    }
    fn poll(&mut self) {
        for _ in 0..3 {
            let Some(job) = &self.job else { return };
            match job.rx.try_recv() {
                Ok(Message::Done(table)) => {
                    self.table = table;
                    self.job = None;
                    self.column = self.column.filter(|&c| c < self.table.headers.len());
                }
                Ok(Message::Append(delta)) => {
                    self.error.clear();
                    let previous = if delta.reset { 0 } else { self.live.removed };
                    if delta.reset {
                        self.selected = None;
                        self.scroll = Some(0.0);
                    }
                    self.live.append(&mut self.table, delta);
                    self.selected = self
                        .selected
                        .and_then(|s| s.checked_sub(self.live.removed - previous))
                        .filter(|&s| s < self.table.rows.len());
                }
                Ok(Message::Retry(error)) => self.error = error,
                Ok(Message::Failed(error)) => {
                    self.error = error;
                    self.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.error = "读取中止 / Reader stopped".into();
                    self.job = None;
                }
            }
        }
    }
}

impl LiteTextApp {
    pub(crate) fn open_data(&mut self, ctx: &egui::Context, tool: Tool) {
        if self.shortcuts_blocked()
            || !tool.available(self.active())
            || (tool == Tail && self.active_id.is_some_and(|id| self.reload_in_progress(id)))
        {
            return;
        }
        if tool == Csv
            && self
                .active()
                .is_some_and(|file| file.table_format().is_some())
        {
            self.set_table_view(ctx, true);
            return;
        }
        let mut s = State {
            open: true,
            opt: Options {
                tool,
                ..Default::default()
            },
            ..Default::default()
        };
        if tool == Time {
            s.time.seed(self.active());
        } else if let Some(file) = self.active() {
            s.source = file.id;
            if tool == Csv && file.name.to_ascii_lowercase().ends_with(".tsv") {
                s.opt.delimiter = Some(b'\t');
            }
            if !matches!(tool, Json | JsonLines) {
                s.start(file, ctx);
            }
        }
        self.data_tools = s;
        ctx.request_repaint();
    }

    pub(crate) fn data_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.data_tools.open {
            return;
        }
        let tool = self.data_tools.opt.tool;
        let source = self.files.iter().find(|f| f.id == self.data_tools.source);
        if tool != Time
            && (source.is_none()
                || tool == Tail && !source.is_some_and(|f| self.data_tools.valid(f)))
        {
            self.data_tools = State::default();
            return;
        }
        if self.shortcuts_blocked() {
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let mut state = std::mem::take(&mut self.data_tools);
        state.poll();
        let mut output = None;
        let mut line = None;
        let size = match tool {
            Time => [490., 390.],
            Bookmarks => [680., 450.],
            _ => [820., 550.],
        };
        let subtitle = match (tool, zh) {
            (Time, true) => "Unix 时间戳  ·  本地时间  /  UTC".to_owned(),
            (Time, false) => "Unix time  ·  Local time  /  UTC".to_owned(),
            (_, _) => {
                let kind = match (tool, zh) {
                    (Tail, true) => "磁盘只读  ·  相对行号",
                    (Tail, false) => "Disk  ·  Relative line numbers",
                    (_, true) => "工作副本  ·  只读快照",
                    (_, false) => "Working copy  ·  Read-only snapshot",
                };
                format!("{}  ·  {kind}", source.map_or("", |f| f.name.as_str()))
            }
        };
        let exit = crate::tool_ui::Panel::new(
            egui::Id::new(("data_window", tool as u8)),
            tool.label(zh),
            tool.icon(),
            size,
        )
        .subtitle(&subtitle)
        .show(ctx, pal, zh, |ui| {
            if tool == Time {
                state.time.show(ui, pal, zh);
            } else if let Some(file) = source {
                state.show(ui, pal, zh, file, &mut line, &mut output);
            }
        });
        if exit.closed {
            if exit.back {
                use crate::text_processing::Page;
                self.text_processing.return_to(match tool {
                    Json | JsonLines => Page::Json,
                    Bookmarks => Page::Selection,
                    Logs | Tail | Csv | Time => Page::Data,
                });
            }
            return;
        }
        if self.finish_data(ctx, &mut state, line, output) {
            self.data_tools = state;
        }
    }

    /// Use the same source validation, navigation and export protections in
    /// the detached viewer and the in-tab table. False means a new tab opened.
    fn finish_data(
        &mut self,
        ctx: &egui::Context,
        state: &mut State,
        line: Option<usize>,
        output: Option<Output>,
    ) -> bool {
        let zh = self.lang == Lang::ZhCn;
        if let Some(n) = line
            && let Some(file) = self.files.iter_mut().find(|f| state.valid(f))
        {
            crate::text_tools::reveal_line(file, ctx, n);
            file.editor_state.multi = Default::default();
            file.editor_state.block = None;
            file.editor_state.block_carets.clear();
            file.editor_state.caret_active = false;
            self.active_id = Some(file.id);
            self.selection = None;
            self.drag_anchor = None;
            self.reveal_tab = self.active_id;
            self.focus_editor = self.active_id;
        }
        match output {
            Some(Output::Tab(text)) => {
                self.new_document();
                let file = self.active_mut().unwrap();
                file.draft_text = Some(text);
                file.sync_draft();
                file.line_ending = file.newline_counts().preferred(file.line_ending);
                self.focus_editor = self.active_id;
                ctx.request_repaint();
                return false;
            }
            Some(Output::Export) => {
                state.export_status = match state.export_results(self) {
                    Ok(None) => String::new(),
                    Ok(Some(path)) => format!(
                        "{} {}",
                        if zh { "已导出至" } else { "Exported to" },
                        path.display()
                    ),
                    Err(e) => format!("{}: {e}", if zh { "导出失败" } else { "Export failed" }),
                };
                ctx.request_repaint();
            }
            None => {}
        }
        true
    }
}
