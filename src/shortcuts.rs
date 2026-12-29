//! One source of truth for the default keymap and its settings reference.
use crate::{Lang, LiteTextApp, Palette, TabAction, ViewMode, tr};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum Action {
    New,
    Open,
    Save,
    Close,
    NextTab,
    PreviousTab,
    ReopenClosed,
    Settings,
    ZoomIn,
    ZoomOut,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    DeleteLine,
    Comment,
    Find,
    FocusReplace,
    NextMatch,
    PreviousMatch,
    Replace,
    ReplaceAll,
    Count,
    HexCase,
    DimZeros,
    Ascii,
    Invisible,
    Palette,
    MarkdownBold,
    MarkdownItalic,
    MarkdownCode,
    MarkdownLink,
    SaveAs,
    GoToLine,
    SelectNextOccurrence,
    SelectAllOccurrences,
    MoveLineUp,
    MoveLineDown,
    DuplicateLineUp,
    DuplicateLineDown,
    ToggleBookmark,
    PreviousBookmark,
    NextBookmark,
    NavigateBack,
    NavigateForward,
    FolderSearch,
    SaveAll,
}

pub(crate) const ACTIONS: &[Action] = &[
    Action::New,
    Action::Open,
    Action::Save,
    Action::Close,
    Action::NextTab,
    Action::PreviousTab,
    Action::ReopenClosed,
    Action::Settings,
    Action::ZoomIn,
    Action::ZoomOut,
    Action::Undo,
    Action::Redo,
    Action::Cut,
    Action::Copy,
    Action::Paste,
    Action::SelectAll,
    Action::DeleteLine,
    Action::Comment,
    Action::Find,
    Action::FocusReplace,
    Action::NextMatch,
    Action::PreviousMatch,
    Action::Replace,
    Action::ReplaceAll,
    Action::Count,
    Action::HexCase,
    Action::DimZeros,
    Action::Ascii,
    Action::Invisible,
    Action::Palette,
    Action::MarkdownBold,
    Action::MarkdownItalic,
    Action::MarkdownCode,
    Action::MarkdownLink,
    Action::SaveAs,
    Action::GoToLine,
    Action::SelectNextOccurrence,
    Action::SelectAllOccurrences,
    Action::MoveLineUp,
    Action::MoveLineDown,
    Action::DuplicateLineUp,
    Action::DuplicateLineDown,
    Action::ToggleBookmark,
    Action::PreviousBookmark,
    Action::NextBookmark,
    Action::NavigateBack,
    Action::NavigateForward,
    Action::FolderSearch,
    Action::SaveAll,
];

impl Action {
    pub(crate) fn binding(self) -> KeyboardShortcut {
        self.binding_for(cfg!(target_os = "macos"))
    }

    pub(crate) fn binding_for(self, mac: bool) -> KeyboardShortcut {
        use Action::*;
        let command = Modifiers::COMMAND;
        let shift = command | Modifiers::SHIFT;
        let tool = command | Modifiers::ALT;
        let (modifiers, key) = match self {
            New => (command, Key::N),
            Open => (command, Key::O),
            Save => (command, Key::S),
            SaveAs => (shift, Key::S),
            SaveAll => (tool, Key::S),
            Close => (command, Key::W),
            ReopenClosed => (shift, Key::T),
            Settings => (command, Key::Comma),
            ZoomIn => (command, Key::Plus),
            ZoomOut => (command, Key::Minus),
            NextTab => (Modifiers::CTRL, Key::Tab),
            PreviousTab => (Modifiers::CTRL | Modifiers::SHIFT, Key::Tab),
            Undo => (command, Key::Z),
            Redo => (shift, Key::Z),
            Cut => (command, Key::X),
            Copy => (command, Key::C),
            Paste => (command, Key::V),
            SelectAll => (command, Key::A),
            DeleteLine => (command, if mac { Key::Backspace } else { Key::Y }),
            Comment => (command, Key::Slash),
            SelectNextOccurrence => (command, Key::D),
            SelectAllOccurrences => (shift, Key::L),
            MoveLineUp => (Modifiers::ALT, Key::ArrowUp),
            MoveLineDown => (Modifiers::ALT, Key::ArrowDown),
            DuplicateLineUp => (Modifiers::ALT | Modifiers::SHIFT, Key::ArrowUp),
            DuplicateLineDown => (Modifiers::ALT | Modifiers::SHIFT, Key::ArrowDown),
            Find => (command, Key::F),
            FolderSearch => (shift, Key::F),
            GoToLine => (command, Key::G),
            FocusReplace => (tool, Key::F),
            NextMatch => (Modifiers::NONE, Key::F3),
            ToggleBookmark => (command, Key::F2),
            PreviousBookmark => (Modifiers::SHIFT, Key::F2),
            NextBookmark => (Modifiers::NONE, Key::F2),
            NavigateBack => (tool, Key::ArrowLeft),
            NavigateForward => (tool, Key::ArrowRight),
            PreviousMatch => (Modifiers::SHIFT, Key::F3),
            Replace => (tool, Key::Enter),
            ReplaceAll => (tool | Modifiers::SHIFT, Key::Enter),
            // C/X/V are intercepted as clipboard events by egui-winit even with
            // extra modifiers. Command also prevents Option+Z inserting text on macOS.
            Count => (tool, Key::K),
            HexCase => (tool, Key::U),
            DimZeros => (tool, Key::Num0),
            Ascii => (tool, Key::A),
            Invisible => (tool, Key::I),
            Palette => (shift, Key::P),
            MarkdownBold => (command, Key::B),
            MarkdownItalic => (command, Key::I),
            MarkdownCode => (command, Key::Backtick),
            MarkdownLink => (command, Key::K),
        };
        KeyboardShortcut::new(modifiers, key)
    }

    fn group(self) -> usize {
        use Action::*;
        match self {
            New | Open | Save | SaveAs | SaveAll | Close | NextTab | PreviousTab | ReopenClosed
            | Settings | ZoomIn | ZoomOut => 0,
            Undo | Redo | Cut | Copy | Paste | SelectAll | DeleteLine | Comment
            | SelectNextOccurrence | SelectAllOccurrences | MoveLineUp | MoveLineDown
            | DuplicateLineUp | DuplicateLineDown => 1,
            Find | FolderSearch | FocusReplace | NextMatch | PreviousMatch | Replace | ReplaceAll | Count
            | GoToLine | ToggleBookmark | PreviousBookmark | NextBookmark => 2,
            HexCase | DimZeros | Ascii | Invisible => 3,
            Palette | NavigateBack | NavigateForward => 0,
            MarkdownBold | MarkdownItalic | MarkdownCode | MarkdownLink => 4,
        }
    }

