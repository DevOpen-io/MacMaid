use crate::icons::{icon, Icon};
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, page_header_with_icon, rich_empty_state, safety_assurance_strip,
    trailing_label,
};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::memory::ProcessInfo;
use macmaid_core::system::human_bytes;
use std::collections::BTreeMap;

pub struct MemoryViewState {
    pub processes: Vec<ProcessInfo>,
    pub search_query: String,
    pub group_by_app: bool,
    pub is_refreshing: bool,
    pub has_loaded: bool,
}

impl Default for MemoryViewState {
    fn default() -> Self {
        Self {
            processes: Vec::new(),
            search_query: String::new(),
            group_by_app: true,
            is_refreshing: false,
            has_loaded: false,
        }
    }
}

pub enum MemoryAction {
    None,
    Refresh,
    StageTerminate { process: ProcessInfo, force: bool },
}

pub fn render_memory_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut MemoryViewState,
    language: Language,
) -> MemoryAction {
    let mut action = MemoryAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::MemoryManagement,
        t("Memory & CPU"),
        t("Inspect process memory, sustained growth and terminate only what you reviewed."),
        t("Refresh"),
        !state.is_refreshing,
    ) {
        action = MemoryAction::Refresh;
    }

    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (
                Icon::Lock,
                theme.warning(),
                t("Protected macOS Services Locked"),
            ),
            (Icon::Shield, accent, t("PID Reuse Guard Active")),
            (
                Icon::Info,
                theme.text_secondary(),
                t("Graceful SIGTERM Only"),
            ),
        ],
    );

    ui.add_space(8.0);
    card_frame(theme, 10).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            icon(ui, Icon::Search, theme.text_secondary(), 15.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.search_query)
                    .hint_text(t("Search..."))
                    .desired_width(200.0),
            );
            ui.checkbox(&mut state.group_by_app, t("Group by App"));
            if state.is_refreshing {
                ui.spinner();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let total_rss: u64 = state
                    .processes
                    .iter()
                    .map(|process| process.rss_bytes)
                    .sum();
                trailing_label(
                    ui,
                    RichText::new(format!(
                        "{} {} · {} {}",
                        state.processes.len(),
                        t("processes"),
                        t("Total"),
                        human_bytes(total_rss)
                    ))
                    .strong()
                    .color(accent),
                );
            });
        });
    });
    ui.add_space(8.0);

    let query = state.search_query.to_lowercase();
    let filtered = state
        .processes
        .iter()
        .filter(|process| {
            query.is_empty()
                || process.name.to_lowercase().contains(&query)
                || process.category.to_lowercase().contains(&query)
                || process.pid.to_string().contains(&query)
        })
        .collect::<Vec<_>>();

    if filtered.is_empty() {
        rich_empty_state(
            ui,
            theme,
            Icon::Memory,
            accent,
            if state.has_loaded {
                t("No processes found.")
            } else {
                t("Loading...")
            },
            "",
            state.is_refreshing,
        );
        return action;
    }

    if state.group_by_app {
        let mut groups: BTreeMap<String, Vec<&ProcessInfo>> = BTreeMap::new();
        for process in filtered {
            let key = process
                .application
                .clone()
                .unwrap_or_else(|| local_category(process.category.as_str(), language).to_string());
            groups.entry(key).or_default().push(process);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (name, processes) in groups {
                let rss: u64 = processes.iter().map(|process| process.rss_bytes).sum();
                let cpu: f32 = processes.iter().map(|process| process.cpu_percent).sum();
                card_frame(theme, 10).show(ui, |ui| {
                    egui::CollapsingHeader::new(
                        RichText::new(format!(
                            "{} · {} {} · {} · {:.1}% {}",
                            name,
                            processes.len(),
                            t("processes"),
                            human_bytes(rss),
                            cpu,
                            t("CPU")
                        ))
                        .strong()
                        .size(12.5),
                    )
                    .default_open(true)
                    .show(ui, |ui| {
                        process_table(ui, theme, &processes, language, accent, &mut action);
                    });
                });
                ui.add_space(5.0);
            }
        });
    } else {
        card_frame(theme, 10).show(ui, |ui| {
            process_table(ui, theme, &filtered, language, accent, &mut action);
        });
    }

    action
}

fn process_table(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    processes: &[&ProcessInfo],
    language: Language,
    accent: Color32,
    action: &mut MemoryAction,
) {
    let t = |key| translate(key, language);
    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(170.0).at_least(100.0))
        .column(Column::exact(60.0))
        .column(Column::exact(96.0))
        .column(Column::exact(58.0))
        .column(Column::exact(84.0))
        .column(Column::remainder())
        .header(24.0, |mut header| {
            for label in [
                t("Name"),
                t("PID"),
                t("Resident Memory (RSS)"),
                t("CPU"),
                t("Status"),
                t("Action"),
            ] {
                header.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(label).strong().size(11.0)).truncate());
                });
            }
        })
        .body(|body| {
            body.rows(27.0, processes.len(), |mut row| {
                let process = processes[row.index()];
                row.col(|ui| {
                    ui.add(egui::Label::new(RichText::new(&process.name).size(11.5)).truncate());
                });
                row.col(|ui| {
                    ui.label(
                        RichText::new(process.pid.to_string())
                            .monospace()
                            .size(10.5),
                    );
                });
                row.col(|ui| {
                    ui.label(
                        RichText::new(human_bytes(process.rss_bytes))
                            .color(accent)
                            .strong()
                            .size(11.0),
                    );
                });
                row.col(|ui| {
                    ui.label(format!("{:.1}%", process.cpu_percent));
                });
                row.col(|ui| {
                    if process.is_protected {
                        badge_pill(
                            ui,
                            theme.warning().gamma_multiply(0.16),
                            theme.warning(),
                            t("Protected"),
                        );
                    } else {
                        ui.label(
                            RichText::new(format!("{:.1}", process.growth_bytes_per_sec / 1024.0))
                                .color(if process.growth_bytes_per_sec > 1024.0 {
                                    theme.warning()
                                } else {
                                    theme.text_secondary()
                                })
                                .size(10.0),
                        );
                    }
                });
                row.col(|ui| {
                    if process.is_protected {
                        icon(ui, Icon::Lock, theme.warning(), 13.0);
                        return;
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new(t("Stop")).color(theme.warning()).size(10.5))
                            .on_hover_text(t("Send SIGTERM"))
                            .clicked()
                        {
                            *action = MemoryAction::StageTerminate {
                                process: (*process).clone(),
                                force: false,
                            };
                        }
                        if ui
                            .button(
                                RichText::new(t("Force Stop"))
                                    .color(theme.danger())
                                    .size(10.5),
                            )
                            .on_hover_text(t("Send SIGKILL"))
                            .clicked()
                        {
                            *action = MemoryAction::StageTerminate {
                                process: (*process).clone(),
                                force: true,
                            };
                        }
                    });
                });
            });
        });
}

fn local_category(category: &str, language: Language) -> &'static str {
    match category {
        "applications" => translate("Applications", language),
        "developer" => translate("Developer Tools", language),
        "protected" | "system" => translate("System Processes", language),
        "flutter" => translate("Flutter / Dart", language),
        "high" => translate("High Memory", language),
        _ => translate("All", language),
    }
}
