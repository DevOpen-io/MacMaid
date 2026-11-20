use eframe::egui;
use macmaid_gui::MacMaidGuiApp;

fn main() -> eframe::Result<()> {
    if let Err(error) = macmaid_core::cleaner::require_normal_user() {
        eprintln!("macmaid: {error}");
        std::process::exit(2);
    }

    let native_options = eframe::NativeOptions {
        viewport: {
            let viewport = egui::ViewportBuilder::default()
                .with_inner_size([1180.0, 790.0])
                .with_min_inner_size([960.0, 640.0])
                .with_app_id("io.devopen.macmaid")
                .with_title("MacMaid")
                .with_active(true)
                .with_resizable(true);
            match macmaid_gui::branding::viewport_icon() {
                Some(icon) => viewport.with_icon(icon),
                None => viewport,
            }
        },
        renderer: eframe::Renderer::Wgpu,
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "MacMaid",
        native_options,
        Box::new(|cc| {
            macmaid_gui::fonts::install_macos_fonts(&cc.egui_ctx);
            Ok(Box::new(MacMaidGuiApp::new()))
        }),
    )
}
