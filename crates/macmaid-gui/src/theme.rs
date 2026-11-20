use eframe::egui::{self, Color32, CornerRadius, Stroke, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(28, 28, 30),
            Self::Light => Color32::from_rgb(242, 242, 247),
        }
    }

    pub fn sidebar_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(20, 20, 22),
            Self::Light => Color32::from_rgb(232, 233, 238),
        }
    }

    pub fn card_bg(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(38, 38, 42),
            Self::Light => Color32::from_rgb(255, 255, 255),
        }
    }

    /// Hairline used only for controls that need a visible boundary. Card surfaces never use
    /// it; they rely on their fill instead. `Color32` is premultiplied and egui blends it as
    /// `src + dst * (1 - alpha)`, so every channel has to stay at or below the alpha value.
    /// Building the stroke from opaque white produced a near-white outline.
    pub fn hairline(&self) -> Stroke {
        match self {
            Self::Dark => Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(14, 14, 14, 14)),
            Self::Light => Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(0, 0, 0, 16)),
        }
    }

    /// Subtle hover wash for borderless list rows.
    pub fn hover_fill(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            Self::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 8),
        }
    }

    pub fn text_primary(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(245, 245, 247),
            Self::Light => Color32::from_rgb(28, 28, 30),
        }
    }

    pub fn text_secondary(&self) -> Color32 {
        match self {
            Self::Dark => Color32::from_rgb(142, 142, 147),
            Self::Light => Color32::from_rgb(110, 110, 115),
        }
    }

    pub fn accent(&self) -> Color32 {
        Color32::from_rgb(10, 132, 255) // Apple Accent Blue
    }

    pub fn success(&self) -> Color32 {
        Color32::from_rgb(48, 209, 88)
    }

    pub fn warning(&self) -> Color32 {
        Color32::from_rgb(255, 159, 10)
    }

    pub fn danger(&self) -> Color32 {
        Color32::from_rgb(255, 69, 58)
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
