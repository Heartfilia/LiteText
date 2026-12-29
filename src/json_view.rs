//! Read-only tree and structural comparison of revision-bound working copies.
mod model;
#[cfg(test)]
mod tests;
use crate::tool_ui::{self, Icon, Panel};
use crate::{Lang, LiteTextApp, LoadedFile, Palette, ViewMode, egui};
use model::{Difference, Tree};
use std::sync::mpsc;

pub(crate) fn title(zh: bool, compare: bool) -> &'static str {
    match (zh, compare) {
        (true, false) => "JSON 树形视图",
        (false, false) => "JSON tree",
        (true, true) => "JSON 结构化对比",
        (false, true) => "Compare JSON structure",
    }
}

pub(crate) fn available(f: &LoadedFile) -> bool {
    !f.is_binary && f.view == ViewMode::Text && f.draft_text.is_some()
}

#[derive(Clone, Copy)]
struct Version {
    id: u64,
    revision: u64,
    large: u64,
}

impl Version {
    fn of(file: &LoadedFile) -> Self {
        Self {
            id: file.id,
            revision: file.content_revision,
            large: file.editor_state.large.revision,
        }
    }
    fn matches(self, file: &LoadedFile) -> bool {
        available(file)
            && self.id == file.id
            && self.revision == file.content_revision
            && self.large == file.editor_state.large.revision
    }
}

struct Snapshot {
    left: Tree,
    right: Option<Tree>,
    changes: Vec<Difference>,
    counts: [usize; 3],
    visible: Vec<usize>,
}

impl Snapshot {
    fn build(a: String, b: Option<String>) -> Result<Self, String> {
        let left = Tree::parse(a).map_err(|e| format!("左侧 / Left: {e}"))?;
        let right = b
            .map(Tree::parse)
            .transpose()
            .map_err(|e| format!("右侧 / Right: {e}"))?;
        let changes = right
            .as_ref()
            .map_or_else(Vec::new, |tree| model::compare(&left, tree));
        let mut counts = [0; 3];
        for change in &changes {
            counts[change.kind()] += 1;
        }
        let visible = if right.is_some() {
            (0..changes.len()).collect()
        } else {
            left.visible()
        };
        Ok(Self {
            left,
            right,
            changes,
            counts,
            visible,
        })
    }

    fn node(&self, selected: usize, right: bool) -> Option<(&Tree, usize)> {
        if let Some(other) = &self.right {
            let change = self.changes.get(selected)?;
            if right {
                Some((other, change.1?))
            } else {
                Some((&self.left, change.0?))
            }
        } else if !right && selected < self.left.nodes.len() {
            Some((&self.left, selected))
        } else {
            None
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    open: bool,
    compare: bool,
    ids: [Option<u64>; 2],
    versions: Vec<Version>,
    pending: Option<mpsc::Receiver<Result<Snapshot, String>>>,
    result: Option<Snapshot>,
    selected: Option<usize>,
    filters: [bool; 3],
    error: String,
    reset_scroll: bool,
}

impl State {
    pub(crate) fn release_source(&mut self, id: u64) {
        if self.versions.iter().any(|v| v.id == id) {
            self.clear();
            self.error = "来源标签已关闭，请重新选择 / Source closed; select another tab".into();
        }
    }

    fn clear(&mut self) {
        self.pending = None;
        self.result = None;
        self.selected = None;
        self.error.clear();
        self.versions.clear();
        self.filters = [true; 3];
        self.reset_scroll = true;
    }

    fn start(&mut self, app: &LiteTextApp, ctx: &egui::Context) -> Result<(), String> {
        self.clear();
        if self.compare && self.ids[0] == self.ids[1] {
            return Err("请选择两个不同的文本标签 / Choose two different text tabs".into());
        }
        let mut sources = Vec::new();
        for id in self.ids.iter().take(if self.compare { 2 } else { 1 }) {
            let file = app
                .files
                .iter()
                .find(|f| Some(f.id) == *id && available(f))
                .ok_or("请选择文本标签 / Select a text tab")?;
            let text = file.draft_text.as_deref().unwrap();
            if text.len() > model::MAX_BYTES {
                return Err("每侧最多 8 MiB / 8 MiB per side".into());
            }
            self.versions.push(Version::of(file));
            sources.push(text);
        }
        let a = sources[0].to_owned();
        let b = sources.get(1).map(|s| s.to_string());
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("json-structure".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _ = tx.send(Snapshot::build(a, b));
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some(rx);
        Ok(())
    }

    fn valid(&self, app: &LiteTextApp) -> bool {
        self.versions
            .iter()
            .all(|v| app.files.iter().any(|file| v.matches(file)))
    }

    fn poll(&mut self) {
        let Some(rx) = &self.pending else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(snapshot)) => self.result = Some(snapshot),
            Ok(Err(e)) => self.error = e,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = "JSON 任务中止 / JSON worker stopped".into()
            }
        }
        self.pending = None;
    }