    pub(crate) fn label(self, lang: Lang) -> String {
        use Action::*;
        let t = tr(lang);
        let zh = lang == Lang::ZhCn;
        let label = match self {
            ToggleBookmark => crate::editing::Command::Bookmark.label(zh),
            PreviousBookmark => crate::editing::Command::Previous.label(zh),
            NextBookmark => crate::editing::Command::Next.label(zh),
            NavigateBack | NavigateForward => crate::navigation::label(zh, self == NavigateForward),
            FolderSearch => if zh { "文件夹搜索" } else { "Find in folder" },
            New => t.new_file,
            Open => t.open_file,
            Save => t.save,
            SaveAs => t.save_as,
            SaveAll => if zh { "全部保存" } else { "Save all" },
            Close => t.close,
            ReopenClosed => {
                if zh {
                    "恢复最近关闭的标签"
                } else {
                    "Reopen closed tab"
                }
            }
            Settings => t.settings,
            ZoomIn => {
                if zh {
                    "放大工作区"
                } else {
                    "Zoom in workspace"
                }
            }
            ZoomOut => {
                if zh {
                    "缩小工作区"
                } else {
                    "Zoom out workspace"
                }
            }
            Find => t.find_replace,
            GoToLine => t.go_to_line,
            Replace => t.replace,
            ReplaceAll => t.replace_all,
            Count => t.count_matches,
            HexCase => t.hex_case,
            DimZeros => t.dim_zeros,
            Ascii => t.toggle_ascii,
            Invisible => t.show_invisible,
            Palette => {
                if zh {
                    "命令面板"
                } else {
                    "Command palette"
                }
            }
            NextTab => {
                if zh {
                    "下一个标签页"
                } else {
                    "Next tab"
                }
            }
            PreviousTab => {
                if zh {
                    "上一个标签页"
                } else {
                    "Previous tab"
                }
            }
            Undo => {
                if zh {
                    "撤销"
                } else {
                    "Undo"
                }
            }
            Redo => {
                if zh {
                    "重做"
                } else {
                    "Redo"
                }
            }
            Cut => {
                if zh {
                    "剪切"
                } else {
                    "Cut"
                }
            }
            MarkdownBold => {
                if zh {
                    "加粗（**文字**）"
                } else {
                    "Bold (**text**)"
                }
            }
            MarkdownItalic => {
                if zh {
                    "斜体（*文字*）"
                } else {
                    "Italic (*text*)"
                }
            }
            MarkdownCode => {
                if zh {
                    "行内代码（`代码`）"
                } else {
                    "Inline code (`code`)"
                }
            }
            MarkdownLink => {
                if zh {
                    "插入链接"
                } else {
                    "Insert link"
                }
            }
            Copy => t.copy,
            Paste => {
                if zh {
                    "粘贴"
                } else {
                    "Paste"
                }
            }
            SelectAll => {
                if zh {
                    "全选"
                } else {
                    "Select all"
                }
            }
            SelectNextOccurrence => if zh { "追加选中下一处相同内容" } else { "Add next occurrence" },
            SelectAllOccurrences => if zh { "选中全部相同内容" } else { "Select all occurrences" },
            MoveLineUp => if zh { "上移行" } else { "Move line up" },
            MoveLineDown => if zh { "下移行" } else { "Move line down" },
            DuplicateLineUp => if zh { "向上复制行" } else { "Duplicate line up" },
            DuplicateLineDown => if zh { "向下复制行" } else { "Duplicate line down" },
            DeleteLine => {
                if zh {
                    "整行删除"
                } else {
                    "Delete line"
                }
            }
            Comment => {
                if zh {
                    "切换注释"
                } else {
                    "Toggle comment"
                }
            }
            FocusReplace => {
                if zh {
                    "聚焦替换输入框"
                } else {
                    "Focus replacement"
                }
            }
            NextMatch => {
                if zh {
                    "下一个匹配"
                } else {
                    "Next match"
                }
            }
            PreviousMatch => {
                if zh {
                    "上一个匹配"
                } else {
                    "Previous match"
                }
            }
        };
        label.to_owned()
    }

    fn native_edit(self) -> bool {
        matches!(
            self,
            Self::Undo | Self::Redo | Self::Cut | Self::Copy | Self::Paste | Self::SelectAll
        )
    }
}

type Overrides = std::collections::BTreeMap<Action, Option<KeyboardShortcut>>;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Keymap {
    // Missing = default, null = unbound; old serialized bindings remain compatible.
    #[serde(deserialize_with = "load_overrides")]
    overrides: Overrides,
}

fn load_overrides<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Overrides, D::Error> {
    use serde::Deserialize;
    let mut overrides = Overrides::deserialize(de)?;
    // Older preferences may already use a newly introduced default. Leave its
    // original owner alone and show the new action as unbound in settings.
    for action in [Action::SaveAs, Action::SaveAll, Action::GoToLine, Action::FolderSearch].into_iter().chain(crate::multi_edit::ACTIONS) {
        if !overrides.contains_key(&action)
            && overrides
                .values()
                .flatten()
                .any(|&b| equivalent(b, action.binding()))
        {
            overrides.insert(action, None);
        }
    }
    Ok(overrides)
}

impl Keymap {
    pub(crate) fn has_conflicts(&self) -> bool {
        ACTIONS
            .iter()
            .any(|&action| self.conflict(action).is_some())
    }

    pub(crate) fn binding(&self, action: Action) -> Option<KeyboardShortcut> {
        self.overrides
            .get(&action)
            .copied()
            .unwrap_or_else(|| Some(action.binding()))
    }

    fn set(&mut self, action: Action, binding: KeyboardShortcut) -> Result<(), Action> {
        if let Some(other) = ACTIONS.iter().copied().find(|other| {
            *other != action
                && self
                    .binding(*other)
                    .is_some_and(|current| equivalent(current, binding))
        }) {
            return Err(other);
        }
        if equivalent(binding, action.binding()) {
            self.overrides.remove(&action);
        } else {
            self.overrides.insert(action, Some(binding));
        }
        Ok(())
    }

    fn conflict(&self, action: Action) -> Option<Action> {
        let binding = self.binding(action)?;
        ACTIONS.iter().copied().find(|other| {
            *other != action && self.binding(*other).is_some_and(|b| equivalent(b, binding))
        })
    }

    fn clear(&mut self, action: Action) {
        self.overrides.insert(action, None);
    }
}

/// The live editor owns Markdown input consumption. The app publishes its
/// configuration each frame, so an explicitly cleared binding stays disabled.
pub(crate) fn context_binding(ctx: &egui::Context, action: Action) -> Option<KeyboardShortcut> {
    ctx.data(|d| d.get_temp::<Keymap>(egui::Id::new("app_shortcut_keymap")))
        .map_or_else(|| Some(action.binding()), |keymap| keymap.binding(action))
}

// Logical '+' / Shift+'=' and '?' / Shift+'/' vary with keyboard layout.
fn normalized(mut binding: KeyboardShortcut) -> KeyboardShortcut {
    if matches!(binding.logical_key, Key::Equals | Key::Plus) {
        binding.logical_key = Key::Plus;
        binding.modifiers.shift = false;
    }
    if binding.logical_key == Key::Slash && binding.modifiers.shift {
        binding.logical_key = Key::Questionmark;
    }
    if binding.logical_key == Key::Questionmark {
        binding.modifiers.shift = false;
    }
    binding
}

