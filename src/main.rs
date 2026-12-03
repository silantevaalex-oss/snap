use eframe::egui;
use snapshot::app;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([900.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Snapshot",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let mut style = (*cc.egui_ctx.style()).clone();
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.spacing.button_padding = egui::vec2(10.0, 6.0);
            style.visuals.window_rounding = egui::Rounding::same(8.0);
            style.visuals.menu_rounding = egui::Rounding::same(8.0);
            cc.egui_ctx.set_style(style);
            Ok(Box::new(app::SnapshotApp::new(cc)))
        }),
    )
}
