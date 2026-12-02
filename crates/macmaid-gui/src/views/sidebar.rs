//! The Pure sidebar: flat monochrome navigation rows, uppercase group headings, a thin
//! selection indicator, the original logo and the real disk capacity at the bottom.

use crate::icons::Icon;
use crate::theme::{metrics, space, text, ThemeMode};
use eframe::egui::{
    self, Color32, CornerRadius, RichText, Sense, Stroke, StrokeKind, TextureHandle,
};
use macmaid_core::i18n::{translate, Language};

pub const SIDEBAR_WIDTH: f32 = 204.0;
const NAV_ICON_SIZE: f32 = 15.0;
const NAV_ICON_INSET: f32 = 9.0;
const NAV_TEXT_INSET: f32 = 32.0;
const BRAND_LOGO_SIZE: f32 = 28.0;
const SELECTION_BAR_WIDTH: f32 = 2.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarDiskSummary {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NavTab {
    SmartClean,
    AppUninstaller,
    ProjectPurge,
    DeveloperStorage,
    MemoryManagement,
    StorageTreemap,
    DuplicateFinder,
    LargeFiles,
    SmartDownloads,
    HealthDoctor,
    BrowserPrivacy,
    History,
    Settings,
}

const CLEANUP_TABS: &[NavTab] = &[
    NavTab::SmartClean,
    NavTab::AppUninstaller,
    NavTab::ProjectPurge,
    NavTab::DeveloperStorage,
];

const ANALYSIS_TABS: &[NavTab] = &[
    NavTab::MemoryManagement,
    NavTab::StorageTreemap,
    NavTab::DuplicateFinder,
    NavTab::LargeFiles,
    NavTab::SmartDownloads,
    NavTab::BrowserPrivacy,
];

const SYSTEM_TABS: &[NavTab] = &[NavTab::HealthDoctor, NavTab::History, NavTab::Settings];

impl NavTab {
    pub fn title(self, language: Language) -> &'static str {
        translate(
            match self {
                Self::SmartClean => "Smart Clean",
                Self::AppUninstaller => "App Uninstaller",
                Self::ProjectPurge => "Project Purge",
                Self::DeveloperStorage => "Developer Storage",
                Self::MemoryManagement => "Memory & CPU",
                Self::StorageTreemap => "Storage Treemap",
                Self::DuplicateFinder => "Duplicate Finder",
                Self::LargeFiles => "Large & Old Files",
                Self::SmartDownloads => "Smart Downloads",
                Self::HealthDoctor => "Health & Doctor",
                Self::BrowserPrivacy => "Browser Privacy",
                Self::History => "History & Recovery",
                Self::Settings => "Settings",
            },
            language,
        )
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::SmartClean => Icon::Clean,
            Self::AppUninstaller => Icon::Uninstall,
            Self::ProjectPurge => Icon::Purge,
            Self::DeveloperStorage => Icon::Developer,
            Self::MemoryManagement => Icon::Memory,
            Self::StorageTreemap => Icon::Treemap,
            Self::DuplicateFinder => Icon::Duplicates,
            Self::LargeFiles => Icon::LargeFiles,
            Self::SmartDownloads => Icon::Downloads,
            Self::HealthDoctor => Icon::Doctor,
            Self::BrowserPrivacy => Icon::Browser,
            Self::History => Icon::History,
            Self::Settings => Icon::Settings,
        }
    }
}

/// Sidebar sections in presentation order. Every [`NavTab`] appears exactly once.
pub fn navigation_groups() -> [(&'static str, &'static [NavTab]); 3] {
    [
        ("Cleanup", CLEANUP_TABS),
        ("Analysis", ANALYSIS_TABS),
        ("System", SYSTEM_TABS),
    ]
}

pub fn navigation_tabs() -> impl Iterator<Item = NavTab> {
    navigation_groups()
        .into_iter()
        .flat_map(|(_, tabs)| tabs.iter().copied())
}

