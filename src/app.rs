use eframe::egui;
use std::{path::PathBuf, sync::{Arc,Mutex}, thread};
use crossbeam_channel::{bounded,Receiver};

use crate::{database::Database, generator, importer, matching, model::{ImportStats,SourceInfo}};

#[derive(Clone,Copy,PartialEq,Eq)]
enum Page{Overview,Import,Matching,Results,Generator,Monitoring,Journal,Settings}
impl Page{
    fn all()->[(Self,&'static str);8]{[
        (Self::Overview,"Обзор"),(Self::Import,"Импорт"),(Self::Matching,"Сопоставление"),
        (Self::Results,"Результаты"),(Self::Generator,"NEXUS 3.0"),(Self::Monitoring,"Мониторинг"),
        (Self::Journal,"Журнал"),(Self::Settings,"Настройки")
    ]}
}

pub struct SnapshotApp{
    page:Page,
    data_dir:String,
    file_path:String,
    source_name:String,
    db:Option<Database>,
    sources:Vec<SourceInfo>,
    left_id:String,
    right_id:String,
    match_count:Option<u64>,
    status:String,
    import_rx:Option<Receiver<Result<ImportStats,String>>>,
    import_stats:Arc<Mutex<ImportStats>>,
    export_path:String,
    generator_status:String,
    generator_file:String,
    target_address:String,
    puzzle_folder:String,
    puzzle_status:String,
}
impl SnapshotApp{
    pub fn new(_cc:&eframe::CreationContext<'_>)->Self{
        let data_dir=std::env::var("SNAPSHOT_DATA_DIR").unwrap_or_else(|_|"D:\\SnapshotData".into());
        let puzzle_folder=PathBuf::from(&data_dir).join("puzzle_snapshots");
        let _=std::fs::create_dir_all(&puzzle_folder);
        let db_path=PathBuf::from(&data_dir).join("snapshot.sqlite");
        let (db,status)=match Database::open(&db_path){Ok(d)=>(Some(d),"База данных готова".into()),Err(e)=>(None,format!("Ошибка БД: {e}"))};
        let mut app=Self{page:Page::Overview,data_dir,file_path:String::new(),source_name:String::new(),db,sources:vec![],
            left_id:String::new(),right_id:String::new(),match_count:None,status,import_rx:None,
            import_stats:Arc::new(Mutex::new(ImportStats::default())),export_path:"D:\\SnapshotData\\matches.csv".into(),
            generator_status:"Готов к генерации".into(),generator_file:String::new(),
            target_address:String::new(),puzzle_folder:puzzle_folder.display().to_string(),
            puzzle_status:"Положите файлы .sv, .txt или .csv в папку puzzle_snapshots".into()};
        app.refresh_sources(); app
    }
    fn refresh_sources(&mut self){
        if let Some(db)=&self.db{if let Ok(s)=db.sources(){self.sources=s;}}
    }
    fn start_import(&mut self){
        let Some(db)=self.db.take() else {self.status="База данных недоступна".into();return};
        let db_path=PathBuf::from(&self.data_dir).join("snapshot.sqlite");
        let path=PathBuf::from(self.file_path.trim());
        if !path.is_file(){self.status="Выберите существующий файл".into();self.db=Some(db);return}
        let name=if self.source_name.trim().is_empty(){path.file_name().unwrap_or_default().to_string_lossy().to_string()}else{self.source_name.clone()};
        let (tx,rx)=bounded(1); self.import_rx=Some(rx); self.status="Импорт выполняется в фоновом потоке".into();
        thread::spawn(move||{
            drop(db);
            let result=Database::open(&db_path).and_then(|mut d|importer::import_file(&mut d,&path,&name))
                .map_err(|e|e.to_string());
            let _=tx.send(result);
        });
    }
    fn generate_nexus_batch(&mut self){
        let output_dir=PathBuf::from(&self.data_dir).join("nexus3");
        match generator::generate_batch(&output_dir){
            Ok(path)=>{
                self.generator_file=path.display().to_string();
                self.generator_status=format!("Готово: {} Bitcoin-наборов адресов",generator::BATCH_SIZE);
            }
            Err(error)=>self.generator_status=format!("Ошибка генерации: {error}"),
        }
    }
}
impl eframe::App for SnapshotApp{
    fn update(&mut self,ctx:&egui::Context,_frame:&mut eframe::Frame){
        if let Some(rx)=&self.import_rx{
            if let Ok(result)=rx.try_recv(){
                self.status=match result{Ok(s)=>format!("Импорт завершён: прочитано {}, добавлено {}, дубликатов {}, ошибок {}",s.records_read,s.records_inserted,s.duplicates,s.errors),Err(e)=>format!("Ошибка импорта: {e}")};
                self.import_rx=None;
                if let Ok(db)=Database::open(&PathBuf::from(&self.data_dir).join("snapshot.sqlite")){self.db=Some(db);}
                self.refresh_sources();
            }else{ctx.request_repaint_after(std::time::Duration::from_millis(300));}
        }
        egui::TopBottomPanel::top("top").show(ctx,|ui|{
            ui.horizontal(|ui|{
                ui.heading("Snapshot");
                ui.separator();
                ui.label("Импорт · точное сопоставление · NEXUS 3.0");
            });
        });
        egui::SidePanel::left("navigation").resizable(false).default_width(155.0).show(ctx,|ui|{
            ui.heading("Разделы"); ui.separator();
            for (page,label) in Page::all(){if ui.selectable_label(self.page==page,label).clicked(){self.page=page;}}
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min),|ui|{ui.separator();ui.label("Snapshot · NEXUS 3.0");});
        });
        egui::CentralPanel::default().show(ctx,|ui|{
            match self.page{
                Page::Overview=>{
                    ui.heading("Обзор");
                    ui.label(format!("Каталог данных: {}",self.data_dir));
                    ui.label(format!("Источников: {}",self.sources.len()));
                    let total:i64=self.sources.iter().map(|s|s.record_count).sum();
                    ui.label(format!("Записей в индексе: {total}"));
                    ui.separator(); ui.label(&self.status);
                    ui.label("Импортируйте два набора данных, затем сравните их на вкладке «Сопоставление».");
                },
                Page::Import=>{
                    ui.heading("Импорт данных");
                    ui.label("Файл CSV / TSV / JSONL / TXT / HEX / BIN, в том числе GZIP");
                    ui.horizontal(|ui|{ui.text_edit_singleline(&mut self.file_path);if ui.button("Выбрать файл…").clicked(){
                        if let Some(p)=rfd::FileDialog::new().pick_file(){self.file_path=p.display().to_string();}
                    }});
                    ui.horizontal(|ui|{ui.label("Имя источника");ui.text_edit_singleline(&mut self.source_name);});
                    if ui.button("Начать импорт").clicked() && self.import_rx.is_none(){self.start_import();}
                    ui.separator(); ui.label(&self.status);
                },
                Page::Matching=>{
                    ui.heading("Точное сопоставление");
                    ui.heading("Проверка целевого адреса в снимках BTC Puzzle");
                    ui.label("Папка снимков:");
                    ui.monospace(&self.puzzle_folder);
                    ui.label("Поддерживаемые файлы: .sv, .txt, .csv");
                    ui.text_edit_singleline(&mut self.target_address);
                    if ui.button("Проверить целевой адрес в снимках").clicked(){
                        let folder=PathBuf::from(&self.puzzle_folder);
                        self.puzzle_status=match crate::puzzle_snapshots::scan_folder(&folder,&self.target_address){
                            Ok(report)=>{
                                let mut message=format!("Файлов: {}, прочитано: {}, записей: {}, совпадений: {}",report.files_seen,report.files_read,report.records_seen,report.matches.len());
                                for hit in report.matches.iter().take(100){message.push_str(&format!("\\n{} : строка {} : {}",hit.file.display(),hit.line,hit.address));}
                                if !report.unsupported.is_empty(){message.push_str(&format!("\\nНе распознаны (не UTF-8 или неизвестные столбцы CSV): {}",report.unsupported.join(", ")));}
                                message
                            },
                            Err(e)=>format!("Ошибка проверки: {e}")
                        };
                    }
                    ui.label(&self.puzzle_status);
                    ui.separator();
                    ui.label("Существующее сопоставление двух импортированных источников:");
                    ui.label("Введите ID двух источников из списка ниже.");
                    ui.horizontal(|ui|{ui.label("Источник A");ui.text_edit_singleline(&mut self.left_id);ui.label("Источник B");ui.text_edit_singleline(&mut self.right_id);});
                    if ui.button("Найти точные совпадения").clicked(){
                        let parsed=self.left_id.parse::<i64>().ok().zip(self.right_id.parse::<i64>().ok());
                        self.match_count=parsed.and_then(|(a,b)|self.db.as_ref().and_then(|d|matching::count_matches(&d.conn,a,b).ok()));
                        self.status=if self.match_count.is_some(){"Сопоставление завершено".into()}else{"Проверьте ID источников или состояние базы".into()};
                    }
                    if let Some(n)=self.match_count{ui.strong(format!("Уникальных совпадений: {n}"));}
                },
                Page::Results=>{
                    ui.heading("Результаты");
                    ui.label("Экспортируйте точные совпадения между выбранными источниками.");
                    ui.text_edit_singleline(&mut self.export_path);
                    if ui.button("Экспортировать CSV").clicked(){
                        let parsed=self.left_id.parse::<i64>().ok().zip(self.right_id.parse::<i64>().ok());
                        self.status=match (parsed,&self.db){
                            (Some((a,b)),Some(db))=>match matching::export_matches(&db.conn,a,b,&PathBuf::from(&self.export_path)){Ok(n)=>format!("Экспортировано строк: {n}"),Err(e)=>format!("Ошибка экспорта: {e}")},
                            _=>"Укажите корректные ID источников".into()
                        };
                    }
                    ui.label(&self.status);
                },
                Page::Generator=>{
                    ui.heading("NEXUS 3.0 — генератор Bitcoin");
                    ui.label("Один запуск создаёт ровно 256 независимых ключей и наборов адресов основной сети Bitcoin.");
                    ui.label("Форматы: Legacy (1…), Nested SegWit (3…), Native SegWit (bc1q…).");
                    ui.separator();
                    if ui.button("Сгенерировать 256 адресов").clicked(){self.generate_nexus_batch();}
                    ui.separator();
                    ui.label(&self.generator_status);
                    if !self.generator_file.is_empty(){
                        ui.label("Файл результата:");
                        ui.monospace(&self.generator_file);
                    }
                    ui.separator();
                    ui.colored_label(egui::Color32::YELLOW,"Файл содержит приватные ключи и WIF. Храните его локально и никому не передавайте.");
                    ui.label("Генератор создаёт новые случайные ключи; он не сканирует диапазон BTC Puzzle и не проверяет совпадения с чужими адресами.");
                },
                Page::Monitoring=>{
                    ui.heading("Мониторинг");
                    ui.label("Импорт выполняется в отдельном потоке; интерфейс остаётся отзывчивым.");
                    ui.label(&self.status);
                },
                Page::Journal=>{
                    ui.heading("Журнал");
                    ui.label(&self.status);
                    ui.label("Детальные записи ошибок импорта хранятся в SQLite import_errors.");
                },
                Page::Settings=>{
                    ui.heading("Настройки");
                    ui.label("Каталог данных задаётся переменной SNAPSHOT_DATA_DIR.");
                    ui.label(&self.data_dir);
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
