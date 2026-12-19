//! Read-only disk search. Share the text scanner and editor selection semantics
//! with advanced search, but never replace or reload a working copy.
use super::{Action, Options, Target, scan, select_match};
use crate::tool_ui::{self, Icon, Panel};
use crate::{Lang, LiteTextApp, Palette, egui, linkage::ReadStamp, recovery::Encoding};
use regex::{RegexSet, RegexSetBuilder};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};
use walkdir::WalkDir;

#[cfg(test)]
mod tests;

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const CHANGED: &str = "文件已变更，请重新搜索 / File changed; search again";
const DIFFERENT: &str =
    "打开的工作副本与搜索结果不同，请使用高级查找 / Working copy differs; use Advanced search";

#[derive(Clone)]
struct Request {
    folder: String,
    include: String,
    exclude: String,
    recursive: bool,
    hidden: bool,
    search: Options,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            folder: String::new(),
            include: String::new(),
            exclude: ".git, node_modules, target".into(),
            recursive: true,
            hidden: false,
            search: Options::default(),
        }
    }
}

// Patterns without a slash match a basename anywhere in the tree. A slash
// anchors the pattern at the chosen root. All other punctuation is literal.
fn patterns(input: &str) -> Result<RegexSet, String> {
    let rules = input
        .split([',', ';', '，'])
        .map(|s| s.trim().trim_end_matches(['/', '\\']))
        .filter(|s| !s.is_empty())
        .map(|s| {
            let s = s.replace('\\', "/");
            let mut pattern = if s.contains('/') {
                String::from(r"\A")
            } else {
                String::from(r"(?:\A|/)")
            };
            let mut chars = s.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '*' if chars.next_if_eq(&'*').is_some() => {
                        pattern.push_str(if chars.next_if_eq(&'/').is_some() {
                            "(?:.*/)?"
                        } else {
                            ".*"
                        });
                    }
                    '*' => pattern.push_str("[^/]*"),
                    '?' => pattern.push_str("[^/]"),
                    _ => pattern.push_str(&regex::escape(&c.to_string())),
                }
            }
            pattern.push_str(r"\z");
            pattern
        });
    RegexSetBuilder::new(rules)
        .case_insensitive(true)
        .dot_matches_new_line(true)
        .build()
        .map_err(|e| e.to_string())
}

#[derive(Default)]
struct Progress {
    canceled: Arc<AtomicBool>,
    scanned: AtomicUsize,
    matches: AtomicUsize,
}

struct Source {
    path: PathBuf,
    display: String,
    stamp: ReadStamp,
    fingerprint: u64,
}

#[derive(Default)]
struct Report {
    sources: Vec<Source>,
    hits: scan::Results,
    scanned: usize,
    unreadable: usize,
    oversized: usize,
    non_text: usize,
}

fn read_text(
    path: &Path,
    report: &mut Report,
    stop: &AtomicBool,
) -> io::Result<Option<(String, ReadStamp)>> {
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_BYTES {
        report.oversized += 1;
        return Ok(None);
    }
    let stamp = ReadStamp::file(&file)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let mut block = [0; 32 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > MAX_BYTES as usize {
            report.oversized += 1;
            return Ok(None);
        }
        let sampling = bytes.len() < crate::BINARY_SAMPLE_SIZE;
        bytes.extend_from_slice(&block[..n]);
        if sampling && crate::detect_binary(&bytes) {
            report.non_text += 1;
            return Ok(None);
        }
    }
    if bytes.len() as u64 != meta.len()
        || ReadStamp::file(&file)? != stamp
        || ReadStamp::path(path)? != stamp
    {
        return Err(crate::linkage::changed_during_load());
    }
    // Reuse the read buffer for plain UTF-8. BOMs must decode exactly as the
    // editor does or the saved character positions would be off when opening.
    let text = match bytes.as_slice() {
        [0xff, 0xfe, ..] | [0xfe, 0xff, ..] | [0xef, 0xbb, 0xbf, ..] => {
            let (encoding, text) = Encoding::decode(&bytes);
            (encoding != Encoding::Lossy).then_some(text)
        }
        _ => String::from_utf8(bytes).ok(),
    };
    match text {
        Some(text) if !text.contains('\0') => Ok(Some((text, stamp))),
        _ => {
            report.non_text += 1;
            Ok(None)
        }
    }
}

