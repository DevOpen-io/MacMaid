//! Smart Clean, redesigned to the Pure reference: a typographic reclaimable-space summary,
//! category rows with real sizes and an explicit review footer. No gauge, no decorative cards.

use crate::icons::Icon;
use crate::scan_progress::ActiveScan;
use crate::theme::{metrics, space, text, ThemeMode};
use crate::views::widgets::{
    checkbox, page_header, rich_empty_state, safety_note, scan_progress_indicator,
    section_heading_action, split_footer, summary_bar,
};
use eframe::egui::{self, Color32, CornerRadius, RichText, Sense};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::models::{CleanupCategory, CleanupItem, CleanupProfile, RiskLevel};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;

pub struct SmartCleanViewState {
    pub profile: CleanupProfile,
    pub include_trash: bool,
    pub include_system_temp: bool,
    pub is_scanning: bool,
    pub has_scanned: bool,
    pub items: Vec<CleanupItem>,
    pub selected_ids: HashSet<String>,
    pub category_filter: Option<CleanupCategory>,
}

impl Default for SmartCleanViewState {
    fn default() -> Self {
        Self {
            profile: CleanupProfile::Safe,
            include_trash: false,
            include_system_temp: false,
            is_scanning: false,
            has_scanned: false,
            items: Vec::new(),
            selected_ids: HashSet::new(),
            category_filter: None,
        }
    }
}

pub enum SmartCleanAction {
    None,
    TriggerScan {
        profile: CleanupProfile,
        include_trash: bool,
        include_system_temp: bool,
    },
    StageClean(Vec<CleanupItem>),
}

pub fn render_smart_clean_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut SmartCleanViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> SmartCleanAction {
    let mut action = SmartCleanAction::None;
    let t = |key| translate(key, language);

    if page_header(
        ui,
        theme,
        t("Smart Clean"),
        t("Find reclaimable space. Review every change."),
        if state.has_scanned {
            t("Scan again")
        } else {
            t("Scan Now")
        },
        !state.is_scanning,
    ) {
        action = SmartCleanAction::TriggerScan {
            profile: state.profile,
            include_trash: state.include_trash,
            include_system_temp: state.include_system_temp,
        };
    }

    ui.add_space(space::XL);
    scan_progress_indicator(ui, theme, progress, language);

    let total_found_bytes: u64 = state.items.iter().map(|i| i.estimated_bytes).sum();
    let selected_bytes: u64 = state
        .items
        .iter()
        .filter(|i| state.selected_ids.contains(&i.id))
        .map(|i| i.estimated_bytes)
        .sum();
    let categories = collect_category_totals(&state.items);

    hero_summary(
        ui,
        theme,
        state,
        total_found_bytes,
        categories.len(),
        language,
    );

    profile_controls(ui, theme, state, language);

    let (content_rect, footer_rect) = split_footer(ui, metrics::FOOTER_HEIGHT);
    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        if state.items.is_empty() {
            if state.is_scanning {
                rich_empty_state(
                    ui,
                    theme,
                    Icon::Clean,
                    theme.text_secondary(),
                    t("Scanning..."),
                    t("Find reclaimable space. Review every change."),
                    progress.is_none(),
                );
            } else {
                rich_empty_state(
                    ui,
                    theme,
                    Icon::Clean,
                    theme.text_secondary(),
                    if state.has_scanned {
                        t("No items found.")
                    } else {
                        t("No items scanned yet.")
                    },
                    t("Only verified disposable caches"),
                    false,
                );
            }
            return;
        }

        ui.add_space(space::LG);
        let selectable: Vec<String> = state
            .items
            .iter()
            .filter(|item| item.category != CleanupCategory::Trash)
            .map(|item| item.id.clone())
            .collect();
        let all_selected =
            !selectable.is_empty() && selectable.iter().all(|id| state.selected_ids.contains(id));
        if section_heading_action(
            ui,
            theme,
            t("Scan results"),
            if all_selected {
                t("Clear all")
            } else {
                t("Select all")
            },
            true,
        ) {
            if all_selected {
                state.selected_ids.clear();
            } else {
                state.selected_ids = selectable.into_iter().collect();
            }
        }
        ui.add_space(space::SM);

        egui::ScrollArea::vertical()
            .id_salt("smart_clean_results")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (category, count, bytes) in &categories {
                    category_row(ui, theme, state, language, category.clone(), *count, *bytes);
                }
                ui.add_space(space::MD);
                safety_note(
                    ui,
                    theme,
                    t("Personal files, cookies and sessions stay untouched."),
                );
                ui.add_space(space::SM);
            });
    });

    ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
        let title = format!("{} {}", human_bytes(selected_bytes), t("selected"));
        let detail = format!(
            "{} / {} {} · {}",
            state.selected_ids.len(),
            state.items.len(),
            if state.items.len() == 1 {
                t("item")
            } else {
                t("items")
            },
            t("review required")
        );
        if summary_bar(
            ui,
            theme,
            &title,
            &detail,
            t("Review selected"),
            !state.selected_ids.is_empty() && !state.is_scanning,
        ) {
            let selected = state
                .items
                .iter()
                .filter(|item| state.selected_ids.contains(&item.id))
                .cloned()
                .collect::<Vec<_>>();
            action = SmartCleanAction::StageClean(selected);
        }
    });

    action
}

