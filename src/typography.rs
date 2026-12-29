//! Text spacing in logical points. Apply it before layout so cursor positions,
//! wrapping and painted glyphs all use the same geometry.
use eframe::egui::{self, Color32, FontId, Ui, text::LayoutJob};

mod alignment;
mod raster;

#[cfg(test)]
pub(crate) use alignment::tests as ink_tests;

pub(crate) fn install_font_rendering(ctx: &egui::Context) {
    install_alignment(ctx);
    raster::install_font_rendering(ctx);
}

pub(crate) fn install_alignment(ctx: &egui::Context) {
    // Measure any missing reference glyphs before uploading the font atlas.
    ctx.on_end_pass(
        "litetext_text_alignment",
        std::sync::Arc::new(alignment::paint),
    );
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum LineSpacing {
    Compact,
    #[default]
    Normal,
    Comfortable,
    Wide,
}

impl LineSpacing {
    pub(crate) fn publish(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("line_spacing"), self));
    }

    pub(crate) fn current(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("line_spacing")))
            .unwrap_or_default()
    }

    fn multiple(self) -> f32 {
        match self {
            Self::Compact => 1.2,
            Self::Normal => 1.4,
            Self::Comfortable => 1.6,
            Self::Wide => 1.8,
        }
    }

    pub(crate) fn picker(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(if zh { "行间距" } else { "Line spacing" }).size(13.));
            ui.spacing_mut().button_padding.x = 8.;
            for (mode, cn, en) in [
                (Self::Compact, "紧凑", "Compact"),
                (Self::Normal, "默认", "Default"),
                (Self::Comfortable, "舒适", "Comfortable"),
                (Self::Wide, "宽松", "Wide"),
            ] {
                let label = egui::RichText::new(if zh { cn } else { en }).size(13.);
                let response = ui.selectable_value(self, mode, label);
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("line_spacing", en)), response.rect)
                });
                if response.changed() {
                    self.publish(ui.ctx());
                    ui.ctx().request_repaint();
                }
                response.on_hover_text(format!("{:.1}×", mode.multiple()));
            }
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Spacing {
    #[default]
    Compact,
    // Keep the v0.5.0 preference names. Map the removed widest setting to
    // the closest remaining gap when loading preferences or window state.
    #[serde(alias = "Airy")]
    Comfortable,
}

impl Spacing {
    const ALL: [Self; 2] = [Self::Compact, Self::Comfortable];

    pub(crate) fn publish(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("text_spacing"), self));
    }

    pub(crate) fn current(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("text_spacing")))
            .unwrap_or_default()
    }

    fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Compact, true) => "默认",
            (Self::Compact, false) => "Default",
            (Self::Comfortable, true) => "宽松",
            (Self::Comfortable, false) => "Wide",
        }
    }

    pub(crate) fn picker(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            // Keep the controls stationary while the sample changes below.
            ui.label(egui::RichText::new(if zh { "文字间距" } else { "Letter spacing" }).size(13.));
            ui.spacing_mut().button_padding.x = 8.;
            for mode in Self::ALL {
                let label = egui::RichText::new(mode.label(zh)).size(13.);
                if ui.selectable_value(self, mode, label).changed() {
                    self.publish(ui.ctx());
                    ui.ctx().request_repaint();
                }
            }
        });
    }

    pub(crate) fn preview(
        self,
        ui: &mut Ui,
        zh: bool,
        font: FontId,
        pal: &crate::Palette,
        feel: crate::caret_motion::Feel,
    ) {
        // Keep space for the font list on short windows. Always preview the
        // real font and scale, clipping a long sample instead of resizing it.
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
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), height),
                egui::Sense::click(),
            );
            ui.painter().rect_filled(rect, 7, pal.bg_panel);
            let painter = ui.painter_at(rect.shrink(6.));
            let origin = rect.min + egui::vec2(12., 8.);
            let galley = painter.layout_job(job);
            if response.clicked() {
                crate::caret_motion::start_preview(ui.ctx());
            }
            // Keep the hint inside the sample. A floating tooltip can cover
            // the text or intercept clicks while replaying the animation.
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            let hint = painter.layout_no_wrap(
                if zh {
                    "点击预览输入手感"
                } else {
                    "Click to preview typing"
                }
                .to_owned(),
                FontId::proportional(11.),
                if response.hovered() {
                    pal.accent
                } else {
                    pal.text_faint
                },
            );
            let hint_pos =
                rect.right_center() - egui::vec2(hint.size().x + 12., hint.size().y * 0.5);
            if origin.x + galley.size().x + 16. <= hint_pos.x {
                painter.galley(hint_pos, hint, pal.text_faint);
            }
            feel.preview(&painter, origin, galley, pal);
        }
    }

    pub(crate) fn caption_gap(self, size: f32) -> f32 {
        size * match self {
            Self::Compact => 0.,
            Self::Comfortable => 0.035,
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
        // epaint rounds after each glyph, so use whole physical pixels.
        let gap_px = match self {
            Self::Compact => 0.,
            Self::Comfortable => (font.size * ppp * 0.038).round().max(1.),
        };
        // Keep the native line box as a floor, including for installed fonts.
        let height = native.max(font.size * LineSpacing::current(ui.ctx()).multiple());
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
