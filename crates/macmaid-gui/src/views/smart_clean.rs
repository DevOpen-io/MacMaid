use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, circular_scan_gauge, page_header_with_icon, rich_empty_state,
    row_frame, safety_assurance_strip, scan_progress_indicator, segmented_bar, selection_button,
    summary_bar, trailing_label, ScanGaugeProps,
};
use eframe::egui::{self, Color32, RichText};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::models::{CleanupCategory, CleanupItem, CleanupProfile, RiskLevel};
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
    pub category_filter: Option<CleanupCategory>,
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
            category_filter: None,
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
    let accent = NavTab::SmartClean.accent_color(theme);

    if page_header_with_icon(
        ui,
        theme,
        NavTab::SmartClean,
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
    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (Icon::Trash, theme.success(), t("Trash-First Recovery")),
            (Icon::Shield, accent, t("Symlink & Ownership Verified")),
            (Icon::Lock, theme.teal(), t("System Integrity Preserved")),
        ],
    );
    ui.add_space(8.0);

    // CleanMyMac Hero Care Card: circular ring gauge + profile controls + category composition bar.
    let total_found_bytes: u64 = state.items.iter().map(|i| i.estimated_bytes).sum();
    let selected_bytes: u64 = state
        .items
        .iter()
        .filter(|i| state.selected_ids.contains(&i.id))
        .map(|i| i.estimated_bytes)
        .sum();

    card_frame(theme, 12).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (gauge_frac, top_text, bottom_text) = if state.is_scanning {
                (None, t("Scanning").to_string(), t("Smart Scan").to_string())
            } else if !state.items.is_empty() {
                let frac = if total_found_bytes > 0 {
                    selected_bytes as f32 / total_found_bytes as f32
                } else {
                    1.0
                };
                (
                    Some(frac),
                    human_bytes(total_found_bytes),
                    t("Reclaimable").to_string(),
                )
            } else {
                (
                    None,
                    t("Smart Scan").to_string(),
                    t("Ready to Scan").to_string(),
                )
            };
            circular_scan_gauge(
                ui,
                theme,
                ScanGaugeProps {
                    accent,
                    fraction: gauge_frac,
                    center_top: &top_text,
                    center_bottom: &bottom_text,
                    scanning: state.is_scanning,
                    radius: 44.0,
                },
            );
            ui.add_space(10.0);
            ui.vertical(|ui| {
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
                            state.category_filter = None;
                            state.has_scanned = false;
                        }
                    }
                });
                ui.add_space(3.0);
                let profile_note = match state.profile {
                    CleanupProfile::Safe => t("Only verified disposable caches"),
                    CleanupProfile::Deep => t("Adds removable app & build caches"),
                    CleanupProfile::Developer | CleanupProfile::Aggressive => {
                        t("Includes Xcode/Docker/Homebrew caches")
                    }
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(profile_note)
                            .size(11.0)
                            .color(theme.text_secondary()),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut state.include_trash, t("Include Trash"));
                    ui.checkbox(&mut state.include_system_temp, t("System Temp"));
                });
            });
        });

        if !state.items.is_empty() && total_found_bytes > 0 {
            ui.add_space(8.0);
            let categories = collect_category_totals(&state.items);
            let seg_tips: Vec<String> = categories
                .iter()
                .map(|(cat, _, bytes)| {
                    format!("{}: {}", category_title(cat, language), human_bytes(*bytes))
                })
                .collect();
            let segments: Vec<(f32, Color32, &str)> = categories
                .iter()
                .zip(seg_tips.iter())
                .map(|((cat, _, bytes), tip)| {
                    (
                        *bytes as f32 / total_found_bytes as f32,
                        category_color(theme, cat),
                        tip.as_str(),
                    )
                })
                .collect();
            segmented_bar(ui, theme, &segments, 7.0);
        }
    });

    ui.add_space(8.0);

    if !state.items.is_empty() {
        if summary_bar(
            ui,
            theme,
            &format!(
                "{} {} · {} / {} {}",
                human_bytes(selected_bytes),
                t("selected"),
                state.selected_ids.len(),
                state.items.len(),
                t("items")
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

        // CCleaner-style category filter chips & quick selection actions.
        ui.horizontal_wrapped(|ui| {
            if selection_button(
                ui,
                theme,
                t("All categories"),
                state.category_filter.is_none(),
            ) {
                state.category_filter = None;
            }
            for (cat, count, _) in collect_category_totals(&state.items) {
                let chip = format!("{} ({count})", category_title(&cat, language));
                let active = state.category_filter.as_ref() == Some(&cat);
                if selection_button(ui, theme, &chip, active) {
                    state.category_filter = Some(cat);
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Select Safe Cleanup")).clicked() {
                state.selected_ids = state
                    .items
                    .iter()
                    .filter(|item| item.risk == RiskLevel::Safe)
                    .map(|item| item.id.clone())
                    .collect();
            }
            if ui.button(t("Select All Items")).clicked() {
                // Emptying the Trash is permanent and must be reviewed on its own, so "all"
                // never includes it; it can still be ticked by hand.
                state.selected_ids = state
                    .items
                    .iter()
                    .filter(|item| item.category != CleanupCategory::Trash)
                    .map(|item| item.id.clone())
                    .collect();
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
        ui.add_space(6.0);
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.is_scanning {
            rich_empty_state(
                ui,
                theme,
                Icon::Clean,
                accent,
                t("Scanning..."),
                t("Review caches, logs and rebuildable files before removing anything."),
                progress.is_none(),
            );
        } else if state.items.is_empty() {
            rich_empty_state(
                ui,
                theme,
                Icon::Clean,
                accent,
                if state.has_scanned {
                    t("No items found.")
                } else {
                    t("No items scanned yet.")
                },
                t("Only verified disposable caches"),
                false,
            );
        } else {
            for item in &state.items {
                if let Some(filter) = &state.category_filter {
                    if &item.category != filter {
                        continue;
                    }
                }
                let mut checked = state.selected_ids.contains(&item.id);
                let path = item
                    .path
                    .as_ref()
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or_else(|| item.label.clone());
                let r_color = risk_color(theme, item);
                row_frame(theme, 9).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                state.selected_ids.insert(item.id.clone());
                            } else {
                                state.selected_ids.remove(&item.id);
                            }
                        }
                        icon(ui, Icon::Clean, category_color(theme, &item.category), 15.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        trailing_label(
                                            ui,
                                            RichText::new(human_bytes(item.estimated_bytes))
                                                .color(accent)
                                                .strong(),
                                        );
                                        badge_pill(
                                            ui,
                                            r_color.gamma_multiply(0.16),
                                            r_color,
                                            risk_label(&item.risk, language),
                                        );
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                badge_pill(
                                                    ui,
                                                    theme.surface_subtle(),
                                                    theme.text_secondary(),
                                                    category_title(&item.category, language),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&item.label)
                                                            .strong()
                                                            .size(12.5),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(&item.label);
                                            },
                                        );
                                    },
                                );
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&path)
                                        .size(10.0)
                                        .color(theme.text_secondary()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&path);
                        });
                    });
                });
                ui.add_space(4.0);
            }
        }
    });

    action
}

