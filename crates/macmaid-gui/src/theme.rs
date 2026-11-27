use eframe::egui::{self, Color32, CornerRadius, Stroke, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    /// Solid window colour behind the painted backdrop (see `effects::paint_backdrop`).
    pub fn bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(12, 11, 28),
            Self::Light => Color32::from_rgb(240, 240, 252),
        }
    }

    /// Frosted sidebar laid over the backdrop.
    pub fn sidebar_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(6, 6, 18, 150),
            Self::Light => Color32::from_rgba_unmultiplied(255, 255, 255, 150),
        }
    }

    /// Glass card surface: translucent, so the module backdrop shows through.
    pub fn card_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(170, 160, 255, 7),
            Self::Light => Color32::from_rgba_unmultiplied(255, 255, 255, 196),
        }
    }

    /// Secondary inset card surface for grouped controls, nested tiles, and disk widgets.
    pub fn elevated_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(170, 160, 255, 6),
            Self::Light => Color32::from_rgba_unmultiplied(228, 228, 250, 200),
        }
    }

    /// Opaque surface for popups and the review modal, which must stay readable over anything.
    pub fn popup_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(24, 21, 46),
            Self::Light => Color32::from_rgb(252, 252, 255),
        }
    }

    /// Soft drop shadow under glass cards.
    pub fn card_shadow(&self) -> egui::Shadow {
        egui::Shadow {
            offset: [0, 6],
            blur: 22,
            spread: 0,
            color: match self {
                Self::Dark => Color32::from_black_alpha(70),
                Self::Light => Color32::from_rgba_unmultiplied(70, 60, 140, 22),
            },
        }
    }

    /// Subtle translucent pill surface for category chips and status metadata.
    pub fn surface_subtle(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(200, 190, 255, 8),
            Self::Light => Color32::from_rgba_unmultiplied(15, 23, 42, 12),
        }
    }

    /// Hairline used only for controls that need a visible boundary. Card surfaces never use
    /// it; they rely on their fill instead. `Color32` is premultiplied and egui blends it as
    /// `src + dst * (1 - alpha)`, so every channel has to stay at or below the alpha value.
    pub fn hairline(&self) -> Stroke {
        match self {
            Self::Dark => Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(18, 18, 18, 22)),
            Self::Light => Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(0, 0, 0, 18)),
        }
    }

    /// Subtle hover wash for borderless list rows.
    pub fn hover_fill(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(200, 190, 255, 7),
            Self::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 9),
        }
    }

    pub fn text_primary(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(245, 246, 250),
            Self::Light => Color32::from_rgb(24, 26, 33),
        }
    }

    pub fn text_secondary(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(166, 162, 196),
            Self::Light => Color32::from_rgb(102, 107, 122),
        }
    }

    pub fn accent(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(64, 146, 255),
            Self::Light => Color32::from_rgb(0, 122, 255),
        }
    }

    pub fn success(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(48, 209, 88),
            Self::Light => Color32::from_rgb(36, 161, 72),
        }
    }

    pub fn warning(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(255, 159, 10),
            Self::Light => Color32::from_rgb(217, 119, 6),
        }
    }

    pub fn danger(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(255, 69, 58),
            Self::Light => Color32::from_rgb(220, 38, 38),
        }
    }

    pub fn teal(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(48, 176, 199),
            Self::Light => Color32::from_rgb(0, 145, 174),
        }
    }

    pub fn indigo(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(94, 92, 230),
            Self::Light => Color32::from_rgb(88, 86, 214),
        }
    }

    pub fn purple(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(191, 90, 242),
            Self::Light => Color32::from_rgb(168, 70, 224),
        }
    }

    pub fn pink(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(255, 55, 95),
            Self::Light => Color32::from_rgb(225, 29, 72),
        }
    }

    pub fn corner_radius_sm(&self) -> CornerRadius {
        CornerRadius::same(6)
    }

    pub fn corner_radius_md(&self) -> CornerRadius {
        CornerRadius::same(14)
    }

    pub fn corner_radius_lg(&self) -> CornerRadius {
        CornerRadius::same(18)
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = match self {
            Self::Dark => egui::Visuals::dark(),
            Self::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = self.bg();
        visuals.window_fill = self.popup_bg();
        visuals.extreme_bg_color = self.sidebar_bg();
        visuals.faint_bg_color = self.elevated_bg();
        visuals.selection.bg_fill = self.accent().gamma_multiply(0.35);
        visuals.selection.stroke = Stroke::new(1.0_f32, self.accent());
        visuals.hyperlink_color = self.accent();
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.menu_corner_radius = CornerRadius::same(8);
        visuals.widgets.noninteractive.bg_stroke = self.hairline();
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        // Default buttons, checkboxes and chips use tinted glass instead of egui's grey.
        let (rest, hover, press) = match self {
            Self::Dark => (
                Color32::from_rgba_unmultiplied(200, 190, 255, 16),
                Color32::from_rgba_unmultiplied(200, 190, 255, 30),
                Color32::from_rgba_unmultiplied(200, 190, 255, 42),
            ),
            Self::Light => (
                Color32::from_rgba_unmultiplied(110, 100, 210, 46),
                Color32::from_rgba_unmultiplied(110, 100, 210, 70),
                Color32::from_rgba_unmultiplied(110, 100, 210, 96),
            ),
        };
        visuals.widgets.inactive.weak_bg_fill = rest;
        visuals.widgets.inactive.bg_fill = rest;
        visuals.widgets.hovered.weak_bg_fill = hover;
        visuals.widgets.hovered.bg_fill = hover;
        visuals.widgets.active.weak_bg_fill = press;
        visuals.widgets.active.bg_fill = press;
        visuals.widgets.inactive.fg_stroke.color = self.text_primary();
        visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
        visuals.widgets.active.corner_radius = CornerRadius::same(8);
        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(7.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size.y = 24.0;
        style
            .text_styles
            .insert(TextStyle::Body, egui::FontId::proportional(13.0));
        style
            .text_styles
            .insert(TextStyle::Button, egui::FontId::proportional(12.5));
        style
            .text_styles
            .insert(TextStyle::Small, egui::FontId::proportional(10.5));
        style
            .text_styles
            .insert(TextStyle::Heading, egui::FontId::proportional(21.0));
        ctx.set_style(style);
    }
}
