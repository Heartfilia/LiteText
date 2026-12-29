//! Two viewports onto one tab. Commands always see the active view in EditorState.
use crate::{Lang, LiteTextApp, LoadedFile, Palette, TabAction, ViewMode, editor, i18n::Strings};
use eframe::egui::{self, Context, Id, Rect, Ui, pos2, vec2};
use std::mem::swap;

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Direction {
    Rows,
    Columns,
}

#[derive(Clone)]
pub(crate) struct Split {
    direction: Direction,
    fraction: f32,
    second: bool,
    other: View,
    scroll: Option<[Id; 3]>,
}

#[derive(Clone, Default)]
struct View {
    cursor: Option<egui::text::CCursorRange>,
    selection: Option<(usize, usize)>,
    anchor: Option<usize>,
    cursor_line: usize,
    selected_characters: usize,
    pending_selection: Option<std::ops::Range<usize>>,
    large: crate::large_editor::Viewport,
    minimap: crate::minimap::Preview,
    minimap_rows: Vec<usize>,
    minimap_rows_key: Option<(usize, u64, u32)>,
    composing: bool,
    typing_effects: crate::typing_effects::State,
    multi: crate::multi_edit::State,
    block: Option<crate::block_select::Block>,
    block_carets: Vec<usize>,
    caret_active: bool,
}

impl View {
    fn exchange(&mut self, state: &mut editor::EditorState) {
        macro_rules! exchange {
            ($($field:ident),+) => { $(swap(&mut self.$field, &mut state.$field);)+ };
        }
        exchange!(
            cursor,
            selection,
            anchor,
            cursor_line,
            selected_characters,
            pending_selection,
            minimap,
            minimap_rows,
            minimap_rows_key,
            composing,
            typing_effects,
            multi,
            block,
            block_carets,
            caret_active
        );
        state.large.swap_view(&mut self.large);
    }
}

impl Split {
    pub(crate) fn layout(&self) -> (Direction, f32) {
        (self.direction, self.fraction)
    }

    pub(crate) fn set_fraction(&mut self, fraction: f32) {
        self.fraction = fraction.clamp(0.1, 0.9);
    }

    fn apply_large_edits(&mut self, large: &mut crate::large_editor::State) {
        if let Some(edits) = &mut large.split_edits {
            for (start, removed, inserted) in edits.drain(..) {
                self.shift(start, removed, inserted);
            }
        }
    }

    pub(crate) fn adjust(&mut self, start: usize, removed: &str, inserted: &str) {
        self.shift(start, removed.chars().count(), inserted.chars().count());
    }

    fn shift(&mut self, start: usize, removed: usize, inserted: usize) {
        let other = &mut self.other;
        if let Some(range) = &mut other.cursor {
            for cursor in [&mut range.primary, &mut range.secondary] {
                if cursor.index > start {
                    cursor.index = cursor.index.max(start + removed) - removed + inserted;
                }
            }
        }
        other.large.invalidate(other.cursor);
        other.multi = Default::default();
        other.block = None;
        other.block_carets.clear();
        other.caret_active = false;
        other.selection = None;
        other.anchor = None;
        other.pending_selection = None;
    }
}

// Tab ids count up from zero. The second widget is never a document id.
fn key(id: u64, second: bool) -> u64 {
    if second { !id } else { id }
}

fn native(id: u64) -> Id {
    Id::new("draft_editor").with(id)
}

