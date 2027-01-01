//! Library presentation and selection. The grid projection changes when data
//! or filters do, not on each animation frame or scroll event.
use super::*;
use illustrations::icon;
use scene::*;
use std::collections::{HashMap, HashSet};
#[rustfmt::skip]
#[path="../../desktop/src/logic/library_view.rs"]
mod rules;
use rules::{LibrarySort, LibraryView, library_order_read};

#[derive(PartialEq)]
enum Menu {
    Import,
    Sort(select::Cursor),
    Book(String),
    Selection,
}
enum Dialog {
    Info(String),
    Delete(Vec<String>, bool),
    Bulk(Vec<String>, bool),
}

#[derive(Default)]
struct Selection {
    ids: Vec<String>,
    downloadable: Vec<String>,
    with_pages: Vec<String>,
    removable_downloads: Vec<String>,
    bytes: u64,
}

// Export history and chapter sizes are independent of the active filter.
// A keystroke only needs to project the titles again.
struct LibraryStats {
    counts: HashMap<String, usize>,
    exported: HashSet<String>,
    empty: bool,
    summary: SharedString,
}
impl LibraryStats {
    fn new(db: &LibraryDb, exports: &library::ExportsDb) -> Self {
        let mut records: HashMap<&str, (HashSet<&str>, usize)> = HashMap::new();
        for r in &exports.records {
            let (keys, old) = records.entry(&r.series_id).or_default();
            keys.extend(r.chapter_keys.iter().map(String::as_str));
            if r.chapter_keys.is_empty() {
                *old = (*old).max(r.chapters)
            }
        }
        let counts: HashMap<_, _> = records
            .into_iter()
            .map(|(id, (keys, old))| (id.to_owned(), keys.len().max(old)))
            .collect();
        let exported = counts.keys().cloned().collect();
        let mut total = 0;
        let mut downloaded = 0;
        let mut saved = 0;
        for book in db.series.iter().filter(|b| !b.is_sample()) {
            total += book.bytes();
            if book.chapters.is_empty() {
                saved += 1
            } else {
                downloaded += 1
            }
        }
        let summary: String = if downloaded + saved == 0 {
            "Series you keep, to read now or later.".into()
        } else {
            let mut text = format!(
                "{downloaded} downloaded · {} on this computer",
                wording::human_bytes(total)
            );
            if saved > 0 {
                text.push_str(&format!(" · {saved} saved for later"))
            }
            text
        };
        Self {
            counts,
            exported,
            empty: downloaded + saved == 0,
            summary: summary.into(),
        }
    }
}

#[path = "shelf_motion.rs"]
mod motion;

#[derive(Default)]
pub struct Shelf {
    pub loading: HashSet<String>,
    previous: Option<Arc<Vec<usize>>>,
    reflow: Option<motion::Reflow>,
    view: LibraryView,
    sort: LibrarySort,
    menu: Option<Menu>,
    dialog: Option<Dialog>,
    pub selected: BTreeSet<String>,
    chosen: Option<Arc<Selection>>,
    pub indices: Option<Arc<Vec<usize>>>,
    stats: Option<LibraryStats>,
    pub scroll: UniformListScrollHandle,
}

