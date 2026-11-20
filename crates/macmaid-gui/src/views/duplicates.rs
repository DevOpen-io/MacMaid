use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::widgets::{
    card_frame, empty_state, page_header, scan_progress_indicator, selection_button, summary_bar,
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

    if page_header(
        ui,
        theme,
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

    if !state.groups.is_empty() {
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
                t("items")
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
        ui.horizontal(|ui| {
            if ui.button(t("Select Duplicates (Auto)")).clicked() {
                state.selected_paths.clear();
                for group in &state.groups {
                    for path in group.files.iter().skip(1) {
                        state.selected_paths.insert(path.clone());
                    }
                }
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
        ui.add_space(8.0);
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.is_scanning {
            empty_state(
                ui,
                theme,
                t("Scanning duplicate files..."),
                progress.is_none(),
            );
        } else if state.groups.is_empty() {
            empty_state(ui, theme, t("No duplicates found."), false);
        } else {
            for (index, group) in state.groups.iter().enumerate() {
                card_frame(theme, 10).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        icon(ui, Icon::Duplicates, theme.accent(), 17.0);
                        ui.label(
                            RichText::new(format!(
                                "#{} · {} · {} {}",
                                index + 1,
                                human_bytes(group.size),
                                group.files.len(),
                                t("files")
                            ))
                            .strong()
                            .size(12.5),
                        );
                    });
                    ui.add_space(5.0);
                    let group_has_selection = group
                        .files
                        .iter()
                        .any(|path| state.selected_paths.contains(path));
                    for path in &group.files {
                        let mut checked = state.selected_paths.contains(path);
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    state.selected_paths.insert(path.clone());
                                } else {
                                    state.selected_paths.remove(path);
                                }
                            }
                            ui.label(
                                RichText::new(copy_role_label(
                                    checked,
                                    group_has_selection,
                                    language,
                                ))
                                .size(9.5)
                                .color(if checked {
                                    theme.text_secondary()
                                } else {
                                    theme.success()
                                }),
                            );
                            ui.label(RichText::new(path).size(10.5));
                        });
                    }
                });
                ui.add_space(5.0);
            }
        }
    });

    action
}
