use crate::icons::Icon;
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, metric_card, page_header_with_icon, rich_empty_state,
};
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
    let accent = NavTab::History.accent_color(theme);

    if page_header_with_icon(
        ui,
        theme,
        NavTab::History,
        t("History & Recovery"),
        t("Review every operation and restore items that are still in Trash."),
        t("Refresh"),
        !state.is_loading,
    ) {
        action = HistoryAction::Refresh;
    }
    ui.add_space(8.0);

    let total_reclaimed: u64 = state
        .operations
        .iter()
        .map(|op| op.freed.unwrap_or(op.estimated_reclaimed_bytes))
        .sum();
    let active_restorable = state
        .restorable
        .iter()
        .filter(|item| item.exists_in_trash)
        .count();

    if !state.operations.is_empty() || !state.restorable.is_empty() {
        ui.columns(2, |cols| {
            metric_card(
                &mut cols[0],
                theme,
                Icon::History,
                accent,
                t("Recent Operations"),
                &state.operations.len().to_string(),
                &human_bytes(total_reclaimed),
            );
            metric_card(
                &mut cols[1],
                theme,
                Icon::Undo,
                theme.success(),
                t("Restorable Trash only"),
                &active_restorable.to_string(),
                t("Restore to Original Path"),
            );
        });
        ui.add_space(8.0);
    }

    ui.checkbox(&mut state.show_only_restorable, t("Restorable Trash only"));
    ui.add_space(7.0);

    if state.is_loading {
        rich_empty_state(ui, theme, Icon::History, accent, t("Loading..."), "", true);
        return action;
    }

    if state.show_only_restorable {
        if state.restorable.is_empty() {
            rich_empty_state(
                ui,
                theme,
                Icon::Trash,
                accent,
                t("No restorable items found."),
                "",
                false,
            );
        } else {
            card_frame(theme, 10).show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::initial(180.0).resizable(true))
                    .column(Column::remainder().clip(true))
                    .column(Column::initial(90.0))
                    .column(Column::initial(95.0))
                    .header(24.0, |mut header| {
                        for label in [t("Date"), t("Original Location"), t("Size"), t("Action")] {
                            header.col(|ui| {
                                ui.label(RichText::new(label).strong().size(11.0));
                            });
                        }
                    })
                    .body(|mut body| {
                        for item in &state.restorable {
                            body.row(30.0, |mut row| {
                                row.col(|ui| {
                                    ui.vertical(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&item.label).strong().size(11.5),
                                            )
                                            .truncate(),
                                        );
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
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&item.original_path).size(10.5),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&item.original_path);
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
                                        badge_pill(
                                            ui,
                                            theme.surface_subtle(),
                                            theme.text_secondary(),
                                            t("Emptied"),
                                        );
                                    }
                                });
                            });
                        }
                    });
            });
        }
    } else if state.operations.is_empty() {
        rich_empty_state(
            ui,
            theme,
            Icon::History,
            accent,
            t("No recorded history."),
            "",
            false,
        );
    } else {
        card_frame(theme, 10).show(ui, |ui| {
            TableBuilder::new(ui)
                .striped(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(145.0))
                .column(Column::initial(160.0).resizable(true))
                .column(Column::remainder().clip(true))
                .column(Column::initial(92.0))
                .column(Column::initial(88.0))
                .header(24.0, |mut header| {
                    for label in [t("Date"), t("Name"), t("Path"), t("Status"), t("Size")] {
                        header.col(|ui| {
                            ui.label(RichText::new(label).strong().size(11.0));
                        });
                    }
                })
                .body(|mut body| {
                    for operation in &state.operations {
                        body.row(28.0, |mut row| {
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
                                let name = operation.label.as_deref().unwrap_or(
                                    operation.category.as_deref().unwrap_or(t("Operation")),
                                );
                                ui.add(
                                    egui::Label::new(RichText::new(name).size(11.0).strong())
                                        .truncate(),
                                );
                            });
                            row.col(|ui| {
                                let path_text = operation.path.as_deref().unwrap_or("—");
                                ui.add(
                                    egui::Label::new(RichText::new(path_text).size(10.0))
                                        .truncate(),
                                )
                                .on_hover_text(path_text);
                            });
                            row.col(|ui| {
                                let (text, color) = match operation.status.as_str() {
                                    "success" | "completed" => (t("Completed"), theme.success()),
                                    "failed" | "completed_with_errors" => {
                                        (t("Failed"), theme.danger())
                                    }
                                    _ => (t("Skipped"), theme.warning()),
                                };
                                badge_pill(ui, color.gamma_multiply(0.16), color, text);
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
        });
    }

    action
}