fn equivalent(a: KeyboardShortcut, b: KeyboardShortcut) -> bool {
    let a = normalized(a);
    let b = normalized(b);
    a.logical_key == b.logical_key && a.modifiers.matches_exact(b.modifiers)
}

fn event_matches(
    event: &egui::Event,
    binding: impl Into<Option<KeyboardShortcut>>,
    current: Modifiers,
) -> bool {
    let Some(binding) = binding.into() else {
        return false;
    };
    let candidate = match event {
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => KeyboardShortcut::new(*modifiers, *key),
        egui::Event::Copy => KeyboardShortcut::new(current, Key::C),
        egui::Event::Cut => KeyboardShortcut::new(current, Key::X),
        egui::Event::Paste(_) => KeyboardShortcut::new(current, Key::V),
        _ => return false,
    };
    equivalent(candidate, binding)
}

/// Exact modifiers avoid Shift+F3 also firing F3, or tool chords firing Save/Copy.
#[cfg(test)]
pub(crate) fn take(ctx: &egui::Context, action: Action) -> bool {
    take_binding(ctx, action.binding())
}

pub(crate) fn take_binding(
    ctx: &egui::Context,
    binding: impl Into<Option<KeyboardShortcut>>,
) -> bool {
    let Some(binding) = binding.into() else {
        return false;
    };
    let mut found = false;
    ctx.input_mut(|input| {
        let current_modifiers = input.modifiers;
        input.events.retain(|event| {
            let matches = event_matches(event, binding, current_modifiers);
            found |= matches && !matches!(event, egui::Event::Key { repeat: true, .. });
            !matches
        });
        if found && !binding.modifiers.command && !binding.modifiers.ctrl {
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Text(_)));
        }
    });
    found
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SaveRequest {
    id: u64,
    save_as: bool,
}

// Rendered Markdown and search inputs don't share the source editor's
// composing flag. Remember the IME owner between preedit and commit events.
pub(crate) fn ime_busy(ctx: &egui::Context) -> bool {
    let id = egui::Id::new("shortcut_ime_owner");
    let focus = ctx.memory(|m| m.focused());
    let mut owner = ctx
        .data(|d| d.get_temp::<egui::Id>(id))
        .filter(|&o| Some(o) == focus);
    let mut busy = owner.is_some();
    ctx.input(|i| {
        // Editor previews can consume the events before the idle-save tick.
        for event in &i.raw.events {
            if let egui::Event::Ime(ime) = event {
                busy = true;
                owner = match ime {
                    egui::ImeEvent::Enabled | egui::ImeEvent::Preedit(_) => focus,
                    egui::ImeEvent::Disabled | egui::ImeEvent::Commit(_) => None,
                };
            }
        }
    });
    ctx.data_mut(|d| match owner {
        Some(owner) => d.insert_temp(id, owner),
        None => d.remove::<egui::Id>(id),
    });
    busy
}

impl LiteTextApp {
    pub(crate) fn zoom_workspace(&mut self, delta: f32, ctx: &egui::Context) {
        self.workspace_font_size = (self.workspace_font_size + delta).round().clamp(
            crate::MIN_WORKSPACE_FONT_SIZE,
            crate::MAX_WORKSPACE_FONT_SIZE,
        );
        ctx.request_repaint();
    }

