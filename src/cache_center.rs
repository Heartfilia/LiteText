//! Bounded background inventory and explicit, revalidated quarantine actions.
//! Inspection alone never changes documents or assumes age means abandonment.
use std::{path::{Path, PathBuf}, sync::mpsc};
use eframe::egui;

#[derive(Debug)]
struct Entry { relative: PathBuf, bytes: u64, modified: Option<std::time::SystemTime>, category: Category }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category { Draft, Edit, Lock, Other }
impl Category {
    fn label(self, zh: bool) -> &'static str {
        match (self,zh) {
            (Self::Draft,true)=>"草稿命名文件",(Self::Draft,false)=>"Draft-style file",
            (Self::Edit,true)=>"编辑镜像",(Self::Edit,false)=>"Edit mirror",
            (Self::Lock,true)=>"锁文件",(Self::Lock,false)=>"Lock file",
            (Self::Other,true)=>"其他／元数据",(Self::Other,false)=>"Other / metadata",
        }
    }
}
#[derive(Default, Debug)]
struct Inventory { files: u64, bytes: u64, drafts: u64, edits: u64, other: u64, locks: u64, entries: Vec<Entry>, skipped: u64, partial: bool }
#[derive(Default)]
pub(crate) struct State {
    root: Option<PathBuf>,
    pending: Option<mpsc::Receiver<Inventory>>,
    result: Option<Inventory>,
    filter: Option<Category>,
    query: String,
    cleanup_pending: Option<mpsc::Receiver<CleanupResult>>,
    candidates: Vec<crate::cache_cleanup::Candidate>,
    selected: std::collections::HashSet<PathBuf>,
    confirm: bool,
    message: Option<String>,
    restore_items: Vec<crate::cache_cleanup::RestoreItem>,
    restore_selected: std::collections::HashSet<(String,PathBuf)>,
    restore_confirm: bool,
    quarantine_tab: bool,
    delete_confirm: bool,
}
enum CleanupResult {
    Inspected(Result<Vec<crate::cache_cleanup::Candidate>,String>),
    Applied(Result<String,String>),
    ListedRestore(Result<Vec<crate::cache_cleanup::RestoreItem>,String>),
    Restored(Result<String,String>),
    Deleted(Result<String,String>),
}

