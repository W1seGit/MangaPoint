//! Import stays in memory until the review is accepted. Only the worker opens
//! books, decodes pictures or changes files in the library.
use super::{illustrations::icon, scene::*, *};
use crate::dialogs::{Tone, modal_actions, modal_button, modal_title};
use gpui_component::scroll::Scrollbar;
use pipeline::import::{self, ImportBook, Placement};
use std::{cell::Cell, collections::HashMap, rc::Rc};

const MUTED: u32 = 0x817f7f;
const WARN: u32 = 0xe3b341;

#[derive(Default)]
pub struct Report {
    pub id: String,
    pub title: String,
    pub chapters: usize,
    pub pages: usize,
    pub skipped: usize,
    pub already: usize,
}

pub struct Reviewed {
    pub book: ImportBook,
    pub chose_cover: bool,
}

#[derive(Default, PartialEq)]
enum Stage {
    #[default]
    Closed,
    Scanning,
    Editing,
    Writing,
    Finished,
}

#[derive(Default)]
pub struct Review {
    stage: Stage,
    target: Option<String>,
    pending: Vec<ImportBook>,
    drafts: Vec<Draft>,
    next_id: usize,
    warnings: Vec<String>,
    combine: bool,
    total: usize,
    scroll: ScrollHandle,
    pub done: usize,
    pub reports: Vec<Result<Report, String>>,
    choice: Option<Choice>,
}

type Field = Entity<InputState>;
struct Draft {
    id: usize,
    book: ImportBook,
    fields: Entity<details::Fields>,
    chapter_fields: HashMap<usize, (Field, Field)>,
    pages: usize,
    image: Option<Arc<Image>>,
    chose_cover: bool,
    open: bool,
    folded: Option<(Instant, f32)>,
    height: Rc<Cell<f32>>,
    page_count: usize,
    rows: ListState,
    conflicts: usize,
    unchecked: HashMap<usize, bool>,
    arrived: Instant,
    leaving: Option<Instant>,
}

pub(super) fn field(
    text: &str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Field {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(text.to_string())
    })
}
pub(super) fn thumbnail(data: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Jpeg, data.to_vec()))
}

pub(super) fn parse_number(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.)
}

pub(super) fn read_cover(path: &std::path::Path) -> Option<Vec<u8>> {
    if std::fs::metadata(path).ok()?.len() > 40 * 1024 * 1024 {
        return None;
    }
    series_info::small_cover(&std::fs::read(path).ok()?)
}

/// Cancellation is distinct from selecting a file the decoder cannot read.
pub(super) async fn pick_cover(cx: &mut AsyncApp) -> Option<Option<Vec<u8>>> {
    let file = mangapoint_desktop_core::chooser::cover().await?;
    Some(
        cx.background_executor()
            .spawn(async move { read_cover(&file) })
            .await,
    )
}

impl Draft {
    fn new(id: usize, mut book: ImportBook, window: &mut Window, cx: &mut App) -> Self {
        let status = library::status_label(&book.meta.status);
        if !status.is_empty() {
            book.meta.status = status;
        }
        let fields = details::Fields::new(&book.meta, false, window, cx);
        let image = book.cover.as_deref().map(thumbnail);
        Self {
            id,
            fields,
            image,
            chose_cover: false,
            open: true,
            folded: None,
            height: Rc::default(),
            page_count: book.chapters.iter().map(|c| c.pages.len()).sum(),
            arrived: cx.background_executor().now(),
            leaving: None,
            chapter_fields: HashMap::new(),
            rows: ListState::new(book.chapters.len(), ListAlignment::Top, px(48.)),
            conflicts: book.chapters.iter().filter(|c| c.meets.is_some()).count(),
            unchecked: HashMap::default(),
            pages: book
                .chapters
                .iter()
                .filter(|c| !c.skip || c.meets.is_some())
                .map(|c| c.pages.len())
                .sum(),
            book,
        }
    }

    fn expansion(&self, now: Instant, full: bool) -> f32 {
        let to = f32::from(self.open);
        if full && let Some((start, from)) = self.folded {
            let t = now.duration_since(start).as_secs_f32() / 0.28;
            if t < 1. {
                return from + (to - from) * ease(t, [0.25, 0.1, 0.25, 1.]);
            }
        }
        to
    }

    fn apply(mut self, cx: &App) -> Reviewed {
        self.fields.read(cx).write_to(&mut self.book.meta, cx);
        for (i, (_, name)) in self.chapter_fields {
            let c = &mut self.book.chapters[i];
            c.name = name.read(cx).value().trim().to_owned();
            if c.name.is_empty() {
                c.name = import::chapter_name("", c.number);
            }
        }
        Reviewed {
            book: self.book,
            chose_cover: self.chose_cover,
        }
    }
    fn include(&mut self, i: usize, include: bool) {
        let c = &mut self.book.chapters[i];
        if include == c.skip {
            if include {
                self.pages += c.pages.len()
            } else {
                self.pages -= c.pages.len()
            }
            c.skip = !include;
        }
    }
}

