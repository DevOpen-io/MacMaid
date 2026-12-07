use crate::app_icons::{app_icon, AppIconCache};
use crate::icons::{icon, paint_icon, Icon};
use crate::theme::{space, text, ThemeMode};
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    card_frame, page_header_with_icon, rich_empty_state, safety_assurance_strip, separator,
    trailing_label,
};
use eframe::egui::{self, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::memory::{ProcessInfo, GROWTH_WINDOW_SECONDS};
use macmaid_core::system::human_bytes;
use std::collections::{BTreeMap, HashSet};

pub struct MemoryViewState {
    pub processes: Vec<ProcessInfo>,
    pub search_query: String,
    pub group_by_app: bool,
    pub is_refreshing: bool,
    pub has_loaded: bool,
    /// PID plus start time, so a recycled PID never reopens the previous process.
    pub selected: Option<(u32, u64)>,
    pub icons: AppIconCache,
    /// Bundles whose icon has already been requested, so a missing read is not retried every
    /// frame.
    pub requested_icons: HashSet<String>,
}

impl Default for MemoryViewState {
    fn default() -> Self {
        Self {
            processes: Vec::new(),
            search_query: String::new(),
            group_by_app: true,
            is_refreshing: false,
            has_loaded: false,
            selected: None,
            icons: AppIconCache::default(),
            requested_icons: HashSet::new(),
        }
    }
}

pub enum MemoryAction {
    None,
    Refresh,
    LoadIcon {
        bundle_path: String,
    },
    LoadIcons {
        bundle_paths: Vec<String>,
    },
    StageTerminate {
        process: Box<ProcessInfo>,
        force: bool,
    },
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

    ui.add_space(space::SM);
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

    // The measurement state belongs to the whole tab, not to the groups: with Group by App off
    // there is no group header to carry it, so the toolbar always shows the remaining time.
    let measurement = measurement_status(&state.processes, language);

    ui.add_space(space::SM);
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
                let total_rss: u64 = state.processes.iter().map(|p| p.rss_bytes).sum();
                let ready = state.processes.iter().filter(|p| p.history_ready).count();
                trailing_label(
                    ui,
                    RichText::new(format!(
                        "{} {} · {} {} · {} {}/{}",
                        state.processes.len(),
                        if state.processes.len() == 1 {
                            t("process")
                        } else {
                            t("processes")
                        },
                        t("Total"),
                        human_bytes(total_rss),
                        t("Watching"),
                        ready,
                        state.processes.len()
                    ))
                    .strong()
                    .color(accent),
                );
            });
        });
        ui.add_space(space::XS);
        ui.add(
            egui::Label::new(
                RichText::new(&measurement)
                    .size(text::META)
                    .color(theme.text_secondary()),
            )
            .truncate(),
        );
    });

    // A selected process keeps its identity across refreshes; a recycled PID is not the process
    // the user selected and its detail panel is dropped.
    if let Some((pid, start)) = state.selected {
        if !state
            .processes
            .iter()
            .any(|process| process.pid == pid && process.start_time == start)
        {
            state.selected = None;
        }
    }

    if let Some(process) = selected_process(state).cloned() {
        let detail_action = detail_panel(
            ui,
            theme,
            language,
            &process,
            &mut state.selected,
            &mut state.icons,
        );
        if !matches!(detail_action, MemoryAction::None) {
            action = detail_action;
        }
        ui.add_space(space::SM);
    } else {
        ui.add_space(space::SM);
        ui.label(
            RichText::new(t(
                "Select a process to see its parent application and ten-minute history.",
            ))
            .size(text::META)
            .color(theme.text_secondary()),
        );
        ui.add_space(space::SM);
    }

    let query = state.search_query.to_lowercase();
    let filtered = state
        .processes
        .iter()
        .filter(|process| {
            query.is_empty()
                || process.name.to_lowercase().contains(&query)
                || process.category.to_lowercase().contains(&query)
                || process.pid.to_string().contains(&query)
                || process
                    .application
                    .as_deref()
                    .is_some_and(|app| app.to_lowercase().contains(&query))
        })
        .collect::<Vec<_>>();

    // Every visible row shows its parent application's icon. Reads happen off the render thread
    // and only for bundles that are not in the cache yet.
    let mut missing_icons: Vec<String> = Vec::new();
    for process in &filtered {
        if let Some(bundle) = &process.bundle_path {
            if !state.icons.contains(bundle) && state.requested_icons.insert(bundle.clone()) {
                missing_icons.push(bundle.clone());
            }
        }
    }
    if !missing_icons.is_empty() && matches!(action, MemoryAction::None) {
        action = MemoryAction::LoadIcons {
            bundle_paths: missing_icons,
        };
    }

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
                .bundle_path
                .clone()
                .or_else(|| process.application.clone())
                .unwrap_or_else(|| local_category(process.category.as_str(), language).to_string());
            groups.entry(key).or_default().push(process);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (key, processes) in groups {
                let name = processes
                    .first()
                    .and_then(|process| process.application.clone())
                    .unwrap_or_else(|| {
                        local_category(processes[0].category.as_str(), language).to_string()
                    });
                let rss: u64 = processes.iter().map(|process| process.rss_bytes).sum();
                let cpu: f32 = processes.iter().map(|process| process.cpu_percent).sum();
                let group_status = group_status_text(&processes, language);
                card_frame(theme, 10).show(ui, |ui| {
                    egui::CollapsingHeader::new(
                        RichText::new(format!(
                            "{} · {} {} · {} · {:.1}% {} · {}",
                            name,
                            processes.len(),
                            if processes.len() == 1 {
                                t("process")
                            } else {
                                t("processes")
                            },
                            human_bytes(rss),
                            cpu,
                            t("CPU"),
                            group_status
                        ))
                        .strong()
                        .size(text::NAV),
                    )
                    .id_salt(key)
                    .default_open(true)
                    .show(ui, |ui| {
                        process_table(
                            ui,
                            theme,
                            &processes,
                            language,
                            &mut action,
                            &mut state.selected,
                            &mut state.icons,
                        );
                    });
                });
                ui.add_space(space::XS);
            }
        });
    } else {
        card_frame(theme, 10).show(ui, |ui| {
            process_table(
                ui,
                theme,
                &filtered,
                language,
                &mut action,
                &mut state.selected,
                &mut state.icons,
            );
        });
    }

    action
}

