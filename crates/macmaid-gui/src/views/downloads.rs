use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::widgets::{
    empty_state, page_header, row_frame, scan_progress_indicator, summary_bar, trailing_label,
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
}

impl Default for SmartDownloadsViewState {
    fn default() -> Self {
        Self {
            current_subtab: DownloadTab::Installers,
            report: None,
            selected_paths: HashSet::new(),
            is_scanning: false,
        }
    }
}

pub enum SmartDownloadsAction {
    None,
    TriggerScan(u64),
    StageTrash(Vec<PathBuf>),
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

    if page_header(
        ui,
        theme,
        t("Smart Downloads"),
        t("Installers, archives, incomplete files and duplicates are reviewed before removal."),
        t("Scan Downloads"),
        !state.is_scanning,
    ) {
        action = SmartDownloadsAction::TriggerScan(30);
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);

    let Some(report) = state.report.as_ref() else {
        empty_state(
            ui,
            theme,
            if state.is_scanning {
                t("Scanning Downloads...")
            } else {
                t("Scan Downloads")
            },
            state.is_scanning && progress.is_none(),
        );
        return action;
    };

    ui.horizontal_wrapped(|ui| {
        for (tab, label) in [
            (DownloadTab::Installers, t("Installers (.dmg, .pkg)")),
            (DownloadTab::Archives, t("Archives (.zip, .tar)")),
            (DownloadTab::Incomplete, t("Incomplete (.crdownload)")),
            (DownloadTab::Duplicates, t("Duplicates (file (1).ext)")),
        ] {
            if ui
                .selectable_label(state.current_subtab == tab, label)
                .clicked()
                && state.current_subtab != tab
            {
                state.current_subtab = tab;
                state.selected_paths.clear();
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
    let selected_bytes: u64 = items
        .iter()
        .filter(|item| state.selected_paths.contains(&item.path))
        .map(|item| item.size)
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
        t("Move to Trash"),
        !state.selected_paths.is_empty(),
    ) {
        action = SmartDownloadsAction::StageTrash(
            state.selected_paths.iter().map(PathBuf::from).collect(),
        );
    }
    ui.horizontal(|ui| {
        if ui.button(t("Select Safe Cleanable")).clicked() {
            state.selected_paths = report
                .installers
                .iter()
                .chain(report.incomplete.iter())
                .map(|item| item.path.clone())
                .collect();
        }
        if ui.button(t("Deselect All")).clicked() {
            state.selected_paths.clear();
        }
    });
    ui.add_space(8.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        if items.is_empty() {
            empty_state(ui, theme, t("No files in this category."), false);
            return;
        }
        for item in items {
            let mut checked = state.selected_paths.contains(&item.path);
            row_frame(theme, 9).show(ui, |ui| {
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
                            ui.label(RichText::new(&item.name).strong().size(12.0));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    trailing_label(
                                        ui,
                                        RichText::new(human_bytes(item.size))
                                            .color(theme.accent())
                                            .strong(),
                                    );
                                },
                            );
                        });
                        ui.label(
                            RichText::new(format!(
                                "{} · {} {}",
                                item.path,
                                item.age_days,
                                t("days")
                            ))
                            .size(10.0)
                            .color(theme.text_secondary()),
                        );
                    });
                });
            });
            ui.add_space(4.0);
        }
    });

    action
}
