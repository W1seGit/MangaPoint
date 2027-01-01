//! Import stays in memory until the review is accepted. Only the worker opens
//! books, decodes pictures or changes files in the library.
use super::{illustrations::icon, scene::*, *};
use pipeline::import::{self, ImportBook, Placement};
use std::collections::HashMap;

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
    pub done: usize,
    pub reports: Vec<(Option<String>, String)>,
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
    let file = rfd::AsyncFileDialog::new()
        .set_title("Choose a cover picture")
        .add_filter("Pictures", &["jpg", "jpeg", "png", "webp", "gif"])
        .pick_file()
        .await?;
    Some(
        cx.background_executor()
            .spawn(async move { read_cover(file.path()) })
            .await,
    )
}

impl Draft {
    fn new(id: usize, book: ImportBook, window: &mut Window, cx: &mut App) -> Self {
        let fields = details::Fields::new(&book.meta, false, window, cx);
        let image = book.cover.as_deref().map(thumbnail);
        Self {
            id,
            fields,
            image,
            chose_cover: false,
            open: true,
            arrived: Instant::now(),
            leaving: None,
            chapter_fields: HashMap::new(),
            pages: book.included_pages(),
            book,
        }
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
        self.pending.extend(scan.books);
        self.warnings.extend(
            scan.failures
                .into_iter()
                .map(|f| format!("{} — {}", f.file, f.message)),
        );
        self.stage = Stage::Editing;
    }
    pub fn finish(&mut self, result: &anyhow::Result<String>) {
        match self.stage {
            Stage::Writing => {
                if let Err(err) = result {
                    self.reports.push((None, err.to_string()));
                }
                self.stage = Stage::Finished;
            }
            Stage::Scanning => {
                if let Err(err) = result {
                    self.warnings.push(err.to_string());
                }
                self.stage = Stage::Editing;
            }
            _ => (),
        }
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
    pub fn scan_import(&mut self, paths: Vec<PathBuf>) {
        let target = if self.review.active() {
            self.review.target.clone()
        } else {
            (self.page == Book && self.db.find(&self.book).is_some_and(|b| b.is_imported()))
                .then(|| self.book.clone())
        };
        self.scan_into(paths, target)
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
            if self.cancellable {
                self.flag.cancel();
            }
            if self.review.stage != Stage::Scanning {
                return;
            }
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
        review.total = review.pages();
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
            self.review.reports.push((None, self.status.clone()));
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
            let chapter = &mut d.book.chapters[i];
            chapter.number = n;
            if chapter.meets != meets {
                chapter.into = Placement::New;
                chapter.meets = meets;
                let free = chapter.meets.is_none();
                d.include(i, free);
            }
        }
    }