impl Shelf {
    pub fn remove_series(&mut self, id: &str) {
        self.dialog = Some(Dialog::Delete(vec![id.to_owned()], false));
    }
    pub fn invalidate(&mut self) {
        self.stats = None;
        self.previous = None;
        self.reflow = None;
        self.chosen = None;
        self.indices = None
    }
    pub fn reset(&mut self) {
        self.invalidate();
        self.menu = None;
        self.dialog = None;
        self.selected.clear()
    }
    pub fn refilter(&mut self) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        if let Some(order) = self.displayed().cloned() {
            self.previous = Some(order);
        }
        self.reflow = None;
        self.indices = None;
        self.chosen = None;
    }
    pub fn empty(&self) -> bool {
        self.stats.as_ref().is_none_or(|stats| stats.empty)
    }
    pub fn exported(&self, id: &str) -> usize {
        self.stats
            .as_ref()
            .and_then(|stats| stats.counts.get(id).copied())
            .unwrap_or(0)
    }
    fn select_sort(&mut self, sort: LibrarySort) {
        self.menu = None;
        if self.sort != sort {
            self.sort = sort;
            self.refilter();
        }
    }
    pub fn sort_key(&mut self, key: &str, now: Instant) -> bool {
        let Some(Menu::Sort(cursor)) = &mut self.menu else {
            return false;
        };
        match cursor.key(key, &LibrarySort::ALL.map(LibrarySort::label), now) {
            select::Action::Cancel => self.menu = None,
            select::Action::Accept(i) => self.select_sort(LibrarySort::ALL[i]),
            select::Action::Move => {}
        }
        true
    }

    pub fn dismiss(&mut self) -> bool {
        if self.dialog.take().is_some() || self.menu.take().is_some() {
            return true;
        }
        if self.selected.is_empty() {
            return false;
        }
        self.chosen = None;
        self.selected.clear();
        true
    }
    pub fn menu_open(&self, id: &str) -> bool {
        matches!(&self.menu,Some(Menu::Book(open)) if open==id)
    }
    pub fn selecting(&self) -> bool {
        self.chosen.as_ref().is_some_and(|v| !v.ids.is_empty())
    }
    // Filtering hides a selection but never includes invisible books in an action.
    // Project in display order so exports and batch downloads preserve that order.
    fn project_selection(&mut self, db: &LibraryDb) {
        if self.chosen.is_some() || self.selected.is_empty() {
            return;
        }
        let mut chosen = Selection::default();
        if let Some(indices) = &self.indices {
            for book in indices
                .iter()
                .filter_map(|&i| db.series.get(i))
                .filter(|b| self.selected.contains(&b.id))
            {
                chosen.ids.push(book.id.clone());
                chosen.bytes += book.bytes();
                if !book.chapters.is_empty() {
                    chosen.with_pages.push(book.id.clone());
                }
                if !book.is_imported() {
                    chosen.downloadable.push(book.id.clone());
                    if !book.chapters.is_empty() {
                        chosen.removable_downloads.push(book.id.clone());
                    }
                }
            }
        }
        self.chosen = Some(Arc::new(chosen));
    }
    pub fn toggle(&mut self, id: &str) {
        self.chosen = None;
        if !self.selected.remove(id) {
            self.selected.insert(id.into());
        }
    }
}
#[path = "shelf_actions.rs"]
mod actions;
#[path = "shelf_dialogs.rs"]
mod dialogs;

impl Point {
    fn library_popup(
        &self,
        body: Div,
        width: f32,
        up: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let menu = menu_surface()
            .w(px(width))
            .debug_selector(|| "library-popup".into())
            .child(body.gap(px(2.)))
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.shelf.menu = None;
                cx.stop_propagation();
                cx.notify();
            }));
        let anchor = if up {
            Anchor::BottomRight
        } else {
            Anchor::TopRight
        };
        deferred(
            anchored()
                .anchor(anchor)
                .offset(point(px(0.), px(if up { -10. } else { 0. })))
                .snap_to_window_with_margin(px(12.))
                .child(menu_in(
                    menu.relative(),
                    "library-menu-open",
                    0.,
                    self.settings.animations,
                )),
        )
        .with_priority(2)
    }
}

fn item(
    name: &'static str,
    glyph: &'static str,
    cx: &Context<Point>,
    action: impl Fn(&mut Point, &mut Context<Point>) + 'static,
) -> Stateful<Div> {
    row()
        .id(name)
        .debug_selector(move || format!("library-{name}"))
        .w_full()
        .min_h(px(35.))
        .px(px(12.))
        .py(px(9.))
        .gap(px(10.))
        .rounded(px(13.))
        .cursor_pointer()
        .hover(|el| el.bg(rgb(THIRD)))
        .when(!glyph.is_empty(), |r| {
            r.child(
                icon(
                    glyph,
                    if matches!(name, "Delete downloads" | "Remove from library") {
                        0xf08585
                    } else {
                        INK
                    },
                    15.,
                )
                .flex_none(),
            )
        })
        .child(div().line_height(px(17.)).flex_1().min_w_0().child(name))
        .on_click(cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            s.shelf.menu = None;
            action(s, cx);
            cx.notify()
        }))
}

