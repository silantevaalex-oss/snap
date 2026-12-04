use eframe::egui;
use snapshot::{app, self_test};

fn main() -> eframe::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "--test-matching" || arg == "test-matching") {
        println!("Snapshot — deterministic matching self-test");
        if let Err(error) = self_test::run_matching_self_test() {
            eprintln!("MATCHING SELF-TEST: FAIL — {error:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Snapshot 2.0");
        println!("  snapshot.exe                 Launch the desktop application");
        println!("  snapshot.exe --test-matching Run the built-in matching self-test");
        return Ok(());
    }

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
