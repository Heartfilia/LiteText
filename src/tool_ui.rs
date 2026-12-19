//! Local styling for text tools. All surfaces derive from the active workspace,
//! including the accent of custom themes. No changes to the editor's global style.
use crate::{Palette, opaque_tint as mix};
use eframe::egui::{
    self, Color32, FontId, Id, Rect, Response, RichText, Sense, Stroke, TextStyle, Ui, vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Tools,
    Lines,
    Selection,
    Search,
    Folder,
    Compare,
    Json,
    Tree,
    Log,
    Pulse,
    Table,
    Bookmark,
    Time,
    Back,
    Next,
    Minimize,
    Close,
    Alert,
}

impl Icon {
    pub(crate) fn paint(self, ui: &Ui, c: egui::Pos2, ink: Color32) {
        let painter = ui.painter();
        let stroke = Stroke::new(1.5_f32, ink);
        let pt = |x, y| c + vec2(x, y);
        let line = |a, b, x, y| {
            painter.line_segment([pt(a, b), pt(x, y)], stroke);
        };
        let outline = |w, h| {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(w, h)),
                2,
                stroke,
                egui::StrokeKind::Middle,
            );
        };
        match self {
            Self::Tools => {
                for x in [-4.5, 4.5] {
                    for y in [-4.5, 4.5] {
                        let r = Rect::from_center_size(pt(x, y), vec2(6., 6.));
                        if x > 0. && y < 0. {
                            painter.rect_filled(r, 1.5, ink);
                        } else {
                            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Middle);
                        }
                    }
                }
            }
            Self::Lines => {
                for (y, end) in [(-6., 7.), (-2., 3.), (2., 7.), (6., 0.)] {
                    line(-7., y, end, y);
                }
            }
            Self::Selection => {
                for x in [-1., 1.] {
                    for y in [-1., 1.] {
                        line(x * 7., y * 7., x * 3., y * 7.);
                        line(x * 7., y * 7., x * 7., y * 3.);
                    }
                }
                line(-2., -3., 2., -3.);
                line(0., -3., 0., 3.);
                line(-2., 3., 2., 3.);
            }
            Self::Search => {
                painter.circle_stroke(pt(-1.8, -1.8), 5.4, stroke);
                line(2., 2., 7., 7.);
            }
            Self::Folder => {
                painter.add(egui::Shape::closed_line(
                    vec![
                        pt(-8., -6.),
                        pt(-2., -6.),
                        pt(0., -4.),
                        pt(8., -4.),
                        pt(8., 6.),
                        pt(-8., 6.),
                    ],
                    stroke,
                ));
                line(-8., -1., 8., -1.);
            }
            Self::Compare => {
                outline(16., 13.);
                line(0., -6., 0., 6.);
                line(-6., -2., -2., -2.);
                line(2., 2., 6., 2.);
            }
            Self::Json => {
                for x in [-1., 1.] {
                    painter.add(egui::Shape::line(
                        vec![
                            pt(7. * x, -7.),
                            pt(4. * x, -7.),
                            pt(4. * x, -2.),
                            pt(2. * x, 0.),
                            pt(4. * x, 2.),
                            pt(4. * x, 7.),
                            pt(7. * x, 7.),
                        ],
                        stroke,
                    ));
                }
            }
            Self::Tree => {
                line(-5., -6., -5., 5.);
                for y in [-2., 5.] {
                    line(-5., y, 4., y);
                    painter.circle_filled(pt(5., y), 2., ink);
                }
                painter.circle_filled(pt(-5., -6.), 2., ink);
            }
            Self::Log => {
                outline(15., 15.);
                for y in [-4., 0., 4.] {
                    line(-4., y, if y == 4. { 0. } else { 4. }, y);
                }
            }
            Self::Pulse => {
                painter.add(egui::Shape::line(
                    vec![
                        pt(-9., 0.),
                        pt(-5., 0.),
                        pt(-2., -7.),
                        pt(2., 7.),
                        pt(5., 0.),
                        pt(9., 0.),
                    ],
                    stroke,
                ));
            }
            Self::Table => {
                outline(16., 14.);
                line(-8., -2., 8., -2.);
                line(-8., 2.5, 8., 2.5);
                line(-2., -2., -2., 7.);
            }
            Self::Bookmark => {
                painter.add(egui::Shape::closed_line(
                    vec![
                        pt(-5., -7.),
                        pt(5., -7.),
                        pt(5., 7.),
                        pt(0., 3.),
                        pt(-5., 7.),
                    ],
                    stroke,
                ));
            }
            Self::Time => {
                painter.circle_stroke(c, 7.5, stroke);
                line(0., -4.5, 0., 0.);
                line(0., 0., 3., 2.);
            }
            Self::Back | Self::Next => {
                let x = if self == Self::Back { 1. } else { -1. };
                line(2.5 * x, -5., -2.5 * x, 0.);
                line(-2.5 * x, 0., 2.5 * x, 5.);
            }
            Self::Minimize => line(-6., 0., 6., 0.),
            Self::Close => {
                line(-4.5, -4.5, 4.5, 4.5);
                line(-4.5, 4.5, 4.5, -4.5);
            }
            Self::Alert => {
                painter.circle_stroke(c, 7.5, stroke);
                line(0., -4., 0., 1.);
                painter.circle_filled(pt(0., 4.), 1., ink);
            }
        }
    }
}

