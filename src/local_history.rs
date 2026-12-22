//! Optional, installation-local history. A successful save is authoritative:
//! history is best-effort, and never changes a document's path or save baseline.
use crate::{Lang, LiteTextApp, LoadedFile, Palette, egui, linkage, recovery::Encoding};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
mod tests;

const MAX: usize = 8 * 1024 * 1024;
const PER_FILE: usize = 20;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub enabled: bool,
    days: u32,
    mib: u32,
    excluded: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            days: 30,
            mib: 128,
            excluded: Vec::new(),
        }
    }
}

impl Settings {
    fn accepts(&self, path: &Path) -> bool {
        self.enabled && !self.excluded.iter().any(|p| path.starts_with(p))
    }

    fn expires(&self, time: u128, at: u128) -> bool {
        at.saturating_sub(time) > u128::from(self.days.clamp(1, 365)) * 86_400_000_000_000
    }
}

pub(crate) struct Capture(Option<(Encoding, Vec<u8>)>);

impl Capture {
    pub(crate) fn before(
        settings: &Settings,
        file: &LoadedFile,
        target: &Path,
        expected: Option<&[u8]>,
    ) -> Option<Self> {
        if !settings.enabled || file.is_binary || file.draft_text.is_none() {
            return None;
        }
        let target = linkage::resolved(target);
        if !settings.accepts(&target) {
            return None;
        }
        let same = !file.path.as_os_str().is_empty() && linkage::resolved(&file.path) == target;
        let previous = expected
            .or_else(|| same.then_some(file.saved_bytes.as_slice()))
            .filter(|bytes| bytes.len() <= MAX && !crate::detect_binary(bytes))
            .and_then(|bytes| {
                let encoding = if same && bytes == file.saved_bytes {
                    file.saved_encoding
                } else {
                    Encoding::decode(bytes).0
                };
                (encoding != Encoding::Lossy).then(|| (encoding, bytes.to_vec()))
            });
        Some(Self(previous))
    }
}

fn key(path: &Path) -> String {
    format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()))
}

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    key: String,
    time: u128,
    encoding: Encoding,
    hash: String,
    size: u64,
}

impl Entry {
    fn parse(path: PathBuf, size: u64) -> Option<Self> {
        let mut parts = path
            .file_name()?
            .to_str()?
            .strip_prefix("lt1-")?
            .strip_suffix(".snapshot")?
            .split('-');
        let key = parts.next()?.to_owned();
        let time = parts.next()?.parse().ok()?;
        let encoding = *Encoding::CHOICES.get(parts.next()?.parse::<usize>().ok()?)?;
        let hash = parts.next()?.to_owned();
        if parts.next().is_some()
            || ![&key, &hash]
                .iter()
                .all(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return None;
        }
        Some(Self {
            path,
            key,
            time,
            encoding,
            hash,
            size,
        })
    }

    fn label(&self) -> String {
        let time = chrono::DateTime::from_timestamp_millis((self.time / 1_000_000) as i64)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S%.3f")
                    .to_string()
            })
            .unwrap_or_default();
        format!(
            "{time} · {} · {}",
            self.encoding.name(),
            crate::format_size(self.size)
        )
    }

    fn text(&self) -> io::Result<String> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Missing history root"))?;
        if !fs::symlink_metadata(parent)?.is_dir()
            || !fs::symlink_metadata(&self.path)?.is_file()
            || self.size > MAX as u64
        {
            return Err(io::Error::other("Invalid snapshot"));
        }
        let mut bytes = Vec::new();
        fs::File::open(&self.path)?
            .take(MAX as u64 + 1)
            .read_to_end(&mut bytes)?;
        if self.size != bytes.len() as u64 || self.hash != format!("{:x}", Sha256::digest(&bytes)) {
            return Err(io::Error::other("快照校验失败 / Invalid snapshot checksum"));
        }
        self.encoding.decode_explicit(&bytes)
    }
}

