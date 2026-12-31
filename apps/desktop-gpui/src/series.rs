//! Shared series overview for catalog results, saved titles and local books.
use super::*;
use chapter_rules::{SortKey, next_sort, select_by_text};
use illustrations::icon;
use scene::*;
use std::collections::HashMap;
use wording::{format_date, format_number, human_bytes};

#[rustfmt::skip]
#[path="../../desktop/src/logic/chapter_order.rs"]
mod order;
use order::{latest_upload, visible_chapters};

pub struct Table {
    pub generation: u64,
    pub loading: bool,
    pub warning: String,
    search_result: bool,
    pub merged: Vec<search::MergedChapter>,
    pub info: Option<library::SeriesInfo>,
    pub cover: Option<Arc<Image>>,
    pub shown: Vec<usize>,
    saved: HashMap<String, usize>,
    filter: Entity<InputState>,
    sort: (SortKey, bool),
    scroll: UniformListScrollHandle,
    origin: Page,
    reset: bool,
    expanded: bool,
    anchor: Option<usize>,
}
impl Table {
    pub fn new(window: &mut Window, cx: &mut Context<Point>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter chapters"));
        cx.subscribe(&filter, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.sort_chapters(cx);
                cx.notify()
            }
        })
        .detach();
        Self {
            generation: 0,
            loading: false,
            warning: String::new(),
            search_result: false,
            merged: vec![],
            info: None,
            cover: None,
            shown: vec![],
            saved: Default::default(),
            filter,
            sort: (SortKey::Number, true),
            scroll: UniformListScrollHandle::new(),
            origin: Library,
            reset: true,
            expanded: false,
            anchor: None,
        }
    }
}
impl Point {
    pub fn open_chapters(
        &mut self,
        title: String,
        sources: Vec<library::SavedSource>,
        search_result: bool,
    ) {
        self.start_series(title.clone(), sources.clone(), Chapters);
        self.series.search_result = search_result;
        self.series.loading = self
            .tx
            .try_send((
                Command::Chapters(catalog_search::Lookup {
                    generation: self.series.generation,
                    title,
                    sources,
                    search_result,
                }),
                CancelFlag::new(),
            ))
            .is_ok();
        if !self.series.loading {
            self.series.warning = "Service unavailable".into()
        }
    }
    pub fn start_series(&mut self, title: String, sources: Vec<library::SavedSource>, page: Page) {
        self.series.generation += 1;
        self.series.loading = false;
        self.series.warning.clear();
        self.series.origin = match self.page {
            Search => Search,
            Book | Chapters => self.series.origin,
            _ => Library,
        };
        if page == Chapters {
            self.book = library::series_id(&title)
        }
        self.title = title;
        self.chapter_sources = sources;
        self.series.sort = (SortKey::Number, true);
        self.series.reset = true;
        self.series.expanded = false;
        self.series.anchor = None;
        self.series.info = None;
        self.series.cover = None;
        self.picked.clear();
        self.refresh_saved_chapters();
        // Show the local chapters immediately while a source refresh is in flight.
        self.chapters = self
            .db
            .find(&self.book)
            .into_iter()
            .flat_map(|b| b.chapters.iter())
            .map(|c| ChapterRequest {
                key: Some(c.key.clone()),
                name: c.name.clone(),
                number: c.number,
                options: vec![],
            })
            .collect();
        self.series.merged = self
            .chapters
            .iter()
            .map(|c| search::MergedChapter {
                number: c.number,
                name: c.name.clone(),
                options: vec![],
            })
            .collect();
        self.go(page);
    }
    pub fn refresh_saved_chapters(&mut self) {
        self.series.saved.clear();
        if let Some(book) = self.db.find(&self.book) {
            self.series.saved.extend(
                book.chapters
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (c.key.clone(), i)),
            );
        }
    }
    pub fn sort_chapters(&mut self, cx: &App) {
        let table = &mut self.series;
        table.shown = visible_chapters(
            &table.merged,
            &table.filter.read(cx).value(),
            table.sort.0,
            table.sort.1,
        );
        table.scroll.scroll_to_item(0, ScrollStrategy::Top);
        table.anchor = None;
    }
    pub fn sync_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.series.reset) {
            for input in [&self.series.filter, &self.range] {
                input.update(cx, |i, cx| i.set_value("", window, cx))
            }
            self.sort_chapters(cx)
        }
    }
    pub fn back_from_series(&mut self) {
        if self.picked.is_empty() {
            self.go(self.series.origin)
        } else {
            self.picked.clear()
        }
    }
    pub fn select_range(&mut self, cx: &App) {
        let numbers = self.chapters.iter().map(|c| c.number).collect::<Vec<_>>();
        match select_by_text(&self.range.read(cx).value(), &numbers) {
            Ok(selected) => {
                self.picked = selected.into_iter().collect();
                self.status.clear()
            }
            Err(msg) => self.status = msg,
        }
    }
    fn toggle_chapter(&mut self, row: usize, shift: bool) {
        let Some(&index) = self.series.shown.get(row) else {
            return;
        };
        let add = !self.picked.contains(&index);
        let start = if shift {
            self.series.anchor.unwrap_or(row)
        } else {
            row
        };
        for &i in &self.series.shown[start.min(row)..=start.max(row)] {
            if add {
                self.picked.insert(i);
            } else {
                self.picked.remove(&i);
            }
        }
        self.series.anchor = Some(row)
    }
    fn saved_chapter(&self, i: usize) -> Option<&library::DownloadedChapter> {
        let key = self.chapters.get(i)?.key.as_deref()?;
        let n = *self.series.saved.get(key)?;
        self.db
            .find(&self.book)?
            .chapters
            .get(n)
            .filter(|c| c.key == key)
    }
    pub fn download_chapters(&mut self) {
        if self.settings.ask_download_folder && !self.ask_folder {
            self.ask_folder = true;
            return;
        }
        self.ask_folder = false;
        let requests = self
            .picked
            .iter()
            .copied()
            .filter(|i| self.saved_chapter(*i).is_none())
            .filter_map(|i| self.chapters.get(i))
            .filter(|c| !c.options.is_empty())
            .filter(|c| {
                !self.queue.iter().any(|(title, batch)| {
                    *title == self.title && batch.iter().any(|r| r.key == c.key)
                })
            })
            .cloned()
            .collect::<Vec<_>>();
        if requests.is_empty() {
            self.status = "No new chapters to download.".into();
            return;
        }
        self.keep_result(
            self.title.clone(),
            self.chapter_sources.clone(),
            Some(self.chapters.len()),
        );
        self.queue.push((self.title.clone(), requests));
        self.picked.clear();
        self.save_queue();
        self.go(Tasks);
        self.start_next()
    }
    fn export_chapters(&mut self) {
        let keys = self
            .picked
            .iter()
            .filter_map(|i| self.saved_chapter(*i))
            .map(|c| c.key.clone())
            .collect::<BTreeSet<_>>();
        self.export_only(self.book.clone());
        if !keys.is_empty() {
            self.export_keys = keys;
            self.first_preview();
            self.ui.chapter = self
                .export_book()
                .and_then(|b| {
                    b.chapters
                        .iter()
                        .position(|c| self.export_keys.contains(&c.key))
                })
                .unwrap_or(0);
        }
    }
    fn series_header(&self, h: f32, cx: &Context<Self>) -> Div {
        let book = self.db.find(&self.book);
        let metadata = self
            .series
            .info
            .as_ref()
            .or_else(|| book.and_then(|b| b.info.as_ref()));
        let cover = if let Some(image) = &self.series.cover {
            Some(ImageSource::from(image.clone()))
        } else if let Some(book) = book {
            Some(ImageSource::from(
                service::files(&service::paths(), &self.settings).cover_path(&book.id),
            ))
        } else {
            self.chapter_sources.iter().find_map(|s| {
                self.covers
                    .get(s.thumbnail.as_ref()?)?
                    .as_ref()
                    .cloned()
                    .map(ImageSource::from)
            })
        };
        let width = (h * 0.18).clamp(84., 150.);
        let art = div()
            .w(px(width))
            .h(px(width * 1.5))
            .flex_none()
            .rounded(px(25.))
            .bg(rgb(SUB))
            .overflow_hidden()
            .when_some(cover, |el, src| {
                el.child(
                    img(src)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(px(25.)),
                )
            });
        let heading = row()
            .justify_between()
            .child(label(self.title.clone()).min_w_0().truncate())
            .when(book.is_some_and(|b| b.is_imported()), |r| {
                r.child(button(cx, "Add pages", false, |s, cx| {
                    s.file_dialog(false, false, cx)
                }))
            })
            .when(!self.chapter_sources.is_empty(), |r| {
                r.child(
                    button_base(cx, "keep-title", false, |s, _| {
                        s.keep_result(
                            s.title.clone(),
                            s.chapter_sources.clone(),
                            Some(s.chapters.len()),
                        )
                    })
                    .gap_2()
                    .child(icon(
                        if book.is_some() {
                            "bookmark-check"
                        } else {
                            "bookmark-plus"
                        },
                        INK,
                        16.,
                    ))
                    .child(if book.is_some() {
                        "In library"
                    } else {
                        "Add to library"
                    }),
                )
            });
        let time = self.time();
        let mut order = 0;
        let mut line = |item: Div| {
            let p = ease(
                (time - 0.135 - order as f32 * 0.055) / 0.4,
                [0.2, 0.8, 0.2, 1.],
            );
            order += 1;
            item.relative().top(px(12. * (1. - p))).opacity(p)
        };
        let mut info = col().gap_2().flex_1().min_w_0().child(line(heading));
        let pill = |name: String| {
            div()
                .bg(rgb(THIRD))
                .rounded_full()
                .px_2()
                .text_size(px(12.))
                .child(name)
        };
        if let Some(meta) = metadata {
            if !meta.status.is_empty() {
                info = info.child(line(row().child(pill(meta.status.clone()))))
            }
            let names = [&meta.author, &meta.artist]
                .into_iter()
                .filter(|x| !x.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>();
            if !names.is_empty() {
                info = info.child(line(div().child(format!("By {}", names.join(" · ")))))
            }
            if !meta.genres.is_empty() {
                info = info.child(line(
                    row()
                        .flex_wrap()
                        .gap_1()
                        .children(meta.genres.iter().cloned().map(pill)),
                ))
            }
            if !meta.description.is_empty() {
                info = info.child(line(
                    div().child(
                        div()
                            .id("description")
                            .text_color(rgb(LIGHT))
                            .line_height(px(23.))
                            .mt_2()
                            .when(!self.series.expanded, |el| el.line_clamp(6))
                            .cursor_pointer()
                            .child(meta.description.clone())
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.series.expanded ^= true;
                                cx.notify()
                            })),
                    ),
                ));
            }
        }
        if let Some(button_state) =
            book.and_then(|b| reading_progress::read_button(b, self.db.reading_of(&b.id)))
            && self.page == Book
        {
            info = info.child(line(row().child(button(
                cx,
                button_state.label,
                true,
                move |s, _| {
                    s.send(
                        Command::Read(s.book.clone(), button_state.chapter.clone()),
                        "Opening…",
                    )
                },
            ))))
        }
        let rise = |delay| ease((time - delay) / 0.4, [0.2, 0.8, 0.2, 1.]);
        col()
            .gap(px(14.))
            .flex_none()
            .child(
                row().child(
                    button_base(cx, "series-back", false, |s, _| s.go(s.series.origin))
                        .debug_selector(|| "series-back".into())
                        .bg(rgb(BG))
                        .gap_2()
                        .child(icon("arrow-left", INK, 16.))
                        .child(if self.series.origin == Search {
                            "Results"
                        } else {
                            "Library"
                        }),
                ),
            )
            .child(
                row()
                    .id("series-overview")
                    .overflow_y_scroll()
                    .max_h(px(h * 0.38))
                    .items_start()
                    .gap(px(28.))
                    .child(
                        art.relative()
                            .top(px((1. - rise(0.06)) * 16.))
                            .opacity(rise(0.06)),
                    )
                    .child(info),
            )
    }

    fn table_tools(&self, cx: &Context<Self>) -> Div {
        let b = self.db.find(&self.book);
        let have = b.map_or(0, |b| b.chapters.len());
        let mut counts = row()
            .gap_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                "{have} of {} downloaded",
                self.chapters.len().max(have)
            )));
        if let Some(b) = b
            && have > 0
        {
            counts = counts.child(
                div()
                    .text_color(rgb(0x817f7f))
                    .child(format!("· {} on this computer", human_bytes(b.bytes()))),
            )
        }
        col().gap_2().flex_none().child(counts).child(
            row()
                .gap_2()
                .flex_wrap()
                .child(
                    row()
                        .w(px(276.))
                        .h(px(35.))
                        .gap_1()
                        .rounded(px(13.))
                        .px_3()
                        .bg(rgb(SUB))
                        .child(icon("list-filter", 0x817f7f, 16.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .debug_selector(|| "chapter-filter".into())
                                .child(
                                    Input::new(&self.series.filter)
                                        .appearance(false)
                                        .cleanable(true)
                                        .text_color(rgb(INK)),
                                ),
                        ),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .w(px(190.))
                        .h(px(35.))
                        .rounded(px(13.))
                        .bg(rgb(SUB))
                        .px_2()
                        .debug_selector(|| "chapter-range".into())
                        .child(
                            Input::new(&self.range)
                                .appearance(false)
                                .text_color(rgb(INK)),
                        ),
                )
                .child(
                    button(cx, "Select", false, |s, cx| s.select_range(cx))
                        .debug_selector(|| "chapter-select".into()),
                )
                .when(have > 0, |r| {
                    r.child(
                        button_base(cx, "export-chapters", true, |s, _| s.export_chapters())
                            .gap_2()
                            .child(icon("file-down", DARK, 16.))
                            .child("Export…"),
                    )
                }),
        )
    }
    fn table_head(&self, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
        let all = !self.series.shown.is_empty()
            && self.series.shown.iter().all(|i| self.picked.contains(i));
        let mut head = row()
            .id("chapter-head")
            .debug_selector(|| "chapter-head".into())
            .h(px(36.))
            .flex_none()
            .px_4()
            .bg(rgb(SUB))
            .text_color(rgb(0x817f7f))
            .text_size(px(13.))
            .child(
                div()
                    .id("check-all")
                    .debug_selector(|| "check-all".into())
                    .cursor_pointer()
                    .w(px(30.))
                    .child(check(all))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        for &i in &s.series.shown {
                            if all {
                                s.picked.remove(&i);
                            } else {
                                s.picked.insert(i);
                            }
                        }
                        cx.notify()
                    })),
            );
        for (name, key, width) in [
            ("No.", Some(SortKey::Number), 68.),
            ("Title", Some(SortKey::Name), 0.),
            ("Status", None, 150.),
            ("Size", None, 82.),
            ("Sources", Some(SortKey::Sources), 204.),
            ("Updated", Some(SortKey::Date), 102.),
        ] {
            if compact && matches!(name, "Sources" | "Size") {
                continue;
            }
            let mut cell = row().id(name).gap_1().child(name).map(|r| {
                if width > 0. {
                    r.w(px(width)).flex_none()
                } else {
                    r.flex_1().min_w_0()
                }
            });
            if let Some(key) = key {
                let current = self.series.sort;
                let glyph = if current.0 != key {
                    "chevrons-up-down"
                } else if current.1 {
                    "chevron-down"
                } else {
                    "chevron-up"
                };
                cell = cell
                    .debug_selector(move || format!("sort-{name}"))
                    .cursor_pointer()
                    .child(icon(glyph, INK, 13.))
                    .when(current.0 == key, |el| el.text_color(rgb(INK)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.series.sort = next_sort(current, key);
                        s.sort_chapters(cx);
                        cx.notify()
                    }))
            }
            head = head.child(cell)
        }
        head
    }
    fn chapter_row(&self, row_index: usize, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
        let i = self.series.shown[row_index];
        let c = &self.series.merged[i];
        let saved = self.saved_chapter(i);
        let checked = self.picked.contains(&i);
        let mut status = row().w(px(150.)).flex_none().gap_1();
        let mut bytes = String::new();
        if let Some(local) = saved {
            let key = local.key.clone();
            bytes = human_bytes(local.bytes);
            status = status
                .child(
                    div()
                        .px_2()
                        .rounded_full()
                        .text_size(px(12.))
                        .bg(rgb(THIRD))
                        .text_color(rgb(0x7fd18b))
                        .child("Downloaded"),
                )
                .child(
                    button_base(cx, format!("read-{i}"), false, move |s, cx| {
                        cx.stop_propagation();
                        s.send(Command::Read(s.book.clone(), key.clone()), "Opening…")
                    })
                    .debug_selector(move || format!("read-{i}"))
                    .h(px(27.))
                    .px_2()
                    .gap_1()
                    .text_size(px(12.))
                    .child(icon("book-open", INK, 13.))
                    .child("Read"),
                )
        } else if self
            .queue
            .iter()
            .any(|(t, b)| *t == self.title && b.iter().any(|r| r.key == self.chapters[i].key))
        {
            status = status.child("Queued")
        }
        let sources = row()
            .gap_1()
            .w(px(204.))
            .flex_none()
            .overflow_hidden()
            .children(c.options.iter().filter_map(|o| {
                let source = self.chapter_sources.get(o.member)?;
                let used = saved.is_some_and(|ch| ch.source_id == source.source_id);
                Some(
                    div()
                        .max_w(px(92.))
                        .truncate()
                        .text_size(px(11.))
                        .rounded_full()
                        .px_2()
                        .border_1()
                        .border_color(rgb(if used { 0x38834e } else { THIRD }))
                        .when(used, |el| el.text_color(rgb(0x7fd18b)))
                        .child(source.source_name.clone()),
                )
            }));
        row()
            .id(("chapter-row", i))
            .w_full()
            .debug_selector(move || format!("chapter-row-{i}"))
            .h(px(42.))
            .px_4()
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(0x312823))
            .when(checked, |r| r.bg(rgb(SUB)))
            .hover(|r| r.bg(rgb(0x2c241f)))
            .child(div().w(px(30.)).flex_none().child(check(checked)))
            .child(
                div()
                    .w(px(68.))
                    .flex_none()
                    .truncate()
                    .child(c.number.map(format_number).unwrap_or_default()),
            )
            .child(div().min_w_0().flex_1().truncate().child(c.name.clone()))
            .child(status)
            .when(!compact, |r| {
                r.child(div().w(px(82.)).text_right().flex_none().child(bytes))
                    .child(sources)
            })
            .child(
                div()
                    .w(px(102.))
                    .flex_none()
                    .text_color(rgb(0x817f7f))
                    .child(format_date(latest_upload(c))),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                s.toggle_chapter(row_index, e.modifiers().shift);
                cx.notify()
            }))
    }
    pub fn series_view(&self, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let compact = w < 975.;
        let mut view = col()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(self.series_header(h, cx))
            .child(self.table_tools(cx))
            .when(
                !self.series.warning.is_empty()
                    || (self.series.loading && !self.chapters.is_empty()),
                |v| {
                    v.child(
                        row()
                            .child(if self.series.loading {
                                "Loading chapters…".to_owned()
                            } else {
                                self.series.warning.clone()
                            })
                            .when(!self.series.loading, |r| {
                                r.child(button(cx, "Try again", false, |s, _| {
                                    s.open_chapters(
                                        s.title.clone(),
                                        s.chapter_sources.clone(),
                                        s.series.search_result,
                                    )
                                }))
                            }),
                    )
                },
            );
        if self.chapters.is_empty() {
            return view.when(self.series.warning.is_empty(), |v| {
                v.child(if self.series.loading {
                    "Loading chapters…"
                } else {
                    "No chapters available."
                })
            });
        }
        let list = uniform_list(
            "chapter-list",
            self.series.shown.len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| s.chapter_row(i, compact, cx)).collect()
            }),
        )
        .track_scroll(&self.series.scroll)
        .w_full()
        .flex_1();
        let table = col()
            .gap_0()
            .flex_1()
            .min_h_0()
            .rounded(px(13.))
            .bg(rgb(DARK))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(THIRD))
            .child(self.table_head(compact, cx))
            .child(list);
        view = view.child(table);
        if self.picked.is_empty() {
            view.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(0x817f7f))
                    .child(format!(
                        "Showing {} of {} chapters. Click a heading to sort, a row to tick it.",
                        self.series.shown.len(),
                        self.chapters.len()
                    )),
            )
        } else {
            let have = self
                .picked
                .iter()
                .filter(|i| self.saved_chapter(**i).is_some())
                .count();
            let new = self.picked.len() - have;
            view.child(
                row()
                    .flex_wrap()
                    .child(format!("{} selected", self.picked.len()))
                    .child(button(cx, "Clear", false, |s, _| s.picked.clear()))
                    .when(have > 0, |r| {
                        r.child(
                            button(cx, "Export them", true, |s, _| s.export_chapters())
                                .debug_selector(|| "export-picked".into()),
                        )
                    })
                    .when(new > 0, |r| {
                        r.child(
                            button(cx, format!("Add {new} to downloads"), true, |s, _| {
                                s.download_chapters()
                            })
                            .debug_selector(|| "download-picked".into()),
                        )
                    }),
            )
        }
    }
}
fn check(on: bool) -> Div {
    div()
        .size(px(16.))
        .rounded(px(3.))
        .bg(rgb(if on { INK } else { THIRD }))
        .border_1()
        .border_color(rgb(INK))
        .when(on, |el| el.child(icon("check", DARK, 14.)))
}