    fn reveal(&self, app: &mut LiteTextApp, n: usize, right: bool) -> Result<(), String> {
        let stale = "来源已变化，请刷新 / Source changed; refresh";
        if !self.valid(app) {
            return Err(stale.into());
        }
        let (tree, id) = self
            .result
            .as_ref()
            .and_then(|s| s.node(n, right))
            .ok_or(stale)?;
        let version = self.versions[usize::from(right)];
        let index = app
            .files
            .iter()
            .position(|file| version.matches(file))
            .ok_or(stale)?;
        let start = tree.source[..tree.nodes[id].span.start].chars().count();
        crate::advanced_search::select_match(
            app,
            index,
            start..start + tree.raw(id).chars().count(),
        )
    }
}

impl LiteTextApp {
    pub(crate) fn open_json_view(&mut self, ctx: &egui::Context, compare: bool) {
        if self.shortcuts_blocked() || !self.active().is_some_and(available) {
            return;
        }
        let other = self
            .files
            .iter()
            .find(|f| Some(f.id) != self.active_id && available(f))
            .map(|f| f.id);
        let mut state = State {
            open: true,
            compare,
            ids: [self.active_id, other],
            ..Default::default()
        };
        if !compare && let Err(e) = state.start(self, ctx) {
            state.error = e;
        }
        self.json_view = state;
        ctx.request_repaint();
    }

    pub(crate) fn json_view_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.json_view.open || self.shortcuts_blocked() {
            return;
        }
        let mut state = std::mem::take(&mut self.json_view);
        state.poll();
        let zh = self.lang == Lang::ZhCn;
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let mut jump = None;
        let icon = if state.compare {
            Icon::Compare
        } else {
            Icon::Tree
        };
        let subtitle = if state.compare {
            t(
                "按字段对比两个标签的工作副本",
                "Compare the current contents of two tabs by field",
            )
        } else {
            t(
                "只读浏览  ·  展开节点，复制路径或原值",
                "Read-only  ·  Explore nodes and copy paths or values",
            )
        };
        let panel = Panel::new(
            egui::Id::new(("json-view", state.compare)),
            title(zh, state.compare),
            icon,
            [810., 530.],
        )
        .subtitle(subtitle);
        let exit = panel.show(ctx, pal, zh, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut changed = false;
                    for i in 0..if state.compare { 2 } else { 1 } {
                        let side = match (state.compare, i) {
                            (false, _) => "",
                            (_, 0) => t("左侧", "Left"),
                            _ => t("右侧", "Right"),
                        };
                        changed |= tool_ui::source_picker(ui, self, side, &mut state.ids[i], available);
                    }
                    if changed {
                        state.clear();
                    }
                    if state.pending.is_some() {
                        ui.spinner();
                    }
                    let button = if state.compare {
                        t("比较 / 刷新", "Compare / refresh")
                    } else {
                        t("刷新", "Refresh")
                    };
                    let run = tool_ui::primary(ui, pal, state.pending.is_none(), button).clicked();
                    if (run || changed && !state.compare) && let Err(e) = state.start(self, ctx) {
                        state.error = e;
                    }
                });
                if !state.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &state.error);
                }
                if !state.valid(self) && (state.result.is_some() || state.pending.is_some()) {
                    ui.colored_label(
                        tool_ui::ink(pal.bg_panel, pal.recovery_pending),
                        t("来源已变化，请刷新。", "Source changed; refresh to continue."),
                    );
                    return;
                }
                if state.compare {
                    tool_ui::hint(ui, pal, t(
                        "忽略对象字段顺序，数组按下标、重复键按出现次序比较。数字按原文比较。",
                        "Object order ignored. Arrays by index, duplicate keys by occurrence, numbers by spelling.",
                    ));
                }
                if state.result.is_none() && state.pending.is_none() && state.error.is_empty() {
                    let prompt = if state.compare {
                        t("选择左右两个标签，点击「比较 / 刷新」", "Choose two tabs and select Compare / refresh")
                    } else {
                        t("选择标签以浏览 JSON", "Select a tab to explore its JSON")
                    };
                    tool_ui::empty(ui, pal, icon, prompt);
                }
                jump = state.rows(ui, pal, zh);
            });
        if let Some((n, right)) = jump {
            if let Err(e) = state.reveal(self, n, right) {
                state.error = e;
            }
            ctx.request_repaint();
        }
        if exit.closed {
            if exit.back {
                self.text_processing
                    .return_to(crate::text_processing::Page::Json);
            }
        } else {
            self.json_view = state;
        }
    }
}

