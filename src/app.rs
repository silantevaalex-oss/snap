use eframe::egui;
use std::path::PathBuf;

use crate::generator::{self, BATCH_SIZE};

pub struct NexusApp {
    output_dir: String,
    status: String,
    last_file: Option<PathBuf>,
    generated_batches: u64,
}

impl NexusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(12.0, 12.0);
        style.visuals.window_rounding = egui::Rounding::same(10.0);
        cc.egui_ctx.set_style(style);

        let output_dir = std::env::var("NEXUS_OUTPUT_DIR")
            .unwrap_or_else(|_| "D:\\NEXUS\\results".to_owned());

        Self {
            output_dir,
            status: "Готов к генерации".to_owned(),
            last_file: None,
            generated_batches: 0,
        }
    }

    fn generate(&mut self) {
        let directory = PathBuf::from(self.output_dir.trim());
        if self.output_dir.trim().is_empty() {
            self.status = "Укажите папку для сохранения результатов".to_owned();
            return;
        }

        match generator::generate_batch(&directory) {
            Ok(path) => {
                self.generated_batches += 1;
                self.status = format!("Успешно создано {BATCH_SIZE} ключей и адресных наборов");
                self.last_file = Some(path);
            }
            Err(error) => {
                self.status = format!("Ошибка генерации: {error:#}");
            }
        }
    }
}

impl eframe::App for NexusApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("NEXUS");
                ui.label(egui::RichText::new("3.0").color(egui::Color32::from_rgb(90, 170, 255)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("BITCOIN KEY GENERATOR").weak());
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("ГЕНЕРАТОР ПАКЕТА").size(13.0).weak());
                ui.add_space(4.0);
                ui.heading(egui::RichText::new("256 адресов за один запуск").size(30.0));
                ui.label("Независимые случайные ключи secp256k1 · сеть Bitcoin Mainnet");
            });

            ui.add_space(28.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Состав одного пакета");
                ui.add_space(8.0);
                ui.columns(3, |columns| {
                    columns[0].vertical_centered(|ui| {
                        ui.heading(egui::RichText::new("256").size(32.0));
                        ui.label("приватных ключей");
                    });
                    columns[1].vertical_centered(|ui| {
                        ui.heading(egui::RichText::new("768").size(32.0));
                        ui.label("Bitcoin-адресов");
                    });
                    columns[2].vertical_centered(|ui| {
                        ui.heading(egui::RichText::new("3").size(32.0));
                        ui.label("формата адресов");
                    });
                });
                ui.separator();
                ui.label("Legacy P2PKH     1…");
                ui.label("Nested SegWit    3…");
                ui.label("Native SegWit    bc1q…");
                ui.label("Для каждого ключа: HEX, WIF compressed и сжатый публичный ключ.");
            });

            ui.add_space(22.0);
            ui.heading("Папка результатов");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.output_dir).desired_width(ui.available_width() - 112.0));
                if ui.button("Обзор…").clicked() {
                    if let Some(path) = rfd::FileDialog::new().set_directory(&self.output_dir).pick_folder() {
                        self.output_dir = path.display().to_string();
                    }
                }
            });

            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if ui.add_sized([260.0, 48.0], egui::Button::new(
                    egui::RichText::new("СГЕНЕРИРОВАТЬ 256").size(17.0).strong()
                )).clicked() {
                    self.generate();
                }
            });

            ui.add_space(18.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("СОСТОЯНИЕ").weak());
                ui.label(&self.status);
                ui.label(format!("Создано пакетов за сеанс: {}", self.generated_batches));
                if let Some(path) = &self.last_file {
                    ui.separator();
                    ui.label("Последний файл JSONL:");
                    ui.monospace(path.display().to_string());
                }
            });

            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("ВАЖНО").color(egui::Color32::YELLOW).strong());
                ui.label("JSONL содержит приватные ключи и WIF. Это секреты кошельков: храните файл локально и не публикуйте его.");
            });
            ui.add_space(6.0);
            ui.label(egui::RichText::new(
                "Генератор создаёт новые случайные ключи. Он не выполняет перебор диапазонов, поиск чужих приватных ключей или решение BTC Puzzle.",
            ).weak());
        });
    }
}