// egui counts a different cursor on identical text as an undo point. Skip
// those steps on a history key, leaving the actual edit to TextEdit (including
// its normal cursor reveal, marker remapping and revision handling).
fn skip_cursor_steps(ctx: &Context, id: Id, text: &str) {
    if !ctx.memory(|m| m.has_focus(id)) {
        return;
    }
    let Some(redo) = ctx.input(|i| {
        i.events.iter().find_map(|event| {
            if let egui::Event::Key {
                pressed: true,
                key,
                modifiers,
                ..
            } = event
                && modifiers.command
                && !modifiers.alt
                && matches!(key, egui::Key::Z | egui::Key::Y)
            {
                Some(modifiers.shift || *key == egui::Key::Y)
            } else {
                None
            }
        })
    }) else {
        return;
    };
    let Some(mut edit) = egui::TextEdit::load_state(ctx, id) else {
        return;
    };
    let mut current = (
        edit.cursor.char_range().unwrap_or_default(),
        text.to_owned(),
    );
    let mut preview = edit.undoer();
    let mut skip = 0;
    loop {
        let next = if redo {
            preview.redo(&current)
        } else {
            preview.undo(&current)
        };
        let Some(point) = next else {
            return;
        };
        if point.1 != text {
            break;
        }
        current.0 = point.0;
        skip += 1;
    }
    if skip == 0 {
        return;
    }
    drop(preview);
    let mut history = edit.undoer();
    current.0 = edit.cursor.char_range().unwrap_or_default();
    for _ in 0..skip {
        let next = if redo {
            history.redo(&current)
        } else {
            history.undo(&current)
        };
        current.0 = next.unwrap().0;
    }
    edit.cursor.set_char_range(Some(current.0));
    edit.set_undoer(history);
    edit.store(ctx, id);
}

impl LoadedFile {
    pub(crate) fn editor_key(&self) -> u64 {
        key(
            self.id,
            self.editor_state.split.as_ref().is_some_and(|s| s.second),
        )
    }

    fn can_split(&self) -> bool {
        self.view == ViewMode::Text
            && self.draft_text.is_some()
            && !self.is_binary
            && !crate::markdown::is_markdown(self)
    }

    pub(crate) fn check_split(&mut self, ctx: &Context) {
        if self.editor_state.split.is_some() && !self.can_split() {
            self.set_split(ctx, None);
        }
    }

    pub(crate) fn set_split(&mut self, ctx: &Context, direction: Option<Direction>) {
        let second = key(self.id, true);
        if let Some(direction) = direction {
            if !self.can_split() || self.editor_state.split.is_some() {
                return;
            }
            let state = &mut self.editor_state;
            state.large.split_edits = Some(Vec::new());
            let cursor = state
                .large
                .tool_cursor()
                .filter(|_| state.large.active)
                .or(state.cursor);
            let mut other = View {
                cursor,
                ..Default::default()
            };
            other.large.invalidate(cursor);
            // egui clones share the undoer Arc, but retain separate cursor state.
            if !state.large.active {
                let mut edit = egui::TextEdit::load_state(ctx, native(self.id)).unwrap_or_default();
                edit.clone().store(ctx, native(self.id));
                edit.cursor.set_char_range(cursor);
                edit.store(ctx, native(second));
            }
            state.split = Some(Box::new(Split {
                direction,
                fraction: 0.5,
                second: false,
                other,
                scroll: None,
            }));
        } else if let Some(split) = self.editor_state.split.take() {
            self.editor_state.large.split_edits = None;
            if let Some([parent, first, last]) = split.scroll {
                copy_scroll(ctx, if split.second { last } else { first }, parent);
            }
            for name in ["draft_editor", "large_editor"] {
                let from = Id::new(name).with(second);
                let to = Id::new(name).with(self.id);
                if split.second
                    && let Some(edit) = egui::TextEdit::load_state(ctx, from)
                {
                    edit.store(ctx, to);
                    if ctx.memory(|m| m.has_focus(from)) {
                        ctx.memory_mut(|m| m.request_focus(to));
                    }
                }
                ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(from));
            }
            self.editor_state.large.invalidate_window();
        }
    }

    pub(crate) fn split_menu(&self, menu: &mut Ui, zh: bool) -> Option<TabAction> {
        if self.in_table() || !self.can_split() {
            return None;
        }
        let mut action = None;
        if self.editor_state.split.is_some() {
            if menu.button(cancel_label(zh)).clicked() {
                action = Some(TabAction::Split(self.id, None, menu.ctx().clone()));
            }
        } else {
            menu.menu_button(if zh { "分屏" } else { "Split" }, |ui| {
                for (direction, label) in [
                    (Direction::Rows, if zh { "上下" } else { "Top and bottom" }),
                    (Direction::Columns, if zh { "左右" } else { "Side by side" }),
                ] {
                    if ui.button(label).clicked() {
                        action = Some(TabAction::Split(self.id, Some(direction), ui.ctx().clone()));
                        ui.close_menu();
                    }
                }
            });
        }
        action
    }
}

