//! Reusable Pure components: page headers, section headings, list rows, buttons, checkboxes,
//! metrics, safety notes, empty states, progress strips and the fixed action footer.
//!
//! Views compose these instead of styling individual widgets, so every screen shares the same
//! spacing, typography and monochrome palette.

use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::{space, text, ThemeMode};
use eframe::egui::{self, Color32, CornerRadius, Rect, Response, RichText, Sense, Stroke};
use macmaid_core::i18n::{translate, Language};

/// Plain content frame. Pure uses spacing and separators instead of decorative cards, so this
/// adds padding only.
pub fn card_frame(_theme: &ThemeMode, inner_margin: i8) -> egui::Frame {
    egui::Frame::NONE.inner_margin(inner_margin)
}

/// A row nested inside a section. Separators are painted by [`list_row`].
pub fn row_frame(theme: &ThemeMode, inner_margin: i8) -> egui::Frame {
    card_frame(theme, inner_margin)
}

/// A 1 px separator in the shared line colour.
pub fn separator(ui: &mut egui::Ui, theme: &ThemeMode) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), theme.separator_color());
}

/// Section heading: 14 pt, medium weight, one separator underneath.
pub fn section_heading(ui: &mut egui::Ui, theme: &ThemeMode, title: &str) {
    ui.label(
        RichText::new(title)
            .size(text::SECTION)
            .strong()
            .color(theme.text_primary()),
    );
}

/// Section heading with a quiet trailing text action.
pub fn section_heading_action(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    title: &str,
    action_label: &str,
    enabled: bool,
) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clicked = ui
                .add_enabled(
                    enabled,
                    egui::Button::new(
                        RichText::new(action_label)
                            .size(text::META)
                            .color(theme.text_primary()),
                    )
                    .frame(false),
                )
                .clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                section_heading(ui, theme, title);
            });
        });
    });
    clicked
}

/// Page header: 27 pt heading, secondary description and one trailing action button.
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
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            clicked = primary_button(ui, theme, action_label, action_enabled).clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::TOP), |ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .size(text::PAGE_TITLE)
                            .color(theme.text_primary()),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .size(text::DESCRIPTION)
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

/// Every page shares one header shape. The module argument is kept so a view cannot drift into
/// its own decorative header; Pure gives all modules the same typographic treatment.
pub fn page_header_with_icon(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    _tab: crate::views::sidebar::NavTab,
    title: &str,
    subtitle: &str,
    action_label: &str,
    action_enabled: bool,
) -> bool {
    page_header(ui, theme, title, subtitle, action_label, action_enabled)
}

/// Filled primary action: accent fill, high-contrast label, 4 pt radius.
pub fn primary_button(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    label: &str,
    enabled: bool,
) -> Response {
    let button = egui::Button::new(RichText::new(label).size(text::NAV).strong().color(
        if enabled {
            theme.primary_text()
        } else {
            theme.text_secondary()
        },
    ))
    .fill(if enabled {
        theme.primary_fill()
    } else {
        theme.subtle_surface()
    })
    .stroke(Stroke::NONE)
    .corner_radius(theme.corner_radius_sm())
    .min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled, button)
}

/// Destructive action. Semantic fill only because the action itself is irreversible.
pub fn danger_button(ui: &mut egui::Ui, theme: &ThemeMode, label: &str, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(label).size(text::NAV).strong().color(
        if enabled {
            Color32::WHITE
        } else {
            theme.text_secondary()
        },
    ))
    .fill(if enabled {
        theme.danger()
    } else {
        theme.subtle_surface()
    })
    .stroke(Stroke::NONE)
    .corner_radius(theme.corner_radius_sm())
    .min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled, button)
}

/// Outline button: border only, no fill.
pub fn quiet_button(ui: &mut egui::Ui, theme: &ThemeMode, label: &str, enabled: bool) -> Response {
    let button = egui::Button::new(RichText::new(label).size(text::NAV).color(if enabled {
        theme.text_primary()
    } else {
        theme.text_secondary()
    }))
    .fill(theme.bg())
    .stroke(theme.hairline())
    .corner_radius(theme.corner_radius_sm())
    .min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled, button)
}

/// Button builder kept for the review modal, which needs an explicit fill.
pub fn action_button<'a>(
    theme: &ThemeMode,
    label: &'a str,
    enabled: bool,
    fill: Color32,
) -> egui::Button<'a> {
    let text_color = if enabled {
        theme.primary_text()
    } else {
        theme.text_secondary()
    };
    egui::Button::new(
        RichText::new(label)
            .size(text::NAV)
            .strong()
            .color(text_color),
    )
    .fill(if enabled {
        fill
    } else {
        theme.subtle_surface()
    })
    .stroke(Stroke::NONE)
    .corner_radius(theme.corner_radius_sm())
    .min_size(egui::vec2(0.0, 28.0))
}

