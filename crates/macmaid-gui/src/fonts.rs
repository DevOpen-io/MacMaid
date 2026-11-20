//! System typography shared by the desktop app and the developer capture harness.

use eframe::egui;
use std::sync::Arc;

/// Uses the macOS system faces when they are readable, so the app and its screenshots share the
/// same typography. Falls back to the egui default fonts when the files are unavailable.
pub fn install_macos_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
        fonts
            .font_data
            .insert("SF Pro".into(), Arc::new(egui::FontData::from_owned(bytes)));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "SF Pro".into());
    }
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNSMono.ttf") {
        fonts.font_data.insert(
            "SF Mono".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "SF Mono".into());
    }
    ctx.set_fonts(fonts);
}
