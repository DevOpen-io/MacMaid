//! The Safety Review modal, restyled to Pure without weakening any guarantee: single-use token,
//! arm delay, explicit non-Enter click barrier, full target paths and typed reversibility.

use crate::icons::{icon, Icon};
use crate::theme::{metrics, space, text, ThemeMode};
use crate::views::widgets::{action_button, badge_pill, checkbox, separator, trailing_label};
use eframe::egui::{self, Color32, RichText, Stroke};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::operations::StagedOperation;
use macmaid_core::review::{
    RecoverySummary, Reversibility, ReviewPlan, DEFAULT_MAX_TOKEN_AGE_SECS, OPT_IN_USER_DATA,
};
use macmaid_core::system::human_bytes;
use std::time::{Duration, Instant};

/// The confirm button stays disabled this long after a review opens, so a double click on the
/// button that opened the review can never land on "Authorize & Execute".
pub const CONFIRM_ARM_DELAY: Duration = Duration::from_millis(1000);

#[derive(Default)]
pub struct ReviewModalState {
    pub staged: Option<StagedOperation>,
    pub allow_extra_opt_in: bool,
    pub is_executing: bool,
    pub staged_at: Option<Instant>,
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

    let (remaining_secs, expired) = match state.staged_at {
        Some(ts) => {
            let elapsed = ts.elapsed().as_secs();
            let remaining = DEFAULT_MAX_TOKEN_AGE_SECS.saturating_sub(elapsed);
            (remaining, remaining == 0)
        }
        None => (DEFAULT_MAX_TOKEN_AGE_SECS, false),
    };
    if state.staged_at.is_some() && !expired {
        ctx.request_repaint_after(Duration::from_millis(500));
    }
    let armed = state
        .staged_at
        .is_none_or(|staged_at| staged_at.elapsed() >= CONFIRM_ARM_DELAY);
    if !armed {
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    let modal_width = (ctx.screen_rect().width() - 48.0).clamp(400.0, metrics::MODAL_MAX_WIDTH);
    let modal = egui::Modal::new(egui::Id::new("macmaid_safety_review")).frame(
        egui::Frame::popup(&ctx.style())
            .fill(theme.popup_bg())
            .stroke(theme.hairline())
            .corner_radius(theme.corner_radius_lg())
            .inner_margin(24.0),
    );

    let response = modal.show(ctx, |ui| {
        ui.set_width(modal_width);
        ui.visuals_mut().override_text_color = Some(theme.text_primary());

        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                let (token_color, token_label) = if expired {
                    (
                        theme.danger(),
                        t("Token expired — stage again").to_string(),
                    )
                } else {
                    (
                        theme.text_secondary(),
                        format!("{} · {}s", t("Token active"), remaining_secs),
                    )
                };
                ui.label(
                    RichText::new(token_label)
                        .size(text::META)
                        .color(token_color),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::TOP), |ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(t("Safety Review"))
                                .size(20.0)
                                .color(theme.text_primary()),
                        );
                        ui.label(
                            RichText::new(localized_operation_title(plan, language))
                                .size(text::DESCRIPTION)
                                .color(theme.text_secondary()),
                        );
                    });
                });
            });
        });

        // The title and the action footer stay fixed; the review body scrolls inside the window
        // so the modal always fits at the minimum window size.
        let body_max = (ctx.screen_rect().height() - 300.0).clamp(140.0, 620.0);
        egui::ScrollArea::vertical()
            .id_salt("safety_review_body")
            .max_height(body_max)
            .show(ui, |ui| {
        ui.add_space(space::SM);
        ui.add(
            egui::Label::new(
                RichText::new(t(
                    "Review the proposed cleanup before authorizing changes.",
                ))
                .size(text::DESCRIPTION)
                .color(theme.text_secondary()),
            )
            .wrap(),
        );

        ui.add_space(space::MD);
        // One neutral notice: what is selected, how much, and how it can be recovered.
        egui::Frame::NONE
            .fill(theme.subtle_surface())
            .corner_radius(theme.corner_radius_sm())
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{} {} · {} · {}",
                            plan.items.len(),
                            if plan.items.len() == 1 {
                                t("item")
                            } else {
                                t("items")
                            },
                            human_bytes(plan.total_bytes),
                            plan_recovery_label(plan, language)
                        ))
                        .size(text::DESCRIPTION)
                        .color(theme.text_primary()),
                    )
                    .wrap(),
                );
                if !plan.impact.is_empty() {
                    ui.add_space(space::XS);
                    ui.add(
                        egui::Label::new(
                            RichText::new(t(&plan.impact))
                                .size(text::META)
                                .color(theme.text_secondary()),
                        )
                        .wrap(),
                    );
                }
            });

        ui.add_space(space::SM);
        review_meta_row(
            ui,
            theme,
            t("Targets"),
            &format!(
                "{} {}",
                plan.items.len(),
                if plan.items.len() == 1 {
                    t("item")
                } else {
                    t("items")
                }
            ),
        );
        review_meta_row(
            ui,
            theme,
            t("Estimated Reclaim"),
            &human_bytes(plan.total_bytes),
        );
        let recovery = plan_recovery_label(plan, language);
        let recovery_color = match plan.recovery_summary() {
            RecoverySummary::AllRecoverable if plan.scope != "memory" => theme.success(),
            RecoverySummary::Mixed { .. } | RecoverySummary::AllRecoverable => theme.warning(),
            RecoverySummary::AllPermanent => theme.danger(),
        };
        review_meta_row_colored(
            ui,
            theme,
            t("Recovery Mode"),
            &recovery,
            recovery_color,
        );

        ui.add_space(space::SM);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            icon(ui, Icon::Info, theme.warning(), 12.0);
            ui.add(
                egui::Label::new(
                    RichText::new(t("Estimated size is not a guarantee of reclaimed space."))
                        .size(text::META)
                        .color(theme.warning()),
                )
                .wrap(),
            );
        });

        ui.add_space(space::MD);
        separator(ui, theme);
        ui.add_space(space::SM);

        for item in &plan.items {
                    let badge_color = match item.risk.as_str() {
                        "SAFE" => theme.success(),
                        "MODERATE" => theme.warning(),
                        _ => theme.danger(),
                    };
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if item.estimated_bytes > 0 {
                                ui.label(
                                    RichText::new(human_bytes(item.estimated_bytes))
                                        .size(text::DESCRIPTION)
                                        .color(theme.text_primary()),
                                );
                                ui.add_space(space::SM);
                            }
                            badge_pill(
                                ui,
                                theme.subtle_surface(),
                                if item.reversibility == Reversibility::Permanent {
                                    theme.danger()
                                } else {
                                    theme.text_secondary()
                                },
                                localized_action(&item.action, language),
                            );
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    badge_pill(
                                        ui,
                                        theme.subtle_surface(),
                                        badge_color,
                                        localized_risk(&item.risk, language),
                                    );
                                    ui.add_space(space::XS);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(localized_item_label(
                                                &item.label,
                                                language,
                                            ))
                                            .size(text::BODY)
                                            .color(theme.text_primary()),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        });
                    });
                    // The whole target is shown, wrapped, so the user re-reads exactly what will
                    // be changed instead of a shortened path.
                    ui.add(
                        egui::Label::new(
                            RichText::new(&item.target)
                                .monospace()
                                .size(text::META)
                                .color(theme.text_secondary()),
                        )
                        .wrap(),
                    );
                    if !item.reason.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(t(&item.reason))
                                    .size(text::META)
                                    .color(theme.text_secondary()),
                            )
                            .wrap(),
                        );
                    }
                    if let Some(app_name) = &item.requires_app_closed {
                        ui.add_space(space::XS);
                        ui.horizontal(|ui| {
                            icon(ui, Icon::AlertTriangle, theme.warning(), 11.0);
                            ui.label(
                                RichText::new(format!(
                                    "{}: {}",
                                    t("App closure required"),
                                    app_name
                                ))
                                .size(text::META)
                                .color(theme.warning()),
                            );
                        });
                    }
                    ui.add_space(space::SM);
                    separator(ui, theme);
                    ui.add_space(space::SM);
        }
        });

        if plan.requires_extra_opt_in {
            ui.add_space(space::SM);
            egui::Frame::NONE
                .fill(theme.subtle_surface())
                .stroke(Stroke::new(1.0_f32, theme.danger()))
                .corner_radius(theme.corner_radius_sm())
                .inner_margin(10.0)
                .show(ui, |ui| {
                    let opt_in_label = if plan.opt_in_label.is_empty() {
                        OPT_IN_USER_DATA
                    } else {
                        plan.opt_in_label.as_str()
                    };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        checkbox(ui, theme, &mut state.allow_extra_opt_in);
                        ui.label(
                            RichText::new(t(opt_in_label))
                                .color(theme.danger())
                                .size(text::DESCRIPTION),
                        );
                    });
                });
        }

        ui.add_space(space::MD);
        ui.horizontal(|ui| {
            icon(ui, Icon::Lock, theme.text_secondary(), 12.0);
            ui.add(
                egui::Label::new(
                    RichText::new(t(
                        "Pressing Enter will not authorize deletion. Click Authorize & Execute explicitly.",
                    ))
                    .size(text::META)
                    .color(theme.text_secondary()),
                )
                .wrap(),
            );
        });

        ui.add_space(space::MD);
        separator(ui, theme);
        ui.add_space(space::MD);
        // Neither Enter nor Space may ever activate the destructive button, even if it somehow
        // holds keyboard focus.
        let keyboard_activation = ctx.input(|input| {
            input.key_pressed(egui::Key::Enter)
                || input.key_pressed(egui::Key::Space)
                || input.key_down(egui::Key::Enter)
                || input.key_down(egui::Key::Space)
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !state.is_executing,
                    egui::Button::new(
                        RichText::new(t("Cancel"))
                            .size(text::NAV)
                            .color(theme.text_primary()),
                    )
                    .fill(theme.bg())
                    .stroke(theme.hairline())
                    .corner_radius(theme.corner_radius_sm()),
                )
                .clicked()
            {
                action = ModalAction::Cancel;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if state.is_executing {
                    ui.spinner();
                    trailing_label(ui, RichText::new(t("Loading...")).color(theme.text_secondary()));
                    return;
                }
                let can_confirm = armed
                    && !expired
                    && (!plan.requires_extra_opt_in || state.allow_extra_opt_in);
                let confirm = action_button(
                    theme,
                    t("Authorize & Execute"),
                    can_confirm,
                    theme.danger(),
                );
                let confirm_resp = ui.add_enabled(can_confirm, confirm);
                if confirm_resp.has_focus() {
                    confirm_resp.surrender_focus();
                }
                if confirm_resp.clicked() && !keyboard_activation {
                    action = ModalAction::Confirm {
                        allow_extra: state.allow_extra_opt_in,
                    };
                }
            });
        });
    });

    if response.should_close() && !state.is_executing {
        ModalAction::Cancel
    } else {
        action
    }
}

