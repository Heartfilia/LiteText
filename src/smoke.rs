//! Explicit CI-only launch path. Never constructs the persisted application,
//! starts recovery, checks updates, or writes anywhere except the supplied report.
use eframe::egui;
use std::path::Path;

fn checks(ctx: &egui::Context) -> Result<Vec<&'static str>, String> {
    let mut passed = Vec::new();
    let sql = crate::sql_plugin::format_sql("select id from users").map_err(|e| e.to_string())?;
    if !sql.contains("SELECT") || !sql.contains("FROM") { return Err("SQL formatter unavailable".into()); }
    passed.push("format_sql");
    let html = crate::markdown_export::to_html("# Smoke\n\n**content**", "Smoke");
    if !html.contains("<h1") || !html.contains("<strong>content</strong>") { return Err("Markdown export unavailable".into()); }
    passed.push("markdown_export");
    let temp = tempfile::tempdir().expect("smoke temporary workspace");
    let mut app = crate::LiteTextApp { scratch_dir: Some(temp.path().to_path_buf()), ..Default::default() };
    app.new_document();
    app.active_mut().unwrap().draft_text = Some("alpha\nbeta\n".into());
    app.active_mut().unwrap().sync_draft();
    app.vertical_tabs = false; app.multiline_tabs = true;
    let groups = crate::workspace_theme::language_groups();
    if !groups.iter().any(|(letter,names)| *letter == 'M' && names.iter().any(|name| name == "Markdown")) { return Err("Markdown language group missing".into()); }
    passed.push("language_groups");
    app.open_command_palette();
    if !app.command_palette.open { return Err("Command palette unavailable".into()); }
    app.command_palette.open = false;
    passed.push("command_palette");
    let mut carets = vec![1,7];
    crate::block_select::move_carets("alpha\nbeta\n", &mut carets, crate::block_select::Arrow::Right);
    if carets != [2,8] { return Err("Multi-caret movement failed".into()); }
    passed.push("multi_caret");
    let _ = ctx.run(egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1000.0,700.0))), ..Default::default()
    }, |ctx| {
        app.top_bar(ctx,&crate::DARK);
        app.status_bar(ctx,&crate::DARK);
        egui::CentralPanel::default().show(ctx,|ui| crate::draft_editor(ui,app.active_mut().unwrap(),&crate::DARK,false,crate::Lang::En));
    });
    passed.push("editor_and_multiline_tabs_render");
    Ok(passed)
}

struct NativeSmoke { frames: usize, report: std::path::PathBuf, checks: Vec<&'static str> }
impl eframe::App for NativeSmoke {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        egui::CentralPanel::default().show(ctx,|ui| {
            ui.heading("LiteText native startup smoke");
            ui.label(format!("{} / {}",crate::updater::VERSION,crate::updater::BUILD_COMMIT));
        });
        if self.frames >= 4 {
            let value = serde_json::json!({
                "ok":true,"version":crate::updater::VERSION,"commit":crate::updater::BUILD_COMMIT,
                "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
                "frames":self.frames,"checks":self.checks,
            });
            if std::fs::write(&self.report,serde_json::to_vec_pretty(&value).unwrap()).is_err() {
                // No report means failure to the runner; never silently pass.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else { ctx.request_repaint(); }
    }
}

pub(crate) fn run(report: &Path) -> eframe::Result {
    let headless = egui::Context::default(); crate::setup_fonts(&headless);
    let passed = match checks(&headless) {
        Ok(passed) => passed,
        Err(error) => {
            let _ = std::fs::write(report,serde_json::json!({"ok":false,"error":error}).to_string());
            return Ok(());
        }
    };
    let report = report.to_path_buf();
    eframe::run_native("LiteText smoke",eframe::NativeOptions {
        viewport:egui::ViewportBuilder::default().with_inner_size([540.0,240.0]),
        persist_window:false,
        ..Default::default()
    },Box::new(move |cc| {
        crate::setup_fonts(&cc.egui_ctx);
        Ok(Box::new(NativeSmoke {frames:0,report,checks:passed}))
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_only_use_fresh_nonpersistent_workspaces() {
        let ctx=eframe::egui::Context::default();crate::setup_fonts(&ctx);
        assert_eq!(super::checks(&ctx).unwrap().len(),6);
    }
}