    pub(crate) fn capture_shortcut(&mut self, ctx: &egui::Context) {
        let Some(action) = self.shortcut_recording else {
            return;
        };
        let events = ctx.input_mut(|i| {
            let mut events = Vec::new();
            i.events.retain(|event| {
                if matches!(
                    event,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                ) {
                    events.push(event.clone());
                    false
                } else {
                    true
                }
            });
            events
        });
        for event in events {
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat: false,
                ..
            } = event
            {
                if key == Key::Escape {
                    self.shortcut_recording = None;
                    self.shortcut_error = None;
                    self.shortcut_conflict = None;
                    break;
                }
                if matches!(key, Key::Delete | Key::Backspace)
                    && modifiers.matches_exact(Modifiers::NONE)
                {
                    self.shortcut_keys.clear(action);
                    self.shortcut_recording = None;
                    self.shortcut_error = None;
                    self.shortcut_conflict = None;
                    break;
                }
                let mut modifiers = modifiers;
                if modifiers.command {
                    modifiers.ctrl = false;
                    modifiers.mac_cmd = false;
                }
                match self
                    .shortcut_keys
                    .set(action, normalized(KeyboardShortcut::new(modifiers, key)))
                {
                    Ok(()) => {
                        self.shortcut_recording = None;
                        self.shortcut_error = None;
                        self.shortcut_conflict = None;
                    }
                    Err(other) => {
                        self.shortcut_conflict = Some((action, other));
                        self.shortcut_error = Some(format!(
                            "{}: {}",
                            if self.lang == Lang::ZhCn {
                                "按键已用于"
                            } else {
                                "Already assigned to"
                            },
                            other.label(self.lang)
                        ))
                    }
                }
                break;
            }
            // Clipboard keys are translated before reaching us on desktop.
            let key = match event {
                egui::Event::Copy => Some(Key::C),
                egui::Event::Cut => Some(Key::X),
                egui::Event::Paste(_) => Some(Key::V),
                _ => None,
            };
            if let Some(key) = key {
                let mut modifiers = ctx.input(|i| i.modifiers);
                if modifiers.command {
                    modifiers.ctrl = false;
                    modifiers.mac_cmd = false;
                }
                match self
                    .shortcut_keys
                    .set(action, KeyboardShortcut::new(modifiers, key))
                {
                    Ok(()) => {
                        self.shortcut_recording = None;
                        self.shortcut_error = None;
                        self.shortcut_conflict = None;
                    }
                    Err(other) => {
                        self.shortcut_conflict = Some((action, other));
                        self.shortcut_error = Some(format!(
                            "{}: {}",
                            if self.lang == Lang::ZhCn {
                                "按键已用于"
                            } else {
                                "Already assigned to"
                            },
                            other.label(self.lang)
                        ))
                    }
                }
                break;
            }
        }
    }

    pub(crate) fn shortcuts_blocked(&self) -> bool {
        self.show_settings
            || self.command_palette.open
            || self.text_diff.open
            || self.external_diff.open
            || self.rename_draft.is_some()
            || self.restoring()
            || !self.open_errors.is_empty() && !self.opening_files()
            || self.pending_batch.is_some()
            || self.pending_search.is_some()
            || self.encoding_task.is_some()
            || self.reload_blocks_ui()
            || self.save_failure.is_some()
            || self.plugin_error.is_some()
            || self.pending_close.is_some()
            || self.pending_window_close
            || self.pending_save.is_some()
            || self.inspector_popup.is_some()
    }

    /// Status-bar menus only change highlighting, input mode or a reversible
    /// conversion. A read-only background search or the floating value popup
    /// must not silently make them unclickable; dialogs and in-flight file
    /// operations still do.
    pub(crate) fn status_controls_blocked(&self) -> bool {
        self.show_settings
            || self.text_diff.open
            || self.external_diff.open
            || self.rename_draft.is_some()
            || self.restoring()
            || !self.open_errors.is_empty() && !self.opening_files()
            || self.pending_batch.is_some()
            || self.encoding_task.is_some()
            || self.reload_blocks_ui()
            || self.save_failure.is_some()
            || self.plugin_error.is_some()
            || self.pending_close.is_some()
            || self.pending_window_close
            || self.pending_save.is_some()
    }

    pub(crate) fn go_to_line(&mut self, ctx: &egui::Context) {
        if !self.shortcuts_blocked()
            && let Some(file) = self.active_mut()
            && file.view == ViewMode::Text
            && file.draft_text.is_some()
        {
            file.leave_table();
            crate::text_tools::focus_jump_line(file, ctx);
            self.focus_editor = None;
        }
    }

    /// Never apply a deferred shortcut to another tab or over a new dialog.
    pub(crate) fn finish_shortcut_save(&mut self, ctx: &egui::Context, save: Option<SaveRequest>) {
        let Some(save) = save else { return };
        if self.active_id != Some(save.id) || self.shortcuts_blocked() || !self.finish_table_cell(ctx, true) {
            return;
        }
        if save.save_as {
            self.save_as();
        } else {
            self.save_file(save.id);
        }
        ctx.request_repaint();
    }

    /// Defer both save commands so this frame's editor input is included.
    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) -> Option<SaveRequest> {
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("projected_edit_blocked"))).is_some() {
            self.io_error = Some(if self.lang == Lang::ZhCn {
                "编辑范围包含未显示的内容，已取消这次编辑。请重新定位光标后重试。"
            } else {
                "Edit canceled because the range includes hidden text. Reposition the caret and try again."
            }.into());
        }
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("multi_paste_limit"))).is_some() {
            self.io_error = Some(if self.lang == Lang::ZhCn {
                "多光标粘贴总量超过 128 MiB，未更改文档。"
            } else {
                "Multi-cursor paste exceeds 128 MiB. Document unchanged."
            }.into());
        }
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("app_keymap_managed"), true);
            d.insert_temp(
                egui::Id::new("app_shortcut_keymap"),
                self.shortcut_keys.clone(),
            );
        });
        let composing = ime_busy(ctx) || self.active().is_some_and(|f| f.editor_state.composing);
        if self.shortcuts_blocked() {
            return None;
        }
        if !self.finish_table_cell(ctx, false) {
            return None;
        }
        if self
            .active()
            .is_some_and(|file| !file.in_table() && (file.editor_state.block.is_some() || file.editor_state.caret_active))
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if let Some(file) = self.active_mut() {
                file.editor_state.block = None;
                file.editor_state.block_carets.clear();
                file.editor_state.caret_active = false;
            }
            ctx.request_repaint();
            return None;
        }
        if self.active().is_some_and(|file| {
            !file.in_table() && (file.editor_state.tools.pen.is_some() || file.editor_state.tools.pen_menu)
        }) && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if let Some(file) = self.active_mut() {
                file.editor_state.tools.pen = None;
                file.editor_state.tools.pen_menu = false;
            }
            ctx.request_repaint();
        }
        let mut save = None;
        for &action in ACTIONS {
            if action == Action::NextBookmark && self.active().is_some_and(|file| file.in_table()) {
                continue; // F2 belongs to the selected cell.
            }
            // These remain owned by the focused TextEdit, including settings inputs.
            if action.native_edit() || action.group() == 4 {
                continue;
            }
            let text = self
                .active()
                .is_some_and(|f| f.view == ViewMode::Text && f.draft_text.is_some());
            let hex = self
                .active()
                .is_some_and(|f| f.view == ViewMode::Hex && f.disk.unavailable.is_none());
            if (action.group() == 2 && action != Action::FolderSearch
                || matches!(action, Action::DeleteLine | Action::Comment))
                && !text
            {
                continue;
            }
            if action.group() == 3 && !hex {
                continue;
            }
            if matches!(action, Action::DeleteLine | Action::Comment)
                && (composing || self.active().is_some_and(|f| f.in_table()) || ctx.memory(|m| m.any_popup_open())
                    || !self.active().is_some_and(|file| {
                        crate::multi_edit::focused(file, ctx)
                            || (file.editor_state.selection.is_some()
                                && ctx.memory(|m| m.focused().is_none()))
                    }))
            {
                continue;
            }
            if crate::multi_edit::ACTIONS.contains(&action) {
                if !composing && !ctx.memory(|m| m.any_popup_open())
                    && self.active().is_some_and(|file| crate::multi_edit::focused(file, ctx))
                    && take_binding(ctx, self.shortcut_keys.binding(action))
                {
                    self.run_multi_edit(ctx, action);
                }
                continue;
            }
            if composing && action == Action::Save {
                // Consume a custom binding as well, so that e.g. Backspace
                // cannot turn a blocked save into a deletion in TextEdit.
                take_binding(ctx, self.shortcut_keys.binding(action));
                continue;
            }
            if matches!(action, Action::GoToLine | Action::FolderSearch | Action::SaveAs | Action::SaveAll | Action::PreviousBookmark
                | Action::NextBookmark | Action::ToggleBookmark | Action::NavigateBack | Action::NavigateForward)
                && (composing || ctx.memory(|m| m.any_popup_open()))
            {
                continue;
            }
            if !take_binding(ctx, self.shortcut_keys.binding(action)) {
                continue;
            }
            // Save runs after TextEdit so keystrokes arriving with the shortcut are included.
            if !matches!(action, Action::Save | Action::SaveAs | Action::SaveAll)
                && !self.finish_table_cell(ctx, true)
            {
                return None;
            }
            use Action::*;
            match action {
                ZoomIn => self.zoom_workspace(1.0, ctx),
                ZoomOut => self.zoom_workspace(-1.0, ctx),
                New => self.new_document(),
                ReopenClosed => self.reopen_closed_tab(),
                Open => self.open_dialog(),
                SaveAll => self.request_save_all(),
                Save | SaveAs => {
                    save = self.active_id.map(|id| SaveRequest {
                        id,
                        save_as: action == SaveAs,
                    });
                }
                GoToLine => self.go_to_line(ctx),
                FolderSearch => self.open_folder_search(),
                NavigateBack | NavigateForward => self.navigate(ctx, action == NavigateForward),
                ToggleBookmark | PreviousBookmark | NextBookmark => {
                    let cmd = match action {
                        ToggleBookmark => crate::editing::Command::Bookmark,
                        PreviousBookmark => crate::editing::Command::Previous,
                        _ => crate::editing::Command::Next,
                    };
                    if let Some(id) = self.active_id {self.editing_command(ctx, id, cmd);}
                }
                Close => {
                    if let Some(id) = self.active_id {
                        self.request_tab_action(TabAction::Close(id));
                    }
                }
                Settings => {
                    self.show_settings = true;
                    self.shortcuts_page = false;
                    self.workspace_theme_page = false;
                }
                NextTab | PreviousTab => {
                    if let Some(pos) = self.files.iter().position(|f| Some(f.id) == self.active_id)
                    {
                        let next =
                            (pos + if action == NextTab {
                                1
                            } else {
                                self.files.len() - 1
                            }) % self.files.len();
                        self.active_id = Some(self.files[next].id);
                        self.focus_editor = self.active_id;
                        self.selection = None;
                        self.drag_anchor = None;
                    }
                }
                DeleteLine | Comment => {
                    if let Some(file) = self.active_mut() {
                        crate::line_commands::apply(file, ctx, action == Comment);
                    }
                }
                Palette => self.open_command_palette(),
                HexCase => self.hex_upper = !self.hex_upper,
                DimZeros => self.dim_zeros = !self.dim_zeros,
                Ascii => self.show_ascii = !self.show_ascii,
                Invisible => self.show_invisible = !self.show_invisible,
                _ => {
                    if let Some(file) = self.active_mut() {
                        match action {
                            Find | FocusReplace => {
                                file.leave_table();
                                if action == Find
                                    && !file.editor_state.tools.find_open
                                    && let Some(cursor) = file.editor_state.cursor
                                    && cursor.primary.index != cursor.secondary.index
                                    && let Some(text) = file.draft_text.as_deref()
                                {
                                    let start = cursor.primary.index.min(cursor.secondary.index);
                                    let end = cursor.primary.index.max(cursor.secondary.index);
                                    let byte = |index| {
                                        if file.editor_state.large.active
                                            && file.editor_state.large.indexed_len
                                                == Some(text.len())
                                        {
                                            file.editor_state.large.byte_for_char(text, index)
                                        } else {
                                            crate::text_tools::byte_at(text, index)
                                        }
                                    };
                                    file.editor_state.tools.query = text
                                        .get(byte(start)..byte(end))
                                        .unwrap_or_default()
                                        .to_owned();
                                }
                                file.editor_state.tools.find_open = true;
                                file.editor_state.tools.focus_find = Some(action == FocusReplace);
                            }
                            NextMatch | PreviousMatch | Replace | ReplaceAll | Count => {
                                let preview = file.in_table();
                                file.leave_table();
                                file.editor_state.tools.find_open = true;
                                if preview && matches!(action, Replace | ReplaceAll) {
                                    file.editor_state.tools.focus_find = Some(true);
                                    file.editor_state.tools.pending_action = None;
                                    ctx.request_repaint();
                                    continue;
                                }
                                file.editor_state.tools.pending_action = Some(match action {
                                    PreviousMatch => 1,
                                    NextMatch => 2,
                                    Replace => 3,
                                    ReplaceAll => 4,
                                    _ => 5,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
            ctx.request_repaint();
            if self.shortcuts_blocked() {
                break;
            }
        }
        if !self.shortcuts_blocked() {
            self.remap_edit_keys(ctx);
            if self.active().is_some_and(|f| f.in_table()) {
                return save;
            }
            let mode = self.tab_mode;
            if let Some(file) = self.active_mut().filter(|f| !f.editor_state.read_only && !f.editor_state.multi.active()) {
                crate::indentation::handle_tab(file, ctx, mode);
            }
            if let Some(file) = self
                .active()
                .filter(|f| f.view == ViewMode::Text && !f.is_binary)
            {
                let id = egui::Id::new(if file.editor_state.large.active {
                    "large_editor"
                } else {
                    "draft_editor"
                })
                .with(file.editor_key());
                if !file.editor_state.caret_active && file.editor_state.block.is_none() {
                    self.tab_mode.remap(ctx, id);
                }
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("multicaret_tab_mode"), self.tab_mode)
                });
            }
        }
        save
    }

    fn remap_edit_keys(&self, ctx: &egui::Context) {
        let (events, modifiers) = ctx.input_mut(|i| (std::mem::take(&mut i.events), i.modifiers));
        let paste_id = egui::Id::new("shortcut_paste_requested");
        let now = ctx.input(|i| i.time);
        let waiting = ctx
            .data(|d| d.get_temp::<f64>(paste_id))
            .is_some_and(|deadline| now <= deadline);
        let native = [
            Action::Undo,
            Action::Redo,
            Action::Cut,
            Action::Copy,
            Action::Paste,
            Action::SelectAll,
        ];
        let mut output = Vec::new();
        let mut consumed_typing = false;
        for event in events {
            // A requested paste returns asynchronously, potentially after key release.
            if matches!(event, egui::Event::Paste(_))
                && (waiting || !modifiers.command && !modifiers.ctrl)
            {
                ctx.data_mut(|d| d.remove::<f64>(paste_id));
                output.push(event);
                continue;
            }
            if let Some(action) = native.iter().copied().find(|action| {
                event_matches(&event, self.shortcut_keys.binding(*action), modifiers)
            }) {
                let binding = self.shortcut_keys.binding(action).expect("matched binding");
                consumed_typing |= !binding.modifiers.command && !binding.modifiers.ctrl;
                match action {
                    Action::Copy => output.push(egui::Event::Copy),
                    Action::Cut => output.push(egui::Event::Cut),
                    Action::Paste => {
                        if matches!(event, egui::Event::Paste(_)) {
                            output.push(event);
                        } else {
                            ctx.data_mut(|d| d.insert_temp(paste_id, now + 5.0));
                            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        }
                    }
                    _ => {
                        let b = action.binding();
                        output.push(egui::Event::Key {
                            key: b.logical_key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: b.modifiers,
                        });
                    }
                }
            } else if ACTIONS.iter().copied().any(|action| {
                action.group() == 4
                    && event_matches(&event, self.shortcut_keys.binding(action), modifiers)
            }) || (!native
                .iter()
                .any(|action| event_matches(&event, action.binding(), modifiers))
                && !event_matches(
                    &event,
                    KeyboardShortcut::new(Modifiers::COMMAND, Key::Y),
                    modifiers,
                ))
            {
                output.push(event);
            }
        }
        if consumed_typing {
            output.retain(|event| !matches!(event, egui::Event::Text(_)));
        }
        ctx.input_mut(|i| i.events = output);
    }

    fn control_options(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        use crate::{TabCloseMode, scroll_motion::Feel};
        let zh = self.lang == Lang::ZhCn;
        let t = tr(self.lang);
        ui.spacing_mut().item_spacing.y = crate::SETTINGS_ROW_GAP;
        let modes = [
            TabCloseMode::DoubleClick,
            TabCloseMode::MiddleClick,
            TabCloseMode::DoubleOrMiddle,
            TabCloseMode::Button,
            TabCloseMode::ButtonOrDouble,
            TabCloseMode::ButtonOrMiddle,
        ];
        let feel = if zh { "滚动手感" } else { "Scrolling" };
        let speed = if zh { "滚动速度" } else { "Scroll speed" };
        let motion = if zh { "界面动效" } else { "Interface motion" };
        let measure = |label: &str| {
            ui.painter()
                .layout_no_wrap(label.into(), egui::FontId::proportional(13.), pal.text_main)
                .size().x
        };
        let label_width = [t.close_tab_mode, feel, speed, motion]
            .into_iter().map(measure).fold(0.0_f32, f32::max);
        let width = modes.iter()
            .map(|mode| measure(mode.label(self.lang)) + 56.)
            .fold(230.0_f32, f32::max)
            .min(ui.available_width());
        let rows = ControlRows { label_width, width, pal };
        let hint = if zh {
            "仅作用于普通标签，固定标签不受影响。"
        } else {
            "Applies to regular tabs. Pinned tabs stay protected."
        };
        rows.row(ui, t.close_tab_mode, hint, |ui| {
            rows.select(ui, "settings_tab_close_mode", &mut self.tab_close_mode,
                modes.map(|mode| (mode.label(self.lang), mode)));
        });
        let hint = if zh {
            "经典沿用原有手感。丝滑让滚轮逐渐减速，触控板跟随系统惯性。"
        } else {
            "Classic keeps the original feel. Smooth eases wheel steps and follows trackpad momentum."
        };
        rows.row(ui, feel, hint, |ui| {
            rows.select(ui, "settings_scroll_feel", &mut self.scrolling.feel, [
                (if zh { "经典" } else { "Classic" }, Feel::Classic),
                (if zh { "丝滑" } else { "Smooth" }, Feel::Smooth),
            ]);
        });
        let hint = if zh {
            "调整每次滚动正文的距离。点击百分比恢复 100%。"
        } else {
            "Adjust how far the document scrolls. Click the percentage to reset to 100%."
        };
        rows.row(ui, speed, hint, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().interact_size.y = 24.;
                ui.spacing_mut().button_padding = egui::vec2(5., 2.);
                let label = format!("{}%", self.scrolling.speed);
                let reset = ui
                    .add_sized([50., 24.], egui::Button::new(label).frame(false))
                    .on_hover_text(if zh { "恢复为 100%" } else { "Reset to 100%" });
                if reset.clicked() {
                    self.scrolling.speed = 100;
                }
                ui.spacing_mut().slider_width =
                    width - reset.rect.width() - ui.spacing().item_spacing.x;
                ui.visuals_mut().selection.bg_fill = pal.accent;
                let slider = ui.add(
                    egui::Slider::new(&mut self.scrolling.speed, 50..=200)
                        .step_by(10.)
                        .show_value(false)
                        .trailing_fill(true),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("settings_scroll_speed"), (slider.rect, reset.rect))
                });
                slider.on_hover_text(format!("{}%", self.scrolling.speed));
            });
        });
        let hint = if zh {
            "切换标签、悬停菜单和按钮时显示短暂过渡。"
        } else {
            "Animate tab changes and hover effects on menus and buttons."
        };
        rows.row(ui, motion, hint, |ui| {
            if rows.select(ui, "settings_ui_motion", &mut self.ui_motion, [
                (if zh { "关闭" } else { "Off" }, false),
                (if zh { "开启" } else { "On" }, true),
            ]) {
                crate::ui_motion::publish(ui.ctx(), self.ui_motion);
            }
        });
    }

    fn shortcut_options(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let t = tr(self.lang);
        let zh = self.lang == Lang::ZhCn;
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(t.shortcuts).size(15.).strong());
            let reset = ui.button(if zh { "恢复默认快捷键" } else { "Reset shortcuts" });
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("shortcut_reset_rect"), reset.rect));
            if reset.clicked() {
                self.shortcut_keys = Keymap::default();
                self.shortcut_recording = None;
                self.shortcut_error = None;
                self.shortcut_conflict = None;
            }
        });
        ui.label(egui::RichText::new(t.shortcuts_desc).size(13.0).color(pal.text_faint));
        ui.label(egui::RichText::new(if zh {
            "快捷键全局去重：即使作用于不同视图，也不能重复分配。Markdown 快捷键仅实时视图中正在编辑的正文／标题生效，代码块及输入法组合输入期间不生效。"
        } else {
            "Bindings must be unique globally, even across different views. Markdown shortcuts apply only to edited prose/headings in Live view, not code blocks or IME composition."
        }).small().color(pal.text_faint));
    }

    pub(crate) fn shortcuts_ui(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let zh = self.lang == Lang::ZhCn;
        // Recording feedback must stay visible even at the bottom of the list.
        if let Some(action) = self.shortcut_recording {
            ui.label(
                egui::RichText::new(format!(
                    "{} · {}",
                    action.label(self.lang),
                    if zh {
                        "输入新快捷键；Delete 清空，Esc 取消"
                    } else {
                        "Press new keys; Delete clears, Esc cancels"
                    }
                ))
                .color(pal.accent),
            );
        }
        if let Some(error) = &self.shortcut_error {
            ui.label(egui::RichText::new(error).color(pal.danger));
        }
        let groups = if zh {
            ["文件与标签页", "基础编辑", "查找替换", "Markdown 实时编辑"]
        } else {
            [
                "Files & tabs",
                "Editing",
                "Find & replace",
                "Markdown live editing",
            ]
        };
        // Two cards per row at most: three columns made the page (and every
        // label/control pair inside a card) unnecessarily wide on large screens.
        let scroll = egui::ScrollArea::vertical()
            .id_salt("shortcuts_scroll")
            .auto_shrink([false, true])
            .max_height(ui.available_height().max(80.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::settings_card(ui, pal, |ui| self.control_options(ui, pal));
                ui.add_space(6.0);
                self.shortcut_options(ui, pal);
                let columns = if ui.available_width() >= 660.0 { 2 } else { 1 };
                ui.spacing_mut().item_spacing = egui::vec2(16.0, 12.0);
                for start in (0..groups.len()).step_by(columns) {
                    ui.columns(columns, |uis| {
                        for (column, ui) in uis.iter_mut().enumerate() {
                            let group = start + column;
                            if group >= groups.len() {
                                continue;
                            }
                            let card = crate::ui_material::card(pal)
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    let actual_group = if group == 3 { 4 } else { group };
                                    let group_conflict = ACTIONS.iter().copied().any(|action| {
                                        action.group() == actual_group
                                            && (self.shortcut_conflict.is_some_and(|(a, b)| a == action || b == action)
                                                || self.shortcut_keys.conflict(action).is_some())
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(groups[group])
                                                .size(14.0)
                                                .strong()
                                                .color(pal.accent),
                                        );
                                        if group_conflict {
                                            ui.label(egui::RichText::new(if zh { "● 冲突" } else { "● Conflict" }).color(pal.danger))
                                                .on_hover_text(if zh { "此分组含快捷键冲突，检查红圈标记的按键" } else { "This group has shortcut conflicts; check the red-outlined bindings" });
                                        }
                                    });
                                    ui.add_space(6.0);
                                    for &action in ACTIONS.iter().filter(|a| a.group() == if group == 3 { 4 } else { group }) {
                                        let binding = self.shortcut_keys.binding(action);
                                        if shortcut_row(
                                            ui,
                                            action,
                                            binding,
                                            self.shortcut_recording == Some(action),
                                            self.shortcut_conflict.and_then(|(a, b)| {
                                                if a == action { Some(b) } else if b == action { Some(a) } else { None }
                                            }).or_else(|| self.shortcut_keys.conflict(action)),
                                            self.lang,
                                            pal,
                                        ) {
                                            self.shortcut_recording = Some(action);
                                            self.shortcut_error = None;
                                            self.shortcut_conflict = None;
                                        }
                                    }
                                });
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::new(("shortcut_card", group)),
                                    card.response.rect,
                                )
                            });
                        }
                    });
                }
            });
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("shortcut_scroll_geometry"),
                (scroll.inner_rect, scroll.content_size),
            );
        });
    }
}