fn cancel_label(zh: bool) -> &'static str {
    if zh { "取消分屏" } else { "Unsplit" }
}

impl Split {
    pub(crate) fn paint_icon(&self, painter: &egui::Painter, hit: Rect, pal: &Palette) {
        let icon = hit.shrink(3.5);
        let stroke = egui::Stroke::new(1.35_f32, pal.accent);
        painter.rect_stroke(icon, 2.0, stroke, egui::StrokeKind::Inside);
        match self.direction {
            Direction::Rows => painter.hline(icon.x_range(), icon.center().y, stroke),
            Direction::Columns => painter.vline(icon.center().x, icon.y_range(), stroke),
        };
    }
}

impl LiteTextApp {
    pub(crate) fn split_icon(
        &self,
        ui: &mut Ui,
        id: u64,
        mut title: Rect,
        pal: &Palette,
    ) -> (Rect, Option<TabAction>) {
        let Some(split) = self
            .files
            .iter()
            .find(|f| f.id == id && !f.in_table())
            .and_then(|f| f.editor_state.split.as_ref())
        else {
            return (title, None);
        };
        let hit = Rect::from_center_size(
            pos2(title.left() + 12.0, title.center().y),
            vec2(20.0, 20.0),
        );
        title.min.x = hit.right();
        let response = ui
            .interact(hit, Id::new(("split_icon", id)), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(cancel_label(self.lang == Lang::ZhCn));
        let painter = ui.painter_at(hit);
        if response.hovered() {
            painter.rect_filled(hit, 4.0, pal.accent.gamma_multiply(0.15));
        }
        split.paint_icon(&painter, hit, pal);
        let mut action = None;
        if response.clicked() {
            let time = ui.input(|i| i.time);
            ui.ctx()
                .data_mut(|d| d.insert_temp(Id::new(("unsplit_at", id)), time));
            action = Some(TabAction::Split(id, None, ui.ctx().clone()));
        }
        response.context_menu(|menu| action = self.tab_context_menu(menu, id));
        (title, action)
    }
}

// The icon disappears on the first click. egui's next double-click would
// otherwise land on the tab behind it and close the document.
pub(crate) fn double_close(response: &egui::Response, id: u64) -> bool {
    if !response.double_clicked() {
        return false;
    }
    let ctx = &response.ctx;
    let delay = ctx.options(|o| o.input_options.max_double_click_delay);
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<f64>(Id::new(("unsplit_at", id))))
        .is_none_or(|at| now - at > delay)
}

fn copy_scroll(ctx: &Context, from: Id, to: Id) {
    egui::scroll_area::State::load(ctx, from)
        .unwrap_or_default()
        .store(ctx, to);
}

pub(crate) fn layout(ui: &mut Ui, file: &mut LoadedFile, pal: &Palette) -> Option<[Rect; 2]> {
    let state = &mut file.editor_state;
    let mut split = state.split.take()?;
    split.apply_large_edits(&mut state.large);
    let bounds = ui.available_rect_before_wrap();
    let axis = usize::from(split.direction == Direction::Rows);
    let length = bounds.size()[axis].max(1.0);
    let minimum = ((if axis == 0 { 145.0 } else { 80.0 }) / length).min(0.5);
    let mut bar = bounds;
    let center = bounds.min[axis] + length * split.fraction.clamp(minimum, 1.0 - minimum);
    bar.min[axis] = center - 3.0;
    bar.max[axis] = center + 3.0;
    let drag = ui
        .interact(
            bar,
            Id::new(("split_bar", file.id)),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(if axis == 0 {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::ResizeVertical
        });
    if drag.double_clicked() {
        split.fraction = 0.5;
        ui.ctx().request_repaint();
    } else if drag.dragged()
        && let Some(pos) = drag.interact_pointer_pos()
    {
        split.fraction = ((pos[axis] - bounds.min[axis]) / length).clamp(minimum, 1.0 - minimum);
    }
    let mut rects = [bounds; 2];
    rects[0].max[axis] = bar.min[axis];
    rects[1].min[axis] = bar.max[axis];
    let ctx = ui.ctx();
    let inactive = usize::from(!split.second);
    if ui.is_enabled()
        && !state.composing
        && !drag.dragged()
        && let Some(pos) =
            ui.input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_pressed()))
        && rects[inactive].contains(pos)
        && ctx.layer_id_at(pos) == Some(ui.layer_id())
    {
        split.other.exchange(state);
        split.second = !split.second;
        ctx.request_repaint();
    }
    let p = ui.painter();
    let color = if drag.hovered() || drag.dragged() {
        pal.accent
    } else {
        pal.text_faint.gamma_multiply(0.45)
    };
    bar.min[axis] = center - 1.0;
    bar.max[axis] = center + 1.0;
    p.rect_filled(bar, 0.0, color);
    state.split = Some(split);
    Some(rects)
}

