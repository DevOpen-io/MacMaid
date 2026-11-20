use crate::icons::{icon, Icon};
use crate::theme::ThemeMode;
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, StrokeKind, TextureHandle};
use macmaid_core::i18n::{translate, Language};

pub const SIDEBAR_WIDTH: f32 = 236.0;
const NAV_ROW_HEIGHT: f32 = 32.0;
const NAV_ICON_SIZE: f32 = 16.0;
const NAV_ICON_INSET: f32 = 12.0;
const NAV_TEXT_INSET: f32 = 38.0;
const NAV_TEXT_TRAILING_GAP: f32 = 8.0;
const BRAND_LOGO_SIZE: f32 = 38.0;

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

const TOOL_TABS: &[NavTab] = &[
    NavTab::StorageTreemap,
    NavTab::DuplicateFinder,
    NavTab::LargeFiles,
    NavTab::SmartDownloads,
    NavTab::MemoryManagement,
];

const SYSTEM_TABS: &[NavTab] = &[
    NavTab::HealthDoctor,
    NavTab::BrowserPrivacy,
    NavTab::History,
    NavTab::Settings,
];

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
        ("Tools", TOOL_TABS),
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
    ui.add_space(18.0);
    ui.horizontal(|ui| {
        brand_tile(ui, theme_mode, logo);
        ui.add_space(9.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new("MacMaid")
                    .size(18.0)
                    .strong()
                    .color(theme_mode.text_primary()),
            );
            ui.label(
                RichText::new(format!("v{}", macmaid_core::VERSION))
                    .size(10.5)
                    .color(theme_mode.text_secondary()),
            );
        });
    });

    ui.add_space(22.0);

    let navigation_height = (ui.available_height() - 52.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("sidebar_navigation")
        .auto_shrink([false, false])
        .max_height(navigation_height)
        .show(ui, |ui| {
            for (group, tabs) in navigation_groups() {
                ui.label(
                    RichText::new(translate(group, language).to_uppercase())
                        .size(9.5)
                        .strong()
                        .color(theme_mode.text_secondary()),
                );
                ui.add_space(5.0);
                for tab in tabs {
                    nav_row(ui, current_tab, *tab, language, theme_mode);
                }
                ui.add_space(12.0);
            }
        });

    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let (label, next) = match theme_mode {
                ThemeMode::Dark => ("Light", ThemeMode::Light),
                ThemeMode::Light => ("Dark", ThemeMode::Dark),
            };
            if ui
                .add_sized(
                    [ui.available_width(), 26.0],
                    egui::Button::new(
                        RichText::new(format!(
                            "{} · {}",
                            translate("Appearance", language),
                            translate(label, language)
                        ))
                        .size(11.0),
                    ),
                )
                .clicked()
            {
                *theme_mode = next;
            }
        });
        ui.separator();
    });
}

fn brand_tile(ui: &mut egui::Ui, theme: &ThemeMode, logo: Option<&TextureHandle>) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(BRAND_LOGO_SIZE, BRAND_LOGO_SIZE),
        egui::Sense::hover(),
    );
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
            ui.painter()
                .rect_filled(rect, CornerRadius::same(9), theme.accent());
            let mut logo_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(8.0)));
            icon(&mut logo_ui, Icon::Clean, Color32::WHITE, 22.0);
        }
    }
}

fn nav_row(
    ui: &mut egui::Ui,
    current_tab: &mut NavTab,
    tab: NavTab,
    language: Language,
    theme_mode: &ThemeMode,
) {
    let selected = *current_tab == tab;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, NAV_ROW_HEIGHT), egui::Sense::hover());
    let response = ui.interact(rect, nav_row_id(tab), egui::Sense::click());
    let title = tab.title(language);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            title,
        )
    });

    let fill = if selected {
        theme_mode.accent().gamma_multiply(0.18)
    } else if response.hovered() {
        theme_mode.card_bg()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    if selected {
        let indicator = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.top() + 7.0),
            egui::vec2(3.0, rect.height() - 14.0),
        );
        ui.painter()
            .rect_filled(indicator, CornerRadius::same(2), theme_mode.accent());
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, theme_mode.accent()),
            StrokeKind::Inside,
        );
    }

    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.left() + NAV_ICON_INSET,
            rect.center().y - NAV_ICON_SIZE / 2.0,
        ),
        egui::vec2(NAV_ICON_SIZE, NAV_ICON_SIZE),
    );
    let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    icon(
        &mut icon_ui,
        tab.icon(),
        if selected {
            theme_mode.accent()
        } else {
            theme_mode.text_secondary()
        },
        NAV_ICON_SIZE,
    );

    let text_color = if selected {
        theme_mode.text_primary()
    } else {
        theme_mode.text_secondary()
    };
    let text_left = rect.left() + NAV_TEXT_INSET;
    let text_width = (rect.right() - NAV_TEXT_TRAILING_GAP - text_left).max(0.0);
    let galley = egui::WidgetText::from(RichText::new(title).size(12.5).color(text_color))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            text_width,
            egui::TextStyle::Body,
        );
    ui.painter().galley(
        egui::pos2(text_left, rect.center().y - galley.size().y / 2.0),
        galley,
        text_color,
    );

    if response.clicked() {
        *current_tab = tab;
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.add_space(2.0);
}
