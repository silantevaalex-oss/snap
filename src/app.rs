use eframe::egui;
use std::{path::PathBuf, sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}, thread, time::Instant};
use crossbeam_channel::{bounded,Receiver,TryRecvError};

use crate::{database::{Database, OperationEntry, ImportErrorEntry}, discovery::{discover_known_sources, DiscoveredFile}, importer, matching, diagnostics, model::{ImportStats,SourceInfo,MatchRow,MultiMatchRow}, resources::ResourceSettings};

#[derive(Clone,Copy,PartialEq,Eq)]
enum Page{Overview,Import,Matching,Results,Monitoring,Journal,Settings}
impl Page{
    fn all()->[(Self,&'static str);7]{[
        (Self::Overview,"Обзор"),(Self::Import,"Добавить адреса"),(Self::Matching,"Сопоставление"),
        (Self::Results,"Результаты"),(Self::Monitoring,"Мониторинг"),(Self::Journal,"Журнал"),
        (Self::Settings,"Настройки")
    ]}
}

fn source_status_label(status: &str) -> &'static str {
    match status {
        "completed" => "ГОТОВ",
        "running" => "ИМПОРТ",
        "paused" => "ПРИОСТАНОВЛЕН",
        "failed" => "ОШИБКА",
        "pending" => "ОЖИДАЕТ",
        _ => "НЕИЗВЕСТНО",
    }
}

fn source_status_color(status: &str) -> egui::Color32 {
    match status {
        "completed" => egui::Color32::from_rgb(104, 198, 146),
        "running" => egui::Color32::from_rgb(112, 174, 231),
        "paused" => egui::Color32::from_rgb(235, 181, 91),
        "failed" => egui::Color32::from_rgb(225, 119, 119),
        _ => egui::Color32::from_gray(155),
    }
}

type StartupResult = Result<(Database, Vec<DiscoveredFile>), String>;
type SourcesResult = Result<Vec<SourceInfo>, String>;
type DeleteSourceResult = Result<i64, String>;
type DatabaseSwitchResult = Result<(PathBuf, Database, ResourceSettings, Result<(), String>), String>;
type DiscoveryResult = Result<Vec<DiscoveredFile>, String>;
type ImportResult = Result<(Result<(ImportStats, String), String>, Database), String>;
type DiagnosticResult = Result<(String, bool, String), String>;
type MatchPageResult = Result<(u64, Vec<MatchRow>), String>;
type MultiPageResult = Result<(u64, Vec<MultiMatchRow>), String>;
type AllPairsResult = Result<Vec<(i64, i64, u64)>, String>;
type WarmResult = Result<u64, String>;
type TextResult = Result<String, String>;
type JournalResult = Result<JournalData, String>;
type DiskSpaceResult = Result<u64, String>;
type ResourceSaveResult = Result<(), String>;
enum JournalData { Operations(Vec<OperationEntry>), Errors(Vec<ImportErrorEntry>) }

