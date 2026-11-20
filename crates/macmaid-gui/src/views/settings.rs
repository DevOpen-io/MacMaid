use crate::icons::{icon, icon_badge, Icon};
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{action_button, badge_pill, card_frame, selection_button};
use eframe::egui::{self, Color32, RichText};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::update::UpdateStatus;

pub struct SettingsViewState {
    pub new_rule_pattern: String,
    pub whitelist_rules: Vec<String>,
    pub update_status: Option<UpdateStatus>,
    pub is_checking_update: bool,
    pub whitelist_error: Option<String>,
}

impl Default for SettingsViewState {
    fn default() -> Self {
        let config = macmaid_core::config::Config::default();
        let whitelist_rules = config.patterns(false).unwrap_or_default();
        Self {
            new_rule_pattern: String::new(),
            whitelist_rules,
            update_status: None,
            is_checking_update: false,
            whitelist_error: None,
        }
    }
}

pub enum SettingsAction {
    None,
    CheckUpdates,
    AddWhitelistRule(String),
    RemoveWhitelistRule(String),
    OpenRelease(String),
}

pub fn render_settings_view(
    ui: &mut egui::Ui,
    theme: &mut ThemeMode,
    language: &mut Language,
    state: &mut SettingsViewState,
) -> SettingsAction {
    let mut action = SettingsAction::None;
    let initial_language = *language;
    let t = |key| translate(key, initial_language);
    let accent = NavTab::Settings.accent_color(theme);

    ui.horizontal(|ui| {
        icon_badge(
            ui,
            Icon::Settings,
            theme.accent().gamma_multiply(0.16),
            theme.accent(),
            36.0,
        );
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(t("Settings"))
                    .size(19.0)
                    .strong()
                    .color(theme.text_primary()),
            );
            ui.label(
                RichText::new(t("Appearance & Language"))
                    .size(11.5)
                    .color(theme.text_secondary()),
            );
        });
    });
    ui.add_space(10.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        section(
            ui,
            *theme,
            Icon::Lock,
            theme.success(),
            t("Local Processing"),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(t("Scans and cleanup run locally on this Mac."))
                            .size(11.5)
                            .color(theme.text_primary()),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(t(
                            "Update checks and opening the release page need network access, and only run when you start them.",
                        ))
                        .size(11.0)
                        .color(theme.text_secondary()),
                    )
                    .wrap(),
                );
            },
        );

        ui.add_space(10.0);
        section(
            ui,
            *theme,
            Icon::Sliders,
            theme.accent(),
            t("General"),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}:", t("Language"))).strong());
                    if selection_button(ui, theme, "English", *language == Language::English) {
                        *language = Language::English;
                    }
                    if selection_button(ui, theme, "Türkçe", *language == Language::Turkish) {
                        *language = Language::Turkish;
                    }
                    ui.separator();
                    ui.label(RichText::new(format!("{}:", t("Appearance"))).strong());
                    if selection_button(ui, theme, t("Dark"), *theme == ThemeMode::Dark) {
                        *theme = ThemeMode::Dark;
                    }
                    if selection_button(ui, theme, t("Light"), *theme == ThemeMode::Light) {
                        *theme = ThemeMode::Light;
                    }
                });
            },
        );

        ui.add_space(10.0);
        section(
            ui,
            *theme,
            Icon::Refresh,
            theme.indigo(),
            t("Software Updates"),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(status) = &state.update_status {
                        badge_pill(
                            ui,
                            theme.elevated_bg(),
                            theme.text_secondary(),
                            &format!("{}: {}", t("Installation Channel"), status.channel),
                        );
                        badge_pill(
                            ui,
                            theme.elevated_bg(),
                            theme.text_primary(),
                            &format!("{}: v{}", t("Installed"), status.installed_version),
                        );
                        if status.available {
                            badge_pill(
                                ui,
                                theme.success().gamma_multiply(0.16),
                                theme.success(),
                                &format!(
                                    "{}: v{}",
                                    t("Update available"),
                                    status.latest_version.as_deref().unwrap_or("?")
                                ),
                            );
                            if ui.button(t("Open Release Page")).clicked() {
                                action = SettingsAction::OpenRelease(status.update_url.clone());
                            }
                        } else if status.checked {
                            ui.label(
                                RichText::new(t("You are running the latest version."))
                                    .color(theme.success()),
                            );
                        } else {
                            ui.label(
                                RichText::new(t("Could not check for updates."))
                                    .color(theme.warning()),
                            );
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if state.is_checking_update {
                            ui.spinner();
                        }
                        if ui
                            .add_enabled(
                                !state.is_checking_update,
                                action_button(
                                    theme,
                                    t("Check for Updates"),
                                    !state.is_checking_update,
                                    theme.accent(),
                                ),
                            )
                            .clicked()
                        {
                            action = SettingsAction::CheckUpdates;
                        }
                    });
                });
            },
        );

        ui.add_space(10.0);
        section(
            ui,
            *theme,
            Icon::Shield,
            accent,
            t("Safety Whitelist"),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(t("Protected paths are excluded from every cleanup scan."))
                            .size(11.0)
                            .color(theme.text_secondary()),
                    )
                    .wrap(),
                );
                ui.add_space(7.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_rule_pattern)
                            .hint_text(t("Whitelist rule"))
                            .desired_width(340.0),
                    );
                    let can_add = !state.new_rule_pattern.trim().is_empty();
                    if ui
                        .add_enabled(
                            can_add,
                            action_button(theme, t("Add Rule"), can_add, theme.accent())
                                .min_size(egui::vec2(92.0, 24.0)),
                        )
                        .clicked()
                    {
                        action =
                            SettingsAction::AddWhitelistRule(state.new_rule_pattern.trim().into());
                        state.new_rule_pattern.clear();
                    }
                });
                if let Some(error) = &state.whitelist_error {
                    ui.label(RichText::new(error).color(theme.danger()).size(10.5));
                }
                ui.add_space(6.0);
                if state.whitelist_rules.is_empty() {
                    ui.label(
                        RichText::new(t("No custom whitelist rules configured."))
                            .size(11.0)
                            .color(theme.text_secondary()),
                    );
                }
                for rule in &state.whitelist_rules {
                    egui::Frame::NONE
                        .fill(theme.elevated_bg())
                        .corner_radius(theme.corner_radius_sm())
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .button(
                                                RichText::new(t("Remove"))
                                                    .color(theme.danger())
                                                    .size(10.5),
                                            )
                                            .clicked()
                                        {
                                            action =
                                                SettingsAction::RemoveWhitelistRule(rule.clone());
                                        }
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                icon(ui, Icon::Shield, theme.success(), 13.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(rule).size(11.5),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(rule);
                                            },
                                        );
                                    },
                                );
                            });
                        });
                    ui.add_space(3.0);
                }
            },
        );
    });

    action
}

fn section(
    ui: &mut egui::Ui,
    theme: ThemeMode,
    icon_kind: Icon,
    tint: Color32,
    title: &str,
    content: impl FnOnce(&mut egui::Ui),
) {
    card_frame(&theme, 13).show(ui, |ui| {
        ui.horizontal(|ui| {
            icon_badge(ui, icon_kind, tint.gamma_multiply(0.16), tint, 24.0);
            ui.label(RichText::new(title).strong().size(14.0));
        });
        ui.add_space(8.0);
        content(ui);
    });
}
