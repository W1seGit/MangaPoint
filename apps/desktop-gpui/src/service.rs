//! A single owner serializes writes to the native profile. No catalog, conversion,
//! or library I/O runs on the window thread.
use super::engine::Engine;
use super::{
    catalog_search, import_rules,
    imports::{Report, Reviewed},
    quantity,
};
use anyhow::{Context, Result, ensure};
use async_channel::{Receiver, Sender};
use catalog::SuwayomiClient;
use library::{AppPaths, JsonFile, LibraryDb, LibraryFiles, Settings, SourceState};
use pipeline::{CancelFlag, ChapterRequest, import};
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[path = "export_jobs.rs"]
mod export_jobs;
#[path = "library_refresh.rs"]
mod library_refresh;
#[path = "source_jobs.rs"]
mod source_jobs;
use mangapoint_desktop_core::drive_identity::DriveIdentity;
pub use source_jobs::Action as SourceAction;

pub type Book = library::DownloadedSeries;

use super::queue::{DownloadQueue, SavedQueue};
/// Only update fields owned by the editor. The worker may have added chapters
/// or changed a bookmark while a preview was open.
#[derive(Default, Clone)]
pub struct Edits {
    pub conversion: library::ConversionSettings,
    pub preset: Option<String>,
    pub overridden: Vec<library::ConversionField>,
    pub crops: library::CropOverrides,
}
impl From<&Book> for Edits {
    fn from(b: &Book) -> Self {
        Self {
            conversion: b.settings.clone(),
            preset: b.preset_id.clone(),
            overridden: b.overridden.clone(),
            crops: b.crops.clone(),
        }
    }
}
impl Edits {
    pub fn apply(&self, b: &mut Book) {
        b.settings.clone_from(&self.conversion);
        b.preset_id.clone_from(&self.preset);
        b.overridden.clone_from(&self.overridden);
        b.crops.clone_from(&self.crops);
    }
}
// Change just the edited cell. A second edit can arrive before the first
// write completes, and editing a number may have changed the row order.
pub enum ChapterEdit {
    Number(Option<f64>),
    Name(String),
}

impl ChapterEdit {
    pub fn apply(&self, db: &mut LibraryDb, id: &str, key: &str) -> Result<bool> {
        let book = db.find(id).context("Book no longer exists")?;
        ensure!(book.is_imported(), "Only imported chapters can be edited.");
        let chapter = book.chapter(key).context("Chapter no longer exists")?;
        let (number, name) = match self {
            Self::Number(n) => (*n, chapter.name.clone()),
            Self::Name(name) => (chapter.number, name.trim().to_string()),
        };
        ensure!(
            number.is_none_or(|n| n.is_finite() && n >= 0.),
            "Invalid chapter number."
        );
        if chapter.number == number && chapter.name == name {
            return Ok(false);
        }
        Ok(db.set_chapter_details(id, key, number, &name))
    }
}

pub enum Command {
    Update(super::updates::Job),
    EditDetails(String, Box<import::BookMeta>, Option<Vec<u8>>),
    EditChapter(String, String, ChapterEdit),
    SaveSeries(Vec<(String, Edits)>),
    SavePresets {
        presets: library::PresetsDb,
        confirmation: Option<String>,
    },
    SaveQueue(SavedQueue),
    SaveLayout(super::workspace::Layout),
    Cover(String),
    Scan(Vec<PathBuf>, Option<String>),
    Import(Vec<Reviewed>, Option<String>, bool),
    StartEngine,
    FinishSources,
    InstallRecommended,
    Sources(Option<(String, bool)>),
    Discover,
    Extensions(SourceAction),
    Retest(Vec<(catalog::Source, sources::CheckOptions)>),
    Search(u64, String),
    SaveResult {
        title: String,
        sources: Vec<library::SavedSource>,
        count: Option<usize>,
        announce: bool,
    },
    RefreshLibrary(Option<String>),
    Supplement(Box<library_refresh::Supplement>),
    Chapters(catalog_search::Lookup),
    PlanChapters(u64, Vec<String>),
    ChapterTotal(String, usize, Vec<library::SavedSource>),
    Download {
        title: String,
        requests: Vec<ChapterRequest>,
        quality: Option<library::PageQuality>,
        replace: bool,
    },
    StoreChapter(String, library::DownloadedChapter),
    DownloadFinished(Result<String>),
    Export(super::export::Batch, pipeline::ExportTarget),
    ResumeExport(Option<DriveIdentity>),
    RemoveExport(String),

    Read(String, String),
    Bookmark(String, String, usize, f32, usize, library::ReaderPrefs),
    CheckWifi(String),
    Settings(Box<Settings>),
    OpenLibraryFolder,
    ReadingState(PathBuf, bool),
    ForgetFile(String, String, bool),
    DeleteExportedFiles(String),
    OpenSeriesFolder(String),
    Delete(Vec<String>, bool),
    DeleteChapters(String, Vec<String>),
    Quit,
}
pub enum Event {
    Update(super::updates::Message),
    CatalogPort(u16),
    LoadingDetails(String, bool),
    Supplement(Box<library_refresh::Supplement>),
    DetailsSaved(String),
    InvalidateCover(PathBuf),
    Presets(library::PresetsDb),
    Installed(bool),
    Boot(super::BootState),
    Queue(DownloadQueue),
    Layout(super::workspace::Layout),
    Speeds(library::SpeedDb),
    SavedChapter(String),
    DownloadProgress(pipeline::JobEvent),
    ExportPlan(Box<mangapoint_desktop_core::export::SavedExport>),
    DriveChanged(PathBuf, DriveIdentity, DriveIdentity),
    ExportFinished(Result<String>),
    ExportStarted(String, String, usize),
    ExportProgress(pipeline::JobEvent),
    Warning(String),
    Success(String),
    Cover(String, Vec<u8>),
    Scanned(import::ScanResult),
    ImportProgress(usize),
    ImportReport(Result<Report, String>),
    LibraryFolder(PathBuf),
    Library(LibraryDb),
    Exports(library::ExportsDb),
    SourceList(Vec<sources::InstalledSource>),
    Store(Vec<catalog::Extension>),
    ExtensionError(String),
    DiscoveryFailed(String),
    RefreshSources,
    Tested(String, library::TestRecord),
    TestsStopped,
    Offers(Vec<sources::Offer>),
    Search(u64, catalog_search::Update),
    InstalledSources(Vec<catalog::Source>, library::HealthDb),
    Chapters(u64, Result<catalog_search::Listing>),
    PlanChapters(u64, String, Result<catalog_search::Listing>),
    TitleInfo(u64, Box<library::SeriesInfo>, Option<Vec<u8>>),
    Pages(CancelFlag, Vec<PathBuf>, Vec<f32>),