fn review_meta_row(ui: &mut egui::Ui, theme: &ThemeMode, label: &str, value: &str) {
    review_meta_row_colored(ui, theme, label, value, theme.text_primary());
}

fn review_meta_row_colored(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    label: &str,
    value: &str,
    value_color: Color32,
) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(value)
                        .size(text::DESCRIPTION)
                        .color(value_color),
                )
                .truncate(),
            );
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(label)
                            .size(text::DESCRIPTION)
                            .color(theme.text_secondary()),
                    )
                    .truncate(),
                );
            });
        });
    });
}

/// The recovery wording comes from every item's typed reversibility. A plan in which only some
/// items can be restored is never called reversible.
pub fn plan_recovery_label(plan: &ReviewPlan, language: Language) -> String {
    if plan.scope == "memory" {
        return translate("Process Signal", language).to_string();
    }
    match plan.recovery_summary() {
        RecoverySummary::AllRecoverable => translate("Reversible via Trash", language).to_string(),
        RecoverySummary::Mixed { permanent } => format!(
            "{} · {permanent} {}",
            translate("Mixed", language),
            translate("permanent", language)
        ),
        RecoverySummary::AllPermanent => translate("Permanent Action", language).to_string(),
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
        "restore" => t("Restore from Trash").to_string(),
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
        "Restore from Trash" => translate("Restore from Trash", language),
        // An action without a catalog entry is shown as written, never relabelled as harmless.
        other => translate(other, language),
    }
}
