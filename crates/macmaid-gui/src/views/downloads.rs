use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, item_label, page_header_with_icon, rich_empty_state, row_frame,
    scan_progress_indicator, segmented_bar, selection_button, split_footer, summary_bar,
    trailing_label,
};
use eframe::egui::{self, RichText};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::smart_downloads::{DownloadItem, SmartDownloadsReport};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DownloadTab {
    Installers,
    Archives,
    Incomplete,
    Duplicates,
}

pub struct SmartDownloadsViewState {
    pub current_subtab: DownloadTab,
    pub report: Option<SmartDownloadsReport>,
    pub selected_paths: HashSet<String>,
    pub is_scanning: bool,
    pub min_age_days: u64,
}

impl Default for SmartDownloadsViewState {
    fn default() -> Self {
        Self {
            current_subtab: DownloadTab::Installers,
            report: None,
            selected_paths: HashSet::new(),
            is_scanning: false,
            min_age_days: 30,
        }
    }
}

pub enum SmartDownloadsAction {
    None,
    TriggerScan(u64),
    StageTrash(Vec<PathBuf>),
}

/// Computes selected bytes across all four Smart Downloads subtabs so the staged total always
/// reflects every selected path in the batch.
pub fn total_selected_download_bytes(
    report: &SmartDownloadsReport,
    selected_paths: &HashSet<String>,
) -> u64 {
    report
        .installers
        .iter()
        .chain(report.archives.iter())
        .chain(report.incomplete.iter())
        .chain(report.duplicates.iter())
        .filter(|item| selected_paths.contains(&item.path))
        .map(|item| item.size)
        .sum()
}