// Only direct children with our exact file naming scheme are managed. Never
// recursively remove the directory or follow links to user files.
fn entries(root: &Path) -> io::Result<Vec<Entry>> {
    if !root.try_exists()? {
        return Ok(Vec::new());
    }
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::Error::other("Invalid history directory"));
    }
    let mut result = Vec::new();
    for item in fs::read_dir(root)? {
        let item = item?;
        if item.file_type()?.is_file()
            && item.path().extension().is_some_and(|e| e == "snapshot")
            && let Some(row) = Entry::parse(item.path(), item.metadata()?.len())
        {
            result.push(row);
        }
    }
    result.sort_unstable_by_key(|e| std::cmp::Reverse(e.time));
    Ok(result)
}

fn lock(root: &Path) -> io::Result<fs::File> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(root)?;
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(io::Error::other("Invalid history directory"));
    }
    let path = root.join("history.lock");
    if path.is_symlink() {
        return Err(io::Error::other("Invalid history lock"));
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    fs2::FileExt::try_lock_exclusive(&file)?;
    Ok(file)
}

fn prune(rows: &[Entry], settings: &Settings, at: u128) -> io::Result<()> {
    let mut remaining = u64::from(settings.mib.clamp(16, 2048)) * 1024 * 1024;
    let mut counts = std::collections::HashMap::new();
    for row in rows {
        let count = counts.entry(&row.key).or_insert(0usize);
        if settings.expires(row.time, at) || *count >= PER_FILE || row.size > remaining {
            fs::remove_file(&row.path)?;
        } else {
            remaining -= row.size;
            *count += 1;
        }
    }
    Ok(())
}

fn store(root: &Path, settings: &Settings, file: &LoadedFile, capture: Capture) -> io::Result<()> {
    if !settings.accepts(&file.path) || file.path.starts_with(linkage::resolved(root)) {
        return Ok(());
    }
    let _lock = lock(root)?;
    let key = key(&file.path);
    let mut rows = entries(root)?;
    let at = now();
    // A timestamp from another file must never advance the retention clock.
    let mut time = at.max(
        rows.iter()
            .find(|r| r.key == key)
            .map_or(0, |row| row.time.saturating_add(1)),
    );
    let previous = capture
        .0
        .as_ref()
        .map(|(enc, data)| (*enc, data.as_slice()));
    for (encoding, bytes) in previous
        .into_iter()
        .chain([(file.saved_encoding, file.saved_bytes.as_slice())])
    {
        if bytes.len() > MAX {
            continue;
        }
        let hash = format!("{:x}", Sha256::digest(bytes));
        if rows.iter().find(|row| row.key == key).is_some_and(|row| {
            row.hash == hash
                && row.encoding == encoding
                && row.size == bytes.len() as u64
                && !settings.expires(row.time, at)
        }) {
            continue;
        }
        let code = Encoding::CHOICES
            .iter()
            .position(|&c| c == encoding)
            .ok_or_else(|| io::Error::other("Unsupported history encoding"))?;
        let path = root.join(format!("lt1-{key}-{time}-{code}-{hash}.snapshot"));
        let mut temp = tempfile::NamedTempFile::new_in(root)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(&path).map_err(|e| e.error)?;
        rows.insert(
            0,
            Entry {
                path,
                key: key.clone(),
                time,
                encoding,
                hash,
                size: bytes.len() as u64,
            },
        );
        time = time.saturating_add(1);
    }
    prune(&rows, settings, at)
}

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    selected: Option<u64>,
    rows: Vec<Entry>,
    refresh: bool,
    warning: Option<String>,
    confirm: Option<ClearScope>,
}

enum ClearScope {
    All,
    File(String),
}

impl State {
    pub(crate) fn record(
        &mut self,
        root: Option<PathBuf>,
        settings: &Settings,
        file: &LoadedFile,
        capture: Capture,
    ) {
        let result = root
            .ok_or_else(|| io::Error::other("History storage unavailable"))
            .and_then(|dir| store(&dir, settings, file, capture));
        if let Err(error) = result {
            self.warning = Some(format!(
                "文件已保存，历史记录未完成 / File saved, history incomplete: {error}"
            ));
        }
        self.refresh = true;
    }
}

