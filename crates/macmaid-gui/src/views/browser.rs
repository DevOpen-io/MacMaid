use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::widgets::{
    action_button, card_frame, empty_state, page_header, scan_progress_indicator,
};
use eframe::egui::{self, RichText};
use macmaid_core::browser_storage::BrowserProfileReport;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Default)]
pub struct BrowserPrivacyViewState {
    pub reports: Vec<BrowserProfileReport>,
    pub selected_cache_paths: HashSet<String>,
    pub is_scanning: bool,
}

pub enum BrowserPrivacyAction {
    None,
    Refresh,
    StageClean(Vec<PathBuf>),
}

pub fn render_browser_privacy_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut BrowserPrivacyViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> BrowserPrivacyAction {
    let mut action = BrowserPrivacyAction::None;
    let t = |key| translate(key, language);

    if page_header(
        ui,
        theme,
        t("Browser Privacy"),
        t("Cookies, sessions, history and site data are never selected."),
        t("Inspect Browsers"),
        !state.is_scanning,
    ) {
        action = BrowserPrivacyAction::Refresh;
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(10.0);

    if state.reports.is_empty() {
        empty_state(
            ui,
            theme,
            if state.is_scanning {
                t("Scanning browser storage...")
            } else {
                t("No storage data yet.")
            },
            state.is_scanning && progress.is_none(),
        );
        return action;
    }

    let selected_bytes: u64 = state
        .reports
        .iter()
        .flat_map(|report| report.cache_paths.iter())
        .filter(|entry| state.selected_cache_paths.contains(&entry.path))
        .map(|entry| entry.bytes)
        .sum();

    card_frame(theme, 12).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} {} · {} {} · {}",
                    human_bytes(selected_bytes),
                    t("selected"),
                    state.selected_cache_paths.len(),
                    t("items"),
                    t("Disposable cache")
                ))
                .strong()
                .color(theme.accent()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_clean = !state.selected_cache_paths.is_empty();
                let clean =
                    action_button(theme, t("Clean Browser Caches"), can_clean, theme.danger());
                if ui.add_enabled(can_clean, clean).clicked() {
                    action = BrowserPrivacyAction::StageClean(
                        state
                            .selected_cache_paths
                            .iter()
                            .map(PathBuf::from)
                            .collect(),
                    );
                }
                if ui.button(t("Select All")).clicked() {
                    state.selected_cache_paths = state
                        .reports
                        .iter()
                        .flat_map(|report| {
                            report.cache_paths.iter().map(|entry| entry.path.clone())
                        })
                        .collect();
                }
                if ui.button(t("Deselect All")).clicked() {
                    state.selected_cache_paths.clear();
                }
            });
        });
    });

    ui.add_space(10.0);
    egui::ScrollArea::vertical().show(ui, |ui| {
        for report in &state.reports {
            card_frame(theme, 11).show(ui, |ui| {
                ui.horizontal(|ui| {
                    icon(ui, Icon::Browser, theme.accent(), 18.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(format!("{} · {}", report.browser, report.profile))
                                .strong()
                                .size(13.0),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}: {}   ·   {}: {}",
                                t("Disposable cache"),
                                human_bytes(report.cache_bytes),
                                t("Protected site data"),
                                human_bytes(report.persistent_bytes)
                            ))
                            .size(11.0)
                            .color(theme.text_secondary()),
                        );
                    });
                });
                ui.add_space(6.0);

                for entry in &report.cache_paths {
                    let mut checked = state.selected_cache_paths.contains(&entry.path);
                    let name = PathBuf::from(&entry.path)
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| entry.path.clone());
                    if ui
                        .checkbox(
                            &mut checked,
                            RichText::new(format!(
                                "{} · {} · {}",
                                name,
                                human_bytes(entry.bytes),
                                t("Disposable cache")
                            ))
                            .size(11.5),
                        )
                        .changed()
                    {
                        if checked {
                            state.selected_cache_paths.insert(entry.path.clone());
                        } else {
                            state.selected_cache_paths.remove(&entry.path);
                        }
                    }
                }

                if !report.persistent_paths.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            t("Protected site data"),
                            t("Cookies, sessions, history and site data are never selected.")
                        ))
                        .size(10.5)
                        .color(theme.text_secondary()),
                    );
                }
            });
            ui.add_space(6.0);
        }
    });

    action
}
