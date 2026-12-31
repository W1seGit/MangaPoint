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

#[derive(Default)]
struct Selection<'a> {
    have: usize,
    queued: usize,
    pending: Vec<&'a ChapterRequest>,
    coverage: Vec<(&'a str, &'a str, usize)>,
    single: Option<(&'a str, &'a str, usize)>,
}

pub struct Table {
    choice: pipeline::SourceChoice,
    picker: bool,
    delete: Vec<String>,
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
    pub origin: Page,
    pub workspace: Option<(Page, String)>,
    reset: bool,
    expanded: bool,
    anchor: Option<usize>,
}
impl Table {
    pub fn dismiss(&mut self) {
        self.picker = false;
        self.delete.clear();
    }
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
            choice: Default::default(),
            picker: false,
            delete: vec![],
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
            workspace: None,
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
        self.series.dismiss();
        self.series.choice = Default::default();
        self.series.generation += 1;
        self.series.loading = false;
        self.series.warning.clear();
        self.series.origin = match self.page {
            Search if page == Chapters => Search,
            Book | Chapters => self.series.origin,
            _ => Library,
        };
        if page == Chapters {
            self.book = library::series_id(&title)
        }
        self.series.workspace = Some((page, self.book.clone()));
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
        if self.series.picker || !self.series.delete.is_empty() {
            self.series.dismiss()
        } else if self.picked.is_empty() {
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
    fn pending_chapters(&self) -> Selection<'_> {
        let queued: std::collections::HashSet<_> = self
            .queue
            .batches
            .iter()
            .filter(|b| b.status.is_active() && b.title == self.title)
            .flat_map(|b| b.plan.iter().map(String::as_str))
            .collect();
        let mut selected = Selection::default();
        for &i in &self.picked {
            let Some(r) = self.chapters.get(i) else {
                continue;
            };
            if self.saved_chapter(i).is_some() {
                selected.have += 1;
            } else if r.key.as_deref().is_some_and(|k| queued.contains(k)) {
                selected.queued += 1;
            } else if !r.options.is_empty() {
                selected.pending.push(r);
                for (n, source) in r.options.iter().enumerate() {
                    let id = source.source_id.as_str();
                    if r.options[..n].iter().any(|o| o.source_id == id) {
                        continue;
                    }
                    if let Some(entry) = selected.coverage.iter_mut().find(|entry| entry.0 == id) {
                        entry.2 += 1;
                    } else {
                        let name = self
                            .chapter_sources
                            .iter()
                            .find(|s| s.source_id == id)
                            .map(|s| s.source_name.as_str())
                            .filter(|name| !name.is_empty())
                            .unwrap_or(id);
                        selected.coverage.push((id, name, 1));
                    }
                }
            }
        }
        selected
            .coverage
            .sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(b.1)));
        if let pipeline::SourceChoice::Only(wanted) = &self.series.choice {
            selected.single = selected.coverage.iter().copied().find(|v| v.0 == wanted);
        }
        selected
    }
    fn choose_source(&self, selection: &Selection, cx: &Context<Self>) -> Div {
        let current = selection
            .single
            .map_or("Adaptive (recommended)", |(_, name, _)| name);
        let field = button_base(cx, "download-source", false, |s, _| {
            s.series.picker = !s.series.picker
        })
        .debug_selector(|| "download-source".into())
        .gap_2()
        .child(icon("layers", INK, 15.))
        .child(div().max_w(px(173.)).truncate().child(current.to_owned()))
        .child(icon("chevron-down", INK, 14.));
        let mut picker = div().relative().child(field);
        if self.series.picker {
            let choice = |value: pipeline::SourceChoice, id: String, text: String, on: bool| {
                button_base(cx, id.clone(), on, move |s, _| {
                    s.series.picker = false;
                    s.series.choice = value.clone();
                })
                .debug_selector(move || id.clone())
                .w_full()
                .justify_start()
                .child(div().truncate().child(text))
            };
            let menu =
                col()
                    .id("download-source-menu")
                    .occlude()
                    .gap_1()
                    .p_2()
                    .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                        s.series.picker = false;
                        cx.notify()
                    }))
                    .w(px(325.))
                    .max_h(px(314.))
                    .overflow_y_scroll()
                    .bg(rgb(DARK))
                    .rounded(px(18.))
                    .border_1()
                    .border_color(rgb(THIRD))
                    .shadow_lg()
                    .child(choice(
                        pipeline::SourceChoice::Adaptive,
                        "use-adaptive".into(),
                        "Adaptive (recommended)".into(),
                        selection.single.is_none(),
                    ))
                    .children(selection.coverage.iter().enumerate().map(
                        |(i, &(id, name, count))| {
                            let rate = self
                                .speeds
                                .speed(id)
                                .map_or_else(String::new, |v| format!(" · about {v:.0} pages/s"));
                            let text =
                                format!("{name} · {count} of {}{rate}", selection.pending.len());
                            choice(
                                pipeline::SourceChoice::Only(id.to_owned()),
                                format!("use-source-{i}"),
                                text,
                                selection.single.is_some_and(|v| v.0 == id),
                            )
                        },
                    ));
            picker = picker.child(
                div().absolute().right_0().top_0().child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomRight)
                            .offset(point(px(0.), px(-6.)))
                            .snap_to_window_with_margin(px(12.))
                            .child(menu),
                    )
                    .with_priority(2),
                ),
            );
        }
        picker
    }
    fn selection_bar(&self, cx: &Context<Self>) -> Div {
        let selection = self.pending_chapters();
        let new = selection.pending.len();
        let offered = selection.single.map_or(new, |entry| entry.2);
        let have = selection.have;
        let mut info = Vec::new();
        if have > 0 {
            info.push(format!("{have} downloaded"))
        }
        if selection.queued > 0 {
            info.push(format!("{} in the queue", selection.queued))
        }
        let can_delete = have > 0
            && self.db.find(&self.book).is_some_and(|b| !b.is_imported())
            && (!self.busy || self.downloading);
        let mut actions = row()
            .gap_2()
            .flex_wrap()
            .when(selection.coverage.len() >= 2, |r| {
                r.child(self.choose_source(&selection, cx))
            })
            .when(offered < new, |r| {
                r.child(
                    div()
                        .debug_selector(|| "not-offered".into())
                        .text_color(rgb(0xe7b36a))
                        .child(format!("{} not offered", new - offered)),
                )
            })
            .when(can_delete, |r| {
                r.child(
                    button_base(cx, "delete-picked", false, |s, _| {
                        s.series.delete = s
                            .picked
                            .iter()
                            .filter_map(|i| s.saved_chapter(*i).map(|c| c.key.clone()))
                            .collect();
                    })
                    .debug_selector(|| "delete-picked".into())
                    .gap_2()
                    .text_color(rgb(0xf08585))
                    .child(icon("trash", 0xf08585, 15.))
                    .child(format!("Delete {have} downloaded")),
                )
            });
        if offered > 0 {
            actions = actions.child(
                button_base(cx, "download-picked", true, |s, _| s.download_chapters())
                    .debug_selector(|| "download-picked".into())
                    .gap_2()
                    .child(icon("download", DARK, 16.))
                    .child(format!("Add {offered} to downloads")),
            );
        } else if selection.queued > 0 {
            actions = actions.child(
                button(cx, "View downloads", true, |s, _| s.go(Tasks))
                    .debug_selector(|| "view-downloads".into()),
            );
        } else if have > 0 {
            actions = actions.child(
                button(cx, "Export them", true, |s, _| s.export_chapters())
                    .debug_selector(|| "export-picked".into()),
            );
        }
        row()
            .justify_between()
            .flex_wrap()
            .flex_none()
            .child(
                col()
                    .gap_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} selected", self.picked.len())),
                    )
                    .when(!info.is_empty(), |c| {
                        c.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(0x938883))
                                .child(info.join(" · ")),
                        )
                    }),
            )
            .child(actions)
    }
    pub fn delete_chapter_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        if self.series.delete.is_empty() {
            return None;
        }
        Some(div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(rgba(0x00000099)).child(
            col().w(px(460.)).max_w(relative(0.94)).p_6().rounded(px(25.)).bg(rgb(BG))
                .child(label(format!("Delete {}?", quantity(self.series.delete.len(),"downloaded chapter"))))
                .child(format!("The downloaded pages of the chapters you ticked in {} will be deleted from this computer. The series stays in your library and you can download them again. Files you already exported are kept.",self.title))
                .child(row().justify_end().child(button(cx,"Keep",false,|s,_|s.series.delete.clear()).debug_selector(||"keep-picked".into()))
                    .child(button(cx,"Delete",true,|s,_|{
                        let keys=std::mem::take(&mut s.series.delete);
                        s.send(Command::DeleteChapters(s.book.clone(),keys),"Deleting downloads…");
                    }).debug_selector(||"confirm-delete-picked".into()).bg(rgb(0xf08585))))
        ))
    }
    pub fn download_chapters(&mut self) {
        if self.settings.ask_download_folder && !self.ask_folder {
            self.ask_folder = true;
            return;
        }
        self.ask_folder = false;
        let selection = self.pending_chapters();
        let mut requests: Vec<_> = selection.pending.into_iter().cloned().collect();
        if selection.single.is_some() {
            requests = pipeline::apply_choice(requests, &self.series.choice, &[]).requests;
        }
        if requests.is_empty() {
            self.status = "No new chapters to download.".into();
            return;
        }
        self.keep_result(
            self.title.clone(),
            self.chapter_sources.clone(),
            Some(self.chapters.len()),
        );
        let mut batch = transfers::batch(self.title.clone(), requests, self.series.choice.clone());
        batch.source_names = self
            .chapter_sources
            .iter()
            .map(|s| (s.source_id.clone(), s.source_name.clone()))
            .collect();
        self.queue.add(batch);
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
            .when(cover.is_none(), |el| {
                el.child(illustrations::placeholder().rounded(px(25.)))
            })
            .when_some(cover, |el, src| {
                el.child(
                    illustrations::cover(src)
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
        } else if let Some(state) = self.chapters[i].key.as_ref().and_then(|key| {
            self.queue
                .chapter_state(&library::series_id(&self.title), key)
        }) {
            status = status.child(match state {
                crate::queue::QueuedChapter::Failed => "Failed".to_string(),
                crate::queue::QueuedChapter::Waiting => "Queued".to_string(),
                crate::queue::QueuedChapter::Downloading {
                    pages_done,
                    pages_total,
                } => format!("{pages_done}/{pages_total}"),
            })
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
            view.child(self.selection_bar(cx))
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
