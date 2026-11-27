use crate::icons::{icon, icon_badge, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use eframe::egui::{self, Color32, RichText};
use macmaid_core::i18n::{translate, Language};

/// Glass card surface: translucent fill over the backdrop, rounded corners and a soft shadow,
/// never an outline.
pub fn card_frame(theme: &ThemeMode, inner_margin: i8) -> egui::Frame {
    egui::Frame::NONE
        .fill(theme.card_bg())
        .corner_radius(theme.corner_radius_md())
        .shadow(theme.card_shadow())
        .inner_margin(inner_margin)
}

/// A button filled with a glowing left-to-right gradient. Disabled, it falls back to the quiet
/// [`action_button`] look so an unavailable action never looks inviting.
pub fn gradient_button(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    label: &str,
    enabled: bool,
    (start, end): (Color32, Color32),
) -> egui::Response {
    if !enabled {
        return ui.add_enabled(false, action_button(theme, label, false, start));
    }
    // Reserve a slot below the button so the gradient is painted underneath its text.
    let glow_slot = ui.painter().add(egui::Shape::Noop);
    let fill_slot = ui.painter().add(egui::Shape::Noop);
    let button = egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .fill(Color32::TRANSPARENT)
        .stroke(egui::Stroke::NONE)
        .min_size(egui::vec2(0.0, 28.0));
    let response = ui.add(button);
    let rect = response.rect;
    let lift = ui
        .ctx()
        .animate_bool_with_time(response.id.with("lift"), response.hovered(), 0.15);
    let glow = egui::Shape::Vec(glow_shapes(rect, 9.0, start, 0.30 + 0.25 * lift));
    ui.painter().set(glow_slot, glow);
    let (left, right) = if response.is_pointer_button_down_on() {
        (
            crate::effects::lerp_color(start, Color32::BLACK, 0.15),
            crate::effects::lerp_color(end, Color32::BLACK, 0.15),
        )
    } else {
        (
            crate::effects::lerp_color(start, Color32::WHITE, 0.10 * lift),
            crate::effects::lerp_color(end, Color32::WHITE, 0.10 * lift),
        )
    };
    ui.painter().set(
        fill_slot,
        crate::effects::gradient_rounded_rect_shape(rect, 9.0, left, right),
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// The layered translucent rectangles of a soft glow, as shapes for a reserved slot.
fn glow_shapes(rect: egui::Rect, radius: f32, color: Color32, strength: f32) -> Vec<egui::Shape> {
    const LAYERS: usize = 5;
    (1..=LAYERS)
        .rev()
        .map(|layer| {
            let t = layer as f32 / LAYERS as f32;
            let grow = 1.5 + t * 8.0;
            egui::Shape::rect_filled(
                rect.expand(grow),
                egui::CornerRadius::same((radius + grow).round() as u8),
                color.gamma_multiply(strength * (1.0 - t) * 0.6),
            )
        })
        .collect()
}

/// The two gradient colours of a destructive action.
pub fn danger_gradient(theme: &ThemeMode) -> (Color32, Color32) {
    (theme.danger(), theme.pink())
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
            clicked = gradient_button(
                ui,
                theme,
                action_label,
                action_enabled,
                (theme.accent(), theme.indigo()),
            )
            .clicked();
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

/// Page header featuring a CleanMyMac-style colored module icon badge derived from [`NavTab`].
pub fn page_header_with_icon(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    tab: crate::views::sidebar::NavTab,
    title: &str,
    subtitle: &str,
    action_label: &str,
    action_enabled: bool,
) -> bool {
    let gradient = crate::effects::module_gradient(tab, theme);
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clicked = gradient_button(ui, theme, action_label, action_enabled, gradient).clicked();
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // Module badge: a glowing gradient tile with a white glyph.
                let (badge, _) =
                    ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                crate::effects::rect_glow(ui.painter(), badge, 12.0, gradient.0, 0.45);
                crate::effects::gradient_rounded_rect(
                    ui.painter(),
                    badge,
                    12.0,
                    gradient.0,
                    gradient.1,
                );
                crate::icons::paint_icon(
                    ui.painter(),
                    badge.shrink(10.0),
                    tab.icon(),
                    Color32::WHITE,
                );
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .size(21.0)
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

/// Compact pill badge with rounded corners and balanced padding.
pub fn badge_pill(ui: &mut egui::Ui, fill: Color32, text_color: Color32, label: &str) {
    let text = RichText::new(label).size(10.5).strong().color(text_color);
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Small,
    );
    let pad = egui::vec2(8.0, 3.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + pad * 2.0, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(10), fill);
    ui.painter().galley(rect.min + pad, galley, text_color);
}

/// Horizontal row of CCleaner/CleanMyMac trust assurance pills showing active safety guarantees.
pub fn safety_assurance_strip(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    items: &[(Icon, Color32, &str)],
) {
    egui::Frame::NONE
        .fill(theme.elevated_bg())
        .corner_radius(theme.corner_radius_sm())
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (index, (icon_kind, tint, text)) in items.iter().enumerate() {
                    if index > 0 {
                        ui.add_space(8.0);
                    }
                    icon(ui, *icon_kind, *tint, 13.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(*text)
                                .size(11.0)
                                .color(theme.text_secondary()),
                        )
                        .truncate(),
                    );
                }
            });
        });
}

