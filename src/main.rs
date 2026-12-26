use eframe::egui;
use nexus::app::NexusApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 700.0])
            .with_min_inner_size([760.0, 560.0])
            .with_title("NEXUS 3.0"),
        ..Default::default()
    };

    eframe::run_native(
        "NEXUS 3.0",
        options,
        Box::new(|cc| Ok(Box::new(NexusApp::new(cc)))),
    )
}
