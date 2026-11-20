use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::widgets::{
    empty_state, page_header, row_frame, scan_progress_indicator, summary_bar, trailing_label,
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

    if page_header(
        ui,
        theme,
        t("Project Purge"),
        t("Only generated artifacts with a valid project marker are shown."),
        t("Scan Projects"),
        !state.is_scanning,
    ) {
        action = ProjectPurgeAction::TriggerScan(state.search_paths.clone());
    }

    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{}:", t("Path")))
                .size(10.5)
                .color(theme.text_secondary()),
        );
        for path in &state.search_paths {
            egui::Frame::NONE
                .fill(theme.bg())
                .corner_radius(theme.corner_radius_sm())
                .inner_margin(egui::Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(path.to_string_lossy())
                            .size(10.5)
                            .color(theme.text_secondary()),
                    );
                });
        }
    });
    ui.label(
        RichText::new(t(
            "Your home folder is searched recursively. Library, hidden folders and app bundles are skipped, and generated artifact contents are not searched for nested projects. macOS controls folder access: it may ask for Desktop or Documents access, and a folder it refuses to open is omitted instead of guessed at. Root access is never used.",
        ))
        .size(10.5)
        .color(theme.text_secondary()),
    );
    ui.add_space(8.0);

    // A scan re-walks the same projects, so the previous result stays visible but is not
    // selectable while the new run is in flight.
    if !state.is_scanning && !state.artifacts.is_empty() {
        let selected_bytes: u64 = state
            .artifacts
            .iter()
            .filter(|artifact| state.selected_paths.contains(&artifact.path))
            .map(|artifact| artifact.bytes)
            .sum();
        if summary_bar(
            ui,
            theme,
            &format!(
                "{} {} · {} {}",
                human_bytes(selected_bytes),
                t("selected"),
                state.selected_paths.len(),
                t("items")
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
        ui.horizontal(|ui| {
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
        ui.add_space(8.0);
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.is_scanning {
            empty_state(
                ui,
                theme,
                t("Scanning project build artifacts..."),
                progress.is_none(),
            );
        } else if state.artifacts.is_empty() {
            empty_state(ui, theme, t("No project build artifacts found."), false);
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
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {}",
                                        artifact.project_name, artifact.name
                                    ))
                                    .strong()
                                    .size(12.5),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        trailing_label(
                                            ui,
                                            RichText::new(human_bytes(artifact.bytes))
                                                .color(theme.accent())
                                                .strong(),
                                        );
                                    },
                                );
                            });
                            ui.label(
                                RichText::new(&artifact.path)
                                    .size(10.5)
                                    .color(theme.text_secondary()),
                            );
                        });
                    });
                });
                ui.add_space(4.0);
            }
        }
    });

    action
}