pub fn render_smart_downloads_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut SmartDownloadsViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> SmartDownloadsAction {
    let mut action = SmartDownloadsAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::SmartDownloads,
        t("Smart Downloads"),
        t("Installers, archives, incomplete files and duplicates are reviewed before removal."),
        t("Scan Downloads"),
        !state.is_scanning,
    ) {
        action = SmartDownloadsAction::TriggerScan(state.min_age_days);
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);

    // Age threshold selector bar
    card_frame(theme, 10).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            icon(ui, Icon::Sliders, accent, 14.0);
            ui.label(
                RichText::new(format!("{}:", t("Age threshold")))
                    .strong()
                    .size(12.0),
            );
            for days in [7u64, 14, 30, 90] {
                let label = format!("{days}+ {}", t("days"));
                if selection_button(ui, theme, &label, state.min_age_days == days) {
                    state.min_age_days = days;
                    action = SmartDownloadsAction::TriggerScan(days);
                }
            }
        });
    });
    ui.add_space(8.0);

    let Some(report) = state.report.as_ref() else {
        rich_empty_state(
            ui,
            theme,
            Icon::Downloads,
            accent,
            if state.is_scanning {
                t("Scanning Downloads...")
            } else {
                t("Scan Downloads")
            },
            t("Installers, archives, incomplete files and duplicates are reviewed before removal."),
            state.is_scanning && progress.is_none(),
        );
        return action;
    };

    let cat_totals = [
        (
            DownloadTab::Installers,
            t("Installers (.dmg, .pkg)"),
            &report.installers,
            accent,
        ),
        (
            DownloadTab::Archives,
            t("Archives (.zip, .tar)"),
            &report.archives,
            theme.warning(),
        ),
        (
            DownloadTab::Incomplete,
            t("Incomplete (.crdownload)"),
            &report.incomplete,
            theme.danger(),
        ),
        (
            DownloadTab::Duplicates,
            t("Verified copies (same name and content)"),
            &report.duplicates,
            theme.accent(),
        ),
    ];

    let all_bytes: u64 = cat_totals
        .iter()
        .flat_map(|(_, _, vec, _)| vec.iter())
        .map(|i| i.size)
        .sum();
    if all_bytes > 0 {
        let seg_tips: Vec<String> = cat_totals
            .iter()
            .map(|(_, title, vec, _)| {
                let sz: u64 = vec.iter().map(|i| i.size).sum();
                format!("{title}: {}", human_bytes(sz))
            })
            .collect();
        let segments: Vec<(f32, egui::Color32, &str)> = cat_totals
            .iter()
            .zip(seg_tips.iter())
            .map(|((_, _, vec, color), tip)| {
                let sz: u64 = vec.iter().map(|i| i.size).sum();
                (sz as f32 / all_bytes as f32, *color, tip.as_str())
            })
            .collect();
        segmented_bar(ui, theme, &segments, 7.0);
        ui.add_space(8.0);
    }

    ui.horizontal_wrapped(|ui| {
        for (tab, label, vec, _) in cat_totals {
            let tab_bytes: u64 = vec.iter().map(|i| i.size).sum();
            let text = format!("{label} ({} · {})", vec.len(), human_bytes(tab_bytes));
            if selection_button(ui, theme, &text, state.current_subtab == tab) {
                state.current_subtab = tab;
            }
        }
    });
    ui.add_space(8.0);

    let items: &[DownloadItem] = match state.current_subtab {
        DownloadTab::Installers => &report.installers,
        DownloadTab::Archives => &report.archives,
        DownloadTab::Incomplete => &report.incomplete,
        DownloadTab::Duplicates => &report.duplicates,
    };
    let selected_bytes = total_selected_download_bytes(report, &state.selected_paths);

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button(t("Select Safe Cleanable")).clicked() {
            // Only old installer images are pre-selected. Partial downloads and copies are the
            // user's call and are ticked by hand.
            state.selected_paths = report
                .installers
                .iter()
                .map(|item| item.path.clone())
                .collect();
        }
        if ui.button(t("Select All")).clicked() {
            for item in items {
                state.selected_paths.insert(item.path.clone());
            }
        }
        if ui.button(t("Deselect All")).clicked() {
            state.selected_paths.clear();
        }
    });
    ui.add_space(8.0);

    let (content_rect, footer_rect) = split_footer(ui, 76.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            if items.is_empty() {
                rich_empty_state(
                    ui,
                    theme,
                    Icon::CheckCircle,
                    theme.success(),
                    t("No files in this category."),
                    "",
                    false,
                );
                return;
            }
            for item in items {
                let mut checked = state.selected_paths.contains(&item.path);
                row_frame(theme, 10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut checked, "").changed() {
                            if checked {
                                state.selected_paths.insert(item.path.clone());
                            } else {
                                state.selected_paths.remove(&item.path);
                            }
                        }
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        trailing_label(
                                            ui,
                                            RichText::new(human_bytes(item.size))
                                                .color(accent)
                                                .strong(),
                                        );
                                        badge_pill(
                                            ui,
                                            theme.surface_subtle(),
                                            theme.text_secondary(),
                                            &format!("{} {}", item.age_days, t("days")),
                                        );
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&item.name)
                                                            .strong()
                                                            .size(12.5),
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
                                    RichText::new(&item.path)
                                        .size(10.0)
                                        .color(theme.text_secondary()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&item.path);
                        });
                    });
                });
                ui.add_space(4.0);
            }
        });
    });

    if !state.selected_paths.is_empty() || report.total_bytes > 0 {
        ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            if summary_bar(
                ui,
                theme,
                &format!(
                    "{} {} · {} {}",
                    human_bytes(selected_bytes),
                    t("selected"),
                    state.selected_paths.len(),
                    item_label(state.selected_paths.len(), language)
                ),
                t("All Subtabs Selected"),
                t("Move to Trash"),
                !state.selected_paths.is_empty(),
            ) {
                action = SmartDownloadsAction::StageTrash(
                    state.selected_paths.iter().map(PathBuf::from).collect(),
                );
            }
        });
    }

    action
}
