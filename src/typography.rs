//! Text spacing in logical points. Apply it before layout so cursor positions,
//! wrapping and painted glyphs all use the same geometry.
use eframe::egui::{self, Color32, FontId, Ui, text::LayoutJob};

mod raster;
pub(crate) use raster::install_font_rendering;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Spacing {
    Compact,
    #[default]
    Comfortable,
    Airy,
}

impl Spacing {
    pub(crate) fn publish(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("text_spacing"), self));
    }

    pub(crate) fn current(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("text_spacing")))
            .unwrap_or_default()
    }

    fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Compact, true) => "紧凑",
            (Self::Compact, false) => "Compact",
            (Self::Comfortable, true) => "舒适",
            (Self::Comfortable, false) => "Comfortable",
            (Self::Airy, true) => "宽松",
            (Self::Airy, false) => "Airy",
        }
    }

    pub(crate) fn picker(&mut self, ui: &mut Ui, zh: bool, size: f32, pal: &crate::Palette) {
        ui.horizontal_wrapped(|ui| {
            // Keep the controls stationary while the sample changes below.
            ui.label(egui::RichText::new(if zh { "文字间距" } else { "Letter spacing" }).size(13.));
            ui.spacing_mut().button_padding.x = 8.;
            for mode in [Self::Compact, Self::Comfortable, Self::Airy] {
                let label = egui::RichText::new(mode.label(zh)).size(13.);
                if ui.selectable_value(self, mode, label).changed() {
                    self.publish(ui.ctx());
                    ui.ctx().request_repaint();
                }
            }
        });
        // Keep space for the font list on short windows. Always preview the
        // real font and scale, clipping a long sample instead of resizing it.
        let font = FontId::monospace(size);
        let metrics = self.metrics(ui, &font);
        let height = 2. * metrics.height + 16.;
        if ui.available_height() > height + 100. {
            let sample = if zh {
                "文字预览  LiteText 0123\n订单状态：已发货  16:30"
            } else {
                "LiteText  Aa Bb 0123\nOrder shipped  16:30"
            };
            let mut job = LayoutJob::simple(sample.to_owned(), font, pal.text_main, f32::INFINITY);
            metrics.apply(&mut job);
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), height),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(rect, 7, pal.bg_panel);
            let painter = ui.painter_at(rect.shrink(6.));
            painter.galley(
                rect.min + egui::vec2(12., 8.),
                painter.layout_job(job),
                pal.text_main,
            );
        }
    }

    pub(crate) fn caption_gap(self, size: f32) -> f32 {
        size * match self {
            Self::Compact => 0.,
            Self::Comfortable => 0.035,
            Self::Airy => 0.055,
        }
    }

    pub(crate) fn caption(self, text: &str, font: FontId, color: Color32) -> LayoutJob {
        let gap = self.caption_gap(font.size);
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.sections[0].format.extra_letter_spacing = gap;
        job
    }

    pub(crate) fn metrics(self, ui: &Ui, font: &FontId) -> Metrics {
        let ppp = ui.pixels_per_point();
        let native = ui.fonts(|f| f.row_height(font));
        // epaint rounds the pen after every glyph. Keep the three gaps
        // distinct even when two of them would round to the same pixel.
        let em_px = font.size * ppp;
        let comfortable_px = (em_px * 0.038).round().max(1.);
        let gap_px = match self {
            Self::Compact => 0.,
            Self::Comfortable => comfortable_px,
            Self::Airy => (em_px * 0.067).round().max(comfortable_px + 1.),
        };
        // Use the default editor line box independently of tracking.
        let height = native.max(font.size * 1.40);
        Metrics {
            gap: gap_px / ppp,
            height: (height * ppp).round() / ppp,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Metrics {
    pub gap: f32,
    pub height: f32,
}

impl Metrics {
    pub(crate) fn apply(self, job: &mut LayoutJob) {
        // epaint 0.31 keeps the previous glyph across newlines inside one
        // section. Start a fresh run at each line so the first character
        // doesn't inherit tracking from the preceding line. Keep the original
        // byte ranges and avoid rebuilding already line-local syntax runs.
        if self.gap > 0.
            && job.break_on_newline
            && job.sections.iter().any(|s| {
                let text = &job.text[s.byte_range.clone()];
                text.strip_suffix('\n').unwrap_or(text).contains('\n')
            })
        {
            let sections = std::mem::take(&mut job.sections);
            job.sections.reserve(sections.len());
            for mut section in sections {
                let range = section.byte_range.clone();
                for (offset, _) in job.text[range.clone()].match_indices('\n') {
                    let end = range.start + offset + 1;
                    if end < range.end {
                        let mut part = section.clone();
                        part.byte_range.end = end;
                        job.sections.push(part);
                        section.byte_range.start = end;
                        section.leading_space = 0.;
                    }
                }
                job.sections.push(section);
            }
        }
        for section in &mut job.sections {
            section.format.line_height = Some(self.height);
            section.format.extra_letter_spacing = self.gap;
            // epaint restarts letter spacing in every section. Syntax colors,
            // search hits and marks must not change the width of a line.
            let start = section.byte_range.start;
            if start > 0
                && !section.byte_range.is_empty()
                && job.text.as_bytes()[start - 1] != b'\n'
                && job.text.as_bytes()[start] != b'\n'
            {
                section.leading_space += self.gap;
            }
        }
    }

    pub(crate) fn single_line(self, text: &str, font: FontId, color: Color32) -> LayoutJob {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.sections[0].format.extra_letter_spacing = self.gap;
        job
    }
}

#[cfg(test)]
mod tests;
