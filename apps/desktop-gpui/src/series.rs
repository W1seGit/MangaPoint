//! Shared series overview for catalog results, saved titles and local books.
use super::*;
#[path = "edit_details.rs"]
mod edit_details;
#[path = "imported.rs"]
mod imported;
#[path = "series_offline.rs"]
mod offline;
#[path = "series_overview.rs"]
mod overview;
use chapter_rules::{SortKey, next_sort, select_by_text};
use illustrations::icon;
use scene::*;
use std::collections::HashMap;
use wording::{format_date, format_number, human_bytes};

#[rustfmt::skip]
#[path="../../desktop/src/logic/chapter_order.rs"]
pub(super) mod order;
#[path = "chapter_grid.rs"]
mod grid;
pub use grid::ChapterGrid;
use order::{latest_upload, visible_chapters};

#[derive(Default)]
struct Selection<'a> {
    have: usize,
    queued: usize,
    pending: Vec<&'a ChapterRequest>,
    coverage: Vec<(&'a str, &'a str, usize)>,
    single: Option<(&'a str, &'a str, usize)>,
}

pub(super) enum LoadState {
    Loading(Option<usize>),
    Ready { unreachable: usize },
    Failed(String),
    Unlinked,
}

pub struct Table {
    local: imported::LocalBook,
    choice: pipeline::SourceChoice,
    picker: Option<select::Cursor>,
    picker_scroll: ScrollHandle,
    delete: Vec<String>,
    pub generation: u64,
    pub(super) state: LoadState,
    missing: String,
    range_error: Option<String>,
    offline: Option<queue::downloads::SeriesDownloads>,
    queue: queue::SeriesQueueView,
    failed: usize,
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
    cursor: Option<usize>,
}
impl Table {
    pub fn loading(&self) -> bool {
        matches!(self.state, LoadState::Loading(_))
    }
    pub fn resting(&self) -> bool {
        match self.state {
            LoadState::Unlinked => true,
            LoadState::Ready { .. } => self.shown.is_empty() && self.offline.is_none(),
            _ => false,
        }
    }
    fn has_grid(&self) -> bool {
        matches!(self.state, LoadState::Ready { .. }) && self.offline.is_none()
    }
    pub fn dismiss(&mut self) {
        self.cursor = None;
        self.picker = None;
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
            local: Default::default(),
            choice: Default::default(),
            picker: None,
            picker_scroll: Default::default(),
            delete: vec![],
            generation: 0,
            state: LoadState::Ready { unreachable: 0 },
            missing: String::new(),
            range_error: None,
            offline: None,
            queue: Default::default(),
            failed: 0,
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
            cursor: None,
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
        let known = if search_result {
            self.finder
                .results
                .iter()
                .find(|hit| hit.title == title)
                .and_then(|hit| {
                    hit.members
                        .iter()
                        .filter_map(|m| m.enrichment.as_ref()?.chapter_count)
                        .max()
                        .map(|n| n as usize)
                })
        } else {
            None
        }
        .or_else(|| self.db.find(&self.book)?.chapter_total);
        if self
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
            .is_ok()
        {
            self.series.state = LoadState::Loading(known);
        } else {
            self.series.state = LoadState::Failed("Service unavailable".into());
            self.refresh_downloads();
        }
    }

    pub fn receive_chapters(&mut self, result: anyhow::Result<catalog_search::Listing>, cx: &App) {
        let listing = match result {
            Ok(listing) => listing,
            Err(error) => {
                self.series.state = LoadState::Failed(format!("{error:#}"));
                self.picked.clear();
                self.refresh_downloads();
                return;
            }
        };
        self.series.state = if listing.sources.is_empty() {
            LoadState::Unlinked
        } else {
            LoadState::Ready {
                unreachable: listing.unreachable,
            }
        };
        if self.chapter_sources.is_empty() {
            self.chapter_sources = listing.sources;
        }
        let selected = self
            .picked
            .iter()
            .filter_map(|i| self.chapters.get(*i)?.key.as_ref())
            .collect::<BTreeSet<_>>();
        self.picked = listing
            .requests
            .iter()
            .enumerate()
            .filter(|(_, ch)| ch.key.as_ref().is_some_and(|k| selected.contains(k)))
            .map(|(i, _)| i)
            .collect();
        self.chapters = listing.requests;
        self.series.missing = series_info::missing_chapter_hint(&listing.merged);
        self.series.merged = listing.merged;
        self.sort_chapters(cx);
        self.refresh_downloads();
    }