fn selected_process(state: &MemoryViewState) -> Option<&ProcessInfo> {
    let (pid, start) = state.selected?;
    state
        .processes
        .iter()
        .find(|process| process.pid == pid && process.start_time == start)
}

/// The sub-line under every process name: identity plus the state of the ten-minute measurement.
fn process_status(process: &ProcessInfo, language: Language) -> String {
    let t = |key| translate(key, language);
    if process.is_protected {
        return t("Protected").to_string();
    }
    if !process.history_ready {
        let minutes = process.growth_remaining_seconds.div_ceil(60);
        return if minutes == 0 {
            format!("{} · <1 {}", t("Collecting"), t("min left"))
        } else {
            format!("{} · {} {}", t("Collecting"), minutes, t("min left"))
        };
    }
    if process.growing {
        let bytes = process.growth_bytes.unwrap_or_default().max(0) as u64;
        format!("{} · +{}", t("Growing"), human_bytes(bytes))
    } else {
        t("Stable").to_string()
    }
}

/// Remaining time of the ten-minute window across every visible process. Independent of the
/// grouping mode, so turning Group by App off cannot hide the countdown.
fn measurement_status(processes: &[ProcessInfo], language: Language) -> String {
    let t = |key| translate(key, language);
    match processes
        .iter()
        .filter(|process| !process.is_protected && !process.history_ready)
        .map(|process| process.growth_remaining_seconds)
        .max()
    {
        Some(remaining) => format!(
            "{} · {} {}",
            t("Collecting"),
            remaining.div_ceil(60),
            t("min left")
        ),
        None if processes.is_empty() => t("Loading...").to_string(),
        None => t("10-minute window complete").to_string(),
    }
}

