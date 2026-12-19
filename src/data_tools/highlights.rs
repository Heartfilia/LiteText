//! Literal, paint-only log annotations, independent of the running tail filter.
use super::{Palette, egui};
use egui::{Color32, FontId, TextFormat, text::LayoutJob};
use regex::{Regex, RegexBuilder};

#[derive(Default)]
pub(super) struct Highlights {
    words: [String; 4],
    colors: [Option<[u8; 3]>; 4],
    ignore_case: bool,
    matcher: Option<Regex>,
}

impl Highlights {
    fn compile(&mut self) {
        // Prefer longer literals at a shared starting position, e.g. ERROR over ERR.
        let mut words: Vec<_> = self
            .words
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .collect();
        words.sort_by_key(|(_, s)| std::cmp::Reverse(s.len()));
        self.matcher = if words.is_empty() {
            None
        } else {
            let pattern = words
                .iter()
                .map(|(i, s)| format!("(?P<k{i}>{})", regex::escape(s)))
                .collect::<Vec<_>>()
                .join("|");
            RegexBuilder::new(&pattern)
                .case_insensitive(self.ignore_case)
                .build()
                .ok()
        };
    }

    fn color(&self, i: usize, pal: &Palette) -> Color32 {
        if let Some([r, g, b]) = self.colors[i] {
            return Color32::from_rgb(r, g, b);
        }
        [
            pal.accent,
            pal.recovery_pending,
            pal.recovery_backed_up,
            pal.danger,
        ][i]
    }

    pub fn controls(&mut self, ui: &mut egui::Ui, pal: &Palette, zh: bool) {
        let count = self.words.iter().filter(|w| !w.is_empty()).count();
        let title = if zh {
            format!("关键词高亮 · {count}")
        } else {
            format!("Highlight keywords · {count}")
        };
        ui.push_id("log_highlights", |ui| {
            egui::CollapsingHeader::new(title)
                .id_salt("controls")
                .show(ui, |ui| {
                    let mut changed = false;
                    let cols = if ui.available_width() >= 640. { 4 } else { 2 };
                    for first in (0..self.words.len()).step_by(cols) {
                        ui.columns(cols, |columns| {
                            for (offset, ui) in columns.iter_mut().enumerate() {
                                let i = first + offset;
                                ui.horizontal(|ui| {
                                    let [r, g, b, _] = self.color(i, pal).to_array();
                                    let mut rgb = [r, g, b];
                                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                                        self.colors[i] = Some(rgb);
                                    }
                                    changed |= ui
                                        .add(
                                            crate::tool_ui::field(&mut self.words[i])
                                                .char_limit(128)
                                                .hint_text(if zh {
                                                    "关键词"
                                                } else {
                                                    "Keyword"
                                                }),
                                        )
                                        .changed();
                                });
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        changed |= crate::tool_ui::check(
                            ui,
                            pal,
                            &mut self.ignore_case,
                            if zh {
                                "高亮忽略大小写"
                            } else {
                                "Ignore case for highlights"
                            },
                        )
                        .changed();
                        if ui
                            .small_button(if zh {
                                "清空高亮"
                            } else {
                                "Clear highlights"
                            })
                            .clicked()
                        {
                            *self = Self::default();
                        }
                    });
                    if changed {
                        self.compile();
                    }
                });
        });
    }

    pub fn layout(&self, text: &str, base: Color32, pal: &Palette) -> Option<LayoutJob> {
        let matcher = self.matcher.as_ref()?;
        let mut job = LayoutJob::default();
        let normal = TextFormat {
            font_id: FontId::monospace(13.),
            color: base,
            ..Default::default()
        };
        let mut offset = 0;
        for hit in matcher.captures_iter(text) {
            let range = hit.get(0)?.range();
            if range.start > offset {
                job.append(&text[offset..range.start], 0., normal.clone());
            }
            let i = ["k0", "k1", "k2", "k3"]
                .into_iter()
                .position(|key| hit.name(key).is_some())?;
            let bg = self.color(i, pal);
            let fg = if egui::Rgba::from(bg).intensity() > 0.18 {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            job.append(
                &text[range.clone()],
                0.,
                TextFormat {
                    color: fg,
                    background: bg,
                    ..normal.clone()
                },
            );
            offset = range.end;
        }
        if offset == 0 {
            return None;
        }
        if offset < text.len() {
            job.append(&text[offset..], 0., normal);
        }
        Some(job)
    }
}

#[test]
fn unicode_literals_prefer_longest_match_and_keep_their_colors() {
    let mut h = Highlights {
        words: ["err".into(), "猫+".into(), "error".into(), String::new()],
        ignore_case: true,
        ..Default::default()
    };
    h.compile();
    let pal = &crate::DARK;
    let text = "ERROR 猫+ . Err";
    let job = h.layout(text, pal.text_main, pal).unwrap();
    assert_eq!(job.text, text);
    assert_eq!(job.sections[0].format.background, pal.recovery_backed_up);
    assert_eq!(job.sections[2].format.background, pal.recovery_pending);
    assert_eq!(job.sections[4].format.background, pal.accent);
    assert!(h.layout("猫猫", pal.text_main, pal).is_none());
}
