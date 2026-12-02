use crate::app_icons::{
    app_icon, AppIconCache, BundleIconPixels, DETAIL_ICON_SIZE, LIST_ICON_SIZE,
};
use crate::icons::{icon, Icon};
use crate::scan_progress::ActiveScan;
use crate::theme::ThemeMode;
use crate::views::sidebar::NavTab;
use crate::views::widgets::{
    badge_pill, danger_button, page_header_with_icon, scan_progress_indicator, trailing_label,
};
use eframe::egui::{self, Color32, RichText};
use macmaid_core::apps::{AppComponent, AppOwnership, InstalledApplication};
use macmaid_core::i18n::{translate, Language};
use macmaid_core::system::human_bytes;
use std::collections::HashSet;

const COLUMN_GAP: f32 = 12.0;
const CARD_PADDING: f32 = 12.0;
const LIST_WIDTH_RATIO: f32 = 0.36;
const LIST_WIDTH_MIN: f32 = 250.0;
const LIST_WIDTH_MAX: f32 = 340.0;
const LIST_WIDTH_FLOOR: f32 = 180.0;
const DETAIL_WIDTH_MIN: f32 = 280.0;
const ROW_HEIGHT: f32 = 46.0;

#[derive(Default)]
pub struct AppUninstallerViewState {
    pub is_loading: bool,
    pub is_loading_components: bool,
    pub apps: Vec<InstalledApplication>,
    pub selected_app_index: Option<usize>,
    pub app_components: Vec<AppComponent>,
    pub selected_component_paths: HashSet<String>,
    pub search_query: String,
    /// Real local bundle icons, keyed by full bundle path.
    pub icons: AppIconCache,
    /// Counter of the newest application scan. Every worker message carries the generation it was
    /// started for, so a slow scan can neither replace a newer inventory nor feed its icons into
    /// the newer cache.
    pub scan_generation: u64,
}

impl AppUninstallerViewState {
    /// Begin a new application scan. The generation comes from the shared scan progress registry,
    /// so the inventory, the icons and the progress strip all agree on which scan is current.
    pub fn begin_app_scan(&mut self, generation: u64) {
        self.scan_generation = generation;
        self.is_loading = true;
    }

    /// Apply the inventory of one scan. Returns the error to surface, or `None` when the result
    /// was applied, or discarded because a newer scan already started.
    pub fn apply_app_inventory(
        &mut self,
        generation: u64,
        result: Result<Vec<InstalledApplication>, String>,
    ) -> Option<String> {
        if generation != self.scan_generation {
            return None;
        }
        self.is_loading = false;
        match result {
            Ok(apps) => {
                self.icons
                    .sync_inventory(apps.iter().map(|app| app.path.as_str()));
                // The selection is an index into the list, so a refreshed list that moved the
                // selected application would pair another app with these components. Keep the
                // selection only when the same bundle is still at the same index.
                let previous = self
                    .selected_app_index
                    .and_then(|index| self.apps.get(index))
                    .map(|app| app.path.clone());
                let still_same = match (self.selected_app_index, previous) {
                    (Some(index), Some(path)) => {
                        apps.get(index).is_some_and(|app| app.path == path)
                    }
                    _ => false,
                };
                if !still_same {
                    self.selected_app_index = None;
                    self.app_components.clear();
                    self.selected_component_paths.clear();
                }
                self.apps = apps;
                None
            }
            Err(error) => Some(error),
        }
    }

    /// Apply the icons of one scan. Returns `false` when the batch belongs to an older scan and
    /// was discarded, so stale icons can neither re-enter the pruned cache nor replace the
    /// artwork of the current inventory.
    pub fn apply_app_icons(
        &mut self,
        generation: u64,
        icons: Vec<(String, Option<BundleIconPixels>)>,
    ) -> bool {
        if generation != self.scan_generation {
            return false;
        }
        for (bundle_path, pixels) in icons {
            self.icons.store(&bundle_path, pixels);
        }
        true
    }
}

