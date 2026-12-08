use eframe::egui;
use snapshot::{app, self_test, balance_snapshot};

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
    if args.first().is_some_and(|arg| arg == "--check-balances") {
        if args.len() != 4 {
            eprintln!("Usage: snapshot.exe --check-balances <input.jsonl> <blockchair.tsv.gz> <output.csv>");
            std::process::exit(2);
        }
        match balance_snapshot::check_jsonl_against_blockchair(
            std::path::Path::new(&args[1]),
            std::path::Path::new(&args[2]),
            std::path::Path::new(&args[3]),
        ) {
            Ok(report) => {
                println!("JSONL records: {}", report.input_records);
                println!("Unique addresses: {}", report.candidate_addresses);
                println!(
                    "Found: {} (non-zero: {}, zero: {})",
                    report.matched_addresses, report.nonzero_addresses, report.zero_addresses
                );
                println!("Not in snapshot: {}", report.missing_addresses);
                println!("Invalid JSONL records: {}", report.invalid_records);
                println!(
                    "Total BTC: {}.{:08}",
                    report.total_satoshis / 100_000_000,
                    report.total_satoshis % 100_000_000
                );
                println!("CSV: {}", args[3]);
                return Ok(());
            }
            Err(error) => {
                eprintln!("BALANCE CHECK FAILED: {error:#}");
                std::process::exit(1);
            }
        }
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Snapshot 2.0");
        println!("  snapshot.exe                 Launch the desktop application");
        println!("  snapshot.exe --test-matching Run the built-in matching self-test");
        println!("  snapshot.exe --check-balances <input.jsonl> <blockchair.tsv.gz> <output.csv>");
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
            style.spacing.item_spacing = egui::vec2(12.0, 9.0);
            style.spacing.combo_width = 240.0;
            style.spacing.button_padding = egui::vec2(14.0, 9.0);
            style.spacing.interact_size = egui::vec2(42.0, 34.0);
            style.spacing.indent = 20.0;
            style.spacing.window_margin = egui::Margin::same(16);
            style.spacing.menu_margin = egui::Margin::same(10);
            style.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            style.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
            style.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.5));
            style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(25.0));
            style.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(13.5));
            style.visuals.dark_mode = true;
            style.visuals.panel_fill = egui::Color32::from_rgb(15, 22, 33);
            style.visuals.window_fill = egui::Color32::from_rgb(22, 31, 45);
            style.visuals.faint_bg_color = egui::Color32::from_rgb(28, 40, 56);
            style.visuals.extreme_bg_color = egui::Color32::from_rgb(10, 16, 25);
            style.visuals.selection.bg_fill = egui::Color32::from_rgb(39, 91, 145);
            style.visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(105, 169, 229));
            style.visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(22, 32, 46);
            style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(43, 58, 78));
            style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(202, 215, 231));
            style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(31, 45, 63);
            style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(27, 39, 55);
            style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(52, 69, 92));
            style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(193, 207, 225));
            style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(42, 65, 91);
            style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(83, 132, 184));
            style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(238, 245, 253));
            style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(38, 87, 139);
            style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(105, 166, 226));
            style.visuals.widgets.open.bg_fill = egui::Color32::from_rgb(35, 56, 79);
            style.visuals.window_corner_radius = egui::CornerRadius::same(10);
            style.visuals.menu_corner_radius = egui::CornerRadius::same(8);
            style.visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(7);
            style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(7);
            style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(7);
            style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(7);
            cc.egui_ctx.set_visuals(style.visuals.clone());
            cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
            cc.egui_ctx.set_pixels_per_point(1.08);
            Ok(Box::new(app::SnapshotApp::new(cc)))
        }),
    )
}
