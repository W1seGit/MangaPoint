#[rustfmt::skip]
#[allow(dead_code)]
#[path = "../../../crates/ui/src/logic/chapters.rs"]
mod chapter_rules;
mod crop;
mod dock;
mod illustrations;
mod preferences;
#[path = "../../../crates/ui/src/readers/profiles.rs"]
mod profiles;
mod reader;
mod scene;
mod service;
mod setup;
#[cfg(all(test, debug_assertions))]
mod ui_tests;
mod views;
mod workspace;
use async_channel::{Receiver, Sender};
use gpui::{prelude::*, *};
use gpui_component::{
    Root,
    input::{Input, InputEvent, InputState},
};
use library::{LibraryDb, OutputFormat};
use pipeline::{CancelFlag, ChapterRequest};
use service::{Command, Event, Request};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Search,
    Sources,
    Chapters,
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
    setup: setup::Setup,
    reader_focus: FocusHandle,
    focus_reader_on_entry: bool,
    motion: dock::Motion,
    ui: workspace::Ui,
    source: Option<(Arc<Image>, f32)>,
    drag: Option<(usize, f32, f32)>,
    custom: [Entity<InputState>; 3],
    preset_name: Entity<InputState>,
    presets: library::PresetsDb,
    installed: bool,
    filter: Entity<InputState>,
    device_query: Entity<InputState>,
    shelf: u8,
    alphabetical: bool,
    library_width: f32,
    queue: service::Queue,
    downloading: bool,
    range: Entity<InputState>,
    wifi: Entity<InputState>,
    frames: Option<Vec<Instant>>,
    page: Page,
    started: Instant,
    query: Entity<InputState>,
    tx: Sender<Request>,
    busy: bool,
    cancellable: bool,
    flag: CancelFlag,
    status: String,
    history: Vec<String>,
    db: LibraryDb,
    settings: library::Settings,
    covers: std::collections::HashMap<String, Option<Arc<Image>>>,
    hits: service::Hits,
    offers: Vec<sources::Offer>,
    title: String,
    chapters: Vec<ChapterRequest>,
    picked: BTreeSet<usize>,
    book: String,
    chapter: String,
    pages: Vec<PathBuf>,
    index: usize,
    zoom: f32,
    rtl: bool,
    confirm: bool,
    separate: bool,
    preview: Option<Arc<Image>>,
    crop: library::CropRect,
    sort: bool,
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
        let range =
            cx.new(|cx| InputState::new(window, cx).placeholder("Chapters e.g. 1-12, 15, 20-"));
        let custom = ["Reader name", "Width in px", "Height in px"]
            .map(|hint| cx.new(|cx| InputState::new(window, cx).placeholder(hint)));
        let preset_name = cx.new(|cx| InputState::new(window, cx).placeholder("New preset name"));
        let device_query = cx.new(|cx| InputState::new(window, cx).placeholder("Find a reader"));
        cx.subscribe(&device_query, |s, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                s.setup.highlight = 0;
                s.setup.list.scroll_to_item(0);
                cx.notify()
            }
        })
        .detach();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter your library"));
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        let wifi = cx.new(|cx| InputState::new(window, cx).placeholder("Reader WebDAV URL"));
        cx.on_release(|s, _| {
            s.flag.cancel();
            s.flag.resume()
        })
        .detach();
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Type a Manga, Manhua, or Manwha here...")
        });
        cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.search(cx);
                cx.notify();
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(e) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        s.handle(e);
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
                            s.send(Command::Import(vec![sample.into()]), "Importing…");
                        }
                        if let Some(b) = s.db.series.first().cloned() {
                            if page == Book {
                                s.select(b.id.clone())
                            }
                            if page == Reader {
                                s.send(
                                    Command::Read(b.id, b.chapters[0].key.clone(), 0),
                                    "Opening…",
                                );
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
        // The original pixel-art clouds change position only on 750 ms / 1 s boundaries.
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(delay) = this.update(cx, |s, cx| {
                    if s.setup.active() && s.settings.animations == library::Animations::Clean {
                        let ms = s.started.elapsed().as_millis() as u64;
                        cx.notify();
                        return s.setup.next_frame(ms);
                    }
                    if s.page == Library
                        && s.db.series.is_empty()
                        && s.settings.animations == library::Animations::Clean
                    {
                        cx.notify();
                        return 3000 - s.started.elapsed().as_millis() as u64 % 3000;
                    }
                    if s.page != Search
                        || !s.hits.is_empty()
                        || s.settings.animations != library::Animations::Clean
                    {
                        return 1000;
                    }
                    let ms = s.started.elapsed().as_millis() as u64;
                    if ms < 3000 {
                        return 3000 - ms;
                    }
                    cx.notify();
                    let drift = ms - 3000;
                    (750 - drift % 750).min(1000 - drift % 1000)
                }) else {
                    break;
                };
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(delay))
                    .await;
            }
        })
        .detach();
        Self {
            setup: setup::Setup::new(settings.setup_step),
            reader_focus: cx.focus_handle(),
            focus_reader_on_entry: false,
            motion: Default::default(),
            source: None,
            drag: None,
            ui: Default::default(),
            custom,
            preset_name,
            presets: Default::default(),
            installed: false,
            device_query,
            filter,
            shelf: 0,
            alphabetical: false,
            library_width: 900.,
            range,
            queue: vec![],
            downloading: false,
            wifi,
            frames: std::env::var_os("MANGAPOINT_FRAME_LOG").map(|_| Vec::new()),
            page: Search,
            started: Instant::now(),
            query,
            tx,
            busy: false,
            cancellable: false,
            flag: CancelFlag::new(),
            status: String::new(),
            history: vec![],
            db: Default::default(),
            settings,
            covers: Default::default(),
            hits: vec![],
            offers: vec![],
            title: String::new(),
            chapters: vec![],
            picked: BTreeSet::new(),
            book: String::new(),
            chapter: String::new(),
            pages: vec![],
            index: 0,
            zoom: 1.,
            rtl: false,
            confirm: false,
            separate: false,
            preview: None,
            crop: Default::default(),
            sort: false,
            export_keys: BTreeSet::new(),
        }
    }
    fn handle(&mut self, e: Event) {
        match e {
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
            Event::Library(db) => self.db = db,
            Event::Queue(q) => self.queue = q,
            Event::Warning(msg) => self.status = msg,
            Event::SavedChapter => {
                if let Some((_, items)) = self.queue.first_mut()
                    && !items.is_empty()
                {
                    items.remove(0);
                }
                if self.queue.first().is_some_and(|b| b.1.is_empty()) {
                    self.queue.remove(0);
                }
                self.save_queue();
            }
            Event::Installed(ready) => {
                self.installed = ready;
                if ready && !self.busy && self.setup.step == library::SetupStep::Engine {
                    self.installed = false;
                    self.send(Command::StartEngine, "Starting Suwayomi…");
                } else if self.setup.step == library::SetupStep::Sources && !self.busy {
                    if ready {
                        self.send(Command::Sources(None), "Loading sources…");
                    } else {
                        self.setup.step = library::SetupStep::Engine;
                    }
                }
            }
            Event::EngineProgress(percent) => self.setup.percent = percent,
            Event::Presets(presets) => self.presets = presets,
            Event::Offers(items) => {
                self.installed = true;
                self.offers = items
            }
            Event::Results(mut hits) => {
                if self.sort {
                    hits.sort_by_cached_key(|h| h.title.to_lowercase())
                } else {
                    hits.sort_by_key(|h| std::cmp::Reverse(h.members.len()))
                }
                if self.page == Search && self.hits.is_empty() && !hits.is_empty() {
                    self.motion.results = Some(Instant::now());
                }
                self.hits = hits;
            }
            Event::Chapters(title, chapters) => {
                self.title = title;
                self.chapters = chapters;
                self.picked.clear();
                self.go(Chapters);
            }
            Event::Pages(id, key, pages, index) => {
                if self.book != id {
                    self.select(id);
                }
                self.chapter = key;
                self.index = index.min(pages.len() - 1);
                self.pages = pages;
                let prefs = self
                    .db
                    .reading_of(&self.book)
                    .map(|r| r.prefs)
                    .unwrap_or_default();
                self.zoom = (prefs.zoom.unwrap_or(100) as f32 / 100.).clamp(0.5, 4.);
                self.rtl = prefs.direction == Some(library::PageDirection::RightToLeft);
                self.go(Reader);
                self.remember();
            }
            Event::Status(msg) => self.status = msg,
            Event::Finished(result) => {
                self.busy = false;
                self.cancellable = false;
                let next = self.downloading && result.is_ok() && !self.flag.is_cancelled();
                self.downloading = false;
                if next && !self.queue.is_empty() {
                    self.start_next();
                    return;
                }
                self.status = result.unwrap_or_else(|e| format!("{e:#}"));
                if !self.status.is_empty() {
                    self.history.insert(0, self.status.clone());
                    self.history.truncate(60);
                }
            }
        }
    }
    fn add_reader(&mut self, cx: &App) {
        let [name, width, height] = self.custom.each_ref().map(|input| input.read(cx).value());
        let (Ok(w), Ok(h)) = (width.trim().parse(), height.trim().parse()) else {
            self.status = "Enter a width and height in pixels".into();
            return;
        };
        match device_profiles::DeviceProfile::custom(&self.settings.custom_devices, &name, w, h) {
            Ok(profile) => {
                self.settings
                    .reader_setups
                    .insert(profile.id.clone(), profiles::default_setup_for(&profile.id));
                self.settings.device = profile.id.clone();
                self.settings.custom_devices.push(profile);
                self.save();
                self.ui.add_device = false;
                self.status = "Reader added".into();
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    fn save_queue(&mut self) {
        let _ = self
            .tx
            .try_send((Command::SaveQueue(self.queue.clone()), CancelFlag::new()));
    }
    fn start_next(&mut self) {
        if !self.busy
            && let Some((title, requests)) = self.queue.first()
        {
            self.send(
                Command::Download(title.clone(), requests.iter().take(1).cloned().collect()),
                "Starting download…",
            );
            self.downloading = self.busy;
        }
    }
    fn go(&mut self, page: Page) {
        if self.page == Export && page != Export {
            self.drag = None;
            self.reset_preview();
        }
        let same_settings =
            matches!(self.page, Settings | Sources) && matches!(page, Settings | Sources);
        self.motion.change(self.page, page);
        self.focus_reader_on_entry = page == Reader && self.page != Reader;
        self.page = page;
        self.ui.reader_options = false;
        self.ui.reader_chapters = false;
        self.ui.hidden = false;
        self.confirm = false;
        if !same_settings {
            self.started = Instant::now();
        }
        if !self.busy {
            self.status.clear();
        }
    }
    fn send(&mut self, job: Command, msg: &str) {
        if self.busy {
            return;
        }
        self.cancellable = matches!(
            job,
            Command::Export(..) | Command::Import(..) | Command::Search(..)
        );
        self.flag = CancelFlag::new();
        self.busy = self.tx.try_send((job, self.flag.clone())).is_ok();
        self.status = if self.busy {
            msg.into()
        } else {
            "Service unavailable".into()
        };
    }
    fn save(&mut self) {
        self.reset_preview();
        let _ = self.tx.try_send((
            Command::Settings(Box::new(self.settings.clone())),
            CancelFlag::new(),
        ));
    }
    fn search(&mut self, cx: &App) {
        if self.busy {
            return;
        }
        let text = self.query.read(cx).value().trim().to_owned();
        self.hits.clear();
        self.covers.clear();
        self.go(Search);
        if !text.is_empty() {
            if !self.installed {
                self.go(Sources);
                self.status = "Set up a source before searching. Your query will be kept.".into();
                return;
            }
            self.send(Command::Search(text), "Searching…");
        }
    }
    fn select(&mut self, id: String) {
        self.book = id;
        self.ui.page = 0;
        self.reset_preview();
        self.export_keys.clear();
        if let Some(b) = self.db.find(&self.book) {
            self.export_keys
                .extend(b.chapters.iter().map(|c| c.key.clone()));
            self.crop = b.crops.series.unwrap_or_default();
        }
        self.go(Book);
    }
    fn remember(&mut self) {
        let (page, len) = (self.index, self.pages.len());
        let prefs = self.reader_prefs();
        self.db.with_reading(&self.book, |p| {
            p.prefs = prefs;
            p.record(&self.chapter, page, 0., len, service::now())
        });
        let _ = self.tx.try_send((
            Command::Bookmark(
                self.book.clone(),
                self.chapter.clone(),
                page,
                len,
                self.reader_prefs(),
            ),
            CancelFlag::new(),
        ));
    }
    fn turn(&mut self, delta: isize) {
        let next = self.index as isize + delta;
        if (0..self.pages.len() as isize).contains(&next) {
            self.index = next as usize;
            self.remember();
        } else if let Some(book) = self.db.find(&self.book)
            && let Some(i) = book.chapters.iter().position(|c| c.key == self.chapter)
            && let Some(ch) = book.chapters.get((i as isize + delta) as usize)
        {
            self.send(
                Command::Read(
                    self.book.clone(),
                    ch.key.clone(),
                    if delta < 0 { usize::MAX } else { 0 },
                ),
                "Opening…",
            );
        }
    }
    fn send_wifi(&mut self, cx: &App) {
        let url = self.wifi.read(cx).value().trim().to_owned();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.status = "Enter the reader URL including http:// or https://".into();
            return;
        }
        let Some(mut book) = self.db.find(&self.book).cloned() else {
            return;
        };
        book.chapters.retain(|c| self.export_keys.contains(&c.key));
        if book.chapters.is_empty() {
            self.status = "Choose chapters to export".into();
            return;
        }
        book.settings = self.settings.conversion.clone();
        book.crops.series = Some(self.crop);
        let target = pipeline::ExportTarget::WebDav {
            base_url: url,
            folder: self.settings.export.device_folder.clone(),
        };
        self.go(Tasks);
        self.send(
            Command::Export(Box::new(book), target, self.separate),
            "Exporting over Wi-Fi…",
        );
    }
    fn file_dialog(&mut self, folder: bool, export: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let job = if export {
            let Some(mut book) = self.db.find(&self.book).cloned() else {
                return;
            };
            book.chapters.retain(|c| self.export_keys.contains(&c.key));
            if book.chapters.is_empty() {
                self.status = "Choose chapters to export".into();
                return;
            }
            book.settings = self.settings.conversion.clone();
            book.crops.series = Some(self.crop);
            Some((book, self.separate))
        } else {
            None
        };
        self.busy = true;
        let dest = self.settings.export.output_dir.clone().filter(|_| export);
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
                    if let Some((book, separate)) = job {
                        s.go(Tasks);
                        s.send(
                            Command::Export(
                                Box::new(book),
                                pipeline::ExportTarget::Folder { path: dest.clone() },
                                separate,
                            ),
                            "Exporting…",
                        )
                    } else {
                        s.send(Command::Import(paths), "Scanning files…")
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
    gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
    let theme = gpui_component::Theme::global_mut(cx);
    theme.font_family = "Inter".into();
    theme.colors.background = rgb(scene::SUB).into();
    theme.colors.foreground = rgb(scene::LIGHT).into();
    theme.colors.muted_foreground = rgb(scene::INK).into();
    theme.colors.caret = rgb(scene::LIGHT).into();
    theme.colors.input = rgb(scene::THIRD).into();
    theme.colors.ring = rgb(scene::INK).into();
    scene::load_fonts(cx);
}
fn main() {
    let (tx, rx) = async_channel::unbounded();
    let (events, updates) = async_channel::unbounded();
    let worker = std::thread::spawn(move || {
        if let Err(e) = service::run(rx, events.clone()) {
            let _ = events.try_send(Event::Finished(Err(e)));
        }
    });
    let quit = tx.clone();
    gpui_platform::application().run(move |cx| {
        init_ui(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let opening = cx.open_window(
            WindowOptions {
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
                let settings = setup::load_settings(&service::paths());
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
    let _ = worker.join();
}