fn luminance(c: Color32) -> f32 {
    let [r, g, b, _] = egui::Rgba::from(c.to_opaque()).to_array();
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn ink_on(bg: Color32) -> Color32 {
    if luminance(bg) > 0.179 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// Muted text and icons should stay legible even with a pale custom keyword color.
pub(crate) fn ink(bg: Color32, fg: Color32) -> Color32 {
    if contrast(bg, fg) >= 4.5 {
        return fg;
    }
    let target = ink_on(bg);
    for i in 1..10 {
        let color = mix(fg, target, i as f32 / 10.);
        if contrast(bg, color) >= 4.5 {
            return color;
        }
    }
    target
}

pub(crate) fn muted(pal: &Palette) -> Color32 {
    ink(pal.bg_panel, pal.text_faint)
}

/// Align mixed-script UI copy by the actual glyph ink, rather than assuming
/// that the Latin and platform fallback fonts have identical ascenders.
/// Only layout sections change; the label and any embedded file name stay intact.
fn label_job(ui: &Ui, text: String, font: FontId, color: Color32) -> egui::text::LayoutJob {
    use crate::text_conversion::is_cjk;
    use egui::emath::GuiRounding;
    use egui::text::{LayoutJob, TextFormat};
    let gap_per_letter = crate::typography::Spacing::current(ui.ctx()).caption_gap(font.size);
    if !text.bytes().any(|b| b.is_ascii_alphanumeric()) || !text.chars().any(is_cjk) {
        let mut job = LayoutJob::simple_singleline(text, font, color);
        job.sections[0].format.extra_letter_spacing = gap_per_letter;
        return job;
    }
    // The font cache shares this small probe between all labels of a given
    // size. Re-measuring at the current scale also covers moving between displays.
    let sample = ui
        .painter()
        .layout_no_wrap("H中".into(), font.clone(), Color32::PLACEHOLDER);
    let center =
        |g: &egui::epaint::text::Glyph| g.pos.y + g.uv_rect.offset.y + g.uv_rect.size.y * 0.5;
    let glyphs = &sample.rows[0].glyphs;
    // Keep the optical correction proportional at both native and 2× sizes.
    let limit = font.size / 7.;
    let offset = (center(&glyphs[1]) - center(&glyphs[0]))
        .clamp(-limit, limit)
        .round_to_pixels(ui.pixels_per_point());
    let mut job = LayoutJob {
        text,
        break_on_newline: false,
        ..Default::default()
    };
    let text = &job.text;
    let mut format = TextFormat::simple(font, color);
    format.extra_letter_spacing = gap_per_letter;
    let mut first = 0;
    let mut cjk = is_cjk(text.chars().next().unwrap());
    let mut gap = 0.;
    let mut previous = ' ';
    for (at, ch) in text.char_indices().chain([(text.len(), ' ')]) {
        if at == text.len() || cjk != is_cjk(ch) {
            let lower = if cjk { -offset } else { offset };
            format.line_height = Some(sample.size().y - lower.max(0.));
            job.sections.push(egui::text::LayoutSection {
                byte_range: first..at,
                leading_space: gap,
                format: format.clone(),
            });
            gap = if ch.is_ascii_alphanumeric() || previous.is_ascii_alphanumeric() {
                0.24 * format.font_id.size
            } else {
                0.
            };
            first = at;
            cjk = is_cjk(ch);
        }
        previous = ch;
    }
    job
}

/// Keep small strokes on the native pixel grid at 1×. On denser displays
/// retain the finer spacing of supersampled, non-selectable captions.
pub(crate) fn caption_galley(
    ui: &Ui,
    label: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    if ui.pixels_per_point() <= 1. {
        let mut job = label_job(ui, label.into(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.));
        return ui.painter().layout_job(job);
    }
    supersampled_caption(ui, label, font, color, width)
}

fn supersampled_caption(
    ui: &Ui,
    label: &str,
    mut font: FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    font.size *= 2.;
    let mut job = label_job(ui, label.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(2. * width.max(0.));
    let galley = ui.painter().layout_job(job);
    let mut shape = egui::Shape::galley(egui::Pos2::ZERO, galley, color);
    shape.scale(0.5);
    let egui::Shape::Text(text) = shape else {
        unreachable!()
    };
    text.galley
}

// Use size rather than a heavier Latin face to distinguish mixed-script titles.
pub(crate) fn style(ui: &mut Ui, pal: &Palette) {
    let style = ui.style_mut();
    style.text_styles.extend([
        (TextStyle::Heading, FontId::proportional(18.)),
        (TextStyle::Body, FontId::proportional(14.)),
        (TextStyle::Button, FontId::proportional(14.)),
        (TextStyle::Small, FontId::proportional(13.)),
        (TextStyle::Monospace, FontId::monospace(13.)),
    ]);
    style.spacing.item_spacing = vec2(8., 8.);
    style.spacing.button_padding = vec2(11., 5.);
    style.spacing.interact_size.y = 28.;
    style.spacing.icon_spacing = 6.;
    style.spacing.icon_width = 15.;
    style.spacing.scroll = egui::style::ScrollStyle::thin();
    let v = &mut style.visuals;
    v.dark_mode = pal.dark;
    v.panel_fill = pal.bg_panel;
    v.window_fill = pal.bg_panel;
    v.menu_corner_radius = 9.into();
    v.window_stroke = Stroke::new(1.0_f32, mix(pal.bg_panel, pal.text_main, 0.12));
    v.override_text_color = Some(ink(pal.bg_panel, pal.text_main));
    // The inset of very light workspace themes can be almost white. Give
    // borderless fields a distinct surface even on a white custom background.
    v.extreme_bg_color = if contrast(pal.bg_panel, pal.bg_inset) < 1.10 {
        mix(pal.bg_panel, pal.text_main, 0.09)
    } else {
        pal.bg_inset
    };
    v.faint_bg_color = mix(pal.bg_panel, pal.text_main, 0.035);
    v.error_fg_color = ink(pal.bg_panel, pal.danger);
    v.selection.bg_fill = mix(pal.bg_panel, pal.accent, if pal.dark { 0.32 } else { 0.20 });
    v.selection.stroke = Stroke::new(1.5_f32, ink(pal.bg_panel, pal.accent));
    v.text_cursor.stroke = Stroke::new(1.5_f32, ink(v.extreme_bg_color, pal.accent));
    let widgets = &mut v.widgets;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, mix(pal.bg_panel, pal.text_main, 0.11));
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, muted(pal));
    for (w, amount) in [
        (&mut widgets.inactive, 0.),
        (&mut widgets.hovered, 0.13),
        (&mut widgets.active, 0.22),
        (&mut widgets.open, 0.18),
    ] {
        w.corner_radius = 7.into();
        w.expansion = 0.;
        w.bg_fill = mix(pal.bg_panel, pal.text_main, 0.18 + amount);
        w.weak_bg_fill = if amount == 0. {
            mix(pal.bg_panel, pal.text_main, 0.07)
        } else {
            mix(pal.bg_panel, pal.accent, amount)
        };
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.4_f32, ink(w.weak_bg_fill, pal.text_main));
    }
}