/// Stable id so keyboard focus and arrows can target a sidebar row.
pub fn nav_row_id(tab: NavTab) -> egui::Id {
    egui::Id::new(("macmaid_sidebar_nav", tab as usize))
}

pub fn render_sidebar(
    ui: &mut egui::Ui,
    current_tab: &mut NavTab,
    language: Language,
    theme_mode: &mut ThemeMode,
    logo: Option<&TextureHandle>,
) {
    render_sidebar_with_status(ui, current_tab, language, theme_mode, logo, None);
}

pub fn render_sidebar_with_status(
    ui: &mut egui::Ui,
    current_tab: &mut NavTab,
    language: Language,
    theme_mode: &mut ThemeMode,
    logo: Option<&TextureHandle>,
    disk_summary: Option<&SidebarDiskSummary>,
) {
    ui.add_space(space::MD);
    ui.horizontal(|ui| {
        brand_mark(ui, theme_mode, logo);
        ui.add_space(space::SM);
        ui.vertical(|ui| {
            ui.label(
                RichText::new("MacMaid")
                    .size(17.0)
                    .strong()
                    .color(theme_mode.text_primary()),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(translate("Local system utility", language))
                        .size(text::META)
                        .color(theme_mode.text_secondary()),
                )
                .truncate(),
            );
        });
    });

    ui.add_space(space::MD);

    // The navigation scrolls inside the space above a pinned footer. Splitting the panel first
    // means the footer can never overlap the last row; a window too short for all 13 modules
    // shows a permanent scrollbar instead of hiding an entry or clipping it under the footer.
    let (content_rect, footer_rect) = crate::views::widgets::split_footer(ui, 64.0);
    // A short window tightens the rows so all 13 modules stay on screen; a normal window keeps
    // the reference row height.
    let row_height = if ui.ctx().screen_rect().height() < 700.0 {
        28.0
    } else {
        metrics::NAV_ROW_HEIGHT
    };

    ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("sidebar_navigation")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, false])
            .max_height(content_rect.height())
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (group, tabs) in navigation_groups() {
                    if group != "Cleanup" {
                        ui.add_space(4.0);
                    }
                    ui.add_space(1.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(translate(group, language).to_uppercase())
                                .size(10.0)
                                .strong()
                                .color(theme_mode.text_secondary()),
                        )
                        .truncate(),
                    );
                    ui.add_space(1.0);
                    for tab in tabs {
                        nav_row(ui, current_tab, *tab, language, theme_mode, row_height);
                    }
                }
                if let Some(disk) = disk_summary {
                    ui.add_space(space::MD);
                    separator_rule(ui, theme_mode);
                    ui.add_space(space::MD);
                    disk_summary_widget(ui, theme_mode, language, disk);
                    ui.add_space(space::SM);
                }
            });
    });

    ui.scope_builder(egui::UiBuilder::new().max_rect(footer_rect), |ui| {
        ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
            separator_rule(ui, theme_mode);
            ui.add_space(space::SM);
            appearance_toggle(ui, language, theme_mode);
        });
    });
}

fn separator_rule(ui: &mut egui::Ui, theme: &ThemeMode) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), theme.separator_color());
}

fn appearance_toggle(ui: &mut egui::Ui, language: Language, theme_mode: &mut ThemeMode) {
    let (icon_kind, label, next) = match theme_mode {
        ThemeMode::Dark => (Icon::Sun, "Light", ThemeMode::Light),
        ThemeMode::Light => (Icon::Moon, "Dark", ThemeMode::Dark),
    };
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, metrics::NAV_ROW_HEIGHT), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme_mode.hover_fill());
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.left() + NAV_ICON_INSET + NAV_ICON_SIZE / 2.0,
            rect.center().y,
        ),
        egui::vec2(NAV_ICON_SIZE, NAV_ICON_SIZE),
    );
    crate::icons::paint_icon(
        ui.painter(),
        icon_rect,
        icon_kind,
        theme_mode.text_secondary(),
    );
    ui.painter().text(
        egui::pos2(rect.left() + NAV_TEXT_INSET, rect.center().y),
        egui::Align2::LEFT_CENTER,
        translate(label, language),
        egui::FontId::proportional(text::NAV),
        theme_mode.text_secondary(),
    );
    if response.clicked() {
        *theme_mode = next;
    }
}