fn group_status_text(processes: &[&ProcessInfo], language: Language) -> String {
    let t = |key| translate(key, language);
    if let Some(remaining) = processes
        .iter()
        .filter(|process| !process.is_protected && !process.history_ready)
        .map(|process| process.growth_remaining_seconds)
        .max()
    {
        let minutes = remaining.div_ceil(60);
        return format!("{} · {} {}", t("Collecting"), minutes, t("min left"));
    }
    if let Some(bytes) = processes
        .iter()
        .filter(|process| process.growing)
        .filter_map(|process| process.growth_bytes)
        .max()
    {
        return format!("{} · +{}", t("Growing"), human_bytes(bytes.max(0) as u64));
    }
    t("Stable").to_string()
}

fn process_table(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    processes: &[&ProcessInfo],
    language: Language,
    action: &mut MemoryAction,
    selected: &mut Option<(u32, u64)>,
    icons: &mut AppIconCache,
) {
    let t = |key| translate(key, language);
    let accent = theme.accent();
    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(180.0).at_least(110.0))
        .column(Column::initial(140.0).at_least(100.0))
        .column(Column::exact(64.0))
        .column(Column::exact(44.0))
        .column(Column::exact(72.0))
        .column(Column::remainder().at_least(130.0))
        .header(26.0, |mut header| {
            header.col(|ui| header_label(ui, theme, t("Name")));
            header.col(|ui| header_label(ui, theme, t("Status")));
            header.col(|ui| header_label_right(ui, theme, t("RSS")));
            header.col(|ui| header_label_right(ui, theme, t("CPU")));
            header.col(|ui| header_label(ui, theme, t("History")));
            header.col(|ui| header_label(ui, theme, t("Action")));
        })
        .body(|body| {
            body.rows(50.0, processes.len(), |mut row| {
                let process = processes[row.index()];
                let is_selected = selected
                    .is_some_and(|(pid, start)| pid == process.pid && start == process.start_time);
                row.col(|ui| {
                    ui.horizontal(|ui| {
                        row_icon(ui, theme, icons, process.bundle_path.as_deref());
                        ui.vertical(|ui| {
                            // Align the name with the sub-line; a selectable label otherwise
                            // starts four points inside the cell.
                            ui.spacing_mut().button_padding.x = 0.0;
                            if ui
                                .selectable_label(
                                    is_selected,
                                    RichText::new(&process.name).size(text::DESCRIPTION),
                                )
                                .clicked()
                            {
                                *selected = Some((process.pid, process.start_time));
                                if let Some(bundle) = &process.bundle_path {
                                    if !icons.contains(bundle) {
                                        *action = MemoryAction::LoadIcon {
                                            bundle_path: bundle.clone(),
                                        };
                                    }
                                }
                            }
                            let parent = process.application.clone().unwrap_or_else(|| {
                                local_category(process.category.as_str(), language).to_string()
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{} {} · {}",
                                        t("PID"),
                                        process.pid,
                                        parent
                                    ))
                                    .size(10.0)
                                    .color(theme.text_secondary()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
                row.col(|ui| {
                    let status = process_status(process, language);
                    let color = if process.is_protected || process.growing {
                        theme.warning()
                    } else if process.history_ready {
                        theme.success()
                    } else {
                        theme.text_secondary()
                    };
                    ui.add(
                        egui::Label::new(RichText::new(status).size(10.5).color(color)).truncate(),
                    );
                });
                row.col(|ui| {
                    right_label(
                        ui,
                        RichText::new(human_bytes(process.rss_bytes))
                            .color(accent)
                            .strong()
                            .size(11.0),
                    );
                });
                row.col(|ui| {
                    right_label(
                        ui,
                        RichText::new(format!("{:.1}%", process.cpu_percent)).size(11.0),
                    );
                });
                row.col(|ui| {
                    let cell = ui.available_rect_before_wrap();
                    let rect = egui::Rect::from_center_size(cell.center(), egui::vec2(76.0, 26.0));
                    paint_sparkline(
                        ui.painter(),
                        theme,
                        &process.memory_history,
                        process.growing,
                        rect,
                    );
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
                                process: Box::new((*process).clone()),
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
                                process: Box::new((*process).clone()),
                                force: true,
                            };
                        }
                    });
                });
            });
        });
}

fn header_label(ui: &mut egui::Ui, theme: &ThemeMode, label: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(label)
                .strong()
                .size(11.0)
                .color(theme.text_secondary()),
        )
        .truncate(),
    );
}