fn hero_summary(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &SmartCleanViewState,
    total_bytes: u64,
    category_count: usize,
    language: Language,
) {
    let t = |key| translate(key, language);
    let (value, unit) = split_size(total_bytes);
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2((width - 180.0).max(200.0), 0.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.label(
                    RichText::new(t("Reclaimable storage"))
                        .size(text::META)
                        .strong()
                        .color(theme.text_secondary()),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    ui.label(
                        RichText::new(value)
                            .size(text::METRIC)
                            .color(theme.text_primary()),
                    );
                    ui.add_space(space::XS);
                    ui.label(
                        RichText::new(unit)
                            .size(text::METRIC_UNIT)
                            .color(theme.text_secondary()),
                    );
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(if state.is_scanning {
                        t("Scanning...")
                    } else if state.has_scanned {
                        t("Scan completed")
                    } else {
                        t("Ready to Scan")
                    })
                    .size(text::DESCRIPTION)
                    .color(theme.text_secondary()),
                );
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(180.0, 0.0),
            egui::Layout::top_down(egui::Align::RIGHT),
            |ui| {
                ui.label(
                    RichText::new(format!("{category_count} {}", t("categories")))
                        .size(18.0)
                        .strong()
                        .color(theme.text_primary()),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(t("Ready for review"))
                        .size(text::DESCRIPTION)
                        .color(theme.text_secondary()),
                );
                ui.add_space(space::SM);
                ui.label(
                    RichText::new(t("Nothing deleted"))
                        .size(text::DESCRIPTION)
                        .color(theme.text_secondary()),
                );
            },
        );
    });
    ui.add_space(space::LG);
    super::widgets::separator(ui, theme);
}

fn profile_controls(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut SmartCleanViewState,
    language: Language,
) {
    let t = |key| translate(key, language);
    ui.add_space(space::MD);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        ui.label(
            RichText::new(t("Profile"))
                .size(text::META)
                .color(theme.text_secondary()),
        );
        ui.add_space(space::XS);
        for (profile, key) in [
            (CleanupProfile::Safe, "Safe"),
            (CleanupProfile::Deep, "Deep"),
            (CleanupProfile::Developer, "Developer"),
            (CleanupProfile::Aggressive, "Aggressive"),
        ] {
            if super::widgets::selection_button(ui, theme, t(key), state.profile == profile) {
                state.profile = profile;
                state.items.clear();
                state.selected_ids.clear();
                state.category_filter = None;
                state.has_scanned = false;
            }
        }
        ui.add_space(space::SM);
        let profile_note = match state.profile {
            CleanupProfile::Safe => t("Only verified disposable caches"),
            CleanupProfile::Deep => t("Adds removable app & build caches"),
            CleanupProfile::Developer | CleanupProfile::Aggressive => {
                t("Includes Xcode/Docker/Homebrew caches")
            }
        };
        ui.add(
            egui::Label::new(
                RichText::new(profile_note)
                    .size(text::META)
                    .color(theme.text_secondary()),
            )
            .truncate(),
        );
    });
    ui.horizontal(|ui| {
        let mut include_trash = state.include_trash;
        if checkbox(ui, theme, &mut include_trash).changed() {
            state.include_trash = include_trash;
            state.has_scanned = false;
        }
        ui.label(
            RichText::new(t("Include Trash"))
                .size(text::META)
                .color(theme.text_secondary()),
        );
        ui.add_space(space::MD);
        let mut include_temp = state.include_system_temp;
        if checkbox(ui, theme, &mut include_temp).changed() {
            state.include_system_temp = include_temp;
            state.has_scanned = false;
        }
        ui.label(
            RichText::new(t("System Temp"))
                .size(text::META)
                .color(theme.text_secondary()),
        );
    });
    ui.add_space(space::SM);
    super::widgets::separator(ui, theme);
}