impl State {
    fn rows(&mut self, ui: &mut egui::Ui, pal: &Palette, zh: bool) -> Option<(usize, bool)> {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let snapshot = self.result.as_mut()?;
        let mut jump = None;
        let colors =
            [pal.recovery_backed_up, pal.danger, pal.accent].map(|c| tool_ui::ink(pal.bg_panel, c));
        ui.horizontal_wrapped(|ui| {
            if self.compare {
                let mut changed = false;
                for (i, name) in [
                    t("新增", "Added"),
                    t("删除", "Removed"),
                    t("修改", "Changed"),
                ]
                .iter()
                .enumerate()
                {
                    changed |= ui
                        .toggle_value(
                            &mut self.filters[i],
                            egui::RichText::new(format!("{name} {}", snapshot.counts[i]))
                                .color(colors[i]),
                        )
                        .changed();
                }
                if changed {
                    snapshot.visible = (0..snapshot.changes.len())
                        .filter(|&n| self.filters[snapshot.changes[n].kind()])
                        .collect();
                    self.selected = None;
                    self.reset_scroll = true;
                }
                if snapshot.changes.is_empty() {
                    tool_ui::emphasis(ui, t("结构相同", "No differences"));
                }
            } else {
                for (expand, label) in [
                    (true, t("展开全部", "Expand all")),
                    (false, t("收起全部", "Collapse all")),
                ] {
                    if ui.button(label).clicked() {
                        for node in &mut snapshot.left.nodes {
                            node.expanded = expand;
                        }
                        snapshot.visible = snapshot.left.visible();
                        self.selected = None;
                        self.reset_scroll = true;
                    }
                }
                tool_ui::hint(
                    ui,
                    pal,
                    format!("{} {}", snapshot.left.nodes.len(), t("个节点", "nodes")),
                );
            }
            tool_ui::hint(ui, pal, t("双击定位原文", "Double-click to reveal"));
        });
        // Keep this toolbar in the same place before and after the first click.
        ui.horizontal_wrapped(|ui| {
            let selected = self.selected;
            let node = |right| selected.and_then(|n| snapshot.node(n, right));
            let current = node(false).or_else(|| node(true));
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(t("复制路径", "Copy path")),
                )
                .clicked()
                && let Some((tree, id)) = current
            {
                ui.ctx().copy_text(tree.path(id, false));
            }
            for right in [false, true]
                .into_iter()
                .take(if self.compare { 2 } else { 1 })
            {
                let target = node(right);
                let (copy, reveal) = if !self.compare {
                    (t("复制原值", "Copy raw value"), t("定位", "Reveal"))
                } else if right {
                    (t("复制右值", "Copy right"), t("定位右侧", "Reveal right"))
                } else {
                    (t("复制左值", "Copy left"), t("定位左侧", "Reveal left"))
                };
                if ui
                    .add_enabled(target.is_some(), egui::Button::new(copy))
                    .clicked()
                    && let Some((tree, id)) = target
                {
                    ui.ctx().copy_text(tree.raw(id).to_owned());
                }
                if ui
                    .add_enabled(target.is_some(), egui::Button::new(reveal))
                    .clicked()
                {
                    jump = selected.map(|n| (n, right));
                }
            }
        });
        ui.separator();
        if snapshot.visible.is_empty() {
            tool_ui::empty(
                ui,
                pal,
                Icon::Compare,
                if snapshot.changes.is_empty() {
                    t(
                        "两个文档的 JSON 结构相同",
                        "Both documents have the same JSON structure",
                    )
                } else {
                    t("当前筛选下没有差异", "No changes match these filters")
                },
            );
            return None;
        }
        let height = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&egui::TextStyle::Monospace));
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("json_nodes")
            .auto_shrink([false, false]);
        ui.spacing_mut().item_spacing.y = 1.;
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let mut toggle = None;
        scroll.show_rows(ui, height, snapshot.visible.len(), |ui, range| {
            for i in range {
                let n = snapshot.visible[i];
                // One allocation per virtual row. Both the disclosure button and
                // the label are left-aligned within that same row, even on resize.
                let (mut rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), height),
                    egui::Sense::hover(),
                );
                let (label, color, right) = if let Some(other) = &snapshot.right {
                    let change = snapshot.changes[n];
                    let (tree, id) = snapshot.node(n, change.0.is_none()).unwrap();
                    let path = tree.path(id, true);
                    let old = change
                        .0
                        .map_or_else(|| "—".into(), |k| snapshot.left.value(k));
                    let new = change.1.map_or_else(|| "—".into(), |k| other.value(k));
                    (
                        format!(
                            "{} {path}    {old}  →  {new}",
                            ["+", "−", "~"][change.kind()]
                        ),
                        colors[change.kind()],
                        change.1.is_some(),
                    )
                } else {
                    let tree = &snapshot.left;
                    let node = &tree.nodes[n];
                    let indent = (node.depth as f32 * 14.).min(ui.available_width() * 0.45);
                    if indent > 0. {
                        ui.painter().vline(
                            rect.left() + indent - 4.,
                            rect.y_range(),
                            ui.visuals().widgets.noninteractive.bg_stroke,
                        );
                    }
                    rect.min.x += indent;
                    if tree.branch(n) {
                        let mut icon = rect;
                        icon.max.x = icon.min.x + 21.;
                        let btn = ui.interact(
                            icon,
                            ui.id().with(("json_toggle", n)),
                            egui::Sense::click(),
                        );
                        if btn.hovered() {
                            ui.painter().rect_filled(icon, 3., pal.bg_elevated);
                        }
                        ui.painter_at(icon).text(
                            icon.center(),
                            egui::Align2::CENTER_CENTER,
                            if node.expanded { "−" } else { "+" },
                            egui::FontId::monospace(15.),
                            colors[2],
                        );
                        if btn.clicked() {
                            toggle = Some(n);
                        }
                    }
                    rect.min.x += 22.;
                    (
                        format!("{}: {}", tree.name(n), tree.value(n)),
                        tool_ui::ink(pal.bg_panel, pal.text_main),
                        false,
                    )
                };
                let response =
                    ui.interact(rect, ui.id().with(("json_row", n)), egui::Sense::click());
                let painter = ui.painter_at(rect);
                let selected = self.selected == Some(n);
                let bg = if selected {
                    crate::opaque_tint(pal.bg_panel, pal.accent, 0.18)
                } else if response.hovered() || response.has_focus() {
                    crate::opaque_tint(pal.bg_panel, pal.accent, 0.09)
                } else {
                    pal.bg_panel
                };
                if bg != pal.bg_panel {
                    painter.rect_filled(rect, 5, bg);
                }
                painter.text(
                    rect.left_center() + egui::vec2(4., 0.),
                    egui::Align2::LEFT_CENTER,
                    &label,
                    egui::FontId::monospace(13.),
                    tool_ui::ink(bg, color),
                );
                let response = response.on_hover_text(label);
                if response.clicked() {
                    self.selected = Some(n);
                }
                if response.double_clicked() {
                    jump = Some((n, right));
                }
            }
        });
        if let Some(n) = toggle {
            snapshot.left.nodes[n].expanded ^= true;
            snapshot.visible = snapshot.left.visible();
            self.selected = Some(n);
        }
        jump
    }
}