pub struct SnapshotApp{
    page:Page,
    data_dir:String,
    file_path:String,
    source_name:String,
    db:Option<Database>,
    sources:Vec<SourceInfo>,
    source_search:String,
    source_status_filter:String,
    source_sort_desc:bool,
    selected_source_id:Option<i64>,
    confirm_delete_source:Option<i64>,
    discovered_files:Vec<DiscoveredFile>,
    left_id:String,
    right_id:String,
    match_count:Option<u64>,
    status:String,
    startup_rx:Option<Receiver<StartupResult>>,
    discovery_rx:Option<Receiver<DiscoveryResult>>,
    source_refresh_rx:Option<Receiver<SourcesResult>>,
    delete_source_rx:Option<Receiver<DeleteSourceResult>>,
    data_dir_switch_rx:Option<Receiver<DatabaseSwitchResult>>,
    import_rx:Option<Receiver<ImportResult>>,
    diagnostic_rx:Option<Receiver<DiagnosticResult>>,
    diagnostic_passed:bool,
    match_rx:Option<Receiver<MatchPageResult>>,
    multi_rx:Option<Receiver<MultiPageResult>>,
    multi_cancel:Arc<AtomicBool>,
    multi_interrupt:Arc<Mutex<Option<rusqlite::InterruptHandle>>>,
    all_pairs_rx:Option<Receiver<AllPairsResult>>,
    all_pairs_result:Option<Vec<(i64,i64,u64)>>,
    all_pairs_cancel:Arc<AtomicBool>,
    all_pairs_progress:Arc<Mutex<(usize,usize)>>,
    self_test_rx:Option<Receiver<TextResult>>,
    self_test_status:String,
    warm_rx:Option<Receiver<WarmResult>>,
    warm_cancel:Arc<AtomicBool>,
    warm_progress:Arc<Mutex<(u64,u64)>>,
    all_pairs_page:usize,
    multi_selected:Vec<i64>,
    multi_count:Option<u64>,
    multi_preview:Vec<MultiMatchRow>,
    multi_query:String,
    multi_page:usize,
    multi_descending:bool,
    result_page_rx:Option<Receiver<MatchPageResult>>,
    export_rx:Option<Receiver<TextResult>>,
    export_cancel:Arc<AtomicBool>,
    export_progress:Arc<Mutex<(u64,u64)>>,
    import_stats:Arc<Mutex<ImportStats>>,
    export_path:String,
    diagnostic_report:String,
    match_preview:Vec<MatchRow>,
    result_query:String,
    result_field_filter:String,
    result_page:usize,
    result_descending:bool,
    journal_rx:Option<Receiver<JournalResult>>,
    disk_space_rx:Option<Receiver<DiskSpaceResult>>,
    disk_space_bytes:Option<u64>,
    disk_space_error:Option<String>,
    resource_save_rx:Option<Receiver<ResourceSaveResult>>,
    journal_entries:Vec<OperationEntry>,
    journal_errors:Vec<ImportErrorEntry>,
    journal_show_errors:bool,
    import_cancel:Arc<AtomicBool>,
    import_started:Option<Instant>,
    resource_settings:ResourceSettings,
    resource_settings_status:String,
}
impl SnapshotApp{
    pub fn new(_cc:&eframe::CreationContext<'_>)->Self{
        let settings_path=std::env::current_exe().ok().and_then(|p|p.parent().map(|d|d.join("snapshot.settings")));
        let configured=settings_path.as_ref().and_then(|p|std::fs::read_to_string(p).ok()).map(|s|s.trim().to_string()).filter(|s|!s.is_empty());
        let data_dir=std::env::var("SNAPSHOT_DATA_DIR").ok().or(configured).unwrap_or_else(||"D:\\SnapshotData".into());
        let db_path=PathBuf::from(&data_dir).join("snapshot.sqlite");
        let export_path=PathBuf::from(&data_dir).join("matches.csv").display().to_string();
        let resource_settings_path=PathBuf::from(&data_dir).join("snapshot.resources.json");
        let mut resource_settings=std::fs::read_to_string(resource_settings_path).ok().and_then(|json|serde_json::from_str::<ResourceSettings>(&json).ok()).unwrap_or_default();
        resource_settings.clamp();
        let (startup_tx,startup_rx)=bounded(1);
        thread::spawn(move||{
            let result=Database::open(&db_path)
                .map(|db|(db,discover_known_sources(std::path::Path::new("D:\\baza")).unwrap_or_default()))
                .map_err(|error|error.to_string());
            let _=startup_tx.send(result);
        });
        Self{
            page:Page::Overview,data_dir,file_path:String::new(),source_name:String::new(),
            db:None,sources:vec![],source_search:String::new(),source_status_filter:"all".into(),source_sort_desc:true,selected_source_id:None,confirm_delete_source:None,discovered_files:vec![],startup_rx:Some(startup_rx),discovery_rx:None,source_refresh_rx:None,delete_source_rx:None,data_dir_switch_rx:None,
            left_id:String::new(),right_id:String::new(),match_count:None,
            status:"Запуск: подготовка локальной базы данных…".into(),import_rx:None,diagnostic_rx:None,diagnostic_passed:false,match_rx:None,multi_rx:None,multi_cancel:Arc::new(AtomicBool::new(false)),multi_interrupt:Arc::new(Mutex::new(None)),all_pairs_rx:None,all_pairs_result:None,all_pairs_cancel:Arc::new(AtomicBool::new(false)),all_pairs_progress:Arc::new(Mutex::new((0,0))),self_test_rx:None,self_test_status:"Не запускался".into(),warm_rx:None,warm_cancel:Arc::new(AtomicBool::new(false)),warm_progress:Arc::new(Mutex::new((0,0))),all_pairs_page:0,multi_selected:vec![],multi_count:None,multi_preview:vec![],multi_query:String::new(),multi_page:0,multi_descending:false,result_page_rx:None,export_rx:None,export_cancel:Arc::new(AtomicBool::new(false)),export_progress:Arc::new(Mutex::new((0,0))),
            import_stats:Arc::new(Mutex::new(ImportStats::default())),
            export_path,
            diagnostic_report:String::new(),match_preview:vec![],result_query:String::new(),result_field_filter:String::new(),result_page:0,result_descending:false,journal_rx:None,disk_space_rx:None,disk_space_bytes:None,disk_space_error:None,resource_save_rx:None,journal_entries:vec![],journal_errors:vec![],journal_show_errors:false,
            import_cancel:Arc::new(AtomicBool::new(false)),import_started:None,
            resource_settings,resource_settings_status:"Параметры по умолчанию".into()
        }
    }
    fn refresh_discovery(&mut self){
        if self.discovery_rx.is_some() { return; }
        let (tx, rx) = bounded(1);
        self.discovery_rx = Some(rx);
        thread::spawn(move || {
            let result = discover_known_sources(std::path::Path::new("D:\\baza"))
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }
    fn refresh_disk_space(&mut self) {
        if self.disk_space_rx.is_some() { return; }
        let path = PathBuf::from(&self.data_dir);
        let (tx, rx) = bounded(1);
        self.disk_space_rx = Some(rx);
        thread::spawn(move || {
            let result = fs2::available_space(&path).map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }
    fn load_journal(&mut self, show_errors: bool) {
        if self.journal_rx.is_some() { return; }
        let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let (tx, rx) = bounded(1);
        self.journal_show_errors = show_errors;
        self.journal_rx = Some(rx);
        self.status = if show_errors { "Загружаем ошибки импорта…".into() } else { "Загружаем историю операций…".into() };
        thread::spawn(move || {
            let result = Database::open(&path).and_then(|db| {
                if show_errors {
                    db.recent_errors(500).map(JournalData::Errors)
                } else {
                    db.recent_operations(200).map(JournalData::Operations)
                }
            }).map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }
    fn refresh_sources(&mut self){
        if self.source_refresh_rx.is_some() { return; }
        if self.db.is_none() {
            self.sources.clear();
            return;
        }
        let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let (tx, rx) = bounded(1);
        self.source_refresh_rx = Some(rx);
        thread::spawn(move || {
            let result = Database::open(&path)
                .and_then(|db| db.sources())
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }
    fn change_data_dir(&mut self, path: PathBuf) {
        if self.data_dir_switch_rx.is_some() || self.resource_save_rx.is_some() || self.disk_space_rx.is_some() || self.source_refresh_rx.is_some() || self.delete_source_rx.is_some() || self.journal_rx.is_some() || self.self_test_rx.is_some() || self.import_rx.is_some() || self.diagnostic_rx.is_some() || self.match_rx.is_some() || self.multi_rx.is_some() || self.all_pairs_rx.is_some() || self.warm_rx.is_some() || self.result_page_rx.is_some() || self.export_rx.is_some() || self.startup_rx.is_some() || self.discovery_rx.is_some() {
            self.status = "Нельзя менять каталог во время активной операции".into();
            return;
        }
        let (tx, rx) = bounded(1);
        self.data_dir_switch_rx = Some(rx);
        self.status = format!("Подключаем хранилище {}…", path.display());
        thread::spawn(move || {
            let result = (|| -> anyhow::Result<(PathBuf, Database, ResourceSettings, Result<(), String>)> {
                std::fs::create_dir_all(&path)?;
                let db = Database::open(&path.join("snapshot.sqlite"))?;
                let resource_path = path.join("snapshot.resources.json");
                let mut resource_settings = std::fs::read_to_string(resource_path).ok()
                    .and_then(|json| serde_json::from_str::<ResourceSettings>(&json).ok())
                    .unwrap_or_default();
                resource_settings.clamp();
                let settings_result = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|parent| parent.join("snapshot.settings")))
                    .ok_or_else(|| std::io::Error::other("не удалось определить каталог EXE"))
                    .and_then(|settings| std::fs::write(settings, path.display().to_string()))
                    .map_err(|error| error.to_string());
                Ok((path, db, resource_settings, settings_result))
            })().map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }
    fn request_result_page(&mut self) {
        if self.result_page_rx.is_some() || self.match_rx.is_some() { return; }
        let Some((left,right)) = self.left_id.parse::<i64>().ok().zip(self.right_id.parse::<i64>().ok()) else { return; };
        if left == right { return; }
        let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let query = self.result_query.clone();
        let field_filter = self.result_field_filter.clone();
        let descending = self.result_descending;
        let offset = self.result_page.saturating_mul(100);
        let (tx,rx) = bounded(1);
        self.result_page_rx = Some(rx);
        self.status = format!("Загрузка страницы {}…", self.result_page + 1);
        thread::spawn(move || {
            let result = (|| -> anyhow::Result<(u64,Vec<MatchRow>)> {
                let db = Database::open(&path)?;
                matching::page_matches(&db.conn,left,right,&query,&field_filter,descending,100,offset)
            })().map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }

    fn request_multi_page(&mut self) {
        if self.multi_rx.is_some() || self.multi_selected.len() < 2 { return; }
        let ids = self.multi_selected.clone();
        let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let query = self.multi_query.clone();
        let descending = self.multi_descending;
        let offset = self.multi_page.saturating_mul(100);
        let (tx, rx) = bounded(1);
        self.multi_rx = Some(rx);
        self.multi_cancel.store(false, Ordering::Relaxed);
        if let Ok(mut handle) = self.multi_interrupt.lock() { *handle = None; }
        let cancel = Arc::clone(&self.multi_cancel);
        let interrupt = Arc::clone(&self.multi_interrupt);
        self.status = format!("Загрузка страницы {} multi-source…", self.multi_page + 1);
        thread::spawn(move || {
            let result = (|| -> anyhow::Result<(u64, Vec<MultiMatchRow>)> {
                let db = Database::open(&path)?;
                for id in &ids { if !db.source_exists(*id)? { anyhow::bail!("источник #{id} не существует"); } }
                let details = format!("sources={}", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
                let operation_id = db.start_operation("multi-source matching", &details)?;
                let handle = db.conn.get_interrupt_handle();
                if let Ok(mut slot) = interrupt.lock() { *slot = Some(handle); }
                let result = if cancel.load(Ordering::Relaxed) {
                    Err(anyhow::anyhow!("multi-source matching cancelled by user"))
                } else {
                    crate::multi_matching::page_multi_matches(&db.conn, &ids, &query, descending, 100, offset)
                };
                if let Ok(mut slot) = interrupt.lock() { *slot = None; }
                match &result {
                    Ok((count, _)) => {
                        let _ = db.finish_operation(operation_id, "completed", Some(*count), None);
                    }
                    Err(error) => {
                        let cancelled = cancel.load(Ordering::Relaxed) || error.to_string().to_ascii_lowercase().contains("interrupt") || error.to_string().contains("cancelled");
                        let status = if cancelled { "cancelled" } else { "failed" };
                        let _ = db.finish_operation(operation_id, status, None, Some(&error.to_string()));
                    }
                }
                result
            })().map_err(|error| error.to_string());
            if let Ok(mut slot) = interrupt.lock() { *slot = None; }
            let _ = tx.send(result);
        });
    }

    fn export_matches_with(&mut self, format: &str) {
        if self.export_rx.is_some() || self.import_rx.is_some() || self.match_rx.is_some() || self.all_pairs_rx.is_some() || self.result_page_rx.is_some() {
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
    fn start_matching_self_test(&mut self) {
        if self.import_rx.is_some() || self.match_rx.is_some() || self.multi_rx.is_some() || self.all_pairs_rx.is_some() || self.warm_rx.is_some() || self.result_page_rx.is_some() || self.export_rx.is_some() || self.diagnostic_rx.is_some() || self.self_test_rx.is_some() {
            self.status = "Дождитесь завершения текущей операции".into();
            return;
        }
        let (tx, rx) = bounded(1);
        self.self_test_rx = Some(rx);
        self.self_test_status = "Выполняется проверка…".into();
        self.status = "Самопроверка механизма сопоставления выполняется в отдельной временной базе…".into();
        thread::spawn(move || {
            let result = crate::self_test::run_matching_self_test()
                .map(|_| "PASS · 3 проверки пройдены: точное совпадение, источники и порядок".to_string())
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }

    fn recover_database_async(&mut self, reason: &str) {
        let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let (tx, rx) = bounded(1);
        self.startup_rx = Some(rx);
        self.status = format!("{reason}; восстановление подключения к базе…");
        thread::spawn(move || {
            let result = Database::open(&path)
                .map(|db| (db, discover_known_sources(std::path::Path::new("D:\\baza")).unwrap_or_default()))
                .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }

    fn start_diagnostics(&mut self) {
        if self.import_rx.is_some() || self.match_rx.is_some() || self.multi_rx.is_some() || self.all_pairs_rx.is_some() || self.warm_rx.is_some() || self.result_page_rx.is_some() || self.export_rx.is_some() || self.diagnostic_rx.is_some() {
            self.status = "Дождитесь завершения текущей операции".into();
            return;
        }
        let path = PathBuf::from(self.file_path.trim());
        if path.as_os_str().is_empty() {
            self.status = "Укажите путь к файлу".into();
            return;
        }
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
        let logical = name.strip_suffix(".gz").unwrap_or(&name);
        if ![".csv", ".tsv", ".jsonl", ".ndjson", ".txt", ".hex"].iter().any(|ext| logical.ends_with(ext)) {
            self.status = "Формат файла не поддерживается".into();
            return;
        }
        self.diagnostic_passed = false;
        self.diagnostic_report.clear();
        let (tx, rx) = bounded(1);
        self.diagnostic_rx = Some(rx);
        self.status = "Проверка структуры и выборки файла…".into();
        let inspected_path = path.display().to_string();
        thread::spawn(move || {
            let result = diagnostics::inspect_file(&path).map(|d| {
                let supported = d.valid_address_samples > 0
                    && (d.detected_format.starts_with("JSONL") || d.detected_format.starts_with("CSV")
                        || d.detected_format.starts_with("TSV") || d.detected_format.starts_with("TXT"))
                    || d.opaque20_samples > 0 && d.detected_format.starts_with("HEX");
                let report = format!(
                    "Формат: {}\nУверенность: {}\nРазмер: {} байт\nGZIP: {}\nПроба ограничена: {}\nUTF-8: {}\nРазделитель: {}\nЗаголовки: {}\nСтрок образца: {}\nВалидные адреса: {}\nOpaque20: {}\nОшибки образца: {}\n{}",
                    d.detected_format, d.confidence, d.physical_bytes, d.gzip, d.sample_truncated, d.utf8_valid,
                    d.delimiter, d.headers.join(", "), d.sample_rows, d.valid_address_samples,
                    d.opaque20_samples, d.invalid_samples, d.notes.join("; ")
                );
                (report, supported, inspected_path)
            }).map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
    }

    fn start_import(&mut self){
        if self.diagnostic_rx.is_some() || self.match_rx.is_some() || self.multi_rx.is_some() || self.all_pairs_rx.is_some() || self.warm_rx.is_some() || self.export_rx.is_some() {
            self.status="Дождитесь завершения сопоставления или экспорта".into();
            return;
        }
        let path=PathBuf::from(self.file_path.trim());
        if path.as_os_str().is_empty() {
            self.status="Выберите файл и выполните проверку".into();
            return;
        }
        let file_name=path.file_name().and_then(|name|name.to_str()).unwrap_or("").to_ascii_lowercase();
        let logical_name=file_name.strip_suffix(".gz").unwrap_or(&file_name);
        let supported_extension=[".csv",".tsv",".jsonl",".ndjson",".txt",".hex"]
            .iter().any(|extension|logical_name.ends_with(*extension));
        if !supported_extension {
            self.status="Импорт заблокирован: расширение файла не поддерживается".into();
            return;
        }

        if !self.diagnostic_passed {
            self.status = "Сначала выполните проверку формата и просмотрите её результат".into();
            return;
        }
        let diagnostic_report = self.diagnostic_report.clone();
        let Some(db)=self.db.take() else {self.status="База данных недоступна".into();return};
        let data_dir=PathBuf::from(&self.data_dir);
        let name=if self.source_name.trim().is_empty(){
            path.file_name().map(|name|name.to_string_lossy().into_owned()).unwrap_or_else(||"import".into())
        }else{self.source_name.clone()};
        let (tx,rx)=bounded(1);
        self.import_rx=Some(rx);        self.import_stats=Arc::new(Mutex::new(ImportStats::default()));
        let progress=Arc::clone(&self.import_stats);
        self.import_cancel.store(false,Ordering::Relaxed);
        self.import_started=Some(Instant::now());
        let cancel=Arc::clone(&self.import_cancel);
        let limits=self.resource_settings.clone();
        importer::set_resource_limits(limits.batch_rows,limits.queue_batches,limits.memory_limit_mib,limits.disk_reserve_mib,limits.cpu_percent);
        self.status="Импорт выполняется в фоновом потоке".into();
        thread::spawn(move||{
            // Keep filesystem probes, the disk-space preflight and the importer
            // off the UI thread. The preflight is advisory; the importer also
            // enforces the configured reserve before each committed batch.
            let mut database = db;
            let result = (|| -> anyhow::Result<(ImportStats,String)> {
                let input_size=std::fs::metadata(&path).map(|m|m.len()).unwrap_or(0);
                let compressed=path.file_name().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase().ends_with(".gz");
                let required=if compressed {1024u64*1024*1024} else {input_size.saturating_mul(3).saturating_add(512u64*1024*1024)};
                let available=fs2::available_space(&data_dir).unwrap_or(0);
                if available<required {
                    anyhow::bail!("Недостаточно места на диске: свободно {} MiB, предварительно требуется {} MiB",available/1024/1024,required/1024/1024);
                }
                let stats = importer::import_file_with_progress(&mut database,&path,&name,progress,cancel)?;
                Ok((stats,diagnostic_report))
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
        let source_refresh_poll = self.source_refresh_rx.as_ref().map(|rx| rx.try_recv());
        match source_refresh_poll {
            Some(Ok(Ok(sources))) => {
                self.sources = sources;
                self.source_refresh_rx = None;
            }
            Some(Ok(Err(error))) => {
                self.source_refresh_rx = None;
                self.status = format!("Не удалось обновить список источников: {error}");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.source_refresh_rx = None;
                self.status = "Поток обновления источников завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let delete_source_poll = self.delete_source_rx.as_ref().map(|rx| rx.try_recv());
        match delete_source_poll {
            Some(Ok(Ok(source_id))) => {
                self.delete_source_rx = None;
                self.status = format!("Источник #{source_id} и его записи удалены из индекса");
                self.selected_source_id = None;
                self.confirm_delete_source = None;
                self.multi_selected.retain(|id| *id != source_id);
                if self.left_id == source_id.to_string() { self.left_id.clear(); self.match_count = None; self.match_preview.clear(); }
                if self.right_id == source_id.to_string() { self.right_id.clear(); self.match_count = None; self.match_preview.clear(); }
                self.refresh_sources();
            }
            Some(Ok(Err(error))) => {
                self.delete_source_rx = None;
                self.confirm_delete_source = None;
                self.status = format!("Не удалось удалить источник: {error}");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.delete_source_rx = None;
                self.confirm_delete_source = None;
                self.status = "Поток удаления источника завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let data_dir_switch_poll = self.data_dir_switch_rx.as_ref().map(|rx| rx.try_recv());
        match data_dir_switch_poll {
            Some(Ok(Ok((path, db, resource_settings, settings_result)))) => {
                self.data_dir_switch_rx = None;
                self.db = Some(db);
                self.disk_space_bytes = None;
                self.disk_space_error = None;
                self.selected_source_id = None;
                self.confirm_delete_source = None;
                self.data_dir = path.display().to_string();
                self.left_id.clear();
                self.right_id.clear();
                self.match_count = None;
                self.match_preview.clear();
                self.journal_entries.clear();
                self.journal_errors.clear();
                self.import_stats = Arc::new(Mutex::new(ImportStats::default()));
                self.import_started = None;
                self.import_cancel.store(false, Ordering::Relaxed);
                self.export_path = path.join("matches.csv").display().to_string();
                self.resource_settings = resource_settings;
                self.resource_settings_status = "Параметры загружены из каталога данных".into();
                self.refresh_sources();
                self.status = match settings_result {
                    Ok(()) => "Каталог данных изменён; настройка сохранена".into(),
                    Err(error) => format!("Каталог данных изменён, но настройка не сохранена: {error}"),
                };
            }
            Some(Ok(Err(error))) => {
                self.data_dir_switch_rx = None;
                self.status = format!("Не удалось подключить новое хранилище: {error}");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.data_dir_switch_rx = None;
                self.status = "Поток подключения хранилища завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let resource_save_poll = self.resource_save_rx.as_ref().map(|rx| rx.try_recv());
        match resource_save_poll {
            Some(Ok(Ok(()))) => { self.resource_save_rx = None; self.resource_settings_status = "Ограничения сохранены".into(); }
            Some(Ok(Err(error))) => { self.resource_save_rx = None; self.resource_settings_status = format!("Ошибка сохранения: {error}"); }
            Some(Err(TryRecvError::Disconnected)) => { self.resource_save_rx = None; self.resource_settings_status = "Не удалось сохранить параметры: поток завершился аварийно".into(); }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let disk_space_poll = self.disk_space_rx.as_ref().map(|rx| rx.try_recv());
        match disk_space_poll {
            Some(Ok(Ok(bytes))) => { self.disk_space_bytes = Some(bytes); self.disk_space_error = None; self.disk_space_rx = None; }
            Some(Ok(Err(error))) => { self.disk_space_rx = None; self.disk_space_bytes = None; self.disk_space_error = Some(error.clone()); self.status = format!("Не удалось получить свободное место: {error}"); }
            Some(Err(TryRecvError::Disconnected)) => { self.disk_space_rx = None; self.disk_space_bytes = None; self.disk_space_error = Some("Поток проверки завершился аварийно".into()); self.status = "Проверка свободного места завершилась аварийно".into(); }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
            None => {}
        }
        let journal_poll = self.journal_rx.as_ref().map(|rx| rx.try_recv());
        match journal_poll {
            Some(Ok(Ok(JournalData::Operations(entries)))) => {
                self.journal_entries = entries;
                self.journal_rx = None;
                self.status = "История операций обновлена".into();
            }
            Some(Ok(Ok(JournalData::Errors(errors)))) => {
                self.journal_errors = errors;
                self.journal_rx = None;
                self.status = "Список ошибок импорта обновлён".into();
            }
            Some(Ok(Err(error))) => {
                self.journal_rx = None;
                self.status = format!("Не удалось загрузить журнал: {error}");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.journal_rx = None;
                self.status = "Поток загрузки журнала завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let discovery_poll = self.discovery_rx.as_ref().map(|rx| rx.try_recv());
        match discovery_poll {
            Some(Ok(Ok(files))) => { self.discovered_files = files; self.discovery_rx = None; }
            Some(Ok(Err(error))) => { self.discovery_rx = None; self.status = format!("Не удалось обновить список файлов: {error}"); }
            Some(Err(TryRecvError::Disconnected)) => { self.discovery_rx = None; self.status = "Сканирование папки завершилось аварийно".into(); }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
            None => {}
        }
        let diagnostic_poll = self.diagnostic_rx.as_ref().map(|rx| rx.try_recv());
        match diagnostic_poll {
            Some(Ok(Ok((report, supported, inspected_path)))) => {
                let current_path = PathBuf::from(self.file_path.trim()).display().to_string();
                let same_file = current_path == inspected_path;
                self.diagnostic_report = report;
                self.diagnostic_passed = supported && same_file;
                self.diagnostic_rx = None;
                self.status = if self.diagnostic_passed {
                    "Проверка пройдена. Просмотрите отчёт и подтвердите импорт.".into()
                } else if !same_file {
                    "Путь к файлу изменился во время проверки. Запустите диагностику повторно.".into()
                } else {
                    "Формат или адресные поля не подтверждены; импорт заблокирован.".into()
                };
            }
            Some(Ok(Err(error))) => {
                self.diagnostic_rx = None;
                self.diagnostic_passed = false;
                self.status = format!("Ошибка диагностики: {error}");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.diagnostic_rx = None;
                self.diagnostic_passed = false;
                self.status = "Поток диагностики завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let match_poll=self.match_rx.as_ref().map(|rx|rx.try_recv());
        match match_poll {
            Some(Ok(Ok((count,rows))))=>{
                self.match_count=Some(count);
                self.match_preview=rows;
                self.result_page=0;
                self.result_query.clear();
                self.result_descending=false;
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
        let multi_poll=self.multi_rx.as_ref().map(|rx|rx.try_recv());
        match multi_poll {
            Some(Ok(Ok((count,rows))))=>{
                self.multi_count=Some(count);
                self.multi_preview=rows;
                self.multi_rx=None;
                if let Ok(mut handle) = self.multi_interrupt.lock() { *handle = None; }
                self.status=format!("Multi-source завершён · {count} уникальных пересечений");
            }
            Some(Ok(Err(error)))=>{
                self.multi_rx=None;
                self.multi_count=None;
                self.multi_preview.clear();
                self.status=if self.multi_cancel.load(Ordering::Relaxed) || error.to_ascii_lowercase().contains("interrupt") || error.contains("multi-source matching cancelled by user") { "Сопоставление нескольких источников остановлено".into() } else { format!("Ошибка multi-source: {error}") };
                if let Ok(mut handle) = self.multi_interrupt.lock() { *handle = None; }
            }
            Some(Err(TryRecvError::Disconnected))=>{
                self.multi_rx=None;
                if let Ok(mut handle) = self.multi_interrupt.lock() { *handle = None; }
                self.status="Поток multi-source завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty))=>ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None=>{}
        }
        let warm_poll = self.warm_rx.as_ref().map(|rx| rx.try_recv());
        match warm_poll {
            Some(Ok(Ok(rows))) => { self.warm_rx = None; self.status = format!("Прогрев индексов завершён · прочитано {rows} значений"); }
            Some(Ok(Err(error))) => { self.warm_rx = None; self.status = if error.contains("warmup cancelled by user") { "Прогрев индексов отменён".into() } else { format!("Ошибка прогрева индексов: {error}") }; }
            Some(Err(TryRecvError::Disconnected)) => { self.warm_rx = None; self.status = "Поток прогрева индексов завершился аварийно".into(); }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
            None => {}
        }
        let all_pairs_poll = self.all_pairs_rx.as_ref().map(|rx| rx.try_recv());
        match all_pairs_poll {
            Some(Ok(Ok(results))) => {
                let total = results.len();
                self.all_pairs_result = Some(results);
                self.all_pairs_page = 0;
                self.all_pairs_rx = None;
                self.status = format!("Сравнение всех пар завершено · {total} пар");
            }
            Some(Ok(Err(error))) => {
                self.all_pairs_rx = None;
                self.all_pairs_result = None;
                self.status = if error.contains("all-pairs comparison cancelled by user") { "Сравнение всех пар отменено".into() } else { format!("Ошибка сравнения всех пар: {error}") };
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.all_pairs_rx = None;
                self.all_pairs_result = None;
                self.status = "Поток сравнения всех пар завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            None => {}
        }
        let self_test_poll = self.self_test_rx.as_ref().map(|rx| rx.try_recv());
        match self_test_poll {
            Some(Ok(Ok(report))) => {
                self.self_test_status = report.clone();
                self.status = format!("Самопроверка завершена · {report}");
                self.self_test_rx = None;
            }
            Some(Ok(Err(error))) => {
                self.self_test_status = format!("FAIL · {error}");
                self.status = format!("Самопроверка не пройдена: {error}");
                self.self_test_rx = None;
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.self_test_status = "FAIL · тестовый поток завершился аварийно".into();
                self.status = self.self_test_status.clone();
                self.self_test_rx = None;
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
            None => {}
        }
        let result_page_poll = self.result_page_rx.as_ref().map(|rx| rx.try_recv());
        match result_page_poll {
            Some(Ok(Ok((count, rows)))) => {
                self.match_count = Some(count);
                self.match_preview = rows;
                self.result_page_rx = None;
                self.status = format!("Загружена страница {} результатов", self.result_page + 1);
            }
            Some(Ok(Err(error))) => {
                self.result_page_rx = None;
                self.status = format!("Ошибка загрузки результатов: {error}");
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.result_page_rx = None;
                self.status = "Поток загрузки результатов завершился аварийно".into();
            }
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
            None => {}
        }
        let export_poll=self.export_rx.as_ref().map(|rx|rx.try_recv());
        match export_poll {
            Some(Ok(result))=>{
                self.status=result.unwrap_or_else(|error|if error.contains("export cancelled by user"){"Экспорт отменён; неполный файл удалён".into()}else{format!("Ошибка экспорта: {error}")});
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
                        "Импорт остановлен. Уже записанные пакеты сохранены; повторный запуск продолжит дозаполнение без дублей.".into(),
                    Err(error) => format!("Импорт прерван; записанные пакеты сохранены, источник помечен для повторной проверки: {error}"),
                };
                self.import_rx = None;
                self.refresh_sources();
            }
            Some(Ok(Err(error))) => {
                self.import_rx = None;
                self.recover_database_async(&format!("Не удалось открыть базу для импорта: {error}"));
            }
            Some(Err(TryRecvError::Empty)) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.import_rx = None;
                self.recover_database_async("Фоновый поток импорта завершился аварийно; проверьте базу и журнал");
            }
            None => {}
        }
        let busy = self.resource_save_rx.is_some() || self.data_dir_switch_rx.is_some() || self.source_refresh_rx.is_some() || self.delete_source_rx.is_some() || self.journal_rx.is_some() || self.import_rx.is_some() || self.match_rx.is_some() || self.multi_rx.is_some() || self.all_pairs_rx.is_some() || self.warm_rx.is_some() || self.result_page_rx.is_some() || self.export_rx.is_some() || self.diagnostic_rx.is_some() || self.self_test_rx.is_some() || self.discovery_rx.is_some();
        let records: i64 = self.sources.iter().fold(0_i64, |total, source| total.saturating_add(source.record_count.max(0)));
        let ready = self.db.is_some();
        let (page_title, page_subtitle) = match self.page {
            Page::Overview => ("Обзор системы", "Состояние локального индекса и быстрый доступ к рабочим операциям"),
            Page::Import => ("Импорт данных", "Проверка, регистрация и потоковая загрузка наборов"),
            Page::Matching => ("Сопоставление", "Поиск точных пересечений между источниками"),
            Page::Results => ("Результаты", "Просмотр, фильтрация и экспорт найденных совпадений"),
            Page::Monitoring => ("Мониторинг", "Текущие операции, скорость и состояние обработки"),
            Page::Journal => ("Журнал операций", "История запусков, завершений и ошибок"),
            Page::Settings => ("Настройки", "Локальное хранилище и параметры использования ресурсов"),
        };
        egui::Panel::top("top").show(ui, |ui| {
            egui::Frame::new()
                .fill(egui::Color32::from_rgb(18, 27, 40))
                .inner_margin(egui::Margin::symmetric(22, 12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.heading(egui::RichText::new("SNAPSHOT").size(21.0).strong().color(egui::Color32::from_rgb(239, 245, 252)));
                                ui.label(egui::RichText::new("2.0  /  DATA WORKSPACE").small().strong().color(egui::Color32::from_rgb(111, 151, 194)));
                            });
                            ui.label(egui::RichText::new(page_subtitle).small().color(egui::Color32::from_rgb(147, 165, 188)));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (label, color, dot) = if busy {
                                ("ВЫПОЛНЯЕТСЯ", egui::Color32::from_rgb(241, 190, 101), "●")
                            } else if ready {
                                ("ХРАНИЛИЩЕ ГОТОВО", egui::Color32::from_rgb(111, 211, 159), "●")
                            } else {
                                ("ПОДКЛЮЧЕНИЕ", egui::Color32::from_gray(160), "○")
                            };
                            egui::Frame::new()
                                .fill(egui::Color32::from_rgb(29, 42, 59))
                                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 72, 96)))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(12, 7))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new(format!("{dot}  {label}")).small().strong().color(color));
                                });
                        });
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(page_title).strong().color(egui::Color32::from_rgb(221, 232, 246)));
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("·").color(egui::Color32::from_gray(100)));
                        ui.label(egui::RichText::new(&self.status).small().color(egui::Color32::from_rgb(158, 177, 200)));
                    });
                });
        });
        egui::Panel::left("navigation").resizable(false).default_size(226.0).show(ui, |ui| {
            ui.add_space(18.0);
            ui.label(egui::RichText::new("РАБОЧИЕ РАЗДЕЛЫ").small().strong().color(egui::Color32::from_rgb(112, 145, 182)));
            ui.add_space(9.0);
            let nav_groups: [(&str, &[(Page, &str, &str)]); 3] = [
                ("АНАЛИТИКА", &[(Page::Overview, "⌂", "Обзор"), (Page::Matching, "⇄", "Сопоставление"), (Page::Results, "▤", "Результаты")]),
                ("ДАННЫЕ", &[(Page::Import, "＋", "Импорт данных"), (Page::Monitoring, "◷", "Мониторинг")]),
                ("СИСТЕМА", &[(Page::Journal, "≡", "Журнал операций"), (Page::Settings, "⚙", "Настройки")]),
            ];
            for (group, items) in nav_groups {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(group).small().strong().color(egui::Color32::from_rgb(100, 125, 154)));
                ui.add_space(4.0);
                for (page, glyph, label) in items {
                    let active = self.page == *page;
                    let fill = if active { egui::Color32::from_rgb(35, 76, 119) } else { egui::Color32::TRANSPARENT };
                    let stroke = if active { egui::Stroke::new(1.0, egui::Color32::from_rgb(67, 127, 184)) } else { egui::Stroke::NONE };
                    let button = egui::Button::new(
                        egui::RichText::new(format!(" {glyph}    {label}"))
                            .size(14.0)
                            .color(if active { egui::Color32::from_rgb(240, 247, 255) } else { egui::Color32::from_rgb(178, 193, 211) })
                            .strong()
                    ).fill(fill).stroke(stroke).corner_radius(egui::CornerRadius::same(7))
                        .min_size(egui::vec2(ui.available_width(), 42.0));
                    if ui.add(button).clicked() { self.page = *page; }
                    ui.add_space(3.0);
                }
            }
            ui.add_space(16.0);
            egui::Frame::new()
                .fill(egui::Color32::from_rgb(22, 33, 48))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(43, 59, 79)))
                .corner_radius(egui::CornerRadius::same(9))
                .inner_margin(egui::Margin::symmetric(11, 10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("ЛОКАЛЬНЫЙ ИНДЕКС").small().strong().color(egui::Color32::from_rgb(119, 151, 187)));
                    ui.add_space(5.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("●").color(if ready { egui::Color32::from_rgb(111, 211, 159) } else { egui::Color32::from_gray(145) }));
                        ui.label(if ready { "Подключён" } else { "Подключение…" });
                    });
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(format!("{} источников", self.sources.len())).strong().color(egui::Color32::from_rgb(224, 234, 246)));
                    ui.label(egui::RichText::new(format!("{records} записей")).small().color(egui::Color32::from_rgb(151, 170, 192)));
                });
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.separator();
                ui.label(egui::RichText::new("SNAPSHOT 2.0  ·  LOCAL FIRST").small().color(egui::Color32::from_gray(125)));
            });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(8.0);
                fn source_label(sources: &[SourceInfo], id: &str) -> String {
                    id.parse::<i64>().ok()
                        .and_then(|n| sources.iter().find(|source| source.id == n))
                        .map(|source| format!("{} · {} записей · {}", source.name, source.record_count, source_status_label(&source.status)))
                        .unwrap_or_else(|| "Источник не выбран".into())
                }
                match self.page {
                    Page::Overview => {
                        ui.label(egui::RichText::new("Состояние локального хранилища и быстрый доступ к основным операциям.").color(egui::Color32::from_rgb(145, 164, 187)));
                        ui.add_space(12.0);
                        ui.columns(4, |cols| {
                            let metrics = [
                                ("ИСТОЧНИКИ", self.sources.len().to_string()),
                                ("ЗАПИСИ В ИНДЕКСЕ", records.to_string()),
                                ("ГОТОВЫЕ НАБОРЫ", self.sources.iter().filter(|source| source.status == "completed").count().to_string()),
                                ("СОВПАДЕНИЯ", self.match_count.map(|n| n.to_string()).unwrap_or_else(|| "—".into()))
                            ];
                            for (i, col) in cols.iter_mut().enumerate() {
                                egui::Frame::new()
                                    .fill(egui::Color32::from_rgb(23, 35, 51))
                                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(45, 64, 87)))
                                    .corner_radius(egui::CornerRadius::same(9))
                                    .inner_margin(egui::Margin::symmetric(14, 12))
                                    .show(col, |ui| {
                                        ui.set_min_height(82.0);
                                        ui.label(egui::RichText::new(metrics[i].0).small().strong().color(egui::Color32::from_rgb(139, 160, 184)));
                                        ui.add_space(3.0);
                                        ui.heading(egui::RichText::new(&metrics[i].1).size(26.0).strong().color(egui::Color32::from_rgb(235, 243, 252)));
                                    });
                            }
                        });
                        ui.add_space(10.0);
                        let ready_sources = self.sources.iter().filter(|source| source.status == "completed").count();
                        let importing_sources = self.sources.iter().filter(|source| source.status == "running").count();
                        let paused_sources = self.sources.iter().filter(|source| source.status == "paused").count();
                        let failed_sources = self.sources.iter().filter(|source| source.status == "failed").count();
                        let pending_sources = self.sources.iter().filter(|source| source.status == "pending").count();
                        ui.label(egui::RichText::new("СОСТОЯНИЕ ИСТОЧНИКОВ").small().strong().color(egui::Color32::from_rgb(139, 160, 184)));
                        ui.horizontal_wrapped(|ui| {
                            for (label, count, color) in [
                                ("Готовы", ready_sources, egui::Color32::from_rgb(104, 198, 146)),
                                ("Импортируются", importing_sources, egui::Color32::from_rgb(112, 174, 231)),
                                ("Приостановлены", paused_sources, egui::Color32::from_rgb(235, 181, 91)),
                                ("Ожидают", pending_sources, egui::Color32::from_gray(155)),
                                ("С ошибкой", failed_sources, egui::Color32::from_rgb(225, 119, 119)),
                            ] {
                                egui::Frame::new()
                                    .fill(egui::Color32::from_rgb(26, 37, 52))
                                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(48, 64, 84)))
                                    .corner_radius(egui::CornerRadius::same(7))
                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new(count.to_string()).strong().color(color));
                                            ui.label(egui::RichText::new(label).small().color(egui::Color32::from_rgb(190, 202, 217)));
                                        });
                                    });
                            }
                        });
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.button("＋ Добавить данные").clicked() { self.page = Page::Import; }
                            if ui.button("⇄ Сопоставить").clicked() { self.page = Page::Matching; }
                            if ui.button("↓ Результаты").clicked() { self.page = Page::Results; }
                        });
                        ui.add_space(14.0);
                        ui.heading("Источники");
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            if self.sources.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(12.0);
                                    ui.label(egui::RichText::new("Здесь пока пусто").strong());
                                    ui.label("Добавьте первый файл, чтобы создать источник данных.");
                                    if ui.button("Выбрать файл").clicked() { self.page = Page::Import; }
                                    ui.add_space(12.0);
                                });
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.source_search)
                                        .hint_text("Поиск по названию или пути…")
                                        .desired_width(240.0));
                                    egui::ComboBox::from_id_salt("source_status_filter")
                                        .selected_text(match self.source_status_filter.as_str() {
                                            "completed" => "Готовые",
                                            "running" => "Импортируются",
                                            "paused" => "Приостановлены",
                                            "failed" => "С ошибкой",
                                            "pending" => "Ожидают",
                                            _ => "Все статусы",
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(&mut self.source_status_filter, "all".into(), "Все статусы");
                                            ui.selectable_value(&mut self.source_status_filter, "completed".into(), "Готовые");
                                            ui.selectable_value(&mut self.source_status_filter, "running".into(), "Импортируются");
                                            ui.selectable_value(&mut self.source_status_filter, "paused".into(), "Приостановлены");
                                            ui.selectable_value(&mut self.source_status_filter, "failed".into(), "С ошибкой");
                                            ui.selectable_value(&mut self.source_status_filter, "pending".into(), "Ожидают");
                                        });
                                    if ui.button(if self.source_sort_desc { "Сначала новые ↓" } else { "Сначала старые ↑" }).clicked() {
                                        self.source_sort_desc = !self.source_sort_desc;
                                    }
                                    if ui.small_button("Сбросить").clicked() {
                                        self.source_search.clear();
                                        self.source_status_filter = "all".into();
                                        self.source_sort_desc = true;
                                    }
                                });
                                let needle = self.source_search.trim().to_lowercase();
                                let mut sources = self.sources.iter()
                                    .filter(|source| self.source_status_filter == "all" || source.status == self.source_status_filter)
                                    .filter(|source| needle.is_empty()
                                        || source.name.to_lowercase().contains(&needle)
                                        || source.path.to_lowercase().contains(&needle))
                                    .collect::<Vec<_>>();
                                sources.sort_by_key(|source| source.id);
                                if self.source_sort_desc { sources.reverse(); }
                                ui.label(egui::RichText::new(format!("Показано {} из {} источников", sources.len(), self.sources.len()))
                                    .small().color(egui::Color32::from_gray(145)));
                                if sources.is_empty() {
                                    ui.label("По заданным условиям источники не найдены.");
                                }
                                egui::Grid::new("sources_overview").striped(true).show(ui, |ui| {
                                    ui.strong("Источник / файл"); ui.strong("Записей"); ui.strong("Статус"); ui.strong("ID"); ui.strong(""); ui.end_row();
                                    for source in &sources {
                                        ui.vertical(|ui| {
                                            ui.label(egui::RichText::new(&source.name).strong());
                                            ui.add(egui::Label::new(egui::RichText::new(&source.path).small().color(egui::Color32::from_gray(135))).wrap());
                                        });
                                        ui.label(egui::RichText::new(source.record_count.to_string()).monospace().strong());
                                        ui.label(egui::RichText::new(source_status_label(&source.status)).small().strong().color(source_status_color(&source.status)));
                                        ui.monospace(format!("#{}", source.id));
                                        if ui.small_button(if self.selected_source_id == Some(source.id) { "Выбрано" } else { "Подробнее" }).clicked() {
                                            self.selected_source_id = Some(source.id);
                                            self.confirm_delete_source = None;
                                        }
                                        ui.end_row();
                                    }
                                });
                                if let Some(selected_id) = self.selected_source_id {
                                    if let Some(source) = sources.iter().find(|source| source.id == selected_id) {
                                        ui.add_space(10.0);
                                        egui::Frame::new()
                                            .fill(egui::Color32::from_rgb(25, 38, 54))
                                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(57, 78, 101)))
                                            .corner_radius(egui::CornerRadius::same(7))
                                            .inner_margin(egui::Margin::symmetric(12, 10))
                                            .show(ui, |ui| {
                                                ui.strong("Карточка источника");
                                                ui.label(egui::RichText::new(&source.name).strong());
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(format!("ID: #{}", source.id));
                                                    ui.label(format!("Записей: {}", source.record_count));
                                                    ui.label(egui::RichText::new(source_status_label(&source.status)).strong().color(source_status_color(&source.status)));
                                                });
                                                ui.label(egui::RichText::new("Путь к исходному файлу").small().color(egui::Color32::from_gray(145)));
                                                ui.add(egui::Label::new(egui::RichText::new(&source.path).monospace().small()).wrap());
                                                ui.label(egui::RichText::new(format!("Добавлен: {}", source.created_at)).small().color(egui::Color32::from_gray(145)));
                                                ui.label(egui::RichText::new("Удаление убирает записи этого источника из индекса Snapshot. Исходный файл на диске не удаляется.").small().color(egui::Color32::from_gray(165)));
                                                let can_delete = !busy && source.status != "running";
                                                if self.confirm_delete_source == Some(source.id) {
                                                    ui.colored_label(egui::Color32::from_rgb(235, 181, 91), "Подтвердите удаление индексированных данных.");
                                                    ui.horizontal(|ui| {
                                                        if ui.add_enabled(can_delete, egui::Button::new("Подтвердить удаление")).clicked() {
                                                            let source_id = source.id;
                                                            let db_path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
                                                            let (tx, rx) = bounded(1);
                                                            self.delete_source_rx = Some(rx);
                                                            self.status = format!("Удаление источника #{source_id}: удаляем записи из локального индекса…");
                                                            thread::spawn(move || {
                                                                let result = Database::open(&db_path)
                                                                    .and_then(|mut db| db.delete_source(source_id))
                                                                    .map(|()| source_id)
                                                                    .map_err(|error| error.to_string());
                                                                let _ = tx.send(result);
                                                            });
                                                        }
                                                        if ui.button("Отмена").clicked() { self.confirm_delete_source = None; }
                                                    });
                                                } else if ui.add_enabled(can_delete, egui::Button::new("Удалить источник из индекса")).clicked() {
                                                    self.confirm_delete_source = Some(source.id);
                                                }
                                                if source.status == "running" {
                                                    ui.label(egui::RichText::new("Активный импорт нельзя удалить.").small().color(source_status_color("running")));
                                                }
                                            });
                                    } else {
                                        self.selected_source_id = None;
                                        self.confirm_delete_source = None;
                                    }
                                }
                            }
                        });
                        ui.add_space(12.0);
                        ui.label(format!("Хранилище: {}", self.data_dir));
                    }
                    Page::Import => {
                        ui.label(egui::RichText::new("Добавьте файл в локальный индекс Snapshot. Исходный файл останется на диске.").color(egui::Color32::from_rgb(190, 204, 221)));
                        ui.add_space(8.0);
                        egui::Frame::new()
                            .fill(egui::Color32::from_rgb(30, 48, 69))
                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(62, 103, 148)))
                            .corner_radius(egui::CornerRadius::same(9))
                            .inner_margin(egui::Margin::symmetric(14, 11))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("ВЫБОР ИСТОЧНИКА").size(16.0).strong().color(egui::Color32::from_rgb(160, 202, 244)));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(egui::RichText::new("Импорт источника").small().color(egui::Color32::from_rgb(167, 190, 215)));
                                    });
                                });
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new("Выберите файл адресов на компьютере или укажите путь вручную.").color(egui::Color32::from_rgb(232, 238, 246)));
                                ui.add_space(5.0);
                                ui.label(egui::RichText::new("Форматы: CSV · TSV · JSONL · TXT · HEX · GZIP").strong().color(egui::Color32::from_rgb(215, 225, 238)));
                                ui.label("TXT — один Bitcoin-адрес на строку. В таблицах нужны столбцы address, legacy, legacy_uncompressed, nested_segwit или native_segwit.");
                                ui.label(egui::RichText::new("Локальная обработка · сначала проверка формата · затем импорт").strong().color(egui::Color32::from_rgb(126, 211, 170)));
                            });
                        ui.add_space(10.0);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new("1. ФАЙЛ ДЛЯ ИМПОРТА").size(15.0).strong().color(egui::Color32::from_rgb(170, 197, 226)));
                            ui.horizontal(|ui| {
                                let path_width = (ui.available_width() - 112.0).max(180.0);
                                let path_response = ui.add(egui::TextEdit::singleline(&mut self.file_path).hint_text("Сюда попадёт путь к выбранному файлу…").desired_width(path_width));
                                if path_response.changed() { self.diagnostic_report.clear(); self.diagnostic_passed = false; }
                                if ui.button("📂 Обзор…").clicked()
                                    && let Some(p) = rfd::FileDialog::new()
                                        .add_filter("Файлы адресов и наборы данных", &["txt", "csv", "tsv", "jsonl", "ndjson", "hex", "gz"])
                                        .pick_file() {
                                        self.file_path = p.display().to_string();
                                        self.diagnostic_report.clear();
                                        self.diagnostic_passed = false;
                                    }
                            });
                            let selected_path = PathBuf::from(self.file_path.trim());
                            if !self.file_path.trim().is_empty() {
                                ui.add_space(6.0);
                                egui::Frame::new()
                                    .fill(egui::Color32::from_rgb(24, 35, 49))
                                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(55, 75, 99)))
                                    .corner_radius(egui::CornerRadius::same(7))
                                    .inner_margin(egui::Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new("ВЫБРАННЫЙ ФАЙЛ").small().strong().color(egui::Color32::from_rgb(143, 190, 235)));
                                            if self.diagnostic_passed {
                                                ui.label(egui::RichText::new("ФОРМАТ ПРОВЕРЕН").small().strong().color(egui::Color32::from_rgb(105, 204, 151)));
                                            } else {
                                                ui.label(egui::RichText::new("ОЖИДАЕТ ПРОВЕРКИ").small().color(egui::Color32::from_rgb(224, 184, 104)));
                                            }
                                        });
                                        let file_name = selected_path.file_name().and_then(|v| v.to_str()).unwrap_or("Файл");
                                        ui.label(egui::RichText::new(file_name).strong().color(egui::Color32::from_rgb(230, 238, 248)));
                                        ui.label(egui::RichText::new(selected_path.display().to_string()).small().color(egui::Color32::from_rgb(165, 181, 201)));
                                        if self.diagnostic_passed {
                                            ui.label(egui::RichText::new(&self.diagnostic_report).small().color(egui::Color32::from_rgb(196, 209, 226)));
                                        } else if self.diagnostic_rx.is_some() {
                                            ui.label(egui::RichText::new("Проверяем файл в фоновом потоке.").color(egui::Color32::from_rgb(112, 174, 231)));
                                        } else {
                                            ui.label(egui::RichText::new("Размер, доступность и структура файла будут определены при проверке.").color(egui::Color32::from_gray(155)));
                                        }
                                    });
                            }
                            ui.horizontal(|ui| {
                                ui.label("Имя источника");
                                ui.add(egui::TextEdit::singleline(&mut self.source_name).hint_text("Автоматически").desired_width(250.0));
                            });
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("2. ОБНАРУЖЕННЫЕ ФАЙЛЫ · D:\\baza").size(15.0).strong().color(egui::Color32::from_rgb(170, 197, 226)));
                            ui.horizontal(|ui| {
                                if ui.button("↻ Обновить список").clicked() { self.refresh_discovery(); }
                                if self.discovery_rx.is_some() { ui.spinner(); ui.label("Сканирование папки…"); }
                                else { ui.label("Выберите файл — автоматического импорта нет."); }
                            });
                            egui::ScrollArea::vertical().max_height(260.0).show_rows(
                                ui,
                                48.0,
                                self.discovered_files.len(),
                                |ui, rows| {
                                    for index in rows {
                                        let file = &self.discovered_files[index];
                                        ui.horizontal(|ui| {
                                            ui.label(egui::RichText::new("▤").color(egui::Color32::from_rgb(112, 174, 231)));
                                            ui.vertical(|ui| {
                                                let size = file.size_bytes as f64;
                                                let size_label = if size >= 1_073_741_824.0 { format!("{:.2} ГБ", size / 1_073_741_824.0) } else if size >= 1_048_576.0 { format!("{:.1} МБ", size / 1_048_576.0) } else { format!("{:.0} КБ", size / 1024.0) };
                                                ui.label(egui::RichText::new(format!("{} · {}", file.name, size_label)).strong().color(egui::Color32::from_rgb(225, 233, 244)));
                                                ui.label(egui::RichText::new(&file.note).small().color(egui::Color32::from_rgb(176, 190, 208)));
                                            });
                                            if ui.small_button("Выбрать").clicked() {
                                                self.file_path = file.path.display().to_string();
                                                self.diagnostic_report.clear();
                                                self.diagnostic_passed = false;
                                            }
                                        });
                                        ui.add_space(3.0);
                                    }
                                },
                            );
                        });
                        if !self.diagnostic_report.is_empty() {
                            ui.add_space(8.0);
                            egui::Frame::group(ui.style()).show(ui, |ui| { ui.strong("Диагностика"); ui.label(&self.diagnostic_report); });
                        }
                        ui.add_space(10.0);
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("3. ПРОВЕРКА И ЗАПУСК").size(15.0).strong().color(egui::Color32::from_rgb(170, 197, 226)));
                        ui.label(egui::RichText::new("Проверка анализирует структуру и образец файла. Полный импорт запускается отдельно.").color(egui::Color32::from_rgb(205, 216, 230)));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(ready && !busy && !self.file_path.trim().is_empty(), egui::Button::new("1. Проверить файл")).clicked() {
                                self.start_diagnostics();
                            }
                            if ui.add_enabled(ready && !busy && self.diagnostic_passed, egui::Button::new("2. Добавить в Snapshot")).clicked() {
                                self.start_import();
                                if self.import_rx.is_some() { self.page = Page::Monitoring; }
                            }
                            if self.diagnostic_rx.is_some() { ui.label("Проверка выполняется…"); }
                        });
                    }
                    Page::Matching => {
                        ui.label(egui::RichText::new("Точные пересечения между локальными наборами данных").color(egui::Color32::from_rgb(145, 164, 187)));
                        ui.label(egui::RichText::new("Важно: здесь сравниваются уже добавленные источники. Чтобы загрузить свой файл адресов, откройте «Импорт», выберите файл, проверьте его и нажмите «Добавить в Snapshot».").color(egui::Color32::from_rgb(190, 204, 221)));
                        if ui.button("＋ Открыть импорт и добавить файл").clicked() { self.page = Page::Import; }
                        if busy {
                            egui::Frame::new()
                                .fill(egui::Color32::from_rgb(39, 48, 61))
                                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(93, 112, 137)))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.vertical(|ui| {
                                            ui.label(egui::RichText::new("Операция выполняется").strong().color(egui::Color32::from_rgb(239, 194, 111)));
                                            ui.label(egui::RichText::new(&self.status).small().color(egui::Color32::from_rgb(190, 202, 217)));
                                        });
                                    });
                                });
                        }
                        ui.label(egui::RichText::new("Проверка наборов по точному совпадению значений в локальной базе SQLite").color(egui::Color32::from_gray(155)));
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.strong("Самопроверка механизма");
                                    ui.label("Тестирует сопоставление на временных примерах. Ваши наборы и рабочая база не изменяются.");
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.add_enabled(!busy, egui::Button::new("▶  Тест сопоставления")).clicked() { self.start_matching_self_test(); }
                                });
                            });
                            ui.label(egui::RichText::new(&self.self_test_status).color(if self.self_test_status.starts_with("PASS") { egui::Color32::from_rgb(70,190,130) } else if self.self_test_status.starts_with("FAIL") { egui::Color32::from_rgb(220,95,85) } else { egui::Color32::from_gray(155) }));
                            if self.self_test_rx.is_some() { ui.horizontal(|ui| { ui.spinner(); ui.label("Проверяем точность совпадений, происхождение строк и независимость от порядка источников…"); }); }
                        });
                        ui.add_space(10.0);
                        ui.heading("Точное сопоставление");
                        ui.label("Выберите два источника. Совпадение подтверждается запросом к SQLite.");
                        let source_options: Vec<(i64, String, i64, String)> = self.sources.iter().map(|source| (source.id, source.name.clone(), source.record_count, source_status_label(&source.status).to_owned())).collect();
                        ui.add_space(10.0);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label("ИСТОЧНИК A");
                                    egui::ComboBox::from_id_salt("source_a").selected_text(source_label(&self.sources, &self.left_id)).show_ui(ui, |ui| {
                                        for (id, name, _, _) in &source_options { ui.selectable_value(&mut self.left_id, id.to_string(), format!("{} · #{}", name, id)); }
                                    });
                                });
                                ui.add_space(12.0);
                                ui.vertical(|ui| {
                                    ui.label("ИСТОЧНИК B");
                                    egui::ComboBox::from_id_salt("source_b").selected_text(source_label(&self.sources, &self.right_id)).show_ui(ui, |ui| {
                                        for (id, name, _, _) in &source_options { ui.selectable_value(&mut self.right_id, id.to_string(), format!("{} · #{}", name, id)); }
                                    });
                                });
                                if ui.small_button("⇄ Поменять местами A и B").clicked() {
                                    std::mem::swap(&mut self.left_id, &mut self.right_id);
                                }
                            });
                            let pair = self.left_id.parse::<i64>().ok().zip(self.right_id.parse::<i64>().ok());
                            let valid = pair.map(|(a,b)| a != b).unwrap_or(false) && self.sources.len() > 1;
                            if ui.add_enabled(valid && !busy, egui::Button::new("Найти совпадения")).clicked() {
                                let Some((left,right)) = pair.filter(|(left,right)| left != right) else {
                                    self.status = "Выберите два разных источника".into();
                                    return;
                                };
                                let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
                                let (tx,rx) = bounded(1);
                                self.match_rx = Some(rx); self.match_count = None; self.match_preview.clear();
                                self.status = "Сопоставление выполняется…".into();
                                thread::spawn(move || {
                                    let result = (|| -> anyhow::Result<(u64,Vec<MatchRow>)> {
                                        let db = Database::open(&path)?;
                                        if !db.source_exists(left)? || !db.source_exists(right)? { anyhow::bail!("источник не существует"); }
                                        let operation_id = db.start_operation("pairwise matching", &format!("source_a={left},source_b={right}"))?;
                                        let comparison = (|| -> anyhow::Result<(u64,Vec<MatchRow>)> {
                                            let count = matching::count_matches(&db.conn,left,right)?;
                                            let rows = matching::sample_matches(&db.conn,left,right,100)?;
                                            Ok((count,rows))
                                        })();
                                        match &comparison {
                                            Ok((count,_)) => { let _ = db.finish_operation(operation_id,"completed",Some(*count),None); }
                                            Err(error) => { let _ = db.finish_operation(operation_id,"failed",None,Some(&error.to_string())); }
                                        }
                                        comparison
                                    })().map_err(|e| e.to_string());
                                    let _ = tx.send(result);
                                });
                                self.page = Page::Results;
                            }
                        });
                        ui.add_space(14.0);
                        ui.heading("Сопоставление нескольких источников");
                        ui.label(egui::RichText::new("Отметьте от 2 до 200 наборов. Результат содержит уникальные значения, присутствующие минимум в двух источниках.").color(egui::Color32::from_gray(155)));
                        let selected_records: i64 = source_options.iter().filter(|source| self.multi_selected.contains(&source.0)).fold(0_i64, |total, source| total.saturating_add(source.2.max(0)));
                        let selected_pairs = self.multi_selected.len().saturating_mul(self.multi_selected.len().saturating_sub(1)) / 2;
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new("ВЫБРАНО ИСТОЧНИКОВ").small().color(egui::Color32::from_gray(145)));
                                    ui.heading(format!("{}", self.multi_selected.len()));
                                });
                                ui.separator();
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new("ВСЕГО ЗАПИСЕЙ").small().color(egui::Color32::from_gray(145)));
                                    ui.heading(format!("{selected_records}"));
                                });
                                ui.separator();
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new("УНИКАЛЬНЫХ ПАР").small().color(egui::Color32::from_gray(145)));
                                    ui.heading(format!("{selected_pairs}"));
                                });
                            });
                            ui.label("Нулевые и пустые источники можно снять с выбора — они не добавят полезных совпадений.");
                        });
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.add_enabled_ui(!busy, |ui| {
                                ui.horizontal(|ui| {
                                    if ui.small_button("Выбрать все").clicked() {
                                        self.multi_selected = source_options.iter().take(200).map(|s| s.0).collect();
                                        self.multi_count=None;
                                        self.multi_preview.clear();
                                        self.all_pairs_result=None;
                                        self.all_pairs_page=0;
                                    }
                                    if ui.small_button("Снять выбор").clicked() {
                                        self.multi_selected.clear();
                                        self.multi_count=None;
                                        self.multi_preview.clear();
                                        self.all_pairs_result=None;
                                        self.all_pairs_page=0;
                                    }
                                    ui.label(format!("Выбрано: {} / 200", self.multi_selected.len()));
                                });
                                egui::ScrollArea::vertical().max_height(220.0).show_rows(
                                    ui,
                                    30.0,
                                    source_options.len(),
                                    |ui, rows| {
                                        for index in rows {
                                            let (source_id, source_name, record_count, source_status) = &source_options[index];
                                            let mut selected = self.multi_selected.contains(source_id);
                                            if ui.checkbox(&mut selected, format!("{} · {} записей · {} · #{}",source_name,record_count,source_status,source_id)).changed() {
                                                if selected && self.multi_selected.len() < 200 { self.multi_selected.push(*source_id); }
                                                if !selected { self.multi_selected.retain(|id| id != source_id); }
                                                self.multi_count=None;
                                                self.multi_preview.clear();
                                                self.all_pairs_result=None;
                                                self.all_pairs_page=0;
                                            }
                                        }
                                    },
                                );
                            });
                            if self.multi_rx.is_some() {
                                ui.horizontal(|ui| { ui.spinner(); ui.strong("Считаем пересечения в SQLite…"); });
                                ui.label("SQLite выполняет точный подсчёт и формирует страницу результатов. На больших наборах операция может быть длительной.");
                                if ui.button("Остановить сопоставление").clicked() {
                                    self.multi_cancel.store(true, Ordering::Relaxed);
                                    if let Ok(handle) = self.multi_interrupt.lock() && let Some(handle) = handle.as_ref() { handle.interrupt(); }
                                    self.status = "Отправлена команда остановки SQLite…".into();
                                }
                            }
                            if ui.add_enabled(self.multi_selected.len()>=2 && !busy,egui::Button::new("Сопоставить выбранные источники")).clicked() {
                                self.multi_count=None;
                                self.multi_preview.clear();
                                self.multi_query.clear();
                                self.multi_page=0;
                                self.multi_descending=false;
                                self.request_multi_page();
                            }
                            if ui.add_enabled(self.multi_selected.len()>=2 && !busy,egui::Button::new("Прогреть индексы выбранных источников")).clicked() {
                                let ids = self.multi_selected.clone();
                                let path = PathBuf::from(&self.data_dir).join("snapshot.sqlite");
                                let cancel = Arc::clone(&self.warm_cancel);
                                cancel.store(false, Ordering::Relaxed);
                                let progress = Arc::clone(&self.warm_progress);
                                if let Ok(mut state) = progress.lock() { *state = (0,0); }
                                let (tx,rx) = bounded(1);
                                self.warm_rx = Some(rx);
                                self.status = "Прогрев индексов выполняется в фоне…".into();
                                thread::spawn(move || {
                                    let result = (|| -> anyhow::Result<u64> {
                                        let db = Database::open(&path)?;
                                        for id in &ids { if !db.source_exists(*id)? { anyhow::bail!("источник #{id} не существует"); } }
                                        crate::multi_matching::warm_source_indexes_controlled(&db.conn, &ids, 5_000_000, &cancel, |done,total| {
                                            if let Ok(mut state) = progress.lock() { *state = (done,total); }
                                        })
                                    })().map_err(|error| error.to_string());
                                    let _ = tx.send(result);
                                });
                            }
                            if self.warm_rx.is_some() {
                                let (done,total) = self.warm_progress.lock().map(|state| *state).unwrap_or((0,0));
                                let fraction = if total > 0 { done as f32 / total as f32 } else { 0.0 };
                                ui.add(egui::ProgressBar::new(fraction.clamp(0.0,1.0)).show_percentage().text(format!("Прогрев: {done} / {total}")));
                                if ui.button("Отменить прогрев").clicked() { self.warm_cancel.store(true, Ordering::Relaxed); }
                            }
                            if ui.add_enabled(self.multi_selected.len()>=2 && !busy,egui::Button::new("Сравнить все пары выбранных источников")).clicked() {
                                let ids=self.multi_selected.clone();
                                let path=PathBuf::from(&self.data_dir).join("snapshot.sqlite");
                                let cancel=Arc::clone(&self.all_pairs_cancel);
                                cancel.store(false,Ordering::Relaxed);
                                let progress=Arc::clone(&self.all_pairs_progress);
                                let pair_total=ids.len().saturating_mul(ids.len().saturating_sub(1))/2;
                                if let Ok(mut state)=progress.lock(){*state=(0,pair_total);}
                                let (tx,rx)=bounded(1);
                                self.all_pairs_rx=Some(rx);
                                self.all_pairs_result=None;
                                self.all_pairs_page=0;
                                self.status="Выполняется сравнение всех уникальных пар…".into();
                                thread::spawn(move||{
                                    let result=(||->anyhow::Result<Vec<(i64,i64,u64)>>{
                                        let db=Database::open(&path)?;
                                        for id in &ids { if !db.source_exists(*id)? { anyhow::bail!("источник #{id} не существует"); } }
                                        let details = format!("sources={}", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
                                        let operation_id = db.start_operation("all-pairs comparison", &details)?;
                                        let comparison = crate::multi_matching::count_all_pairs_parallel_controlled(&path,&ids,4,&cancel,|done,total|{
                                            if let Ok(mut state)=progress.lock(){*state=(done,total);}
                                        });
                                        match &comparison {
                                            Ok(rows) => { let _ = db.finish_operation(operation_id,"completed",Some(rows.len() as u64),None); }
                                            Err(error) => {
                                                let cancelled = cancel.load(Ordering::Relaxed) || error.to_string().contains("cancelled");
                                                let _ = db.finish_operation(operation_id,if cancelled {"cancelled"} else {"failed"},None,Some(&error.to_string()));
                                            }
                                        }
                                        comparison
                                    })().map_err(|e|e.to_string());
                                    let _=tx.send(result);
                                });
                            }
                            if self.multi_count.is_some() {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(egui::TextEdit::singleline(&mut self.multi_query).hint_text("Фильтр по значению").desired_width(240.0));
                                    if ui.add_enabled(!busy,egui::Button::new("Применить фильтр")).clicked() {
                                        self.multi_page=0;
                                        self.request_multi_page();
                                    }
                                    let sort_label=if self.multi_descending {"Сортировка: Я → А"} else {"Сортировка: А → Я"};
                                    if ui.add_enabled(!busy,egui::Button::new(sort_label)).clicked() {
                                        self.multi_descending = !self.multi_descending;
                                        self.multi_page=0;
                                        self.request_multi_page();
                                    }
                                });
                                let total=self.multi_count.unwrap_or(0);
                                let pages=total.div_ceil(100).max(1);
                                ui.horizontal(|ui| {
                                    if ui.add_enabled(self.multi_page>0 && !busy,egui::Button::new("← Назад")).clicked() {
                                        self.multi_page-=1;
                                        self.request_multi_page();
                                    }
                                    ui.label(format!("Страница {} из {} · {} пересечений",self.multi_page+1,pages,total));
                                    if ui.add_enabled((self.multi_page as u64)+1<pages && !busy,egui::Button::new("Далее →")).clicked() {
                                        self.multi_page+=1;
                                        self.request_multi_page();
                                    }
                                });
                            }
                            if self.all_pairs_rx.is_some() {
                                let (done,total)=self.all_pairs_progress.lock().map(|state|*state).unwrap_or((0,0));
                                let fraction=if total>0{done as f32/total as f32}else{0.0};
                                ui.horizontal(|ui| { ui.spinner(); ui.strong("Сравнение всех пар выполняется"); });
                                ui.add(egui::ProgressBar::new(fraction.clamp(0.0,1.0)).show_percentage().text(format!("Проверено пар: {done} / {total}")));
                                ui.label("В работе до четырёх SQLite-запросов одновременно. Остановка срабатывает после завершения текущего запроса.");
                                if ui.button("Отменить сравнение всех пар").clicked(){self.all_pairs_cancel.store(true,Ordering::Relaxed);}
                            }
                            if let Some(results)=&self.all_pairs_result {
                                ui.add_space(8.0);
                                let pages=results.len().div_ceil(100).max(1);
                                ui.strong(format!("Все пары · {} сравнений",results.len()));
                                ui.horizontal(|ui|{
                                    if ui.add_enabled(self.all_pairs_page>0,egui::Button::new("← Назад")).clicked(){self.all_pairs_page-=1;}
                                    ui.label(format!("Страница {} из {}",self.all_pairs_page+1,pages));
                                    if ui.add_enabled(self.all_pairs_page+1<pages,egui::Button::new("Далее →")).clicked(){self.all_pairs_page+=1;}
                                });
                                egui::ScrollArea::vertical().max_height(220.0).show(ui,|ui|{
                                    egui::Grid::new("all_pairs_results").striped(true).show(ui,|ui|{
                                        ui.strong("Источник A"); ui.strong("Источник B"); ui.strong("Совпадений"); ui.end_row();
                                        for (left,right,count) in results.iter().skip(self.all_pairs_page*100).take(100) {
                                            let left_name=self.sources.iter().find(|source|source.id==*left)
                                                .map(|source|source.name.as_str()).unwrap_or("Источник недоступен");
                                            let right_name=self.sources.iter().find(|source|source.id==*right)
                                                .map(|source|source.name.as_str()).unwrap_or("Источник недоступен");
                                            ui.horizontal(|ui|{
                                                ui.label(egui::RichText::new(left_name).strong());
                                                ui.label(egui::RichText::new(format!("#{}",left)).small().color(egui::Color32::from_gray(145)));
                                            });
                                            ui.horizontal(|ui|{
                                                ui.label(egui::RichText::new(right_name).strong());
                                                ui.label(egui::RichText::new(format!("#{}",right)).small().color(egui::Color32::from_gray(145)));
                                            });
                                            ui.label(egui::RichText::new(count.to_string()).monospace().strong()
                                                .color(if *count>0 {egui::Color32::from_rgb(112,174,231)} else {egui::Color32::from_gray(145)}));
                                            ui.end_row();
                                        }
                                    });
                                });
                            }
                            if let Some(count)=self.multi_count {
                                ui.strong(format!("Найдено уникальных пересечений: {count}"));
                                egui::ScrollArea::both().max_height(380.0).auto_shrink([false, false]).show(ui,|ui|{
                                    egui::Grid::new("multi_match_results_table")
                                        .striped(true)
                                        .num_columns(3)
                                        .spacing(egui::vec2(14.0, 9.0))
                                        .show(ui,|ui|{
                                            ui.label(egui::RichText::new("СОВПАВШЕЕ ЗНАЧЕНИЕ").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("ИСТОЧНИКОВ").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("ГДЕ НАЙДЕНО").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.end_row();
                                            for row in &self.multi_preview {
                                                ui.label(egui::RichText::new(&row.value).monospace().size(14.0)
                                                    .color(egui::Color32::from_rgb(220,232,246)));
                                                ui.label(egui::RichText::new(row.sources.len().to_string()).strong()
                                                    .color(egui::Color32::from_rgb(112,174,231)));
                                                ui.vertical(|ui|{
                                                    for hit in &row.sources {
                                                        ui.horizontal_wrapped(|ui|{
                                                            ui.label(egui::RichText::new(&hit.source_name).strong());
                                                            ui.label(egui::RichText::new(format!("{} · строка {}",hit.field_name,hit.record_no))
                                                                .small().color(egui::Color32::from_gray(150)));
                                                        });
                                                        if hit.raw_value != row.value {
                                                            ui.label(egui::RichText::new(format!("Исходное: {}",hit.raw_value))
                                                                .small().color(egui::Color32::from_gray(125)));
                                                        }
                                                    }
                                                });
                                                ui.end_row();
                                            }
                                        });
                                });
                                ui.horizontal(|ui| {
                                    for (label,format) in [("CSV","csv"),("JSONL","jsonl"),("TXT","txt")] {
                                        if ui.add_enabled(!busy,egui::Button::new(format!("Экспорт {label}"))).clicked() {
                                            let ids=self.multi_selected.clone();
                                            let db_path=PathBuf::from(&self.data_dir).join("snapshot.sqlite");
                                            let mut path=PathBuf::from(self.export_path.trim());
                                            path.set_extension(format);
                                            let format=format.to_string();
                                            let cancel=Arc::clone(&self.export_cancel);
                                            cancel.store(false,Ordering::Relaxed);
                                            let progress=Arc::clone(&self.export_progress);
                                            if let Ok(mut state)=progress.lock(){*state=(0,0);}
                                            let (tx,rx)=bounded(1);
                                            self.export_rx=Some(rx);
                                            self.status=format!("Экспорт multi-source {format}…");
                                            thread::spawn(move||{
                                                let result=(||->anyhow::Result<String>{
                                                    let db=Database::open(&db_path)?;
                                                    if let Some(parent)=path.parent().filter(|p|!p.as_os_str().is_empty()){std::fs::create_dir_all(parent)?;}
                                                    if db.is_source_path(&path)? {anyhow::bail!("нельзя перезаписать исходный файл");}
                                                    let n=crate::multi_matching::export_multi_matches_controlled(&db.conn,&ids,&path,&format,&cancel,|done,total|{
                                                        if let Ok(mut state)=progress.lock(){*state=(done,total);}
                                                    })?;
                                                    Ok(format!("Multi-source экспортировано {n} значений · {}",path.display()))
                                                })().map_err(|e|e.to_string());
                                                let _=tx.send(result);
                                            });
                                        }
                                    }
                                });
                                if self.export_rx.is_some() {
                                    let (done,total)=self.export_progress.lock().map(|state|*state).unwrap_or((0,0));
                                    let fraction=if total>0{done as f32/total as f32}else{0.0};
                                    ui.add(egui::ProgressBar::new(fraction.clamp(0.0,1.0)).show_percentage().text(format!("Экспорт: {done} / {total}")));
                                    if ui.button("Отменить экспорт").clicked(){self.export_cancel.store(true,Ordering::Relaxed);}
                                }
                                if count>self.multi_preview.len() as u64 {
                                    ui.label(format!("На экране первые {} из {}. Экспорт выгружает полный набор потоково.",self.multi_preview.len(),count));
                                }
                            }
                        });
                        ui.add_space(10.0);
                        ui.heading("Доступные наборы");
                        ui.label(egui::RichText::new(format!("{} источников · выберите минимум два набора для сопоставления", self.sources.len())).small().color(egui::Color32::from_gray(145)));
                        egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                            egui::Grid::new("multi_source_inventory")
                                .striped(true)
                                .num_columns(4)
                                .spacing(egui::vec2(14.0, 7.0))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("ИСТОЧНИК").small().strong().color(egui::Color32::from_gray(145)));
                                    ui.label(egui::RichText::new("ЗАПИСЕЙ").small().strong().color(egui::Color32::from_gray(145)));
                                    ui.label(egui::RichText::new("СТАТУС").small().strong().color(egui::Color32::from_gray(145)));
                                    ui.label(egui::RichText::new("ID").small().strong().color(egui::Color32::from_gray(145)));
                                    ui.end_row();
                                    for source in &self.sources {
                                        ui.label(egui::RichText::new(&source.name).strong());
                                        ui.label(egui::RichText::new(source.record_count.to_string()).monospace());
                                        ui.label(egui::RichText::new(source_status_label(&source.status))
                                            .color(source_status_color(&source.status)));
                                        ui.label(egui::RichText::new(format!("#{}", source.id)).small().monospace()
                                            .color(egui::Color32::from_gray(145)));
                                        ui.end_row();
                                    }
                                });
                        });
                    }
                    Page::Results => {
                        ui.add_space(8.0);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new("СТРОК В ТЕКУЩЕЙ ВЫБОРКЕ").small().color(egui::Color32::from_gray(145)));
                            ui.heading(egui::RichText::new(self.match_count.map(|n| n.to_string()).unwrap_or_else(|| "Ожидание результата…".into())).size(30.0));
                            ui.label(format!("A: {}    B: {}", source_label(&self.sources, &self.left_id), source_label(&self.sources, &self.right_id)));
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(format!("На странице: {}", self.match_preview.len())).small().strong().color(egui::Color32::from_rgb(190, 202, 217)));
                            ui.separator();
                            ui.label(egui::RichText::new(if self.result_descending { "Порядок: Я → А" } else { "Порядок: А → Я" }).small().color(egui::Color32::from_gray(150)));
                            if !self.result_query.trim().is_empty() {
                                ui.separator();
                                ui.label(egui::RichText::new(format!("Поиск: {}", self.result_query.trim())).small().color(egui::Color32::from_rgb(112, 174, 231)));
                            }
                            if !self.result_field_filter.is_empty() {
                                ui.separator();
                                ui.label(egui::RichText::new(format!("Тип: {}", self.result_field_filter)).small().color(egui::Color32::from_rgb(112, 174, 231)));
                            }
                        });
                        ui.add_space(8.0);
                        ui.label("Файл экспорта");
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(f32::INFINITY));
                            if ui.button("Папка…").clicked()
                                && let Some(p) = rfd::FileDialog::new().pick_folder() {
                                self.export_path = p.join("matches.csv").display().to_string();
                            }
                        });
                        ui.horizontal(|ui| {
                            let enabled = self.match_count.is_some() && !busy;
                            if ui.add_enabled(enabled, egui::Button::new("Экспорт CSV")).clicked() { self.export_matches_with("csv"); }
                            if ui.add_enabled(enabled, egui::Button::new("Экспорт JSONL")).clicked() { self.export_matches_with("jsonl"); }
                            if ui.add_enabled(enabled, egui::Button::new("Экспорт TXT")).clicked() { self.export_matches_with("txt"); }
                        });
                        ui.add_space(10.0);
                        ui.heading("Результаты · поиск и страницы");
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.result_query)
                                .hint_text("Фильтр по адресу")
                                .desired_width(300.0));
                            egui::ComboBox::from_id_salt("result_field_filter")
                                .selected_text(if self.result_field_filter.is_empty() { "Все типы адресов" } else { &self.result_field_filter })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.result_field_filter,String::new(),"Все типы адресов");
                                    for field in ["address","legacy","legacy_uncompressed","nested_segwit","native_segwit","text","opaque20_hex"] {
                                        ui.selectable_value(&mut self.result_field_filter,field.to_string(),field);
                                    }
                                });
                            if ui.add_enabled(self.match_count.is_some() && !busy, egui::Button::new("Применить")).clicked() {
                                self.result_page = 0;
                                self.request_result_page();
                            }
                            let has_filters = !self.result_query.trim().is_empty() || !self.result_field_filter.is_empty();
                            if ui.add_enabled(has_filters && !busy, egui::Button::new("Сбросить фильтры")).clicked() {
                                self.result_query.clear();
                                self.result_field_filter.clear();
                                self.result_page = 0;
                                self.request_result_page();
                            }
                            let sort_label = if self.result_descending { "Сортировка: Я → А" } else { "Сортировка: А → Я" };
                            if ui.add_enabled(self.match_count.is_some() && !busy, egui::Button::new(sort_label)).clicked() {
                                self.result_descending = !self.result_descending;
                                self.result_page = 0;
                                self.request_result_page();
                            }
                        });
                        let total = self.match_count.unwrap_or(0);
                        let pages = total.div_ceil(100).max(1);
                        ui.horizontal(|ui| {
                            if ui.add_enabled(self.result_page > 0 && !busy, egui::Button::new("← Назад")).clicked() {
                                self.result_page -= 1;
                                self.request_result_page();
                            }
                            ui.label(format!("Страница {} из {} · всего {} совпадений", self.result_page + 1, pages, total));
                            if ui.add_enabled((self.result_page as u64) + 1 < pages && !busy, egui::Button::new("Далее →")).clicked() {
                                self.result_page += 1;
                                self.request_result_page();
                            }
                        });
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            if self.match_count.is_none() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(16.0);
                                    ui.label(egui::RichText::new("Результаты ещё не загружены").strong());
                                    ui.label("Сначала выполните точное или multi-source сопоставление.");
                                    ui.add_space(16.0);
                                });
                            } else if self.match_count == Some(0) {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(16.0);
                                    if !self.result_query.trim().is_empty() || !self.result_field_filter.is_empty() {
                                        ui.label(egui::RichText::new("По заданным фильтрам ничего не найдено").strong());
                                        ui.label("Измените запрос или сбросьте фильтры, чтобы увидеть исходную выборку.");
                                    } else {
                                        ui.label(egui::RichText::new("Точных совпадений нет").strong());
                                        ui.label("Для выбранной пары источников совпадающие значения не обнаружены.");
                                    }
                                    ui.add_space(16.0);
                                });
                            } else if self.match_preview.is_empty() {
                                ui.label("На этой странице нет строк. Вернитесь на предыдущую страницу или обновите выборку.");
                            } else {
                                egui::ScrollArea::both().max_height(430.0).auto_shrink([false, false]).show(ui, |ui| {
                                    egui::Grid::new("match_results_table")
                                        .striped(true)
                                        .num_columns(4)
                                        .min_col_width(48.0)
                                        .spacing(egui::vec2(14.0, 9.0))
                                        .show(ui, |ui| {
                                            ui.label(egui::RichText::new("№").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("СОВПАВШЕЕ ЗНАЧЕНИЕ").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("ИСТОЧНИК A").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("ИСТОЧНИК B").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.end_row();
                                            for (index, row) in self.match_preview.iter().enumerate() {
                                                let left_name = self.sources.iter().find(|source| source.id == row.left_source)
                                                    .map(|source| source.name.as_str()).unwrap_or("Источник недоступен");
                                                let right_name = self.sources.iter().find(|source| source.id == row.right_source)
                                                    .map(|source| source.name.as_str()).unwrap_or("Источник недоступен");
                                                ui.label(egui::RichText::new(format!("{}", self.result_page * 100 + index + 1))
                                                    .small().color(egui::Color32::from_gray(135)));
                                                ui.label(egui::RichText::new(&row.value).monospace().size(14.0)
                                                    .color(egui::Color32::from_rgb(220, 232, 246)));
                                                ui.vertical(|ui| {
                                                    ui.label(egui::RichText::new(left_name).strong());
                                                    ui.label(egui::RichText::new(format!("{} · строка {}", row.left_field, row.left_record_no))
                                                        .small().color(egui::Color32::from_gray(155)));
                                                    if row.left_raw != row.value {
                                                        ui.label(egui::RichText::new(format!("Исходное: {}", row.left_raw))
                                                            .small().color(egui::Color32::from_gray(125)));
                                                    }
                                                });
                                                ui.vertical(|ui| {
                                                    ui.label(egui::RichText::new(right_name).strong());
                                                    ui.label(egui::RichText::new(format!("{} · строка {}", row.right_field, row.right_record_no))
                                                        .small().color(egui::Color32::from_gray(155)));
                                                    if row.right_raw != row.value {
                                                        ui.label(egui::RichText::new(format!("Исходное: {}", row.right_raw))
                                                            .small().color(egui::Color32::from_gray(125)));
                                                    }
                                                });
                                                ui.end_row();
                                            }
                                        });
                                });
                            }
                        });
                    }
                    Page::Monitoring => {
                        let stats = self.import_stats.lock().ok().map(|s| s.clone()).unwrap_or_default();
                        let elapsed = self.import_started.map(|t| t.elapsed().as_secs_f64().max(0.001)).unwrap_or(0.0);
                        let speed = if elapsed > 0.0 { stats.bytes_read as f64 / 1048576.0 / elapsed } else { 0.0 };
                        let records_per_second = if elapsed > 0.0 { stats.records_read as f64 / elapsed } else { 0.0 };
                        let progress = if stats.bytes_total > 0 { (stats.bytes_read as f32 / stats.bytes_total as f32).clamp(0.0,1.0) } else { 0.0 };
                        let eta = if stats.finished {
                            "готово".to_string()
                        } else if speed > 0.0 && stats.bytes_total > stats.bytes_read {
                            let seconds = ((stats.bytes_total - stats.bytes_read) as f64 / (speed * 1048576.0)) as u64;
                            if seconds >= 3600 {
                                format!("~{} ч {} мин", seconds / 3600, (seconds % 3600) / 60)
                            } else if seconds >= 60 {
                                format!("~{} мин {} с", seconds / 60, seconds % 60)
                            } else {
                                format!("~{} с", seconds)
                            }
                        } else {
                            "рассчитывается…".to_string()
                        };
                        let elapsed_label = if elapsed >= 3600.0 {
                            format!("{:.0} ч {:.0} мин", (elapsed / 3600.0).floor(), ((elapsed % 3600.0) / 60.0).floor())
                        } else if elapsed >= 60.0 {
                            format!("{:.0} мин {:.0} с", (elapsed / 60.0).floor(), elapsed % 60.0)
                        } else {
                            format!("{elapsed:.0} с")
                        };
                        let total_bytes_label = if stats.bytes_total > 0 {
                            format!("{:.1} MiB", stats.bytes_total as f64 / 1048576.0)
                        } else {
                            "не определён".into()
                        };
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            if !self.file_path.trim().is_empty() {
                                let selected = PathBuf::from(self.file_path.trim());
                                ui.label(egui::RichText::new(format!("ФАЙЛ · {}", selected.file_name().and_then(|v| v.to_str()).unwrap_or("выбранный источник"))).strong().color(egui::Color32::from_rgb(180, 207, 235)));
                            }
                            ui.horizontal(|ui| {
                                ui.label(if busy { "● ОПЕРАЦИЯ ВЫПОЛНЯЕТСЯ" } else { "○ НЕТ АКТИВНЫХ ОПЕРАЦИЙ" });
                                if self.import_rx.is_some() && ui.button("Отменить импорт").clicked() { self.import_cancel.store(true,Ordering::Relaxed); }
                            });
                            ui.add(egui::ProgressBar::new(progress).show_percentage());
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(format!(
                                    "Прочитано {:.1} / {} MiB", stats.bytes_read as f64 / 1048576.0, total_bytes_label
                                )).small().color(egui::Color32::from_gray(165)));
                                ui.separator();
                                ui.label(egui::RichText::new(format!("Прошло: {elapsed_label}")).small().color(egui::Color32::from_gray(165)));
                                ui.separator();
                                ui.label(egui::RichText::new(format!("Осталось: {eta}")).small().color(egui::Color32::from_gray(165)));
                                ui.separator();
                                ui.label(egui::RichText::new(format!("{records_per_second:.0} строк/с")).small().color(egui::Color32::from_gray(165)));
                            });
                            ui.add_space(10.0);
                            ui.columns(4, |cols| {
                                let values = [
                                    ("ПРОЧИТАНО", format!("{:.1} MiB", stats.bytes_read as f64 / 1048576.0)),
                                    ("СКОРОСТЬ", format!("{speed:.2} MiB/s")),
                                    ("СТРОК", stats.records_read.to_string()),
                                    ("ДОБАВЛЕНО", stats.records_inserted.to_string())
                                ];
                                for (i, col) in cols.iter_mut().enumerate() {
                                    egui::Frame::new()
                                        .fill(egui::Color32::from_rgb(23, 35, 51))
                                        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(45, 64, 87)))
                                        .corner_radius(egui::CornerRadius::same(8))
                                        .inner_margin(egui::Margin::symmetric(12, 10))
                                        .show(col, |ui| {
                                            ui.set_min_height(70.0);
                                            ui.label(egui::RichText::new(values[i].0).small().strong().color(egui::Color32::from_rgb(137, 159, 185)));
                                            ui.add_space(3.0);
                                            ui.heading(egui::RichText::new(&values[i].1).size(22.0).strong().color(egui::Color32::from_rgb(232, 241, 251)));
                                        });
                                }
                            });
                            ui.label(format!("Дубликаты: {} · ошибки: {} · {}",stats.duplicates,stats.errors,stats.message));
                        });
                        ui.label(&self.status);
                    }
                    Page::Journal => {
                        ui.label(egui::RichText::new("Аудит действий Snapshot: длительность, результат, статус и ошибки исходных данных.").color(egui::Color32::from_gray(150)));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.selectable_label(!self.journal_show_errors, "История операций").clicked() {
                                self.load_journal(false);
                            }
                            if ui.selectable_label(self.journal_show_errors, "Ошибки импорта").clicked() {
                                self.load_journal(true);
                            }
                            if ui.add_enabled(self.journal_rx.is_none(), egui::Button::new("↻ Обновить")).clicked() {
                                self.load_journal(self.journal_show_errors);
                            }
                        });
                        if self.journal_show_errors {
                            ui.label(egui::RichText::new(format!("{} ошибок · последние 500", self.journal_errors.len())).small().color(egui::Color32::from_gray(145)));
                            if self.journal_errors.is_empty() {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(18.0);
                                        ui.label(egui::RichText::new("Ошибок импорта нет").strong().color(egui::Color32::from_rgb(115, 205, 157)));
                                        ui.label("Если записи не пройдут проверку, здесь появятся источник, номер строки и причина.");
                                        ui.add_space(18.0);
                                    });
                                });
                            } else {
                                egui::ScrollArea::both().max_height(600.0).auto_shrink([false,false]).show(ui, |ui| {
                                    egui::Grid::new("import_error_journal_table")
                                        .striped(true)
                                        .num_columns(3)
                                        .spacing(egui::vec2(14.0,8.0))
                                        .show(ui, |ui| {
                                            ui.label(egui::RichText::new("ИСТОЧНИК").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("СТРОКА").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.label(egui::RichText::new("ПРИЧИНА").small().strong().color(egui::Color32::from_gray(145)));
                                            ui.end_row();
                                            for entry in &self.journal_errors {
                                                ui.label(egui::RichText::new(&entry.source_name).strong());
                                                ui.label(egui::RichText::new(entry.record_no.to_string()).monospace()
                                                    .color(egui::Color32::from_rgb(235,181,91)));
                                                ui.label(egui::RichText::new(&entry.message)
                                                    .color(egui::Color32::from_rgb(225,153,153)));
                                                ui.end_row();
                                            }
                                        });
                                });
                            }
                        } else {
                            ui.label(egui::RichText::new(format!("{} операций · последние 200", self.journal_entries.len())).small().color(egui::Color32::from_gray(145)));
                            if self.journal_entries.is_empty() {
                                egui::Frame::group(ui.style()).show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(18.0);
                                        ui.label(egui::RichText::new("История пока пуста").strong());
                                        ui.label("Записи появятся после запуска сопоставления и других журналируемых операций.");
                                        ui.add_space(18.0);
                                    });
                                });
                            } else {
                                egui::ScrollArea::both().max_height(600.0).auto_shrink([false, false]).show(ui, |ui| {
                                    egui::Grid::new("operation_journal_table")
                                        .striped(true)
                                        .num_columns(5)
                                        .spacing(egui::vec2(13.0, 8.0))
                                        .show(ui, |ui| {
                                            for heading in ["ОПЕРАЦИЯ", "НАЧАЛО", "СТАТУС", "РЕЗУЛЬТАТ", "ВРЕМЯ"] {
                                                ui.label(egui::RichText::new(heading).small().strong().color(egui::Color32::from_gray(145)));
                                            }
                                            ui.end_row();
                                            for entry in &self.journal_entries {
                                                let (status_label, status_color) = match entry.status.as_str() {
                                                    "completed" => ("ЗАВЕРШЕНО", egui::Color32::from_rgb(104, 198, 146)),
                                                    "cancelled" => ("ОТМЕНЕНО", egui::Color32::from_rgb(235, 181, 91)),
                                                    "failed" => ("ОШИБКА", egui::Color32::from_rgb(225, 119, 119)),
                                                    "running" => ("ВЫПОЛНЯЕТСЯ", egui::Color32::from_rgb(112, 174, 231)),
                                                    _ => ("НЕИЗВЕСТНО", egui::Color32::from_gray(160)),
                                                };
                                                ui.vertical(|ui| {
                                                    ui.label(egui::RichText::new(format!("#{} · {}", entry.id, entry.kind)).strong());
                                                    if !entry.details.is_empty() {
                                                        ui.label(egui::RichText::new(&entry.details).small().color(egui::Color32::from_gray(145)));
                                                    }
                                                });
                                                ui.label(egui::RichText::new(&entry.started_at).small().color(egui::Color32::from_gray(155)));
                                                ui.label(egui::RichText::new(status_label).small().strong().color(status_color));
                                                ui.label(entry.result_count.map(|count| count.to_string()).unwrap_or_else(|| "—".into()));
                                                let duration = entry.duration_ms.map(|ms| {
                                                    if ms >= 60_000.0 { format!("{:.1} мин", ms / 60_000.0) }
                                                    else if ms >= 1_000.0 { format!("{:.2} с", ms / 1_000.0) }
                                                    else { format!("{ms:.0} мс") }
                                                }).unwrap_or_else(|| "—".into());
                                                ui.label(duration);
                                                ui.end_row();
                                                if let Some(error) = &entry.error {
                                                    ui.label(egui::RichText::new(format!("Ошибка: {error}"))
                                                        .small().color(egui::Color32::from_rgb(225, 119, 119)));
                                                    ui.end_row();
                                                }
                                            }
                                        });
                                });
                            }
                        }
                    }
                    Page::Settings => {
                        if self.disk_space_bytes.is_none() && self.disk_space_error.is_none() && self.disk_space_rx.is_none() { self.refresh_disk_space(); }
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label("КАТАЛОГ ДАННЫХ");
                            ui.monospace(&self.data_dir);
                            ui.horizontal(|ui| {
                                match self.disk_space_bytes {
                                    Some(free) => { ui.label(format!("Свободно: {:.1} GiB", free as f64 / 1073741824.0)); }
                                    None if self.disk_space_rx.is_some() => { ui.spinner(); ui.label("Проверяем свободное место…"); }
                                    None if self.disk_space_error.is_some() => { ui.label(format!("Не удалось проверить: {}", self.disk_space_error.as_deref().unwrap_or("ошибка"))); }
                                    None => { ui.label("Свободное место пока не определено"); }
                                }
                                if ui.add_enabled(self.disk_space_rx.is_none(), egui::Button::new("↻ Обновить")).clicked() {
                                    self.disk_space_bytes = None;
                                    self.disk_space_error = None;
                                    self.refresh_disk_space();
                                }
                            });
                            if ui.add_enabled(!busy && self.startup_rx.is_none(), egui::Button::new("Изменить каталог…")).clicked()
                                && let Some(path) = rfd::FileDialog::new().pick_folder() {
                                self.change_data_dir(path);
                            }
                        });
                        ui.add_space(10.0);
                        ui.heading("Ресурсы ноутбука");
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.label("Применяется к следующему импорту; один парсер и один SQLite writer.");
                            ui.add(egui::Slider::new(&mut self.resource_settings.cpu_percent,25..=100).suffix("% CPU"));
                            ui.add(egui::Slider::new(&mut self.resource_settings.batch_rows,1_000..=20_000).step_by(1_000.0).text("Строк в пакете"));
                            ui.add(egui::Slider::new(&mut self.resource_settings.queue_batches,1..=4).text("Пакетов в очереди"));
                            ui.add(egui::Slider::new(&mut self.resource_settings.memory_limit_mib,32..=256).step_by(16.0).text("Целевой бюджет RAM, MiB"));
                            ui.add(egui::Slider::new(&mut self.resource_settings.disk_reserve_mib,256..=8192).step_by(256.0).text("Резерв диска, MiB"));
                            if ui.add_enabled(!busy && self.resource_save_rx.is_none(),egui::Button::new("Сохранить ограничения")).clicked() {
                                self.resource_settings.clamp();
                                let path=PathBuf::from(&self.data_dir).join("snapshot.resources.json");
                                match serde_json::to_vec_pretty(&self.resource_settings) {
                                    Ok(json) => {
                                        let (tx,rx)=bounded(1);
                                        self.resource_save_rx=Some(rx);
                                        self.resource_settings_status="Сохраняем параметры…".into();
                                        thread::spawn(move || {
                                            let result=std::fs::write(path,json).map_err(|error|error.to_string());
                                            let _=tx.send(result);
                                        });
                                    }
                                    Err(error) => self.resource_settings_status=format!("Ошибка подготовки настроек: {error}"),
                                }
                            }
                            ui.label(&self.resource_settings_status);
                        });
                        ui.add_space(8.0);
                        ui.label("SQLite WAL · точное сопоставление · приватные ключи и WIF не индексируются.");
                    }
                }
                ui.add_space(18.0);
            });
        });
    }
}