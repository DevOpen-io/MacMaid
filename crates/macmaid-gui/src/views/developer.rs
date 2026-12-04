use crate::icons::{icon_badge, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, card_frame, danger_button, page_header_with_icon, rich_empty_state,
    safety_assurance_strip, scan_progress_indicator, segmented_bar,
};
use eframe::egui::{self, RichText};
use macmaid_core::container_runtimes::{ContainerRuntime, DockerUsage, RuntimeKind, RuntimeState};
use macmaid_core::developer::DeveloperSection;
use macmaid_core::i18n::{translate, Language};
use macmaid_core::system::human_bytes;

#[derive(Default)]
pub struct DeveloperStorageViewState {
    pub is_scanning: bool,
    pub sections: Vec<DeveloperSection>,
    /// Read-only container runtime inventory; never staged for cleanup.
    pub runtimes: Vec<ContainerRuntime>,
    pub has_scanned: bool,
}

pub enum DeveloperStorageAction {
    None,
    TriggerScan,
    StageClean(DeveloperSection),
}

pub use render_developer_view as render_developer_storage_view;

pub fn render_developer_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut DeveloperStorageViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> DeveloperStorageAction {
    let mut action = DeveloperStorageAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::DeveloperStorage,
        t("Developer Storage"),
        t("Reclaim rebuildable caches without deleting runtimes, tools or project sources."),
        t("Scan Developer Storage"),
        !state.is_scanning,
    ) {
        action = DeveloperStorageAction::TriggerScan;
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(8.0);
    safety_assurance_strip(
        ui,
        theme,
        &[
            (Icon::Folder, theme.success(), t("Source Code Untouched")),
            (Icon::CheckCircle, accent, t("Toolchain & Build Caches")),
            (
                Icon::Shield,
                theme.warning(),
                t("Always Verify Before Deleting"),
            ),
        ],
    );
    ui.add_space(10.0);

    if !state.sections.is_empty() {
        let total_bytes: u64 = state.sections.iter().map(|s| s.bytes).sum();
        let cleanable_bytes: u64 = state
            .sections
            .iter()
            .filter(|s| s.cleanable)
            .map(|s| s.bytes)
            .sum();
        let info_bytes = total_bytes.saturating_sub(cleanable_bytes);
        if total_bytes > 0 {
            let clean_tip = format!(
                "{}: {}",
                t("Toolchain & Build Caches"),
                human_bytes(cleanable_bytes)
            );
            let info_tip = format!("{}: {}", t("Information only"), human_bytes(info_bytes));
            segmented_bar(
                ui,
                theme,
                &[
                    (
                        cleanable_bytes as f32 / total_bytes as f32,
                        accent,
                        &clean_tip,
                    ),
                    (
                        info_bytes as f32 / total_bytes as f32,
                        theme.text_secondary(),
                        &info_tip,
                    ),
                ],
                7.0,
            );
            ui.add_space(8.0);
        }
    }

    egui::ScrollArea::vertical().show(ui, |ui| {
        if state.is_scanning {
            rich_empty_state(
                ui,
                theme,
                Icon::Developer,
                accent,
                t("Scanning developer caches..."),
                t("Reclaim rebuildable caches without deleting runtimes, tools or project sources."),
                progress.is_none(),
            );
            return;
        }
        if state.sections.is_empty() && state.runtimes.is_empty() {
            rich_empty_state(
                ui,
                theme,
                Icon::Developer,
                accent,
                t("No developer caches found."),
                "",
                false,
            );
            return;
        }

        for section in &state.sections {
            card_frame(theme, 12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_clean = section.cleanable && section.bytes > 0;
                        if danger_button(ui, theme, t("Clean"), can_clean)
                            .clicked()
                        {
                            action = DeveloperStorageAction::StageClean(section.clone());
                        }
                        if !section.cleanable {
                            badge_pill(
                                ui,
                                theme.surface_subtle(),
                                theme.text_secondary(),
                                t("Information only"),
                            );
                        }
                        badge_pill(
                            ui,
                            accent.gamma_multiply(0.16),
                            accent,
                            &human_bytes(section.bytes),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            icon_badge(
                                ui,
                                Icon::Developer,
                                accent.gamma_multiply(0.16),
                                accent,
                                30.0,
                            );
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&section.name).strong().size(13.0),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&section.name);
                                if let Some(path) = &section.path {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(path)
                                                .size(10.0)
                                                .color(theme.text_secondary()),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(path);
                                }
                            });
                        });
                    });
                });
            });
            ui.add_space(6.0);
        }

        if !state.runtimes.is_empty() {
            render_container_runtimes(ui, theme, &state.runtimes, language);
        }
    });

    action
}