impl Point {
    pub fn project_library(&mut self, cx: &App) {
        if self.shelf.indices.is_some() {
            self.shelf.project_selection(&self.db);
            return;
        }
        if self.shelf.stats.is_none() && !self.shelf.selected.is_empty() {
            let present: HashSet<_> = self.db.series.iter().map(|b| b.id.as_str()).collect();
            self.shelf
                .selected
                .retain(|id| present.contains(id.as_str()));
        }
        let stats = self
            .shelf
            .stats
            .get_or_insert_with(|| LibraryStats::new(&self.db, &self.exports));
        let mut order = library_order_read(
            &self.db.series,
            self.shelf.view,
            self.shelf.sort,
            &self.filter.read(cx).value(),
            &stats.exported,
            &|id| self.db.reading.get(id).map_or(0, |p| p.last_read_at),
        );
        order.retain(|&i| !self.db.series[i].is_sample());
        let order = Arc::new(order);
        self.shelf.reflow = self
            .shelf
            .previous
            .take()
            .filter(|_| self.settings.animations == library::Animations::Clean)
            .and_then(|previous| motion::Reflow::between(&previous, &order));
        self.shelf.indices = Some(order);
        self.shelf.project_selection(&self.db);
    }

    pub fn empty_filter(&self, cx: &Context<Self>) -> Div {
        let filtered = !self.filter.read(cx).value().trim().is_empty();
        let (id, title, note) = if filtered {
            (
                "filter",
                "Nothing matches",
                "No series in this view has that in its name. Try fewer letters.",
            )
        } else if self.shelf.view == LibraryView::Exported {
            (
                "exported",
                "Nothing exported yet",
                "Series you export for your reader show up here.",
            )
        } else if self.shelf.view == LibraryView::Saved {
            (
                "saved",
                "Nothing saved for later",
                "Everything in your library is already downloaded. Add a series from Search without downloading it and it waits here.",
            )
        } else {
            (
                "downloaded",
                "Nothing downloaded yet",
                "Open a series and download chapters. They will be listed here.",
            )
        };
        col()
            .debug_selector(move || format!("library-empty-{id}"))
            .items_center()
            .text_center()
            .gap_0()
            .pt(px(if filtered { 22. } else { 48. }))
            .pb(px(36.))
            .when(filtered, |e| {
                e.child(illustrations::resting(self.sprite_time()))
            })
            .when(!filtered, |e| {
                e.child(illustrations::shelf(self.sprite_time()))
            })
            .child(
                div()
                    .mt(px(8.))
                    .mb(px(4.))
                    .font_family(PIXEL)
                    .text_size(px(15.95))
                    .line_height(px(19.))
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(380.))
                    .line_height(px(21.))
                    .text_color(rgb(0x817f7f))
                    .child(note),
            )
    }
    pub fn library_header(&self, cx: &Context<Self>) -> Div {
        let mut import = div().mt(px(4.)).relative().child(
            button_base(cx, "import-library", false, |s, _| {
                s.shelf.menu = Some(Menu::Import)
            })
            .debug_selector(|| "import-library".into())
            .px(px(18.))
            .h(px(38.))
            .text_size(px(13.775))
            .font_weight(FontWeight::MEDIUM)
            .gap_2()
            .child(icon("file-up", INK, 16.))
            .child("Import"),
        );
        if self.shelf.menu == Some(Menu::Import) {
            let menu = col()
                .child(item("Choose files…", "file-up", cx, |s, cx| {
                    s.file_dialog(false, false, cx)
                }))
                .child(item("Choose a folder…", "folder-open", cx, |s, cx| {
                    s.file_dialog(true, false, cx)
                }))
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .text_size(px(13.))
                        .text_color(rgb(0x817f7f))
                        .child("Or drop files and folders anywhere on this page."),
                );
            import = import.child(
                div()
                    .absolute()
                    .top_full()
                    .right_0()
                    .child(self.library_popup(menu, 252., false, cx)),
            )
        }
        row()
            .flex_wrap()
            .flex_none()
            .min_h(px(68.))
            .gap(px(10.))
            .items_start()
            .child(
                col()
                    .flex_1()
                    .gap(px(4.))
                    .child(label("Library").text_size(px(27.55)).line_height(px(35.)))
                    .child(
                        div().text_color(rgb(0x817f7f)).line_height(px(21.)).child(
                            self.shelf
                                .stats
                                .as_ref()
                                .map(|stats| stats.summary.clone())
                                .unwrap_or_default(),
                        ),
                    ),
            )
            .child(
                button_base(cx, "open-folder", false, |s, _| {
                    s.send(Command::OpenLibraryFolder, "Opening…")
                })
                .gap_2()
                .h(px(38.))
                .mt(px(4.))
                .px(px(18.))
                .text_size(px(13.775))
                .font_weight(FontWeight::MEDIUM)
                .child(icon("folder-open", INK, 16.))
                .child("Open folder"),
            )
            .child(import)
    }

    fn library_sort(&self, cx: &Context<Self>) -> Div {
        let open = matches!(self.shelf.menu, Some(Menu::Sort(_)));
        let current = self.shelf.sort;
        let field = select::field("library-sort", current.label(), open)
            .w(px(161.))
            .on_click(cx.listener(move |s, _, _, cx| {
                let i = LibrarySort::ALL
                    .iter()
                    .position(|v| *v == s.shelf.sort)
                    .unwrap_or(0);
                s.shelf.menu = Some(Menu::Sort(select::Cursor::new(i)));
                cx.notify();
            }));
        let mut view = col()
            .gap_0()
            .relative()
            .debug_selector(move || format!("library-sort-{}", current.key()))
            .child(field);
        if let Some(Menu::Sort(cursor)) = &self.shelf.menu {
            let mut list = select::surface(161.)
                .debug_selector(|| "library-popup".into())
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.shelf.menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }));
            for (i, sort) in LibrarySort::ALL.into_iter().enumerate() {
                list = list.child(
                    select::option(sort.key(), sort.label(), cursor.index == i)
                        .debug_selector(move || format!("library-{}", sort.label()))
                        .on_hover(cx.listener(move |s, over, _, cx| {
                            if *over
                                && let Some(Menu::Sort(cursor)) = &mut s.shelf.menu
                                && cursor.index != i
                            {
                                cursor.index = i;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.shelf.select_sort(LibrarySort::from_key(sort.key()));
                            cx.notify();
                        })),
                );
            }
            view = view.child(reader_menu(list, 0.));
        }
        view
    }

    pub fn library_filters(&self, cx: &Context<Self>) -> Div {
        let mut views = row().flex_wrap().gap(px(10.));
        for (i, view) in LibraryView::ALL.into_iter().enumerate() {
            views = views.child(
                button(cx, view.label(), view == self.shelf.view, move |s, _| {
                    s.shelf.view = view;
                    s.shelf.refilter()
                })
                .effect(Effect::Pill(view == self.shelf.view))
                .debug_selector(move || format!("shelf-{i}"))
                .h(px(27.))
                .px(px(16.))
                .when(view == self.shelf.view, |el| {
                    el.font_weight(FontWeight::SEMIBOLD)
                })
                .text_size(px(14.5)),
            )
        }
        let sort = self.library_sort(cx);
        row()
            .flex_wrap()
            .flex_none()
            .gap(px(10.))
            .mb(px(18.))
            .child(views)
            .child(div().flex_1())
            .child(
                row()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(240.))
                            .h(px(35.))
                            .rounded(px(13.))
                            .px(px(6.))
                            .bg(rgb(SUB))
                            .debug_selector(|| "library-filter".into())
                            .child(
                                Input::new(&self.filter)
                                    .appearance(false)
                                    .cleanable(true)
                                    .text_color(rgb(INK)),
                            ),
                    )
                    .child(sort),
            )
    }

    pub fn load_saved_information(&self) {
        if self.installed
            && self.boot == BootState::Ready
            && !self.db.series.is_empty()
            && matches!(self.page, Library | Book)
        {
            let one = (self.page == Book).then(|| self.book.clone());
            let _ = self
                .tx
                .try_send((Command::RefreshLibrary(one), CancelFlag::new()));
        }
    }
    pub fn library_chapters(&mut self, id: &str) {
        if let Some(book) = self.db.find(id)
            && !book.is_imported()
        {
            self.open_chapters(book.title.clone(), book.sources.clone(), false)
        }
    }
    fn card_menu(&self, book: &service::Book, width: f32, cx: &Context<Self>) -> Div {
        let open = book.id.clone();
        let info = open.clone();
        let export = open.clone();
        let download = open.clone();
        let delete = open.clone();
        let remove = open.clone();
        let menu = col()
            .child(item("Open", "book-open", cx, move |s, _| {
                s.select(open.clone())
            }))
            .child(item("Information", "info", cx, move |s, _| {
                s.shelf.dialog = Some(Dialog::Info(info.clone()))
            }))
            .when(!book.chapters.is_empty(), |el| {
                el.child(item("Export…", "file-down", cx, move |s, _| {
                    s.export_only(export.clone())
                }))
            })
            .when(!book.is_imported(), |el| {
                el.child(item("Download chapters…", "download", cx, move |s, _| {
                    s.open_download_plan(vec![download.clone()])
                }))
            })
            .when(!book.is_imported() && !book.chapters.is_empty(), |el| {
                el.child(
                    item("Delete downloads", "trash", cx, move |s, _| {
                        s.shelf.dialog = Some(Dialog::Delete(vec![delete.clone()], true))
                    })
                    .text_color(rgb(0xf08585)),
                )
            })
            .child(
                item("Remove from library", "x", cx, move |s, _| {
                    s.shelf.dialog = Some(Dialog::Delete(vec![remove.clone()], false))
                })
                .text_color(rgb(0xf08585)),
            );
        div()
            .absolute()
            .top(px(48.))
            .right(px(8.))
            .child(self.library_popup(menu, (width - 16.).min(210.), false, cx))
    }

    pub fn poster_controls(&self, i: usize, width: f32, cx: &Context<Self>) -> Div {
        let b = &self.db.series[i];
        let id = b.id.clone();
        let more = id.clone();
        let checked = self.shelf.selected.contains(&id);
        let open = self.shelf.menu_open(&id);
        let alpha = if open { 1. } else { self.card_hover(i) };
        let mut controls = div().absolute().inset_0();
        if self.queue.series_has_work(&b.id) {
            controls = controls.child(
                row()
                    .absolute()
                    .right(px(10.))
                    .top(px(10.))
                    .py(px(4.))
                    .px(px(6.))
                    .rounded_full()
                    .bg(rgb(INK))
                    .child(icon("download", DARK, 12.)),
            );
        }
        let shade = if self.shelf.selecting() { 1. } else { alpha };
        if shade > 0. {
            controls =
                controls.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(shade)
                        .shadow(vec![BoxShadow {
                            inset: true,
                            color: rgba(0x0a0807c7).into(),
                            offset: Default::default(),
                            blur_radius: px(19.),
                            spread_radius: px(16.),
                        }]),
                );
        }
        if alpha > 0. || self.shelf.selecting() {
            controls = controls.child(
                row()
                    .id(("check", i))
                    .debug_selector(move || format!("check-{i}"))
                    .absolute()
                    .top_2()
                    .left_2()
                    .opacity(if !self.shelf.selecting() { alpha } else { 1. })
                    .size(px(32.))
                    .justify_center()
                    .rounded(px(10.))
                    .border_2()
                    .border_color(rgb(INK))
                    .bg(rgba(0x161210bb))
                    .when(checked, |r| r.bg(rgb(INK)).child(icon("check", DARK, 14.)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.shelf.toggle(&id);
                        cx.notify()
                    })),
            )
        }
        if alpha > 0. || open {
            controls = controls.child(
                row()
                    .id(("more", i))
                    .debug_selector(move || format!("more-{i}"))
                    .absolute()
                    .top_2()
                    .right_2()
                    .opacity(if open { 1. } else { alpha })
                    .size(px(32.))
                    .justify_center()
                    .rounded_full()
                    .bg(rgba(if open { 0x161210ff } else { 0x161210cc }))
                    .hover(|r| r.bg(rgb(DARK)))
                    .child(icon("ellipsis", INK, 16.))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.shelf.menu = Some(Menu::Book(more.clone()));
                        cx.notify()
                    })),
            )
        }
        if open {
            controls = controls.child(self.card_menu(b, width, cx))
        }
        controls
    }
}
