mod app;
mod search;

use app::AuralApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Aural")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_resizable(false)
            .with_inner_size([760.0, 130.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Aural",
        native_options,
        Box::new(|_cc| Ok(Box::new(AuralApp::new()))),
    )
}