#[allow(clippy::too_many_arguments)]
fn category_row(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut SmartCleanViewState,
    language: Language,
    category: CleanupCategory,
    count: usize,
    bytes: u64,
) {
    let t = |key| translate(key, language);
    let members: Vec<CleanupItem> = state
        .items
        .iter()
        .filter(|item| item.category == category)
        .cloned()
        .collect();
    let selected_count = members
        .iter()
        .filter(|item| state.selected_ids.contains(&item.id))
        .count();
    let mut all_checked = selected_count == members.len() && !members.is_empty();

    let expanded_id = egui::Id::new(("smart_clean_expanded", category_index(&category)));
    let mut expanded = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(expanded_id).unwrap_or(false));

    let row_height = metrics::LIST_ROW_HEIGHT;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, row_height), Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), theme.hover_fill());
    }

    let checkbox_rect = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 9.0, rect.center().y),
        egui::vec2(15.0, 15.0),
    );
    let mut boxed = all_checked;
    let box_response = ui.interact(checkbox_rect, response.id.with("box"), Sense::click());
    if box_response.clicked() {
        boxed = !boxed;
        for item in &members {
            if boxed {
                state.selected_ids.insert(item.id.clone());
            } else {
                state.selected_ids.remove(&item.id);
            }
        }
        all_checked = boxed;
    }
    paint_checkbox(
        ui,
        theme,
        checkbox_rect,
        all_checked,
        box_response.hovered(),
    );

    let text_left = rect.left() + 34.0;
    let chevron_left = rect.right() - 18.0;
    let size_width = 74.0;
    let text_width = (chevron_left - size_width - text_left - space::SM).max(0.0);
    let title = category_title(&category, language);
    let desc = category_description(&category, language);
    let title_galley = egui::WidgetText::from(
        RichText::new(title)
            .size(text::NAV)
            .strong()
            .color(theme.text_primary()),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        text_width,
        egui::TextStyle::Body,
    );
    let desc_galley = egui::WidgetText::from(
        RichText::new(format!(
            "{desc} · {count} {}",
            if count == 1 { t("item") } else { t("items") }
        ))
        .size(text::META)
        .color(theme.text_secondary()),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        text_width,
        egui::TextStyle::Small,
    );
    let title_y = rect.center().y - title_galley.size().y - 1.0;
    ui.painter().galley(
        egui::pos2(text_left, title_y),
        title_galley,
        theme.text_primary(),
    );
    ui.painter().galley(
        egui::pos2(text_left, title_y + text::NAV + 3.0),
        desc_galley,
        theme.text_secondary(),
    );
    ui.painter().text(
        egui::pos2(rect.right() - 24.0 - 4.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        human_bytes(bytes),
        egui::FontId::proportional(text::NAV),
        theme.text_primary(),
    );
    let chevron = egui::Rect::from_center_size(
        egui::pos2(chevron_left + 6.0, rect.center().y),
        egui::vec2(12.0, 12.0),
    );
    crate::icons::paint_icon(
        ui.painter(),
        chevron,
        if expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        theme.text_secondary(),
    );

    if response.clicked() && !box_response.clicked() {
        expanded = !expanded;
        ui.ctx()
            .data_mut(|data| data.insert_temp(expanded_id, expanded));
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    super::widgets::separator(ui, theme);

    if expanded {
        for item in &members {
            item_row(ui, theme, state, language, item);
        }
    }
}

fn item_row(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut SmartCleanViewState,
    language: Language,
    item: &CleanupItem,
) {
    let t = |key| translate(key, language);
    let mut checked = state.selected_ids.contains(&item.id);
    ui.horizontal(|ui| {
        ui.add_space(28.0);
        if checkbox(ui, theme, &mut checked).changed() {
            if checked {
                state.selected_ids.insert(item.id.clone());
            } else {
                state.selected_ids.remove(&item.id);
            }
        }
        ui.add_space(space::XS);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(human_bytes(item.estimated_bytes))
                            .size(text::DESCRIPTION)
                            .color(theme.text_primary()),
                    );
                    if item.risk != RiskLevel::Safe {
                        crate::views::widgets::badge_pill(
                            ui,
                            theme.subtle_surface(),
                            if item.risk == RiskLevel::Moderate {
                                theme.warning()
                            } else {
                                theme.danger()
                            },
                            risk_label(&item.risk, language),
                        );
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&item.label)
                                    .size(text::DESCRIPTION)
                                    .color(theme.text_primary()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&item.label);
                    });
                });
            });
            let path = item
                .path
                .as_ref()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_else(|| t("Verified target").to_string());
            let fitted = truncate_middle(ui, &path, text::META, ui.available_width() - 4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(fitted)
                        .size(text::META)
                        .color(theme.text_secondary()),
                )
                .truncate(),
            )
            .on_hover_text(&path);
        });
    });
    ui.add_space(space::SM);
    super::widgets::separator(ui, theme);
}

