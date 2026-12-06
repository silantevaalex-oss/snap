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
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([980.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Snapshot",
        options,
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.style_of(egui::Theme::Dark)).clone();
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.spacing.combo_width = 220.0;
            style.spacing.button_padding = egui::vec2(12.0, 8.0);
            style.spacing.interact_size = egui::vec2(40.0, 32.0);
            style.spacing.indent = 18.0;
            style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.5));
            style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.5));
            style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(24.0));
            style.spacing.window_margin = egui::Margin::same(12);
            style.visuals.panel_fill = egui::Color32::from_rgb(16, 23, 34);
            style.visuals.window_fill = egui::Color32::from_rgb(23, 32, 46);
            style.visuals.faint_bg_color = egui::Color32::from_rgb(29, 41, 57);
            style.visuals.extreme_bg_color = egui::Color32::from_rgb(12, 18, 27);
            style.visuals.selection.bg_fill = egui::Color32::from_rgb(42, 91, 145);
            style.visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(88, 156, 225));
            style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(35, 48, 65);
            style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(57, 73, 94));
            style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(45, 70, 98);
            style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(42, 91, 145);
            style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(91, 139, 190));
            style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(105, 166, 226));
            style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(193, 205, 220));
            cc.egui_ctx.set_visuals(style.visuals.clone());
            cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
            cc.egui_ctx.set_pixels_per_point(1.08);
            Ok(Box::new(app::SnapshotApp::new(cc)))
        }),
    )
}