    pub fn start_series(&mut self, title: String, sources: Vec<library::SavedSource>, page: Page) {
        self.series.dismiss();
        self.series.local = Default::default();
        self.series.choice = Default::default();
        self.series.generation += 1;
        self.series.state = LoadState::Ready { unreachable: 0 };
        self.series.missing.clear();
        self.series.offline = None;
        self.series.range_error = None;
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
        // The catalog view waits for source results. A local workspace
        // opened without the catalog can use its downloaded rows directly.
        self.chapters = self
            .db
            .find(&self.book)
            .filter(|book| page == Book && !book.is_imported())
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
        self.refresh_downloads();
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
        table.cursor = None;
    }
    pub fn sync_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.series.reset) {
            for input in [&self.series.filter, &self.range] {
                input.update(cx, |i, cx| i.set_value("", window, cx))
            }
            self.sort_chapters(cx)
        }
    }
    pub fn back_from_series(&mut self, cx: &mut Context<Self>) {
        if self.series.picker.is_some() || !self.series.delete.is_empty() {
            self.series.dismiss()
        } else if !self.dismiss_details(cx) {
            self.go(self.series.origin);
        }
    }
    pub fn select_range(&mut self, cx: &App) {
        let numbers = self.chapters.iter().map(|c| c.number).collect::<Vec<_>>();
        match select_by_text(&self.range.read(cx).value(), &numbers) {
            Ok(selected) => {
                self.picked = selected.into_iter().collect();
                self.series.range_error = None;
            }
            Err(msg) => self.series.range_error = Some(msg),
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
        let queued = &self.series.queue.states;
        let mut selected = Selection::default();
        for &i in &self.picked {
            let Some(r) = self.chapters.get(i) else {
                continue;
            };
            if self.saved_chapter(i).is_some() {
                selected.have += 1;
            } else if r.key.as_deref().is_some_and(|k| queued.contains_key(k)) {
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
    pub fn chapter_source_key(&mut self, key: &str, now: Instant) -> bool {
        let Some(mut cursor) = self.series.picker.take() else {
            return false;
        };
        let selected = self.pending_chapters();
        let mut labels = vec!["Adaptive (recommended)"];
        labels.extend(selected.coverage.iter().map(|entry| entry.1));
        match cursor.key(key, &labels, now) {
            select::Action::Accept(i) => {
                self.series.choice = if i == 0 {
                    pipeline::SourceChoice::Adaptive
                } else {
                    pipeline::SourceChoice::Only(selected.coverage[i - 1].0.to_owned())
                };
            }
            select::Action::Cancel => {}
            select::Action::Move => {
                self.series.picker_scroll.scroll_to_item(cursor.index);
                self.series.picker = Some(cursor);
            }
        }
        true
    }

    fn choose_source(
        &self,
        selection: &Selection,
        max_width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let total = selection.pending.len();
        let mut labels: Vec<SharedString> = vec!["Adaptive (recommended)".into()];
        let mut current = 0;
        let mut width = 228.0_f32;
        for (i, &(id, name, count)) in selection.coverage.iter().enumerate() {
            if selection.single.is_some_and(|v| v.0 == id) {
                current = i + 1;
            }
            let rate = self
                .speeds
                .speed(id)
                .map_or_else(String::new, |v| format!(" · about {v:.0} pages/s"));
            let label: SharedString = format!("{name} · {count} of {total}{rate}").into();
            let run = window.text_style().to_run(label.len());
            let size = window
                .text_system()
                .shape_line(label.clone(), px(14.5), &[run], None)
                .width;
            width = width.max(f32::from(size).ceil() + 52.);
            labels.push(label);
        }
        let width = width.min(max_width.clamp(56., 330.));
        let open = self.series.picker.is_some();
        let field = select::field("download-source", labels[current].clone(), open)
            .pl(px(19.))
            .text_size(px(14.5))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.series.picker = Some(select::Cursor::new(current));
                s.series.picker_scroll.scroll_to_item(current);
                cx.notify();
            }));
        let mut picker = div().relative().w(px(width)).child(field);
        if let Some(cursor) = &self.series.picker {
            let mut list = select::surface(width.max(228.))
                .id("download-source-menu")
                .debug_selector(|| "download-source-menu".into())
                .max_h(px(302.))
                .overflow_y_scroll()
                .track_scroll(&self.series.picker_scroll)
                .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                    s.series.picker = None;
                    cx.stop_propagation();
                    cx.notify();
                }));
            for (i, label) in labels.into_iter().enumerate() {
                let choice = if i == 0 {
                    pipeline::SourceChoice::Adaptive
                } else {
                    pipeline::SourceChoice::Only(selection.coverage[i - 1].0.to_owned())
                };
                list = list.child(
                    select::option(("download-source-option", i), label, cursor.index == i)
                        .debug_selector(move || {
                            if i == 0 {
                                "use-adaptive".into()
                            } else {
                                format!("use-source-{}", i - 1)
                            }
                        })
                        .on_hover(cx.listener(move |s, v, _, cx| {
                            if *v
                                && let Some(cursor) = &mut s.series.picker
                                && cursor.index != i
                            {
                                cursor.index = i;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.series.picker = None;
                            s.series.choice = choice.clone();
                            cx.notify();
                        })),
                );
            }
            picker = picker.child(
                div().absolute().left_0().top_0().child(
                    deferred(
                        anchored()
                            .anchor(Anchor::BottomLeft)
                            .snap_to_window_with_margin(px(12.))
                            .child(list),
                    )
                    .with_priority(2),
                ),
            );
        }
        row()
            .gap(px(8.))
            .child(icon("layers", 0x817f7f, 15.))
            .child(picker)
    }
    pub fn selection_bar(&self, w: f32, window: &Window, cx: &Context<Self>) -> Div {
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
        let labelled = |b: Button, icon_name: &str, color, text: String| {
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
                r.child(self.choose_source(&selection, max_width, window, cx))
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
                button_base(cx, "download-picked", true, move |s, _| {
                    s.ask_download(format!("{} of {}", quantity(offered, "chapter"), s.title))
                })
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
        let (title, message) = if let Some(book) = self
            .db
            .find(&self.book)
            .filter(|b| b.is_imported() || self.series.offline.is_some())
        {
            let [key] = self.series.delete.as_slice() else {
                return None;
            };
            let chapter = book.chapter(key)?;
            (
                "Delete this chapter?".to_owned(),
                format!(
                    "The downloaded pages of {} in {} will be deleted. Files you already exported are kept.",
                    chapter.name, book.title
                ),
            )
        } else {
            (
                format!(
                    "Delete {}?",
                    quantity(self.series.delete.len(), "downloaded chapter")
                ),
                format!(
                    "The downloaded pages of the chapters you ticked in {} will be deleted from this computer. The series stays in your library and you can download them again. Files you already exported are kept.",
                    self.title
                ),
            )
        };
        Some(
            self.confirmation(
                title,
                message,
                modal_actions()
                    .child(modal_button(
                        cx,
                        "keep-picked",
                        "Keep",
                        Tone::Normal,
                        |s, _| s.series.delete.clear(),
                    ))
                    .child(modal_button(
                        cx,
                        "confirm-delete-picked",
                        "Delete",
                        Tone::Danger,
                        |s, _| {
                            let keys = std::mem::take(&mut s.series.delete);
                            s.send(
                                Command::DeleteChapters(s.book.clone(), keys),
                                "Deleting downloads…",
                            );
                        },
                    )),
            ),
        )
    }
    pub fn queue_download(&mut self, quality: Option<library::PageQuality>) {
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
        batch.quality = quality;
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
            self.set_export_keys(keys);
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
        let mut counts = row().gap(px(4.)).mt(px(15.)).line_height(px(18.));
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
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .child(format!("{have} of {} downloaded", self.chapters.len())),
                )
                .child(div().text_color(rgb(0x817f7f)).child(details));
        } else {
            counts = counts.child(
                div()
                    .debug_selector(|| "empty-downloads".into())
                    .text_color(rgb(0x817f7f))
                    .child("Nothing downloaded yet. Tick chapters and add them to the downloads."),
            );
        }
        let queue = &self.series.queue;
        let failed = self.series.failed;
        if queue.working || failed > 0 {
            counts = counts.child(div().flex_1());
        }
        let counts = self.queue_controls(counts, queue, failed, cx);
        col()
            .gap(px(12.))
            .flex_none()
            .child(counts)
            .children(self.series_progress())
            .when_some(
                match self.series.state {
                    LoadState::Ready { unreachable } if unreachable > 0 => Some(unreachable),
                    _ => None,
                },
                |v, n| {
                    v.child(
                        offline::banner(false)
                            .mb(px(-2.))
                            .debug_selector(|| "unreachable-sources".into())
                            .child(format!(
                                "{n} source(s) did not answer, so some chapters may be missing."
                            )),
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
                            .gap_0()
                            .rounded(px(13.))
                            .px_3()
                            .bg(rgb(SUB))
                            .child(icon("list-filter", 0x817f7f, 16.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .ml(px(-2.))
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
                            .ml(px(-2.))
                            .px(px(15.5))
                            .text_size(px(13.05))
                            .font_weight(FontWeight::MEDIUM)
                            .debug_selector(|| "chapter-select".into()),
                    )
                    .when(have > 0, |r| {
                        r.child(
                            button_base(cx, "export-chapters", true, |s, _| {
                                s.export_only(s.book.clone())
                            })
                            .debug_selector(|| "export-chapters".into())
                            .text_size(px(13.05))
                            .font_weight(FontWeight::SEMIBOLD)
                            .gap_2()
                            .child(icon("file-down", DARK, 16.))
                            .child("Export…"),
                        )
                    }),
            )
    }
    pub fn series_scroll(&self, h: f32) -> bool {
        if self.series.loading() {
            return true;
        }
        if let Some(book) = self.db.find(&self.book).filter(|b| b.is_imported()) {
            return self.series.table_top + 222. + 140. > h && !book.chapters.is_empty();
        }
        if !self.series.has_grid() {
            return self.series.table_top + 222. + 140. + 26. > h
                && (self.series.offline.is_some()
                    || matches!(self.series.state, LoadState::Unlinked));
        }
        let content = if self.series.shown.is_empty() {
            248.
        } else {
            36. + 42. * self.series.shown.len() as f32
        };
        self.series.table_top + content.max(220.) + 140. + 28. > h
    }

    pub fn series_view(&self, w: f32, h: f32, window: &Window, cx: &Context<Self>) -> Div {
        if let Some(book) = self.db.find(&self.book).filter(|b| b.is_imported()) {
            return self.local_view(book, w, h, window, cx);
        }
        let view = col()
            .w_full()
            .flex_none()
            .gap(px(10.))
            .child(self.series_header(w, h, window, cx));
        if let LoadState::Loading(known) = self.series.state {
            return view.child(
                col()
                    .debug_selector(|| "chapter-loading".into())
                    .flex_none()
                    .mt(px(10.))
                    .min_h(px((h - 360.).max(0.)))
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .text_color(rgb(0x817f7f))
                    .child(illustrations::loader(self.sprite_time(), 120.))
                    .child(
                        div()
                            .line_height(px(20.))
                            .child("Loading chapters from your sources…"),
                    )
                    .when_some(series_info::long_series_note(known), |v, note| {
                        v.child(
                            div()
                                .debug_selector(|| "long-series-note".into())
                                .mt(px(18.))
                                .text_center()
                                .max_w(px(420.))
                                .text_size(px(12.47))
                                .line_height(px(18.))
                                .child(note),
                        )
                    }),
            );
        }
        if !self.series.has_grid() {
            return self.offline_view(view, h, cx);
        }
        let view = view.child(self.table_tools(cx)).when_some(
            self.series.range_error.as_ref(),
            |v, err| {
                v.child(
                    div()
                        .debug_selector(|| "series-range-error".into())
                        .text_size(px(12.47))
                        .line_height(px(18.))
                        .text_color(rgb(0xf07878))
                        .mb(px(-2.))
                        .child(err.clone()),
                )
            },
        );
        let rows = self.series.shown.len();
        let content_height = if rows == 0 {
            247.
        } else {
            36. + 42. * rows as f32
        };
        let height = (h - self.series.table_top - 145.)
            .floor()
            .min(content_height)
            .max(220.);
        let table = self.workspace_grid().render(w < 975., height, cx);
        let missing = &self.series.missing;
        self.measure_table(view.child(table).child(
            div().debug_selector(||"chapter-hint".into()).mt(px(-2.)).text_size(px(12.47))
                .line_height(px(18.)).text_color(rgb(0x817f7f))
                .child(div().when(!missing.is_empty(), |d|d.debug_selector(||"chapter-gaps".into()))
                    .child(format!("Showing {rows} of {} chapters. Click a heading to sort, a row to tick it. Hover a source count to see which sources have the chapter.{missing}", self.chapters.len())))
        ),2,cx)
    }
    fn measure_table(&self, view: Div, from_end: usize, cx: &Context<Self>) -> Div {
        // Account for wrapped titles, extra metadata and the queue controls.
        // Relative bounds exclude both the page transition and its scroll.
        let top = self.series.table_top;
        let entity = cx.weak_entity();
        view.on_children_prepainted(move |bounds, window, cx| {
            if bounds.len() > from_end {
                let measured =
                    f32::from(bounds[bounds.len() - from_end].top() - bounds[0].top()) + 28.;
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
        })
    }
}
