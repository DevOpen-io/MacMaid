use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use eframe::egui::{self, Color32, RichText};
use macmaid_core::i18n::{translate, Language};

/// Quiet card surface: soft fill and rounded corners, never an outline.
pub fn card_frame(theme: &ThemeMode, inner_margin: i8) -> egui::Frame {
    egui::Frame::NONE
        .fill(theme.card_bg())
        .corner_radius(theme.corner_radius_md())
        .inner_margin(inner_margin)
}

/// Compact card surface for rows nested inside a card.
pub fn row_frame(theme: &ThemeMode, inner_margin: i8) -> egui::Frame {
    egui::Frame::NONE
        .fill(theme.card_bg())
        .corner_radius(theme.corner_radius_sm())
        .inner_margin(inner_margin)
}

/// Label on the trailing edge of a right-to-left row. A plain [`egui::Label`] inherits
/// `Align::RIGHT` from that layout and paints its glyphs one text-width past its allocated
/// rectangle, which clips against the window edge.
pub fn trailing_label(ui: &mut egui::Ui, text: RichText) -> egui::Response {
    ui.add(egui::Label::new(text).halign(egui::Align::LEFT))
}

/// Primary/destructive action button with readable text in every appearance.
pub fn action_button<'a>(
    theme: &ThemeMode,
    label: &'a str,
    enabled: bool,
    fill: Color32,
) -> egui::Button<'a> {
    let text_color = if enabled {
        Color32::WHITE
    } else {
        theme.text_secondary()
    };
    egui::Button::new(RichText::new(label).color(text_color).strong())
        .fill(if enabled { fill } else { theme.sidebar_bg() })
        .stroke(if enabled {
            egui::Stroke::NONE
        } else {
            theme.hairline()
        })
}

pub fn page_header(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    title: &str,
    subtitle: &str,
    action_label: &str,
    action_enabled: bool,
) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let button = action_button(theme, action_label, action_enabled, theme.accent());
            clicked = ui.add_enabled(action_enabled, button).clicked();
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .size(19.0)
                            .strong()
                            .color(theme.text_primary()),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .size(11.5)
                                .color(theme.text_secondary()),
                        )
                        .truncate(),
                    );
                });
            });
        });
    });
    clicked
}

pub fn status_banner(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    message: &str,
    is_error: bool,
    dismiss_label: &str,
) -> bool {
    let mut dismissed = false;
    let color = if is_error {
        theme.danger()
    } else {
        theme.success()
    };
    egui::Frame::NONE
        .fill(color.gamma_multiply(if is_error { 0.17 } else { 0.15 }))
        .corner_radius(theme.corner_radius_sm())
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(dismiss_label).clicked() {
                        dismissed = true;
                    }
                    ui.add_space(8.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(message).color(color).size(11.5)).wrap(),
                        );
                    });
                });
            });
        });
    dismissed
}

pub fn empty_state(ui: &mut egui::Ui, theme: &ThemeMode, message: &str, loading: bool) {
    ui.vertical_centered(|ui| {
        ui.add_space(52.0);
        if loading {
            ui.spinner();
            ui.add_space(10.0);
        }
        ui.label(
            RichText::new(message)
                .size(13.0)
                .color(theme.text_secondary()),
        );
    });
}

pub fn summary_bar(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    title: &str,
    detail: &str,
    action_label: &str,
    action_enabled: bool,
) -> bool {
    let mut clicked = false;
    card_frame(theme, 12)
        .corner_radius(theme.corner_radius_lg())
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = action_button(theme, action_label, action_enabled, theme.danger());
                    clicked = ui.add_enabled(action_enabled, button).clicked();
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(title)
                                    .size(15.0)
                                    .color(theme.accent())
                                    .strong(),
                            );
                            ui.label(
                                RichText::new(detail)
                                    .size(11.0)
                                    .color(theme.text_secondary()),
                            );
                        });
                    });
                });
            });
        });
    clicked
}

