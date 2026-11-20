use crate::icons::{icon, icon_badge, Icon};
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    action_button, badge_pill, card_frame, metric_card, page_header_with_icon, segmented_bar,
    selection_button, trailing_label,
};
use eframe::egui::{self, RichText};
use macmaid_core::doctor::DiagnosticCheck;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::snapshots::SnapshotInfo;
use macmaid_core::system::{human_bytes, DiskStats};

pub struct DoctorViewState {
    pub diagnostics: Vec<DiagnosticCheck>,
    pub snapshots: Vec<SnapshotInfo>,
    pub target_gb: u64,
    pub is_running: bool,
    pub disk_stats: Option<DiskStats>,
}

impl Default for DoctorViewState {
    fn default() -> Self {
        Self {
            diagnostics: Vec::new(),
            snapshots: Vec::new(),
            target_gb: 10,
            is_running: false,
            disk_stats: None,
        }
    }
}

pub enum DoctorAction {
    None,
    RunDiagnostics,
    StageThinSnapshots(u64),
}

pub fn render_doctor_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut DoctorViewState,
    language: Language,
) -> DoctorAction {
    let mut action = DoctorAction::None;
    let t = |key| translate(key, language);
    let accent = NavTab::HealthDoctor.accent_color(theme);

    if page_header_with_icon(
        ui,
        theme,
        NavTab::HealthDoctor,
        t("Health & Doctor"),
        t("Evidence-based macOS health checks and local snapshot management."),
        t("Run Diagnostics"),
        !state.is_running,
    ) {
        action = DoctorAction::RunDiagnostics;
    }
    ui.add_space(10.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.disk_stats.is_some()
            || !state.diagnostics.is_empty()
            || !state.snapshots.is_empty()
        {
            ui.columns(2, |cols| {
                if let Some(disk) = &state.disk_stats {
                    let used = disk.total_bytes.saturating_sub(disk.available_bytes);
                    metric_card(
                        &mut cols[0],
                        theme,
                        Icon::HardDrive,
                        theme.teal(),
                        t("Volume Space"),
                        &format!("{} {}", human_bytes(disk.available_bytes), t("Free")),
                        &format!(
                            "{}: {} · {}: {}",
                            t("Used"),
                            human_bytes(used),
                            t("Total"),
                            human_bytes(disk.total_bytes)
                        ),
                    );
                } else {
                    let ok_count = state
                        .diagnostics
                        .iter()
                        .filter(|c| c.status == "ok")
                        .count();
                    metric_card(
                        &mut cols[0],
                        theme,
                        Icon::Doctor,
                        theme.success(),
                        t("System Health"),
                        &format!("{} / {}", ok_count, state.diagnostics.len()),
                        t("Diagnostic Snapshot"),
                    );
                }
                metric_card(
                    &mut cols[1],
                    theme,
                    Icon::History,
                    accent,
                    t("Time Machine APFS Local Snapshots"),
                    &state.snapshots.len().to_string(),
                    &format!("{}: {} GB", t("Target"), state.target_gb),
                );
            });
            if let Some(disk) = &state.disk_stats {
                if disk.total_bytes > 0 {
                    ui.add_space(8.0);
                    let used = disk.total_bytes.saturating_sub(disk.available_bytes);
                    let used_frac = used as f32 / disk.total_bytes as f32;
                    let free_frac =
                        (disk.available_bytes as f32 / disk.total_bytes as f32).max(0.0);
                    let used_tip = format!("{}: {}", t("Used"), human_bytes(used));
                    let free_tip = format!("{}: {}", t("Free"), human_bytes(disk.available_bytes));
                    segmented_bar(
                        ui,
                        theme,
                        &[
                            (used_frac, theme.teal(), &used_tip),
                            (free_frac, theme.elevated_bg(), &free_tip),
                        ],
                        8.0,
                    );
                }
            }
            ui.add_space(10.0);
        }

        card_frame(theme, 12).show(ui, |ui| {
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Doctor, accent.gamma_multiply(0.16), accent, 26.0);
                ui.label(RichText::new(t("System Health")).strong().size(14.5));
            });
            ui.add_space(8.0);
            if state.diagnostics.is_empty() {
                if state.is_running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t("Loading..."));
                    });
                } else {
                    ui.add(
                        egui::Label::new(
                            RichText::new(t(
                                "Click Run Diagnostics to inspect macOS capabilities.",
                            ))
                            .size(11.5)
                            .color(theme.text_secondary()),
                        )
                        .wrap(),
                    );
                }
            }
            for check in &state.diagnostics {
                let (check_icon, color) = match check.status.as_str() {
                    "ok" => (Icon::CheckCircle, theme.success()),
                    "warning" => (Icon::AlertTriangle, theme.warning()),
                    _ => (Icon::Info, theme.danger()),
                };
                egui::Frame::NONE
                    .fill(theme.elevated_bg())
                    .corner_radius(theme.corner_radius_sm())
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    badge_pill(
                                        ui,
                                        color.gamma_multiply(0.16),
                                        color,
                                        diagnostic_value(&check.value, language),
                                    );
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            icon(ui, check_icon, color, 14.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(diagnostic_title(
                                                        &check.id, language,
                                                    ))
                                                    .strong()
                                                    .size(12.0),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                },
                            );
                        });
                    });
                ui.add_space(4.0);
            }
        });

        ui.add_space(10.0);
        card_frame(theme, 12).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                icon_badge(
                    ui,
                    Icon::History,
                    theme.indigo().gamma_multiply(0.16),
                    theme.indigo(),
                    26.0,
                );
                ui.label(
                    RichText::new(t("Time Machine APFS Local Snapshots"))
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !state.snapshots.is_empty(),
                            action_button(
                                theme,
                                t("Thin Snapshots"),
                                !state.snapshots.is_empty(),
                                theme.danger(),
                            ),
                        )
                        .clicked()
                    {
                        action = DoctorAction::StageThinSnapshots(state.target_gb);
                    }
                    for target in [50, 20, 10, 5] {
                        if selection_button(
                            ui,
                            theme,
                            &format!("{target} GB"),
                            state.target_gb == target,
                        ) {
                            state.target_gb = target;
                        }
                    }
                    trailing_label(ui, RichText::new(t("Target")));
                });
            });
            ui.add_space(8.0);
            if state.snapshots.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(t("No local APFS snapshots found on the root volume."))
                            .size(11.5)
                            .color(theme.text_secondary()),
                    )
                    .wrap(),
                );
            } else {
                for snapshot in &state.snapshots {
                    egui::Frame::NONE
                        .fill(theme.elevated_bg())
                        .corner_radius(theme.corner_radius_sm())
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icon(ui, Icon::HardDrive, theme.indigo(), 13.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&snapshot.name).size(11.5).strong(),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        trailing_label(
                                            ui,
                                            RichText::new(&snapshot.date)
                                                .size(10.5)
                                                .color(theme.text_secondary()),
                                        );
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        });
    });

    action
}

fn diagnostic_value(value: &str, language: Language) -> &str {
    match value {
        "granted" => translate("Granted", language),
        "not_granted" => translate("Not granted", language),
        "Installed" => translate("Installed", language),
        "Not installed" => translate("Not installed", language),
        "Missing" => translate("Missing", language),
        _ => value,
    }
}

fn diagnostic_title(id: &str, language: Language) -> &'static str {
    translate(
        match id {
            "macos_version" => "macOS Version",
            "architecture" => "System Architecture",
            "full_disk_access" => "Full Disk Access",
            "disk_space" => "Available Disk Space",
            "homebrew" => "Homebrew Package Manager",
            "git" => "Git Version Control",
            _ => "System Health",
        },
        language,
    )
}
