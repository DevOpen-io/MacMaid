use crate::theme::ThemeMode;
use crate::views::widgets::{action_button, trailing_label};
use eframe::egui::{self, Color32, RichText, Stroke};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::operations::StagedOperation;
use macmaid_core::review::ReviewPlan;
use macmaid_core::system::human_bytes;

#[derive(Default)]
pub struct ReviewModalState {
    pub staged: Option<StagedOperation>,
    pub allow_extra_opt_in: bool,
    pub is_executing: bool,
}

pub enum ModalAction {
    None,
    Cancel,
    Confirm { allow_extra: bool },
}

pub fn render_review_modal(
    ctx: &egui::Context,
    theme: &ThemeMode,
    state: &mut ReviewModalState,
    language: Language,
) -> ModalAction {
    let Some(staged) = state.staged.as_ref() else {
        return ModalAction::None;
    };
    let plan = staged.plan();
    let mut action = ModalAction::None;
    let t = |key| translate(key, language);

    let modal = egui::Modal::new(egui::Id::new("macmaid_safety_review")).frame(
        egui::Frame::popup(&ctx.style())
            .fill(theme.card_bg())
            .stroke(theme.hairline())
            .corner_radius(theme.corner_radius_md())
            .inner_margin(18.0),
    );

    let response = modal.show(ctx, |ui| {
        ui.set_width(660.0);
        ui.visuals_mut().override_text_color = Some(theme.text_primary());

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(t("Safety Review"))
                    .size(20.0)
                    .strong()
                    .color(theme.text_primary()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                trailing_label(
                    ui,
                    RichText::new(format!("{}s", macmaid_core::review::DEFAULT_MAX_TOKEN_AGE_SECS))
                        .size(11.0)
                        .color(theme.text_secondary()),
                );
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(localized_operation_title(plan, language))
                .size(14.0)
                .color(theme.accent()),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new(t("Review the exact targets before authorizing."))
                .size(12.5)
                .color(theme.text_secondary()),
        );

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}:", t("Total"))).strong());
            ui.label(
                RichText::new(human_bytes(plan.total_bytes))
                    .color(theme.accent())
                    .strong(),
            );
            ui.add_space(16.0);
            ui.label(RichText::new(format!("{}:", t("items"))).strong());
            ui.label(plan.items.len().to_string());
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(t("Estimated size is not a guarantee of reclaimed space."))
                .size(11.5)
                .color(theme.warning()),
        );

        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                for item in &plan.items {
                    let badge_color = match item.risk.as_str() {
                        "SAFE" => theme.success(),
                        "MODERATE" => theme.warning(),
                        _ => theme.danger(),
                    };
                    egui::Frame::NONE
                        .fill(theme.bg())
                        .stroke(Stroke::new(1.0_f32, badge_color.gamma_multiply(0.45)))
                        .corner_radius(theme.corner_radius_sm())
                        .inner_margin(9.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(localized_risk(&item.risk, language))
                                        .size(10.0)
                                        .strong()
                                        .color(badge_color),
                                );
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(localized_item_label(&item.label, language))
                                            .strong()
                                            .size(12.5),
                                    );
                                    ui.label(
                                        RichText::new(&item.target)
                                            .size(10.5)
                                            .color(theme.text_secondary()),
                                    );
                                    ui.label(
                                        RichText::new(localized_action(&item.action, language))
                                            .size(10.5)
                                            .color(theme.text_secondary()),
                                    );
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            });

        if plan.requires_extra_opt_in {
            ui.add_space(10.0);
            egui::Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(255, 69, 58, 20))
                .stroke(Stroke::new(1.0_f32, theme.danger()))
                .corner_radius(theme.corner_radius_sm())
                .inner_margin(9.0)
                .show(ui, |ui| {
                    ui.checkbox(
                        &mut state.allow_extra_opt_in,
                        RichText::new(t("I explicitly authorize deletion of the selected user data and preferences."))
                            .color(theme.danger())
                            .strong()
                            .size(11.5),
                    );
                });
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!state.is_executing, egui::Button::new(t("Cancel")))
                .clicked()
            {
                action = ModalAction::Cancel;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.is_executing {
                    ui.spinner();
                    trailing_label(ui, RichText::new(t("Loading...")));
                    return;
                }
                let can_confirm = !plan.requires_extra_opt_in || state.allow_extra_opt_in;
                let confirm = action_button(
                    theme,
                    t("Authorize & Execute"),
                    can_confirm,
                    theme.danger(),
                );
                if ui.add_enabled(can_confirm, confirm).clicked() {
                    action = ModalAction::Confirm {
                        allow_extra: state.allow_extra_opt_in,
                    };
                }
            });
        });
    });

    if response.should_close() {
        ModalAction::Cancel
    } else {
        action
    }
}

pub fn localized_operation_title(plan: &ReviewPlan, language: Language) -> String {
    let t = |key| translate(key, language);
    match plan.scope.as_str() {
        "clean" => t("Smart Clean").to_string(),
        "apps" => format!(
            "{} · {}",
            t("Uninstall Application"),
            plan.items
                .first()
                .map(|item| item.label.trim_start_matches("Application: "))
                .unwrap_or(&plan.title)
        ),
        "purge" => t("Project Purge").to_string(),
        "developer" => t("Developer Storage").to_string(),
        "analyzer" => t("Storage Treemap").to_string(),
        "duplicates" => t("Duplicate Finder").to_string(),
        "large-files" => t("Large & Old Files").to_string(),
        "downloads" => t("Smart Downloads").to_string(),
        "memory" => t("Memory & CPU").to_string(),
        "snapshots" => t("Time Machine APFS Local Snapshots").to_string(),
        "browser" => t("Browser Privacy").to_string(),
        _ => plan.title.clone(),
    }
}

fn localized_risk(risk: &str, language: Language) -> &str {
    match risk {
        "SAFE" => translate("Safe", language),
        "MODERATE" => translate("Moderate", language),
        _ => translate("Aggressive", language),
    }
}

fn localized_item_label(label: &str, language: Language) -> String {
    if let Some(name) = label.strip_prefix("Application: ") {
        return format!("{}: {name}", translate("Application", language));
    }
    translate(label, language).to_string()
}

fn localized_action(action: &str, language: Language) -> &str {
    match action {
        "Move to Trash (recoverable)" => translate("Move to Trash", language),
        "Permanent delete" => translate("Permanent delete", language),
        "Permanent delete contents" => translate("Permanent delete contents", language),
        "Manager command" => translate("Manager command", language),
        "Manual cache fallback" => translate("Manual cache fallback", language),
        "Homebrew Cask uninstall" => translate("Homebrew Cask uninstall", language),
        "Clean directory contents" => translate("Clean directory contents", language),
        "Owning manager command" => translate("Owning manager command", language),
        "tmutil thinlocalsnapshots" => "tmutil thinlocalsnapshots",
        "Send SIGTERM" => translate("Send SIGTERM", language),
        "Send SIGKILL" => translate("Send SIGKILL", language),
        _ => translate("Clean", language),
    }
}
