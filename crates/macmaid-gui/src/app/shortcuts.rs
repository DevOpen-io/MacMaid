//! Keyboard shortcuts. The global ones are refused while a review modal is open.

use super::*;

impl MacMaidGuiApp {
    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // While a review is open nothing behind it may change: no tab switch and no rescan that
        // would replace the items the review was built from.
        if self.review_modal.staged.is_some() {
            return;
        }
        let shortcut_tabs = [
            NavTab::SmartClean,
            NavTab::AppUninstaller,
            NavTab::ProjectPurge,
            NavTab::DeveloperStorage,
            NavTab::MemoryManagement,
            NavTab::StorageTreemap,
            NavTab::DuplicateFinder,
            NavTab::LargeFiles,
            NavTab::SmartDownloads,
        ];
        let keys = [
            egui::Key::Num1,
            egui::Key::Num2,
            egui::Key::Num3,
            egui::Key::Num4,
            egui::Key::Num5,
            egui::Key::Num6,
            egui::Key::Num7,
            egui::Key::Num8,
            egui::Key::Num9,
        ];
        for (tab, key) in shortcut_tabs.into_iter().zip(keys) {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, key)) {
                self.current_tab = tab;
            }
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma)) {
            self.current_tab = NavTab::Settings;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            self.refresh_current(ctx);
        }
    }
}