/// Compact summary metric card for view headers (e.g. Recoverable Size, Items Selected, Savings).
pub fn metric_card(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    icon_kind: Icon,
    tint: Color32,
    title: &str,
    value: &str,
    subtitle: &str,
) {
    card_frame(theme, 10).show(ui, |ui| {
        ui.horizontal(|ui| {
            icon_badge(ui, icon_kind, tint.gamma_multiply(0.18), tint, 30.0);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .size(10.5)
                            .color(theme.text_secondary()),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(value)
                            .size(15.0)
                            .strong()
                            .color(theme.text_primary()),
                    )
                    .truncate(),
                );
                if !subtitle.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .size(10.0)
                                .color(theme.text_secondary()),
                        )
                        .truncate(),
                    );
                }
            });
        });
    });
}

/// Multi-segment capacity bar (enforces minimum height >= 6.0 so scan progress detection never
/// mistakes static storage bars for an active indeterminate progress bar).
pub fn segmented_bar(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    segments: &[(f32, Color32, &str)],
    height: f32,
) {
    let bar_height = height.max(6.0);
    let width = ui.available_width().max(24.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, bar_height), egui::Sense::hover());
    let radius = (bar_height * 0.5).round().clamp(3.0, 8.0) as u8;
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(radius), theme.elevated_bg());

    let mut x = rect.left();
    for (fraction, color, _) in segments {
        let clamped = fraction.clamp(0.0, 1.0);
        if clamped <= 0.0 {
            continue;
        }
        let seg_width = ((rect.width() * clamped).max(3.0)).min(rect.right() - x);
        if seg_width <= 0.0 {
            break;
        }
        let seg_rect =
            egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(seg_width, bar_height));
        ui.painter()
            .rect_filled(seg_rect, egui::CornerRadius::same(radius), *color);
        x += seg_width + 1.5;
        if x >= rect.right() {
            break;
        }
    }

    let tooltip_lines: Vec<String> = segments
        .iter()
        .filter(|(frac, _, label)| *frac > 0.0 && !label.is_empty())
        .map(|(_, _, label)| (*label).to_string())
        .collect();
    if !tooltip_lines.is_empty() {
        response.on_hover_text(tooltip_lines.join("\n"));
    }
}

/// Properties for rendering [`circular_scan_gauge`].
pub struct ScanGaugeProps<'a> {
    pub accent: Color32,
    pub fraction: Option<f32>,
    pub center_top: &'a str,
    pub center_bottom: &'a str,
    pub scanning: bool,
    pub radius: f32,
}

