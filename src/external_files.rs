//! Non-modal external-file notices. Reads are delegated to reload's existing
//! revision-checked, cancellable transaction; conflicts never change saved_bytes.
use crate::{Lang, LiteTextApp, linkage};
use eframe::egui;

impl LiteTextApp {
    /// A path-only tab has no editable contents. Keep the notice in the tab
    /// itself so a disconnected volume cannot produce a stack of dialogs.
    pub(crate) fn unavailable_file_panel(
        &mut self,
        ui: &mut egui::Ui,
        pal: &crate::Palette,
    ) -> bool {
        let Some(file) = self.active() else {
            return false;
        };
        let Some(reason) = &file.disk.unavailable else {
            return false;
        };
        let zh = self.lang == Lang::ZhCn;
        let id = file.id;
        let loading = self.reload_in_progress(id);
        let retry = egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space((ui.available_height() * 0.2).min(100.0));
            ui.vertical_centered(|ui| {
                ui.set_max_width(ui.available_width().min(520.0));
                ui.heading(if zh { "文件暂不可用" } else { "File unavailable" });
                ui.add_space(8.0);
                ui.add(egui::Label::new(file.path.to_string_lossy()).wrap().selectable(true));
                ui.add_space(8.0);
                ui.label(if zh {
                    "原路径已保留。请连接存储设备或恢复文件访问权限，LiteText 会自动重试。"
                } else {
                    "The original path is saved. Reconnect the drive or restore access and LiteText will retry."
                });
                let detail = file.disk.reload_error.as_ref().unwrap_or(reason);
                ui.add(egui::Label::new(egui::RichText::new(detail).color(pal.text_faint)).wrap());
                ui.add_space(12.0);
                if loading {
                    ui.spinner();
                    false
                } else {
                    let button = egui::Button::new(if zh { "重新读取" } else { "Retry" });
                    ui.add_enabled(self.reload_task.is_none(), button).clicked()
                }
            }).inner
        }).inner;
        if retry {
            self.request_reload(id, true);
        }
        true
    }

    /// Call once per frame after background disk results have been polled.
    /// Clean tabs reload serially in the background. Dirty/failed/missing tabs
    /// remain usable and keep their association and original save baseline.
    pub(crate) fn external_file_notifications(&mut self, ctx: &egui::Context) {
        if crate::new_window::finished() || self.restoring() {
            return;
        }
        if let Some(id) = self
            .files
            .iter()
            .find(|file| {
                if file.disk.unavailable.is_some() {
                    return file.disk.stamp.is_some() && file.disk.reload_error.is_none();
                }
                file.disk.pending == Some(linkage::External::Changed)
                    && !self.editing_table_cell(file.id)
                    && !self.data_tools.following(file.id)
                    && !file.editor_state.read_only
                    && !file.has_unsaved_changes()
                    && !file.disk.retained
                    && file.disk.reload_error.is_none()
            })
            .map(|file| file.id)
        {
            self.request_external_reload(id, false);
        }
        let pending = self
            .files
            .iter()
            .filter(|file| file.disk.pending.is_some())
            .count();
        if pending == 0 {
            return;
        }
        let zh = self.lang == Lang::ZhCn;
        let t = crate::tr(self.lang);
        let visible = self.files.iter().position(|file| {
            file.disk.pending.is_some()
                && !file.disk.notice_dismissed
                && !self.reload_in_progress(file.id)
        });
        let mut choice = 0;
        // An Area with buttons, not a modal Window: never captures keyboard
        // focus, blocks the editor, activates a tab, or repeats a native dialog.
        let pal = &self.workspace_theme.palette(ctx.system_theme());
        let width = 380.0_f32.min((ctx.screen_rect().width() - 72.0).max(220.0));
        egui::Area::new(egui::Id::new("external_file_notice"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -40.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::conflict_ui::frame(pal).show(ui, |ui| {
                    if visible.is_some() {
                        ui.set_width(width);
                    }
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    if let Some(index) = visible {
                        let file = &self.files[index];
                        if crate::conflict_ui::header(
                            ui,
                            t.external_title,
                            if zh { "稍后处理" } else { "Later" },
                            pal,
                        ) {
                            choice = 3;
                        }
                        crate::conflict_ui::path(ui, &file.path, pal);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(match file.disk.pending.as_ref().unwrap() {
                                    linkage::External::Changed => {
                                        if zh {
                                            "磁盘内容已更新，工作副本尚未覆盖。"
                                        } else {
                                            "Disk content changed. Your working copy is preserved."
                                        }
                                    }
                                    linkage::External::Missing => t.external_missing,
                                    linkage::External::Unreadable(_) => t.external_unreadable,
                                })
                                .size(13.0)
                                .color(pal.text_main),
                            )
                            .wrap(),
                        )
                        .on_hover_text(t.external_changed);
                        if let Some(error) = &file.disk.reload_error {
                            ui.add(egui::Label::new(error).wrap());
                        } else if let Some(linkage::External::Unreadable(error)) =
                            &file.disk.pending
                        {
                            ui.add(egui::Label::new(error).wrap());
                        }
                        ui.add_space(2.0);
                        let button_width = (ui.available_width() - 10.0) / 2.0;
                        ui.horizontal(|ui| {
                            let preview = crate::conflict_ui::action(
                                ui,
                                if zh {
                                    "查看差异"
                                } else {
                                    "View differences"
                                },
                                button_width,
                                true,
                                false,
                                pal,
                            );
                            let keep = crate::conflict_ui::action(
                                ui,
                                t.detach_copy,
                                button_width,
                                false,
                                false,
                                pal,
                            )
                            .on_hover_text(if zh {
                                "保留工作区内容；之后按保存可确认覆盖磁盘。"
                            } else {
                                "Keep your edits. Save later to confirm overwriting disk."
                            });
                            #[cfg(test)]
                            ctx.data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::new("external_file_diff_button"),
                                    preview.rect,
                                );
                                data.insert_temp(
                                    egui::Id::new("external_file_keep_button"),
                                    keep.rect,
                                );
                            });
                            if preview.clicked() {
                                choice = 5;
                            }
                            if keep.clicked() {
                                choice = 2;
                            }
                        });
                        ui.add_enabled_ui(!file.editor_state.read_only, |ui| ui.horizontal(|ui| {
                            let reload = crate::conflict_ui::action(
                                ui,
                                t.reload_disk,
                                button_width,
                                false,
                                false,
                                pal,
                            )
                            .on_hover_text(t.reload_warning);
                            #[cfg(test)]
                            ctx.data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::new("external_file_reload_button"),
                                    reload.rect,
                                )
                            });
                            if reload.clicked() {
                                choice = 1;
                            }
                            if file.draft_text.is_some()
                                && file.disk.pending == Some(linkage::External::Changed)
                            {
                                let overwrite = crate::conflict_ui::action(
                                    ui,
                                    if zh {
                                        "覆盖磁盘…"
                                    } else {
                                        "Overwrite disk…"
                                    },
                                    button_width,
                                    false,
                                    true,
                                    pal,
                                )
                                .on_hover_text(if zh {
                                    "以工作副本覆盖磁盘，需要再次确认。"
                                } else {
                                    "Overwrite disk with the working copy. Confirmation required."
                                });
                                #[cfg(test)]
                                ctx.data_mut(|data| {
                                    data.insert_temp(
                                        egui::Id::new("external_file_overwrite_button"),
                                        overwrite.rect,
                                    )
                                });
                                if overwrite.clicked() {
                                    choice = 6;
                                }
                            }
                        }));
                    } else if ui
                        .small_button(if zh {
                            format!("外部文件通知（{pending}）")
                        } else {
                            format!("External file notices ({pending})")
                        })
                        .clicked()
                    {
                        choice = 4;
                    }
                });
            });
        if let Some(index) = visible {
            let id = self.files[index].id;
            match choice {
                1 => self.request_external_reload(id, true),
                2 => {
                    linkage::retain(&mut self.files[index]);
                    // Persist content without changing the disk association or
                    // baseline. Recovery's existing save checks remain active.
                    self.backup_or_report();
                }
                3 => self.files[index].disk.notice_dismissed = true,
                5 => self.open_external_diff(ctx, id),
                6 => {
                    self.save_file(id);
                }
                _ => {}
            }
        } else if choice == 4 {
            for file in &mut self.files {
                file.disk.notice_dismissed = false;
            }
        }
    }
}

#[cfg(test)]
#[path = "external_files_tests.rs"]
mod tests;
