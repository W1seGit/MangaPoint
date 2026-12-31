//! Shared series overview for catalog results, saved titles and local books.
use super::*;
#[path = "series_overview.rs"]
mod overview;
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
    pub outer: ScrollHandle,
    table_top: f32,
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
            outer: ScrollHandle::new(),
            table_top: 401.,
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
        self.series.outer.set_offset(Default::default());
        self.series.table_top = 401.;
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
            Err(msg) => self.problem(msg),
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
    fn choose_source(&self, selection: &Selection, max_width: f32, cx: &Context<Self>) -> Div {
        let current = selection
            .single
            .map_or("Adaptive (recommended)", |(_, name, _)| name);
        let field = button_base(cx, "download-source", false, |s, _| {
            s.series.picker = !s.series.picker
        })
        .debug_selector(|| "download-source".into())
        .gap_2()
        .px_3()
        .h(px(44.))
        .bg(rgb(0x383838))
        .rounded(px(13.))
        .border_1()
        .border_color(rgb(0x454545))
        .w(px(max_width.clamp(56., 230.)))
        .text_size(px(14.5))
        .justify_start()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .child(current.to_owned()),
        )
        .child(icon("chevron-down", 0xeeeeee, 14.));
        let mut picker = row()
            .relative()
            .gap_2()
            .child(icon("layers", 0x817f7f, 15.))
            .child(field);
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
    pub fn selection_bar(&self, w: f32, cx: &Context<Self>) -> Div {
        let selection = self.pending_chapters();
        let new = selection.pending.len();
        let offered = selection.single.map_or(new, |entry| entry.2);
        let have = selection.have;
        let mut info = vec![];
        if have > 0 {
            info.push(format!("{have} downloaded"))
        }
        if selection.queued > 0 {
            info.push(format!("{} in the queue", selection.queued))
        }
        let can_delete = have > 0
            && self.db.find(&self.book).is_some_and(|b| !b.is_imported())
            && (!self.busy || self.downloading);
        let compact = w < 1700. || (can_delete && new > 0 && w < 2450.);
        let labelled = |b: Stateful<Div>, icon_name: &str, color, text: String| {
            let tip = text.clone();
            b.tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                .gap_2()
                .h(px(38.))
                .text_size(px(13.775))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(icon_name, color, 16.))
                .when(compact, |el| el.px_0().w(px(40.)))
                .when(!compact, |el| el.px(px(18.)).child(text))
        };
        let limit = if w <= 1100. { w - 24. } else { w * 0.5 - 140. };
        let max_width = limit
            - 260.
            - if can_delete { 157. } else { 0. }
            - if offered < new { 120. } else { 0. };
        let mut actions = row()
            .gap(px(10.))
            .min_w_0()
            .when(selection.coverage.len() >= 2 && new > 0, |r| {
                r.child(self.choose_source(&selection, max_width, cx))
            })
            .when(offered < new, |r| {
                r.child(
                    div()
                        .debug_selector(|| "not-offered".into())
                        .rounded_full()
                        .bg(rgb(THIRD))
                        .px_2()
                        .text_size(px(11.31))
                        .text_color(rgb(0xe3b341))
                        .child(format!("{} not offered", new - offered)),
                )
            })
            .when(can_delete, |r| {
                r.child(labelled(
                    button_base(cx, "delete-picked", false, |s, _| {
                        s.series.delete = s
                            .picked
                            .iter()
                            .filter_map(|i| s.saved_chapter(*i).map(|c| c.key.clone()))
                            .collect();
                    })
                    .debug_selector(|| "delete-picked".into())
                    .text_color(rgb(0xf08585)),
                    "trash",
                    0xf08585,
                    format!("Delete {have} downloaded"),
                ))
            });
        if offered > 0 {
            actions = actions.child(labelled(
                button_base(cx, "download-picked", true, |s, _| s.download_chapters())
                    .debug_selector(|| "download-picked".into()),
                "download",
                DARK,
                format!("Add {offered} to downloads"),
            ));
        } else if selection.queued > 0 {
            actions = actions.child(labelled(
                button_base(cx, "view-downloads", true, |s, _| s.go(Tasks))
                    .debug_selector(|| "view-downloads".into()),
                "download",
                DARK,
                "View downloads".into(),
            ));
        } else if have > 0 {
            actions = actions.child(labelled(
                button_base(cx, "export-picked", true, |s, _| s.export_chapters())
                    .debug_selector(|| "export-picked".into()),
                "file-down",
                DARK,
                "Export them".into(),
            ));
        }
        self.action_bar(w)
            .debug_selector(|| "chapter-actions".into())
            .child(
                col()
                    .gap_0()
                    .mr(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .whitespace_nowrap()
                            .child(format!("{} selected", self.picked.len())),
                    )
                    .when(!info.is_empty(), |b| {
                        b.child(
                            div()
                                .text_size(px(12.47))
                                .text_color(rgb(0x817f7f))
                                .truncate()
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
        let missing = selection
            .single
            .map_or(0, |entry| selection.pending.len().saturating_sub(entry.2));
        let mut requests: Vec<_> = selection.pending.into_iter().cloned().collect();
        if selection.single.is_some() {
            requests = pipeline::apply_choice(requests, &self.series.choice, &[]).requests;
        }
        if requests.is_empty() {
            self.success("No new chapters to download.");
            return;
        }
        let _ = self.tx.try_send((
            Command::SaveResult {
                title: self.title.clone(),
                sources: self.chapter_sources.clone(),
                count: Some(self.chapters.len()),
                announce: false,
            },
            CancelFlag::new(),
        ));
        let mut batch = transfers::batch(self.title.clone(), requests, self.series.choice.clone());
        batch.source_names = self
            .chapter_sources
            .iter()
            .map(|s| (s.source_id.clone(), s.source_name.clone()))
            .collect();
        let added = self.queue.add(batch);
        self.picked.clear();
        self.save_queue();
        let suffix = if missing > 0 {
            format!(", {missing} not offered by that source")
        } else {
            String::new()
        };
        self.success(format!(
            "Added {} of {} to the downloads{suffix}.",
            quantity(added.chapters, "chapter"),
            self.title
        ));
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
    fn table_tools(&self, cx: &Context<Self>) -> Div {
        let b = self.db.find(&self.book);
        let have = b.map_or(0, |b| b.chapters.len());
        let mut counts = row().gap(px(4.)).mt(px(14.)).line_height(px(18.));
        if let Some(b) = b
            && have > 0
        {
            let mut details = format!("· {} on this computer", human_bytes(b.bytes()));
            if b.updated_at > 0 {
                details.push_str(&format!(
                    " · last downloaded {}",
                    wording::ago(service::now(), b.updated_at)
                ));
            }
            counts = counts
                .child(div().font_weight(FontWeight::BOLD).child(format!(
                    "{have} of {} downloaded",
                    self.chapters.len().max(have)
                )))
                .child(div().text_color(rgb(0x817f7f)).child(details));
        } else {
            counts = counts.child(
                div()
                    .debug_selector(|| "empty-downloads".into())
                    .text_color(rgb(0x817f7f))
                    .child("Nothing downloaded yet. Tick chapters and add them to the downloads."),
            );
        }
        let working = self.queue.series_has_work(&self.book);
        let retry_ids = self
            .queue
            .batches
            .iter()
            .filter(|b| b.series_id == self.book && !b.status.is_active() && !b.failed.is_empty())
            .map(|b| b.id)
            .collect::<Vec<_>>();
        if working || !retry_ids.is_empty() {
            counts = counts.child(div().flex_1()).child(
                button_base(cx, "series-downloads", false, |s, _| s.go(Tasks))
                    .debug_selector(|| "series-downloads".into())
                    .h(px(38.))
                    .gap_2()
                    .child(icon("download", INK, 16.))
                    .child("All downloads"),
            );
        }
        if !retry_ids.is_empty() {
            let failed = self
                .chapters
                .iter()
                .filter_map(|c| c.key.as_ref())
                .filter(|key| {
                    !self.series.saved.contains_key(*key)
                        && self.queue.chapter_state(&self.book, key)
                            == Some(queue::QueuedChapter::Failed)
                })
                .count();
            if failed > 0 {
                counts = counts.child(
                    button_base(cx, "series-retry", false, move |s, _| {
                        for &id in &retry_ids {
                            s.queue.retry(id, service::now());
                        }
                        s.save_queue();
                        s.start_next();
                    })
                    .debug_selector(|| "series-retry".into())
                    .h(px(38.))
                    .gap_2()
                    .child(icon("rotate-cw", INK, 16.))
                    .child(format!("Try {} again", quantity(failed, "chapter"))),
                );
            }
        }
        col()
            .gap(px(12.))
            .flex_none()
            .child(counts)
            .when_some(
                self.queue.running().filter(|b| b.series_id == self.book),
                |body, b| {
                    let mut line = b.progress.label();
                    if let Some(v) = b.progress.pages_per_second() {
                        line.push_str(&format!(" · about {v:.1} pages a second"));
                    }
                    if let Some(note) = &b.progress.note {
                        line.push_str(&format!(" · {note}"));
                    }
                    body.child(
                        col()
                            .gap(px(6.))
                            .child(tasks::meter(b.progress.fraction()))
                            .child(
                                div()
                                    .text_color(rgb(0x817f7f))
                                    .text_size(px(12.47))
                                    .child(line),
                            ),
                    )
                },
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        row()
                            .w(px(280.))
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
                            .text_size(px(13.05))
                            .font_weight(FontWeight::MEDIUM)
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
    fn status_width(&self, compact: bool) -> f32 {
        if compact {
            145.
        } else if self.series.saved.is_empty() {
            135.
        } else if self
            .db
            .reading_of(&self.book)
            .is_some_and(|p| p.chapters.values().any(|c| c.read))
        {
            236.
        } else {
            190.
        }
    }
    fn table_head(&self, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
        let all = !self.series.shown.is_empty()
            && self.series.shown.iter().all(|i| self.picked.contains(i));
        let mut head = row()
            .id("chapter-head")
            .debug_selector(|| "chapter-head".into())
            .h(px(36.))
            .flex_none()
            .px_3()
            .gap_0()
            .bg(rgb(SUB))
            .text_color(rgb(0x817f7f))
            .text_size(px(11.89))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .id("check-all")
                    .debug_selector(|| "check-all".into())
                    .cursor_pointer()
                    .w(px(43.))
                    .pl(px(3.))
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
            ("No.", Some(SortKey::Number), 84.),
            ("Title", Some(SortKey::Name), 0.),
            ("Status", None, self.status_width(compact)),
            ("Size", None, 90.),
            ("Sources", Some(SortKey::Sources), 210.),
            ("Updated", Some(SortKey::Date), 88.),
        ] {
            if compact && matches!(name, "Sources" | "Size") {
                continue;
            }
            let mut cell = row()
                .id(name)
                .gap(px(5.))
                .when(name == "Size", |c| c.justify_end().pr(px(24.)))
                .child(name)
                .map(|r| {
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
                    .child(icon(
                        glyph,
                        if current.0 == key { INK } else { 0x817f7f },
                        13.,
                    ))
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
        let mut status = row().w(px(self.status_width(compact))).flex_none().gap_0();
        let mut bytes = String::new();
        let chip = |text: String, fg| {
            div()
                .rounded_full()
                .px_2()
                .py(px(1.))
                .text_size(px(11.31))
                .line_height(px(14.))
                .bg(rgb(THIRD))
                .text_color(rgb(fg))
                .child(text)
        };
        if let Some(local) = saved {
            let key = local.key.clone();
            bytes = human_bytes(local.bytes);
            let read = self
                .db
                .reading_of(&self.book)
                .and_then(|p| p.chapters.get(&key))
                .is_some_and(|c| c.read);
            let from = self
                .chapter_sources
                .iter()
                .find(|s| s.source_id == local.source_id)
                .map(|s| s.source_name.as_str())
                .or_else(|| {
                    self.db
                        .find(&self.book)?
                        .info
                        .as_ref()?
                        .source_name(&local.source_id)
                });
            let tip = from.map_or_else(
                || "Downloaded".to_owned(),
                |name| format!("Downloaded from {name}"),
            );
            status = status
                .when(!compact, |r| {
                    r.child(
                        chip("Downloaded".into(), 0x7fd18b)
                            .id(("source-used", i))
                            .tooltip(move |w, cx| {
                                gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                            }),
                    )
                })
                .when(read, |r| r.child(chip("Read".into(), INK)))
                .child(
                    button_base(cx, format!("read-{i}"), false, move |s, cx| {
                        cx.stop_propagation();
                        s.send(Command::Read(s.book.clone(), key.clone()), "Opening…")
                    })
                    .debug_selector(move || format!("read-{i}"))
                    .ml(px(8.))
                    .h(px(28.))
                    .px(px(9.))
                    .gap_2()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(11.89))
                    .child(icon("book-open", INK, 14.))
                    .child("Read"),
                );
        } else if let Some(state) = self.chapters[i]
            .key
            .as_ref()
            .and_then(|key| self.queue.chapter_state(&self.book, key))
        {
            status = status.child(match state {
                queue::QueuedChapter::Failed => chip("Couldn't download".into(), 0xf08585),
                queue::QueuedChapter::Waiting => chip("Queued".into(), INK),
                queue::QueuedChapter::Downloading {
                    pages_done,
                    pages_total,
                } => chip(
                    if pages_total > 0 {
                        format!("{pages_done} / {pages_total} pages")
                    } else {
                        "Starting…".into()
                    },
                    DARK,
                )
                .bg(rgb(INK))
                .font_weight(FontWeight::SEMIBOLD),
            })
        }
        let names = c
            .options
            .iter()
            .filter_map(|o| self.chapter_sources.get(o.member))
            .filter(|s| !s.source_name.is_empty())
            .collect::<Vec<_>>();
        let tag = |name: String, used: bool| {
            div()
                .flex_none()
                .rounded_full()
                .px(px(9.))
                .py(px(2.))
                .border_1()
                .line_height(px(14.))
                .text_size(px(11.31))
                .text_color(rgb(if used { 0x7fd18b } else { 0x817f7f }))
                .border_color(if used {
                    rgba(0x7fd18b73)
                } else {
                    rgb(0x5a4739)
                })
                .child(name)
        };
        let sources = row()
            .gap(px(6.))
            .w(px(210.))
            .pr(px(24.))
            .flex_none()
            .overflow_hidden()
            .children(names.iter().take(3).map(|s| {
                tag(
                    s.source_name.clone(),
                    saved.is_some_and(|ch| ch.source_id == s.source_id),
                )
            }))
            .when(names.len() > 3, |r| {
                r.child(tag(format!("+{}", names.len() - 3), false))
            })
            .id(("chapter-sources", i))
            .when(!names.is_empty(), |r| {
                let tip = names
                    .iter()
                    .map(|s| s.source_name.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                r.tooltip(move |w, cx| {
                    gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                })
            });
        let name = c.name.clone();
        row()
            .id(("chapter-row", i))
            .w_full()
            .debug_selector(move || format!("chapter-row-{i}"))
            .h(px(42.))
            .px_3()
            .gap_0()
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(THIRD))
            .when(checked, |r| r.bg(rgb(SUB)))
            .hover(|r| r.bg(rgb(SUB)))
            .child(
                div()
                    .w(px(43.))
                    .pl(px(3.))
                    .flex_none()
                    .child(check(checked)),
            )
            .child(
                div()
                    .w(px(84.))
                    .flex_none()
                    .truncate()
                    .child(c.number.map(format_number).unwrap_or_else(|| "–".into())),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .pr_3()
                    .truncate()
                    .id(("chapter-name", i))
                    .tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(name.clone()).build(w, cx)
                    })
                    .child(c.name.clone()),
            )
            .child(status)
            .when(!compact, |r| {
                r.child(
                    div()
                        .w(px(90.))
                        .text_color(rgb(0x817f7f))
                        .pr(px(24.))
                        .text_right()
                        .flex_none()
                        .child(bytes),
                )
                .child(sources)
            })
            .child(
                div()
                    .w(px(88.))
                    .flex_none()
                    .whitespace_nowrap()
                    .child(format_date(latest_upload(c))),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                s.toggle_chapter(row_index, e.modifiers().shift);
                cx.notify()
            }))
    }
    pub fn series_scroll(&self, h: f32) -> bool {
        let content = 36. + 42. * self.series.shown.len() as f32;
        self.series.table_top + content.max(220.) + 140. + 28. > h
    }
    pub fn series_view(&self, w: f32, h: f32, window: &Window, cx: &Context<Self>) -> Div {
        let compact = w < 975.;
        let view = col()
            .w_full()
            .flex_none()
            .gap(px(10.))
            .child(self.series_header(w, h, window, cx))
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
        let rows = self.series.shown.len();
        let content_height = 36. + 42. * (rows as f32);
        let height = (h - self.series.table_top - 145.)
            .floor()
            .min(content_height)
            .max(220.);
        let overflow = content_height > height;
        let list = uniform_list(
            "chapter-list",
            rows,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| s.chapter_row(i, compact, cx)).collect()
            }),
        )
        .track_scroll(&self.series.scroll)
        .w_full()
        .flex_1();
        let table = col()
            .relative()
            .debug_selector(|| "chapter-table".into())
            .gap_0()
            .flex_none()
            .h(px(height + 2.))
            .rounded(px(13.))
            .bg(rgb(DARK))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(THIRD))
            .when(overflow, |t| t.pr(px(12.)))
            .child(self.table_head(compact, cx))
            .child(list)
            .when(overflow, |t| {
                t.child(
                    div().absolute().inset_0().child(styled_scrollbar(
                        gpui_component::scroll::Scrollbar::vertical(&self.series.scroll)
                            .id("chapter-scroll")
                            .scroll_size(size(px(0.), px(content_height))),
                    )),
                )
            });
        // Account for wrapped titles, extra metadata and the queue controls.
        // Relative bounds exclude both the page transition and its scroll.
        let top = self.series.table_top;
        let entity = cx.weak_entity();
        let view = view.on_children_prepainted(move |bounds, window, cx| {
            if bounds.len() >= 2 {
                let measured = f32::from(bounds[bounds.len() - 2].top() - bounds[0].top()) + 28.;
                if (measured - top).abs() > 0.5 && measured.is_finite() {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |s, cx| {
                            s.series.table_top = measured;
                            cx.notify();
                        });
                    });
                }
            }
        });
        view.child(table).child(
            div().debug_selector(||"chapter-hint".into()).text_size(px(12.47)).line_height(px(18.)).text_color(rgb(0x817f7f))
                .child(format!("Showing {} of {} chapters. Click a heading to sort, a row to tick it. Hover a source count to see which sources have the chapter.",self.series.shown.len(), self.chapters.len()))
        )
    }
}
fn check(on: bool) -> Div {
    div()
        .size(px(15.))
        .rounded(px(4.))
        .bg(rgb(if on { INK } else { 0x2b2b2b }))
        .border_1()
        .border_color(rgb(if on { INK } else { 0x464646 }))
        .when(on, |el| el.child(icon("check", 0xffffff, 13.)))
}
