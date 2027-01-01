#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[rustfmt::skip]
#[allow(dead_code)]
#[path = "../../../crates/ui/src/logic/chapters.rs"]
mod chapter_rules;
#[rustfmt::skip]
#[allow(dead_code)]
#[path="../../desktop/src/logic/busy.rs"]
mod busy_rules;
mod button;
mod catalog_search;
mod finder;
mod lifecycle;
mod notices;
#[rustfmt::skip]
#[path="../../desktop/src/logic/search_results.rs"]
mod search_rules;
#[rustfmt::skip]
#[allow(dead_code)]
#[path="../../desktop/src/logic/series_info.rs"]
mod series_info;
use mangapoint_desktop_core::wording;
#[rustfmt::skip]
#[path = "../../../crates/ui/src/logic/conversion.rs"]
mod conversion_rules;
mod crop;
mod delivery;
mod details;
mod devices;
mod dialogs;
mod dock;
mod engine;
mod export;
mod illustrations;
mod imports;
#[rustfmt::skip]
#[allow(dead_code, clippy::collapsible_if)]
#[path="../../desktop/src/logic/import_run.rs"]
mod import_rules;
mod planner;
mod preferences;
mod preview;
#[path = "../../../crates/ui/src/readers/profiles.rs"]
mod profiles;
#[rustfmt::skip]
#[path = "../../../crates/ui/src/logic/reader.rs"]
mod read_rules;
#[rustfmt::skip]
#[path = "../../desktop/src/logic/reading_progress.rs"]
mod reading_progress;
mod reader;
mod scene;
mod select;
mod series;
mod service;
mod setup;
mod shelf;
mod source_settings;
mod tasks;
mod transfers;
#[cfg(all(test, debug_assertions))]
mod ui_tests;
mod updates;
mod views;
mod workspace;
use async_channel::{Receiver, Sender};
use gpui::{prelude::*, *};
use gpui_component::{
    Root,
    input::{Input, InputEvent, InputState},
};
use library::{LibraryDb, OutputFormat};
use mangapoint_desktop_core::BootState;
use pipeline::{CancelFlag, ChapterRequest};
use service::{Command, Event, Request};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Search,
    Sources,
    Chapters,
    Planner,
    Library,
    Book,
    Reader,
    Export,
    Tasks,
    Settings,
}
use Page::*;
fn quantity(n: usize, name: &str) -> String {
    format!("{n} {name}{}", if n == 1 { "" } else { "s" })
}

struct Point {
    updates: updates::State,
    preferences: preferences::Panel,
    setup: setup::Setup,
    close_prompt: Option<lifecycle::ClosePrompt>,
    review: imports::Review,
    page_focus: FocusHandle,
    focus_page: bool,
    motion: dock::Motion,
    dock_focus: [FocusHandle; 5],
    ui: workspace::Ui,
    drag: Option<crop::Drag>,
    editor: Option<devices::Editor>,
    pending: Option<devices::Leave>,
    preset_name: Entity<InputState>,
    presets: library::PresetsDb,
    installed: bool,
    boot: BootState,
    filter: Entity<InputState>,
    device_query: Entity<InputState>,
    shelf: shelf::Shelf,
    library_width: f32,
    queue: queue::DownloadQueue,
    speeds: library::SpeedDb,
    download_saved: std::collections::HashSet<String>,
    delivery: delivery::Delivery,
    tasks_view: tasks::TasksView,
    limits: [Entity<InputState>; 2],
    download_prompt: Option<preferences::DownloadPrompt>,
    planner: planner::DownloadPlan,
    downloading: bool,
    pending_deletions: Vec<Command>,
    range: Entity<InputState>,
    wifi: Entity<InputState>,
    sprite_timer: Option<(Instant, Task<()>)>,
    frames: Option<Vec<Instant>>,
    page: Page,
    started: Instant,
    query: Entity<InputState>,
    tx: Sender<Request>,
    busy: bool,
    cancellable: bool,
    flag: CancelFlag,
    status: String,
    notices: notices::Notices,
    db: LibraryDb,
    settings: library::Settings,
    covers: std::collections::HashMap<String, Option<Arc<Image>>>,
    finder: finder::Finder,
    manager: source_settings::Manager,
    chapter_sources: Vec<library::SavedSource>,
    offers: Vec<sources::Offer>,
    title: String,
    chapters: Vec<ChapterRequest>,
    picked: BTreeSet<usize>,
    edits: service::Edits,
    book: String,
    chapter: String,
    pages: Vec<PathBuf>,
    index: usize,
    strip: reader::Strip,
    series: series::Table,
    plan: export::Plan,
    exports: library::ExportsDb,
    every_n: Entity<InputState>,
    export_range: Entity<InputState>,
    preview: Option<Arc<Image>>,
    crop: library::CropRect,

