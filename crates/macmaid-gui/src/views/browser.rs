use crate::icons::{icon, icon_badge, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::{space, text, ThemeMode};
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, danger_button, item_label, page_header_with_icon, rich_empty_state,
    safety_assurance_strip, scan_progress_indicator, segmented_bar, separator, split_footer,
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
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::BrowserPrivacy,
        t("Browser Privacy"),
        t("Cookies, sessions, history and site data are never selected."),
        t("Inspect Browsers"),
        !state.is_scanning,
    ) {
        action = BrowserPrivacyAction::Refresh;
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (Icon::Lock, theme.success(), t("Cookies Preserved")),
            (
                Icon::Shield,
                theme.success(),
                t("Passwords & Bookmarks Untouched"),
            ),
            (Icon::Clean, accent, t("Caches Only")),
        ],
    );
    ui.add_space(10.0);

    if state.reports.is_empty() {
        rich_empty_state(
            ui,
            theme,
            Icon::Browser,
            accent,
            if state.is_scanning {
                t("Scanning browser storage...")
            } else {
                t("No storage data yet.")
            },
            t("Cookies, sessions, history and site data are never selected."),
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

    ui.horizontal_wrapped(|ui| {
        if ui.button(t("Select All")).clicked() {
            state.selected_cache_paths = state
                .reports
                .iter()
                .flat_map(|report| report.cache_paths.iter().map(|entry| entry.path.clone()))
                .collect();
        }
        if ui.button(t("Deselect All")).clicked() {
            state.selected_cache_paths.clear();
        }
    });
    ui.add_space(space::SM);

    let has_reports = !state.reports.is_empty();
    let (content_rect, footer_rect) = split_footer(ui, 76.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
        for report in &state.reports {
            card_frame(theme, 12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (run_bg, run_fg, run_text) = if report.is_running {
                            (
                                theme.warning().gamma_multiply(0.18),
                                theme.warning(),
                                t("Browser running"),
                            )
                        } else {
                            (
                                theme.success().gamma_multiply(0.16),
                                theme.success(),
                                t("Browser closed"),
                            )
                        };
                        badge_pill(ui, run_bg, run_fg, run_text);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            icon_badge(
                                ui,
                                Icon::Browser,
                                accent.gamma_multiply(0.16),
                                accent,
                                30.0,
                            );
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{} · {}",
                                            report.browser, report.profile
                                        ))
                                        .strong()
                                        .size(13.5),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{}: {} · {}: {}",
                                            t("Disposable caches"),
                                            human_bytes(report.cache_bytes),
                                            t("Protected site data"),
                                            human_bytes(report.persistent_bytes)
                                        ))
                                        .size(11.0)
                                        .color(theme.text_secondary()),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    });
                });

                let combined = (report.cache_bytes + report.persistent_bytes).max(1) as f32;
                let cache_frac = report.cache_bytes as f32 / combined;
                let persist_frac = report.persistent_bytes as f32 / combined;
                let cache_tip = format!(
                    "{}: {}",
                    t("Disposable caches"),
                    human_bytes(report.cache_bytes)
                );
                let persist_tip = format!(
                    "{}: {}",
                    t("Protected site data"),
                    human_bytes(report.persistent_bytes)
                );
                ui.add_space(6.0);
                segmented_bar(
                    ui,
                    theme,
                    &[
                        (cache_frac, accent, &cache_tip),
                        (persist_frac, theme.success(), &persist_tip),
                    ],
                    7.0,
                );
                ui.add_space(8.0);

                if report.is_running {
                    ui.horizontal(|ui| {
                        icon(ui, Icon::AlertTriangle, theme.warning(), 13.0);
                        ui.label(
                            RichText::new(t("Close browser before cleaning"))
                                .size(11.0)
                                .color(theme.warning()),
                        );
                    });
                    ui.add_space(4.0);
                }

                for entry in &report.cache_paths {
                    let mut checked = state.selected_cache_paths.contains(&entry.path);
                    let name = PathBuf::from(&entry.path)
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| entry.path.clone());
                    egui::Frame::NONE
                        .fill(theme.elevated_bg())
                        .corner_radius(theme.corner_radius_sm())
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut checked, "").changed() {
                                    if checked {
                                        state.selected_cache_paths.insert(entry.path.clone());
                                    } else {
                                        state.selected_cache_paths.remove(&entry.path);
                                    }
                                }
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                badge_pill(
                                                    ui,
                                                    theme.surface_subtle(),
                                                    accent,
                                                    &human_bytes(entry.bytes),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&name)
                                                                    .strong()
                                                                    .size(12.0),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&entry.path)
                                                .size(10.0)
                                                .color(theme.text_secondary()),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&entry.path);
                                });
                            });
                        });
                    ui.add_space(4.0);
                }

                if !report.persistent_paths.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        icon(ui, Icon::Lock, theme.success(), 12.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{} · {}",
                                    t("Protected personal data (excluded)"),
                                    t("Cookies, sessions, history and site data are never selected.")
                                ))
                                .size(10.5)
                                .color(theme.text_secondary()),
                            )
                            .wrap(),
                        );
                    });
                }
            });
            ui.add_space(8.0);
        }
    });
    });

    if has_reports {
        ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            separator(ui, theme);
            ui.add_space(space::MD);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_clean = !state.selected_cache_paths.is_empty();
                    if danger_button(ui, theme, t("Clean Browser Caches"), can_clean).clicked() {
                        action = BrowserPrivacyAction::StageClean(
                            state
                                .selected_cache_paths
                                .iter()
                                .map(PathBuf::from)
                                .collect(),
                        );
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{} {} · {} {}",
                                        human_bytes(selected_bytes),
                                        t("selected"),
                                        state.selected_cache_paths.len(),
                                        item_label(state.selected_cache_paths.len(), language)
                                    ))
                                    .size(text::BODY)
                                    .strong()
                                    .color(theme.text_primary()),
                                )
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(t("Disposable caches"))
                                        .size(text::META)
                                        .color(theme.text_secondary()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        });
    }

    action
}
