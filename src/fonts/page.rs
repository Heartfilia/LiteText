//! Workspace font roles and their shared installed-font browser.
use super::reading::{Face, Role};
use super::{Choice, SystemFont};
use crate::{Lang, LiteTextApp, Palette, ui_material};
use eframe::egui::{self, Align, Align2, FontId, Id, RichText, Ui, vec2};

#[derive(Default)]
pub(crate) struct Picker {
    role: Role,
    query: String,
    chinese_only: bool,
    reset_scroll: bool,
    pub(crate) license: bool,
}

impl Role {
    fn title(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Prose, true) => "正文",
            (Self::Prose, false) => "Prose",
            (Self::Interface, true) => "界面",
            (Self::Interface, false) => "Interface",
            (Self::Code, true) => "代码与 HEX",
            (Self::Code, false) => "Code & HEX",
        }
    }

    fn description(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Prose, true) => "纯文本和 Markdown 渲染正文 · 缺少中文字形时使用系统字体",
            (Self::Prose, false) => {
                "Plain text and rendered Markdown · System fallback for Chinese"
            }
            (Self::Interface, true) => "菜单、标签和设置界面 · 字号随系统界面缩放",
            (Self::Interface, false) => {
                "Menus, tabs and settings · Size follows the interface scale"
            }
            (Self::Code, true) => "源码、代码块、行号和 HEX · 仅等宽字体",
            (Self::Code, false) => "Source, code blocks, line numbers and HEX · Fixed pitch only",
        }
    }
}

