//! Bounded, per-window search history. Never serialize document fragments.
use eframe::egui;

#[derive(Clone, PartialEq)]
pub(crate) struct Entry {
    pub query: String,
    pub replacement: Option<String>,
    pub regex: bool,
    pub ignore_case: bool,
    pub word: bool,
}

type History = Vec<Entry>;

#[test]
fn history_is_local_bounded_and_distinguishes_delete_from_find() {
    let ctx = egui::Context::default();
    for n in 0..25 {
        remember(&ctx, &n.to_string(), None, false, false, false);
    }
    remember(&ctx, "20", Some(""), true, false, false);
    remember(&ctx, "20", None, false, false, false);
    remember(&ctx, &"中".repeat(2000), None, false, false, false);
    let list = ctx.data(|d| d.get_temp::<History>(id())).unwrap();
    assert_eq!(list.len(), 20);
    assert_eq!(list[0].query, "20");
    assert!(list[0].replacement.is_none());
    assert_eq!(list[1].replacement.as_deref(), Some(""));
    assert_eq!(list.iter().filter(|e| e.query == "20").count(), 2);
    assert!(
        egui::Context::default()
            .data(|d| d.get_temp::<History>(id()))
            .is_none()
    );
}
fn id() -> egui::Id {
    egui::Id::new("session_search_history")
}

pub(crate) fn remember(
    ctx: &egui::Context,
    query: &str,
    replacement: Option<&str>,
    regex: bool,
    ignore_case: bool,
    word: bool,
) {
    if query.is_empty() || query.len() + replacement.map_or(0, str::len) > 4096 {
        return;
    }
    let entry = Entry {
        query: query.into(),
        replacement: replacement.map(str::to_owned),
        regex,
        ignore_case,
        word,
    };
    ctx.data_mut(|d| {
        let entries = d.get_temp_mut_or_default::<History>(id());
        entries.retain(|item| item != &entry);
        entries.insert(0, entry);
        entries.truncate(20);
    });
}

fn short(value: &str) -> String {
    let mut chars = value.chars();
    let mut label: String = chars.by_ref().take(32).collect();
    if chars.next().is_some() {
        label.push('…');
    }
    label
        .replace('\n', "↵")
        .replace('\r', "␍")
        .replace('\t', "⇥")
}

pub(crate) fn menu(ui: &mut egui::Ui, zh: bool, advanced: bool) -> Option<Entry> {
    let mut picked = None;
    ui.menu_button(if zh { "历史" } else { "History" }, |ui| {
        let entries = ui
            .ctx()
            .data(|d| d.get_temp::<History>(id()))
            .unwrap_or_default();
        if entries.is_empty() {
            ui.weak(if zh { "暂无记录" } else { "No history" });
            return;
        }
        egui::ScrollArea::vertical()
            .max_height(240.)
            .show(ui, |ui| {
                for entry in entries {
                    let mut title = short(&entry.query);
                    if let Some(value) = &entry.replacement {
                        title.push_str(&format!(" → {}", short(value)));
                    }
                    if entry.regex {
                        title.push_str("  .*");
                    }
                    if entry.word {
                        title.push_str(if zh { "  全词" } else { "  Word" });
                    }
                    if ui
                        .add_enabled(advanced || !entry.word, egui::Button::new(title))
                        .clicked()
                    {
                        picked = Some(entry);
                        ui.close_menu();
                    }
                }
            });
        ui.separator();
        if ui
            .button(if zh {
                "清空本窗口历史"
            } else {
                "Clear window history"
            })
            .clicked()
        {
            ui.ctx().data_mut(|d| d.remove::<History>(id()));
            ui.close_menu();
        }
    });
    picked
}
