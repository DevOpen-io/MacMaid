use crate::theme::ThemeMode;
use crate::views::widgets::{empty_state, page_header};
use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::recovery::RestorableItem;
use macmaid_core::reporting::OperationRecord;
use macmaid_core::system::human_bytes;
use std::path::PathBuf;

#[derive(Default)]
pub struct HistoryViewState {
    pub is_loading: bool,
    pub show_only_restorable: bool,
    pub operations: Vec<OperationRecord>,
    pub restorable: Vec<RestorableItem>,
}

pub enum HistoryAction {
    None,
    Refresh,
    Restore {
        trash_path: PathBuf,
        original_path: PathBuf,
    },
}

pub fn render_history_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut HistoryViewState,
    language: Language,
) -> HistoryAction {
    let mut action = HistoryAction::None;
    let t = |key| translate(key, language);

    if page_header(
        ui,
        theme,
        t("History & Recovery"),
        t("Review every operation and restore items that are still in Trash."),
        t("Refresh"),
        !state.is_loading,
    ) {
        action = HistoryAction::Refresh;
    }
    ui.add_space(7.0);
    ui.checkbox(&mut state.show_only_restorable, t("Restorable Trash only"));
    ui.add_space(7.0);

    if state.is_loading {
        empty_state(ui, theme, t("Loading..."), true);
        return action;
    }

    if state.show_only_restorable {
        if state.restorable.is_empty() {
            empty_state(ui, theme, t("No restorable items found."), false);
        } else {
            TableBuilder::new(ui)
                .striped(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(180.0).resizable(true))
                .column(Column::remainder().clip(true))
                .column(Column::initial(90.0))
                .column(Column::initial(90.0))
                .header(24.0, |mut header| {
                    for label in [t("Date"), t("Original Location"), t("Size"), t("Action")] {
                        header.col(|ui| {
                            ui.label(RichText::new(label).strong().size(11.0));
                        });
                    }
                })
                .body(|mut body| {
                    for item in &state.restorable {
                        body.row(28.0, |mut row| {
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&item.label).strong().size(11.5));
                                    ui.label(
                                        RichText::new(
                                            &item.timestamp[..19.min(item.timestamp.len())],
                                        )
                                        .size(9.5)
                                        .color(theme.text_secondary()),
                                    );
                                });
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(&item.original_path).size(10.5));
                            });
                            row.col(|ui| {
                                ui.label(human_bytes(item.bytes));
                            });
                            row.col(|ui| {
                                if item.exists_in_trash {
                                    if ui.button(t("Restore")).clicked() {
                                        action = HistoryAction::Restore {
                                            trash_path: PathBuf::from(&item.trash_path),
                                            original_path: PathBuf::from(&item.original_path),
                                        };
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(t("Emptied"))
                                            .size(10.0)
                                            .color(theme.text_secondary()),
                                    );
                                }
                            });
                        });
                    }
                });
        }
    } else if state.operations.is_empty() {
        empty_state(ui, theme, t("No recorded history."), false);
    } else {
        TableBuilder::new(ui)
            .striped(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::initial(150.0))
            .column(Column::initial(170.0).resizable(true))
            .column(Column::remainder().clip(true))
            .column(Column::initial(85.0))
            .column(Column::initial(90.0))
            .header(24.0, |mut header| {
                for label in [t("Date"), t("Name"), t("Path"), t("Status"), t("Size")] {
                    header.col(|ui| {
                        ui.label(RichText::new(label).strong().size(11.0));
                    });
                }
            })
            .body(|mut body| {
                for operation in &state.operations {
                    body.row(26.0, |mut row| {
                        row.col(|ui| {
                            ui.label(
                                RichText::new(
                                    &operation.timestamp[..19.min(operation.timestamp.len())],
                                )
                                .size(10.5)
                                .color(theme.text_secondary()),
                            );
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(operation.label.as_deref().unwrap_or(
                                    operation.category.as_deref().unwrap_or(t("Operation")),
                                ))
                                .size(11.0)
                                .strong(),
                            );
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(operation.path.as_deref().unwrap_or("—")).size(10.0),
                            );
                        });
                        row.col(|ui| {
                            let (text, color) = match operation.status.as_str() {
                                "success" | "completed" => (t("Completed"), theme.success()),
                                "failed" | "completed_with_errors" => (t("Failed"), theme.danger()),
                                _ => (t("Skipped"), theme.warning()),
                            };
                            ui.label(RichText::new(text).size(10.5).color(color).strong());
                        });
                        row.col(|ui| {
                            ui.label(
                                RichText::new(human_bytes(
                                    operation
                                        .freed
                                        .unwrap_or(operation.estimated_reclaimed_bytes),
                                ))
                                .size(10.5)
                                .strong(),
                            );
                        });
                    });
                }
            });
    }

    action
}