impl Review {
    pub fn dismiss_picker(&self, cx: &mut App) -> bool {
        self.drafts
            .iter()
            .any(|d| d.fields.update(cx, |f, cx| f.dismiss(cx)))
    }
    pub fn writing(&self) -> bool {
        self.stage == Stage::Writing
    }
    pub fn active(&self) -> bool {
        self.stage != Stage::Closed
    }
    pub fn ready(&self) -> bool {
        self.stage == Stage::Editing && self.pending.is_empty() && self.pages() != 0
    }
    pub fn finished(&self) -> bool {
        self.stage == Stage::Finished
    }
    pub fn receive(&mut self, scan: import::ScanResult) {
        if self.stage != Stage::Scanning {
            return;
        }
        self.warnings = scan.failures.into_iter().map(|f| f.message).collect();
        if scan.books.is_empty() && self.warnings.is_empty() {
            self.warnings
                .push("There is nothing to import there.".into());
        }
        self.pending.extend(scan.books);
        self.stage = Stage::Editing;
    }
    pub fn finish(&mut self, result: &anyhow::Result<String>) -> Option<String> {
        match self.stage {
            Stage::Writing => {
                if let Err(err) = result {
                    self.reports.push(Err(err.to_string()));
                }
                self.stage = Stage::Finished;
                let mut saved = self.reports.iter().filter_map(|r| r.as_ref().ok());
                let chapters: usize = saved.clone().map(|r| r.chapters).sum();
                if let Some(first) = saved.next()
                    && chapters > 0
                {
                    return Some(format!(
                        "Imported {} into {}.",
                        quantity(chapters, "chapter"),
                        first.title
                    ));
                }
            }
            Stage::Scanning => {
                if let Err(err) = result {
                    self.warnings.push(err.to_string());
                }
                self.stage = Stage::Editing;
            }
            _ => (),
        }
        None
    }
    fn pages(&self) -> usize {
        self.drafts
            .iter()
            .filter(|d| d.leaving.is_none())
            .map(|d| d.pages)
            .sum()
    }
    fn draft_mut(&mut self, id: usize) -> Option<&mut Draft> {
        self.drafts.iter_mut().find(|d| d.id == id)
    }
}

impl Point {
    fn import_target(&self) -> Option<String> {
        if self.review.active() {
            self.review.target.clone()
        } else {
            (self.page == Book && self.db.find(&self.book).is_some_and(|b| b.is_imported()))
                .then(|| self.book.clone())
        }
    }

