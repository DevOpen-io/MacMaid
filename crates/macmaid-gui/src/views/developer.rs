use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::widgets::{
    action_button, card_frame, empty_state, page_header, scan_progress_indicator, trailing_label,
};
use eframe::egui::{self, RichText};
use macmaid_core::developer::DeveloperSection;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::system::human_bytes;

#[derive(Default)]
pub struct DeveloperStorageViewState {
    pub is_scanning: bool,
    pub sections: Vec<DeveloperSection>,
    pub has_scanned: bool,
}

pub enum DeveloperStorageAction {
    None,
    TriggerScan,
    StageClean(DeveloperSection),
}

pub use render_developer_view as render_developer_storage_view;

pub fn render_developer_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut DeveloperStorageViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> DeveloperStorageAction {
    let mut action = DeveloperStorageAction::None;
    let t = |key| translate(key, language);

    if page_header(
        ui,
        theme,
        t("Developer Storage"),
        t("Reclaim rebuildable caches without deleting runtimes, tools or project sources."),
        t("Scan Developer Storage"),
        !state.is_scanning,
    ) {
        action = DeveloperStorageAction::TriggerScan;
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(10.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.is_scanning {
            empty_state(
                ui,
                theme,
                t("Scanning developer caches..."),
                progress.is_none(),
            );
            return;
        }
        if state.sections.is_empty() {
            empty_state(ui, theme, t("No developer caches found."), false);
            return;
        }

        for section in &state.sections {
            card_frame(theme, 11).show(ui, |ui| {
                ui.horizontal(|ui| {
                    icon(ui, Icon::Developer, theme.accent(), 18.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&section.name).strong().size(13.0));
                            ui.label(
                                RichText::new(human_bytes(section.bytes))
                                    .color(theme.accent())
                                    .strong(),
                            );
                        });
                        if let Some(path) = &section.path {
                            ui.label(RichText::new(path).size(9.5).color(theme.text_secondary()));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_clean = section.cleanable && section.bytes > 0;
                        let button = action_button(theme, t("Clean"), can_clean, theme.danger());
                        if ui.add_enabled(can_clean, button).clicked() {
                            action = DeveloperStorageAction::StageClean(section.clone());
                        }
                        if !section.cleanable {
                            trailing_label(
                                ui,
                                RichText::new(t("Information only"))
                                    .size(10.0)
                                    .color(theme.text_secondary()),
                            );
                        }
                    });
                });
            });
            ui.add_space(5.0);
        }
    });

    action
}