fn clear(root: &Path, scope: Option<&str>) -> io::Result<()> {
    let _guard = lock(root)?;
    for row in entries(root)? {
        if scope.is_none_or(|key| key == row.key) {
            fs::remove_file(row.path)?;
        }
    }
    Ok(())
}

impl LiteTextApp {
    pub(crate) fn history_root(&self) -> Option<PathBuf> {
        // Document snapshots stay with application data when settings move.
        let data = match &self.preferences.path_override {
            Some(path) => path.parent()?,
            None => &self.preferences.config.as_ref()?.data,
        };
        Some(data.join("local-history"))
    }

    pub(crate) fn open_local_history(&mut self, id: Option<u64>) {
        self.local_history = State {
            open: true,
            selected: id,
            refresh: true,
            warning: self.local_history.warning.take(),
            ..Default::default()
        };
    }

    fn restore_history_tab(&mut self, entry: &Entry) -> io::Result<()> {
        let text = entry.text()?;
        self.new_document();
        let tab = self.active_mut().unwrap();
        tab.encoding = entry.encoding;
        tab.draft_text = Some(text);
        tab.sync_draft();
        tab.line_ending = tab.newline_counts().preferred(tab.line_ending);
        self.focus_editor = self.active_id;
        self.reveal_tab = self.active_id;
        Ok(())
    }