impl LiteTextApp {
    pub(crate) fn font_role_cards(&mut self, ui: &mut Ui, pal: &Palette, compact: bool) {
        let zh = self.lang == Lang::ZhCn;
        let missing = ui
            .ctx()
            .data(|d| d.get_temp::<[bool; 3]>(Id::new("reading_missing")))
            .unwrap_or_default();
        let accent = ui_material::accent(pal);
        let width = ((ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.).floor();
        ui.horizontal(|ui| {
            for role in Role::ALL {
                let active = self.font_picker.role == role;
                let (rect, response) = ui.allocate_exact_size(
                    vec2(width, if compact { 46. } else { 86. }),
                    egui::Sense::click(),
                );
                ui_material::control(
                    ui,
                    rect,
                    pal,
                    active,
                    response.hovered() || response.has_focus(),
                );
                let inner = rect.shrink2(vec2(11., 5.));
                let p = ui.painter_at(inner);
                let color = if active { accent } else { pal.text_faint };
                p.text(
                    inner.left_top() + vec2(0., 9.),
                    Align2::LEFT_CENTER,
                    role.title(zh),
                    FontId::proportional(12.),
                    color,
                );
                let center = inner.right_top() + vec2(-5., 9.);
                p.circle_stroke(center, 4.5, egui::Stroke::new(1.0_f32, color));
                if active {
                    p.circle_filled(center, 2.5, color);
                }
                if !compact {
                    let sample = match role {
                        Role::Code => "{ Aa: 0123 }",
                        _ if zh => "文字 Aa 0123",
                        _ => "Aa Bb 0123",
                    };
                    p.text(
                        inner.left_center(),
                        Align2::LEFT_CENTER,
                        sample,
                        role.sample(ui, 20.),
                        pal.text_main,
                    );
                }
                let face = self.font_roles.face(role);
                let failed = missing[role as usize];
                let label = if failed {
                    role.default_face().name(zh).to_owned()
                } else {
                    face.name(zh).to_owned()
                };
                p.text(
                    inner.left_bottom() - vec2(0., 9.),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(12.),
                    if failed { pal.danger } else { pal.text_main },
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        active,
                        role.title(zh),
                    )
                });
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && !active
                {
                    self.font_picker.role = role;
                    self.font_picker.query.clear();
                    self.font_picker.reset_scroll = true;
                }
            }
        });
        let role = self.font_picker.role;
        let face = self.font_roles.face(role);
        let failed = missing[role as usize];
        if !compact || failed {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 18.;
                let info = if failed {
                    if zh {
                        format!(
                            "{} 不可用，已回退至 {}",
                            face.name(zh),
                            role.default_face().name(zh)
                        )
                    } else {
                        format!(
                            "{} unavailable; using {}",
                            face.name(zh),
                            role.default_face().name(zh)
                        )
                    }
                } else {
                    role.description(zh).into()
                };
                let width = (ui.available_width() - 110.).max(40.);
                ui.allocate_ui_with_layout(
                    vec2(width, 18.),
                    egui::Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(info).size(12.).color(if failed {
                                pal.danger
                            } else {
                                pal.text_faint
                            }))
                            .truncate(),
                        );
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    self.font_license_link(ui, zh);
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().button_padding = vec2(8., 3.);
            ui.spacing_mut().interact_size.y = 24.;
            let current = face;
            for choice in [Face::Serif, Face::Sans, Face::Mono, Face::System] {
                if role == Role::Code && matches!(choice, Face::Serif | Face::Sans) {
                    continue;
                }
                let button = ui
                    .selectable_label(current == choice, RichText::new(choice.name(zh)).size(12.));
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(Id::new(("reading_face", choice.name(false))), button.rect)
                });
                if button.clicked() && current != choice {
                    self.font_roles.choose(role, choice);
                    self.apply_font_choice(ui.ctx());
                }
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let reset = ui.add_enabled(
                    current != role.default_face(),
                    egui::Button::new(
                        RichText::new(if zh { "还原此项" } else { "Reset role" }).size(12.),
                    ),
                );
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("font_role_reset"), reset.rect));
                if reset.clicked() {
                    self.font_roles.choose(role, role.default_face());
                    self.apply_font_choice(ui.ctx());
                }
                if compact && !failed {
                    self.font_license_link(ui, zh);
                }
            });
        });
    }

    fn font_license_link(&mut self, ui: &mut Ui, zh: bool) {
        let label = if zh { "字体许可" } else { "Font licenses" };
        let button = ui.add(egui::Button::new(RichText::new(label).size(12.)).frame(false));
        if button.clicked() {
            self.font_picker.license = true;
        }
    }

    pub(crate) fn font_license(&mut self, ui: &mut Ui) {
        if ui
            .button(if self.lang == Lang::ZhCn {
                "返回字体设置"
            } else {
                "Back to fonts"
            })
            .clicked()
        {
            self.font_picker.license = false;
        }
        egui::ScrollArea::vertical()
            .id_salt("font_license")
            .show(ui, |ui| {
                ui.label("Noto Serif · Inter · JetBrains Mono");
                ui.label(
                    egui::RichText::new(include_str!("../../assets/fonts/reading/OFL.txt"))
                        .size(12.),
                );
            });
    }

    pub(crate) fn font_preview_id(&self, ui: &Ui) -> FontId {
        self.font_picker.role.sample(ui, self.workspace_font_size)
    }

    pub(crate) fn installed_browser(
        &mut self,
        ui: &mut Ui,
        fonts: &[SystemFont],
        pal: &Palette,
    ) -> Vec<usize> {
        let zh = self.lang == Lang::ZhCn;
        let role = self.font_picker.role;
        let fixed = role == Role::Code;
        ui.horizontal(|ui| {
            let label = if zh {
                format!("{} · 已安装字体", role.title(zh))
            } else {
                format!("{} · Installed fonts", role.title(zh))
            };
            ui.label(RichText::new(label).size(13.).color(pal.text_main));
            if !fixed {
                ui.checkbox(
                    &mut self.font_picker.chinese_only,
                    RichText::new(if zh {
                        "支持中文"
                    } else {
                        "Chinese support"
                    })
                    .size(12.),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if !self.font_picker.query.is_empty() && ui.small_button("×").clicked() {
                    self.font_picker.query.clear();
                    self.font_picker.reset_scroll = true;
                }
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.font_picker.query)
                        .id(Id::new("workspace_font_search"))
                        .desired_width((ui.available_width() - 20.).clamp(64., 200.))
                        .margin(egui::Margin::symmetric(9, 5))
                        .hint_text(
                            RichText::new(if zh {
                                "搜索字体名称"
                            } else {
                                "Search fonts"
                            })
                            .color(pal.text_faint),
                        ),
                );
                ui.ctx()
                    .data_mut(|d| d.insert_temp(Id::new("font_search_rect"), search.rect));
                self.font_picker.reset_scroll |= search.changed();
            });
        });
        let query = self.font_picker.query.trim().to_lowercase();
        let chinese_only = !fixed && self.font_picker.chinese_only;
        fonts
            .iter()
            .enumerate()
            .filter_map(|(i, font)| {
                ((!fixed || font.fixed)
                    && (!chinese_only || font.chinese)
                    && (query.is_empty() || font.family.to_lowercase().contains(&query)))
                .then_some(i)
            })
            .collect()
    }

    pub(crate) fn font_scroll(&mut self) -> egui::ScrollArea {
        let list = egui::ScrollArea::vertical()
            .id_salt((
                "font_list",
                self.font_picker.role,
                self.font_picker.chinese_only,
            ))
            .min_scrolled_height(26.)
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.font_picker.reset_scroll) {
            list.vertical_scroll_offset(0.)
        } else {
            list
        }
    }

    pub(crate) fn empty_fonts(&self) -> &'static str {
        let zh = self.lang == Lang::ZhCn;
        if !self.font_picker.query.trim().is_empty() {
            if zh {
                "没有匹配的字体"
            } else {
                "No matching fonts"
            }
        } else if self.font_picker.role == Role::Code {
            if zh {
                "未找到其他等宽字体"
            } else {
                "No other fixed-pitch fonts found"
            }
        } else if self.font_picker.chinese_only {
            if zh {
                "没有找到支持中文的系统字体"
            } else {
                "No fonts with Chinese support found"
            }
        } else if zh {
            "没有找到可用的系统字体"
        } else {
            "No usable system fonts found"
        }
    }

    pub(crate) fn selected_installed(&self) -> Option<Choice> {
        match self.font_roles.face(self.font_picker.role) {
            Face::Installed(choice) => Some(choice),
            _ => None,
        }
    }

    pub(crate) fn select_installed(&mut self, ctx: &egui::Context, font: &SystemFont) {
        let choice = Choice {
            family: font.family.clone(),
            path: font.path.clone(),
            index: font.index,
        };
        self.font_roles
            .choose(self.font_picker.role, Face::Installed(choice));
        self.apply_font_choice(ctx);
    }
}