/// Small neutral pill for risk, scope and size metadata.
pub fn badge_pill(ui: &mut egui::Ui, fill: Color32, text_color: Color32, label: &str) {
    let text = RichText::new(label).size(text::META).color(text_color);
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Small,
    );
    let pad = egui::vec2(7.0, 2.0);
    let (rect, _) = ui.allocate_exact_size(galley.size() + pad * 2.0, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
    ui.painter().galley(rect.min + pad, galley, text_color);
}

/// Item count label with the language's singular form for exactly one item.
pub fn item_label(count: usize, language: Language) -> &'static str {
    if count == 1 {
        translate("item", language)
    } else {
        translate("items", language)
    }
}

/// Label on the trailing edge of a right-to-left row. A plain [`egui::Label`] inherits
/// `Align::RIGHT` from that layout and paints its glyphs one text-width past its allocated
/// rectangle, which clips against the window edge.
pub fn trailing_label(ui: &mut egui::Ui, text: RichText) -> Response {
    ui.add(egui::Label::new(text).halign(egui::Align::LEFT))
}

/// Compact metric used by the doctor and history summaries. No card, no icon badge.
pub fn metric_card(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    _icon_kind: Icon,
    _tint: Color32,
    title: &str,
    value: &str,
    subtitle: &str,
) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(title)
                .size(text::META)
                .color(theme.text_secondary()),
        );
        ui.add(
            egui::Label::new(RichText::new(value).size(18.0).color(theme.text_primary()))
                .truncate(),
        );
        if !subtitle.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(subtitle)
                        .size(text::META)
                        .color(theme.text_secondary()),
                )
                .truncate(),
            );
        }
    });
}

/// A checkbox drawn in the Pure palette: 15 px box, accent fill when checked, separator when not.
pub fn checkbox(ui: &mut egui::Ui, theme: &ThemeMode, checked: &mut bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(15.0, 15.0), Sense::click());
    let hovered = response.hovered();
    let mut response = response;
    if response.clicked() {
        *checked = !*checked;
        // Callers persist the new value only when the response reports a change. Without this,
        // a local copy of the flag flips for one frame and is discarded.
        response.mark_changed();
    }
    let radius = CornerRadius::same(3);
    if *checked {
        ui.painter().rect_filled(rect, radius, theme.accent());
        let check = vec![
            egui::pos2(rect.left() + 3.6, rect.center().y),
            egui::pos2(rect.center().x - 0.4, rect.bottom() - 4.2),
            egui::pos2(rect.right() - 3.4, rect.top() + 4.4),
        ];
        ui.painter()
            .add(egui::Shape::line(check, Stroke::new(1.7_f32, theme.bg())));
    } else {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(
                1.0_f32,
                if hovered {
                    theme.text_secondary()
                } else {
                    theme.text_secondary().gamma_multiply(0.6)
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *checked, ""));
    response
}

/// A single-line safety note: shield glyph plus secondary text, no pill background.
pub fn safety_note(ui: &mut egui::Ui, theme: &ThemeMode, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        icon(ui, Icon::Shield, theme.text_secondary(), 13.0);
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .size(text::META)
                    .color(theme.text_secondary()),
            )
            .wrap(),
        );
    });
}

/// Multi-guarantee strip collapsed into one monochrome line. Keeping the component name means
/// every view keeps declaring the guarantees it relies on.
pub fn safety_assurance_strip(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    items: &[(Icon, Color32, &str)],
) {
    let joined = items
        .iter()
        .map(|(_, _, text)| *text)
        .collect::<Vec<_>>()
        .join(" · ");
    safety_note(ui, theme, &joined);
}

/// Monochrome capacity bar. Segments are told apart by shade, not hue.
pub fn segmented_bar(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    segments: &[(f32, Color32, &str)],
    height: f32,
) {
    let bar_height = height.max(6.0);
    let width = ui.available_width().max(24.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, bar_height), Sense::hover());
    let radius = CornerRadius::same(3);
    ui.painter()
        .rect_filled(rect, radius, theme.separator_color());
    let mut x = rect.left();
    for (index, (fraction, _color, _)) in segments.iter().enumerate() {
        let clamped = fraction.clamp(0.0, 1.0);
        if clamped <= 0.0 {
            continue;
        }
        let seg_width = ((rect.width() * clamped).max(3.0)).min(rect.right() - x);
        if seg_width <= 0.0 {
            break;
        }
        // One hue, separated by shade: the palette never needs a second accent for a chart.
        let shade = theme
            .accent()
            .gamma_multiply((1.0 - index as f32 * 0.14).max(0.35));
        let seg_rect =
            Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(seg_width, bar_height));
        ui.painter().rect_filled(seg_rect, radius, shade);
        x += seg_width + 2.0;
        if x >= rect.right() {
            break;
        }
    }
    let tooltip: Vec<String> = segments
        .iter()
        .filter(|(frac, _, label)| *frac > 0.0 && !label.is_empty())
        .map(|(_, _, label)| (*label).to_string())
        .collect();
    if !tooltip.is_empty() {
        response.on_hover_text(tooltip.join("\n"));
    }
}