pub enum AppUninstallerAction {
    None,
    RefreshApps,
    SelectApp(usize),
    StageUninstall {
        app: InstalledApplication,
        components: Vec<AppComponent>,
    },
}

/// Splits the center column into the application list and the detail panel. Both rectangles stay
/// inside `area`, so a populated list can never push the detail panel past the window edge.
pub fn split_columns(area: egui::Rect) -> (egui::Rect, egui::Rect) {
    let desired_list = (area.width() * LIST_WIDTH_RATIO).clamp(LIST_WIDTH_MIN, LIST_WIDTH_MAX);
    let list_width = desired_list
        .min((area.width() - COLUMN_GAP - DETAIL_WIDTH_MIN).max(LIST_WIDTH_FLOOR))
        .min(area.width());
    let detail_width = (area.width() - list_width - COLUMN_GAP).max(0.0);
    let list = egui::Rect::from_min_size(area.min, egui::vec2(list_width, area.height()));
    let detail = egui::Rect::from_min_size(
        egui::pos2(list.right() + COLUMN_GAP, area.top()),
        egui::vec2(detail_width, area.height()),
    );
    (list, detail)
}

pub fn render_app_uninstaller_view(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut AppUninstallerViewState,
    progress: Option<&ActiveScan>,
    language: Language,
) -> AppUninstallerAction {
    let mut action = AppUninstallerAction::None;
    let t = |key| translate(key, language);
    let accent = theme.accent();

    if page_header_with_icon(
        ui,
        theme,
        NavTab::AppUninstaller,
        t("App Uninstaller"),
        t("Remove an application together with the exact related files it owns."),
        t("Refresh Applications"),
        !state.is_loading,
    ) {
        action = AppUninstallerAction::RefreshApps;
    }
    scan_progress_indicator(ui, theme, progress, language);
    ui.add_space(10.0);

    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let total: u64 = state.apps.iter().map(|app| app.bytes).sum();
            trailing_label(
                ui,
                RichText::new(format!(
                    "{} {} · {}",
                    state.apps.len(),
                    t("Applications"),
                    human_bytes(total)
                ))
                .color(accent)
                .strong(),
            );
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                icon(ui, Icon::Search, theme.text_secondary(), 15.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.search_query)
                        .hint_text(t("Search..."))
                        .desired_width(240.0),
                );
            });
        });
    });
    ui.add_space(10.0);

    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, egui::Sense::hover());
    let (list_rect, detail_rect) = split_columns(area);

    let mut list_ui = column_ui(ui, theme, list_rect);
    let row_width = list_ui.available_width();
    egui::ScrollArea::vertical()
        .id_salt("app_list")
        .auto_shrink([false, false])
        .max_height(list_ui.available_height())
        .show(&mut list_ui, |ui| {
            ui.set_width(row_width);
            if state.is_loading {
                ui.horizontal(|ui| {
                    if progress.is_none() {
                        ui.spinner();
                    }
                    ui.label(t("Scanning installed applications..."));
                });
            } else if state.apps.is_empty() {
                ui.label(RichText::new(t("No applications found.")).color(theme.text_secondary()));
            } else {
                let query = state.search_query.to_lowercase();
                for index in 0..state.apps.len() {
                    let app = state.apps[index].clone();
                    if !query.is_empty()
                        && !app.name.to_lowercase().contains(&query)
                        && !app.bundle_id.to_lowercase().contains(&query)
                    {
                        continue;
                    }
                    app_row(ui, theme, state, index, &app, row_width, &mut action);
                }
            }
        });

    let mut detail_ui = column_ui(ui, theme, detail_rect);
    render_detail(&mut detail_ui, theme, state, language, accent, &mut action);

    action
}

