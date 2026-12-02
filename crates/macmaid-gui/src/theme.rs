//! The Pure design system: monochrome tokens, spacing and typography.
//!
//! Every screen draws from these values, so no view hard-codes a colour, radius or font size.
//! The palette is deliberately monochrome; semantic colour is reserved for errors, warnings,
//! destructive actions and safety states.

use eframe::egui::{self, Color32, CornerRadius, Stroke, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// Logical-point spacing scale. Layout code composes these instead of inventing gaps.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const XXL: f32 = 24.0;
    pub const SECTION: f32 = 32.0;
    pub const PAGE: f32 = 40.0;
}

/// Typography scale in logical points.
pub mod text {
    pub const PAGE_TITLE: f32 = 27.0;
    pub const METRIC: f32 = 48.0;
    pub const METRIC_UNIT: f32 = 22.0;
    pub const SECTION: f32 = 14.0;
    pub const BODY: f32 = 13.0;
    pub const NAV: f32 = 12.5;
    pub const DESCRIPTION: f32 = 11.5;
    pub const META: f32 = 10.5;
}

/// Fixed shell geometry. Views adapt to the window, these are the reference targets.
pub mod metrics {
    pub const NAV_ROW_HEIGHT: f32 = 32.0;
    pub const LIST_ROW_HEIGHT: f32 = 52.0;
    pub const HEADER_HEIGHT: f32 = 52.0;
    pub const FOOTER_HEIGHT: f32 = 65.0;
    pub const CONTENT_PADDING_X: f32 = 36.0;
    pub const CONTENT_PADDING_Y: f32 = 28.0;
    pub const MODAL_MAX_WIDTH: f32 = 560.0;
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// Window and content background.
    pub fn bg(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0x16, 0x16, 0x16),
            Self::Light => Color32::from_rgb(0xFD, 0xFD, 0xFC),
        }
    }

    /// Sidebar background. Pure keeps it identical to the content background and separates the
    /// two with a single hairline.
    pub fn sidebar_bg(self) -> Color32 {
        self.bg()
    }

    /// Grouped surface inside a page (hero panel, nested block).
    pub fn card_bg(self) -> Color32 {
        self.subtle_surface()
    }

    /// Secondary inset surface.
    pub fn elevated_bg(self) -> Color32 {
        self.subtle_surface()
    }

    /// Opaque surface for popups and the review modal.
    pub fn popup_bg(self) -> Color32 {
        self.bg()
    }

    pub fn subtle_surface(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0x20, 0x20, 0x20),
            Self::Light => Color32::from_rgb(0xF2, 0xF2, 0xEF),
        }
    }

    pub fn selected_surface(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0x29, 0x29, 0x29),
            Self::Light => Color32::from_rgb(0xEE, 0xEE, 0xEB),
        }
    }

    /// Alias kept for rows that used the older token name.
    pub fn surface_subtle(self) -> Color32 {
        self.subtle_surface()
    }

    pub fn separator_color(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0x30, 0x30, 0x30),
            Self::Light => Color32::from_rgb(0xE6, 0xE6, 0xE3),
        }
    }

    /// One-pixel separator stroke. Premultiplied at low alpha so it reads as a quiet rule instead
    /// of an outlined box, which is how the Pure shell separates every region.
    pub fn hairline(self) -> Stroke {
        match self {
            Self::Dark => Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(28, 28, 28, 28)),
            Self::Light => Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(23, 23, 23, 23)),
        }
    }

    pub fn hover_fill(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            Self::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 8),
        }
    }

    pub fn text_primary(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0xEE, 0xEE, 0xEE),
            Self::Light => Color32::from_rgb(0x23, 0x23, 0x23),
        }
    }

    pub fn text_secondary(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0xA0, 0xA0, 0xA0),
            Self::Light => Color32::from_rgb(0x73, 0x73, 0x73),
        }
    }

    /// The single accent of the interface: selection, focus and inline emphasis.
    pub fn accent(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0xE8, 0xE8, 0xE8),
            Self::Light => Color32::from_rgb(0x24, 0x24, 0x24),
        }
    }

    /// Filled primary button background.
    pub fn primary_fill(self) -> Color32 {
        self.accent()
    }

    /// Text on a filled primary button.
    pub fn primary_text(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0x16, 0x16, 0x16),
            Self::Light => Color32::WHITE,
        }
    }

    /// Semantic colours. These are the only non-monochrome values, and they exist so a warning,
    /// an error or a destructive action can never be mistaken for neutral chrome.
    pub fn success(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0x5F, 0xBF, 0x8A),
            Self::Light => Color32::from_rgb(0x2F, 0x7D, 0x4F),
        }
    }

    pub fn warning(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0xE0, 0xA4, 0x58),
            Self::Light => Color32::from_rgb(0xA9, 0x66, 0x1A),
        }
    }

    pub fn danger(self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(0xF0, 0x74, 0x6A),
            Self::Light => Color32::from_rgb(0xB4, 0x37, 0x2E),
        }
    }

    pub fn corner_radius_sm(self) -> CornerRadius {
        CornerRadius::same(4)
    }

    pub fn corner_radius_md(self) -> CornerRadius {
        CornerRadius::same(6)
    }

    pub fn corner_radius_lg(self) -> CornerRadius {
        CornerRadius::same(8)
    }

    pub fn apply(self, ctx: &egui::Context) {
        let mut visuals = match self {
            Self::Dark => egui::Visuals::dark(),
            Self::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = self.bg();
        visuals.window_fill = self.popup_bg();
        visuals.extreme_bg_color = self.subtle_surface();
        visuals.faint_bg_color = self.subtle_surface();
        visuals.selection.bg_fill = self.selected_surface();
        visuals.selection.stroke = Stroke::new(1.0_f32, self.accent());
        visuals.hyperlink_color = self.text_primary();
        visuals.window_corner_radius = CornerRadius::same(8);
        visuals.menu_corner_radius = CornerRadius::same(6);
        visuals.window_stroke = self.hairline();
        visuals.widgets.noninteractive.bg_stroke = self.hairline();
        visuals.widgets.noninteractive.fg_stroke.color = self.text_primary();
        // Secondary controls carry one hairline, like the reference's outline buttons. Filled
        // primary and destructive actions set their own fill and stroke, so they stay filled.
        visuals.widgets.inactive.bg_stroke = self.hairline();
        visuals.widgets.hovered.bg_stroke = self.hairline();
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_fill = self.subtle_surface();
        visuals.widgets.hovered.weak_bg_fill = self.hover_fill();
        visuals.widgets.hovered.bg_fill = self.selected_surface();
        visuals.widgets.active.weak_bg_fill = self.selected_surface();
        visuals.widgets.active.bg_fill = self.selected_surface();
        visuals.widgets.inactive.fg_stroke.color = self.text_primary();
        visuals.widgets.hovered.fg_stroke.color = self.text_primary();
        visuals.widgets.active.fg_stroke.color = self.text_primary();
        visuals.widgets.inactive.corner_radius = self.corner_radius_sm();
        visuals.widgets.hovered.corner_radius = self.corner_radius_sm();
        visuals.widgets.active.corner_radius = self.corner_radius_sm();
        visuals.widgets.open.corner_radius = self.corner_radius_sm();
        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(space::SM, space::SM);
        style.spacing.button_padding = egui::vec2(space::MD, 6.0);
        style.spacing.interact_size.y = 22.0;
        style
            .text_styles
            .insert(TextStyle::Body, egui::FontId::proportional(text::BODY));
        style
            .text_styles
            .insert(TextStyle::Button, egui::FontId::proportional(text::NAV));
        style
            .text_styles
            .insert(TextStyle::Small, egui::FontId::proportional(text::META));
        style.text_styles.insert(
            TextStyle::Heading,
            egui::FontId::proportional(text::PAGE_TITLE),
        );
        ctx.set_style(style);
    }
}
