use crate::icons::Icon;
use crate::scan_progress::ActiveScan;
use crate::theme::{space, ThemeMode};
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, item_label, page_header_with_icon, rich_empty_state,
    safety_assurance_strip, scan_progress_indicator, selection_button, split_footer, summary_bar,
};
use eframe::egui::{self, RichText};
use macmaid_core::duplicates::DuplicateGroup;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;
use std::path::PathBuf;

pub struct DuplicateFinderViewState {
    pub search_paths: Vec<PathBuf>,
    pub min_size_bytes: u64,
    pub groups: Vec<DuplicateGroup>,
    pub selected_paths: HashSet<String>,
    pub is_scanning: bool,
    pub has_scanned: bool,
}

impl Default for DuplicateFinderViewState {
    fn default() -> Self {
        let home = macmaid_core::safety::dirs_home().unwrap_or_else(|| PathBuf::from("."));
        let search_paths = ["Downloads", "Documents", "Desktop", "Pictures"]
            .into_iter()
            .map(|name| home.join(name))
            .filter(|path| path.is_dir())
            .collect();
        Self {
            search_paths,
            min_size_bytes: 1024 * 1024,
            groups: Vec::new(),
            selected_paths: HashSet::new(),
            is_scanning: false,
            has_scanned: false,
        }
    }
}

pub enum DuplicateAction {
    None,
    TriggerScan {
        paths: Vec<PathBuf>,
        min_bytes: u64,
    },
    StageTrash {
        groups: Vec<DuplicateGroup>,
        selected: Vec<PathBuf>,
    },
}

/// Label for a copy inside a duplicate group. A copy that stays unselected while another copy in
/// the same group is selected is shown as the kept copy; the label never claims it is the original
/// or the best copy, and it does not change which files are selected for removal.
pub fn copy_role_label(
    selected: bool,
    group_has_selection: bool,
    language: Language,
) -> &'static str {
    if selected || !group_has_selection {
        translate("Copy", language)
    } else {
        translate("Kept copy", language)
    }
}

pub fn render_duplicates_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut DuplicateFinderViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> DuplicateAction {
    let mut action = DuplicateAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::DuplicateFinder,
        t("Duplicate Finder"),
        t("At least one copy in every group is preserved."),
        t("Find Duplicates"),
        !state.is_scanning,
    ) {
        action = DuplicateAction::TriggerScan {
            paths: state.search_paths.clone(),
            min_bytes: state.min_size_bytes,
        };
    }

    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (Icon::CheckCircle, accent, t("Size-First SHA-256 Hashing")),
            (
                Icon::Shield,
                theme.success(),
                t("Always Keeps At Least One Copy"),
            ),
            (
                Icon::Trash,
                theme.text_secondary(),
                t("Trash Recovery Available"),
            ),
        ],
    );
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{}:", t("Min Size"))).strong());
        for (bytes, key) in [
            (1024 * 1024, "1 MB"),
            (10 * 1024 * 1024, "10 MB"),
            (100 * 1024 * 1024, "100 MB"),
        ] {
            if selection_button(ui, theme, key, state.min_size_bytes == bytes) {
                state.min_size_bytes = bytes;
            }
        }
    });
    ui.add_space(8.0);

    let has_groups = !state.groups.is_empty();
    let wasted: u64 = state
        .groups
        .iter()
        .map(|group| group.files.len().saturating_sub(1) as u64 * group.size)
        .sum();
    let selected_bytes: u64 = state
        .groups
        .iter()
        .map(|group| {
            group
                .files
                .iter()
                .filter(|path| state.selected_paths.contains(*path))
                .count() as u64
                * group.size
        })
        .sum();
    let all_copies_selected = state.groups.iter().any(|group| {
        !group.files.is_empty()
            && group
                .files
                .iter()
                .all(|path| state.selected_paths.contains(path))
    });

    if has_groups {
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Select Duplicates (Auto)")).clicked() {
                // Core orders every group so the copy in the most deliberate location is kept.
                state.selected_paths = macmaid_core::duplicates::redundant_copies(&state.groups)
                    .into_iter()
                    .collect();
            }
            if ui.button(t("Deselect All")).clicked() {
                state.selected_paths.clear();
            }
            if all_copies_selected {
                ui.label(
                    RichText::new(t("At least one copy in every group is preserved."))
                        .color(theme.warning())
                        .size(10.5),
                );
            }
        });
        ui.add_space(space::SM);
    }

    let (content_rect, footer_rect) = split_footer(ui, 76.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            if state.is_scanning {
                rich_empty_state(
                    ui,
                    theme,
                    Icon::Duplicates,
                    accent,
                    t("Scanning duplicate files..."),
                    t("At least one copy in every group is preserved."),
                    progress.is_none(),
                );
            } else if state.groups.is_empty() {
                rich_empty_state(
                    ui,
                    theme,
                    Icon::Duplicates,
                    accent,
                    t("No duplicates found."),
                    "",
                    false,
                );
            } else {
                for (index, group) in state.groups.iter().enumerate() {
                    let savings = group.files.len().saturating_sub(1) as u64 * group.size;
                    card_frame(theme, 11).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    badge_pill(
                                        ui,
                                        accent.gamma_multiply(0.16),
                                        accent,
                                        &format!(
                                            "{}: {}",
                                            t("Reclaimable Savings"),
                                            human_bytes(savings)
                                        ),
                                    );
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            crate::icons::icon(ui, Icon::Duplicates, accent, 16.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "#{} · {} · {} {}",
                                                        index + 1,
                                                        human_bytes(group.size),
                                                        group.files.len(),
                                                        t("files")
                                                    ))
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
                        ui.add_space(6.0);
                        let group_has_selection = group
                            .files
                            .iter()
                            .any(|path| state.selected_paths.contains(path));
                        for path in &group.files {
                            let mut checked = state.selected_paths.contains(path);
                            let role_label =
                                copy_role_label(checked, group_has_selection, language);
                            let (role_bg, role_fg) = if checked {
                                (theme.danger().gamma_multiply(0.15), theme.danger())
                            } else if group_has_selection {
                                (theme.success().gamma_multiply(0.16), theme.success())
                            } else {
                                (theme.surface_subtle(), theme.text_secondary())
                            };
                            egui::Frame::NONE
                                .fill(theme.elevated_bg())
                                .corner_radius(theme.corner_radius_sm())
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut checked, "").changed() {
                                            if checked {
                                                state.selected_paths.insert(path.clone());
                                            } else {
                                                state.selected_paths.remove(path);
                                            }
                                        }
                                        badge_pill(ui, role_bg, role_fg, role_label);
                                        ui.add(
                                            egui::Label::new(RichText::new(path).size(10.5))
                                                .truncate(),
                                        )
                                        .on_hover_text(path);
                                    });
                                });
                            ui.add_space(3.0);
                        }
                    });
                    ui.add_space(6.0);
                }
            }
        });
    });

    if has_groups {
        ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
            if summary_bar(
                ui,
                theme,
                &format!(
                    "{}: {} · {}: {} · {} {}",
                    t("Duplicate waste"),
                    human_bytes(wasted),
                    t("selected"),
                    human_bytes(selected_bytes),
                    state.selected_paths.len(),
                    item_label(state.selected_paths.len(), language)
                ),
                t("Selected files are moved to Trash and remain recoverable."),
                t("Move to Trash"),
                !state.selected_paths.is_empty() && !all_copies_selected,
            ) {
                let selected = state.selected_paths.iter().map(PathBuf::from).collect();
                action = DuplicateAction::StageTrash {
                    groups: state.groups.clone(),
                    selected,
                };
            }
        });
    }

    action
}