fn collect_category_totals(items: &[CleanupItem]) -> Vec<(CleanupCategory, usize, u64)> {
    let order = [
        CleanupCategory::UserCaches,
        CleanupCategory::BrowserCaches,
        CleanupCategory::AppCaches,
        CleanupCategory::Logs,
        CleanupCategory::Developer,
        CleanupCategory::PackageManagers,
        CleanupCategory::Temporary,
        CleanupCategory::Trash,
        CleanupCategory::Installers,
    ];
    let mut out = Vec::new();
    for cat in order {
        let mut count = 0usize;
        let mut bytes = 0u64;
        for item in items {
            if item.category == cat {
                count += 1;
                bytes = bytes.saturating_add(item.estimated_bytes);
            }
        }
        if count > 0 {
            out.push((cat, count, bytes));
        }
    }
    out
}

fn category_color(theme: &ThemeMode, category: &CleanupCategory) -> Color32 {
    match category {
        CleanupCategory::UserCaches => theme.accent(),
        CleanupCategory::BrowserCaches => theme.teal(),
        CleanupCategory::AppCaches => theme.purple(),
        CleanupCategory::Logs => theme.warning(),
        CleanupCategory::Developer => theme.indigo(),
        CleanupCategory::PackageManagers => theme.pink(),
        CleanupCategory::Temporary => theme.text_secondary(),
        CleanupCategory::Trash => theme.danger(),
        CleanupCategory::Installers => theme.success(),
    }
}

fn category_title(category: &CleanupCategory, language: Language) -> &'static str {
    translate(
        match category {
            CleanupCategory::UserCaches => "User caches",
            CleanupCategory::BrowserCaches => "Browser caches",
            CleanupCategory::AppCaches => "Application caches",
            CleanupCategory::Logs => "Logs & diagnostics",
            CleanupCategory::Developer => "Developer tools",
            CleanupCategory::PackageManagers => "Package-manager caches",
            CleanupCategory::Temporary => "Temporary files",
            CleanupCategory::Trash => "Trash",
            CleanupCategory::Installers => "Installer files",
        },
        language,
    )
}

fn risk_label(risk: &RiskLevel, language: Language) -> &'static str {
    match risk {
        RiskLevel::Safe => translate("Low risk", language),
        RiskLevel::Moderate => translate("Moderate risk", language),
        _ => translate("High risk", language),
    }
}

fn risk_color(theme: &ThemeMode, item: &CleanupItem) -> Color32 {
    match item.risk {
        RiskLevel::Safe => theme.success(),
        RiskLevel::Moderate => theme.warning(),
        _ => theme.danger(),
    }
}