pub(crate) fn hover(ui: &Ui, response: &Response) -> f32 {
    let active = response.hovered() || response.has_focus();
    let duration = ui.style().animation_time.min(0.12);
    if duration <= 0. {
        return u8::from(active) as f32;
    }
    ui.ctx().animate_bool_with_time_and_easing(
        response.id.with("tool_hover"),
        active,
        duration,
        egui::emath::easing::quadratic_out,
    )
}

pub(crate) fn primary(ui: &mut Ui, pal: &Palette, enabled: bool, label: &str) -> Response {
    let fill = pal.accent.to_opaque();
    let text = caption_galley(
        ui,
        label,
        TextStyle::Button.resolve(ui.style()),
        ink_on(fill),
        ui.available_width() - 2. * ui.spacing().button_padding.x,
    );
    let elided = text.elided;
    let button = egui::Button::new(text)
        .fill(fill)
        .corner_radius(7)
        .min_size(vec2(0., 30.));
    let r = ui.add_enabled(enabled, button);
    let a = hover(ui, &r);
    if a > 0. {
        ui.painter().rect_filled(
            r.rect,
            7,
            ink_on(fill).gamma_multiply(if r.is_pointer_button_down_on() {
                0.16
            } else {
                0.08 * a
            }),
        );
    }
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect.expand(2.),
            8,
            Stroke::new(1.0_f32, pal.accent),
            egui::StrokeKind::Outside,
        );
    }
    let r = if elided { r.on_hover_text(label) } else { r };
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) fn field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .margin(egui::Margin::symmetric(10, 7))
        .desired_width(f32::INFINITY)
}

