use crate::icons::Icon;
use crate::scan_progress::ActiveScan;
use crate::theme::{space, ThemeMode};
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    card_frame, item_label, page_header_with_icon, rich_empty_state, safety_assurance_strip,
    scan_progress_indicator, selection_button, split_footer, summary_bar,
};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::large_files::LargeOldFile;
use macmaid_core::system::human_bytes;
use std::collections::HashSet;
use std::path::PathBuf;

pub struct LargeFilesViewState {
    pub search_paths: Vec<PathBuf>,
    pub min_size_bytes: u64,
    pub older_than_days: Option<u64>,
    pub files: Vec<LargeOldFile>,
    pub selected_paths: HashSet<String>,
    pub is_scanning: bool,
    pub has_scanned: bool,
}

impl Default for LargeFilesViewState {
    fn default() -> Self {
        let home = macmaid_core::safety::dirs_home().unwrap_or_else(|| PathBuf::from("."));
        Self {
            search_paths: vec![home],
            min_size_bytes: 500 * 1024 * 1024,
            older_than_days: None,
            files: Vec::new(),
            selected_paths: HashSet::new(),
            is_scanning: false,
            has_scanned: false,
        }
    }
}

pub enum LargeFilesAction {
    None,
    TriggerScan {
        paths: Vec<PathBuf>,
        min_bytes: u64,
        older_than_days: Option<u64>,
    },
    StageTrash(Vec<PathBuf>),
}

pub fn render_large_files_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut LargeFilesViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> LargeFilesAction {
    let mut action = LargeFilesAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::LargeFiles,
        t("Large & Old Files"),
        t("Selected files are moved to Trash and remain recoverable."),
        t("Scan Large Files"),
        !state.is_scanning,
    ) {
        action = LargeFilesAction::TriggerScan {
            paths: state.search_paths.clone(),
            min_bytes: state.min_size_bytes,
            older_than_days: state.older_than_days,
        };
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (
                Icon::Shield,
                theme.success(),
                t("Protected Bundles Excluded"),
            ),
            (Icon::Lock, accent, t("Whitelist Enforced")),
            (
                Icon::Trash,
                theme.text_secondary(),
                t("Trash-First Recovery"),
            ),
        ],
    );
    ui.add_space(8.0);

    card_frame(theme, 10).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", t("Min Size"))).strong());
            for (bytes, label) in [
                (100 * 1024 * 1024, "100 MB"),
                (500 * 1024 * 1024, "500 MB"),
                (1024 * 1024 * 1024, "1 GB"),
                (5 * 1024 * 1024 * 1024, "5 GB"),
            ] {
                if selection_button(ui, theme, label, state.min_size_bytes == bytes) {
                    state.min_size_bytes = bytes;
                }
            }
            ui.separator();
            ui.label(RichText::new(format!("{}:", t("Age"))).strong());
            for (days, label) in [
                (None, t("Any Time")),
                (Some(30), "30+"),
                (Some(90), "90+"),
                (Some(365), "365+"),
            ] {
                if selection_button(ui, theme, label, state.older_than_days == days) {
                    state.older_than_days = days;
                }
            }
        });
    });
    ui.add_space(8.0);

    let has_files = !state.files.is_empty();
    let selected_bytes: u64 = state
        .files
        .iter()
        .filter(|file| state.selected_paths.contains(&file.path))
        .map(|file| file.size)
        .sum();
    if has_files {
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Select All")).clicked() {
                state.selected_paths = state.files.iter().map(|file| file.path.clone()).collect();
            }
            if ui.button(t("Deselect All")).clicked() {
                state.selected_paths.clear();
            }
        });
        ui.add_space(space::SM);
    }

    let (content_rect, footer_rect) = split_footer(ui, 76.0);
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        if state.is_scanning {
            rich_empty_state(
                ui,
                theme,
                Icon::LargeFiles,
                accent,
                t("Scanning large files..."),
                t("Selected files are moved to Trash and remain recoverable."),
                progress.is_none(),
            );
        } else if state.files.is_empty() {
            rich_empty_state(
                ui,
                theme,
                Icon::LargeFiles,
                accent,
                t("No large files found."),
                "",
                false,
            );
        } else {
            card_frame(theme, 10).show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::exact(26.0))
                    .column(Column::exact(180.0))
                    .column(Column::remainder().at_least(120.0))
                    .column(Column::exact(78.0))
                    .column(Column::exact(86.0))
                    .header(25.0, |mut header| {
                        header.col(|_| {});
                        for label in [t("Name"), t("Path"), t("Size"), t("Date")] {
                            header.col(|ui| {
                                ui.label(RichText::new(label).strong().size(11.0));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(28.0, state.files.len(), |mut row| {
                            let file = &state.files[row.index()];
                            let mut checked = state.selected_paths.contains(&file.path);
                            row.col(|ui| {
                                if ui.checkbox(&mut checked, "").changed() {
                                    if checked {
                                        state.selected_paths.insert(file.path.clone());
                                    } else {
                                        state.selected_paths.remove(&file.path);
                                    }
                                }
                            });
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(&file.name).strong().size(11.5))
                                        .truncate(),
                                )
                                .on_hover_text(&file.name);
                            });
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&file.path)
                                            .size(10.0)
                                            .color(theme.text_secondary()),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&file.path);
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(human_bytes(file.size)).color(accent).strong(),
                                );
                            });
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(&file.modified[..10.min(file.modified.len())])
                                        .size(10.0),
                                );
                            });
                        });
                    });
            });
        }
    });

    if has_files {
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
                t("Selected files are moved to Trash and remain recoverable."),
                t("Move to Trash"),
                !state.selected_paths.is_empty(),
            ) {
                action = LargeFilesAction::StageTrash(
                    state.selected_paths.iter().map(PathBuf::from).collect(),
                );
            }
        });
    }

    action
}
