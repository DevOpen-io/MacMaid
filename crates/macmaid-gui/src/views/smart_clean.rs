use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::widgets::{
    card_frame, empty_state, page_header, row_frame, scan_progress_indicator, selection_button,
    summary_bar, trailing_label,
};
use eframe::egui::{self, RichText};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::models::{CleanupItem, CleanupProfile};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;

pub struct SmartCleanViewState {
    pub profile: CleanupProfile,
    pub include_trash: bool,
    pub include_system_temp: bool,
    pub is_scanning: bool,
    pub has_scanned: bool,
    pub items: Vec<CleanupItem>,
    pub selected_ids: HashSet<String>,
}

impl Default for SmartCleanViewState {
    fn default() -> Self {
        Self {
            profile: CleanupProfile::Safe,
            include_trash: false,
            include_system_temp: false,
            is_scanning: false,
            has_scanned: false,
            items: Vec::new(),
            selected_ids: HashSet::new(),
        }
    }
}

pub enum SmartCleanAction {
    None,
    TriggerScan {
        profile: CleanupProfile,
        include_trash: bool,
        include_system_temp: bool,
    },
    StageClean(Vec<CleanupItem>),
}

pub fn render_smart_clean_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut SmartCleanViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> SmartCleanAction {
    let mut action = SmartCleanAction::None;
    let t = |key| translate(key, language);

    if page_header(
        ui,
        theme,
        t("Smart Clean"),
        t("Review caches, logs and rebuildable files before removing anything."),
        t("Scan Now"),
        !state.is_scanning,
    ) {
        action = SmartCleanAction::TriggerScan {
            profile: state.profile,
            include_trash: state.include_trash,
            include_system_temp: state.include_system_temp,
        };
    }

    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(10.0);
    card_frame(theme, 11).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", t("Profile"))).strong());
            for (profile, key) in [
                (CleanupProfile::Safe, "Safe"),
                (CleanupProfile::Deep, "Deep"),
                (CleanupProfile::Developer, "Developer"),
                (CleanupProfile::Aggressive, "Aggressive"),
            ] {
                if selection_button(ui, theme, t(key), state.profile == profile) {
                    state.profile = profile;
                    state.items.clear();
                    state.selected_ids.clear();
                    state.has_scanned = false;
                }
            }
            ui.separator();
            ui.checkbox(&mut state.include_trash, t("Include Trash"));
            ui.checkbox(&mut state.include_system_temp, t("System Temp"));
        });
    });

    ui.add_space(10.0);

    if !state.items.is_empty() {
        let selected_bytes: u64 = state
            .items
            .iter()
            .filter(|item| state.selected_ids.contains(&item.id))
            .map(|item| item.estimated_bytes)
            .sum();
        if summary_bar(
            ui,
            theme,
            &format!(
                "{} {} · {}",
                human_bytes(selected_bytes),
                t("selected"),
                state.items.len()
            ),
            t("Estimated size is not a guarantee of reclaimed space."),
            t("Clean"),
            !state.selected_ids.is_empty(),
        ) {
            let selected = state
                .items
                .iter()
                .filter(|item| state.selected_ids.contains(&item.id))
                .cloned()
                .collect::<Vec<_>>();
            action = SmartCleanAction::StageClean(selected);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button(t("Select All")).clicked() {
                state.selected_ids = state.items.iter().map(|item| item.id.clone()).collect();
            }
            if ui.button(t("Deselect All")).clicked() {
                state.selected_ids.clear();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                trailing_label(
                    ui,
                    RichText::new(format!(
                        "{} / {} {}",
                        state.selected_ids.len(),
                        state.items.len(),
                        t("items")
                    ))
                    .size(11.0)
                    .color(theme.text_secondary()),
                );
            });
        });
        ui.add_space(8.0);
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.is_scanning {
            empty_state(ui, theme, t("Scanning..."), progress.is_none());
        } else if state.items.is_empty() {
            empty_state(
                ui,
                theme,
                if state.has_scanned {
                    t("No items found.")
                } else {
                    t("No items scanned yet.")
                },
                false,
            );
        } else {
            for item in &state.items {
                let mut checked = state.selected_ids.contains(&item.id);
                let path = item
                    .path
                    .as_ref()
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or_else(|| item.label.clone());
                row_frame(theme, 9).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                state.selected_ids.insert(item.id.clone());
                            } else {
                                state.selected_ids.remove(&item.id);
                            }
                        }
                        icon(ui, Icon::Clean, risk_color(theme, item), 16.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(category_title(&item.category, language))
                                        .size(9.5)
                                        .color(theme.text_secondary()),
                                );
                                ui.label(RichText::new(&item.label).strong().size(12.5));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        trailing_label(
                                            ui,
                                            RichText::new(human_bytes(item.estimated_bytes))
                                                .color(theme.accent())
                                                .strong(),
                                        );
                                    },
                                );
                            });
                            ui.label(RichText::new(path).size(10.5).color(theme.text_secondary()));
                        });
                    });
                });
                ui.add_space(4.0);
            }
        }
    });

    action
}

fn category_title(
    category: &macmaid_core::models::CleanupCategory,
    language: Language,
) -> &'static str {
    translate(
        match category {
            macmaid_core::models::CleanupCategory::UserCaches => "User caches",
            macmaid_core::models::CleanupCategory::BrowserCaches => "Browser caches",
            macmaid_core::models::CleanupCategory::AppCaches => "Application caches",
            macmaid_core::models::CleanupCategory::Logs => "Logs & diagnostics",
            macmaid_core::models::CleanupCategory::Developer => "Developer tools",
            macmaid_core::models::CleanupCategory::PackageManagers => "Package-manager caches",
            macmaid_core::models::CleanupCategory::Temporary => "Temporary files",
            macmaid_core::models::CleanupCategory::Trash => "Trash",
            macmaid_core::models::CleanupCategory::Installers => "Installer files",
        },
        language,
    )
}

fn risk_color(theme: &ThemeMode, item: &CleanupItem) -> eframe::egui::Color32 {
    match item.risk {
        macmaid_core::models::RiskLevel::Safe => theme.success(),
        macmaid_core::models::RiskLevel::Moderate => theme.warning(),
        _ => theme.danger(),
    }
}