/// Keep egui's full label hit target, keyboard behavior and accessibility.
/// Only the check mark should use the contrasting accent foreground.
pub(crate) fn check(ui: &mut Ui, pal: &Palette, value: &mut bool, label: &str) -> Response {
    let widgets = &mut ui.visuals_mut().widgets;
    let previous = widgets.clone();
    for (w, over) in [
        (&mut widgets.inactive, false),
        (&mut widgets.hovered, true),
        (&mut widgets.active, true),
    ] {
        w.corner_radius = 4.into();
        if *value {
            w.bg_fill = if over { pal.accent_hover } else { pal.accent };
            w.fg_stroke = Stroke::new(1.7_f32, ink_on(w.bg_fill));
        } else {
            w.bg_fill = if over {
                mix(pal.bg_panel, pal.accent, 0.12)
            } else {
                pal.bg_panel
            };
            w.bg_stroke = Stroke::new(
                1.0_f32,
                if over {
                    pal.accent
                } else {
                    mix(pal.bg_panel, pal.text_main, 0.44)
                },
            );
        }
    }
    let response = ui.checkbox(
        value,
        RichText::new(label).color(ink(pal.bg_panel, pal.text_main)),
    );
    ui.visuals_mut().widgets = previous;
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Keep the side label with its picker on wrap. A long tab name must not
/// push the second picker or the comparison button out of the viewport.
pub(crate) fn source_picker(
    ui: &mut Ui,
    app: &crate::LiteTextApp,
    side: &str,
    id: &mut Option<u64>,
    available: fn(&crate::LoadedFile) -> bool,
) -> bool {
    let before = *id;
    let width = ui.max_rect().width().clamp(140., 246.);
    ui.allocate_ui_with_layout(
        vec2(width, 30.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if !side.is_empty() {
                ui.label(side);
            }
            let name = app
                .files
                .iter()
                .find(|f| Some(f.id) == *id && available(f))
                .map(|file| app.tab_title(file.id))
                .unwrap_or_else(|| {
                    if app.lang == crate::Lang::ZhCn {
                        "选择文本标签".into()
                    } else {
                        "Select text tab".into()
                    }
                });
            egui::ComboBox::from_id_salt(("source", side))
                .width(ui.available_width())
                .truncate()
                .selected_text(&name)
                .show_ui(ui, |ui| {
                    for f in app.files.iter().filter(|f| available(f)) {
                        ui.selectable_value(id, Some(f.id), app.tab_title(f.id));
                    }
                })
                .response
                .on_hover_text(name);
        },
    );
    *id != before
}

/// A pre-laid-out label centers as a unit in a toolbar. A wrapping Label
/// otherwise stretches its first line to the row height and sinks the baseline.
fn inline_label(ui: &mut Ui, text: &str, style: TextStyle, color: Color32) {
    let font = style.resolve(ui.style());
    let galley = caption_galley(ui, text, font.clone(), color, ui.available_width());
    if galley.elided {
        ui.add(egui::Label::new(label_job(ui, text.into(), font, color)).wrap());
    } else {
        ui.add(egui::Label::new(galley).selectable(false));
    }
}

pub(crate) fn emphasis(ui: &mut Ui, text: impl AsRef<str>) {
    inline_label(
        ui,
        text.as_ref(),
        TextStyle::Body,
        ui.visuals().text_color(),
    );
}

pub(crate) fn hint(ui: &mut Ui, pal: &Palette, text: impl AsRef<str>) {
    inline_label(ui, text.as_ref(), TextStyle::Small, muted(pal));
}

pub(crate) fn empty(ui: &mut Ui, pal: &Palette, icon: Icon, description: &str) {
    if ui.available_height() < 74. {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let p = ui.painter_at(rect);
    let text = p.layout(
        description.to_owned(),
        TextStyle::Body.resolve(ui.style()),
        muted(pal),
        rect.width(),
    );
    let center = rect.center() - vec2(0., (text.size().y + 10.) * 0.5);
    let bg = mix(pal.bg_panel, pal.accent, 0.09);
    p.circle_filled(center, 18., bg);
    icon.paint(ui, center, ink(bg, pal.accent));
    p.galley(center + vec2(-text.size().x * 0.5, 28.), text, muted(pal));
}

pub(crate) fn icon_button(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30., 30.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    let a = hover(ui, &response);
    let color = if icon == Icon::Close {
        pal.danger
    } else {
        pal.accent
    };
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new(("tool_header", label)), rect));
    ui.painter()
        .rect_filled(rect, 8, mix(pal.bg_panel, color, 0.14 * a));
    icon.paint(
        ui,
        rect.center(),
        mix(muted(pal), ink(pal.bg_panel, color), a),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

/// A consistent, draggable header and local style. Back goes through the same
/// cleanup as Close, including canceling workers and releasing a tracked file.
pub(crate) struct Panel<'a> {
    id: Id,
    title: &'a str,
    icon: Icon,
    size: egui::Vec2,
    subtitle: Option<&'a str>,
    kind: PanelKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelKind {
    Tool,
    Standalone,
    Launcher,
}

#[derive(Default)]
pub(crate) struct Exit {
    pub closed: bool,
    pub back: bool,
    pub minimized: bool,
}

impl<'a> Panel<'a> {
    pub(crate) fn new(id: Id, title: &'a str, icon: Icon, size: [f32; 2]) -> Self {
        Self {
            id,
            title,
            icon,
            size: size.into(),
            subtitle: None,
            kind: PanelKind::Tool,
        }
    }
    pub(crate) fn subtitle(mut self, line: &'a str) -> Self {
        self.subtitle = Some(line);
        self
    }
    pub(crate) fn standalone(mut self) -> Self {
        self.kind = PanelKind::Standalone;
        self
    }
    /// The launcher owns its scrolling so category navigation stays pinned.
    pub(crate) fn launcher(mut self) -> Self {
        self.kind = PanelKind::Launcher;
        self
    }
    pub(crate) fn show(
        self,
        ctx: &egui::Context,
        pal: &Palette,
        zh: bool,
        body: impl FnOnce(&mut Ui),
    ) -> Exit {
        let mut exit = Exit::default();
        let screen = ctx.screen_rect();
        let cap = (screen.size() - vec2(54., 60.)).max(vec2(220., 120.));
        let size = self.size.min(cap);
        let frame = crate::ui_material::floating(pal)
            .inner_margin(egui::Margin::symmetric(18, 15))
            .stroke(Stroke::new(1.0_f32, mix(pal.bg_panel, pal.text_main, 0.13)));
        let outer = size + frame.total_margin().sum();
        let pos = screen.center() - outer * 0.5;
        egui::Window::new(self.title)
            .id(self.id.with("flat_tools"))
            .default_pos(pos)
            .constrain_to(screen)
            .default_size(size)
            .min_size(vec2(340., 220.).min(size))
            .max_size(cap)
            .title_bar(false)
            .collapsible(false)
            .frame(frame)
            .fade_in(ctx.style().animation_time > 0.)
            .show(ctx, |ui| {
                style(ui, pal);
                let available = ui.available_size();
                ui.set_min_size(available);
                ui.horizontal(|ui| {
                    ui.set_height(42.);
                    if self.kind == PanelKind::Tool
                        && icon_button(
                            ui,
                            pal,
                            Icon::Back,
                            if zh {
                                "返回内容处理工具"
                            } else {
                                "Back to text processing"
                            },
                        )
                        .clicked()
                    {
                        exit.back = true;
                        exit.closed = true;
                    }
                    let (rect, _) = ui.allocate_exact_size(vec2(34., 34.), Sense::hover());
                    let fill = mix(pal.bg_panel, pal.accent, 0.14);
                    ui.painter().rect_filled(rect, 10, fill);
                    self.icon.paint(ui, rect.center(), ink(fill, pal.accent));
                    let buttons = if self.kind == PanelKind::Launcher {
                        2.
                    } else {
                        1.
                    };
                    let width =
                        (ui.available_width() - buttons * (30. + ui.spacing().item_spacing.x) - 2.)
                            .max(0.);
                    ui.allocate_ui_with_layout(
                        vec2(width, 42.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing.y = 3.;
                            if self.subtitle.is_none() {
                                ui.add_space(8.);
                            }
                            ui.add(
                                egui::Label::new(caption_galley(
                                    ui,
                                    self.title,
                                    TextStyle::Heading.resolve(ui.style()),
                                    ink(pal.bg_panel, pal.text_main),
                                    width,
                                ))
                                .selectable(false),
                            );
                            if let Some(subtitle) = self.subtitle {
                                ui.add(
                                    egui::Label::new(label_job(
                                        ui,
                                        subtitle.into(),
                                        TextStyle::Small.resolve(ui.style()),
                                        muted(pal),
                                    ))
                                    .truncate()
                                    .selectable(false),
                                )
                                .on_hover_text(subtitle);
                            }
                        },
                    );
                    if self.kind == PanelKind::Launcher {
                        let label = if zh {
                            "缩小为悬浮按钮"
                        } else {
                            "Minimize to floating button"
                        };
                        exit.minimized = icon_button(ui, pal, Icon::Minimize, label).clicked();
                    }
                    if icon_button(ui, pal, Icon::Close, if zh { "关闭" } else { "Close" })
                        .clicked()
                    {
                        exit.closed = true;
                    }
                });
                ui.separator();
                if self.kind != PanelKind::Launcher {
                    egui::ScrollArea::vertical()
                        .id_salt("tool_body")
                        .auto_shrink([false, false])
                        .drag_to_scroll(false)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            body(ui);
                        });
                } else {
                    body(ui);
                }
            });
        if exit.closed || exit.minimized {
            ctx.request_repaint();
        }
        exit
    }
}

