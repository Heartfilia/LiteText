//! Bounded session diagnostics. Never copies free-form network errors, proxy
//! addresses, installation paths or document data into a shareable report.
use eframe::egui;
#[derive(Clone,Default)]
pub(crate) struct State { pub open:bool, stage:&'static str, outcome:&'static str, target:Option<String>, events:Vec<String> }
impl State {
    pub(crate) fn record(&mut self,stage:&'static str,outcome:&'static str,target:Option<&str>){
        self.stage=stage;self.outcome=outcome;
        if let Some(target)=target {self.target=semver::Version::parse(target.trim_start_matches('v')).ok().map(|v|v.to_string());}
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        self.events.push(format!("{now} | {stage} | {outcome}"));
        if self.events.len()>24 {self.events.remove(0);}
    }
    fn report(&self,proxy:bool)->String{
        format!("LiteText update diagnostics\nVersion: {}\nCommit: {}\nPlatform: {}/{}\nProxy: {}\nStage: {}\nResult: {}\nTarget: {}\nInstaller rollback: {}\nHistory (Unix seconds):\n{}\nPrivacy: paths, proxy address and raw errors omitted\n",
            crate::updater::VERSION,crate::updater::BUILD_COMMIT,std::env::consts::OS,std::env::consts::ARCH,
            if proxy {"enabled"}else{"disabled"},self.stage,self.outcome,self.target.as_deref().unwrap_or("not recorded"),
            if self.outcome=="rolled back" {"confirmed by installer"}else{"not confirmed"},self.events.join("\n"))
    }
}
impl crate::LiteTextApp {
    pub(crate) fn update_diagnostics_ui(&mut self,ui:&mut egui::Ui,pal:&crate::Palette){
        let zh=self.lang==crate::Lang::ZhCn;
        if ui.button(if zh {"‹ 返回设置"}else{"‹ Back to settings"}).clicked(){self.updater.diagnostics.open=false;}
        ui.heading(if zh {"更新与发布诊断"}else{"Update & release diagnostics"});
        ui.label(egui::RichText::new(if zh {"仅记录更新流程，不发起下载或安装。"}else{"Inspection only; opening this page does not download or install."}).color(pal.text_faint));
        let d=&self.updater.diagnostics;
        egui::Grid::new("update_diagnostic_summary").spacing([16.0,9.0]).show(ui,|ui|{
            for(label,value)in [
                (if zh {"当前版本"}else{"Current version"},crate::updater::VERSION),
                (if zh {"构建提交"}else{"Commit"},crate::updater::BUILD_COMMIT),
                (if zh {"目标版本"}else{"Target version"},d.target.as_deref().unwrap_or("—")),
                (if zh {"最近阶段"}else{"Last stage"},if d.stage.is_empty(){"—"}else{d.stage}),
                (if zh {"最近结果"}else{"Last result"},if d.outcome.is_empty(){"—"}else{d.outcome}),
                (if zh {"回滚"}else{"Rollback"},if d.outcome=="rolled back" {if zh {"安装助手确认已回退"}else{"Confirmed by installer"}}else{if zh {"未收到回滚确认"}else{"Not confirmed"}}),
            ]{ui.label(egui::RichText::new(label).color(pal.text_faint));ui.label(value);ui.end_row();}
        });
        ui.add_space(12.0);
        let copy=ui.button(if zh {"复制脱敏报告"}else{"Copy redacted report"});
        ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new("update_diagnostics_copy_rect"),copy.rect));
        if copy.clicked(){ui.ctx().copy_text(self.updater.diagnostics.report(self.updates.proxy_is_enabled()));}
        ui.label(egui::RichText::new(if zh {"报告不含代理地址、凭据、安装路径或原始错误。阶段失败时请结合更新页错误提示排查。"}else{"Report omits proxy addresses, credentials, install paths and raw errors. Consult the update page for detailed errors."}).small().color(pal.text_faint));
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false,false]).max_height(180.0).show(ui,|ui|{
            if self.updater.diagnostics.events.is_empty(){ui.label(if zh {"本次运行暂无更新事件"}else{"No update events this session"});}
            for event in self.updater.diagnostics.events.iter().rev(){ui.label(egui::RichText::new(event).monospace().size(12.0));}
        });
        ui.label(egui::RichText::new(if zh {"流程记录仅保留本次运行最近 24 项；安装助手的最近结果来自现有状态文件。未记录不代表成功，也不代表从未发生回滚。"}else{"Keeps the latest 24 session events. Installer results come from its status file. Missing evidence does not imply success or absence of rollback."}).small().color(pal.text_faint));
    }
}
#[cfg(test)]mod tests{
    #[test]fn history_is_bounded_and_target_is_validated(){
        let mut d=super::State::default();for _ in 0..50 {d.record("check","failed",Some("https://user:secret@proxy/path"));}
        let report=d.report(true);assert_eq!(d.events.len(),24);assert!(!report.contains("secret"));assert!(d.target.is_none());
        d.record("download","ready",Some("v1.2.3"));assert_eq!(d.target.as_deref(),Some("1.2.3"));
        assert!(d.report(false).contains("not confirmed"));
    }
}