    pub fn pick_import(&mut self, folder: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let target = self.import_target();
        let more = self.review.active();
        cx.spawn(async move |this, cx| {
            let paths = mangapoint_desktop_core::chooser::import_paths(folder, more).await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if let Some(paths) = paths {
                    s.scan_into(paths, target);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn scan_import(&mut self, paths: Vec<PathBuf>) {
        self.scan_into(paths, self.import_target())
    }

    fn scan_into(&mut self, paths: Vec<PathBuf>, target: Option<String>) {
        if self.busy || paths.is_empty() {
            return;
        }
        self.review.target = target;
        self.send(
            Command::Scan(paths, self.review.target.clone()),
            "Reading what you chose…",
        );
        if self.busy {
            self.review.stage = Stage::Scanning;
        }
    }
    pub fn close_import(&mut self) {
        if self.busy {
            if !self.cancellable {
                return;
            }
            self.flag.cancel();
        }
        self.review = Review::default();
        if !self.busy {
            self.status.clear();
        }
    }
    pub fn commit_review(&mut self, cx: &App) {
        let review = &mut self.review;
        if self.busy || !review.ready() {
            return;
        }
        review.total = review
            .drafts
            .iter()
            .filter(|d| d.leaving.is_none())
            .map(|d| d.book.included_pages())
            .sum();
        if review.total == 0 {
            // All the visible choices were left on Skip. Keep the user's
            // edits and the current scroll position until they decide.
            self.status = "Nothing is chosen to import.".into();
            return;
        }
        review.choice = None;
        let books = review
            .drafts
            .drain(..)
            .filter(|d| d.leaving.is_none())
            .map(|d| d.apply(cx))
            .collect();
        let command = Command::Import(books, review.target.clone(), review.combine);
        self.send(command, "Importing…");
        self.review.stage = if self.busy {
            Stage::Writing
        } else {
            Stage::Finished
        };
        if !self.busy {
            self.review.reports.push(Err(self.status.clone()));
        }
    }

    fn choose_import_cover(&mut self, id: usize, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.spawn(async move |view, cx| {
            let cover = pick_cover(cx).await;
            let _ = view.update(cx, |s, cx| {
                s.busy = false;
                if let Some(bytes) = cover
                    && let Some(d) = s.review.draft_mut(id)
                {
                    if let Some(bytes) = bytes {
                        d.image = Some(thumbnail(&bytes));
                        d.book.cover = Some(bytes);
                        d.chose_cover = true;
                    } else {
                        d.book
                            .warnings
                            .push("This picture could not be used as a cover.".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_number(&mut self, id: usize, i: usize, text: &str) {
        let n = parse_number(text);
        let existing = self
            .review
            .target
            .as_deref()
            .and_then(|id| self.db.find(id));
        let meets = existing
            .and_then(|b| {
                b.chapters
                    .iter()
                    .find(|c| c.number.zip(n).is_some_and(|(a, b)| (a - b).abs() < 0.0005))
            })
            .map(|c| c.key.clone());
        if let Some(d) = self.review.draft_mut(id) {
            let ch = &mut d.book.chapters[i];
            ch.number = n;
            if ch.meets == meets {
                return;
            }
            let was = ch.meets.is_some();
            let now = meets.is_some();
            match (was, meets.as_ref()) {
                (false, Some(_)) => {
                    d.unchecked.insert(i, ch.skip);
                    if ch.skip {
                        d.pages += ch.pages.len();
                    }
                    ch.skip = true;
                    d.conflicts += 1;
                }
                (true, None) => {
                    ch.skip = d.unchecked.remove(&i).unwrap_or(true);
                    if ch.skip {
                        d.pages -= ch.pages.len();
                    }
                    ch.into = Placement::New;
                    d.conflicts -= 1;
                }
                (true, Some(key)) => match &mut ch.into {
                    Placement::Append(v) | Placement::Replace(v) => v.clone_from(key),
                    Placement::New => {}
                },
                (false, None) => {}
            }
            ch.meets = meets;
            if now != was {
                d.rows.splice(i..i + 1, 1);
            }
        }
    }
}

struct Choice {
    book: usize,
    chapter: usize,
    cursor: select::Cursor,
}

const PLACEMENTS: [&str; 4] = [
    "Already have it: skip",
    "Add these pages to it",
    "Replace it",
    "Keep both",
];

impl Review {
    fn place(&mut self, book: usize, i: usize, choice: usize) {
        self.choice = None;
        let Some(d) = self.draft_mut(book) else {
            return;
        };
        let ch = &mut d.book.chapters[i];
        let Some(key) = &ch.meets else { return };
        ch.skip = choice == 0;
        ch.into = match choice {
            1 => Placement::Append(key.clone()),
            2 => Placement::Replace(key.clone()),
            _ => Placement::New,
        };
    }
    pub fn choice_key(&mut self, key: &str, now: Instant) -> bool {
        let Some(menu) = &mut self.choice else {
            return false;
        };
        let (id, i) = (menu.book, menu.chapter);
        match menu.cursor.key(key, &PLACEMENTS, now) {
            select::Action::Accept(j) => self.place(id, i, j),
            select::Action::Cancel => self.choice = None,
            select::Action::Move => {}
        }
        true
    }
}

mod view;

#[cfg(test)]
mod tests {
    #[test]
    fn cover_uses_natural_folder_order_without_staging_or_empty_chapters() {
        let root = tempfile::tempdir().unwrap();
        let files = library::LibraryFiles::new(root.path().to_owned());
        for key in ["chapter-11", "chapter-2", "_import-1", "chapter-1"] {
            std::fs::create_dir_all(files.chapter_dir("book", key)).unwrap();
            if key != "chapter-1" {
                std::fs::write(files.page_path("book", key, 0), key).unwrap();
            }
        }
        assert_eq!(
            crate::import_rules::first_imported_page(&files, "book"),
            Some(files.page_path("book", "chapter-2", 0))
        );
        assert!(crate::import_rules::first_imported_page(&files, "absent").is_none());
    }
}

/// The same opt-in development inbox as the Dioxus app. A request goes
/// through the ordinary scan, review and save paths. No polling in releases.
#[cfg(all(debug_assertions, not(test)))]
impl Point {
    pub fn watch_imports(cx: &Context<Self>) {
        use mangapoint_desktop_core::debug_import;
        use std::time::Duration;
        let Some(folder) = std::env::var_os("MANGAPOINT_IMPORT_WATCH").map(PathBuf::from) else {
            return;
        };
        cx.spawn(async move |view, cx| {
            let mut pending = None;
            let mut auto = false;
            loop {
                let delay = if auto { 100 } else { 400 };
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
                if !auto && pending.is_none() {
                    let folder = folder.clone();
                    pending = cx
                        .background_executor()
                        .spawn(async move { debug_import::next(&folder) })
                        .await;
                    if pending.is_none() {
                        if view.upgrade().is_none() {
                            break;
                        }
                        continue;
                    }
                }
                if view
                    .update(cx, |s, cx| {
                        if s.busy {
                            return;
                        }
                        if let Some(job) = pending.take() {
                            if job.more {
                                if s.review.stage != Stage::Editing {
                                    return;
                                }
                                s.scan_import(job.paths)
                            } else {
                                if s.review.active() {
                                    return;
                                }
                                s.scan_into(job.paths, job.target);
                            }
                            auto = job.auto;
                        } else if auto {
                            match s.review.stage {
                                Stage::Finished => {
                                    auto = false;
                                    s.close_import();
                                }
                                Stage::Editing if s.review.pending.is_empty() => {
                                    if s.review.ready() {
                                        s.commit_review(cx);
                                    } else {
                                        auto = false;
                                    }
                                }
                                Stage::Closed => auto = false,
                                _ => return,
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}