fn search(req: Request, progress: &Progress) -> Result<Report, String> {
    let stop = &progress.canceled;
    let mut scanner = scan::Scan::new(req.search, Action::Find, stop.clone())?;
    let root = Path::new(&req.folder);
    if !root.is_dir() {
        return Err("请选择有效文件夹 / Choose a valid directory".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let include = patterns(&req.include)?;
    let exclude = patterns(&req.exclude)?;
    let mut report = Report::default();
    let mut entries = WalkDir::new(&root)
        .follow_links(false)
        .min_depth(1)
        .max_depth(if req.recursive { usize::MAX } else { 1 })
        .into_iter();
    while let Some(entry) = entries.next() {
        if stop.load(Ordering::Relaxed) {
            return Err("已取消 / Canceled".into());
        }
        let Ok(entry) = entry else {
            report.unreadable += 1;
            continue;
        };
        let path = entry.path();
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        if (!req.hidden && entry.file_name().to_string_lossy().starts_with('.'))
            || exclude.is_match(&relative)
        {
            if entry.file_type().is_dir() && req.recursive {
                entries.skip_current_dir();
            }
            continue;
        }
        if !entry.file_type().is_file() || (!include.is_empty() && !include.is_match(&relative)) {
            continue;
        }
        let (text, stamp) = match read_text(path, &mut report, stop) {
            Ok(Some(data)) => data,
            Ok(None) => continue,
            Err(_) => {
                report.unreadable += 1;
                continue;
            }
        };
        let index = report.sources.len();
        let before = scanner.output.results.rows.len();
        let target = Target {
            range: 0..text.len(),
            ..Default::default()
        };
        scanner.document(index, &target, &text, Action::Find)?;
        if scanner.output.results.rows.len() > before {
            report.sources.push(Source {
                path: path.to_owned(),
                display: relative,
                stamp,
                fingerprint: crate::changes::fingerprint(&text),
            });
        }
        report.scanned += 1;
        progress.scanned.store(report.scanned, Ordering::Relaxed);
        progress
            .matches
            .store(scanner.output.results.count, Ordering::Relaxed);
    }
    report.hits = scanner.output.results;
    Ok(report)
}

struct Worker {
    progress: Arc<Progress>,
    rx: mpsc::Receiver<Result<Report, String>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.progress.canceled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    focus: bool,
    request: Request,
    worker: Option<Worker>,
    report: Option<Report>,
    pending_row: Option<usize>,
    message: String,
    reset_scroll: bool,
}

impl State {
    fn reset(&mut self) {
        self.worker = None;
        self.report = None;
        self.pending_row = None;
        self.message.clear();
        self.reset_scroll = true;
    }

    fn start(&mut self, ctx: &egui::Context) {
        self.reset();
        let request = self.request.clone();
        let q = &request.search;
        crate::search_history::remember(ctx, &q.query, None, q.regex, q.ignore_case, q.word);
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        match std::thread::Builder::new()
            .name("folder-search".into())
            .spawn(move || {
                let _ = tx.send(search(request, &shared));
                wake.request_repaint();
            }) {
            Ok(_) => self.worker = Some(Worker { progress, rx }),
            Err(e) => self.message = e.to_string(),
        }
        ctx.request_repaint();
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.worker else {
            return;
        };
        match job.rx.try_recv() {
            Ok(Ok(report)) => self.report = Some(report),
            Ok(Err(error)) => self.message = error,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.message = "搜索中止 / Search interrupted".into()
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
        }
        self.worker = None;
    }

    // Dispatch exactly once. A canceled read, a changed file or switching tabs
    // while the asynchronous open is running must not move another caret.
    fn jump(&mut self, app: &mut LiteTextApp, n: usize, after_open: bool) -> Result<(), String> {
        let report = self.report.as_ref().ok_or(CHANGED)?;
        let row = report.hits.rows.get(n).ok_or(CHANGED)?;
        let source = &report.sources[row.tab];
        if !source.path.symlink_metadata().is_ok_and(|m| m.is_file())
            || ReadStamp::path(&source.path).ok().as_ref() != Some(&source.stamp)
        {
            return Err(CHANGED.into());
        }
        let index = app.files.iter().position(|f| {
            f.path == source.path || f.scratch_path.as_deref() == Some(source.path.as_path())
        });
        if let Some(index) = index {
            let file = &app.files[index];
            if after_open && app.active_id != Some(file.id) {
                return Ok(());
            }
            if file.is_binary
                || file.editor_state.composing
                || file
                    .draft_text
                    .as_deref()
                    .is_none_or(|text| crate::changes::fingerprint(text) != source.fingerprint)
            {
                return Err(DIFFERENT.into());
            }
            select_match(app, index, row.characters.clone())?;
        } else if !after_open && !app.opening_files() {
            app.queue_open(vec![source.path.clone()]);
            self.pending_row = Some(n);
        } else if !after_open {
            return Err("请等待文件打开完成 / Wait for the current open to finish".into());
        }
        Ok(())
    }
}

impl LiteTextApp {
    pub(crate) fn open_folder_search(&mut self) {
        if self.shortcuts_blocked() {
            return;
        }
        if !self.folder_search.open
            && let Some(file) = self.active()
        {
            let folder = file.path.parent().map(|p| p.to_string_lossy().into_owned());
            let selection = if crate::multi_edit::available(file)
                && !crate::multi_edit::active(file)
                && let Some(text) = file.draft_text.as_deref()
                && file
                    .editor_state
                    .cursor
                    .is_some_and(|c| c.primary.index != c.secondary.index)
            {
                let range = crate::line_commands::selected_bytes(file, text);
                text.get(range)
                    .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.contains(['\n', '\r']))
                    .map(str::to_owned)
            } else {
                None
            };
            let request = &mut self.folder_search.request;
            if request.folder.is_empty()
                && let Some(path) = folder
            {
                request.folder = path;
            }
            if let Some(query) = selection {
                request.search.query = query;
                request.search.regex = false;
            }
        }
        self.folder_search.open = true;
        self.folder_search.focus = true;
    }

    pub(crate) fn folder_search_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.folder_search.open || self.shortcuts_blocked() {
            return;
        }
        let mut state = std::mem::take(&mut self.folder_search);
        state.poll(ctx);
        let zh = self.lang == Lang::ZhCn;
        let mut jump = None;
        let exit = Panel::new(
            egui::Id::new("folder_search"),
            if zh {
                "文件夹搜索"
            } else {
                "Find in folder"
            },
            Icon::Folder,
            [750., 500.],
        )
        .subtitle(if zh {
            "搜索磁盘文件  ·  单文件上限 32 MiB"
        } else {
            "Files on disk  ·  Up to 32 MiB per file"
        })
        .show(ctx, pal, zh, |ui| {
            jump = state.ui(ui, pal, zh);
        });
        if exit.closed {
            if exit.back {
                self.text_processing
                    .return_to(crate::text_processing::Page::Search);
            }
            state.reset();
            state.open = false;
        } else if let Some(n) = jump {
            state.message.clear();
            if let Err(msg) = state.jump(self, n, false) {
                state.message = msg;
            }
            ctx.request_repaint();
        } else if !self.opening_files()
            && let Some(n) = state.pending_row.take()
        {
            if let Err(msg) = state.jump(self, n, true) {
                state.message = msg;
            }
            ctx.request_repaint();
        }
        self.folder_search = state;
    }
}