fn paint_checkbox(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    rect: egui::Rect,
    checked: bool,
    hovered: bool,
) {
    let radius = CornerRadius::same(3);
    if checked {
        ui.painter().rect_filled(rect, radius, theme.accent());
        let check = vec![
            egui::pos2(rect.left() + 3.6, rect.center().y),
            egui::pos2(rect.center().x - 0.4, rect.bottom() - 4.2),
            egui::pos2(rect.right() - 3.4, rect.top() + 4.4),
        ];
        ui.painter().add(egui::Shape::line(
            check,
            egui::Stroke::new(1.7_f32, theme.bg()),
        ));
    } else {
        ui.painter().rect_stroke(
            rect,
            radius,
            egui::Stroke::new(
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
}

fn truncate_middle(ui: &egui::Ui, text: &str, size: f32, width: f32) -> String {
    let font = egui::FontId::proportional(size);
    let measure = |candidate: &str| {
        ui.fonts(|fonts| {
            fonts
                .layout_no_wrap(candidate.to_owned(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    };
    if width <= 0.0 || measure(text) <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut keep = chars.len();
    while keep > 8 {
        let head = keep / 2;
        let tail = keep - head;
        let mut candidate: String = chars[..head].iter().collect();
        candidate.push('…');
        candidate.extend(&chars[chars.len() - tail..]);
        if measure(&candidate) <= width {
            return candidate;
        }
        keep -= 1;
    }
    "…".to_string()
}

fn category_index(category: &CleanupCategory) -> usize {
    match category {
        CleanupCategory::UserCaches => 0,
        CleanupCategory::BrowserCaches => 1,
        CleanupCategory::AppCaches => 2,
        CleanupCategory::Logs => 3,
        CleanupCategory::Developer => 4,
        CleanupCategory::PackageManagers => 5,
        CleanupCategory::Temporary => 6,
        CleanupCategory::Trash => 7,
        CleanupCategory::Installers => 8,
    }
}

fn collect_category_totals(items: &[CleanupItem]) -> Vec<(CleanupCategory, usize, u64)> {
    let order = [
        CleanupCategory::UserCaches,
        CleanupCategory::BrowserCaches,
        CleanupCategory::AppCaches,
        CleanupCategory::Logs,
        CleanupCategory::Developer,
        CleanupCategory::PackageManagers,
        CleanupCategory::Temporary,
        CleanupCategory::Trash,
        CleanupCategory::Installers,
    ];
    let mut out = Vec::new();
    for cat in order {
        let mut count = 0usize;
        let mut bytes = 0u64;
        for item in items {
            if item.category == cat {
                count += 1;
                bytes = bytes.saturating_add(item.estimated_bytes);
            }
        }
        if count > 0 {
            out.push((cat, count, bytes));
        }
    }
    out
}

/// Splits a formatted size into its numeric part and its unit so the number can be set at the
/// metric size and the unit beside it.
fn split_size(bytes: u64) -> (String, String) {
    let formatted = human_bytes(bytes);
    match formatted.rsplit_once(' ') {
        Some((value, unit)) => (value.to_string(), unit.to_string()),
        None => (formatted, String::new()),
    }
}

fn category_title(category: &CleanupCategory, language: Language) -> &'static str {
    translate(
        match category {
            CleanupCategory::UserCaches => "User caches",
            CleanupCategory::BrowserCaches => "Browser caches",
            CleanupCategory::AppCaches => "Application caches",
            CleanupCategory::Logs => "Logs & diagnostics",
            CleanupCategory::Developer => "Developer caches",
            CleanupCategory::PackageManagers => "Package-manager caches",
            CleanupCategory::Temporary => "Temporary files",
            CleanupCategory::Trash => "Trash",
            CleanupCategory::Installers => "Old installers",
        },
        language,
    )
}

fn category_description(category: &CleanupCategory, language: Language) -> &'static str {
    translate(
        match category {
            CleanupCategory::UserCaches => "Disposable application and system caches",
            CleanupCategory::BrowserCaches => "Disposable cache only · site data protected",
            CleanupCategory::AppCaches => "Rebuildable application caches",
            CleanupCategory::Logs => "Old logs and diagnostic reports",
            CleanupCategory::Developer => "Rebuildable developer data",
            CleanupCategory::PackageManagers => "Downloaded packages and cached archives",
            CleanupCategory::Temporary => "Temporary files recreated on demand",
            CleanupCategory::Trash => "Permanent · reviewed separately",
            CleanupCategory::Installers => "Unused installation packages",
        },
        language,
    )
}

fn risk_label(risk: &RiskLevel, language: Language) -> &'static str {
    match risk {
        RiskLevel::Safe => translate("Low risk", language),
        RiskLevel::Moderate => translate("Moderate risk", language),
        _ => translate("High risk", language),
    }
}