/// Card surface with a fixed outer rectangle, a top-down child layout and a clip rectangle.
/// The child layout is explicit: inheriting a horizontal parent layout is what collapsed the
/// application rows into vertical columns.
fn column_ui(ui: &mut egui::Ui, theme: &ThemeMode, rect: egui::Rect) -> egui::Ui {
    let mut card = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    card.set_clip_rect(rect.intersect(ui.clip_rect()));
    card.painter()
        .rect_filled(rect, theme.corner_radius_md(), theme.card_bg());
    let inner = rect.shrink(CARD_PADDING);
    let mut content = card.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    content.set_clip_rect(inner.intersect(card.clip_rect()));
    content
}

fn render_detail(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut AppUninstallerViewState,
    language: Language,
    accent: Color32,
    action: &mut AppUninstallerAction,
) {
    let t = |key| translate(key, language);
    let Some(app) = state
        .selected_app_index
        .and_then(|index| state.apps.get(index))
        .cloned()
    else {
        ui.add_space(48.0);
        ui.horizontal(|ui| {
            crate::icons::icon_badge(
                ui,
                Icon::Uninstall,
                accent.gamma_multiply(0.16),
                accent,
                32.0,
            );
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(t(
                        "Select an application to inspect its bundle and related files.",
                    ))
                    .color(theme.text_secondary()),
                )
                .wrap(),
            );
        });
        return;
    };

    let running = app.is_running;
    let uninstall_available = app.ownership.uninstall_supported() && !running;
    ui.horizontal(|ui| {
        app_icon(ui, &mut state.icons, &app.path, DETAIL_ICON_SIZE, accent);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(&app.name).size(18.0).strong()).truncate());
                ui.add_space(6.0);
                badge_pill(ui, theme.elevated_bg(), accent, &human_bytes(app.bytes));
            });
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{} · v{}", app.bundle_id, app.version))
                        .size(10.5)
                        .color(theme.text_secondary()),
                )
                .truncate(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(&app.path)
                        .size(10.5)
                        .color(theme.text_secondary()),
                )
                .truncate(),
            );
        });
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let (badge_label, badge_tint) = ownership_badge(&app.ownership, theme, language);
        badge_pill(ui, theme.elevated_bg(), badge_tint, badge_label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let action_label = if app.ownership.uses_manager() {
                t("Uninstall with Homebrew")
            } else {
                t("Uninstall Application")
            };
            if danger_button(ui, theme, action_label, uninstall_available).clicked() {
                let components = state
                    .app_components
                    .iter()
                    .filter(|component| state.selected_component_paths.contains(&component.path))
                    .cloned()
                    .collect();
                *action = AppUninstallerAction::StageUninstall {
                    app: app.clone(),
                    components,
                };
            }
        });
    });

    ui.add_space(8.0);
    if running {
        ui.label(
            RichText::new(t(
                "This application is currently running. Close it before uninstalling.",
            ))
            .color(theme.warning())
            .strong()
            .size(11.5),
        );
    }
    if let Some(note) = ownership_note(&app.ownership, language) {
        egui::Frame::NONE
            .fill(theme.elevated_bg())
            .corner_radius(theme.corner_radius_sm())
            .inner_margin(egui::Margin::symmetric(9, 7))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(RichText::new(note).color(theme.text_secondary()).size(11.0))
                        .wrap(),
                );
            });
    }

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t("Components & Leftovers"))
                .strong()
                .size(13.0),
        );
        badge_pill(
            ui,
            theme.warning().gamma_multiply(0.16),
            theme.warning(),
            t("User data"),
        );
    });
    ui.add_space(4.0);

    let components_height = ui.available_height().max(48.0);
    let component_width = ui.available_width();
    egui::ScrollArea::vertical()
        .id_salt("app_components")
        .auto_shrink([false, false])
        .max_height(components_height)
        .show(ui, |ui| {
            ui.set_width(component_width);
            if state.is_loading_components {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(t("Loading application components…"))
                            .size(11.5)
                            .color(theme.text_secondary()),
                    );
                });
                return;
            }
            if state.app_components.is_empty() {
                ui.label(
                    RichText::new(t("No related components were found."))
                        .size(11.5)
                        .color(theme.text_secondary()),
                );
            }
            for component in &state.app_components {
                let mut checked = state.selected_component_paths.contains(&component.path);
                let is_user_data = component.risk.contains("userData");
                egui::Frame::NONE
                    .fill(theme.elevated_bg())
                    .corner_radius(theme.corner_radius_sm())
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    state
                                        .selected_component_paths
                                        .insert(component.path.clone());
                                } else {
                                    state.selected_component_paths.remove(&component.path);
                                }
                            }
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{} · {} · {}",
                                            component_title(&component.label, language),
                                            human_bytes(component.bytes),
                                            if is_user_data {
                                                t("User data")
                                            } else {
                                                t("Safe cache")
                                            }
                                        ))
                                        .size(11.5),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&component.path)
                                            .size(10.0)
                                            .color(theme.text_secondary()),
                                    )
                                    .wrap(),
                                )
                                .on_hover_text(&component.path);
                            });
                        });
                    });
            }
        });
}

