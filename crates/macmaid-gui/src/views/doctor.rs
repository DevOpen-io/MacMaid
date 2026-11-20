use crate::icons::{icon, Icon};
use crate::theme::ThemeMode;
use crate::views::widgets::{
    action_button, card_frame, empty_state, page_header, selection_button, trailing_label,
};
use eframe::egui::{self, RichText};
use macmaid_core::doctor::DiagnosticCheck;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::snapshots::SnapshotInfo;

pub struct DoctorViewState {
    pub diagnostics: Vec<DiagnosticCheck>,
    pub snapshots: Vec<SnapshotInfo>,
    pub target_gb: u64,
    pub is_running: bool,
}

impl Default for DoctorViewState {
    fn default() -> Self {
        Self {
            diagnostics: Vec::new(),
            snapshots: Vec::new(),
            target_gb: 10,
            is_running: false,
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

    if page_header(
        ui,
        theme,
        t("Health & Doctor"),
        t("Evidence-based macOS health checks and local snapshot management."),
        t("Run Diagnostics"),
        !state.is_running,
    ) {
        action = DoctorAction::RunDiagnostics;
    }
    ui.add_space(10.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        card_frame(theme, 12).show(ui, |ui| {
            ui.label(RichText::new(t("System Health")).strong().size(14.0));
            ui.add_space(6.0);
            if state.diagnostics.is_empty() {
                if state.is_running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t("Loading..."));
                    });
                } else {
                    ui.label(
                        RichText::new(t("Click Run Diagnostics to inspect macOS capabilities."))
                            .size(11.5)
                            .color(theme.text_secondary()),
                    );
                }
            }
            for check in &state.diagnostics {
                let color = match check.status.as_str() {
                    "ok" => theme.success(),
                    "warning" => theme.warning(),
                    _ => theme.danger(),
                };
                ui.horizontal(|ui| {
                    let (dot, _) =
                        ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, color);
                    ui.label(
                        RichText::new(diagnostic_title(&check.id, language))
                            .strong()
                            .size(12.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        trailing_label(
                            ui,
                            RichText::new(diagnostic_value(&check.value, language))
                                .color(color)
                                .strong(),
                        );
                    });
                });
                ui.add_space(3.0);
            }
        });

        ui.add_space(10.0);
        card_frame(theme, 12).show(ui, |ui| {
            ui.horizontal(|ui| {
                icon(ui, Icon::History, theme.accent(), 17.0);
                ui.label(
                    RichText::new(t("Time Machine APFS Local Snapshots"))
                        .strong()
                        .size(14.0),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for target in [5, 10, 20, 50] {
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
                });
            });
            ui.add_space(8.0);
            if state.snapshots.is_empty() {
                ui.label(
                    RichText::new(t("No local APFS snapshots found on the root volume."))
                        .size(11.5)
                        .color(theme.text_secondary()),
                );
            } else {
                for snapshot in &state.snapshots {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&snapshot.name).size(11.5).strong());
                        ui.label(
                            RichText::new(&snapshot.date)
                                .size(10.5)
                                .color(theme.text_secondary()),
                        );
                    });
                }
            }
        });

        if state.diagnostics.is_empty() && state.snapshots.is_empty() && state.is_running {
            empty_state(ui, theme, t("Loading..."), true);
        }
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