impl State {
    fn ui(&mut self, ui: &mut egui::Ui, pal: &Palette, zh: bool) -> Option<usize> {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let mut changed = false;
        let mut run = false;
        let busy = self.worker.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            let req = &mut self.request;
            ui.horizontal(|ui| {
                if ui.button(t("选择文件夹…", "Choose folder…")).clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    req.folder = folder.to_string_lossy().into_owned();
                    changed = true;
                }
                changed |= ui
                    .add(tool_ui::field(&mut req.folder).hint_text(t("目录路径", "Directory path")))
                    .changed();
            });
            ui.horizontal(|ui| {
                if let Some(entry) = crate::search_history::menu(ui, zh, true) {
                    req.search.query = entry.query;
                    req.search.regex = entry.regex;
                    req.search.word = entry.word;
                    req.search.ignore_case = entry.ignore_case;
                    changed = true;
                }
                let input = ui.add(
                    tool_ui::field(&mut req.search.query)
                        .hint_text(t("查找内容", "Search text"))
                        .desired_width((ui.available_width() - 102.).max(70.)),
                );
                if std::mem::take(&mut self.focus) {
                    input.request_focus();
                }
                changed |= input.changed();
                run = tool_ui::primary(ui, pal, true, t("搜索", "Search")).clicked()
                    || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            ui.columns(2, |cols| {
                tool_ui::hint(&mut cols[0], pal, t("包含文件", "Include files"));
                changed |= cols[0]
                    .add(tool_ui::field(&mut req.include).hint_text("*.log, *.txt, *.jsonl"))
                    .changed();
                tool_ui::hint(
                    &mut cols[1],
                    pal,
                    t("排除文件或目录", "Exclude files or folders"),
                );
                changed |= cols[1].add(tool_ui::field(&mut req.exclude)).changed();
            });
            ui.horizontal_wrapped(|ui| {
                changed |= tool_ui::check(ui, pal, &mut req.recursive, t("子目录", "Subfolders"))
                    .changed();
                changed |= tool_ui::check(
                    ui,
                    pal,
                    &mut req.hidden,
                    t("点开头的文件和目录", "Dotfiles and folders"),
                )
                .changed();
                changed |= tool_ui::check(
                    ui,
                    pal,
                    &mut req.search.ignore_case,
                    t("忽略大小写", "Ignore case"),
                )
                .changed();
                changed |= tool_ui::check(ui, pal, &mut req.search.word, t("全词", "Whole word"))
                    .changed();
                changed |=
                    tool_ui::check(ui, pal, &mut req.search.regex, t("正则", "Regex")).changed();
            });
        });
        if changed {
            self.reset();
        }
        if run && !busy {
            self.start(ui.ctx());
        }
        tool_ui::hint(
            ui,
            pal,
            t(
                "包含留空查全部，多个文件名模式用逗号分隔。",
                "Separate patterns with commas. Leave Include blank for all files.",
            ),
        );
        if let Some(worker) = &self.worker {
            let files = worker.progress.scanned.load(Ordering::Relaxed);
            let hits = worker.progress.matches.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if zh {
                    format!("已查 {files} 个文件 · {hits} 处匹配")
                } else {
                    format!("{files} files scanned · {hits} matches")
                });
                if ui.button(t("取消", "Cancel")).clicked() {
                    self.reset();
                    self.message = t("已取消", "Canceled").into();
                }
            });
        }
        if !self.message.is_empty() {
            ui.colored_label(
                tool_ui::ink(pal.bg_panel, pal.recovery_pending),
                &self.message,
            );
        }
        if self.report.is_none() && self.worker.is_none() && self.message.is_empty() {
            tool_ui::empty(
                ui,
                pal,
                Icon::Folder,
                t(
                    "选择文件夹，输入要查找的内容",
                    "Choose a folder and enter a query",
                ),
            );
        }
        let report = self.report.as_ref()?;
        let results = &report.hits;
        ui.separator();
        let (scanned, tabs, hits) = (report.scanned, results.tabs, results.count);
        ui.horizontal_wrapped(|ui| {
            tool_ui::emphasis(
                ui,
                if zh {
                    format!("已查 {scanned} 个文件 · {tabs} 个文件中匹配 {hits} 处")
                } else {
                    format!("{scanned} scanned · {hits} matches in {tabs} files")
                },
            );
            if hits > 0 {
                ui.weak(t("双击定位原文", "Double-click to reveal"));
            }
            if hits > results.rows.len() {
                ui.weak(t("仅显示前 20,000 处", "First 20,000 shown"));
            }
            if self.pending_row.is_some() {
                ui.spinner();
            }
        });
        let (large, other, failed) = (report.oversized, report.non_text, report.unreadable);
        if large + other + failed > 0 {
            ui.weak(if zh {
                format!("跳过：超限 {large} · 二进制或编码不支持 {other} · 无法读取或有变动 {failed}")
            } else {
                format!("Skipped: {large} too large · {other} binary/encoding · {failed} unreadable/changed")
            });
        }
        let mut jump = None;
        let height = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&egui::TextStyle::Body));
        ui.spacing_mut().item_spacing.y = 1.;
        let mut area = egui::ScrollArea::vertical()
            .id_salt("matches")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.reset_scroll) {
            area = area.vertical_scroll_offset(0.);
        }
        area.show_rows(ui, height, results.rows.len(), |ui, range| {
            for n in range {
                let row = &results.rows[n];
                let doc = &report.sources[row.tab];
                let response = super::search_row(ui, pal, height, &doc.display, row)
                    .on_hover_text(format!("{}\n{}", doc.path.display(), row.preview));
                if response.double_clicked() && self.pending_row.is_none() {
                    jump = Some(n);
                }
            }
        });
        jump
    }
}
