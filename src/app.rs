use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};

use crate::generator::{self, GenerationReport};

pub struct NexusApp {
    output_dir: String,
    target_address: String,
    check_target: bool,
    status: String,
    last_batch_file: Option<PathBuf>,
    last_match_file: Option<PathBuf>,
    generated_batches: u64,
    total_matches: u64,
    generation_rx: Option<Receiver<Result<GenerationReport, String>>>,
    is_generating: bool,
}

impl NexusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(12.0, 12.0);
        cc.egui_ctx.set_style(style);

        let output_dir = std::env::var("NEXUS_OUTPUT_DIR")
            .unwrap_or_else(|_| "D:\\NEXUS\\results".to_owned());

        Self {
            output_dir,
            target_address: String::new(),
            check_target: true,
            status: "Готов к генерации".to_owned(),
            last_batch_file: None,
            last_match_file: None,
            generated_batches: 0,
            total_matches: 0,
            generation_rx: None,
            is_generating: false,
        }
    }

    fn start_generation(&mut self) {
        let output_dir = self.output_dir.trim();
        if output_dir.is_empty() {
            self.status = "Укажите папку для сохранения результатов".to_owned();
            return;
        }

        let target = if self.check_target {
            let value = self.target_address.trim();
            if value.is_empty() {
                self.status = "Введите целевой Bitcoin-адрес или отключите проверку совпадения".to_owned();
                return;
            }
            Some(value.to_owned())
        } else {
            None
        };

        let directory = PathBuf::from(output_dir);
        let (tx, rx) = mpsc::channel();
        self.generation_rx = Some(rx);
        self.is_generating = true;
        self.status = "Генерация выполняется в фоновом потоке…".to_owned();

        thread::spawn(move || {
            let result = generator::generate_batch(&directory, target.as_deref())
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(result);
        });
    }

    fn poll_generation(&mut self, ctx: &egui::Context) {
        let received = match self.generation_rx.as_ref() {
            Some(receiver) => receiver.try_recv(),
            None => return,
        };

        match received {
            Ok(Ok(report)) => {
                self.is_generating = false;
                self.generation_rx = None;
                self.generated_batches += 1;
                self.total_matches += report.matches as u64;
                self.last_batch_file = Some(report.batch_file);
                self.last_match_file = report.match_file;
                self.status = if report.matches > 0 {
                    format!("СОВПАДЕНИЕ! Найдено: {}. Создан отдельный файл совпадений.", report.matches)
                } else if self.check_target {
                    "Пакет создан. Совпадений с целевым адресом нет.".to_owned()
                } else {
                    "Пакет успешно создан. Проверка целевого адреса отключена.".to_owned()
                };
            }
            Ok(Err(error)) => {
                self.is_generating = false;
                self.generation_rx = None;
                self.status = format!("Ошибка: {error}");
            }
            Err(TryRecvError::Disconnected) => {
                self.is_generating = false;
                self.generation_rx = None;
                self.status = "Ошибка: фоновый поток завершился без отчёта.".to_owned();
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }
}

impl eframe::App for NexusApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_generation(ctx);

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
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("NEXUS GENERATION ENGINE").size(13.0).weak());
                ui.heading(egui::RichText::new("256 ключей · 768 адресов").size(29.0));
                ui.label("Bitcoin Mainnet · secp256k1 · криптографически стойкая случайность");
            });

            ui.add_space(22.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Параметры генерации");
                ui.label("Форматы: Legacy P2PKH (1…), Nested SegWit (3…), Native SegWit (bc1q…).");
                ui.label("Каждая запись содержит HEX, WIF compressed, сжатый публичный ключ и три адреса.");
                ui.separator();

                ui.add_enabled_ui(!self.is_generating, |ui| {
                    ui.checkbox(&mut self.check_target, "Проверять каждый созданный адрес на совпадение с целью");
                    ui.add_enabled_ui(self.check_target, |ui| {
                        ui.label("Целевой Bitcoin Mainnet адрес");
                        ui.add(egui::TextEdit::singleline(&mut self.target_address)
                            .desired_width(ui.available_width())
                            .hint_text("Введите адрес 1…, 3… или bc1q…"));
                    });
                });
                ui.label("При совпадении приватный ключ и данные совпадения сохраняются в отдельный файл MATCHES.");
            });

            ui.add_space(16.0);
            ui.heading("Папка результатов");
            ui.add_enabled_ui(!self.is_generating, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.output_dir).desired_width(ui.available_width() - 112.0));
                    if ui.button("Обзор…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().set_directory(&self.output_dir).pick_folder() {
                            self.output_dir = path.display().to_string();
                        }
                    }
                });
            });

            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                let button = egui::Button::new(
                    egui::RichText::new(if self.is_generating { "ГЕНЕРАЦИЯ…" } else { "СГЕНЕРИРОВАТЬ 256" })
                        .size(17.0).strong()
                );
                if ui.add_enabled(!self.is_generating, button).clicked() {
                    self.start_generation();
                }
                if self.is_generating {
                    ui.add_space(8.0);
                    ui.spinner();
                    ui.label("Окно остаётся отзывчивым во время генерации и записи файлов.");
                }
            });

            ui.add_space(18.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("ОТЧЁТ СЕАНСА").weak());
                ui.label(&self.status);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Пакетов: {}", self.generated_batches));
                    ui.label(format!("Совпадений: {}", self.total_matches));
                });
                if let Some(path) = &self.last_batch_file {
                    ui.separator();
                    ui.label("Файл пакета:");
                    ui.monospace(path.display().to_string());
                }
                if let Some(path) = &self.last_match_file {
                    ui.separator();
                    ui.label(egui::RichText::new("ФАЙЛ СОВПАДЕНИЯ").color(egui::Color32::LIGHT_GREEN).strong());
                    ui.monospace(path.display().to_string());
                }
            });

            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("БЕЗОПАСНОСТЬ").color(egui::Color32::YELLOW).strong());
                ui.label("Файлы содержат приватные ключи и WIF. Не публикуйте их и не отправляйте третьим лицам.");
            });
            ui.label(egui::RichText::new(
                "Проверка — точное сравнение трёх производных адресов каждого из 256 новых ключей с указанной целью. Случайная генерация не является методом решения BTC Puzzle; вероятность случайного совпадения с конкретным адресом практически нулевая.",
            ).weak());
        });
    }
}
