use eframe::egui::{self, Color32, CornerRadius, Stroke, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(22, 24, 31),
            Self::Light => Color32::from_rgb(243, 244, 248),
        }
    }

    pub fn sidebar_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(17, 19, 25),
            Self::Light => Color32::from_rgb(234, 236, 243),
        }
    }

    pub fn card_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(32, 35, 45),
            Self::Light => Color32::from_rgb(255, 255, 255),
        }
    }

    /// Secondary inset card surface for grouped controls, nested tiles, and disk widgets.
    pub fn elevated_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(41, 45, 58),
            Self::Light => Color32::from_rgb(245, 246, 251),
        }
    }

    /// Subtle translucent pill surface for category chips and status metadata.
    pub fn surface_subtle(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 16),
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
            Self::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 12),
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
            Self::Dark => Color32::from_rgb(146, 151, 166),
            Self::Light => Color32::from_rgb(102, 107, 122),
        }
    }

    pub fn accent(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(10, 132, 255),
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
        CornerRadius::same(10)
    }

    pub fn corner_radius_lg(&self) -> CornerRadius {
        CornerRadius::same(14)
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = match self {
            Self::Dark => egui::Visuals::dark(),
            Self::Light => egui::Visuals::light(),
        };
        visuals.panel_fill = self.bg();
        visuals.window_fill = self.card_bg();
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
        visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
        visuals.widgets.active.corner_radius = CornerRadius::same(6);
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