#[cfg(test)]
mod display_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_theme::{Preset, WorkspaceTheme};

    #[test]
    fn mixed_labels_align_across_display_scales_without_changing_text() {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        for scale in [1., 1.25, 1.5, 2.] {
            ctx.set_pixels_per_point(scale);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    style(ui, &crate::DARK);
                    for kind in [TextStyle::Small, TextStyle::Button, TextStyle::Heading] {
                        let font = kind.resolve(ui.style());
                        let label = "JSON 中英文.csv";
                        let job = label_job(ui, label.into(), font.clone(), Color32::WHITE);
                        let galley = ui.painter().layout_job(job);
                        assert_eq!(galley.text(), label);
                        assert_eq!(galley.rows.len(), 1);
                        if ui.fonts(|f| f.has_glyph(&font, '中')) {
                            let glyphs = &galley.rows[0].glyphs;
                            let center = |i: usize| {
                                glyphs[i].pos.y
                                    + glyphs[i].uv_rect.offset.y
                                    + glyphs[i].uv_rect.size.y * 0.5
                            };
                            let drift = (center(3) - center(5)).abs() * ui.pixels_per_point();
                            assert!(drift <= 1.1, "{font:?}, {scale}x: {drift} px");
                        }
                    }
                });
            });
        }
    }

    #[test]
    fn theme_ink_meets_contrast_on_presets_and_low_contrast_custom_surfaces() {
        let check = |pal: Palette| {
            let selected = mix(pal.bg_panel, pal.accent, 0.14);
            for (bg, fg) in [
                (pal.bg_panel, muted(&pal)),
                (selected, ink(selected, pal.accent)),
                (pal.accent, ink_on(pal.accent)),
                (pal.bg_panel, ink(pal.bg_panel, pal.text_main)),
            ] {
                assert!(contrast(bg, fg) >= 4.5, "{bg:?} / {fg:?}");
            }
        };
        for preset in Preset::ALL {
            let theme = WorkspaceTheme {
                preset,
                ..Default::default()
            };
            for mode in [egui::Theme::Dark, egui::Theme::Light] {
                check(theme.palette(Some(mode)));
            }
        }
        for level in [0, 28, 115, 118, 122, 205, 255] {
            let color = Color32::from_gray(level);
            check(Palette {
                bg_panel: color,
                text_faint: color,
                text_main: color,
                accent: color,
                ..crate::LIGHT
            });
        }
    }
}