fn header_label_right(ui: &mut egui::Ui, theme: &ThemeMode, label: &str) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        header_label(ui, theme, label);
    });
}

fn right_label(ui: &mut egui::Ui, text: RichText) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add(egui::Label::new(text).halign(egui::Align::RIGHT));
    });
}

fn detail_panel(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    language: Language,
    process: &ProcessInfo,
    selected: &mut Option<(u32, u64)>,
    icons: &mut AppIconCache,
) -> MemoryAction {
    let t = |key| translate(key, language);
    let mut action = MemoryAction::None;
    let accent = theme.accent();
    card_frame(theme, 12).show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(bundle) = &process.bundle_path {
                if !icons.contains(bundle) && matches!(action, MemoryAction::None) {
                    action = MemoryAction::LoadIcon {
                        bundle_path: bundle.clone(),
                    };
                }
                if icons.contains(bundle) {
                    app_icon(ui, icons, bundle, 44.0, accent);
                } else {
                    icon(ui, Icon::Memory, accent, 40.0);
                }
            } else {
                icon(ui, Icon::Memory, accent, 40.0);
            }
            ui.add_space(space::SM);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(&process.name)
                        .size(text::SECTION)
                        .strong()
                        .color(theme.text_primary()),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {} · {} {}",
                        t("PID"),
                        process.pid,
                        t("Parent application"),
                        process.application.as_deref().unwrap_or_else(|| t("None"))
                    ))
                    .size(text::META)
                    .color(theme.text_secondary()),
                );
                if let Some(bundle) = &process.bundle_path {
                    ui.add(
                        egui::Label::new(
                            RichText::new(bundle)
                                .monospace()
                                .size(10.0)
                                .color(theme.text_secondary()),
                        )
                        .truncate(),
                    )
                    .on_hover_text(bundle);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(t("Close"))
                                .size(text::META)
                                .color(theme.text_secondary()),
                        )
                        .fill(theme.bg())
                        .stroke(theme.hairline()),
                    )
                    .clicked()
                {
                    *selected = None;
                }
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(process_status(process, language))
                            .size(text::DESCRIPTION)
                            .strong()
                            .color(if process.growing {
                                theme.warning()
                            } else {
                                theme.text_primary()
                            }),
                    );
                    let cpu_text = format!("{:.1}% {}", process.cpu_percent, t("CPU"));
                    ui.label(
                        RichText::new(format!(
                            "{} · {} / {}",
                            t("Resident Memory (RSS)"),
                            human_bytes(process.rss_bytes),
                            cpu_text
                        ))
                        .size(text::META)
                        .color(theme.text_secondary()),
                    );
                });
            });
        });
        ui.add_space(space::SM);
        sparkline(
            ui,
            theme,
            &process.memory_history,
            process.growing,
            ui.available_width(),
            56.0,
        );
        ui.add_space(space::SM);
        ui.horizontal_wrapped(|ui| {
            meta_value(
                ui,
                theme,
                t("10-minute growth"),
                &process
                    .growth_bytes
                    .map(|bytes| {
                        format!(
                            "{}{}",
                            if bytes >= 0 { "+" } else { "-" },
                            human_bytes(bytes.unsigned_abs())
                        )
                    })
                    .unwrap_or_else(|| {
                        format!(
                            "{} · {} {}",
                            t("Collecting"),
                            process.growth_remaining_seconds.div_ceil(60),
                            t("min left")
                        )
                    }),
            );
            meta_value(
                ui,
                theme,
                t("Measurement window"),
                &format!("{} {}", GROWTH_WINDOW_SECONDS / 60, t("min")),
            );
            meta_value(ui, theme, t("Executable"), &process.executable);
        });
        if !process.is_protected {
            ui.add_space(space::SM);
            separator(ui, theme);
            ui.add_space(space::SM);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(t("Stop"))
                                .size(text::META)
                                .color(theme.warning()),
                        )
                        .stroke(theme.hairline()),
                    )
                    .on_hover_text(t("Send SIGTERM"))
                    .clicked()
                {
                    action = MemoryAction::StageTerminate {
                        process: Box::new(process.clone()),
                        force: false,
                    };
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(t("Force Stop"))
                                .size(text::META)
                                .color(theme.danger()),
                        )
                        .stroke(theme.hairline()),
                    )
                    .on_hover_text(t("Send SIGKILL"))
                    .clicked()
                {
                    action = MemoryAction::StageTerminate {
                        process: Box::new(process.clone()),
                        force: true,
                    };
                }
            });
        }
    });
    action
}

