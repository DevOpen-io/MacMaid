use crate::icons::{icon, paint_icon_badge, Icon};
use crate::theme::ThemeMode;
use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke, StrokeKind, TextureHandle};
use macmaid_core::i18n::{translate, Language};

pub const SIDEBAR_WIDTH: f32 = 236.0;
const NAV_ROW_HEIGHT: f32 = 32.0;
const NAV_BADGE_SIZE: f32 = 22.0;
const NAV_ICON_INSET: f32 = 8.0;
const NAV_TEXT_INSET: f32 = 38.0;
const NAV_TEXT_TRAILING_GAP: f32 = 8.0;
const BRAND_LOGO_SIZE: f32 = 38.0;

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

    /// CleanMyMac-inspired semantic accent color for each module's icon badge and header.
    /// The module's identity colour: the start of its gradient.
    pub fn accent_color(self, theme: &ThemeMode) -> Color32 {
        crate::effects::module_gradient(self, theme).0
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
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        brand_tile(ui, theme_mode, logo);
        ui.add_space(9.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("MacMaid")
                        .size(17.5)
                        .strong()
                        .color(theme_mode.text_primary()),
                );
                egui::Frame::NONE
                    .fill(theme_mode.accent().gamma_multiply(0.18))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(5, 1))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("v{}", macmaid_core::VERSION))
                                .size(9.5)
                                .strong()
                                .color(theme_mode.accent()),
                        );
                    });
            });
            ui.add(
                egui::Label::new(
                    RichText::new(translate("Mac Cleaner", language))
                        .size(10.5)
                        .color(theme_mode.text_secondary()),
                )
                .truncate(),
            );
        });
    });

    ui.add_space(16.0);

    let footer_reserve = if disk_summary.is_some() { 152.0 } else { 52.0 };
    let navigation_height = (ui.available_height() - footer_reserve).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("sidebar_navigation")
        .auto_shrink([false, false])
        .max_height(navigation_height)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (group, tabs) in navigation_groups() {
                ui.label(
                    RichText::new(translate(group, language).to_uppercase())
                        .size(9.5)
                        .strong()
                        .color(theme_mode.text_secondary()),
                );
                for tab in tabs {
                    nav_row(ui, current_tab, *tab, language, theme_mode);
                }
                ui.add_space(6.0);
            }
        });

    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
        ui.add_space(10.0);
        appearance_toggle(ui, language, theme_mode);
        if let Some(disk) = disk_summary {
            ui.add_space(6.0);
            disk_summary_widget(ui, theme_mode, language, disk);
        }
        ui.separator();
    });
}

fn appearance_toggle(ui: &mut egui::Ui, language: Language, theme_mode: &mut ThemeMode) {
    let (icon_kind, label, next) = match theme_mode {
        ThemeMode::Dark => (Icon::Sun, "Light", ThemeMode::Light),
        ThemeMode::Light => (Icon::Moon, "Dark", ThemeMode::Dark),
    };
    let text = format!(
        "    {} · {}",
        translate("Appearance", language),
        translate(label, language)
    );
    let response = ui.add_sized(
        [ui.available_width(), 28.0],
        egui::Button::new(
            RichText::new(text)
                .size(11.0)
                .color(theme_mode.text_primary()),
        )
        .fill(theme_mode.elevated_bg())
        .corner_radius(theme_mode.corner_radius_sm()),
    );
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(response.rect.left() + 10.0, response.rect.center().y - 7.0),
        egui::vec2(14.0, 14.0),
    );
    crate::icons::paint_icon(ui.painter(), icon_rect, icon_kind, theme_mode.accent());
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
    let bar_color = if frac >= 0.85 {
        theme.danger()
    } else if frac >= 0.7 {
        theme.warning()
    } else {
        theme.teal()
    };

    egui::Frame::NONE
        .fill(theme.elevated_bg())
        .corner_radius(theme.corner_radius_sm())
        .inner_margin(egui::Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.horizontal(|ui| {
                    icon(ui, Icon::HardDrive, bar_color, 13.0);
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(translate("Mac Storage", language))
                                .size(10.5)
                                .strong()
                                .color(theme.text_primary()),
                        )
                        .truncate(),
                    );
                });
                ui.add_space(4.0);
                let width = ui.available_width().max(24.0);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(3), theme.bg());
                let fill_width = (rect.width() * frac).max(4.0).min(rect.width());
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(rect.min, egui::vec2(fill_width, rect.height())),
                    CornerRadius::same(3),
                    bar_color,
                );
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!(
                            "{} {}",
                            macmaid_core::system::human_bytes(disk.available_bytes),
                            translate("Free", language)
                        ))
                        .size(10.0)
                        .color(theme.text_secondary()),
                    )
                    .truncate(),
                );
            });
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

    let (gradient_start, gradient_end) = crate::effects::module_gradient(tab, theme_mode);
    let hover =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    if selected {
        // Selected row: a glowing gradient pill in the module's colours.
        crate::effects::rect_glow(ui.painter(), rect, 10.0, gradient_start, 0.35);
        crate::effects::gradient_rounded_rect(
            ui.painter(),
            rect,
            10.0,
            gradient_start.gamma_multiply(0.55),
            gradient_end.gamma_multiply(0.30),
        );
    } else if hover > 0.0 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(10),
            theme_mode.hover_fill().gamma_multiply(1.6 * hover),
        );
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, theme_mode.accent()),
            StrokeKind::Inside,
        );
    }

    let badge_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.left() + NAV_ICON_INSET,
            rect.center().y - NAV_BADGE_SIZE / 2.0,
        ),
        egui::vec2(NAV_BADGE_SIZE, NAV_BADGE_SIZE),
    );
    // Every badge carries its module gradient, so the sidebar reads as a row of colours.
    crate::effects::gradient_rounded_rect(
        ui.painter(),
        badge_rect,
        7.0,
        gradient_start,
        gradient_end,
    );
    let badge_fg = Color32::WHITE;
    paint_icon_badge(
        ui.painter(),
        badge_rect,
        tab.icon(),
        Color32::TRANSPARENT,
        badge_fg,
    );

    let text_color = if selected {
        theme_mode.text_primary()
    } else {
        lerp_text(theme_mode, hover)
    };
    let text_left = rect.left() + NAV_TEXT_INSET;
    let text_width = (rect.right() - NAV_TEXT_TRAILING_GAP - text_left).max(0.0);
    let galley = egui::WidgetText::from(RichText::new(title).size(12.5).strong().color(text_color))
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
}

/// Unselected row text brightens towards the primary colour while hovered.
fn lerp_text(theme: &ThemeMode, hover: f32) -> Color32 {
    crate::effects::lerp_color(theme.text_secondary(), theme.text_primary(), hover)
}
