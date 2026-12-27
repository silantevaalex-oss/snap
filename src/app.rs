use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};

use crate::{
    generator::{self, GenerationReport},
    target_audit::{self, TargetAuditReport},
};

pub struct NexusApp {
    project_dir: String,
    output_dir: String,
    target_address: String,
    check_target: bool,
    status: String,
    last_batch_file: Option<PathBuf>,
    last_match_file: Option<PathBuf>,
    last_audit_file: Option<PathBuf>,
    audit_summary: Option<String>,
    generated_batches: u64,
    total_matches: u64,
    generation_rx: Option<Receiver<Result<GenerationReport, String>>>,
    audit_rx: Option<Receiver<Result<(TargetAuditReport, PathBuf), String>>>,
    is_generating: bool,
    is_auditing: bool,
}

impl NexusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(12.0, 12.0);
        cc.egui_ctx.set_style(style);

        let project_dir = std::env::var("NEXUS_ROOT")
            .unwrap_or_else(|_| std::env::current_dir().unwrap_or_default().display().to_string());
        let output_dir = std::env::var("NEXUS_OUTPUT_DIR")
            .unwrap_or_else(|_| format!("{project_dir}\\results"));

        Self {
            project_dir,
            output_dir,
            target_address: String::new(),
            check_target: true,
            status: "Готов. Выберите проверку тестовых источников или генерацию.".to_owned(),
            last_batch_file: None,
            last_match_file: None,
            last_audit_file: None,
            audit_summary: None,
            generated_batches: 0,
            total_matches: 0,
            generation_rx: None,
            audit_rx: None,
            is_generating: false,
            is_auditing: false,
        }
    }

    fn is_busy(&self) -> bool {
        self.is_generating || self.is_auditing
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
                self.status = "Введите один тестовый Bitcoin-адрес или отключите проверку цели".to_owned();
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

    fn start_target_audit(&mut self) {
        let root = self.project_dir.trim();
        if root.is_empty() {
            self.status = "Укажите корневую папку проекта NEXUS".to_owned();
            return;
        }

        let root = PathBuf::from(root);
        let (tx, rx) = mpsc::channel();
        self.audit_rx = Some(rx);
        self.is_auditing = true;
        self.status = "Проверка CSV, GZIP/TSV и TXT выполняется потоком; окно останется доступным…".to_owned();

        thread::spawn(move || {
            let result = target_audit::run_target_audit(&root)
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
                    format!("Совпадение в одном тестовом адресе: {}. Создан отдельный отчёт.", report.matches)
                } else if self.check_target {
                    "Пакет создан. Совпадений с введённым тестовым адресом нет.".to_owned()
                } else {
                    "Пакет успешно создан. Сравнение с одиночной целью отключено.".to_owned()
                };
            }
            Ok(Err(error)) => {
                self.is_generating = false;
                self.generation_rx = None;
                self.status = format!("Ошибка генерации: {error}");
            }
            Err(TryRecvError::Disconnected) => {
                self.is_generating = false;
                self.generation_rx = None;
                self.status = "Ошибка: поток генерации завершился без отчёта.".to_owned();
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }

    fn poll_audit(&mut self, ctx: &egui::Context) {
        let received = match self.audit_rx.as_ref() {
            Some(receiver) => receiver.try_recv(),
            None => return,
        };

        match received {
            Ok(Ok((report, path))) => {
                self.is_auditing = false;
                self.audit_rx = None;
                self.audit_summary = Some(format!(
                    "Строк: {} · корректных адресов: {} · некорректных строк: {}",
                    report.total_rows, report.total_valid_addresses, report.total_invalid_rows
                ));
                self.last_audit_file = Some(path);
                self.status = "Проверка источников завершена. Смотрите подробный JSON-отчёт.".to_owned();
            }
            Ok(Err(error)) => {
                self.is_auditing = false;
                self.audit_rx = None;
                self.status = format!("Ошибка проверки источников: {error}");
            }
            Err(TryRecvError::Disconnected) => {
                self.is_auditing = false;
                self.audit_rx = None;
                self.status = "Ошибка: поток проверки источников завершился без отчёта.".to_owned();
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
    }
}

impl eframe::App for NexusApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_generation(ctx);
        self.poll_audit(ctx);

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("NEXUS");
                ui.label(egui::RichText::new("3.0").color(egui::Color32::from_rgb(90, 170, 255)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("GENERATOR · DATA TEST").weak());
                });
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("NEXUS GENERATION ENGINE").size(13.0).weak());
                ui.heading(egui::RichText::new("256 ключей · 768 адресов").size(28.0));
                ui.label("Bitcoin Mainnet · secp256k1 · криптографически стойкая случайность");
            });

            ui.add_space(18.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("1. Проверка тестовых источников");
                ui.label("Папка проекта; внутри неё ожидается каталог target с тремя файлами:");
                ui.monospace("target\\bitcoin-puzzle-bitcoin-all-20261208.csv");
                ui.monospace("target\\blockchair_bitcoin_addresses_latest (1).tsv.gz");
                ui.monospace("target\\rich_addresses.txt");

                ui.add_enabled_ui(!self.is_busy(), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.project_dir).desired_width(ui.available_width() - 110.0));
                        if ui.button("Обзор…").clicked() {
                            if let Some(path) = rfd::FileDialog::new().set_directory(&self.project_dir).pick_folder() {
                                self.project_dir = path.display().to_string();
                            }
                        }
                    });
                    if ui.button("ПРОВЕРИТЬ ТЕСТОВЫЕ ИСТОЧНИКИ").clicked() {
                        self.start_target_audit();
                    }
                });

                if self.is_auditing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Потоковое чтение больших файлов. GZIP не распаковывается на диск.");
                    });
                }
                if let Some(summary) = &self.audit_summary {
                    ui.label(summary);
                }
                if let Some(path) = &self.last_audit_file {
                    ui.label("Отчёт:");
                    ui.monospace(path.display().to_string());
                }
            });

            ui.add_space(14.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("2. Генерация контрольного пакета");
                ui.label("Создаёт 256 случайных тестовых записей и три адресных формата для каждой.");
                ui.checkbox(&mut self.check_target, "Сравнить с одним введённым тестовым адресом");
                ui.add_enabled_ui(self.check_target && !self.is_busy(), |ui| {
                    ui.label("Одиночный тестовый адрес");
                    ui.add(egui::TextEdit::singleline(&mut self.target_address)
                        .desired_width(ui.available_width())
                        .hint_text("Введите адрес из собственного тестового набора"));
                });

                ui.label("Папка результатов");
                ui.add_enabled_ui(!self.is_busy(), |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.output_dir).desired_width(ui.available_width() - 110.0));
                        if ui.button("Обзор…").clicked() {
                            if let Some(path) = rfd::FileDialog::new().set_directory(&self.output_dir).pick_folder() {
                                self.output_dir = path.display().to_string();
                            }
                        }
                    });
                });

                ui.vertical_centered(|ui| {
                    let button = egui::Button::new(
                        egui::RichText::new(if self.is_generating { "ГЕНЕРАЦИЯ…" } else { "СГЕНЕРИРОВАТЬ 256" })
                            .size(16.0).strong()
                    );
                    if ui.add_enabled(!self.is_busy(), button).clicked() {
                        self.start_generation();
                    }
                    if self.is_generating {
                        ui.spinner();
                        ui.label("Генерация выполняется в фоне.");
                    }
                });
            });

            ui.add_space(14.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new("ОТЧЁТ СЕАНСА").weak());
                ui.label(&self.status);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Пакетов: {}", self.generated_batches));
                    ui.label(format!("Совпадений в одиночном тесте: {}", self.total_matches));
                });
                if let Some(path) = &self.last_batch_file {
                    ui.label("Файл пакета:");
                    ui.monospace(path.display().to_string());
                }
                if let Some(path) = &self.last_match_file {
                    ui.label("Файл тестового совпадения:");
                    ui.monospace(path.display().to_string());
                }
            });

            ui.add_space(8.0);
            ui.label(egui::RichText::new(
                "Импортёр проверяет только публичные адреса и игнорирует секретные столбцы CSV. Он не использует большие списки адресов для поиска приватных ключей. GZIP читается потоком; дубликаты не подсчитываются, чтобы не расходовать гигабайты оперативной памяти.",
            ).weak());
        });
    }
}