/// Status banner for results and errors: neutral surface, semantic text is the only colour.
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
        .fill(theme.subtle_surface())
        .corner_radius(theme.corner_radius_sm())
        .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(dismiss_label)
                                    .size(text::META)
                                    .color(theme.text_secondary()),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        dismissed = true;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        icon(
                            ui,
                            if is_error {
                                Icon::AlertTriangle
                            } else {
                                Icon::CheckCircle
                            },
                            color,
                            13.0,
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(message)
                                    .size(text::DESCRIPTION)
                                    .color(theme.text_primary()),
                            )
                            .wrap(),
                        );
                    });
                });
            });
        });
    dismissed
}

/// Empty state without decoration: one line of primary text and one of explanation.
pub fn rich_empty_state(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    _icon_kind: Icon,
    _tint: Color32,
    title: &str,
    body: &str,
    loading: bool,
) {
    let max_width = ui.available_width().max(120.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(max_width);
        ui.add_space(space::PAGE);
        if loading {
            ui.spinner();
            ui.add_space(space::MD);
        }
        ui.add(
            egui::Label::new(
                RichText::new(title)
                    .size(text::BODY)
                    .strong()
                    .color(theme.text_primary()),
            )
            .wrap(),
        );
        if !body.is_empty() {
            ui.add_space(space::XS);
            ui.add(
                egui::Label::new(
                    RichText::new(body)
                        .size(text::DESCRIPTION)
                        .color(theme.text_secondary()),
                )
                .wrap(),
            );
        }
        ui.add_space(space::XL);
    });
}

/// Bottom action bar: selection summary on the left, primary action on the right, one top rule.
pub fn summary_bar(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    title: &str,
    detail: &str,
    action_label: &str,
    action_enabled: bool,
) -> bool {
    let mut clicked = false;
    separator(ui, theme);
    ui.add_space(space::MD);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clicked = primary_button(ui, theme, action_label, action_enabled).clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .size(text::BODY)
                                .strong()
                                .color(theme.text_primary()),
                        )
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(detail)
                                .size(text::META)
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

/// Splits the remaining vertical space into a scrolling content area and a fixed footer.
pub fn split_footer(ui: &egui::Ui, footer_height: f32) -> (Rect, Rect) {
    let available = ui.available_rect_before_wrap();
    let footer_top = (available.bottom() - footer_height).max(available.top());
    (
        Rect::from_min_max(available.min, egui::pos2(available.right(), footer_top)),
        Rect::from_min_max(egui::pos2(available.left(), footer_top), available.max),
    )
}

/// Compact inline activity strip for a running scan: localized stage, the path being read with a
/// hover tooltip, the processed count when the scanner reports one, and a thin indeterminate bar.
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
    ui.add_space(space::SM);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let unit = active.processed_unit();
            if let (Some(processed), false) = (progress.processed, unit.is_empty()) {
                trailing_label(
                    ui,
                    RichText::new(format!("{processed} {}", translate(unit, language)))
                        .size(text::META)
                        .color(theme.text_secondary()),
                );
                ui.add_space(space::SM);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(translate(&progress.stage, language))
                            .size(text::DESCRIPTION)
                            .color(theme.text_primary()),
                    )
                    .truncate(),
                );
            });
        });
    });
    if let Some(path) = &progress.path {
        let shown = translate(path, language);
        let font_id = egui::FontId::proportional(text::META);
        let color = theme.text_secondary();
        let fitted = fit_tail(ui, shown, &font_id, color, ui.available_width());
        ui.add(egui::Label::new(RichText::new(fitted).font(font_id).color(color)).truncate())
            .on_hover_text(shown);
    }
    indeterminate_bar(ui, theme, ui.input(|input| input.time));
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

/// A thin track with one accent segment travelling across it. This is the only continuous
/// animation in a scanning view and it conveys real activity, never a fabricated percentage.
fn indeterminate_bar(ui: &mut egui::Ui, theme: &ThemeMode, time: f64) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 2.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(1), theme.separator_color());
    let segment = (rect.width() * 0.24).clamp(20.0, rect.width());
    let travel = (rect.width() - segment).max(0.0);
    let cycle = (time * 0.8).rem_euclid(1.0);
    let position = if cycle < 0.5 {
        cycle * 2.0
    } else {
        2.0 - cycle * 2.0
    } as f32;
    let origin = egui::pos2(rect.left() + travel * position, rect.top());
    painter.rect_filled(
        Rect::from_min_size(origin, egui::vec2(segment, rect.height())),
        CornerRadius::same(1),
        theme.accent(),
    );
}

/// Segmented control used for profiles, filters and category chips.
pub fn selection_button(ui: &mut egui::Ui, theme: &ThemeMode, label: &str, selected: bool) -> bool {
    let button = egui::Button::new(RichText::new(label).size(text::DESCRIPTION).strong().color(
        if selected {
            theme.text_primary()
        } else {
            theme.text_secondary()
        },
    ))
    .fill(if selected {
        theme.selected_surface()
    } else {
        Color32::TRANSPARENT
    })
    .stroke(Stroke::NONE)
    .corner_radius(theme.corner_radius_sm())
    .min_size(egui::vec2(0.0, 24.0));
    ui.add(button).clicked()
}