    export_keys: BTreeSet<String>,
}
impl Point {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        tx: Sender<Request>,
        rx: Receiver<Event>,
        settings: library::Settings,
    ) -> Self {
        let range = cx.new(|cx| InputState::new(window, cx).placeholder("Range: 1-20, 25, 30-"));
        cx.subscribe(&range, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                s.select_range(cx);
                cx.notify()
            }
        })
        .detach();
        let export_range =
            cx.new(|cx| InputState::new(window, cx).placeholder("Range: 1-20, 25, 30-"));
        cx.subscribe(&export_range, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                s.apply_export_range(cx);
                cx.notify();
            }
        })
        .detach();
        let every_n = cx.new(|cx| InputState::new(window, cx).default_value("10"));
        cx.subscribe(&every_n, |s, _, event: &InputEvent, cx| {
            if s.page == Export && matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let preset_name = cx.new(|cx| InputState::new(window, cx).placeholder("New preset name"));
        cx.subscribe(&preset_name, |s, field, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                s.rename_preset(field.read(cx).value().as_ref());
                cx.notify();
            }
        })
        .detach();
        let device_query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search readers, or type a name")
                .validate(|s, _| s.encode_utf16().count() <= 40)
        });
        cx.subscribe(&device_query, |s, field, e: &InputEvent, cx| {
            match e {
                InputEvent::Focus => s.setup.picker_focused = true,
                InputEvent::Blur => {
                    s.setup.picker_focused = false;
                    if field.read(cx).value().trim().is_empty() {
                        s.ui.add_device = false;
                    }
                }
                InputEvent::Change => {
                    s.setup.picker_focused =
                        s.setup.picker_focused || !field.read(cx).value().is_empty();
                    s.setup.highlight = 0;
                    s.setup.list.scroll_to_item(0);
                }
                _ => return,
            }
            cx.notify();
        })
        .detach();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter your library"));
        cx.subscribe(&filter, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.shelf.refilter();
                cx.notify()
            }
        })
        .detach();
        let wifi = cx.new(|cx| InputState::new(window, cx).placeholder("http://192.168.3.3"));
        Self::handle_window_close(window, cx);
        cx.on_app_quit(|s, _| {
            s.prepare_close();
            std::future::ready(())
        })
        .detach();
        cx.on_release(|s, cx| {
            s.prepare_close();
            s.strip.release(cx);
        })
        .detach();
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Type a Manga, Manhua, or Manwha here...")
        });
        cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Focus | InputEvent::Blur)
                || matches!(event, InputEvent::Change) && this.finder.engage()
            {
                cx.notify();
            }
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.search(cx);
                cx.notify();
            }
        })
        .detach();
        Self::schedule_update_check(cx);
        #[cfg(all(debug_assertions, not(test)))]
        Self::watch_imports(cx);
        cx.spawn(async move |this, cx| {
            while let Ok(e) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        s.handle(e, cx);
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        #[cfg(all(debug_assertions, not(test)))]
        if std::env::var_os("MANGAPOINT_NATIVE_SMOKE").is_some()
            && std::env::var_os("MANGAPOINT_HOME").is_some()
        {
            cx.spawn(async move |view, cx| {
                for page in [
                    Search, Library, Book, Reader, Export, Settings, Sources, Tasks, Chapters,
                ] {
                    let _ = view.update(cx, |s, cx| {
                        if page == Library
                            && let Some(sample) = std::env::var_os("MANGAPOINT_SMOKE_BOOK")
                        {
                            s.scan_import(vec![sample.into()]);
                        }
                        if let Some(b) = s.db.series.first().cloned() {
                            if page == Book {
                                s.select(b.id.clone())
                            }
                            if page == Reader {
                                s.send(Command::Read(b.id, b.chapters[0].key.clone()), "Opening…");
                                return;
                            }
                        }
                        if matches!(page, Library | Tasks | Settings | Export) {
                            s.pick(page);
                        } else {
                            s.go(page);
                        }
                        cx.notify();
                    });
                    if page == Library && std::env::var_os("MANGAPOINT_SMOKE_BOOK").is_some() {
                        for _ in 0..100 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(40))
                                .await;
                            if view
                                .update(cx, |s, cx| {
                                    if !s.busy && s.review.ready() {
                                        s.commit_review(cx);
                                        cx.notify();
                                    }
                                    if !s.busy && s.review.finished() {
                                        s.close_import();
                                        cx.notify();
                                        return true;
                                    }
                                    false
                                })
                                .unwrap_or(true)
                            {
                                break;
                            }
                        }
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(if page == Search {
                            2600
                        } else {
                            1600
                        }))
                        .await;
                    let capture = std::env::var_os("MANGAPOINT_SMOKE_CAPTURE").is_some();
                    let _ = view.update(cx, |s, _| {
                        if capture {
                            assert_eq!(s.page, page, "{}", s.status);
                            match page {
                                Library => assert!(!s.db.series.is_empty(), "Import failed"),
                                Reader => assert!(!s.pages.is_empty(), "No reader pages"),
                                Export => assert!(s.preview.is_some(), "No export preview"),
                                _ => {}
                            }
                        }
                        eprintln!("Smoke {:?} {}", s.page, s.status);
                    });
                    if capture {
                        // Let the external test harness capture this frame before navigating.
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(500))
                            .await;
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        Self {
            updates: Default::default(),
            preferences: Default::default(),
            setup: setup::Setup::new(settings.setup_step),
            review: Default::default(),
            page_focus: cx.focus_handle(),
            focus_page: true,
            motion: Default::default(),
            dock_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            drag: None,
            ui: workspace::Ui::new(),
            editor: None,
            pending: None,
            preset_name,
            presets: Default::default(),
            close_prompt: None,
            installed: false,
            boot: BootState::Starting {
                message: "Preparing…".into(),
                percent: None,
            },
            device_query,
            filter,
            shelf: Default::default(),
            library_width: 900.,
            range,
            queue: Default::default(),
            speeds: Default::default(),
            download_saved: Default::default(),
            tasks_view: Default::default(),
            limits: preferences::limit_inputs(&settings, window, cx),
            download_prompt: None,
            planner: Default::default(),
            downloading: false,
            pending_deletions: Vec::new(),
            delivery: Default::default(),
            wifi,
            sprite_timer: None,
            frames: std::env::var_os("MANGAPOINT_FRAME_LOG").map(|_| Vec::new()),
            page: Search,
            started: Instant::now(),
            query,
            tx,
            busy: false,
            cancellable: false,
            flag: CancelFlag::new(),
            status: String::new(),
            notices: notices::Notices::new(cx),
            db: Default::default(),
            settings,
            covers: Default::default(),
            finder: finder::Finder::new(window, cx),
            manager: source_settings::Manager::new(window, cx),
            chapter_sources: vec![],
            offers: vec![],
            title: String::new(),
            chapters: vec![],
            picked: BTreeSet::new(),
            edits: Default::default(),
            book: String::new(),
            chapter: String::new(),
            pages: vec![],
            index: 0,
            strip: reader::Strip::new(window, cx),
            series: series::Table::new(window, cx),
            plan: Default::default(),
            exports: Default::default(),
            export_range,
            every_n,
            preview: None,
            crop: Default::default(),

            export_keys: BTreeSet::new(),
        }
    }
    fn handle(&mut self, e: Event, cx: &mut Context<Self>) {
        match e {
            Event::Update(msg) => self.update_message(msg, cx),
            Event::CatalogPort(port) => self.updates.port = Some(port),
            Event::Scanned(scan) => self.review.receive(scan),
            Event::ImportProgress(n) => {
                if self.review.writing() {
                    self.review.done = n
                }
            }
            Event::ImportReport(report) => {
                if self.review.writing() {
                    self.review.reports.push(report)
                }
            }
            Event::Cover(url, bytes) => {
                if let Some(slot) = self.covers.get_mut(&url) {
                    let fmt = if bytes.starts_with(b"\x89PNG") {
                        ImageFormat::Png
                    } else if bytes.starts_with(b"RIFF") {
                        ImageFormat::Webp
                    } else if bytes.starts_with(b"GIF") {
                        ImageFormat::Gif
                    } else {
                        ImageFormat::Jpeg
                    };
                    *slot = Some(Arc::new(Image::from_bytes(fmt, bytes)));
                }
            }
            Event::InvalidateCover(path) => ImageSource::from(path).remove_asset(cx),
            Event::DetailsSaved(id) => self.finish_details(&id, cx),
            Event::LibraryFolder(path) => cx.open_with_system(&path),
            Event::LoadingDetails(id, loading) => {
                if loading {
                    self.shelf.loading.insert(id);
                } else {
                    self.shelf.loading.remove(&id);
                }
            }
            Event::Supplement(entry) => {
                // Only a live text filter depends on author or genre changes.
                if entry.apply(&mut self.db) && !self.filter.read(cx).value().trim().is_empty() {
                    self.shelf.refilter();
                }
            }
            Event::Library(db) => {
                self.shelf.invalidate();
                if let Some((_, id)) = &self.series.workspace
                    && self.db.find(id).is_some()
                    && db.find(id).is_none()
                {
                    self.series.workspace = None;
                    self.series.generation += 1;
                    if matches!(self.page, Book | Chapters) {
                        self.go(Library);
                    }
                }
                let old = std::mem::replace(&mut self.db, db);
                if self.page == Reader {
                    self.reader_library_changed(&old, cx);
                }
                self.refresh_saved_chapters();
                self.planner.refresh(&self.db, &self.queue);
                self.reconcile_plan(&old);
                if self.picking_series() {
                    self.refresh_picker();
                }
            }
            Event::Exports(db) => {
                self.exports = db;
                self.tasks_view.invalidate();
                self.ui.exported = self.exports.exported_keys(&self.book);
                self.shelf.invalidate()
            }
            Event::Queue(q) => {
                self.queue = q;
                self.planner.refresh(&self.db, &self.queue);
            }
            Event::Layout(layout) => self.restore_layout(layout),
            Event::Speeds(speeds) => self.speeds = speeds,
            Event::Warning(msg) => self.warn(msg),
            Event::Success(msg) => self.success(msg),
            Event::DownloadProgress(event) => {
                if let Some(batch) = self
                    .queue
                    .batches
                    .iter_mut()
                    .find(|b| b.status == queue::BatchStatus::Running)
                {
                    transfers::update_progress(&mut batch.progress, &event);
                    if let pipeline::JobEvent::ChapterSkipped {
                        chapter_index,
                        name,
                        reason,
                    } = &event
                        && let Some(key) = batch.plan.get(*chapter_index)
                    {
                        batch.failed.push(key.clone());
                        batch.skipped.push(format!("{name} · {reason}"));
                    }
                }
            }
            Event::ExportPlan(plan) => self.delivery.plan = *plan,
            Event::ExportStarted(id, title, total) => {
                self.delivery.current = Some((id, title));
                self.delivery.progress = logic::JobProgress {
                    chapter_total: total,
                    ..Default::default()
                };
                self.delivery.error = None;
            }
            Event::ExportProgress(event) => {
                transfers::update_progress(&mut self.delivery.progress, &event)
            }
            Event::DriveChanged(mount, was, now) => {
                self.delivery.flag = None;
                self.delivery.changed = Some((mount, was, now));
            }
            Event::ExportFinished(result) => self.finish_export(result),
            Event::SavedChapter(key) => {
                self.download_saved.insert(key);
            }
            Event::Installed(installed) => {
                self.installed = installed;
                self.boot = if installed {
                    BootState::Starting {
                        message: "Preparing…".into(),
                        percent: None,
                    }
                } else {
                    BootState::NeedsEngine
                };
            }
            Event::Boot(phase) => {
                if !matches!(phase, BootState::Ready) {
                    self.updates.port = None;
                    self.manager.ready = false;
                    self.manager.failure = None;
                }
                self.boot = phase;
                if self.boot == BootState::Ready {
                    self.installed = true;
                    self.load_saved_information();
                    if self.setup.step == library::SetupStep::Sources && !self.busy {
                        self.send(Command::Sources(None), "Loading sources…");
                    } else {
                        self.refresh_search_sources();
                    }
                    if !self.setup.active() {
                        self.start_next();
                    }
                }
            }
            Event::Presets(presets) => self.presets = presets,
            Event::SourceList(items) => {
                self.manager.installed = items;
                self.manager.ready = true;
                self.manager.failure = None;
            }
            Event::Store(ext) => self.manager.receive(ext, cx),
            Event::DiscoveryFailed(err) => self.manager.failure = Some(err),
            Event::ExtensionError(err) => self.problem(err),
            Event::RefreshSources => self.refresh_search_sources(),
            Event::Tested(id, test) => {
                self.manager.testing.remove(&id);
                if let Some(item) = self
                    .manager
                    .installed
                    .iter()
                    .find(|row| row.source.id == id)
                {
                    self.finder.health.record_test(&id, &item.source.name, test);
                    self.finder.reorder();
                }
            }
            Event::TestsStopped => self.manager.testing.clear(),
            Event::Offers(items) => {
                self.installed = true;
                self.offers = items;
                self.refresh_search_sources();
            }
            Event::InstalledSources(sources, health) => {
                self.finder.sources = sources;
                self.finder.health = health;
                self.finder.reorder();
            }
            Event::Search(generation, update) => self.update_search(generation, update, cx),
            Event::PlanChapters(generation, id, result) => {
                self.plan_listing(generation, &id, result)
            }
            Event::Chapters(generation, result) => {
                if self.series.generation == generation {
                    self.series.loading = false;
                    let listing = match result {
                        Ok(loaded) => loaded,
                        Err(e) => {
                            self.series.warning = format!("{e:#}");
                            return;
                        }
                    };
                    self.series.warning = if listing.unreachable > 0 {
                        format!(
                            "{} did not answer.",
                            quantity(listing.unreachable, "source")
                        )
                    } else {
                        String::new()
                    };
                    if self.chapter_sources.is_empty() {
                        self.chapter_sources = listing.sources;
                    }
                    let chapters = listing.requests;
                    let merged = listing.merged;
                    let selected = self
                        .picked
                        .iter()
                        .filter_map(|i| self.chapters.get(*i)?.key.as_ref())
                        .collect::<BTreeSet<_>>();
                    self.picked = chapters
                        .iter()
                        .enumerate()
                        .filter(|(_, ch)| ch.key.as_ref().is_some_and(|k| selected.contains(k)))
                        .map(|(i, _)| i)
                        .collect();
                    self.chapters = chapters;
                    self.series.merged = merged;
                    self.sort_chapters(cx);
                }
            }
            Event::TitleInfo(generation, info, cover) => {
                if self.series.generation == generation {
                    self.series.info = Some(*info);
                    self.series.cover =
                        cover.map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)));
                }
            }
            Event::Pages(request, pages, edges) => self.receive_pages(request, pages, edges, cx),
            Event::Status(msg) => self.status = msg,
            Event::Finished(result) => {
                self.busy = false;
                self.cancellable = false;
                if let Some(message) = self.review.finish(&result) {
                    self.success(message);
                }
                if self.downloading {
                    self.downloading = false;
                    self.finish_download(result);
                    for removal in std::mem::take(&mut self.pending_deletions) {
                        self.send(removal, "Deleting…");
                    }
                    self.start_next();
                    return;
                }
                if self.setup.active() || self.review.active() {
                    self.status = result.unwrap_or_else(|e| format!("{e:#}"));
                } else {
                    self.completed(result);
                }
            }
        }
    }
    fn go(&mut self, page: Page) {
        if page != self.page && self.guard_editor(devices::Leave::Page(page)) {
            return;
        }
        if self.page == Export && page != Export {
            self.end_resize();
            self.stop_drive_scan();
            self.close_preset_prompt();
            self.park_export();
            self.drag = None;
            self.release_preview();
        }
        let same_settings =
            matches!(self.page, Settings | Sources) && matches!(page, Settings | Sources);
        if page != Sources && (page != Settings || self.ui.section != 1) {
            self.manager.close();
            self.setup.browser_prompt = None;
        }
        if page != Search {
            self.finder.dismiss();
        }
        if self.page != page {
            if self.page == Planner {
                self.planner.close();
            }
            self.download_prompt = None;
            self.series.dismiss();
            self.tasks_view.leave();
            self.shelf.reset();
        }
        let origin = self.series.origin;
        self.motion
            .change(dock::owner(self.page, origin), dock::owner(page, origin));
        if matches!(self.page, Book | Chapters) && page == origin {
            self.series.workspace = None;
            self.series.generation += 1;
        }
        self.focus_page |= self.page != page;
        if page == Reader && self.page != Reader {
            self.strip.back = self.page;
        }
        if self.page == Reader && page != Reader {
            self.flush_reader();
            self.strip.close();
        }
        if page == Export && self.page != Export {
            self.open_plan();
        }
        // Export and Reader have their own active book. Restore the open table
        // only after their edits and reading position have been saved.
        if matches!(page, Book | Chapters)
            && let Some((_, id)) = &self.series.workspace
        {
            self.book.clone_from(id);
            self.refresh_saved_chapters();
        }
        self.page = page;
        self.load_saved_information();
        self.ui.reader_options = false;
        self.ui.reader_chapters = false;
        self.ui.hidden = false;

        if !same_settings {
            self.preferences.reset();
            self.started = Instant::now();
        }
        if !self.busy {
            self.status.clear();
        }
    }
    fn start_engine(&mut self) {
        self.boot = BootState::Starting {
            message: "Preparing…".into(),
            percent: None,
        };
        if self
            .tx
            .try_send((Command::StartEngine, CancelFlag::new()))
            .is_err()
        {
            self.boot = BootState::Failed(
                "Could not reach the catalog service. Please restart MangaPoint.".into(),
            );
        }
    }
    fn send(&mut self, job: Command, msg: &str) {
        let removing = match &job {
            Command::Delete(ids, _) => Some(ids.as_slice()),
            Command::DeleteChapters(id, _) => Some(std::slice::from_ref(id)),
            _ => None,
        };
        if let Some(ids) = removing {
            let writing = self
                .queue
                .running()
                .is_some_and(|b| ids.contains(&b.series_id));
            if ids.iter().any(|id| self.queue.series_has_work(id)) {
                for id in ids {
                    self.queue.cancel_series(id);
                }
                self.save_queue();
            }
            if writing {
                self.status = "Stopping the download…".into();
                self.pending_deletions.push(job);
            } else {
                if self.tx.try_send((job, CancelFlag::new())).is_ok() {
                    self.status = msg.into();
                } else {
                    self.problem("Service unavailable");
                }
            }
            return;
        }
        if matches!(
            job,
            Command::DeleteExportedFiles(..)
                | Command::ForgetFile(..)
                | Command::OpenSeriesFolder(..)
        ) {
            if self.tx.try_send((job, CancelFlag::new())).is_err() {
                self.problem("Service unavailable");
            }
            return;
        }
        if let Command::Read(id, key) = job {
            self.begin_reading(id, key);
            return;
        }
        if self.busy {
            return;
        }
        self.cancellable = matches!(job, Command::Scan(..) | Command::Import(..));
        self.flag = CancelFlag::new();
        self.busy = self.tx.try_send((job, self.flag.clone())).is_ok();
        if self.busy {
            self.status = msg.into();
        } else {
            self.problem("Service unavailable");
        }
    }
    fn save(&mut self) {
        self.reset_preview();
        self.save_settings();
    }
    fn save_settings(&self) {
        let _ = self.tx.try_send((
            Command::Settings(Box::new(self.settings.clone())),
            CancelFlag::new(),
        ));
    }
    fn select(&mut self, id: String) {
        self.book = id;
        if let Some(book) = self.db.find(&self.book) {
            if !book.is_imported() && self.installed {
                self.library_chapters(&self.book.clone());
            } else {
                self.start_series(book.title.clone(), book.sources.clone(), Book)
            }
        }
    }
    fn file_dialog(&mut self, folder: bool, mount: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let reader = self.settings.device.clone();
        let dest = if mount {
            self.settings.reader_setup().reader_dir
        } else {
            None
        };
        cx.spawn(async move |this, cx| {
            let mut picker = rfd::AsyncFileDialog::new();
            if let Some(path) = dest {
                picker = picker.set_directory(path)
            }
            let paths: Vec<_> = if folder {
                picker
                    .pick_folder()
                    .await
                    .into_iter()
                    .map(|p| p.path().to_owned())
                    .collect()
            } else {
                picker
                    .pick_files()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.path().to_owned())
                    .collect()
            };
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if let Some(dest) = paths.first() {
                    if mount {
                        if s.settings.device == reader {
                            s.set_mount(dest.clone());
                        } else {
                            s.warn("The selected reader changed. Choose its drive again.");
                        }
                    } else {
                        s.scan_import(paths)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
fn init_ui(cx: &mut App) {
    gpui_component::init(cx);
    // Match the Linux reference at 1x. LCD subpixel rendering introduces
    // visible colour edges in the small white pixel-font headings.
    #[cfg(target_os = "linux")]
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
    let theme = gpui_component::Theme::global_mut(cx);
    theme.font_family = "Inter".into();
    theme.colors.background = rgb(scene::SUB).into();
    theme.colors.foreground = rgb(scene::LIGHT).into();
    theme.colors.muted_foreground = rgb(0x63534a).into();
    theme.colors.caret = rgb(scene::LIGHT).into();
    theme.colors.input = rgb(scene::THIRD).into();
    theme.colors.ring = rgb(scene::INK).into();
    scene::load_fonts(cx);
}
fn main() {
    // The Linux WGPU backend otherwise adds weight to grayscale text.
    // Use neutral coverage and respect explicit renderer preferences.
    #[cfg(target_os = "linux")]
    for (key, value) in [
        ("GPUI_FONTS_GAMMA", "1.0"),
        ("GPUI_FONTS_GRAYSCALE_ENHANCED_CONTRAST", "0"),
    ] {
        if std::env::var_os(key).is_none() {
            // SAFETY: first operation in main, before GPUI, logging, signal
            // handlers or worker threads can access the process environment.
            unsafe { std::env::set_var(key, value) }
        }
    }
    // Take ownership before opening a window or reading any mutable state.
    let _instance = match mangapoint_desktop_core::acquire_instance_lock(service::paths().root()) {
        Ok(lock) => lock,
        Err(error) => {
            eprintln!("MangaPoint: {error}");
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("MangaPoint")
                .set_description(error.to_string())
                .show();
            return;
        }
    };
    let paths = service::paths();
    mangapoint_desktop_core::init_logging(&paths);
    tracing::info!(
        "MangaPoint {} starting; data folder: {}",
        env!("CARGO_PKG_VERSION"),
        paths.root.display()
    );
    let settings = setup::load_settings(&paths);
    let worker_settings = settings.clone();
    let (interrupt, signal) = async_channel::bounded(1);
    if let Err(e) = ctrlc::set_handler(move || {
        let _ = interrupt.try_send(());
    }) {
        tracing::warn!("Could not handle shutdown signals: {e}");
    }
    let (tx, rx) = async_channel::unbounded();
    let (events, updates) = async_channel::unbounded();
    let worker_tx = tx.downgrade();
    let worker = std::thread::spawn(move || {
        if let Err(e) = service::run(rx, events.clone(), worker_tx, paths, worker_settings) {
            tracing::error!("Could not start service: {e:#}");
            let _ = events.try_send(Event::Boot(BootState::Failed(format!("{e:#}"))));
        }
    });
    let quit = tx.clone();
    gpui_platform::application().run(move |cx| {
        init_ui(cx);
        cx.spawn(async move |cx| {
            if signal.recv().await.is_ok() {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1480.), px(940.)),
                    cx,
                ))),
                low_power_frame_interval: None,
                titlebar: Some(TitlebarOptions {
                    title: Some("MangaPoint".into()),
                    ..Default::default()
                }),
                app_id: Some("org.mangapoint.native".into()),
                window_min_size: Some(size(px(680.), px(500.))),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| Point::new(window, cx, tx, updates, settings));
                cx.new(|cx| Root::new(view, window, cx))
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opening.await {
                eprintln!("Could not open MangaPoint {e:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    let _ = quit.try_send((Command::Quit, CancelFlag::new()));
    if worker.join().is_err() {
        tracing::error!("Background worker did not stop cleanly");
    }
}

// These modules are the desktop app's data and scheduling rules. They carry
// no renderer dependencies. Keep the same queue.json in either application.
#[rustfmt::skip]
#[allow(dead_code)]
#[path="../../desktop/src/logic/progress.rs"]
mod logic;
#[rustfmt::skip]
#[allow(dead_code,clippy::collapsible_if)]
#[path="../../desktop/src/queue/mod.rs"]
mod queue;