    Status(String),
    Finished(Result<String>),
}
#[cfg(test)]
pub fn page_edges(pages: &[PathBuf]) -> Vec<f32> {
    measure_pages(pages, || false)
}
pub fn measure_pages(pages: &[PathBuf], cancelled: impl Fn() -> bool) -> Vec<f32> {
    // Measure on the worker. Layout can then find the visible pages with
    // two binary searches even for a book with thousands of pages.
    let mut edges = Vec::with_capacity(pages.len() + 1);
    edges.push(0.);
    for path in pages {
        if cancelled() {
            break;
        }
        let (w, h) = pipeline::preview::saved_dimensions(path).unwrap_or((2, 3));
        edges.push(edges.last().unwrap() + h as f32 / w as f32);
    }
    edges
}
pub fn recommended_offer(o: &sources::Offer) -> bool {
    o.default.requires == sources::Requires::Nothing
        && o.available
        && !o.installed
        && o.choice != Some(library::Choice::Skip)
}
pub type Request = (Command, CancelFlag);
pub fn paths() -> AppPaths {
    AppPaths::new(
        std::env::var_os("MANGAPOINT_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| AppPaths::default_root().with_file_name("mangapoint-gpui")),
    )
}
fn load_queue(paths: &AppPaths, db: &LibraryDb) -> DownloadQueue {
    let mut queue = if paths.queue_file().exists() {
        DownloadQueue::from_saved(JsonFile::new(paths.queue_file()).load())
    } else {
        // Migrate the first native builds on the next queue save. The original
        // file stays intact, and queue.json takes precedence even when empty.
        let old = JsonFile::<Vec<(String, Vec<ChapterRequest>)>>::new(
            paths.root.join("native-queue.json"),
        )
        .load();
        let mut queue = DownloadQueue::default();
        for (title, requests) in old {
            queue.add(super::transfers::batch(
                title,
                requests,
                pipeline::SourceChoice::Adaptive,
            ));
        }
        queue
    };
    // A crash can occur between a library write and the next queue snapshot.
    // Replacement jobs intentionally refer to chapters already on disk.
    for batch in &mut queue.batches {
        if batch.status.is_active()
            && !batch.replace
            && let Some(book) = db.find(&batch.series_id)
        {
            let saved: std::collections::HashSet<_> =
                book.chapters.iter().map(|c| c.key.as_str()).collect();
            let mut index = 0;
            batch.requests.retain(|_| {
                let keep = !saved.contains(batch.plan[index].as_str());
                index += 1;
                keep
            });
            batch.plan.retain(|key| !saved.contains(key.as_str()));
        }
    }
    queue
        .batches
        .retain(|b| !b.status.is_active() || !b.plan.is_empty());
    queue
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn files(p: &AppPaths, s: &Settings) -> LibraryFiles {
    LibraryFiles::new(s.library_dir.clone().unwrap_or_else(|| p.library_dir()))
        .with_other_roots(std::iter::once(p.library_dir()).chain(s.library_dirs.iter().cloned()))
}
struct Service {
    refresh: library_refresh::Refresh,
    sources: source_jobs::SourceJobs,
    worker: async_channel::WeakSender<Request>,
    paths: AppPaths,
    db: LibraryDb,
    settings: Settings,
    engine: Option<Engine>,
    export: Option<export_jobs::Running>,
    events: Sender<Event>,
}
pub fn run(
    rx: Receiver<Request>,
    events: Sender<Event>,
    worker: async_channel::WeakSender<Request>,
    paths: AppPaths,
    settings: Settings,
) -> Result<()> {
    std::fs::create_dir_all(&paths.root)?;
    let lock = std::fs::File::create(paths.root.join("native.lock"))?;
    lock.try_lock()
        .context("This MangaPoint profile is already open")?;
    mangapoint_desktop_core::updates::clear_leftovers(&paths);
    let mut service = Service {
        refresh: library_refresh::Refresh::new(),
        sources: Default::default(),
        worker,
        db: JsonFile::new(paths.library_file()).load(),
        settings,
        paths,
        engine: None,
        export: None,
        events,
    };
    // Finish recovering interrupted import replacements before processing a
    // new write against the same chapters.
    let files = files(&service.paths, &service.settings);
    let removed = import::sweep_leftovers(&files, &service.db);
    if removed > 0 {
        tracing::info!("Removed {removed} leftover import staging folders");
    }
    service.emit(Event::Library(service.db.clone()));
    service.emit(Event::Exports(
        JsonFile::new(service.paths.exports_file()).load(),
    ));
    if let Err(error) = service.restore_export() {
        service.emit(Event::Warning(error.to_string()));
    }
    service.emit(Event::Presets(
        JsonFile::new(service.paths.presets_file()).load(),
    ));
    service.emit(Event::Queue(load_queue(&service.paths, &service.db)));
    service.emit(Event::Layout(
        JsonFile::new(service.paths.root.join("export-layout.json")).load(),
    ));
    service.emit(Event::Speeds(
        JsonFile::new(service.paths.speeds_file()).load(),
    ));
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(tokio::task::LocalSet::new().run_until(async move {
            let spool = service.paths.spool_dir();
            tokio::task::spawn_blocking(move || {
                let removed = pipeline::sweep_spool(&spool, Duration::from_secs(24 * 3600));
                if removed > 0 {
                    tracing::info!("Removed {removed} old export scratch files");
                }
            });
            service.engine = Some(Engine::new(
                service.paths.clone(),
                &service.settings,
                service.events.clone(),
            ));
            let mut active: Option<CancelFlag> = None;
            let mut closing = false;
            let mut write_error = None;
            while let Ok((job, cancel)) = service.next_command(&rx).await {
                if matches!(job, Command::Quit) {
                    if let Some(export) = &service.export {
                        export.stop();
                    }
                    if let Some(flag) = &active {
                        closing = true;
                        flag.cancel();
                        flag.resume();
                        continue;
                    }
                    break;
                }
                if let Command::DownloadFinished(result) = job {
                    active = None;
                    if closing {
                        break;
                    }
                    let result = write_error.take().map_or(result, Err);
                    service.notify_completion("Download", &result, &cancel);
                    service.emit(Event::Finished(result));
                    continue;
                }
                let start = matches!(job, Command::Download { .. });
                let chapter = matches!(job, Command::StoreChapter(..));
                let deleting = matches!(job, Command::Delete(..) | Command::DeleteChapters(..));
                let quiet = matches!(
                    job,
                    Command::Update(..)
                        | Command::Read(..)
                        | Command::RemoveExport(..)
                        | Command::DeleteExportedFiles(..)
                        | Command::ForgetFile(..)
                        | Command::OpenSeriesFolder(..)
                        | Command::SaveQueue(..)
                        | Command::SaveLayout(..)
                        | Command::SaveSeries(..)
                        | Command::EditChapter(..)
                        | Command::SavePresets { .. }
                        | Command::Retest(_)
                        | Command::Extensions(_)
                        | Command::StartEngine
                        | Command::Discover
                        | Command::Search(..)
                        | Command::RefreshLibrary(..)
                        | Command::Supplement(..)
                        | Command::Chapters(..)
                        | Command::PlanChapters(..)
                        | Command::ChapterTotal(..)
                        | Command::SaveResult { .. }
                        | Command::Cover(..)
                        | Command::FinishSources
                        | Command::Bookmark(..)
                        | Command::Settings(..)
                );
                let export = matches!(job, Command::Export(..) | Command::ResumeExport(..));
                let result = service.execute(job, &cancel).await;
                if export {
                    if result.is_err() {
                        service.emit(Event::ExportFinished(result));
                    }
                } else if deleting {
                    match result {
                        Ok(message) => service.emit(Event::Success(message)),
                        Err(e) => service.emit(Event::Warning(format!("{e:#}"))),
                    }
                } else if start && result.is_ok() {
                    active = Some(cancel);
                } else if chapter {
                    if let Err(error) = result {
                        cancel.cancel();
                        write_error = Some(error);
                    }
                } else if !quiet {
                    service.emit(Event::Finished(result))
                } else if let Err(error) = result {
                    service.emit(Event::Warning(error.to_string()))
                }
            }
            if let Some(export) = service.export.take() {
                export.stop();
                let _ = export.join().await;
            }
            if let Some(engine) = service.engine.take() {
                engine.stop().await;
            }
        }));
    Ok(())
}
impl Service {
    fn notify_completion(&self, kind: &str, result: &Result<String>, flag: &CancelFlag) {
        let title = if result.is_ok() {
            format!("{kind} finished")
        } else {
            format!("{kind} failed")
        };
        let message = match result {
            Ok(text) => text.clone(),
            Err(err) => err.to_string(),
        };
        Self::system_notification(self.settings.notifications, title, message, flag);
    }

    fn system_notification(enabled: bool, title: String, message: String, flag: &CancelFlag) {
        if cfg!(test)
            || !enabled
            || flag.is_cancelled()
            || std::env::var_os("MANGAPOINT_NATIVE_SMOKE").is_some()
        {
            return;
        }
        tokio::task::spawn_blocking(move || {
            let _ = notify_rust::Notification::new()
                .appname("MangaPoint")
                .summary(&title)
                .body(&message)
                .show();
        });
    }
    fn emit(&self, event: Event) {
        let _ = self.events.try_send(event);
    }
    fn status(&self, s: impl Into<String>) {
        self.emit(Event::Status(s.into()))
    }
    fn save(&self) -> Result<()> {
        JsonFile::new(self.paths.library_file()).save(&self.db)?;
        self.emit(Event::Library(self.db.clone()));
        Ok(())
    }
    fn connected(&self) -> Option<SuwayomiClient> {
        self.engine.as_ref()?.current()
    }
    fn client(&self) -> impl Future<Output = Result<SuwayomiClient>> + use<> {
        let pending = self.engine.as_ref().map(Engine::client);
        async move { pending.context("Catalog is unavailable")?.await }
    }
    fn series_defaults(&self) -> (library::ConversionSettings, Option<String>) {
        let presets = JsonFile::<library::PresetsDb>::new(self.paths.presets_file()).load();
        self.settings
            .device_presets
            .get(&self.settings.device)
            .and_then(|id| presets.find(id))
            .map(|e| (e.preset.settings, Some(e.preset.id)))
            .unwrap_or_else(|| {
                (
                    self.settings.conversion.clone(),
                    self.settings.default_preset_id.clone(),
                )
            })
    }
    fn scan(
        &self,
        paths: &[PathBuf],
        target: Option<&str>,
        flag: &CancelFlag,
    ) -> import::ScanResult {
        let mut scan = import::scan(paths, flag);
        let existing = target
            .and_then(|id| self.db.find(id))
            .map(|b| b.chapters.as_slice())
            .unwrap_or_default();
        let taken: Vec<_> = existing.iter().filter_map(|c| c.number).collect();
        for book in &mut scan.books {
            if flag.is_cancelled() {
                break;
            }
            book.cover = book
                .cover
                .as_deref()
                .and_then(crate::series_info::small_cover);
            book.number_chapters(&taken);
            book.meet(existing);
            let title = import_rules::wanted_title(&book.meta.title, &book.label);
            let series = import_rules::resolve_series(&self.db, target, &title);
            let prints = import::book_fingerprints(book);
            if !prints.is_empty()
                && series.is_ok_and(|s| prints.iter().all(|p| self.db.has_imported_book(&s.id, p)))
            {
                for chapter in &mut book.chapters {
                    chapter.skip = true;
                }
                book.warnings
                    .push("Already imported: this same file was imported into the series before, so its chapters are left out. Tick the ones you want to import again.".into());
            }
        }
        scan
    }
    fn import_books(
        &mut self,
        books: Vec<Reviewed>,
        target: Option<String>,
        combine: bool,
        flag: &CancelFlag,
    ) -> Result<String> {
        let mut count = 0;
        let mut base = 0;
        let books = if combine && target.is_none() && books.len() > 1 {
            let chose_cover = books.first().is_some_and(|b| b.chose_cover);
            let merged = import::ImportBook::merge(books.into_iter().map(|b| b.book).collect())
                .context("No books selected")?;
            vec![Reviewed {
                book: merged,
                chose_cover,
            }]
        } else {
            books
        };
        for reviewed in books {
            ensure!(!flag.is_cancelled(), "Import cancelled");
            let pages = reviewed.book.included_pages();
            let label = reviewed.book.label.clone();
            match self.import_book(reviewed, target.as_deref(), base, flag) {
                Ok(true) => count += 1,
                Ok(false) => (),
                Err(e) => self.emit(Event::ImportReport(Err(format!("{label} — {e:#}")))),
            }
            base += pages;
        }
        ensure!(!flag.is_cancelled(), "Import cancelled");
        Ok(format!("Imported {}", quantity(count, "book")))
    }

    fn import_book(
        &mut self,
        reviewed: Reviewed,
        target: Option<&str>,
        base: usize,
        flag: &CancelFlag,
    ) -> Result<bool> {
        let Reviewed {
            mut book,
            chose_cover,
        } = reviewed;
        let files = files(&self.paths, &self.settings);
        let (defaults, preset) = self.series_defaults();
        let wanted = import_rules::wanted_title(&book.meta.title, &book.label);
        let import_rules::Resolved {
            id,
            title,
            new_series,
        } = import_rules::resolve_series(&self.db, target, &wanted).map_err(anyhow::Error::msg)?;
        let saved = self.db.find(&id);
        let has_cover = saved
            .and_then(|b| b.info.as_ref())
            .is_some_and(|i| i.has_cover);
        let existing = saved.map(|b| b.chapters.as_slice()).unwrap_or_default();
        let taken: Vec<_> = existing.iter().filter_map(|c| c.number).collect();
        book.number_chapters(&taken);
        book.meet_undecided(existing);
        // Export readers may still be using existing page files. Independent
        // new chapters in this batch can be committed as usual.
        if self.export.is_some() {
            let plan = JsonFile::<mangapoint_desktop_core::export::SavedExport>::new(
                self.paths.export_job_file(),
            )
            .load();
            if plan.items.iter().any(|item| item.series_id == id) {
                let mut held = 0;
                for ch in &mut book.chapters {
                    if !ch.skip && !matches!(ch.into, import::Placement::New) {
                        held += 1;
                        ch.skip = true;
                    }
                }
                if held > 0 {
                    self.emit(Event::ImportReport(Err(format!("{} of {title} {} not changed, because the series is being exported. Import again when the export has finished.",quantity(held,"chapter"),if held==1{"was"}else{"were"}))));
                }
            }
        }
        let already = book
            .chapters
            .iter()
            .filter(|c| c.skip && c.meets.is_some())
            .count();
        let pages = book.included_pages();
        let mut last = std::time::Instant::now();
        let outcome = if pages == 0 {
            import::CommitOutcome::default()
        } else {
            import::commit(
                &book,
                &files,
                &import::CommitTarget {
                    series_id: &id,
                    existing,
                    first_id: self.db.next_import_chapter_id(),
                    now: now(),
                },
                &mut |done, total| {
                    if done == total || last.elapsed() >= Duration::from_millis(100) {
                        last = std::time::Instant::now();
                        self.emit(Event::ImportProgress(base + done));
                    }
                },
                flag,
            )?
        };
        let report = Report {
            id: id.clone(),
            title: title.clone(),
            chapters: outcome.chapters.len(),
            pages: outcome.chapters.iter().map(|c| c.pages).sum(),
            skipped: outcome.skipped_pages,
            already,
        };
        if outcome.chapters.is_empty() {
            if pages == 0 || report.skipped > 0 {
                self.emit(Event::ImportReport(Ok(report)));
            }
            return Ok(false);
        }
        let wrote_cover = (chose_cover || !has_cover)
            && book
                .cover
                .as_ref()
                .is_some_and(|bytes| import::save_cover(&files.cover_path(&id), bytes).is_ok());
        if wrote_cover {
            self.emit(Event::InvalidateCover(files.cover_path(&id)));
        }
        let info = library::SeriesInfo {
            description: book.meta.description.clone(),
            author: book.meta.author.clone(),
            artist: book.meta.artist.clone(),
            status: book.meta.status.clone(),
            genres: book.meta.genres.clone(),
            has_cover: has_cover || wrote_cover,
            saved_at: now(),
            ..Default::default()
        };
        self.db
            .add_imported_to(
                &id,
                &title,
                &defaults,
                Some(info),
                book.source_names(),
                outcome.chapters,
                now(),
                new_series,
            )
            .context("Series removed")?;
        if new_series {
            self.db.adopt_default_preset(&id, &defaults, &preset);
        }
        self.db
            .note_content_prints(&id, import::content_prints(&book));
        self.db
            .note_imported_books(&id, import::book_fingerprints(&book));
        self.save()?;
        self.emit(Event::ImportReport(Ok(report)));
        Ok(true)
    }
    async fn delete_downloads(
        &mut self,
        files: &LibraryFiles,
        id: &str,
        keys: Vec<String>,
    ) -> Result<usize> {
        let book = self.db.find(id).context("Book no longer exists")?;
        ensure!(
            !book.is_imported() || keys.len() == 1,
            "Delete imported chapters one at a time."
        );
        let mut deleted: std::collections::HashSet<_> = keys.into_iter().collect();
        ensure!(
            book.chapters
                .iter()
                .filter(|c| deleted.contains(&c.key))
                .count()
                == deleted.len(),
            "These downloads have changed. Check your selection."
        );

        // Directory removal can take seconds on a slow disk. The profile
        // writer keeps its place while other async work remains responsive.
        let storage = files.clone();
        let series = id.to_owned();
        let count = book.chapters.len();
        let (deleted, cleared, failure) = tokio::task::spawn_blocking(move || {
            let mut failure = None;
            deleted.retain(|key| match storage.remove_chapter(&series, key) {
                Ok(()) => true,
                Err(e) => {
                    failure = Some(e);
                    false
                }
            });
            // The original also drops the cover, but only after the last
            // chapter is gone. Keep it when even one chapter remains.
            let cleared = !deleted.is_empty()
                && deleted.len() == count
                && storage.remove_series(&series).is_ok();
            (deleted, cleared, failure)
        })
        .await?;
        let removed = self.db.remove_chapters(id, &deleted);
        if cleared {
            if let Some(info) = self
                .db
                .series
                .iter_mut()
                .find(|s| s.id == id)
                .and_then(|s| s.info.as_mut())
            {
                info.has_cover = false;
            }
            self.emit(Event::InvalidateCover(files.cover_path(id)));
        }
        if removed > 0 {
            self.save()?;
        }
        if let Some(error) = failure {
            return Err(error).context("Could not delete that chapter");
        }
        Ok(removed)
    }
    async fn execute(&mut self, job: Command, flag: &CancelFlag) -> Result<String> {
        let files = files(&self.paths, &self.settings);
        match job {
            Command::Update(job) => {
                tokio::spawn(job.run(self.paths.clone(), self.events.clone()));
                Ok(String::new())
            }
            Command::SaveSeries(changes) => {
                for (id, edits) in changes {
                    let book = self
                        .db
                        .series
                        .iter_mut()
                        .find(|b| b.id == id)
                        .context("The book is no longer in the library.")?;
                    edits.apply(book);
                }
                JsonFile::new(self.paths.library_file()).save(&self.db)?;
                Ok(String::new())
            }
            Command::SavePresets {
                presets,
                confirmation,
            } => {
                JsonFile::new(self.paths.presets_file()).save(&presets)?;
                if self.db.follow_presets(&presets) {
                    JsonFile::new(self.paths.library_file()).save(&self.db)?;
                }
                if let Some(text) = confirmation {
                    self.emit(Event::Success(text));
                }
                Ok(String::new())
            }
            Command::SaveLayout(layout) => {
                JsonFile::new(self.paths.root.join("export-layout.json")).save(&layout)?;
                Ok(String::new())
            }
            Command::SaveQueue(queue) => {
                JsonFile::new(self.paths.queue_file()).save(&queue)?;
                Ok(String::new())
            }
            Command::Cover(url) => {
                if let Some(client) = self.connected() {
                    let events = self.events.clone();
                    static GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(5);
                    tokio::spawn(async move {
                        let Ok(_permit) = GATE.acquire().await else {
                            return;
                        };
                        if let Ok(bytes) = client.get_bytes(&url).await
                            && bytes.len() < 8 * 1024 * 1024
                        {
                            let _ = events.try_send(Event::Cover(url, bytes));
                        }
                    });
                }
                Ok(String::new())
            }
            Command::Scan(paths, target) => {
                let result = self.scan(&paths, target.as_deref(), flag);
                if !flag.is_cancelled() {
                    self.emit(Event::Scanned(result));
                }
                Ok(String::new())
            }
            Command::Import(books, target, combine) => {
                self.import_books(books, target, combine, flag)
            }
            Command::CheckWifi(url) => {
                pipeline::export::check_webdav(&url)
                    .await
                    .map_err(anyhow::Error::msg)?;
                Ok("The reader answered.".into())
            }
            Command::Settings(s) => {
                JsonFile::new(self.paths.settings_file()).save(&s)?;
                let restart = self.settings.browser_support != s.browser_support;
                self.settings = *s;
                if restart && let Some(engine) = &self.engine {
                    engine.start(self.settings.browser_support);
                }
                Ok(String::new())
            }
            Command::Bookmark(id, key, page, scroll, total, prefs) => {
                self.db.with_reading(&id, |p| {
                    p.prefs = prefs;
                    p.record(&key, page, scroll, total, now())
                });
                JsonFile::new(self.paths.library_file()).save(&self.db)?;
                Ok(String::new())
            }
            Command::Read(id, key) => {
                // Header probes can touch thousands of files on a slow drive.
                // Keep the profile writer and concurrent transfers responsive.
                let flag = flag.clone();
                let events = self.events.clone();
                tokio::task::spawn_blocking(move || {
                    let pages = files.page_files(&id, &key);
                    let edges = measure_pages(&pages, || flag.is_cancelled());
                    if !flag.is_cancelled() {
                        let _ = events.try_send(Event::Pages(flag, pages, edges));
                    }
                });
                Ok(String::new())
            }
            Command::DeleteExportedFiles(id) => {
                let file = JsonFile::<library::ExportsDb>::new(self.paths.exports_file());
                let entry = file
                    .load()
                    .records
                    .into_iter()
                    .find(|r| r.id == id)
                    .context("That export record no longer exists")?;
                let failed = tokio::task::spawn_blocking(move || {
                    entry
                        .files
                        .into_iter()
                        .filter_map(|output| {
                            if output.path.starts_with("http") {
                                return None;
                            }
                            let path = std::path::Path::new(&output.path);
                            match std::fs::symlink_metadata(path) {
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
                                _ => {}
                            }
                            if let Err(error) = library::delete_exported_file(path) {
                                tracing::warn!("Could not delete {}: {error}", path.display());
                                return Some(output.path);
                            }
                            None
                        })
                        .collect::<std::collections::HashSet<_>>()
                })
                .await?;
                // Other exports can finish during the file operations. Mutate
                // only this record in the latest snapshot on the profile worker.
                let mut records = file.load();
                if failed.is_empty() {
                    records.remove_record(&id);
                } else if let Some(entry) = records.records.iter_mut().find(|r| r.id == id) {
                    entry.files.retain(|f| failed.contains(&f.path));
                }
                file.save(&records)?;
                self.emit(Event::Exports(records));
                ensure!(
                    failed.is_empty(),
                    "{} file(s) could not be deleted.",
                    failed.len()
                );
                Ok(String::new())
            }
            Command::ForgetFile(id, path, delete) => {
                let file = JsonFile::<library::ExportsDb>::new(self.paths.exports_file());
                ensure!(
                    file.load()
                        .records
                        .iter()
                        .any(|r| r.id == id && r.files.iter().any(|f| f.path == path)),
                    "That export record no longer exists"
                );
                if delete {
                    let target = PathBuf::from(&path);
                    tokio::task::spawn_blocking(move || library::delete_exported_file(&target))
                        .await??;
                }
                let mut records = file.load();
                records.forget_file(&id, &path);
                file.save(&records)?;
                self.emit(Event::Exports(records));
                Ok(String::new())
            }
            Command::OpenSeriesFolder(id) => {
                let path = files.cover_path(&id);
                let folder = path.parent().context("No series folder")?.to_owned();
                std::fs::create_dir_all(&folder)?;
                self.emit(Event::LibraryFolder(folder));
                Ok(String::new())
            }
            Command::ReadingState(path, save) => {
                use web_engine::state;
                let other =
                    JsonFile::<state::State>::new(self.paths.root.join("reading-state-other.json"));
                if save {
                    let snapshot = state::export_from_library(
                        &self.db,
                        &other.load(),
                        &state::iso_of_ms(now().saturating_mul(1000)),
                    );
                    std::fs::write(path, state::to_json_pretty(&snapshot))?;
                    Ok(format!(
                        "Reading state saved for {}.",
                        super::quantity(snapshot.books.len(), "book")
                    ))
                } else {
                    let snapshot =
                        state::parse(&std::fs::read(path)?).map_err(anyhow::Error::msg)?;
                    let mut updated = self.db.clone();
                    let (applied, rest) =
                        state::apply_to_library(&mut updated, &snapshot, &other.load());
                    other.save(&rest)?;
                    self.db = updated;
                    self.save()?;
                    Ok(format!(
                        "Reading state loaded. {} updated, {} already further along, {} kept for later.",
                        applied.updated, applied.kept, applied.other
                    ))
                }
            }
            Command::OpenLibraryFolder => {
                std::fs::create_dir_all(files.root())?;
                self.emit(Event::LibraryFolder(files.root().to_path_buf()));
                Ok(String::new())
            }
            Command::EditDetails(id, data, cover) => {
                let book = self.db.find(&id).context("Book no longer exists")?;
                ensure!(book.is_imported(), "Only imported books can be edited.");
                ensure!(!data.title.trim().is_empty(), "Give the book a title.");
                let mut info = book.info.clone().unwrap_or_default();
                if let Some(cover) = cover {
                    let path = files.cover_path(&id);
                    import::save_cover(&path, &cover)?;
                    self.emit(Event::InvalidateCover(path));
                    info.has_cover = true;
                }
                info.author = data.author.trim().to_owned();
                info.artist = data.artist.trim().to_owned();
                info.description = data.description.trim().to_owned();
                info.status = data.status.trim().to_owned();
                info.genres = data.genres;
                info.saved_at = now();
                self.db.set_title(&id, &data.title);
                self.db.set_info(&id, info);
                self.save()?;
                self.emit(Event::DetailsSaved(id));
                Ok("Details saved.".into())
            }
            Command::EditChapter(id, key, edit) => {
                if edit.apply(&mut self.db, &id, &key)? {
                    self.save()?;
                }
                Ok(String::new())
            }
            Command::DeleteChapters(id, keys) => {
                self.stop_exports_for(std::slice::from_ref(&id)).await?;
                let removed = self.delete_downloads(&files, &id, keys).await?;
                Ok(format!("Deleted {}.", quantity(removed, "chapter")))
            }
            Command::Delete(ids, downloads_only) => {
                if downloads_only {
                    ensure!(
                        !ids.iter()
                            .any(|id| self.db.find(id).is_some_and(Book::is_imported)),
                        "Imported books have no source to download again"
                    );
                }
                self.stop_exports_for(&ids).await?;
                let mut removed = 0;
                for id in ids {
                    let book = self.db.find(&id).context("Book no longer exists")?;
                    if downloads_only {
                        let keys = book.chapters.iter().map(|c| c.key.clone()).collect();
                        removed += self.delete_downloads(&files, &id, keys).await?;
                    } else {
                        let storage = files.clone();
                        let series = id.clone();
                        tokio::task::spawn_blocking(move || storage.remove_series(&series))
                            .await??;
                        self.emit(Event::InvalidateCover(files.cover_path(&id)));
                        self.db.remove_series(&id);
                        self.save()?;
                        removed += 1;
                    }
                }
                Ok(if downloads_only {
                    format!(
                        "Deleted {}. The series stay in your library.",
                        quantity(removed, "downloaded chapter")
                    )
                } else {
                    format!("Removed {removed} series from your library.")
                })
            }
            Command::StartEngine => {
                self.engine
                    .as_ref()
                    .context("Catalog is unavailable")?
                    .start(self.settings.browser_support);
                Ok(String::new())
            }
            Command::FinishSources => {
                let file = JsonFile::<SourceState>::new(self.paths.sources_file());
                let mut state = file.load();
                if let Some(client) = self.connected()
                    && state
                        .choices
                        .values()
                        .any(|c| *c == library::Choice::Install)
                {
                    sources::SourceManager::new(&client).finish_onboarding(&mut state);
                    file.save(&state)?;
                }
                Ok(String::new())
            }
            Command::InstallRecommended | Command::Sources(_) => {
                let recommended = matches!(job, Command::InstallRecommended);
                let change = if let Command::Sources(change) = job {
                    change
                } else {
                    None
                };
                let client = self.client().await?;
                let manager = sources::SourceManager::new(&client);
                let file = JsonFile::<SourceState>::new(self.paths.sources_file());
                let mut state = file.load();
                manager.ensure_default_store(&mut state).await?;
                file.save(&state)?;
                let mut errors = Vec::new();
                if recommended {
                    let offers = manager.offers(&state).await?;
                    for offer in offers.iter().filter(|offer| recommended_offer(offer)) {
                        self.status(format!("Installing {}…", offer.default.name));
                        if let Err(error) = manager
                            .answer(&mut state, offer.default.id, library::Choice::Install)
                            .await
                        {
                            errors.push(format!("{}: {error}", offer.default.name));
                        } else {
                            file.save(&state)?;
                        }
                    }
                }
                if let Some((id, install)) = change {
                    let source = sources::defaults::find(&id).context("Unknown source")?;
                    if install {
                        manager
                            .answer(&mut state, &id, library::Choice::Install)
                            .await?
                    } else {
                        manager.remove(&mut state, &source.pkg_name()).await?
                    }
                    file.save(&state)?;
                }
                self.emit(Event::Offers(manager.offers(&state).await?));
                ensure!(errors.is_empty(), "{}", errors.join(" · "));
                Ok(String::new())
            }
            Command::Extensions(action) => {
                self.change_extensions(action);
                Ok(String::new())
            }
            Command::Retest(jobs) => {
                self.check_sources(jobs);
                Ok(String::new())
            }
            Command::Discover => {
                self.discover_sources();
                Ok(String::new())
            }
            Command::Search(generation, query) => {
                match self.client().await {
                    Ok(client) => catalog_search::Query {
                        client,
                        query,
                        generation,
                        events: self.events.clone(),
                        settings: self.settings.clone(),
                        health: self.paths.health_file(),
                    }
                    .start(flag.clone()),
                    Err(e) => self.emit(Event::Search(
                        generation,
                        catalog_search::Update::Finished(Err(e)),
                    )),
                }
                Ok(String::new())
            }
            Command::SaveResult {
                title,
                sources,
                count,
                announce,
            } => {
                let (defaults, preset) = self.series_defaults();
                let id = library::series_id(&title);
                ensure!(
                    !self.db.find(&id).is_some_and(Book::is_imported),
                    "That title belongs to an imported book"
                );
                let existing = self.db.find(&id).is_some();
                self.db.add_saved(&title, sources, &defaults, now());
                self.db.adopt_default_preset(&id, &defaults, &preset);
                if let Some(n) = count.filter(|n| *n > 0) {
                    self.db.set_chapter_total(&id, n);
                }
                self.save()?;
                if !existing && announce {
                    self.emit(Event::Success(format!("Added {title} to your library.")))
                }
                self.refresh_books(Some(&id));
                Ok(String::new())
            }
            Command::RefreshLibrary(id) => {
                self.refresh_books(id.as_deref());
                Ok(String::new())
            }
            Command::Supplement(update) => {
                self.supplement(update, &files)?;
                Ok(String::new())
            }
            Command::PlanChapters(generation, ids) => {
                match self.client().await {
                    Ok(client) => {
                        let jobs = ids
                            .into_iter()
                            .map(|id| catalog_search::PlanSource::from_book(id, &self.db))
                            .collect();
                        tokio::task::spawn_local(catalog_search::load_plan(
                            generation,
                            jobs,
                            client,
                            self.events.clone(),
                            self.worker.clone(),
                            flag.clone(),
                        ));
                    }
                    Err(e) => {
                        for id in ids {
                            self.emit(Event::PlanChapters(
                                generation,
                                id,
                                Err(anyhow::anyhow!("{e:#}")),
                            ));
                        }
                    }
                }
                Ok(String::new())
            }
            Command::Chapters(lookup) => {
                match self.client().await {
                    Ok(client) => {
                        let chapters = self
                            .db
                            .find(&library::series_id(&lookup.title))
                            .into_iter()
                            .filter(|b| !b.is_imported())
                            .flat_map(|b| &b.chapters)
                            .map(|c| (c.source_id.clone(), c.chapter_id))
                            .collect();
                        tokio::task::spawn_local(lookup.load(
                            client,
                            chapters,
                            self.events.clone(),
                            self.worker.clone(),
                        ));
                    }
                    Err(error) => self.emit(Event::Chapters(lookup.generation, Err(error))),
                }
                Ok(String::new())
            }
            Command::ChapterTotal(id, total, recovered) => {
                if self.db.find(&id).is_some_and(|b| !b.is_imported()) {
                    let changed = self.db.set_chapter_total(&id, total);
                    if !recovered.is_empty() {
                        self.db.add_sources(&id, recovered);
                        self.save()?;
                    } else if changed {
                        self.save()?;
                    }
                }
                Ok(String::new())
            }
            Command::Download {
                title,
                requests,
                quality,
                replace,
            } => {
                let client = self.client().await?;
                let id = library::series_id(&title);
                ensure!(
                    !self.db.find(&id).is_some_and(Book::is_imported),
                    "That title belongs to an imported book"
                );
                let mut settings = self.settings.clone();
                if let Some(quality) = quality {
                    settings.page_quality = quality;
                }
                let mut job = super::transfers::Transfer {
                    speed_file: self.paths.speeds_file(),
                    client,
                    files,
                    title,
                    replace,
                    requests,
                    settings,
                    events: self.events.clone(),
                    worker: self
                        .worker
                        .upgrade()
                        .context("No worker to save downloads")?,
                    flag: flag.clone(),
                };
                tokio::task::spawn_local(async move { job.run().await });
                Ok(String::new())
            }
            Command::StoreChapter(title, chapter) => {
                let key = chapter.key.clone();
                let id = library::series_id(&title);
                let cover = files.cover_path(&id);
                if !cover.exists()
                    && let Ok(bytes) = std::fs::read(files.page_path(&id, &key, 0))
                    && let Some(bytes) = super::series_info::small_cover(&bytes)
                {
                    let _ = import::save_cover(&cover, &bytes);
                }
                self.db
                    .record_chapter(&title, &self.settings.conversion, chapter, now());
                self.save()?;
                self.emit(Event::SavedChapter(key));
                Ok(String::new())
            }
            Command::DownloadFinished(_) => unreachable!(),
            Command::Export(batch, target) => self.begin_export(batch, target, flag).await,
            Command::ResumeExport(drive) => self.resume_export(drive, flag).await,
            Command::RemoveExport(id) => self.remove_export(&id),
            Command::Quit => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_an_import_keeps_storage_identity_and_reopens_in_the_saved_order() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (events, rx) = async_channel::unbounded();
        let mut s = Service {
            refresh: library_refresh::Refresh::new(),
            sources: Default::default(),
            paths: AppPaths::new(temp.path()),
            engine: None,
            export: None,
            worker: async_channel::unbounded().0.downgrade(),
            db: Default::default(),
            settings: Default::default(),
            events,
        };
        let chapters = ["one", "two"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| library::DownloadedChapter {
                key: name.into(),
                name: name.into(),
                number: Some((i + 1) as f64),
                pages: 1,
                source_id: library::IMPORT_SOURCE.into(),
                ..Default::default()
            })
            .collect();
        let id = s.db.add_imported(
            "Garden",
            &s.settings.conversion,
            None,
            vec!["pages.cbz".into()],
            chapters,
            1,
        );
        let other =
            s.db.add_saved("A source title", vec![], &s.settings.conversion, 2);
        let files = files(&s.paths, &s.settings);
        for key in ["one", "two"] {
            std::fs::create_dir_all(files.chapter_dir(&id, key))?;
            std::fs::write(files.page_path(&id, key, 0), key)?;
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let cancel = CancelFlag::new();
        let mut run = |command| rt.block_on(s.execute(command, &cancel));
        let data = Box::new(import::BookMeta {
            title: "  Renamed  ".into(),
            artist: "A".into(),
            author: "B".into(),
            genres: vec!["Comedy".into()],
            description: "Two lines\nwith whitespace ".into(),
            status: "Completed".into(),
            ..Default::default()
        });
        assert!(run(Command::EditDetails(other.clone(), data.clone(), None)).is_err());
        assert!(run(Command::EditDetails(id.clone(), Default::default(), None)).is_err());
        assert!(
            run(Command::EditChapter(
                id.clone(),
                "one".into(),
                ChapterEdit::Number(Some(-5.))
            ))
            .is_err()
        );
        run(Command::EditChapter(
            id.clone(),
            "one".into(),
            ChapterEdit::Name("First Ride".into()),
        ))?;
        run(Command::EditChapter(
            id.clone(),
            "one".into(),
            ChapterEdit::Number(Some(2.5)),
        ))?;
        run(Command::EditDetails(
            id.clone(),
            data,
            Some(b"new artwork".to_vec()),
        ))?;
        let db: LibraryDb = JsonFile::new(s.paths.library_file()).load();
        let b = db.find(&id).unwrap();
        assert_eq!(b.title, "Renamed");
        assert_eq!(b.imported.as_ref().unwrap().files, ["pages.cbz"]);
        assert_eq!(b.chapters[0].key, "two");
        assert_eq!(b.chapters[1].name, "First Ride");
        assert_eq!(b.chapters[1].number, Some(2.5));
        let info = b.info.as_ref().unwrap();
        assert_eq!(info.description, "Two lines\nwith whitespace");
        assert_eq!(info.genres, ["Comedy"]);
        assert!(info.has_cover);
        assert_eq!(std::fs::read(files.cover_path(&id))?, b"new artwork");
        assert_eq!(std::fs::read(files.page_path(&id, "one", 0))?, b"one");
        assert!(
            std::iter::from_fn(|| rx.try_recv().ok())
                .any(|evt| matches!(evt, Event::InvalidateCover(_)))
        );
        assert!(
            rt.block_on(s.execute(Command::Delete(vec![id.clone()], true), &cancel))
                .is_err()
        );
        assert!(
            rt.block_on(s.execute(
                Command::DeleteChapters(id.clone(), vec!["one".into(), "two".into()]),
                &cancel
            ))
            .is_err()
        );
        rt.block_on(s.execute(
            Command::DeleteChapters(id.clone(), vec!["two".into()]),
            &cancel,
        ))?;
        assert!(!files.chapter_dir(&id, "two").exists());
        assert_eq!(std::fs::read(files.page_path(&id, "one", 0))?, b"one");
        assert_eq!(s.db.find(&id).unwrap().chapters.len(), 1);
        Ok(())
    }

    #[test]
    fn deleting_an_export_retains_files_that_could_not_be_removed() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (events, rx) = async_channel::unbounded();
        let mut service = Service {
            refresh: library_refresh::Refresh::new(),
            sources: Default::default(),
            worker: async_channel::unbounded().0.downgrade(),
            paths: AppPaths::new(temp.path()),
            db: Default::default(),
            settings: Default::default(),
            events,
            engine: None,
            export: None,
        };
        let file = JsonFile::<library::ExportsDb>::new(service.paths.exports_file());
        let good = temp.path().join("finished.xtch");
        let protected = temp.path().join("notes.txt");
        let missing = temp.path().join("missing.xtc");
        std::fs::write(&good, b"export")?;
        std::fs::write(&protected, b"keep")?;
        let mut db = library::ExportsDb::default();
        db.add(library::ExportRecord {
            id: "r".into(),
            files: [
                good.display().to_string(),
                protected.display().to_string(),
                missing.display().to_string(),
                "http://localhost/sent.xtc".into(),
            ]
            .into_iter()
            .map(|path| library::ExportedFileRecord { path, bytes: 5 })
            .collect(),
            ..Default::default()
        });
        file.save(&db)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let flag = CancelFlag::new();
        assert!(
            rt.block_on(service.execute(Command::DeleteExportedFiles("unknown".into()), &flag))
                .is_err()
        );
        assert!(good.exists());
        assert!(
            rt.block_on(service.execute(Command::DeleteExportedFiles("r".into()), &flag))
                .is_err()
        );
        let after = file.load();
        assert_eq!(after.records[0].files.len(), 1);
        assert_eq!(
            after.records[0].files[0].path,
            protected.display().to_string()
        );
        assert!(matches!(rx.try_recv()?, Event::Exports(_)));
        assert_eq!(std::fs::read(protected)?, b"keep");
        assert!(!good.exists());
        Ok(())
    }

    #[test]
    fn deleting_a_selection_preserves_other_chapters_and_the_series() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (events, rx) = async_channel::unbounded();
        let mut s = Service {
            refresh: library_refresh::Refresh::new(),
            sources: Default::default(),
            worker: async_channel::unbounded().0.downgrade(),
            paths: AppPaths::new(temp.path()),
            db: Default::default(),
            settings: Default::default(),
            events,
            engine: None,
            export: None,
        };
        let files = files(&s.paths, &s.settings);
        let id = library::series_id("Book");
        for key in ["a", "b"] {
            s.db.record_chapter(
                "Book",
                &s.settings.conversion,
                library::DownloadedChapter {
                    key: key.into(),
                    ..Default::default()
                },
                0,
            );
            std::fs::create_dir_all(files.chapter_dir(&id, key))?;
            std::fs::write(files.page_path(&id, key, 0), key)?;
        }
        s.db.series[0].info = Some(library::SeriesInfo {
            has_cover: true,
            ..Default::default()
        });
        let cover = files.cover_path(&id);
        std::fs::write(&cover, b"book-cover")?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let flag = CancelFlag::new();
        assert!(
            rt.block_on(s.execute(
                Command::DeleteChapters(id.clone(), vec!["a".into(), "unknown".into()]),
                &flag
            ))
            .is_err()
        );
        assert!(files.page_path(&id, "a", 0).exists());
        let message =
            rt.block_on(s.execute(Command::DeleteChapters(id.clone(), vec!["a".into()]), &flag))?;
        assert_eq!(std::fs::read(&cover)?, b"book-cover");
        let db: LibraryDb = JsonFile::new(s.paths.library_file()).load();
        assert!(db.find(&id).unwrap().chapter("a").is_none());
        assert!(!files.chapter_dir(&id, "a").exists());
        assert_eq!(std::fs::read_to_string(files.page_path(&id, "b", 0))?, "b");
        rt.block_on(s.execute(Command::DeleteChapters(id.clone(), vec!["b".into()]), &flag))?;
        assert!(s.db.find(&id).unwrap().chapters.is_empty());
        assert!(
            !files.series_dir(&id).exists(),
            "last chapter must release the cached cover"
        );
        let stored: LibraryDb = JsonFile::new(s.paths.library_file()).load();
        let saved = stored.find(&id).unwrap();
        assert!(saved.chapters.is_empty());
        assert!(!saved.info.as_ref().unwrap().has_cover);
        assert!(
            std::iter::from_fn(|| rx.try_recv().ok())
                .any(|e| matches!(e, Event::InvalidateCover(path) if path==cover))
        );
        assert_eq!(message, "Deleted 1 chapter.");
        // A failed deletion must keep both the cover and the failed chapter,
        // while successful deletions and their reading progress are durable.
        for key in ["broken", "ok"] {
            s.db.record_chapter(
                "Book",
                &s.settings.conversion,
                library::DownloadedChapter {
                    key: key.into(),
                    ..Default::default()
                },
                0,
            );
        }
        s.db.with_reading(&id, |p| {
            p.mark_read("broken", 1, 10);
            p.record("ok", 1, 0., 4, 11);
        });
        std::fs::create_dir_all(files.chapter_dir(&id, "ok"))?;
        std::fs::write(files.chapter_dir(&id, "broken"), b"not a folder")?;
        std::fs::write(&cover, b"saved again")?;
        s.db.series[0].info.as_mut().unwrap().has_cover = true;
        let delete_all = || Command::Delete(vec![id.clone()], true);
        let result = rt.block_on(s.execute(delete_all(), &flag));
        assert!(result.is_err());
        let stored: LibraryDb = JsonFile::new(s.paths.library_file()).load();
        assert!(stored.find(&id).unwrap().chapter("broken").is_some());
        assert!(stored.find(&id).unwrap().chapter("ok").is_none());
        assert!(stored.reading_of(&id).unwrap().is_read("broken"));
        assert!(stored.reading_of(&id).unwrap().chapter.is_none());
        assert_eq!(std::fs::read(&cover)?, b"saved again");
        std::fs::remove_file(files.chapter_dir(&id, "broken"))?;
        assert_eq!(
            rt.block_on(s.execute(delete_all(), &flag))?,
            "Deleted 1 downloaded chapter. The series stay in your library."
        );
        assert!(!files.series_dir(&id).exists());
        assert_eq!(
            rt.block_on(s.execute(Command::Delete(vec![id.clone()], false), &flag))?,
            "Removed 1 series from your library."
        );
        Ok(())
    }

    #[test]
    fn queue_restore_migrates_and_recovers_without_redownloading_saved_chapters() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::new(temp.path());
        let mut db = LibraryDb::default();
        let jobs: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|key| ChapterRequest {
                name: key.into(),
                key: Some(key.into()),
                number: None,
                options: vec![],
            })
            .collect();
        JsonFile::new(paths.root.join("native-queue.json"))
            .save(&vec![("Example".to_string(), jobs)])?;
        let mut queue = load_queue(&paths, &db);
        assert_eq!(queue.batches[0].plan, ["a", "b"]);
        queue.start(1);
        JsonFile::new(paths.queue_file()).save(&queue.to_saved())?;
        db.record_chapter(
            "Example",
            &Default::default(),
            library::DownloadedChapter {
                key: "b".into(),
                ..Default::default()
            },
            0,
        );
        let recovered = load_queue(&paths, &db);
        assert_eq!(recovered.next_to_start(), Some(1));
        assert_eq!(recovered.batches[0].plan, ["a"]);
        assert_eq!(recovered.batches[0].requests.len(), 1);
        queue.batches[0].replace = true;
        JsonFile::new(paths.queue_file()).save(&queue.to_saved())?;
        assert_eq!(load_queue(&paths, &db).batches[0].plan, ["a", "b"]);
        JsonFile::new(paths.queue_file()).save(&SavedQueue::default())?;
        assert!(load_queue(&paths, &db).batches.is_empty());
        Ok(())
    }

    #[test]
    fn linked_presets_persist_without_overwriting_per_book_changes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (events, inbox) = async_channel::unbounded();
        let mut service = Service {
            refresh: library_refresh::Refresh::new(),
            sources: Default::default(),
            worker: async_channel::unbounded().0.downgrade(),
            paths: AppPaths::new(temp.path()),
            db: Default::default(),
            settings: Default::default(),
            events,
            engine: None,
            export: None,
        };
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let flag = CancelFlag::new();
        let mut presets = library::PresetsDb::default();
        let mut settings = library::ConversionSettings::default();
        let id = presets.save_new("Example", settings.clone())?;
        for name in ["Follows", "Customized"] {
            let mut book = Book {
                id: name.into(),
                preset_id: Some(id.clone()),
                settings: settings.clone(),
                ..Default::default()
            };
            if name == "Customized" {
                book.settings.contrast = 79;
                book.overridden.push(library::ConversionField::Contrast);
            }
            service.db.series.push(book);
        }
        settings.contrast = 68;
        settings.orientation = library::Orientation::Landscape;
        presets.overwrite(&id, settings)?;
        rt.block_on(service.execute(
            Command::SavePresets {
                presets: presets.clone(),
                confirmation: Some("Preset saved.".into()),
            },
            &flag,
        ))?;
        assert!(matches!(
            inbox.try_recv(), Ok(Event::Success(message)) if message == "Preset saved."
        ));
        let db: LibraryDb = JsonFile::new(service.paths.library_file()).load();
        assert_eq!(db.series[0].settings.contrast, 68);
        assert_eq!(db.series[1].settings.contrast, 79);
        assert_eq!(
            db.series[1].settings.orientation,
            library::Orientation::Landscape
        );
        presets.delete(&id)?;
        rt.block_on(service.execute(
            Command::SavePresets {
                presets,
                confirmation: Some("Preset deleted.".into()),
            },
            &flag,
        ))?;
        assert!(matches!(
            inbox.try_recv(), Ok(Event::Success(message)) if message == "Preset deleted."
        ));
        let after: LibraryDb = JsonFile::new(service.paths.library_file()).load();
        for (before, after) in db.series.iter().zip(&after.series) {
            assert!(after.preset_id.is_none());
            assert_eq!(after.settings, before.settings);
        }
        // Make a parent that cannot contain the settings file. An
        // unsuccessful write must not acknowledge a save to the user.
        let blocked = temp.path().join("not-a-directory");
        std::fs::write(&blocked, b"file")?;
        service.paths = AppPaths::new(blocked);
        assert!(
            rt.block_on(service.execute(
                Command::SavePresets {
                    presets: Default::default(),
                    confirmation: Some("Preset saved.".into()),
                },
                &flag
            ))
            .is_err()
        );
        assert!(inbox.is_empty());
        Ok(())
    }

    #[test]
    fn local_round_trip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = AppPaths::new(temp.path().join("profile"));
        let folder = temp.path().join("Test Book");
        std::fs::create_dir(&folder)?;
        for n in 1..=2 {
            std::fs::write(
                folder.join(format!("{n}.jpg")),
                include_bytes!("../../../docs/screenshots/library.jpg"),
            )?;
        }
        let (events, rx) = async_channel::unbounded();
        let mut s = Service {
            refresh: library_refresh::Refresh::new(),
            sources: Default::default(),
            worker: async_channel::unbounded().0.downgrade(),
            paths,
            db: Default::default(),
            settings: Default::default(),
            events,
            engine: None,
            export: None,
        };
        let flag = CancelFlag::new();
        let mut scan = s.scan(std::slice::from_ref(&folder), None, &flag);
        assert!(s.db.series.is_empty());
        assert!(scan.failures.is_empty());
        let reviewed = Reviewed {
            book: scan.books.remove(0),
            chose_cover: false,
        };
        s.import_books(vec![reviewed], None, false, &flag)?;
        let mut book = s.db.series[0].clone();
        assert_eq!(book.page_count(), 2);
        let id = book.id.clone();
        let key = book.chapters[0].key.clone();
        // A skipped collision still has a result row and must not change the files.
        let mut duplicate = s
            .scan(std::slice::from_ref(&folder), Some(&id), &flag)
            .books
            .remove(0);
        duplicate.chapters[0].number = Some(1.);
        duplicate.meet(&book.chapters);
        assert!(duplicate.chapters[0].skip);
        let before = rx.len();
        s.import_books(
            vec![Reviewed {
                book: duplicate,
                chose_cover: false,
            }],
            Some(id.clone()),
            false,
            &flag,
        )?;
        assert_eq!(rx.len(), before + 1);
        assert_eq!(s.db.find(&id).unwrap().page_count(), 2);
        for (choice, expected) in [
            (import::Placement::Append(key.clone()), 4),
            (import::Placement::Replace(key.clone()), 2),
        ] {
            let mut scan = s.scan(std::slice::from_ref(&folder), Some(&id), &flag);
            let mut extra = scan.books.remove(0);
            let chapter = &mut extra.chapters[0];
            chapter.number = Some(1.);
            extra.meet(&book.chapters);
            assert!(extra.chapters[0].skip);
            extra.chapters[0].skip = false;
            extra.chapters[0].into = choice;
            s.import_books(
                vec![Reviewed {
                    book: extra,
                    chose_cover: false,
                }],
                Some(id.clone()),
                false,
                &flag,
            )?;
            let saved = s.db.find(&id).unwrap();
            assert_eq!(saved.page_count(), expected);
            assert_eq!(saved.chapters.len(), 1);
            assert_eq!(saved.chapters[0].key, key);
        }
        let rt = tokio::runtime::Runtime::new()?;
        rt.block_on(tokio::task::LocalSet::new().run_until(async {
            let saved_id = library::series_id("Saved book");
            let source = library::SavedSource {
                source_id: "test".into(),
                manga_id: 123,
                ..Default::default()
            };
            for _ in 0..2 {
                s.execute(
                    Command::SaveResult {
                        title: "Saved book".into(),
                        sources: vec![source.clone()],
                        count: Some(11),
                        announce: true,
                    },
                    &flag,
                )
                .await?;
            }
            let saved: LibraryDb = JsonFile::new(s.paths.library_file()).load();
            let entry = saved.find(&saved_id).unwrap();
            assert!(entry.chapters.is_empty());
            assert_eq!(entry.sources.len(), 1);
            assert_eq!(entry.chapter_total, Some(11));
            s.execute(Command::Delete(vec![saved_id], false), &flag)
                .await?;
            s.execute(Command::Read(id.clone(), key.clone()), &flag)
                .await?;
            let pages = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    if let Event::Pages(reader, p, edges) = rx.recv().await.unwrap() {
                        assert!(reader.same(&flag));
                        assert_eq!(edges.len(), 3);
                        assert!(edges[1] > 0. && edges[2] > edges[1]);
                        break p;
                    }
                }
            })
            .await?;
            assert_eq!(pages.len(), 2);
            s.execute(
                Command::Bookmark(
                    id.clone(),
                    key,
                    1,
                    0.71,
                    2,
                    library::ReaderPrefs {
                        zoom: Some(150),
                        ..Default::default()
                    },
                ),
                &flag,
            )
            .await?;
            let persisted: LibraryDb = JsonFile::new(s.paths.library_file()).load();
            assert_eq!(persisted.reading_of(&id).unwrap().page, 1);
            assert_eq!(persisted.reading_of(&id).unwrap().scroll, 0.71);
            assert_eq!(persisted.reading_of(&id).unwrap().prefs.zoom, Some(150));
            let mut edits = Edits::from(&book);
            edits.conversion.contrast = 81;
            edits.crops.series = Some(library::CropRect {
                left: 0.05,
                ..Default::default()
            });
            s.execute(Command::SaveSeries(vec![(id.clone(), edits)]), &flag)
                .await?;
            let persisted: LibraryDb = JsonFile::new(s.paths.library_file()).load();
            let saved = persisted.find(&id).unwrap();
            assert_eq!(saved.settings.contrast, 81);
            assert_eq!(saved.crops.series.unwrap().left, 0.05);
            assert_eq!(persisted.reading_of(&id).unwrap().page, 1);
            assert_eq!(persisted.reading_of(&id).unwrap().scroll, 0.71);
            assert_ne!(s.settings.conversion.contrast, 81);
            for output in library::OutputFormat::ALL {
                book.settings.set_output(output);
                let path = temp.path().join(output.extension());
                std::fs::create_dir_all(&path)?;
                s.execute(
                    Command::Export(
                        crate::export::Batch {
                            books: vec![book.clone()],
                            device: s.settings.device_profile(),
                            grouping: pipeline::Grouping::Single,
                            original: None,
                        },
                        pipeline::ExportTarget::Folder { path: path.clone() },
                    ),
                    &flag,
                )
                .await?;
                s.export.take().unwrap().join().await?;
                let exported = std::fs::read_dir(path)?.next().unwrap()?.path();
                assert!(exported.metadata()?.len() > 0);
                assert_eq!(
                    exported.extension().unwrap(),
                    output.extension().trim_start_matches('.')
                );
            }
            for format in pipeline::OriginalFormat::ALL {
                let path = temp.path().join(format!("original-{}", format.extension()));
                std::fs::create_dir_all(&path)?;
                s.execute(
                    Command::Export(
                        crate::export::Batch {
                            books: vec![book.clone()],
                            device: device_profiles::phone_original(),
                            grouping: pipeline::Grouping::Single,
                            original: Some(format),
                        },
                        pipeline::ExportTarget::Folder { path: path.clone() },
                    ),
                    &flag,
                )
                .await?;
                s.export.take().unwrap().join().await?;
                let exported = std::fs::read_dir(path)?.next().unwrap()?.path();
                assert_eq!(exported.extension().unwrap(), format.extension());
                assert!(exported.metadata()?.len() > 0);
                if format == pipeline::OriginalFormat::Cbz {
                    let mut scan = s.scan(std::slice::from_ref(&exported), None, &flag);
                    let mut book = scan.books.remove(0);
                    book.meta.title = "Round trip".into();
                    s.import_books(
                        vec![Reviewed {
                            book,
                            chose_cover: false,
                        }],
                        None,
                        false,
                        &flag,
                    )?;
                    let duplicate =
                        s.scan(&[exported], Some(&library::series_id("Round trip")), &flag);
                    assert_eq!(duplicate.books[0].included_pages(), 0);
                    assert!(!duplicate.books[0].warnings.is_empty());
                    let imported = s.db.series.last().unwrap();
                    let archive_id = imported.id.clone();
                    let key = imported.chapters[0].key.clone();
                    s.db.with_reading(&archive_id, |p| p.record(&key, 1, 0.6, 2, now()));
                    let state_path = temp.path().join("reading.mpstate");
                    s.execute(Command::ReadingState(state_path.clone(), true), &flag)
                        .await?;
                    let shared = web_engine::state::parse(&std::fs::read(&state_path)?).unwrap();
                    assert_eq!(shared.books.len(), 1);
                    s.db.reading.remove(&archive_id);
                    s.execute(Command::ReadingState(state_path, false), &flag)
                        .await?;
                    assert_eq!(s.db.reading_of(&archive_id).unwrap().page, 1);
                    s.execute(Command::Delete(vec![archive_id], false), &flag)
                        .await?;
                }
            }
            s.execute(Command::Delete(vec![id], false), &flag).await?;
            assert!(s.db.series.is_empty());
            let records: library::ExportsDb = JsonFile::new(s.paths.exports_file()).load();
            assert_eq!(records.records.len(), 6);
            assert!(
                records
                    .records
                    .iter()
                    .all(|r| r.pages > 0 && r.chapter_keys.len() == 1)
            );
            Ok(())
        }))
    }
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod recovery_tests;