    // Lazily create just the visible inputs. Keep edits even after their row scrolls away.
    fn import_chapter(
        &mut self,
        id: usize,
        i: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(d) = self.review.draft_mut(id) else {
            return div();
        };
        let ch = &d.book.chapters[i];
        let (number, name) = d.chapter_fields.entry(i).or_insert_with(|| {
            let number = field(
                &ch.number.map(import::plain).unwrap_or_default(),
                "No.",
                window,
                cx,
            );
            cx.subscribe(&number, move |s, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    s.edit_number(id, i, &input.read(cx).value());
                    cx.notify();
                }
            })
            .detach();
            (number, field(&ch.name, "Chapter name", window, cx))
        });
        let mut line = row().w_full().h(px(40.)).gap_2();
        if let Some(key) = &ch.meets {
            let key = key.clone();
            let choice = if ch.skip {
                0
            } else {
                match ch.into {
                    Placement::Append(_) => 1,
                    Placement::Replace(_) => 2,
                    Placement::New => 3,
                }
            };
            for (j, text) in ["Skip", "Append", "Replace", "Keep both"]
                .into_iter()
                .enumerate()
            {
                let key = key.clone();
                line = line.child(
                    button_base(
                        cx,
                        format!("place-{id}-{i}-{j}"),
                        choice == j,
                        move |s, _| {
                            if let Some(d) = s.review.draft_mut(id) {
                                d.include(i, j != 0);
                                d.book.chapters[i].into = match j {
                                    1 => Placement::Append(key.clone()),
                                    2 => Placement::Replace(key.clone()),
                                    _ => Placement::New,
                                };
                            }
                        },
                    )
                    .px_2()
                    .text_size(px(12.))
                    .child(text),
                );
            }
        } else {
            line = line.child(
                button_base(cx, format!("include-{id}-{i}"), !ch.skip, move |s, _| {
                    if let Some(d) = s.review.draft_mut(id) {
                        d.include(i, d.book.chapters[i].skip);
                    }
                })
                .debug_selector(|| "import-include".into())
                .size(px(20.))
                .px_0()
                .rounded(px(5.))
                .when(!ch.skip, |b| b.child(icon("check", DARK, 14.))),
            );
        }
        line.opacity(if ch.skip && ch.meets.is_none() {
            0.55
        } else {
            1.
        })
        .child(div().w(px(74.)).child(Input::new(number)))
        .child(div().min_w_0().flex_1().child(Input::new(name)))
        .child(
            div()
                .text_size(px(12.))
                .child(quantity(ch.pages.len(), "page")),
        )
    }
    fn draft_card(
        &self,
        d: &Draft,
        first: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = d.id;
        let full = self.settings.animations == library::Animations::Clean;
        let adding = self.review.target.is_some();
        let details = !adding && (!self.review.combine || first);
        let entering = if full {
            ease(
                d.arrived.elapsed().as_secs_f32() / 0.28,
                [0.2, 0.8, 0.2, 1.],
            )
        } else {
            1.
        };
        let exiting = d
            .leaving
            .map(|t| ease(t.elapsed().as_secs_f32() / 0.2, [0.25, 0.1, 0.25, 1.]))
            .unwrap_or(0.);
        if entering < 1. || d.leaving.is_some() {
            window.request_animation_frame()
        }
        let bar = row()
            .p_2()
            .gap_2()
            .child(
                button_base(cx, "fold", false, move |s, _| {
                    if let Some(d) = s.review.draft_mut(id) {
                        d.open = !d.open;
                    }
                })
                .w(px(30.))
                .px_0()
                .child(icon(
                    if d.open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    INK,
                    15.,
                )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "import-title".into())
                    .when(details, |a| a.child(Input::new(&d.fields.read(cx).title)))
                    .when(!details, |a| {
                        a.truncate()
                            .text_color(rgb(LIGHT))
                            .child(import_rules::wanted_title(
                                &d.book.meta.title,
                                &d.book.label,
                            ))
                    }),
            )
            .child(
                div()
                    .max_w(px(200.))
                    .min_w_0()
                    .truncate()
                    .child(d.book.label.clone()),
            )
            .child(
                div()
                    .bg(rgb(THIRD))
                    .rounded_full()
                    .px_2()
                    .text_size(px(12.))
                    .child(d.book.format.label()),
            )
            .child(
                button_base(cx, "remove", false, move |s, _| {
                    if let Some(d) = s.review.draft_mut(id) {
                        d.leaving = Some(Instant::now());
                    }
                })
                .w(px(30.))
                .px_0()
                .child(icon("x", INK, 15.)),
            );
        let card = col()
            .id(("import-book", id))
            .relative()
            .top(px(10. * (1. - entering)))
            .left(px(24. * exiting))
            .opacity(entering * (1. - exiting))
            .gap_0()
            .flex_none()
            .rounded(px(10.))
            .bg(rgb(SUB))
            .border_1()
            .border_color(rgb(THIRD))
            .child(bar);
        if !d.open {
            return card;
        }
        let mut body = row().gap(px(14.)).p_3().pt_1().items_start();
        if !adding {
            let cover = div()
                .relative()
                .flex_none()
                .w(px(112.))
                .h(px(168.))
                .rounded(px(6.))
                .overflow_hidden()
                .bg(rgb(THIRD))
                .when(d.image.is_none(), |v| v.child(illustrations::placeholder()))
                .when_some(d.image.clone(), |el, image| {
                    el.child(img(image).size_full().object_fit(ObjectFit::Cover))
                })
                .when(details, |el| {
                    el.child(
                        button(cx, "Change", false, move |s, cx| {
                            s.choose_import_cover(id, cx)
                        })
                        .absolute()
                        .bottom_1()
                        .left_2(),
                    )
                });
            body = body.child(cover);
        }
        let mut main = col()
            .gap_2()
            .flex_1()
            .min_w_0()
            .child(format!(
                "{} · {}",
                quantity(d.book.chapters.len(), "chapter"),
                quantity(d.pages, "page")
            ))
            .children(
                d.book
                    .warnings
                    .iter()
                    .map(|msg| div().text_color(rgb(0xe1ae78)).child(msg.clone())),
            );
        if details {
            main = main.child(d.fields.clone());
        }
        let n = d.book.chapters.len();
        let list = uniform_list(
            ("import-chapters", id),
            n,
            cx.processor(move |s, range: std::ops::Range<usize>, window, cx| {
                range.map(|i| s.import_chapter(id, i, window, cx)).collect()
            }),
        )
        .w_full()
        .h(px(n.min(6) as f32 * 40.));
        card.child(body.child(main.child(list)))
    }

    pub fn import_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.review.active() {
            return None;
        }
        let review = &mut self.review;
        let full = self.settings.animations == library::Animations::Clean;
        review.drafts.retain(|d| {
            d.leaving
                .is_none_or(|t| full && t.elapsed().as_secs_f32() < 0.22)
        });
        if review.drafts.len() + review.pending.len() < 2 {
            review.combine = false;
        }
        for book in review.pending.drain(..) {
            review.next_id += 1;
            review
                .drafts
                .push(Draft::new(review.next_id, book, window, cx));
        }
        let r = &self.review;
        let title = if r.finished() {
            "Import finished".into()
        } else if let Some(b) = r.target.as_deref().and_then(|id| self.db.find(id)) {
            format!("Add pages to {}", b.title)
        } else {
            "Import".into()
        };
        let heading = row()
            .justify_between()
            .child(label(title).truncate())
            .child(
                button_base(cx, "close-import", false, |s, _| s.close_import())
                    .size(px(30.))
                    .px_0()
                    .child(icon("x", INK, 16.)),
            );
        let cancel = button(cx, "Cancel", false, |s, _| s.close_import())
            .debug_selector(|| "import-cancel".into());
        let mut actions = row().justify_end().flex_wrap().gap_2().flex_none();
        let mut body = col().id("import-body").min_h_0().overflow_y_scroll().p_1();
        match r.stage {
            Stage::Closed => return None,
            Stage::Scanning => {
                body = body.child(div().py(px(30.)).child("Reading what you chose…"));
                actions = actions.child(cancel);
            }
            Stage::Writing => {
                let fraction = (r.done as f32 / r.total.max(1) as f32).min(1.);
                body = body
                    .child(
                        div().rounded_full().h(px(6.)).bg(rgb(THIRD)).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(INK))
                                .w(relative(fraction)),
                        ),
                    )
                    .child(format!("{} of {}", r.done, quantity(r.total, "page")));
                actions = actions.child(cancel);
            }
            Stage::Editing => {
                for warning in &r.warnings {
                    body = body.child(div().text_color(rgb(0xe1ae78)).child(warning.clone()));
                }
                let n = r.drafts.iter().filter(|d| d.leaving.is_none()).count();
                if n == 0 {
                    body = body.child("Nothing could be imported from what you chose.");
                }
                if r.target.is_none() && n > 1 {
                    body = body.child(
                        button(
                            cx,
                            "Make one series of all of these, with the first one's details",
                            r.combine,
                            |s, _| s.review.combine = !s.review.combine,
                        )
                        .debug_selector(|| "import-combine".into())
                        .self_start(),
                    );
                }
                for (i, d) in r.drafts.iter().enumerate() {
                    body = body.child(self.draft_card(d, i == 0, window, cx));
                }
                let pages = quantity(r.pages(), "page");
                let caption = if r.target.is_some() {
                    "Add the pages".into()
                } else if r.combine && n > 1 {
                    format!("Import as one series ({pages})")
                } else {
                    format!("Import {} ({pages})", quantity(n, "book"))
                };
                let ready = r.ready() && !self.busy;
                actions = actions
                    .child(cancel)
                    .child(button(cx, "Add more files", false, |s, cx| {
                        s.file_dialog(false, false, cx)
                    }))
                    .child(button(cx, "Add a folder", false, |s, cx| {
                        s.file_dialog(true, false, cx)
                    }))
                    .child(
                        button(cx, caption, true, |s, cx| s.commit_review(cx))
                            .debug_selector(|| "import-commit".into())
                            .disabled(!ready),
                    );
            }
            Stage::Finished => {
                let mut ids = vec![];
                for (id, msg) in &r.reports {
                    if let Some(id) = id {
                        ids.push(id.clone());
                    }
                    body = body.child(
                        div()
                            .text_color(rgb(if id.is_some() { LIGHT } else { 0xe1ae78 }))
                            .child(msg.clone()),
                    );
                }
                if r.reports.is_empty() {
                    body = body.child("There was nothing to add.");
                }
                actions = actions.child(button(cx, "Done", false, |s, _| s.close_import()));
                if let [id] = ids.as_slice() {
                    let id = id.clone();
                    actions = actions.child(button(cx, "Open it", true, move |s, _| {
                        s.close_import();
                        s.select(id.clone());
                    }));
                } else if !ids.is_empty() {
                    actions = actions.child(button(cx, "Go to the library", true, |s, _| {
                        s.close_import();
                        s.go(Library);
                    }));
                }
            }
        }
        let panel = col()
            .id("import-dialog")
            .occlude()
            .bg(rgb(BG))
            .rounded(px(24.))
            .shadow_lg()
            .p_6()
            .w(px(860.))
            .max_w(relative(0.94))
            .max_h(relative(0.9))
            .child(heading)
            .child(body)
            .child(actions);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("import-overlay")
                        .occlude()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x00000099))
                        .on_click(cx.listener(|s, _, _, cx| {
                            if !s.busy {
                                s.close_import();
                                cx.notify();
                            }
                        })),
                )
                .child(panel),
        )
    }
}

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