/// Short ownership badge: the evidence MacMaid established during the scan.
fn ownership_badge<'a>(
    ownership: &'a AppOwnership,
    theme: &ThemeMode,
    language: Language,
) -> (&'a str, egui::Color32) {
    match ownership {
        AppOwnership::Homebrew { .. } => (translate("Homebrew", language), theme.text_secondary()),
        AppOwnership::AppStore => (translate("App Store", language), theme.text_secondary()),
        AppOwnership::Package { .. } => (translate("Package", language), theme.warning()),
        AppOwnership::Unknown => (translate("Unverified", language), theme.warning()),
        AppOwnership::Unmanaged => (
            translate("User-installed", language),
            theme.text_secondary(),
        ),
    }
}

/// The sentence shown under the action when the route needs an explanation.
fn ownership_note(ownership: &AppOwnership, language: Language) -> Option<String> {
    let t = |key| translate(key, language);
    match ownership {
        AppOwnership::Homebrew { token } => Some(format!(
            "{} brew uninstall --cask {token}",
            t("Managed by Homebrew. The reviewed uninstall is permanent and runs")
        )),
        AppOwnership::Package { id } => Some(format!(
            "{} {id}. {}",
            t("Installed by the package"),
            t("macOS has no supported uninstall for a pkg receipt, so MacMaid will not remove it behind the package manager's back.")
        )),
        AppOwnership::Unknown => Some(
            t("MacMaid could not verify how this application was installed, so removal is unavailable.")
                .to_string(),
        ),
        AppOwnership::AppStore | AppOwnership::Unmanaged => Some(
            t("The bundle and selected leftovers move to Trash and remain recoverable.").to_string(),
        ),
    }
}

fn component_title(label: &str, language: Language) -> &str {
    translate(label, language)
}

fn app_row(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    state: &mut AppUninstallerViewState,
    index: usize,
    app: &InstalledApplication,
    row_width: f32,
    action: &mut AppUninstallerAction,
) {
    let selected = state.selected_app_index == Some(index);
    let accent = theme.accent();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(row_width, ROW_HEIGHT), egui::Sense::click());
    let fill = if selected {
        accent.gamma_multiply(0.19)
    } else if response.hovered() {
        theme.hover_fill()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, theme.corner_radius_sm(), fill);
    let mut row_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(10.0, 6.0)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    row_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    row_ui.horizontal(|ui| {
        app_icon(
            ui,
            &mut state.icons,
            &app.path,
            LIST_ICON_SIZE,
            if selected {
                accent
            } else {
                theme.text_secondary()
            },
        );
        ui.vertical(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&app.name)
                        .strong()
                        .size(12.5)
                        .color(theme.text_primary()),
                )
                .truncate()
                .selectable(false),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{} · {}", app.version, human_bytes(app.bytes)))
                        .size(10.5)
                        .color(theme.text_secondary()),
                )
                .truncate()
                .selectable(false),
            );
        });
    });

    if response.clicked() {
        state.selected_app_index = Some(index);
        state.app_components.clear();
        state.selected_component_paths.clear();
        state.is_loading_components = true;
        *action = AppUninstallerAction::SelectApp(index);
    }
}