/// Information-only cards for container runtimes. They carry no action: reclaiming space inside
/// a runtime is left to the runtime's own tooling.
fn render_container_runtimes(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    runtimes: &[ContainerRuntime],
    language: Language,
) {
    let t = |key| translate(key, language);
    let accent = theme.accent();
    ui.add_space(10.0);
    ui.label(RichText::new(t("Container Runtimes")).strong().size(14.0));
    ui.label(
        RichText::new(t(
            "Runtime data is managed by its own tool and is never cleaned here.",
        ))
        .size(11.0)
        .color(theme.text_secondary()),
    );
    ui.add_space(6.0);

    for runtime in runtimes {
        card_frame(theme, 12).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    badge_pill(
                        ui,
                        theme.surface_subtle(),
                        theme.text_secondary(),
                        t("Information only"),
                    );
                    let (state_label, state_color) = match runtime.state {
                        RuntimeState::Running => (t("Running"), theme.success()),
                        RuntimeState::Stopped => (t("Stopped"), theme.text_secondary()),
                    };
                    badge_pill(
                        ui,
                        state_color.gamma_multiply(0.16),
                        state_color,
                        state_label,
                    );
                    let size = runtime_size_text(runtime);
                    let size_badge = ui
                        .scope(|ui| badge_pill(ui, accent.gamma_multiply(0.16), accent, &size))
                        .response;
                    if !runtime.disk_complete {
                        size_badge.on_hover_text(t(
                            "Some runtime files could not be read; the size shown is a lower bound.",
                        ));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        icon_badge(
                            ui,
                            Icon::HardDrive,
                            accent.gamma_multiply(0.16),
                            accent,
                            30.0,
                        );
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            let title = runtime_title(runtime, language);
                            let paths = runtime
                                .data_paths
                                .iter()
                                .map(|path| path.display().to_string())
                                .collect::<Vec<_>>()
                                .join("\n");
                            ui.add(
                                egui::Label::new(RichText::new(&title).strong().size(13.0))
                                    .truncate(),
                            )
                            .on_hover_text(&paths);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(docker_usage_text(
                                        &runtime.docker_usage,
                                        language,
                                    ))
                                    .size(10.0)
                                    .color(theme.text_secondary()),
                                )
                                .wrap(),
                            )
                            .on_hover_text(&paths);
                        });
                    });
                });
            });
        });
        ui.add_space(6.0);
    }
}

/// Product name, plus the Colima profile or Lima instance when there is one. Lima disks that no
/// instance currently claims are reported without a profile and named as such.
pub fn runtime_title(runtime: &ContainerRuntime, language: Language) -> String {
    let name = translate(runtime.kind.display_name(), language);
    match (&runtime.profile, runtime.kind) {
        (Some(profile), _) => format!("{name} · {} {profile}", translate("Profile", language)),
        (None, RuntimeKind::Lima) => {
            format!("{name} · {}", translate("Unattached disks", language))
        }
        (None, _) => name.to_string(),
    }
}

/// Host disk usage; an incomplete measurement is shown as a lower bound.
pub fn runtime_size_text(runtime: &ContainerRuntime) -> String {
    let size = human_bytes(runtime.disk_bytes);
    if runtime.disk_complete {
        size
    } else {
        format!("≥ {size}")
    }
}

/// One line describing what the runtime's Docker engine reported, or why it reported nothing.
pub fn docker_usage_text(usage: &DockerUsage, language: Language) -> String {
    let t = |key| translate(key, language);
    match usage {
        DockerUsage::NotRunning => {
            t("Docker engine is not running; showing disk usage only.").into()
        }
        DockerUsage::CliMissing => t("Docker CLI not found; showing disk usage only.").into(),
        DockerUsage::Unreadable => {
            t("Docker did not return readable usage; showing disk usage only.").into()
        }
        DockerUsage::Available(rows) => rows
            .iter()
            .map(|row| {
                let count = row
                    .total_count
                    .map(|count| format!(" ({count})"))
                    .unwrap_or_default();
                format!(
                    "{}{count}: {} · {} {}",
                    t(row.kind.label()),
                    human_bytes(row.size_bytes),
                    human_bytes(row.reclaimable_bytes),
                    t("reclaimable"),
                )
            })
            .collect::<Vec<_>>()
            .join("   "),
    }
}