/// Compact inline activity strip for a running scan: the localized stage, the path currently
/// being read with a hover tooltip, the processed count when the scanner reports one, and an
/// indeterminate bar. There is no percentage because no scanner knows a total up front, and the
/// strip paints nothing at all when `active` is `None`.
pub fn scan_progress_indicator(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    active: Option<&ActiveScan>,
    language: Language,
) {
    let Some(active) = active else {
        return;
    };
    let progress = &active.progress;
    ui.add_space(8.0);
    card_frame(theme, 9).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let unit = active.processed_unit();
                if let (Some(processed), false) = (progress.processed, unit.is_empty()) {
                    trailing_label(
                        ui,
                        RichText::new(format!("{processed} {}", translate(unit, language)))
                            .size(10.5)
                            .color(theme.text_secondary()),
                    );
                    ui.add_space(8.0);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(translate(&progress.stage, language))
                                .size(12.0)
                                .strong()
                                .color(theme.text_primary()),
                        )
                        .truncate(),
                    );
                });
            });
        });
        if let Some(path) = &progress.path {
            let shown = translate(path, language);
            let font_id = egui::FontId::proportional(10.0);
            let color = theme.text_secondary();
            // The strip is one row wide, so a deep path has to lose characters. It loses them from
            // the front: the tail carries the file or folder that names the work, and the full path
            // stays one hover away.
            let fitted = fit_tail(ui, shown, &font_id, color, ui.available_width());
            ui.add(egui::Label::new(RichText::new(fitted).font(font_id).color(color)).truncate())
                .on_hover_text(shown);
        }
        indeterminate_bar(ui, theme, ui.input(|input| input.time));
    });
}

/// Shortens `text` from the front until it fits `width`, keeping the identifying tail and marking
/// the cut with a leading ellipsis. A label that truncates the end instead spends the whole row on
/// parent folders and hides the file name the row exists to show.
fn fit_tail(
    ui: &egui::Ui,
    text: &str,
    font_id: &egui::FontId,
    color: Color32,
    width: f32,
) -> String {
    let measure = |candidate: &str| {
        ui.fonts(|fonts| {
            fonts
                .layout_no_wrap(candidate.to_owned(), font_id.clone(), color)
                .size()
                .x
        })
    };
    if width > 0.0 && measure(text) <= width {
        return text.to_string();
    }
    let characters: Vec<char> = text.chars().collect();
    let candidate = |start: usize| {
        let mut fitted = String::with_capacity(text.len() - start + 1);
        fitted.push('…');
        fitted.extend(&characters[start..]);
        fitted
    };
    // The widest fitting suffix lies between "everything is hidden" and "nothing is hidden".
    let mut narrow = 0usize;
    let mut fitting = characters.len();
    while narrow + 1 < fitting {
        let middle = narrow + (fitting - narrow) / 2;
        if measure(&candidate(middle)) <= width {
            fitting = middle;
        } else {
            narrow = middle;
        }
    }
    // Glyph fitting is not perfectly monotonic, so settle on a suffix that really fits.
    while fitting < characters.len() && measure(&candidate(fitting)) > width {
        fitting += 1;
    }
    candidate(fitting)
}

/// A track with one accent segment ping-ponging across it. The segment position is a function of
/// the frame time, so repeated frames show motion without any timer of its own.
fn indeterminate_bar(ui: &mut egui::Ui, theme: &ThemeMode, time: f64) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 3.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(2), theme.bg());
    let segment = (rect.width() * 0.28).clamp(24.0, rect.width());
    let travel = (rect.width() - segment).max(0.0);
    let cycle = (time * 0.8).rem_euclid(1.0);
    let position = if cycle < 0.5 {
        cycle * 2.0
    } else {
        2.0 - cycle * 2.0
    } as f32;
    let origin = egui::pos2(rect.left() + travel * position, rect.top());
    painter.rect_filled(
        egui::Rect::from_min_size(origin, egui::vec2(segment, rect.height())),
        egui::CornerRadius::same(2),
        theme.accent(),
    );
}

pub fn selection_button(ui: &mut egui::Ui, theme: &ThemeMode, label: &str, selected: bool) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(if selected {
            Color32::WHITE
        } else {
            theme.text_primary()
        }))
        .fill(if selected {
            theme.accent()
        } else {
            theme.card_bg()
        })
        .stroke(if selected {
            egui::Stroke::NONE
        } else {
            theme.hairline()
        }),
    )
    .clicked()
}
