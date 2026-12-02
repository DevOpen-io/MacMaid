use crate::icons::Icon;
use crate::scan_progress::ActiveScan;
use crate::theme::{space, ThemeMode};
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, item_label, page_header_with_icon, rich_empty_state, row_frame,
    safety_assurance_strip, scan_progress_indicator, split_footer, summary_bar, trailing_label,
};
use eframe::egui::{self, RichText};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::purge::{ProjectArtifact, ProjectPurgeManager};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;
use std::path::PathBuf;

pub struct ProjectPurgeViewState {
    pub search_paths: Vec<PathBuf>,
    pub artifacts: Vec<ProjectArtifact>,
    pub selected_paths: HashSet<String>,
    pub is_scanning: bool,
}

impl Default for ProjectPurgeViewState {
    fn default() -> Self {
        Self {
            search_paths: ProjectPurgeManager::default_search_paths(),
            artifacts: Vec::new(),
            selected_paths: HashSet::new(),
            is_scanning: false,
        }
    }
}

pub enum ProjectPurgeAction {
    None,
    TriggerScan(Vec<PathBuf>),
    StagePurge(Vec<ProjectArtifact>),
}

pub fn render_project_purge_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut ProjectPurgeViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> ProjectPurgeAction {
    let mut action = ProjectPurgeAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::ProjectPurge,
        t("Project Purge"),
        t("Only generated artifacts with a valid project marker are shown."),
        t("Scan Projects"),
        !state.is_scanning,
    ) {
        action = ProjectPurgeAction::TriggerScan(state.search_paths.clone());
    }

    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (Icon::Folder, theme.success(), t("Source Code Untouched")),
            (Icon::CheckCircle, accent, t("Marker Verified")),
            (
                Icon::Trash,
                theme.text_secondary(),
                t("Trash-First Recovery"),
            ),
        ],
    );
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{}:", t("Path")))
                .size(10.5)
                .color(theme.text_secondary()),
        );
        for path in &state.search_paths {
            let path_text = path.to_string_lossy();
            egui::Frame::NONE
                .fill(theme.elevated_bg())
                .corner_radius(theme.corner_radius_sm())
                .inner_margin(egui::Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(path_text.as_ref())
                                .size(10.5)
                                .color(theme.text_secondary()),
                        )
                        .truncate(),
                    );
                });
        }
    });
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(
            RichText::new(t(
                "Your home folder is searched recursively. Library, hidden folders and app bundles are skipped, and generated artifact contents are not searched for nested projects. macOS controls folder access: it may ask for Desktop or Documents access, and a folder it refuses to open is omitted instead of guessed at. Root access is never used.",
            ))
            .size(10.5)
            .color(theme.text_secondary()),
        )
        .wrap(),
    );
    ui.add_space(8.0);

    let has_artifacts = !state.is_scanning && !state.artifacts.is_empty();
    let selected_bytes: u64 = state
        .artifacts
        .iter()
        .filter(|artifact| state.selected_paths.contains(&artifact.path))
        .map(|artifact| artifact.bytes)
        .sum();
    if has_artifacts {
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Select All")).clicked() {
                state.selected_paths = state
                    .artifacts
                    .iter()
                    .map(|artifact| artifact.path.clone())
                    .collect();
            }
            if ui.button(t("Deselect All")).clicked() {
                state.selected_paths.clear();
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
                    Icon::Purge,
                    accent,
                    t("Scanning project build artifacts..."),
                    t("Only generated artifacts with a valid project marker are shown."),
                    progress.is_none(),
                );
            } else if state.artifacts.is_empty() {
                rich_empty_state(
                    ui,
                    theme,
                    Icon::Purge,
                    accent,
                    t("No project build artifacts found."),
                    "",
                    false,
                );
            } else {
                for artifact in &state.artifacts {
                    let mut checked = state.selected_paths.contains(&artifact.path);
                    row_frame(theme, 9).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    state.selected_paths.insert(artifact.path.clone());
                                } else {
                                    state.selected_paths.remove(&artifact.path);
                                }
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            trailing_label(
                                                ui,
                                                RichText::new(human_bytes(artifact.bytes))
                                                    .color(accent)
                                                    .strong(),
                                            );
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    badge_pill(
                                                        ui,
                                                        accent.gamma_multiply(0.16),
                                                        accent,
                                                        &artifact.name,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&artifact.project_name)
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
                                        RichText::new(&artifact.path)
                                            .size(10.0)
                                            .color(theme.text_secondary()),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&artifact.path);
                            });
                        });
                    });
                    ui.add_space(4.0);
                }
            }
        });
    });

    if has_artifacts {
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
                t("Purge to Trash"),
                !state.selected_paths.is_empty(),
            ) {
                let artifacts = state
                    .artifacts
                    .iter()
                    .filter(|artifact| state.selected_paths.contains(&artifact.path))
                    .cloned()
                    .collect();
                action = ProjectPurgeAction::StagePurge(artifacts);
            }
        });
    }

    action
}