    pub(crate) fn local_history_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.local_history.open {
            if self.io_error.is_none()
                && let Some(msg) = self.local_history.warning.take()
            {
                self.io_error = Some(msg);
            }
            return;
        }
        if self.shortcuts_blocked() {
            return;
        }
        let mut state = std::mem::take(&mut self.local_history);
        let root = self.history_root();
        let zh = self.lang == Lang::ZhCn;
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let mut open = true;
        let mut restore = None;
        egui::Window::new(t("本地历史版本", "Local history"))
            .id(egui::Id::new("local_history"))
            .open(&mut open).default_width(640.).collapsible(false).vscroll(true).show(ctx, |ui| {
            ui.checkbox(&mut self.history_settings.enabled, t("保存时记录本地历史", "Keep local history on save"));
            ui.weak(t(
                "本机明文存储，单个文本版本最多 8 MiB，每个路径最近 20 份。关闭后仍可查看和清理。",
                "Unencrypted on this device · 8 MiB per version · 20 per path. Turning off recording keeps existing copies.",
            ));
            ui.collapsing(t("保留策略与排除目录","Retention and excluded folders"),|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.label(t("保留天数","Days"));ui.add(egui::DragValue::new(&mut self.history_settings.days).range(1..=365));
                    ui.label(t("总容量 MiB","Total MiB"));ui.add(egui::DragValue::new(&mut self.history_settings.mib).range(16..=2048));
                    if ui.button(t("排除文件夹…","Exclude folder…")).clicked() && let Some(path)=rfd::FileDialog::new().pick_folder(){
                        let path=linkage::resolved(&path);
                        if !self.history_settings.excluded.contains(&path){self.history_settings.excluded.push(path);}
                    }
                });
                ui.weak(t(
                    "下次记录时按期限与容量清理。排除仅影响后续记录。",
                    "Retention runs on the next snapshot. Exclusions affect future saves only.",
                ));
                self.history_settings.excluded.retain(|p|!ui.horizontal(|ui|{
                    let remove=ui.small_button(t("移除","Remove")).clicked();ui.label(p.display().to_string());remove
                }).inner);
            });
            let Some(root)=root.as_deref() else {ui.label(t("历史目录不可用","History storage unavailable"));return;};
            if std::mem::take(&mut state.refresh){
                match entries(root){Ok(rows)=>state.rows=rows,Err(e)=>{state.rows.clear();state.warning=Some(e.to_string());}}
            }
            ui.separator();
            let eligible=|f:&&LoadedFile| !f.path.as_os_str().is_empty() && !f.is_binary && f.draft_text.is_some();
            ui.horizontal_wrapped(|ui|{
                let selected=state.selected.and_then(|id|self.files.iter().filter(eligible).find(|f|f.id==id));
                egui::ComboBox::from_id_salt("history_source").selected_text(selected.map_or(t("选择本地文件","Choose a local file"),|f|f.name.as_str())).show_ui(ui,|ui|{
                    for file in self.files.iter().filter(eligible){ui.selectable_value(&mut state.selected,Some(file.id),self.tab_title(file.id));}
                });
                if ui.button(t("刷新","Refresh")).clicked(){state.refresh=true;ctx.request_repaint();}
                ui.weak(format!("{} · {}",state.rows.len(),crate::format_size(state.rows.iter().map(|e|e.size).sum())));
                if ui.add_enabled(!state.rows.is_empty(),egui::Button::new(t("清空所有历史…","Clear all history…"))).clicked(){state.confirm=Some(ClearScope::All);}
            });
            let file=self.files.iter().filter(eligible).find(|f|Some(f.id)==state.selected);
            let selected=file.map(|f|key(&f.path));
            if let Some(confirmation)=&state.confirm {
                let scope=match confirmation { ClearScope::All=>None,ClearScope::File(key)=>Some(key) };
                let mut answer=None;
                ui.horizontal_wrapped(|ui|{
                    let message=if scope.is_none(){t("永久删除所有文件的历史？","Permanently clear all history?")}else{t("永久删除所选文件的历史？","Permanently clear this file's history?")};
                    ui.colored_label(pal.danger,message);
                    if ui.button(t("确认删除","Delete")).clicked(){answer=Some(true);}
                    if ui.button(t("取消","Cancel")).clicked(){answer=Some(false);}
                });
                if scope.is_some() && scope!=selected.as_ref() {answer=Some(false);}
                if let Some(delete)=answer {
                    if delete {
                        if let Err(e)=clear(root,scope.map(String::as_str)){state.warning=Some(e.to_string());}
                        state.refresh=true;
                    }
                    state.confirm=None;ctx.request_repaint();
                }
            }
            if let Some(msg)=&state.warning {ui.colored_label(pal.danger,msg);}
            let Some(file)=file else {ui.weak(t("打开本地文本文件后可查看其历史。","Open a local text file to view its history."));return;};
            ui.label(file.path.display().to_string());
            if file.saved_bytes.len()>MAX {ui.weak(t("当前文件超过快照上限","Current file exceeds snapshot limit"));}
            if self.history_settings.enabled && !self.history_settings.accepts(&file.path){ui.weak(t("此目录已排除","This folder is excluded"));}
            let mut count=0;
            for row in state.rows.iter().filter(|r|Some(&r.key)==selected.as_ref()) {
                count+=1;
                ui.horizontal_wrapped(|ui|{
                    ui.monospace(row.label());
                    if ui.button(t("与当前对比","Compare with current")).clicked(){
                        let result=row.text().map_err(|e|e.to_string()).and_then(|text|self.text_diff.compare_history(ctx,&row.label(),&text,file).map_err(|e|e.to_string()));
                        state.warning=result.err();ctx.request_repaint();
                    }
                    if ui.button(t("恢复为新标签","Restore to new tab")).clicked(){restore=Some(row.clone());}
                });
            }
            if count==0 {ui.weak(t("暂无历史版本","No versions yet"));}
            else if ui.button(t("清空此文件历史…","Clear this file's history…")).clicked(){state.confirm=selected.map(ClearScope::File);}
        });
        if let Some(entry) = restore {
            match self.restore_history_tab(&entry) {
                Ok(()) => open = false,
                Err(e) => state.warning = Some(e.to_string()),
            }
            ctx.request_repaint();
        }
        if open {
            self.local_history = state;
        }
    }
}