fn meta_value(ui: &mut egui::Ui, theme: &ThemeMode, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label)
                .size(10.0)
                .color(theme.text_secondary()),
        );
        ui.add(
            egui::Label::new(
                RichText::new(value)
                    .size(text::DESCRIPTION)
                    .color(theme.text_primary()),
            )
            .truncate(),
        )
        .on_hover_text(value);
    });
    ui.add_space(space::MD);
}

/// One 20 px row icon: the bundle's real icon when the process belongs to an application, and a
/// neutral glyph for system processes that have no bundle.
fn row_icon(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    icons: &mut AppIconCache,
    bundle_path: Option<&str>,
) {
    if let Some(bundle) = bundle_path {
        if icons.contains(bundle) {
            app_icon(ui, icons, bundle, 20.0, theme.text_secondary());
            return;
        }
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
    paint_icon(
        ui.painter(),
        rect.shrink(2.0),
        Icon::Memory,
        theme.text_secondary(),
    );
}

/// Resident-memory history as a line graph inside an exact rectangle. The caller owns the
/// rectangle, so a table cell can centre it and the detail panel can size it.
fn paint_sparkline(
    painter: &egui::Painter,
    theme: &ThemeMode,
    points: &[u64],
    growing: bool,
    rect: egui::Rect,
) {
    painter.rect_filled(rect, theme.corner_radius_sm(), theme.subtle_surface());
    if points.len() < 2 {
        return;
    }
    let minimum = points.iter().copied().min().unwrap_or(0);
    let maximum = points.iter().copied().max().unwrap_or(0);
    let range = maximum.saturating_sub(minimum).max(1) as f32;
    let step = rect.width() / (points.len().saturating_sub(1)) as f32;
    let line: Vec<egui::Pos2> = points
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let value = (*bytes).saturating_sub(minimum) as f32 / range;
            egui::pos2(
                rect.left() + step * index as f32,
                rect.bottom() - 2.0 - value * (rect.height() - 4.0),
            )
        })
        .collect();
    painter.add(egui::Shape::line(
        line,
        egui::Stroke::new(
            1.4_f32,
            if growing {
                theme.warning()
            } else {
                theme.accent()
            },
        ),
    ));
}

/// Allocating wrapper for the detail panel.
fn sparkline(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    points: &[u64],
    growing: bool,
    width: f32,
    height: f32,
) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width.max(32.0), height.max(16.0)),
        Sense::hover(),
    );
    paint_sparkline(ui.painter(), theme, points, growing, rect);
}

fn local_category(category: &str, language: Language) -> &'static str {
    match category {
        "applications" => translate("Applications", language),
        "developer" => translate("Developer Tools", language),
        "protected" | "system" => translate("System Processes", language),
        "flutter" => translate("Flutter / Dart", language),
        "high" => translate("High memory", language),
        _ => translate("Other", language),
    }
}
