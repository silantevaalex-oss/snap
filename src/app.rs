use eframe::egui;
use std::{path::PathBuf, sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}, thread, time::Instant};
use crossbeam_channel::{bounded,Receiver,TryRecvError};

use crate::{database::Database, discovery::{discover_known_sources, DiscoveredFile}, importer, matching, diagnostics, model::{ImportStats,SourceInfo,MatchRow}};

#[derive(Clone,Copy,PartialEq,Eq)]
enum Page{Overview,Import,Matching,Results,Monitoring,Journal,Settings}
impl Page{
    fn all()->[(Self,&'static str);7]{[
        (Self::Overview,"Обзор"),(Self::Import,"Импорт"),(Self::Matching,"Сопоставление"),
        (Self::Results,"Результаты"),(Self::Monitoring,"Мониторинг"),(Self::Journal,"Журнал"),
        (Self::Settings,"Настройки")
    ]}
}

pub struct SnapshotApp{
    page:Page,
    data_dir:String,
    file_path:String,
    source_name:String,
    db:Option<Database>,
    sources:Vec<SourceInfo>,
    discovered_files:Vec<DiscoveredFile>,
    left_id:String,
    right_id:String,
    match_count:Option<u64>,
    status:String,
    startup_rx:Option<Receiver<Result<(Database,Vec<DiscoveredFile>),String>>>,
    import_rx:Option<Receiver<Result<(Result<(ImportStats,String),String>,Database),String>>>,
    match_rx:Option<Receiver<Result<(u64,Vec<MatchRow>),String>>>,
    export_rx:Option<Receiver<Result<String,String>>>,
    import_stats:Arc<Mutex<ImportStats>>,
    export_path:String,
    diagnostic_report:String,
    match_preview:Vec<MatchRow>,
    journal_entries:Vec<String>,
    import_cancel:Arc<AtomicBool>,
    import_started:Option<Instant>,
}
impl SnapshotApp{
    pub fn new(_cc:&eframe::CreationContext<'_>)->Self{
        let settings_path=std::env::current_exe().ok().and_then(|p|p.parent().map(|d|d.join("snapshot.settings")));
        let configured=settings_path.as_ref().and_then(|p|std::fs::read_to_string(p).ok()).map(|s|s.trim().to_string()).filter(|s|!s.is_empty());
        let data_dir=std::env::var("SNAPSHOT_DATA_DIR").ok().or(configured).unwrap_or_else(||"D:\\SnapshotData".into());
        let db_path=PathBuf::from(&data_dir).join("snapshot.sqlite");
        let export_path=PathBuf::from(&data_dir).join("matches.csv").display().to_string();
        let (startup_tx,startup_rx)=bounded(1);
        thread::spawn(move||{
            let result=Database::open(&db_path)
                .map(|db|(db,discover_known_sources(std::path::Path::new("D:\\baza")).unwrap_or_default()))
                .map_err(|error|error.to_string());
            let _=startup_tx.send(result);
        });
        Self{
            page:Page::Overview,data_dir,file_path:String::new(),source_name:String::new(),
            db:None,sources:vec![],discovered_files:vec![],startup_rx:Some(startup_rx),
            left_id:String::new(),right_id:String::new(),match_count:None,
            status:"Запуск: подготовка локальной базы данных…".into(),import_rx:None,match_rx:None,export_rx:None,
            import_stats:Arc::new(Mutex::new(ImportStats::default())),
            export_path,
            diagnostic_report:String::new(),match_preview:vec![],journal_entries:vec![],
            import_cancel:Arc::new(AtomicBool::new(false)),import_started:None
        }
    }
    fn refresh_discovery(&mut self){
        self.discovered_files=discover_known_sources(std::path::Path::new("D:\\baza")).unwrap_or_default();
    }
    fn refresh_sources(&mut self){
        match self.db.as_ref() {
            Some(db) => match db.sources() {
                Ok(sources) => self.sources = sources,
                Err(error) => {
                    self.sources.clear();
                    self.status = format!("Не удалось обновить список источников: {error}");
                }
            },
            None => self.sources.clear(),
        }
    }
    fn change_data_dir(&mut self, path: PathBuf) {
        if self.import_rx.is_some() || self.match_rx.is_some() || self.export_rx.is_some() || self.startup_rx.is_some() { self.status="Нельзя менять каталог во время активной операции".into(); return; }
        if let Err(e)=std::fs::create_dir_all(&path) { self.status=format!("Не удалось создать каталог: {e}"); return; }
        match Database::open(&path.join("snapshot.sqlite")) {
            Ok(db) => {
                self.db=Some(db);
                self.data_dir=path.display().to_string();
                self.left_id.clear();
                self.right_id.clear();
                self.match_count=None;
                self.match_preview.clear();
                self.journal_entries.clear();
                self.import_stats=Arc::new(Mutex::new(ImportStats::default()));
                self.import_started=None;
                self.import_cancel.store(false,Ordering::Relaxed);
                self.export_path=PathBuf::from(&self.data_dir).join("matches.csv").display().to_string();
                let settings_result = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|parent| parent.join("snapshot.settings")))
                    .ok_or_else(|| std::io::Error::other("не удалось определить каталог EXE"))
                    .and_then(|settings| std::fs::write(settings, &self.data_dir));
                self.refresh_sources();
                self.status = match settings_result {
                    Ok(()) => "Каталог данных изменён; настройка сохранена".into(),
                    Err(error) => format!("Каталог данных изменён, но настройка не сохранена: {error}"),
                };
            }
            Err(e)=>self.status=format!("Ошибка открытия базы в новом каталоге: {e}"),
        }
    }
    fn export_matches_with(&mut self, format: &str) {
        if self.export_rx.is_some() || self.import_rx.is_some() || self.match_rx.is_some() {
            self.status="Дождитесь завершения текущей операции перед экспортом".into();
            return;
        }
        let parsed=self.left_id.parse::<i64>().ok().zip(self.right_id.parse::<i64>().ok());
        let Some((left,right))=parsed.filter(|(left,right)|left!=right) else {
            self.status="Укажите ID двух разных источников".into();
            return;
        };
        let export_base=self.export_path.trim();
        if export_base.is_empty() {
            self.status="Укажите путь для файла экспорта".into();
            return;
        }
        let mut path=PathBuf::from(export_base);
        let extension=match format {"jsonl"=>"jsonl","txt"=>"txt",_=>"csv"};
        path.set_extension(extension);
        let db_path=PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let format=format.to_string();
        let (tx,rx)=bounded(1);
        self.export_rx=Some(rx);
        self.status=format!("Подготовка экспорта {format}…");
        thread::spawn(move||{
            let result=(||->anyhow::Result<String>{
                let db=Database::open(&db_path)?;
                if !db.source_exists(left)? || !db.source_exists(right)? {
                    anyhow::bail!("один из указанных ID источников не существует");
                }
                if let Some(parent)=path.parent().filter(|p|!p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)?;
                }
                if db.is_source_path(&path)? {
                    anyhow::bail!("нельзя экспортировать поверх зарегистрированного исходного файла");
                }
                if path.exists() {
                    anyhow::bail!("файл уже существует; укажите новый путь");
                }
                let exported=match format.as_str() {
                    "jsonl"=>matching::export_matches_jsonl(&db.conn,left,right,&path)?,
                    "txt"=>matching::export_matches_txt(&db.conn,left,right,&path)?,
                    _=>matching::export_matches(&db.conn,left,right,&path)?,
                };
                Ok(format!("Экспортировано {format}: {exported} · {}",path.display()))
            })().map_err(|error|error.to_string());
            let _=tx.send(result);
        });
    }
    fn start_import(&mut self){
        if self.match_rx.is_some() || self.export_rx.is_some() {
            self.status="Дождитесь завершения сопоставления или экспорта".into();
            return;
        }
        let path=PathBuf::from(self.file_path.trim());
        if !path.is_file(){
            self.status="Выберите существующий файл".into();
            return;
        }
        let path = match std::fs::canonicalize(&path) {
            Ok(path) => path,
            Err(error) => {
                self.status=format!("Не удалось определить полный путь входного файла: {error}");
                return;
            }
        };
        let file_name=path.file_name().and_then(|name|name.to_str()).unwrap_or("").to_ascii_lowercase();
        let logical_name=file_name.strip_suffix(".gz").unwrap_or(&file_name);
        let supported_extension=[".csv",".tsv",".jsonl",".ndjson",".txt",".hex"]
            .iter().any(|extension|logical_name.ends_with(*extension));
        if !supported_extension {
            self.status="Импорт заблокирован: расширение файла не поддерживается".into();
            return;
        }

        // Full sample inspection is intentionally performed by the worker below.
        // A multi-megabyte GZIP sample must never stall window event processing.
        let Some(db)=self.db.take() else {self.status="База данных недоступна".into();return};
        let db_path=PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let input_size=std::fs::metadata(&path).map(|m|m.len()).unwrap_or(0);
        let compressed=path.file_name().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase().ends_with(".gz");
        let required=if compressed {1024u64*1024*1024} else {input_size.saturating_mul(3).saturating_add(512u64*1024*1024)};
        let available=fs2::available_space(PathBuf::from(&self.data_dir).as_path()).unwrap_or(0);
        if available<required {
            self.status=format!("Недостаточно места на диске: свободно {} MiB, предварительно требуется {} MiB",available/1024/1024,required/1024/1024);
            self.db=Some(db);
            return;
        }
        let name=if self.source_name.trim().is_empty(){
            path.file_name().map(|name|name.to_string_lossy().into_owned()).unwrap_or_else(||"import".into())
        }else{self.source_name.clone()};
        let (tx,rx)=bounded(1);
        self.import_rx=Some(rx);
        self.import_stats=Arc::new(Mutex::new(ImportStats::default()));
        let progress=Arc::clone(&self.import_stats);
        self.import_cancel.store(false,Ordering::Relaxed);
        self.import_started=Some(Instant::now());
        let cancel=Arc::clone(&self.import_cancel);
        self.status="Импорт выполняется в фоновом потоке".into();
        thread::spawn(move||{
            drop(db);
            let database = match Database::open(&db_path) {
                Ok(database) => database,
                Err(error) => {
                    let _ = tx.send(Err(error.to_string()));
                    return;
                }
            };
            let mut database = database;
            let result = (|| -> anyhow::Result<(ImportStats,String)> {
                let diagnostic = diagnostics::inspect_file(&path)?;
                let format_supported = diagnostic.valid_address_samples > 0
                    && (diagnostic.detected_format.starts_with("JSONL")
                        || diagnostic.detected_format.starts_with("CSV")
                        || diagnostic.detected_format.starts_with("TSV")
                        || diagnostic.detected_format.starts_with("TXT"));
                let opaque_supported = diagnostic.opaque20_samples > 0
                    && diagnostic.detected_format.starts_with("HEX");
                let report = format!(
                    "Формат: {}\\nУверенность по выборке: {}\\nРазмер: {} байт\\nGZIP: {}\\nПроба обрезана: {}\\nUTF-8 корректен: {}\\nРазделитель: {}\\nЗаголовки: {}\\nСтрок образца: {}\\nВалидных адресов: {}\\nOpaque20: {}\\nОшибок образца: {}\\n{}",
                    diagnostic.detected_format, diagnostic.confidence, diagnostic.physical_bytes,
                    diagnostic.gzip, diagnostic.sample_truncated, diagnostic.utf8_valid, diagnostic.delimiter,
                    diagnostic.headers.join(", "), diagnostic.sample_rows,
                    diagnostic.valid_address_samples, diagnostic.opaque20_samples,
                    diagnostic.invalid_samples, diagnostic.notes.join("; ")
                );
                if !format_supported && !opaque_supported {
                    anyhow::bail!("Импорт заблокирован: в диагностической выборке не найдено подтверждённых адресов или opaque20-записей. Проверьте формат и заголовки.");
                }
                let stats = importer::import_file_with_progress(&mut database,&path,&name,progress,cancel)?;
                Ok((stats,report))
            })().map_err(|error|error.to_string());
            let _=tx.send(Ok((result,database)));
        });
    }
}
impl eframe::App for SnapshotApp{
    fn ui(&mut self,ui:&mut egui::Ui,_frame:&mut eframe::Frame){
        let ctx = ui.ctx().clone();
        let startup_poll=self.startup_rx.as_ref().map(|rx|rx.try_recv());
        match startup_poll {
            Some(Ok(Ok((db,files))))=>{
                self.db=Some(db);
                self.discovered_files=files;
                self.startup_rx=None;
                self.refresh_sources();
                self.status="Snapshot готов к работе".into();
            }
            Some(Ok(Err(error)))=>{
                self.startup_rx=None;
                self.status=format!("Не удалось подготовить Snapshot: {error}");
            }
            Some(Err(TryRecvError::Disconnected))=>{
                self.startup_rx=None;
                self.status="Поток запуска завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty))=>ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None=>{}
        }
        let match_poll=self.match_rx.as_ref().map(|rx|rx.try_recv());
        match match_poll {
            Some(Ok(Ok((count,rows))))=>{
                self.match_count=Some(count);
                self.match_preview=rows;
                self.match_rx=None;
                self.status=format!("Сопоставление завершено · найдено {count} точных совпадений");
            }
            Some(Ok(Err(error)))=>{
                self.match_rx=None;
                self.match_count=None;
                self.match_preview.clear();
                self.status=format!("Ошибка сопоставления: {error}");
            }
            Some(Err(TryRecvError::Disconnected))=>{
                self.match_rx=None;
                self.status="Поток сопоставления завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty))=>ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None=>{}
        }
        let export_poll=self.export_rx.as_ref().map(|rx|rx.try_recv());
        match export_poll {
            Some(Ok(result))=>{
                self.status=result.unwrap_or_else(|error|format!("Ошибка экспорта: {error}"));
                self.export_rx=None;
            }
            Some(Err(TryRecvError::Disconnected))=>{
                self.export_rx=None;
                self.status="Поток экспорта завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty))=>ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None=>{}
        }
        let import_poll = self.import_rx.as_ref().map(|rx| rx.try_recv());
        match import_poll {
            Some(Ok(Ok((result, database)))) => {
                self.db = Some(database);
                self.status = match result {
                    Ok((stats, diagnostic_report)) => {
                        self.diagnostic_report = diagnostic_report;
                        let summary = format!(
                            "Импорт завершён: прочитано {}, добавлено {}, дубликатов {}, ошибок {}",
                            stats.records_read, stats.records_inserted, stats.duplicates, stats.errors
                        );
                        if stats.message != "Import complete" {
                            format!("{summary} · {}", stats.message)
                        } else {
                            summary
                        }
                    },
                    Err(error) if error.contains("import cancelled by user") =>
                        "Импорт отменён; частичный источник удалён".into(),
                    Err(error) => format!("Ошибка импорта: {error}"),
                };
                self.import_rx = None;
                self.refresh_sources();
            }
            Some(Ok(Err(error))) => {
                self.import_rx = None;
                self.status = format!("Не удалось открыть базу для импорта: {error}");
                if let Ok(db) = Database::open(&PathBuf::from(&self.data_dir).join("snapshot.sqlite")) {
                    self.db = Some(db);
                }
            }
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.import_rx = None;
                self.status = "Фоновый поток импорта завершился аварийно; проверьте базу и журнал".into();
                if let Ok(db) = Database::open(&PathBuf::from(&self.data_dir).join("snapshot.sqlite")) {
                    self.db = Some(db);
                }
                self.refresh_sources();
            }
            None => {}
        }
        egui::Panel::top("top").show(ui,|ui|{
            ui.horizontal(|ui|{
                ui.heading("Snapshot");
                ui.separator();
                ui.label("Потоковый импорт · локальная индексация · точное сопоставление");
            });
        });
        egui::Panel::left("navigation").resizable(false).default_size(155.0).show(ui,|ui|{
            ui.heading("Разделы"); ui.separator();
            for (page,label) in Page::all(){if ui.selectable_label(self.page==page,label).clicked(){self.page=page;}}
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min),|ui|{ui.separator();ui.label("Snapshot 2.0 · локально");});
        });
        egui::CentralPanel::default().show(ui,|ui|{
            match self.page{
                Page::Overview=>{
                    ui.heading("Обзор");
                    ui.label(format!("Каталог данных: {}",self.data_dir));
                    ui.label(format!("Источников: {}",self.sources.len()));
                    let total:i64=self.sources.iter().fold(0i64,|sum,s|sum.saturating_add(s.record_count));
                    ui.label(format!("Записей в индексе: {total}"));
                    ui.separator(); ui.label(&self.status);
                    ui.label("Импортируйте два набора данных, затем сравните их на вкладке «Сопоставление».");
                },
                Page::Import=>{
                    ui.heading("Импорт данных");
                    ui.label("Файл CSV / TSV / JSONL / TXT / HEX, в том числе GZIP. BIN отключён до подтверждения формата.");
                    ui.horizontal(|ui|{
                        ui.label("Автообнаружение D:\\baza");
                        if ui.button("Обновить список").clicked(){self.refresh_discovery();}
                    });
                    for file in self.discovered_files.clone(){
                        ui.horizontal(|ui|{
                            if ui.button("Проверить").clicked(){self.file_path=file.path.display().to_string();self.diagnostic_report.clear();}
                            if file.supported && ui.button("Выбрать").clicked(){self.file_path=file.path.display().to_string();self.diagnostic_report.clear();}
                            ui.label(format!("{} · {} байт · {}",file.name,file.size_bytes,file.note));
                        });
                    }
                    ui.horizontal(|ui|{
                        if ui.text_edit_singleline(&mut self.file_path).changed(){self.diagnostic_report.clear();}
                        if ui.button("Выбрать файл…").clicked(){
                            if let Some(p)=rfd::FileDialog::new().pick_file(){self.file_path=p.display().to_string();self.diagnostic_report.clear();}
                        }
                    });
                    ui.horizontal(|ui|{ui.label("Имя источника");ui.text_edit_singleline(&mut self.source_name);});
                    ui.label("Формат проверяется автоматически в фоновом потоке перед импортом.");
                    if !self.diagnostic_report.is_empty() {
                        ui.separator();
                        ui.label(&self.diagnostic_report);
                    }
                    if ui.button("Начать импорт").clicked() && self.import_rx.is_none(){self.start_import();}
                    ui.separator(); ui.label(&self.status);
                },
                Page::Matching=>{
                    ui.heading("Точное сопоставление");
                    ui.label("Выберите два набора ниже. Ручной ввод ID оставлен для расширенного сценария.");
                    ui.horizontal(|ui|{ui.label("Источник A");ui.text_edit_singleline(&mut self.left_id);ui.label("Источник B");ui.text_edit_singleline(&mut self.right_id);});
                    egui::ScrollArea::vertical().max_height(190.0).show(ui,|ui|{
                        for source in &self.sources {
                            ui.horizontal(|ui|{
                                ui.label(format!("#{} · {} · {} записей",source.id,source.name,source.record_count));
                                if ui.small_button("Назначить A").clicked(){self.left_id=source.id.to_string();}
                                if ui.small_button("Назначить B").clicked(){self.right_id=source.id.to_string();}
                            });
                        }
                    });
                    if ui.button("Найти точные совпадения").clicked() && self.match_rx.is_none() && self.import_rx.is_none() && self.export_rx.is_none(){
                        let parsed=self.left_id.parse::<i64>().ok().zip(self.right_id.parse::<i64>().ok());
                        if let Some((left,right))=parsed.filter(|(left,right)|left!=right) {
                            let db_path=PathBuf::from(&self.data_dir).join("snapshot.sqlite");
                            let (tx,rx)=bounded(1);
                            self.match_rx=Some(rx);
                            self.match_count=None;
                            self.match_preview.clear();
                            self.status="Сопоставление выполняется в фоновом потоке…".into();
                            thread::spawn(move||{
                                let result=(||->anyhow::Result<(u64,Vec<MatchRow>)>{
                                    let db=Database::open(&db_path)?;
                                    if !db.source_exists(left)? || !db.source_exists(right)? {
                                        anyhow::bail!("указан несуществующий источник");
                                    }
                                    let count=matching::count_matches(&db.conn,left,right)?;
                                    let rows=matching::sample_matches(&db.conn,left,right,50)?;
                                    Ok((count,rows))
                                })().map_err(|error|error.to_string());
                                let _=tx.send(result);
                            });
                        } else {
                            self.status="Укажите ID двух разных источников".into();
                        }
                    }
                    if let Some(n)=self.match_count{ui.strong(format!("Уникальных совпадений: {n}"));}
                    egui::ScrollArea::vertical().max_height(360.0).show(ui,|ui|{
                        for row in &self.match_preview { ui.monospace(&row.value); }
                    });
                },
                Page::Results=>{
                    ui.heading("Результаты");
                    ui.label("Экспортируйте точные совпадения между выбранными источниками.");
                    ui.text_edit_singleline(&mut self.export_path);
                    ui.horizontal(|ui|{
                        if ui.button("CSV").clicked() {
                            self.export_matches_with("csv");
                        }
                        if ui.button("JSONL").clicked() {
                            self.export_matches_with("jsonl");
                        }
                        if ui.button("TXT").clicked() {
                            self.export_matches_with("txt");
                        }
                    });
                    ui.label(&self.status);
                },
                Page::Monitoring=>{
                    ui.heading("Мониторинг");
                    ui.label("Импорт выполняется в отдельном потоке; интерфейс остаётся отзывчивым.");
                    if self.import_rx.is_some() && ui.button("Отменить импорт").clicked() {
                        self.import_cancel.store(true,Ordering::Relaxed);
                    }
                    if let Ok(stats)=self.import_stats.lock() {
                        ui.label(format!("Прочитано: {} / {} байт",stats.bytes_read,stats.bytes_total));
                        if let Some(started)=self.import_started {
                            let elapsed=started.elapsed().as_secs_f64().max(0.001);
                            let mbps=stats.bytes_read as f64/1024.0/1024.0/elapsed;
                            ui.label(format!("Скорость чтения: {:.2} MiB/s · прошло: {:.0} сек.",mbps,elapsed));
                            if stats.bytes_total>stats.bytes_read && stats.bytes_read>0 {
                                let rate=stats.bytes_read as f64/elapsed;
                                let eta=(stats.bytes_total-stats.bytes_read) as f64/rate.max(1.0);
                                ui.label(format!("Оценка до конца чтения: {:.0} сек.",eta));
                            }
                        }
                        ui.label(format!("Строк: {} · добавлено: {} · дубликатов: {} · ошибок: {}",
                            stats.records_read,stats.records_inserted,stats.duplicates,stats.errors));
                        let fraction=if stats.bytes_total>0 {(stats.bytes_read as f32/stats.bytes_total as f32).clamp(0.0,1.0)} else {0.0};
                        ui.add(egui::ProgressBar::new(fraction).show_percentage());
                        ui.label(&stats.message);
                    }
                    ui.label(&self.status);
                },
                Page::Journal=>{
                    ui.heading("Журнал ошибок импорта");
                    if ui.button("Обновить журнал").clicked() {
                        self.journal_entries = self.db.as_ref().and_then(|d|d.recent_errors(500).ok())
                            .unwrap_or_default().into_iter()
                            .map(|(source,no,message)|format!("{source} · запись {no} · {message}")).collect();
                    }
                    egui::ScrollArea::vertical().show(ui,|ui|{
                        for entry in &self.journal_entries { ui.label(entry); }
                    });
                    ui.label(&self.status);
                },
                Page::Settings=>{
                    ui.heading("Настройки");
                    ui.label("Каталог базы, временных файлов и экспортов:");
                    ui.label(&self.data_dir);
                    let free=fs2::available_space(PathBuf::from(&self.data_dir).as_path()).unwrap_or(0);
                    ui.label(format!("Свободно на диске: {} GiB",free/1024/1024/1024));
                    ui.label("Проверка перед импортом: минимум 1 GiB для GZIP; для обычных файлов — 3× размер файла + 512 MiB.");
                    if ui.button("Выбрать каталог данных…").clicked() {
                        if let Some(path)=rfd::FileDialog::new().pick_folder() { self.change_data_dir(path); }
                    }
                    ui.label("Настройка сохраняется рядом с EXE в snapshot.settings; переменная SNAPSHOT_DATA_DIR имеет приоритет.");
                    ui.label("Рекомендуемый путь для этой конфигурации: D:\\SnapshotData");
                    ui.label("SQLite: WAL · synchronous=NORMAL · cache_size=64 MiB.");
                }
            }
            ui.separator();
            ui.collapsing("Источники",|ui|{
                for s in &self.sources{ui.label(format!("#{} · {} · {} записей",s.id,s.name,s.record_count));}
            });
        });
    }
}
