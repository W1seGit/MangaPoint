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
    Sort,
    Book(String),
}
enum Dialog {
    Info(String),
    Delete(Vec<String>, bool),
}

#[derive(Default)]
pub struct Shelf {
    view: LibraryView,
    sort: LibrarySort,
    menu: Option<Menu>,
    dialog: Option<Dialog>,
    pub selected: BTreeSet<String>,
    pub indices: Option<Arc<Vec<usize>>>,
    counts: HashMap<String, usize>,
    summary: String,
    pub scroll: UniformListScrollHandle,
}

impl Shelf {
    pub fn remove_series(&mut self, id: &str) {
        self.dialog = Some(Dialog::Delete(vec![id.to_owned()], false));
    }
    pub fn invalidate(&mut self) {
        self.indices = None
    }
    pub fn reset(&mut self) {
        self.invalidate();
        self.menu = None;
        self.dialog = None;
        self.selected.clear()
    }
    fn refilter(&mut self) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.invalidate()
    }
    pub fn exported(&self, id: &str) -> usize {
        self.counts.get(id).copied().unwrap_or(0)
    }
    pub fn dismiss(&mut self) -> bool {
        if self.dialog.take().is_some() || self.menu.take().is_some() {
            return true;
        }
        if self.selected.is_empty() {
            return false;
        }
        self.selected.clear();
        true
    }
    pub fn toggle(&mut self, id: &str) {
        if !self.selected.remove(id) {
            self.selected.insert(id.into());
        }
    }
}
fn popup(body: Div, width: f32, cx: &Context<Point>) -> impl IntoElement {
    deferred(
        anchored().snap_to_window_with_margin(px(12.)).child(
            body.id("library-popup")
                .occlude()
                .w(px(width))
                .bg(rgb(DARK))
                .rounded(px(15.))
                .p_1()
                .gap_1()
                .border_1()
                .border_color(rgb(THIRD))
                .shadow_lg()
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.shelf.menu = None;
                    cx.notify()
                })),
        ),
    )
    .with_priority(2)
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
        .h(px(36.))
        .px_2()
        .rounded_lg()
        .cursor_pointer()
        .hover(|el| el.bg(rgb(SUB)))
        .when(!glyph.is_empty(), |r| r.child(icon(glyph, INK, 15.)))
        .child(name)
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
            return;
        }
        let mut records: HashMap<&str, (HashSet<&str>, usize)> = HashMap::new();
        for r in &self.exports.records {
            let (keys, old) = records.entry(&r.series_id).or_default();
            keys.extend(r.chapter_keys.iter().map(String::as_str));
            if r.chapter_keys.is_empty() {
                *old = (*old).max(r.chapters)
            }
        }
        self.shelf.counts = records
            .into_iter()
            .map(|(id, (keys, old))| (id.to_owned(), keys.len().max(old)))
            .collect();
        let exported = self.shelf.counts.keys().cloned().collect();
        let mut total = 0;
        let mut downloaded = 0;
        let mut saved = 0;
        let mut order = library_order_read(
            &self.db.series,
            self.shelf.view,
            self.shelf.sort,
            &self.filter.read(cx).value(),
            &exported,
            &|id| self.db.reading.get(id).map_or(0, |p| p.last_read_at),
        );
        order.retain(|&i| {
            !self.db.series[i].is_sample()
                && (self.page != Export || !self.db.series[i].chapters.is_empty())
        });
        for book in self.db.series.iter().filter(|b| !b.is_sample()) {
            total += book.bytes();
            if book.chapters.is_empty() {
                saved += 1
            } else {
                downloaded += 1
            }
        }
        self.shelf.summary = if downloaded + saved == 0 {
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
        self.shelf.selected.retain(|id| self.db.find(id).is_some());
        self.shelf.indices = Some(Arc::new(order))
    }

    pub fn library_header(&self, export: bool, cx: &Context<Self>) -> Div {
        let mut import = div().relative().child(
            button_base(cx, "import-library", false, |s, _| {
                s.shelf.menu = Some(Menu::Import)
            })
            .debug_selector(|| "import-library".into())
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
                    .child(popup(menu, 252., cx)),
            )
        }
        row()
            .flex_wrap()
            .flex_none()
            .items_center()
            .child(
                col()
                    .flex_1()
                    .gap_0()
                    .child(label(if export { "Add series" } else { "Library" }))
                    .child(
                        div()
                            .text_color(rgb(0x817f7f))
                            .child(self.shelf.summary.clone()),
                    ),
            )
            .when(export, |r| {
                r.child(button(cx, "Back to export", false, |s, _| {
                    s.plan.adding = false
                }))
            })
            .child(
                button_base(cx, "open-folder", false, |s, _| {
                    s.send(Command::OpenLibraryFolder, "Opening…")
                })
                .gap_2()
                .child(icon("folder-open", INK, 16.))
                .child("Open folder"),
            )
            .child(import)
    }

    pub fn library_filters(&self, cx: &Context<Self>) -> Div {
        let mut views = row().flex_wrap().gap(px(10.));
        for (i, view) in LibraryView::ALL.into_iter().enumerate() {
            if self.page == Export && view == LibraryView::Saved {
                continue;
            }
            views = views.child(
                button(cx, view.label(), view == self.shelf.view, move |s, _| {
                    s.shelf.view = view;
                    s.shelf.refilter()
                })
                .debug_selector(move || format!("shelf-{i}"))
                .h(px(29.))
                .px_4()
                .text_size(px(14.)),
            )
        }
        let mut sort = div().relative().child(
            button_base(cx, "library-sort", false, |s, _| {
                s.shelf.menu = Some(Menu::Sort)
            })
            .debug_selector(|| "library-sort".into())
            .gap(px(7.))
            .h(px(35.))
            .child(self.shelf.sort.label())
            .child(icon("chevron-down", INK, 14.)),
        );
        if self.shelf.menu == Some(Menu::Sort) {
            let menu = col().children(LibrarySort::ALL.into_iter().map(|sort| {
                let key = sort.key();
                item(
                    sort.label(),
                    if self.shelf.sort == sort { "check" } else { "" },
                    cx,
                    move |s, _| {
                        s.shelf.sort = LibrarySort::from_key(key);
                        s.shelf.refilter()
                    },
                )
            }));
            sort = sort.child(
                div()
                    .absolute()
                    .top_full()
                    .right_0()
                    .child(popup(menu, 204., cx)),
            )
        }
        row()
            .flex_wrap()
            .flex_none()
            .gap(px(10.))
            .mb(px(13.))
            .child(views)
            .child(div().flex_1())
            .child(
                row()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(240.))
                            .h(px(35.))
                            .rounded_full()
                            .px_3()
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

    pub fn library_chapters(&mut self, id: &str) {
        if let Some(book) = self.db.find(id)
            && !book.is_imported()
        {
            self.open_chapters(book.title.clone(), book.sources.clone(), false)
        }
    }
    fn card_menu(&self, book: &service::Book, cx: &Context<Self>) -> Div {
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
                item("Remove", "trash", cx, move |s, _| {
                    s.shelf.dialog = Some(Dialog::Delete(vec![remove.clone()], false))
                })
                .text_color(rgb(0xf08585)),
            );
        div()
            .absolute()
            .top(px(46.))
            .left(px(8.))
            .child(popup(menu, 206., cx))
    }

    pub fn poster_controls(&self, i: usize, cx: &Context<Self>) -> Div {
        let b = &self.db.series[i];
        let id = b.id.clone();
        let more = id.clone();
        let checked = self.shelf.selected.contains(&id);
        let open = self.shelf.menu == Some(Menu::Book(id.clone()));
        let alpha = self.card_hover(i);
        let mut controls = div().absolute().inset_0();
        if alpha > 0. || !self.shelf.selected.is_empty() {
            controls = controls.child(
                row()
                    .id(("check", i))
                    .debug_selector(move || format!("check-{i}"))
                    .absolute()
                    .top_2()
                    .left_2()
                    .opacity(if self.shelf.selected.is_empty() {
                        alpha
                    } else {
                        1.
                    })
                    .size(px(32.))
                    .justify_center()
                    .rounded(px(10.))
                    .border_2()
                    .border_color(rgb(INK))
                    .bg(rgba(0x161210bb))
                    .when(checked, |r| r.bg(rgb(INK)).child(icon("check", DARK, 18.)))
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
                    .bg(rgba(0x161210cc))
                    .hover(|r| r.bg(rgb(DARK)))
                    .child(icon("ellipsis", INK, 19.))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.shelf.menu = Some(Menu::Book(more.clone()));
                        cx.notify()
                    })),
            )
        }
        if open {
            controls = controls.child(self.card_menu(b, cx))
        }
        controls
    }

    pub fn selected_bar(&self, cx: &Context<Self>) -> Div {
        let picked = &self.shelf.selected;
        let mut bar = row()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(px(24.))
            .bg(rgb(DARK))
            .shadow_lg()
            .child(format!("{} selected", picked.len()))
            .child(
                button(cx, "Clear", false, |s, _| s.shelf.selected.clear())
                    .debug_selector(|| "clear-selection".into()),
            );
        let visible = self.shelf.indices.clone().unwrap_or_default();
        let all = visible
            .iter()
            .all(|&i| picked.contains(&self.db.series[i].id));
        bar = bar.child(
            button_base(cx, "select-all-series", false, move |s, _| {
                if all {
                    s.shelf.selected.clear();
                } else {
                    s.shelf.selected = visible
                        .iter()
                        .filter_map(|&i| s.db.series.get(i))
                        .map(|b| b.id.clone())
                        .collect();
                }
            })
            .debug_selector(|| "select-all-series".into())
            .child(if all { "Select none" } else { "Select all" }),
        );
        let ids = self
            .shelf
            .indices
            .as_ref()
            .into_iter()
            .flat_map(|indices| indices.iter())
            .filter_map(|&i| self.db.series.get(i))
            .filter(|b| picked.contains(&b.id) && !b.is_imported())
            .map(|b| b.id.clone())
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            bar = bar.child(
                button(cx, "Download…", true, move |s, _| {
                    s.open_download_plan(ids.clone())
                })
                .debug_selector(|| "download-selection".into()),
            );
        }
        let downloadable = picked
            .iter()
            .any(|id| self.db.find(id).is_some_and(|b| !b.chapters.is_empty()));
        if downloadable {
            bar = bar.child(
                button(cx, "Export…", true, |s, _| {
                    let mut ids = s
                        .shelf
                        .selected
                        .iter()
                        .filter(|id| s.db.find(id).is_some_and(|b| !b.chapters.is_empty()))
                        .cloned()
                        .collect::<Vec<_>>()
                        .into_iter();
                    if let Some(first) = ids.next() {
                        s.export_only(first);
                        for id in ids {
                            s.add_series(id)
                        }
                    }
                })
                .debug_selector(|| "export-selection".into()),
            )
        }
        if picked.iter().any(|id| {
            self.db
                .find(id)
                .is_some_and(|b| !b.is_imported() && !b.chapters.is_empty())
        }) {
            bar = bar.child(button(cx, "Delete downloads", false, |s, _| {
                let ids = s
                    .shelf
                    .selected
                    .iter()
                    .filter(|id| {
                        s.db.find(id)
                            .is_some_and(|b| !b.is_imported() && !b.chapters.is_empty())
                    })
                    .cloned()
                    .collect();
                s.shelf.dialog = Some(Dialog::Delete(ids, true))
            }))
        }
        bar = bar.child(
            button(cx, "Remove", false, |s, _| {
                s.shelf.dialog = Some(Dialog::Delete(
                    s.shelf.selected.iter().cloned().collect(),
                    false,
                ))
            })
            .debug_selector(|| "remove-selection".into())
            .text_color(rgb(0xf08585)),
        );
        row()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(88.))
            .justify_center()
            .child(bar.occlude())
    }

    pub fn shelf_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.shelf.dialog.as_ref()?;
        let mut body = col()
            .id("sheet")
            .occlude()
            .max_h(relative(0.8))
            .overflow_y_scroll()
            .w(px(500.))
            .max_w(relative(0.92))
            .p_6()
            .bg(rgb(BG))
            .rounded(px(25.))
            .shadow_lg();
        match dialog {
            Dialog::Info(id) => {
                let book = self.db.find(id)?;
                let n = book.chapters.len();
                body = body.child(label(book.title.clone()));
                if let Some(total) = book.chapter_total {
                    body = body.child(format!("Chapters in the series    {total}"))
                }
                body = body
                    .child(format!(
                        "Downloaded    {} · {}",
                        quantity(n, "chapter"),
                        wording::human_bytes(book.bytes())
                    ))
                    .child(format!(
                        "Exported    {} of {n}",
                        self.shelf.exported(id).min(n)
                    ));
                for record in self
                    .exports
                    .records
                    .iter()
                    .rev()
                    .filter(|r| r.series_id == *id)
                {
                    let row = row()
                        .child(format!(
                            "{} · {}",
                            record.format.to_uppercase(),
                            wording::ago(service::now(), record.at)
                        ))
                        .child(div().flex_1().truncate().child(record.target.clone()));
                    body = body.child(row)
                }
                body = body.child(
                    button(cx, "Done", true, |s, _| s.shelf.dialog = None)
                        .debug_selector(|| "shelf-done".into()),
                )
            }
            Dialog::Delete(ids, downloads) => {
                let title = if ids.len() == 1 {
                    self.db.find(&ids[0])?.title.clone()
                } else {
                    format!("{} series", ids.len())
                };
                let heading = if *downloads {
                    format!("Delete downloads of {title}?")
                } else {
                    format!("Remove {title} from your library?")
                };
                let size = wording::human_bytes(
                    ids.iter()
                        .filter_map(|id| self.db.find(id))
                        .map(|b| b.bytes())
                        .sum(),
                );
                let note = if *downloads {
                    "The series will stay in your library."
                } else {
                    "The series will be removed from your library."
                };
                let detail = if !downloads && let [id] = ids.as_slice() {
                    let count = self.db.find(id)?.chapters.len();
                    if count == 0 {
                        format!(
                            "{title} will be taken off your list. Nothing is stored on this computer for it."
                        )
                    } else {
                        format!(
                            "{title} and its {count} downloaded chapters ({size}) will be deleted from this computer. Files you already exported are kept. To keep it in the library, delete just the chapters from the list."
                        )
                    }
                } else {
                    format!(
                        "The downloaded chapters ({size}) will be deleted from this computer. {note} Files you already exported are kept."
                    )
                };
                let action = if *downloads {
                    "Delete downloads"
                } else {
                    "Remove"
                };
                return Some(
                    self.confirmation(
                        heading,
                        detail,
                        modal_actions()
                            .child(modal_button(
                                cx,
                                "keep-selection",
                                "Keep",
                                Tone::Normal,
                                |s, _| s.shelf.dialog = None,
                            ))
                            .child(modal_button(
                                cx,
                                "confirm-library-delete",
                                action,
                                Tone::Danger,
                                |s, _| {
                                    if (!s.busy || s.downloading)
                                        && let Some(Dialog::Delete(ids, downloads)) =
                                            s.shelf.dialog.take()
                                    {
                                        s.shelf.selected.clear();
                                        s.send(Command::Delete(ids, downloads), "Deleting…");
                                    }
                                },
                            )),
                    ),
                );
            }
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000099))
                .child(body),
        )
    }
}