/// Keep the four controls aligned and put the explanations beside them only
/// when there is room. The label tooltip is also available on small screens.
struct ControlRows<'a> {
    label_width: f32,
    width: f32,
    pal: &'a Palette,
}

impl ControlRows<'_> {
    fn select<T: Copy + PartialEq + 'static, const N: usize>(
        &self,
        ui: &mut egui::Ui,
        id: &str,
        value: &mut T,
        options: [(&str, T); N],
    ) -> bool {
        let selected = options.iter().find(|(_, v)| v == value).unwrap().0;
        let options = options.into_iter().map(|(s, v)| (s.to_owned(), v)).collect();
        if let Some(picked) = crate::dropdown(ui, self.pal, egui::Id::new(id), selected.into(), options, self.width) {
            *value = picked;
            ui.ctx().request_repaint();
            return true;
        }
        false
    }

    fn row(&self, ui: &mut egui::Ui, title: &str, hint: &str, draw: impl FnOnce(&mut egui::Ui)) {
        let available = ui.available_width();
        let stacked = self.label_width + self.width + 18. > available;
        let layout = if stacked {
            egui::Layout::top_down(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Center)
        };
        ui.allocate_ui_with_layout(egui::vec2(available, crate::SETTINGS_ROW_HEIGHT), layout, |ui| {
            let label = ui.label(egui::RichText::new(title).size(13.)).on_hover_text(hint);
            #[cfg(test)]
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("control_label", title)), label.rect));
            if !stacked {
                ui.add_space(self.label_width - label.rect.width() + 10.);
            }
            ui.allocate_ui_with_layout(
                egui::vec2(self.width, crate::SETTINGS_ROW_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                draw,
            );
            if !stacked && ui.available_width() >= 260. {
                ui.add(egui::Label::new(egui::RichText::new(hint).size(12.).color(self.pal.text_faint)).wrap());
            }
        });
    }
}

