use eframe::egui;
use snapshot::app;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([1024.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Snapshot",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let mut style = (*cc.egui_ctx.style_of(egui::Theme::Dark)).clone();
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 8.0);
            style.visuals.selection.bg_fill = egui::Color32::from_rgb(42, 91, 145);
            style.visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(88, 156, 225));
            cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
            Ok(Box::new(app::SnapshotApp::new(cc)))
        }),
    )
}