fn inventory(root: &Path) -> Inventory {
    let mut result=Inventory::default();
    if std::fs::symlink_metadata(root).is_ok_and(|meta| meta.file_type().is_symlink()) {
        result.skipped=1;result.partial=true;return result;
    }
    let mut stack=vec![(root.to_path_buf(),0usize)];
    let mut visited=0;
    while let Some((directory,depth))=stack.pop() {
        if depth>24 {result.partial=true;continue;}
        let entries=match std::fs::read_dir(&directory) {Ok(entries)=>entries,Err(_)=>{result.skipped+=1;continue;}};
        for entry in entries {
            visited+=1;
            if visited>50_000 {result.partial=true;return result;}
            let Ok(entry)=entry else {result.skipped+=1;continue;};
            if entry.file_name()==".DS_Store" {continue;}
            let Ok(kind)=entry.file_type() else {result.skipped+=1;continue;};
            if kind.is_symlink() {result.skipped+=1;continue;}
            let path=entry.path();
            if kind.is_dir() {
                if path.file_name().is_some_and(|name|name==".litetext-quarantine") {continue;}
                stack.push((path,depth+1));continue;
            }
            if !kind.is_file() {result.skipped+=1;continue;}
            let Ok(meta)=entry.metadata() else {result.skipped+=1;continue;};
            result.files+=1;result.bytes=result.bytes.saturating_add(meta.len());
            let lock = path.file_name().and_then(|s|s.to_str()).is_some_and(|name| name.ends_with(".litetext-lock") || name.ends_with(".lock"));
            let category = if lock {result.locks+=1;Category::Lock}
            else if path.starts_with(root.join("edits")) {result.edits+=1;Category::Edit}
            else if path.parent()==Some(root) && path.file_name().and_then(|s|s.to_str()).is_some_and(|name|crate::scratch::untitled_number(name).is_some()) {result.drafts+=1;Category::Draft}
            else {result.other+=1;Category::Other};
            // Bounded UI memory even when a user chooses a large custom folder.
            if result.entries.len()<5000 {
                result.entries.push(Entry {relative:path.strip_prefix(root).unwrap_or(&path).to_path_buf(),bytes:meta.len(),modified:meta.modified().ok(),category});
            }

        }
    }
    result.entries.sort_by(|a,b| a.relative.cmp(&b.relative));
    result
}
/// One visual language for page actions and filters: flat, rounded, 30pt high.
fn action(ui:&mut egui::Ui,pal:&crate::Palette,label:&str,enabled:bool,emphasized:bool)->egui::Response {
    let font=egui::FontId::proportional(12.0);
    let galley=ui.painter().layout_no_wrap(label.to_owned(),font.clone(),egui::Color32::PLACEHOLDER);
    let size=egui::vec2((galley.size().x+24.0).max(60.0),30.0);
    let (rect,response)=ui.allocate_exact_size(size,if enabled {egui::Sense::click()}else{egui::Sense::hover()});
    let ink=if !enabled {pal.text_faint.gamma_multiply(0.45)}else if emphasized {pal.accent}else{pal.text_main};
    let fill=if emphasized {crate::opaque_tint(pal.bg_window,pal.accent,if response.hovered() && enabled {0.25}else{0.14})}
        else if response.hovered() && enabled {pal.bg_elevated}else{pal.bg_inset};
    ui.painter().rect_filled(rect,7.0,fill);
    ui.painter().galley(rect.center()-galley.size()*0.5,galley,ink);
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("cache_action_rect",label)),rect));
    if enabled {response.on_hover_cursor(egui::CursorIcon::PointingHand)}else{response}
}
fn summary(ui:&mut egui::Ui,pal:&crate::Palette,label:&str,value:&str,hint:&str) {
    egui::Frame::new().fill(pal.bg_window).corner_radius(8.0).inner_margin(egui::Margin::same(12)).show(ui,|ui| {
        ui.set_min_width(ui.available_width());
        ui.label(egui::RichText::new(label).size(12.0).color(pal.text_faint));
        ui.label(egui::RichText::new(value).size(24.0).strong().color(pal.text_main));
        ui.add(egui::Label::new(egui::RichText::new(hint).small().color(pal.text_faint)).truncate()).on_hover_text(hint);
    });
}
impl crate::LiteTextApp {
    fn start_cache_inventory(&mut self, ctx:&egui::Context) {
        let Some(root)=self.scratch_root() else {return;};
        let (send,receive)=mpsc::channel();let repaint=ctx.clone();
        self.cache_center.root=Some(root.clone());
        self.cache_center.pending=Some(receive);
        self.cache_center.result=None;
        std::thread::spawn(move||{let _=send.send(inventory(&root));repaint.request_repaint();});
    }
    fn cache_protected_paths(&self) -> Vec<PathBuf> {
        self.files.iter().flat_map(|file| [file.scratch_path.clone(), Some(file.path.clone())]).flatten()
            .filter(|path|!path.as_os_str().is_empty()).collect()
    }
    fn start_cleanup_check(&mut self, ctx:&egui::Context, apply: bool) {
        if self.cache_center.cleanup_pending.is_some(){return;}
        if self.opening_files() || self.restoring() {
            self.cache_center.message=Some("请等待文件载入和会话恢复完成 / Wait for loading and recovery to finish".into());return;
        }
        let Some(root)=self.scratch_root() else{return;};
        let protected=self.cache_protected_paths();
        let selected:Vec<_>=self.cache_center.selected.iter().cloned().collect();
        let (send,receive)=mpsc::channel();let repaint=ctx.clone();
        self.cache_center.cleanup_pending=Some(receive);self.cache_center.confirm=false;
        self.cache_center.message=None;
        if !apply {self.cache_center.candidates.clear();self.cache_center.selected.clear();}
        std::thread::spawn(move||{
            let result=if apply {CleanupResult::Applied(crate::cache_cleanup::quarantine(&root,&selected,&protected))}
                else {CleanupResult::Inspected(crate::cache_cleanup::inspect(&root,&protected))};
            let _=send.send(result);repaint.request_repaint();
        });
    }
    fn start_restore_task(&mut self,ctx:&egui::Context,apply:bool){
        if self.cache_center.cleanup_pending.is_some() || self.opening_files() || self.restoring(){return;}
        let Some(root)=self.scratch_root()else{return;};let protected=self.cache_protected_paths();
        let selected=self.cache_center.restore_selected.iter().cloned().collect::<Vec<_>>();
        let(send,receive)=mpsc::channel();let repaint=ctx.clone();self.cache_center.cleanup_pending=Some(receive);self.cache_center.restore_confirm=false;
        std::thread::spawn(move||{let result=if apply{CleanupResult::Restored(crate::cache_cleanup::restore_selected(&root,&selected,&protected))}else{CleanupResult::ListedRestore(crate::cache_cleanup::restore_items(&root))};let _=send.send(result);repaint.request_repaint();});
    }
    fn start_quarantine_delete(&mut self,ctx:&egui::Context){
        if self.cache_center.cleanup_pending.is_some(){return;}
        let Some(root)=self.scratch_root()else{return;};
        let items=self.cache_center.restore_selected.iter().cloned().collect::<Vec<_>>();
        let(send,receive)=mpsc::channel();let repaint=ctx.clone();self.cache_center.cleanup_pending=Some(receive);self.cache_center.delete_confirm=false;
        std::thread::spawn(move||{let _=send.send(CleanupResult::Deleted(crate::cache_cleanup::delete_selected(&root,&items)));repaint.request_repaint();});
    }
    pub(crate) fn cache_center_ui(&mut self,ui:&mut egui::Ui,pal:&crate::Palette) {
        if self.cache_center.cleanup_pending.is_some() || self.cache_center.pending.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let zh=self.lang==crate::Lang::ZhCn;
        ui.horizontal(|ui| {
            if action(ui,pal,if zh {"‹ 设置"}else{"‹ Settings"},true,false).clicked(){self.cache_center_page=false;}
            ui.add_space(8.0);
            ui.label(egui::RichText::new(if zh {"缓存与恢复数据"}else{"Cache & recovery"}).size(20.0).strong().color(pal.text_main));
        });
        ui.add_space(5.0);
        ui.label(egui::RichText::new(if zh {"查看草稿与恢复副本，定位目录残留。这里不是垃圾清理器。"}else{"Inspect drafts and recovery copies. This is not a junk cleaner."}).size(12.0).color(pal.text_faint));
        let current=self.scratch_root();
        if current!=self.cache_center.root {
            self.cache_center.candidates.clear();self.cache_center.selected.clear();self.cache_center.confirm=false;
            self.cache_center.restore_items.clear();self.cache_center.restore_selected.clear();self.cache_center.restore_confirm=false;
            self.cache_center.cleanup_pending=None;self.cache_center.message=None;
            self.start_cache_inventory(ui.ctx());
        } else if self.cache_center.result.is_none() && self.cache_center.pending.is_none(){self.start_cache_inventory(ui.ctx());}
        if let Some(receiver)=&self.cache_center.pending {
            match receiver.try_recv(){
                Ok(result)=>{self.cache_center.result=Some(result);self.cache_center.pending=None;}
                Err(mpsc::TryRecvError::Disconnected)=>{self.cache_center.result=Some(Inventory{partial:true,skipped:1,..Default::default()});self.cache_center.pending=None;}
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
        ui.add_space(12.0);
        egui::Frame::new().fill(pal.bg_window).corner_radius(8.0).inner_margin(egui::Margin::same(12)).show(ui,|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if zh {"存储位置"}else{"Storage location"}).small().color(pal.text_faint));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui| {
                    if action(ui,pal,if zh {"打开目录 ↗"}else{"Open folder ↗"},true,false).clicked()
                        && let Some(root)=self.scratch_root() && let Err(error)=crate::open_directory(&root){self.io_error=Some(error.to_string());}
                    let refresh=action(ui,pal,if zh {"刷新"}else{"Refresh"},self.cache_center.pending.is_none(),false);
                    ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("cache_refresh_rect"),refresh.rect));
                    if refresh.clicked(){self.start_cache_inventory(ui.ctx());}
                });
            });
            if let Some(root)=&self.cache_center.root {
                ui.add(egui::Label::new(egui::RichText::new(root.display().to_string()).size(12.0).color(pal.text_main)).truncate()).on_hover_text(root.display().to_string());
            }
        });
        ui.add_space(10.0);
        if self.cache_center.pending.is_some(){ui.horizontal(|ui|{ui.spinner();ui.label(if zh {"正在更新存储概况…"}else{"Updating storage overview…"});});}
        if let Some(result)=&self.cache_center.result {
            ui.columns(3,|columns| {
                summary(&mut columns[0],pal,if zh {"目录占用"}else{"Stored data"},&crate::format_size(result.bytes),if zh {"逻辑文件大小"}else{"Logical file size"});
                summary(&mut columns[1],pal,if zh {"数据文件"}else{"Data files"},&result.files.saturating_sub(result.locks).to_string(),if zh {"草稿、镜像及其他文件"}else{"Drafts, mirrors and other files"});
                summary(&mut columns[2],pal,if zh {"锁文件"}else{"Lock files"},&result.locks.to_string(),if zh {"用于多窗口互斥，不是正文"}else{"Window coordination, not content"});
            });
            if result.partial || result.skipped>0 {ui.colored_label(pal.accent,if zh {"部分项目未读取或达到上限，结果可能不完整。"}else{"Some items were skipped or limited; results may be incomplete."});}
        }
        if let Some(receiver)=&self.cache_center.cleanup_pending {
            match receiver.try_recv() {
                Ok(CleanupResult::Inspected(result))=>{
                    self.cache_center.cleanup_pending=None;self.cache_center.selected.clear();
                    match result {Ok(items)=>{self.cache_center.candidates=items;self.cache_center.message=Some(if zh {"核查完成：仅列出已确认无会话引用、未占用的项目。"}else{"Checked: only unreferenced, unlocked items are listed."}.into());},Err(error)=>{self.cache_center.candidates.clear();self.cache_center.message=Some(error);}}
                }
                Ok(CleanupResult::Applied(result))=>{
                    self.cache_center.cleanup_pending=None;self.cache_center.candidates.clear();self.cache_center.selected.clear();
                    self.cache_center.confirm=false;self.cache_center.restore_confirm=false;
                    self.cache_center.restore_items.clear();self.cache_center.restore_selected.clear();
                    self.cache_center.message=Some(match result {Ok(path)=>format!("{} {path}",if zh {"已移入隔离区（未永久删除，原路径见 manifest.json）："}else{"Quarantined (not deleted; original paths in manifest.json):"}),Err(error)=>format!("{error}\n{}",if zh {"如有部分移动，隔离区清单仍保留恢复路径。"}else{"If a move was partial, the quarantine manifest retains recovery paths."})});
                    self.start_cache_inventory(ui.ctx());
                }
                Ok(CleanupResult::ListedRestore(result))=>{
                    self.cache_center.cleanup_pending=None;self.cache_center.restore_selected.clear();
                    match result{Ok(items)=>{self.cache_center.restore_items=items;self.cache_center.message=Some(if zh{"隔离区列表已更新；恢复不会覆盖现有文件。"}else{"Quarantine listed; restore never overwrites files."}.into());},Err(error)=>{self.cache_center.restore_items.clear();self.cache_center.message=Some(error);}}
                }
                Ok(CleanupResult::Deleted(result))=>{
                    self.cache_center.cleanup_pending=None;self.cache_center.restore_selected.clear();
                    self.cache_center.message=Some(match result{Ok(message)=>message,Err(error)=>error});
                    self.cache_center.restore_items.clear();self.start_restore_task(ui.ctx(),false);
                }
                Ok(CleanupResult::Restored(result))=>{
                    self.cache_center.cleanup_pending=None;self.cache_center.restore_selected.clear();self.cache_center.message=Some(match result{Ok(message)=>message,Err(error)=>error});self.start_cache_inventory(ui.ctx());
                }
                Err(mpsc::TryRecvError::Disconnected)=>{self.cache_center.cleanup_pending=None;self.cache_center.message=Some("Cleanup worker stopped / 核查任务中断".into());}
                Err(mpsc::TryRecvError::Empty)=>{}
            }
        }
        ui.add_space(10.0);
        egui::Frame::new().fill(pal.bg_window).corner_radius(8.0).inner_margin(egui::Margin::same(10)).show(ui,|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if zh {"安全整理"}else{"Safe cleanup"}).strong().color(pal.accent));
                if action(ui,pal,if zh {"核查待整理项"}else{"Check unused items"},self.cache_center.cleanup_pending.is_none(),!self.cache_center.quarantine_tab).clicked(){
                    self.cache_center.quarantine_tab=false;self.cache_center.restore_confirm=false;self.cache_center.delete_confirm=false;self.start_cleanup_check(ui.ctx(),false);
                }
                if action(ui,pal,if zh {"隔离区恢复"}else{"Restore quarantine"},self.cache_center.cleanup_pending.is_none(),self.cache_center.quarantine_tab).clicked(){
                    self.cache_center.quarantine_tab=true;self.cache_center.confirm=false;self.start_restore_task(ui.ctx(),false);
                }
                if action(ui,pal,if zh {"隔离区 ↗"}else{"Quarantine ↗"},true,false).clicked()
                    && let Some(root)=self.scratch_root() {
                    let path=root.join(".litetext-quarantine");
                    if path.is_dir() {if let Err(error)=crate::open_directory(&path){self.io_error=Some(error.to_string());}}
                    else {self.cache_center.message=Some(if zh {"暂时没有隔离记录"}else{"No quarantined items yet"}.into());}
                }
            });
            ui.label(egui::RichText::new(if zh {"检查全部已登记会话；有其他活跃窗口、损坏记录或状态不明确时停止。正文只移入可恢复隔离区，不永久删除。"}else{"Checks registered sessions; stops for other live windows or uncertain records. Content is quarantined, never permanently deleted."}).small().color(pal.text_faint));
            if self.cache_center.cleanup_pending.is_some(){ui.spinner();}
            if let Some(message)=&self.cache_center.message{
                let rect=ui.available_rect_before_wrap();
                ui.allocate_ui_with_layout(egui::vec2(rect.width(),42.0),egui::Layout::top_down(egui::Align::LEFT),|ui|{
                    egui::ScrollArea::vertical().id_salt("cleanup_status_message").auto_shrink([false,true]).max_height(42.0).show(ui,|ui|{ui.add(egui::Label::new(egui::RichText::new(message).small()).wrap());});
                });
            }
            if !self.cache_center.quarantine_tab && !self.cache_center.candidates.is_empty(){
                let height=(ui.available_height()*0.25).clamp(60.0,120.0);
                egui::ScrollArea::vertical().id_salt("cleanup_candidates").auto_shrink([false,true]).max_height(height).show(ui,|ui| {
                    for item in &self.cache_center.candidates {
                        let mut selected=self.cache_center.selected.contains(&item.relative);
                        if ui.checkbox(&mut selected,format!("{} · {}",item.relative.display(),crate::format_size(item.bytes))).changed(){
                            if selected {self.cache_center.selected.insert(item.relative.clone());}else{self.cache_center.selected.remove(&item.relative);}
                        }
                    }
                });
                if action(ui,pal,if zh {"移入隔离区…"}else{"Quarantine selected…"},!self.cache_center.selected.is_empty() && self.cache_center.cleanup_pending.is_none(),true).clicked(){self.cache_center.confirm=true;}
            }
            if self.cache_center.quarantine_tab && !self.cache_center.restore_items.is_empty(){
                ui.label(egui::RichText::new(if zh{"隔离批次与原路径"}else{"Quarantine batches and original paths"}).strong());
                egui::ScrollArea::vertical().id_salt("quarantine_restore_items").auto_shrink([false,true]).max_height(120.0).show(ui,|ui|{
                    for item in &self.cache_center.restore_items{
                        let key=(item.batch.clone(),item.relative.clone());let mut selected=self.cache_center.restore_selected.contains(&key);
                        let label=format!("{} / {} · {}",item.batch,item.relative.display(),crate::format_size(item.bytes));
                        if ui.checkbox(&mut selected,label).changed(){if selected{self.cache_center.restore_selected.insert(key);}else{self.cache_center.restore_selected.remove(&key);}}
                    }
                });
                if action(ui,pal,if zh{"恢复选中项…"}else{"Restore selected…"},!self.cache_center.restore_selected.is_empty()&&self.cache_center.cleanup_pending.is_none(),true).clicked(){self.cache_center.restore_confirm=true;self.cache_center.delete_confirm=false;}
            }
            if self.cache_center.quarantine_tab && !self.cache_center.restore_selected.is_empty()
                && action(ui,pal,if zh{"永久删除选中项…"}else{"Delete selected permanently…"},self.cache_center.cleanup_pending.is_none(),false).clicked(){
                self.cache_center.delete_confirm=true;self.cache_center.restore_confirm=false;
            }
            if self.cache_center.quarantine_tab && self.cache_center.delete_confirm {
                ui.colored_label(pal.danger,format!("{} {}",self.cache_center.restore_selected.len(),if zh{"项隔离副本将永久删除，无法恢复。原路径的文件不会修改。"}else{"quarantined files will be permanently deleted and cannot be recovered. Original-path files remain untouched."}));
                ui.horizontal(|ui|{
                    if action(ui,pal,if zh{"确认永久删除"}else{"Confirm permanent deletion"},self.cache_center.cleanup_pending.is_none(),true).clicked(){self.start_quarantine_delete(ui.ctx());}
                    if action(ui,pal,if zh{"取消删除"}else{"Cancel deletion"},true,false).clicked(){self.cache_center.delete_confirm=false;}
                });
            }
            if self.cache_center.quarantine_tab && self.cache_center.restore_confirm{
                ui.label(if zh{"确认恢复到原路径？已有文件或锁被占用时拒绝；隔离副本继续保留。"}else{"Restore original paths? Existing or busy destinations are refused. Quarantine copies remain."});
                ui.horizontal(|ui|{
                    if action(ui,pal,if zh{"确认恢复"}else{"Confirm restore"},true,true).clicked(){self.start_restore_task(ui.ctx(),true);}
                    if action(ui,pal,if zh{"取消恢复"}else{"Cancel restore"},true,false).clicked(){self.cache_center.restore_confirm=false;}
                });
            }
            if !self.cache_center.quarantine_tab && self.cache_center.confirm {
                ui.colored_label(pal.accent,format!("{} {}",self.cache_center.selected.len(),if zh {"项将移动至隔离区。执行前重新核查；原路径写入清单供手动恢复，不永久删除，不释放磁盘空间。"}else{"items will move to quarantine after recheck. Original paths are recorded for manual recovery; no permanent deletion or disk space saving."}));
                ui.horizontal(|ui| {
                    if action(ui,pal,if zh {"确认移动"}else{"Confirm move"},true,true).clicked(){self.start_cleanup_check(ui.ctx(),true);}
                    if action(ui,pal,if zh {"取消"}else{"Cancel"},true,false).clicked(){self.cache_center.confirm=false;}
                });
            }
        });
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(if zh {"文件明细"}else{"Files"}).strong());
            if action(ui,pal,if zh {"全部"}else{"All"},true,self.cache_center.filter.is_none()).clicked(){self.cache_center.filter=None;}
            for category in [Category::Draft,Category::Edit,Category::Lock,Category::Other] {
                if action(ui,pal,category.label(zh),true,self.cache_center.filter==Some(category)).clicked(){self.cache_center.filter=Some(category);}
            }
        });
        ui.add(egui::TextEdit::singleline(&mut self.cache_center.query).desired_width(f32::INFINITY).hint_text(if zh {"搜索文件名或相对路径…"}else{"Search file name or path…"}));
        let owned: std::collections::HashSet<_> = self.files.iter().filter_map(|f|f.scratch_path.as_ref())
            .filter_map(|p|self.cache_center.root.as_ref().and_then(|r|p.strip_prefix(r).ok())).map(Path::to_path_buf).collect();
        if let Some(result)=&self.cache_center.result {
            let query=self.cache_center.query.to_lowercase();
            let entries:Vec<_>=result.entries.iter().filter(|entry|self.cache_center.filter.is_none_or(|c|c==entry.category)
                && entry.relative.to_string_lossy().to_lowercase().contains(&query)).collect();
            ui.label(egui::RichText::new(if zh {format!("{} 项匹配 · {} 个文件",entries.len(),result.files)}else{format!("{} matches · {} files",entries.len(),result.files)}).small().color(pal.text_faint));
            if entries.is_empty() {ui.add_space(16.0);ui.label(if zh {"没有匹配的文件"}else{"No matching files"});}
            if result.files>result.entries.len() as u64 {ui.label(if zh {"明细最多展示 5000 条，统计可能包含更多文件。"}else{"Details are capped at 5000 entries; totals may include more files."});}
            let list_height=(ui.available_height()-40.0).clamp(70.0,280.0);
            let list_width=ui.available_width();
            let scroll=egui::ScrollArea::vertical().id_salt("cache_file_details")
                .auto_shrink([false,false]).max_width(list_width).max_height(list_height)
                .show_rows(ui,48.0,entries.len(),|ui,range| {
                ui.set_min_width(ui.available_width());
                for entry in &entries[range] {
                    let background=ui.available_rect_before_wrap();
                    ui.painter().hline(background.x_range(),background.top()+44.0,egui::Stroke::new(1.0_f32,pal.bg_elevated));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(match entry.category {Category::Lock=>"○",Category::Edit=>"↺",Category::Draft=>"≡",Category::Other=>"·"}).color(pal.accent));
                        ui.add(egui::Label::new(egui::RichText::new(entry.relative.display().to_string()).size(12.0).color(pal.text_main)).truncate()).on_hover_text(entry.relative.display().to_string());
                    });
                    let age=entry.modified.and_then(|t|t.elapsed().ok()).map(|d|format!("{}d {}h",d.as_secs()/86400,d.as_secs()%86400/3600)).unwrap_or_else(||"—".into());
                    let status=if owned.contains(&entry.relative) {if zh {"本窗口使用中"}else{"Used by this window"}}
                        else if self.cache_center.candidates.iter().any(|c|c.relative==entry.relative) {if zh {"核查时无引用 · 待整理"}else{"Unreferenced at scan · candidate"}}
                        else {if zh {"保留／未核实"}else{"Retained / unverified"}};
                    let detail=format!("{} · {} · {} {} · {}",entry.category.label(zh),crate::format_size(entry.bytes),if zh {"修改距今"}else{"Modified age"},age,status);
                    ui.add(egui::Label::new(egui::RichText::new(&detail).small().color(pal.text_faint)).truncate()).on_hover_text(detail);
                }
            });
            ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new("cache_file_list_rect"),scroll.inner_rect));
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new(if zh {"仅覆盖所选草稿目录 · 不代表磁盘全部缓存 · 未核实引用的文件不会自动删除"}else{"Selected draft folder only · Not all app caches · Unverified files are retained"}).small().color(pal.text_faint));
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn list_uses_available_page_width_even_with_short_filenames() {
        use eframe::egui;
        let ctx=egui::Context::default();crate::setup_fonts(&ctx);
        let root=tempfile::tempdir().unwrap();std::fs::write(root.path().join("a"),"x").unwrap();
        let mut app=crate::LiteTextApp {scratch_dir:Some(root.path().to_path_buf()),..Default::default()};
        app.cache_center.root=Some(root.path().to_path_buf());
        app.cache_center.result=Some(super::inventory(root.path()));
        let mut right=0.0;
        for _ in 0..3 {
            let _=ctx.run(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(780.0,700.0))),..Default::default()},|ctx|{
                egui::CentralPanel::default().show(ctx,|ui|{right=ui.max_rect().right();app.cache_center_ui(ui,&crate::DARK);});
            });
        }
        let rect=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new("cache_file_list_rect"))).unwrap();
        assert!(rect.width()>700.0,"{rect:?}");
        assert!(right-rect.right()<24.0,"scrollbar must be at page right: {rect:?} / {right}");
    }

    #[test]
    fn completed_move_clears_busy_state_and_filter_remains_clickable(){
        use eframe::egui;
        let ctx=egui::Context::default();crate::setup_fonts(&ctx);let root=tempfile::tempdir().unwrap();
        let mut app=crate::LiteTextApp{scratch_dir:Some(root.path().to_path_buf()),..Default::default()};
        app.cache_center.root=Some(root.path().to_path_buf());app.cache_center.result=Some(super::inventory(root.path()));
        let(tx,rx)=std::sync::mpsc::channel();app.cache_center.cleanup_pending=Some(rx);
        tx.send(super::CleanupResult::Applied(Ok("a/very/long/quarantine/path".repeat(30)))).unwrap();
        let draw=|app:&mut crate::LiteTextApp,events|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(780.0,900.0))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|app.cache_center_ui(ui,&crate::DARK));});
        for _ in 0..4{draw(&mut app,vec![]);}
        assert!(app.cache_center.cleanup_pending.is_none());
        let pos=ctx.data(|d|d.get_temp::<egui::Rect>(egui::Id::new(("cache_action_rect","锁文件")))).unwrap().center();
        for pressed in [true,false]{draw(&mut app,vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()}]);}
        assert_eq!(app.cache_center.filter,Some(super::Category::Lock));
    }

    #[test]
    fn cleanup_selection_has_no_default_items_and_requires_confirmation() {
        let state=super::State::default();
        assert!(state.selected.is_empty());assert!(!state.confirm);assert!(state.cleanup_pending.is_none());
    }

    #[test]
    fn quarantined_content_is_not_listed_as_another_cleanup_candidate(){

        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".litetext-quarantine/batch")).unwrap();
        std::fs::write(root.path().join(".litetext-quarantine/batch/saved.txt"),"recoverable").unwrap();
        std::fs::write(root.path().join("visible.txt"),"active").unwrap();
        let result=super::inventory(root.path());
        assert_eq!(result.files,1);assert_eq!(result.bytes,6);
    }

    #[test]
    fn finder_metadata_is_excluded_from_counts_bytes_and_details(){
        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("edits/window-old")).unwrap();
        std::fs::write(root.path().join(".DS_Store"),"finder metadata").unwrap();
        std::fs::write(root.path().join("edits/window-old/.DS_Store"),"nested").unwrap();
        let result=super::inventory(root.path());
        assert_eq!(result.files,0);assert_eq!(result.bytes,0);assert!(result.entries.is_empty());
        assert!(root.path().join(".DS_Store").exists(),"statistics must not delete");
    }

    #[test]
    fn inventory_counts_without_modifying_user_files(){



        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("edits/window")).unwrap();
        let user=root.path().join("personal.md");std::fs::write(&user,"hello").unwrap();
        std::fs::write(root.path().join("edits/window/recovery.txt"),"abc").unwrap();
        let result=super::inventory(root.path());
        assert_eq!(result.files,2);assert_eq!(result.bytes,8);assert_eq!(result.edits,1);assert_eq!(result.other,1);
        assert_eq!(std::fs::read_to_string(user).unwrap(),"hello");
    }
    #[test]
    fn inventory_separates_locks_and_preserves_relative_details(){
        let root=tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("edits/window-old")).unwrap();
        std::fs::write(root.path().join(".未命名 1.txt.litetext-lock"),[]).unwrap();
        std::fs::write(root.path().join("edits/window-old/.a.litetext-lock"),[]).unwrap();
        std::fs::write(root.path().join("edits/window-old/a.txt"),"draft").unwrap();
        let result=super::inventory(root.path());
        assert_eq!(result.locks,2);assert_eq!(result.edits,1);assert_eq!(result.entries.len(),3);
        assert!(result.entries.iter().all(|e|!e.relative.is_absolute() && e.modified.is_some()));
        assert!(result.entries.iter().any(|e|e.category==super::Category::Edit && e.bytes==5));
    }

    #[cfg(unix)]
    #[test]
    fn inventory_does_not_follow_links_outside_root(){

        let root=tempfile::tempdir().unwrap();let outside=tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("private.txt"),"private").unwrap();
        std::os::unix::fs::symlink(outside.path(),root.path().join("link")).unwrap();
        let result=super::inventory(root.path());assert_eq!(result.files,0);assert_eq!(result.skipped,1);
    }
}