/// Keyboard legends, not internal English enum names. Keep Enter/Delete readable.
fn key_legend(key: Key, mac: bool) -> &'static str {
    match key {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::Tab => "⇥",
        Key::Escape => "⎋",
        Key::Backspace => {
            if mac {
                "Delete"
            } else {
                "⌫"
            }
        }
        Key::Space => "␣",
        Key::Home => "↖",
        Key::End => "↘",
        Key::PageUp => "⇞",
        Key::PageDown => "⇟",
        Key::Quote => "'",
        Key::Minus => "-",
        _ => key.symbol_or_name(),
    }
}

fn shortcut_row(
    ui: &mut egui::Ui,
    action: Action,
    shortcut: Option<KeyboardShortcut>,
    selected: bool,
    conflict: Option<Action>,
    lang: Lang,
    pal: &Palette,
) -> bool {
    let mac = ui.ctx().os() == egui::os::OperatingSystem::Mac;
    let mut keys = Vec::new();
    if let Some(shortcut) = shortcut {
        if shortcut.modifiers.command {
            keys.push(if mac { "⌘" } else { "Ctrl" });
        } else if shortcut.modifiers.ctrl {
            keys.push("Ctrl");
        }
        if shortcut.modifiers.alt {
            keys.push(if mac { "⌥" } else { "Alt" });
        }
        if shortcut.modifiers.shift {
            keys.push("⇧");
        }
        keys.push(key_legend(shortcut.logical_key, mac));
    }
    let font = egui::FontId::proportional(13.0);
    let widths: Vec<_> = keys
        .iter()
        .map(|key| {
            (ui.painter()
                .layout_no_wrap((*key).to_owned(), font.clone(), pal.text_main)
                .size()
                .x
                + 12.0)
                .max(24.0)
        })
        .collect();
    let key_width = if keys.is_empty() {
        96.0
    } else {
        widths.iter().sum::<f32>() + keys.len().saturating_sub(1) as f32 * 6.0
    };
    let label_width = (ui.available_width() - key_width - 14.0).max(40.0);
    let label = ui
        .painter()
        .layout(action.label(lang), font.clone(), pal.text_main, label_width);
    let height = label.size().y.max(26.0);
    let (row, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let label_rect = egui::Rect::from_min_size(
        row.left_center() - egui::vec2(0.0, label.size().y / 2.0),
        label.size(),
    );
    ui.painter().galley(label_rect.min, label, pal.text_main);
    let mut x = row.right() - key_width;
    let button = ui
        .interact(
            egui::Rect::from_min_max(egui::pos2(x, row.top()), row.max),
            ui.id().with(action),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if lang == Lang::ZhCn {
            "点击修改快捷键"
        } else {
            "Click to change binding"
        });
    let button = if let Some(other) = conflict {
        button.on_hover_text(format!(
            "{}: {} · {}",
            if lang == Lang::ZhCn {
                "快捷键冲突"
            } else {
                "Shortcut conflicts with"
            },
            other.label(lang),
            if lang == Lang::ZhCn {
                if other.group() == 4 {
                    "Markdown 实时编辑；按全局去重规则拒绝"
                } else {
                    "全局去重规则；不同视图也不可重复"
                }
            } else if other.group() == 4 {
                "Markdown Live editing; rejected by global uniqueness rule"
            } else {
                "Global uniqueness rule, including different views"
            },
        ))
    } else {
        button
    };
    button.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            action.label(lang),
        )
    });
    let selected = selected || button.clicked();
    let binding_rect = egui::Rect::from_min_max(egui::pos2(x, row.top()), row.max);
    if selected || button.hovered() || keys.is_empty() {
        ui.painter().rect_filled(
            binding_rect.expand(2.0),
            5.0,
            if selected {
                pal.accent.gamma_multiply(0.18)
            } else {
                pal.bg_inset
            },
        );
        ui.painter().rect_stroke(
            binding_rect.expand(2.0),
            5.0,
            egui::Stroke::new(
                if selected { 1.5_f32 } else { 1.0_f32 },
                if selected {
                    pal.accent
                } else {
                    pal.text_faint.gamma_multiply(0.25)
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
    if conflict.is_some() {
        ui.painter().rect_stroke(
            binding_rect.expand(5.0_f32),
            8.0_f32,
            egui::Stroke::new(5.0_f32, pal.danger.gamma_multiply(0.18)),
            egui::StrokeKind::Outside,
        );
        ui.painter().rect_stroke(
            binding_rect.expand(4.0_f32),
            7.0_f32,
            egui::Stroke::new(2.0_f32, pal.danger),
            egui::StrokeKind::Outside,
        );
    }
    for (index, (key, width)) in keys.iter().zip(widths).enumerate() {
        let rect = egui::Rect::from_center_size(
            egui::pos2(x + width / 2.0, row.center().y),
            egui::vec2(width, 24.0),
        );
        ui.painter().rect_filled(
            rect,
            4.0,
            if selected {
                pal.accent.gamma_multiply(0.18)
            } else {
                pal.bg_inset
            },
        );
        ui.painter().rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.0_f32, pal.text_faint.gamma_multiply(0.25)),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            key,
            font.clone(),
            if selected { pal.accent } else { pal.text_main },
        );
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new(("shortcut_keycap", action as usize, index)),
                rect,
            )
        });
        x += width + 6.0;
    }
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("shortcut_binding_rect", action as usize)),
            binding_rect,
        );
        d.insert_temp(
            egui::Id::new(("shortcut_row", action as usize)),
            (row, label_rect, key_width),
        )
    });
    button.clicked()
}

