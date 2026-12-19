use super::*;
use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};

#[derive(Default)]
pub(super) struct State {
    input: String,
    unit: usize,
    utc: bool,
}

impl State {
    pub fn seed(&mut self, file: Option<&LoadedFile>) {
        if let Some(f) =
            file.filter(|f| crate::multi_edit::available(f) && !crate::multi_edit::active(f))
        {
            let text = f.draft_text.as_deref().unwrap();
            let range = crate::line_commands::selected_bytes(f, text);
            if range.len() <= 128 {
                self.input = text[range].trim().into();
            }
        }
        if self.input.is_empty() {
            self.input = Utc::now().timestamp_millis().to_string();
        }
    }
    fn parse(&self) -> Option<DateTime<Utc>> {
        let s = self.input.trim();
        if let Ok(n) = s.parse::<i64>() {
            let unit = if self.unit == 0 {
                match s.trim_start_matches(['-', '+']).len() {
                    0..=10 => 1,
                    11..=13 => 2,
                    _ => 3,
                }
            } else {
                self.unit
            };
            return match unit {
                1 => DateTime::from_timestamp(n, 0),
                2 => DateTime::from_timestamp_millis(n),
                _ => DateTime::from_timestamp_micros(n),
            };
        }
        if let Ok(t) = DateTime::parse_from_rfc3339(s) {
            return Some(t.to_utc());
        }
        let date = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").ok()?;
        if self.utc {
            Some(date.and_utc())
        } else {
            Local
                .from_local_datetime(&date)
                .single()
                .map(|t| t.to_utc())
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, pal: &Palette, zh: bool) {
        let t = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        crate::tool_ui::hint(
            ui,
            pal,
            t(
                "时间戳、RFC 3339 或 YYYY-MM-DD HH:MM:SS.ffffff",
                "Unix time, RFC 3339 or YYYY-MM-DD HH:MM:SS.ffffff",
            ),
        );
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 96.).max(84.);
            ui.add(
                crate::tool_ui::field(&mut self.input)
                    .desired_width(width)
                    .font(egui::TextStyle::Monospace),
            );
            if crate::tool_ui::primary(ui, pal, true, t("现在", "Now")).clicked() {
                self.unit = 2;
                self.input = Utc::now().timestamp_millis().to_string();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (i, name) in [
                t("自动", "Auto"),
                t("秒", "s"),
                t("毫秒", "ms"),
                t("微秒", "µs"),
            ]
            .iter()
            .enumerate()
            {
                ui.selectable_value(&mut self.unit, i, *name);
            }
            ui.separator();
            ui.selectable_value(&mut self.utc, false, t("本地时间", "Local"));
            ui.selectable_value(&mut self.utc, true, "UTC");
        });
        let Some(time) = self.parse() else {
            ui.colored_label(
                ui.visuals().error_fg_color,
                t(
                    "日期无效、超出范围或本地时间不唯一",
                    "Invalid, out of range or ambiguous local time",
                ),
            );
            return;
        };
        ui.separator();
        ui.vertical(|ui| {
            for (label, value) in [
                (
                    t("本地时间", "Local"),
                    time.with_timezone(&Local).to_rfc3339(),
                ),
                ("UTC", time.to_rfc3339()),
                (t("秒", "Seconds"), time.timestamp().to_string()),
                (
                    t("毫秒", "Milliseconds"),
                    time.timestamp_millis().to_string(),
                ),
                (
                    t("微秒", "Microseconds"),
                    time.timestamp_micros().to_string(),
                ),
            ] {
                ui.horizontal(|ui| {
                    let width = ui.available_width();
                    let label_w = if zh { 74. } else { 106. };
                    ui.add_sized(
                        [label_w, 28.],
                        egui::Label::new(
                            egui::RichText::new(label).color(crate::tool_ui::muted(pal)),
                        )
                        .truncate(),
                    );
                    ui.add_sized(
                        [(width - label_w - 74.).max(50.), 28.],
                        egui::Label::new(egui::RichText::new(&value).monospace()).truncate(),
                    )
                    .on_hover_text(&value);
                    if ui.small_button(t("复制", "Copy")).clicked() {
                        ui.ctx().copy_text(value);
                    }
                });
            }
        });
    }
}

#[test]
fn zones_units_and_negative_epoch() {
    let mut s = State {
        input: "1970-01-01T08:00:00.001+08:00".into(),
        ..Default::default()
    };
    assert_eq!(s.parse().unwrap().timestamp_micros(), 1000);
    s.input = "-1".into();
    s.unit = 3;
    assert_eq!(s.parse().unwrap().timestamp_micros(), -1);
    s.input = "2026-02-30 00:00:00".into();
    assert!(s.parse().is_none());
}