pub(crate) fn show(
    ui: &mut Ui,
    file: &mut LoadedFile,
    panes: Option<[Rect; 2]>,
    pal: &Palette,
    focus: bool,
    t: &Strings,
) -> bool {
    let text = file.draft_text.as_mut().expect("text buffer");
    let state = &mut file.editor_state;
    let Some(rects) = panes else {
        return editor::show(ui, text, state, file.id, pal, focus, t);
    };
    let split = state.split.as_mut().unwrap();
    let second = split.second;
    let mut children = [false, true].map(|side| {
        let rect = rects[usize::from(side)];
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("split", side))
                .max_rect(rect),
        );
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child
    });
    let scroll = |ui: &Ui, id| ui.make_persistent_id(Id::new(("draft_scroll", id)));
    if split.scroll.is_none() {
        let ids = [
            scroll(ui, file.id),
            scroll(&children[0], file.id),
            scroll(&children[1], !file.id),
        ];
        for id in &ids[1..] {
            copy_scroll(ui.ctx(), ids[0], *id);
        }
        split.scroll = Some(ids);
    }
    let active_key = key(file.id, second);
    let other_key = key(file.id, !second);
    let ctx = ui.ctx();
    if state.tools.find_open {
        ctx.data_mut(|data| {
            if let Some(rect) = data.get_temp::<Rect>(Id::new(("find_overlay_rect", file.id))) {
                data.insert_temp(Id::new(("find_overlay_rect", !file.id)), rect);
            }
        });
    }
    let inactive_id = if state.large.active {
        Id::new("large_editor").with(other_key)
    } else {
        native(other_key)
    };
    ctx.memory_mut(|m| m.surrender_focus(inactive_id));
    if ui.is_enabled() && !state.read_only && !state.large.active && !state.composing && !state.multi.active() {
        skip_cursor_steps(ctx, native(active_key), text);
    }
    if !state.large.active {
        // Configure the shared history only once, even as focus changes sides.
        crate::undo_settings::configure(ctx, native(file.id), text);
    }
    let changed = editor::show(
        &mut children[usize::from(second)],
        text,
        state,
        active_key,
        pal,
        focus,
        t,
    );
    if changed && !state.large.active && crate::large_editor::needs_windowing(text) {
        // The caller must first transfer native history to the windowed editor.
        ctx.request_discard("split editor crossed the large document threshold");
        return true;
    }
    if changed {
        let revision = file.content_revision + u64::from(!state.large.active);
        state.folds.sync(text, (revision, state.large.revision));
    }
    let mut split = state.split.take().unwrap();
    split.apply_large_edits(&mut state.large);
    split.other.exchange(state);
    state.split_peer = true;
    if !state.large.active {
        let mut edit = egui::TextEdit::load_state(ctx, native(other_key)).unwrap_or_default();
        edit.cursor.set_char_range(state.cursor);
        edit.store(ctx, native(other_key));
    }
    let peer_changed = editor::show(
        &mut children[usize::from(!second)],
        text,
        state,
        other_key,
        pal,
        false,
        t,
    );
    state.split_peer = false;
    split.other.exchange(state);
    state.split = Some(split);
    let active = rects[usize::from(second)];
    ui.painter().hline(
        active.x_range(),
        active.top() + 0.5,
        egui::Stroke::new(1.0_f32, pal.accent),
    );
    changed || peer_changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DARK;
    use egui::{Event, PointerButton, Pos2};

    fn setup() -> (Context, LiteTextApp) {
        let ctx = Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp {
            lang: Lang::ZhCn,
            vertical_tabs: false,
            multiline_tabs: false,
            ..Default::default()
        };
        app.new_document();
        (ctx, app)
    }

    fn draw(ctx: &Context, app: &mut LiteTextApp, events: Vec<Event>) -> egui::FullOutput {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 640.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                app.top_bar(ctx, &DARK);
                app.vertical_tab_panel(ctx, &DARK);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let focus = app.focus_editor.take().is_some();
                    if let Some(file) = app.active_mut()
                        && file.view == ViewMode::Text
                    {
                        crate::draft_editor(ui, file, &DARK, focus, Lang::ZhCn);
                    }
                });
            },
        );
        for shape in &output.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                assert!(!t.galley.text().starts_with("🔥 "), "{}", t.galley.text());
            }
        }
        output
    }

    fn click(ctx: &Context, app: &mut LiteTextApp, pos: Pos2, button: PointerButton) {
        for pressed in [true, false] {
            draw(
                ctx,
                app,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }

    fn label(output: &egui::FullOutput, text: &str) -> Option<Pos2> {
        output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() * 0.5),
            _ => None,
        })
    }

    #[test]
    fn context_menu_changes_to_cancel_and_returns_to_split() {
        for (choice, direction) in [("上下", Direction::Rows), ("左右", Direction::Columns)] {
            let (ctx, mut app) = setup();
            let id = app.active_id.unwrap();
            for _ in 0..3 {
                draw(&ctx, &mut app, vec![]);
            }
            let tab = ctx
                .read_response(Id::new("file_tab").with(id))
                .unwrap()
                .rect
                .center();
            click(&ctx, &mut app, tab, PointerButton::Secondary);
            let menu = draw(&ctx, &mut app, vec![]);
            let split = label(&menu, "分屏").unwrap();
            assert!(label(&menu, "取消分屏").is_none());
            draw(&ctx, &mut app, vec![Event::PointerMoved(split)]);
            draw(&ctx, &mut app, vec![]);
            let submenu = draw(&ctx, &mut app, vec![]);
            let pos = label(&submenu, choice).unwrap();
            click(&ctx, &mut app, pos, PointerButton::Primary);
            assert_eq!(
                app.active()
                    .unwrap()
                    .editor_state
                    .split
                    .as_ref()
                    .unwrap()
                    .direction,
                direction
            );
            draw(&ctx, &mut app, vec![]);
            click(&ctx, &mut app, tab, PointerButton::Secondary);
            let menu = draw(&ctx, &mut app, vec![]);
            assert!(label(&menu, "分屏").is_none());
            click(
                &ctx,
                &mut app,
                label(&menu, "取消分屏").unwrap(),
                PointerButton::Primary,
            );
            assert!(app.active().unwrap().editor_state.split.is_none());
            assert_eq!(app.files.len(), 1);
        }
    }

    #[test]
    fn markdown_and_hex_collapse_and_reject_split_even_for_stale_actions() {
        for mode in [
            None,
            Some(crate::markdown::Mode::Live),
            Some(crate::markdown::Mode::Split),
            Some(crate::markdown::Mode::Source),
        ] {
            let (ctx, mut app) = setup();
            let file = app.active_mut().unwrap();
            file.draft_text = Some("# 标题\n".into());
            file.sync_draft();
            let before = file.content_revision;
            let id = file.id;
            file.set_split(&ctx, Some(Direction::Rows));
            assert!(file.editor_state.split.is_some());
            if let Some(mode) = mode {
                file.markdown_mode = mode;
                file.language_override = Some("Markdown".into());
            } else {
                file.view = ViewMode::Hex;
            }
            let output = ctx.run(Default::default(), |ctx| {
                app.top_bar(ctx, &DARK);
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.tab_context_menu(ui, id);
                });
            });
            assert!(label(&output, "分屏").is_none() && label(&output, "取消分屏").is_none());
            app.request_tab_action(TabAction::Split(id, Some(Direction::Columns), ctx.clone()));
            let file = app.active().unwrap();
            assert!(file.editor_state.split.is_none());
            assert_eq!(file.draft_text.as_deref(), Some("# 标题\n"));
            assert_eq!(file.content_revision, before);
        }
    }

    #[test]
    fn icon_click_never_closes_the_tab_including_a_rapid_second_click() {
        for layout in 0..3 {
            for pinned in [false, true] {
                let (ctx, mut app) = setup();
                app.vertical_tabs = layout == 1;
                app.multiline_tabs = layout == 2;
                let id = app.active_id.unwrap();
                if pinned {
                    app.toggle_pin(id);
                }
                app.active_mut()
                    .unwrap()
                    .set_split(&ctx, Some(Direction::Columns));
                app.new_document();
                let active = app.active_id;
                for _ in 0..3 {
                    draw(&ctx, &mut app, vec![]);
                }
                let pos = ctx
                    .read_response(Id::new(("split_icon", id)))
                    .unwrap()
                    .rect
                    .center();
                click(&ctx, &mut app, pos, PointerButton::Primary);
                assert_eq!(app.active_id, active);
                assert!(
                    app.files
                        .iter()
                        .find(|f| f.id == id)
                        .unwrap()
                        .editor_state
                        .split
                        .is_none()
                );
                draw(&ctx, &mut app, vec![]);
                click(&ctx, &mut app, pos, PointerButton::Primary);
                assert_eq!(app.files.len(), 2);
                assert!(app.pending_close.is_none());
            }
        }
    }

    fn history(redo: bool) -> Event {
        Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                command: true,
                shift: redo,
                ..Default::default()
            },
        }
    }

    #[test]
    fn smooth_typing_stays_in_the_focused_pane() {
        use crate::caret_motion::{Feel, tests::positions};
        let (ctx, mut app) = setup();
        // egui counts rapid clicks even across panes. Keep these three
        // gestures as single clicks, all within the previous glide.
        ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.0);
        Feel::Smooth.publish(&ctx);
        let file = app.active_mut().unwrap();
        let id = file.id;
        file.draft_text = Some("sample text".into());
        file.sync_draft();
        file.set_split(&ctx, Some(Direction::Columns));
        for _ in 0..3 {
            draw(&ctx, &mut app, vec![]);
        }
        for side in [id, !id, id] {
            let rect = ctx.read_response(native(side)).unwrap().rect;
            let pos = rect.min + vec2(12.0, 9.0);
            click(&ctx, &mut app, pos, PointerButton::Primary);
            let (x, at) = positions(&draw(&ctx, &mut app, vec![]));
            assert_eq!(x, at);
            assert!(rect.x_range().contains(at));
            let (start, end) = positions(&draw(&ctx, &mut app, vec![Event::Text("a".into())]));
            assert!(
                start == at && end > at,
                "side={side}, {at} → {start} / {end}"
            );
        }
    }

    #[test]
    fn both_panes_edit_one_buffer_and_undo_across_focus_changes() {
        for large in [false, true] {
            for direction in [Direction::Rows, Direction::Columns] {
                let (ctx, mut app) = setup();
                let file = app.active_mut().unwrap();
                let id = file.id;
                let original =
                    "first line\r\nsecond line\r\n".repeat(if large { 12000 } else { 100 });
                file.draft_text = Some(original.clone());
                file.sync_draft();
                file.set_split(&ctx, Some(direction));
                for _ in 0..3 {
                    draw(&ctx, &mut app, vec![]);
                }
                let points = [id, !id].map(|key| {
                    let editor = Id::new(if large {
                        "large_editor"
                    } else {
                        "draft_editor"
                    })
                    .with(key);
                    ctx.read_response(editor).unwrap().rect.min + vec2(12.0, 9.0)
                });
                assert!(points[0].distance(points[1]) > 200.0);
                click(
                    &ctx,
                    &mut app,
                    points[1] + vec2(0.0, 35.0),
                    PointerButton::Primary,
                );
                assert_eq!(app.active().unwrap().editor_key(), !id);
                draw(&ctx, &mut app, vec![Event::Text("汉".into())]);
                let edited = app.active().unwrap().draft_text.clone().unwrap();
                assert_eq!(edited.matches('汉').count(), 1);
                assert_eq!(edited.replace('汉', ""), original);
                let second = app.active().unwrap().editor_state.cursor.unwrap();
                for _ in 0..75 {
                    draw(&ctx, &mut app, vec![]);
                }
                click(&ctx, &mut app, points[0], PointerButton::Primary);
                assert_eq!(app.active().unwrap().editor_key(), id);
                assert_ne!(app.active().unwrap().editor_state.cursor, Some(second));
                draw(&ctx, &mut app, vec![history(false)]);
                assert!(
                    app.active().unwrap().draft_text.as_ref() == Some(&original),
                    "undo large={large}"
                );
                draw(&ctx, &mut app, vec![history(true)]);
                assert!(
                    app.active().unwrap().draft_text.as_ref() == Some(&edited),
                    "redo large={large}"
                );
                draw(&ctx, &mut app, vec![Event::Text("好".into())]);
                let text = app.active().unwrap().draft_text.as_ref().unwrap();
                assert_eq!(text.matches('好').count(), 1);
                assert!(
                    text.replace('好', "") == edited,
                    "second input large={large}"
                );
                file_unsplit(&ctx, &mut app, id);
            }
        }
    }

    fn file_unsplit(ctx: &Context, app: &mut LiteTextApp, id: u64) {
        let cursor = app.active().unwrap().editor_state.cursor;
        app.request_tab_action(TabAction::Split(id, None, ctx.clone()));
        draw(ctx, app, vec![]);
        assert_eq!(app.active().unwrap().editor_state.cursor, cursor);
        assert_eq!(app.files.len(), 1);
        assert!(app.pending_close.is_none());
    }

    #[test]
    fn second_view_keeps_scroll_and_cursor_on_unsplit_and_survives_whole_document_edits() {
        for large in [false, true] {
            let (ctx, mut app) = setup();
            let file = app.active_mut().unwrap();
            let id = file.id;
            let source = "a中b\r\n".repeat(if large { 40000 } else { 500 });
            file.draft_text = Some(source.clone());
            file.sync_draft();
            file.editor_state.pending_selection = Some(0..0);
            file.set_split(&ctx, Some(Direction::Columns));
            for _ in 0..3 {
                draw(&ctx, &mut app, vec![]);
            }
            let geometry = |key| {
                ctx.data(|d| {
                    d.get_temp::<(Id, egui::Vec2, Rect)>(Id::new(("editor_scroll_geometry", key)))
                })
                .unwrap()
            };
            let first = geometry(id);
            let second = geometry(!id);
            assert_ne!(first.0, second.0);
            click(&ctx, &mut app, second.2.center(), PointerButton::Primary);
            assert_eq!(app.active().unwrap().editor_key(), !id);
            let at = source.chars().count() - 3;
            app.active_mut().unwrap().editor_state.pending_selection = Some(at..at);
            for _ in 0..35 {
                draw(&ctx, &mut app, vec![]);
            }
            assert!(geometry(!id).1.y > 100.0);
            assert_eq!(geometry(id).1.y, first.1.y);
            let before = geometry(!id).1;
            file_unsplit(&ctx, &mut app, id);
            assert!((geometry(id).1.y - before.y).abs() < 2.0);
            app.active_mut()
                .unwrap()
                .set_split(&ctx, Some(Direction::Columns));
            for _ in 0..3 {
                draw(&ctx, &mut app, vec![]);
            }
            crate::text_tools::replace_range(
                app.active_mut().unwrap(),
                &ctx,
                0..source.len(),
                "尾".into(),
            );
            for _ in 0..3 {
                draw(&ctx, &mut app, vec![]);
            }
            let file = app.active().unwrap();
            assert_eq!(file.draft_text.as_deref(), Some("尾"));
            assert_eq!(
                file.editor_state
                    .split
                    .as_ref()
                    .unwrap()
                    .other
                    .cursor
                    .unwrap()
                    .primary
                    .index,
                1
            );
        }
    }
}