#[cfg(test)]
#[path = "shortcuts_tests.rs"]
mod tests;

#[cfg(test)]
mod markdown_keymap_tests {
    use super::*;

    #[test]
    fn close_tab_selector_stacks_without_overflow_and_remains_selectable() {
        for lang in [Lang::ZhCn, Lang::En] {
            for width in [320.0, 900.0] {
                let ctx = egui::Context::default();
                crate::setup_fonts(&ctx);
                let mut app = LiteTextApp {
                    lang,
                    shortcuts_page: true,
                    ..Default::default()
                };
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 900.0));
                let frame = |app: &mut LiteTextApp, events| {
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                crate::settings_control_style(ui, &crate::DARK);
                                app.shortcuts_ui(ui, &crate::DARK);
                            });
                        },
                    )
                };
                for _ in 0..4 {
                    frame(&mut app, vec![]);
                }
                let label = ctx
                    .data(|d| {
                        d.get_temp::<egui::Rect>(egui::Id::new(("control_label", tr(lang).close_tab_mode)))
                    })
                    .unwrap();
                let id = egui::Id::new("settings_tab_close_mode");
                let button = ctx
                    .data(|d| d.get_temp::<egui::Rect>(id.with("button_rect")))
                    .unwrap();
                assert!(
                    bounds.contains_rect(label) && bounds.contains_rect(button),
                    "{lang:?} {width}: {label:?} {button:?}"
                );
                assert!(!label.intersects(button));
                if width == 320.0 {
                    assert!(label.bottom() <= button.top());
                } else {
                    assert!((label.center().y - button.center().y).abs() < 1.0);
                }
                let click = |app: &mut LiteTextApp, pos| {
                    frame(app, vec![egui::Event::PointerMoved(pos)]);
                    for pressed in [true, false] {
                        frame(
                            app,
                            vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: Default::default(),
                                },
                            ],
                        );
                    }
                };
                click(&mut app, button.center());
                for _ in 0..3 {
                    frame(&mut app, vec![]);
                }
                let target = ctx
                    .data(|d| {
                        d.get_temp::<egui::Rect>(
                            id.with(("option_rect", tr(lang).close_tab_button.to_owned())),
                        )
                    })
                    .unwrap();
                assert!(bounds.contains_rect(target));
                click(&mut app, target.center());
                assert_eq!(app.tab_close_mode, crate::TabCloseMode::Button);
                assert!(app.shortcuts_page);
            }
        }
    }

    #[test]
    fn markdown_actions_append_without_changing_existing_indices_or_defaults() {
        assert_eq!(Action::Palette as usize, 29);
        assert_eq!(Action::MarkdownBold as usize, 30);
        for (&action, key) in ACTIONS[30..]
            .iter()
            .zip([Key::B, Key::I, Key::Backtick, Key::K])
        {
            assert_eq!(action.group(), 4);
            assert_eq!(ACTIONS[action as usize], action);
            for mac in [false, true] {
                assert_eq!(
                    action.binding_for(mac),
                    KeyboardShortcut::new(Modifiers::COMMAND, key)
                );
            }
        }
    }

    #[test]
    fn markdown_bindings_persist_clear_and_reject_global_conflicts() {
        let mut keymap = Keymap::default();
        let custom = KeyboardShortcut::new(Modifiers::ALT, Key::F8);
        keymap.set(Action::MarkdownBold, custom).unwrap();
        assert_eq!(keymap.set(Action::Save, custom), Err(Action::MarkdownBold));
        assert_eq!(
            keymap.set(Action::MarkdownItalic, Action::Save.binding()),
            Err(Action::Save)
        );
        keymap.clear(Action::MarkdownCode);
        let restored: Keymap =
            serde_json::from_str(&serde_json::to_string(&keymap).unwrap()).unwrap();
        assert_eq!(restored.binding(Action::MarkdownBold), Some(custom));
        assert_eq!(restored.binding(Action::MarkdownCode), None);
        assert_eq!(
            restored.binding(Action::MarkdownLink),
            Some(Action::MarkdownLink.binding())
        );
        assert!(restored.conflict(Action::MarkdownBold).is_none());
    }

    #[test]
    fn global_dispatch_publishes_but_does_not_consume_markdown_chords() {
        let ctx = egui::Context::default();
        let mut app = LiteTextApp::default();
        // A freed native default must also survive remap_edit_keys.
        let custom = Action::Undo.binding();
        app.shortcut_keys.clear(Action::Undo);
        app.shortcut_keys.set(Action::MarkdownBold, custom).unwrap();
        app.shortcut_keys.clear(Action::MarkdownCode);
        let _ = ctx.run(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: custom.logical_key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: custom.modifiers,
                }],
                ..Default::default()
            },
            |ctx| {
                app.handle_shortcuts(ctx);
                assert_eq!(context_binding(ctx, Action::MarkdownBold), Some(custom));
                assert_eq!(context_binding(ctx, Action::MarkdownCode), None);
                assert!(take_binding(ctx, custom));
            },
        );
        app.show_settings = true;
        app.shortcut_keys.clear(Action::MarkdownBold);
        app.handle_shortcuts(&ctx);
        assert_eq!(context_binding(&ctx, Action::MarkdownBold), None);
    }

    #[test]
    fn persisted_duplicate_bindings_are_detected_on_both_rows() {
        let mut keymap = Keymap::default();
        keymap
            .overrides
            .insert(Action::MarkdownBold, Some(Action::Save.binding()));
        assert_eq!(keymap.conflict(Action::MarkdownBold), Some(Action::Save));
        assert_eq!(keymap.conflict(Action::Save), Some(Action::MarkdownBold));
    }
}