fn disk_summary_widget(
    ui: &mut egui::Ui,
    theme: &ThemeMode,
    language: Language,
    disk: &SidebarDiskSummary,
) {
    let frac = if disk.total_bytes > 0 {
        (disk.used_bytes as f32 / disk.total_bytes as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ui.horizontal(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new(translate("Mac Storage", language))
                    .size(text::META)
                    .strong()
                    .color(theme.text_primary()),
            )
            .truncate(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{}%", (frac * 100.0).round() as u32))
                    .size(text::META)
                    .color(theme.text_secondary()),
            );
        });
    });
    ui.add_space(6.0);
    let width = ui.available_width().max(24.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 6.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), theme.separator_color());
    let fill_width = (rect.width() * frac).max(3.0).min(rect.width());
    ui.painter().rect_filled(
        egui::Rect::from_min_size(rect.min, egui::vec2(fill_width, rect.height())),
        CornerRadius::same(3),
        if frac >= 0.9 {
            theme.danger()
        } else {
            theme.accent()
        },
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{} {}",
                    macmaid_core::system::human_bytes(disk.used_bytes),
                    translate("used", language)
                ))
                .size(10.0)
                .color(theme.text_secondary()),
            )
            .truncate(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(macmaid_core::system::human_bytes(disk.total_bytes))
                    .size(10.0)
                    .color(theme.text_secondary()),
            );
        });
    });
}

fn brand_mark(ui: &mut egui::Ui, theme: &ThemeMode, logo: Option<&TextureHandle>) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(BRAND_LOGO_SIZE, BRAND_LOGO_SIZE), Sense::hover());
    match logo {
        Some(texture) => {
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            crate::icons::paint_icon(ui.painter(), rect, Icon::Clean, theme.text_primary());
        }
    }
}

fn nav_row(
    ui: &mut egui::Ui,
    current_tab: &mut NavTab,
    tab: NavTab,
    language: Language,
    theme_mode: &ThemeMode,
    row_height: f32,
) {
    let selected = *current_tab == tab;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, row_height), Sense::hover());
    let response = ui.interact(rect, nav_row_id(tab), Sense::click());
    let title = tab.title(language);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            title,
        )
    });

    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), theme_mode.selected_surface());
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(SELECTION_BAR_WIDTH, rect.height())),
            CornerRadius::same(0),
            theme_mode.accent(),
        );
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), theme_mode.hover_fill());
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, theme_mode.accent()),
            StrokeKind::Inside,
        );
    }

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.left() + NAV_ICON_INSET + NAV_ICON_SIZE / 2.0,
            rect.center().y,
        ),
        egui::vec2(NAV_ICON_SIZE, NAV_ICON_SIZE),
    );
    crate::icons::paint_icon(
        ui.painter(),
        icon_rect,
        tab.icon(),
        if selected {
            theme_mode.text_primary()
        } else {
            theme_mode.text_secondary()
        },
    );

    let text_color = if selected {
        theme_mode.text_primary()
    } else {
        theme_mode.text_secondary()
    };
    let mut font = egui::FontId::proportional(text::NAV);
    if selected {
        font.size += 0.2;
    }
    let galley = egui::WidgetText::from(RichText::new(title).font(font).color(text_color))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.right() - space::SM - (rect.left() + NAV_TEXT_INSET)).max(0.0),
            egui::TextStyle::Body,
        );
    ui.painter().galley(
        egui::pos2(
            rect.left() + NAV_TEXT_INSET,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text_color,
    );

    if response.clicked() {
        *current_tab = tab;
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}