/// CleanMyMac-style circular scan hero ring displaying scan animation or reclaimable total.
pub fn circular_scan_gauge(ui: &mut egui::Ui, theme: &ThemeMode, props: ScanGaugeProps<'_>) {
    let ScanGaugeProps {
        accent,
        fraction,
        center_top,
        center_bottom,
        scanning,
        radius,
    } = props;
    let side = radius * 2.0 + 16.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();

    // Halo behind the ring, then a translucent track.
    let accent_end = crate::effects::lerp_color(accent, theme.purple(), 0.75);
    crate::effects::radial_glow(painter, center, radius * 1.35, accent, 0.35);
    painter.circle_filled(center, radius - 4.0, theme.card_bg());
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(8.0_f32, theme.elevated_bg()),
    );

    let time = ui.input(|input| input.time);
    let (start_angle, sweep_angle) = if scanning {
        let spin = (time * 2.2) as f32;
        (spin, std::f32::consts::TAU * 0.34)
    } else if let Some(frac) = fraction {
        (
            -std::f32::consts::FRAC_PI_2,
            std::f32::consts::TAU * frac.clamp(0.03, 1.0),
        )
    } else {
        (-std::f32::consts::FRAC_PI_2, std::f32::consts::TAU)
    };

    if scanning || fraction.is_some() {
        crate::effects::gradient_arc(
            painter,
            crate::effects::ArcGeometry {
                center,
                radius,
                from_angle: start_angle,
                sweep: sweep_angle,
                width: 8.0,
            },
            accent,
            accent_end,
        );
    } else {
        painter.circle_stroke(
            center,
            radius,
            egui::Stroke::new(8.0_f32, theme.text_secondary().gamma_multiply(0.35)),
        );
    }

    // Center typography
    let top_galley = egui::WidgetText::from(
        RichText::new(center_top)
            .size(19.0)
            .strong()
            .color(theme.text_primary()),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        radius * 1.65,
        egui::TextStyle::Body,
    );
    let bottom_galley = egui::WidgetText::from(
        RichText::new(center_bottom)
            .size(9.5)
            .color(theme.text_secondary()),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Wrap),
        radius * 1.72,
        egui::TextStyle::Small,
    );

    let total_text_h = top_galley.size().y + 2.0 + bottom_galley.size().y;
    let top_pos = egui::pos2(
        center.x - top_galley.size().x * 0.5,
        center.y - total_text_h * 0.5,
    );
    let bottom_pos = egui::pos2(
        center.x - bottom_galley.size().x * 0.5,
        top_pos.y + top_galley.size().y + 2.0,
    );
    painter.galley(top_pos, top_galley, theme.text_primary());
    painter.galley(bottom_pos, bottom_galley, theme.text_secondary());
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
                        icon(
                            ui,
                            if is_error {
                                Icon::AlertTriangle
                            } else {
                                Icon::CheckCircle
                            },
                            color,
                            14.0,
                        );
                        ui.add_space(4.0);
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

/// Guided empty state with a tinted circular/rounded module icon badge, title, and description.
pub fn rich_empty_state(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    icon_kind: Icon,
    tint: Color32,
    title: &str,
    body: &str,
    loading: bool,
) {
    let max_width = ui.available_width().max(120.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(max_width);
        ui.add_space(36.0);
        if loading {
            ui.spinner();
        } else {
            icon_badge(ui, icon_kind, tint.gamma_multiply(0.16), tint, 48.0);
        }
        ui.add_space(12.0);
        ui.add(
            egui::Label::new(
                RichText::new(title)
                    .size(15.0)
                    .strong()
                    .color(theme.text_primary()),
            )
            .wrap(),
        );
        if !body.is_empty() {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(RichText::new(body).size(12.0).color(theme.text_secondary()))
                    .wrap(),
            );
        }
        ui.add_space(20.0);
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
                    clicked = gradient_button(
                        ui,
                        theme,
                        action_label,
                        action_enabled,
                        danger_gradient(theme),
                    )
                    .clicked();
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(title)
                                    .size(15.0)
                                    .color(theme.accent())
                                    .strong(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(detail)
                                        .size(11.0)
                                        .color(theme.text_secondary()),
                                )
                                .truncate(),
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
            let fitted = fit_tail(ui, shown, &font_id, color, ui.available_width());
            ui.add(egui::Label::new(RichText::new(fitted).font(font_id).color(color)).truncate())
                .on_hover_text(shown);
        }
        indeterminate_bar(ui, theme, ui.input(|input| input.time));
    });
}

/// Shortens `text` from the front until it fits `width`, keeping the identifying tail and marking
/// the cut with a leading ellipsis.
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
    while fitting < characters.len() && measure(&candidate(fitting)) > width {
        fitting += 1;
    }
    candidate(fitting)
}

/// A track with one accent segment ping-ponging across it.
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
